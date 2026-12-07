//! hgrid instruction builders and fixtures on top of [HgridHarness].
use anchor_lang::{
    prelude::Pubkey,
    solana_program::instruction::{AccountMeta, Instruction},
    AccountDeserialize, InstructionData, ToAccountMetas,
};
use ::hgrid::{
    accounts as acc, instruction as ixs, CancelArg, ConfigInitializeArgs, ConfigUpdateArgs, Grid,
    GridClosePositionArgs, GridCreateArgs, GridMarginArgs, GridMode, GridRelayerCloseArgs,
    GridSetStopsArgs, HaltReason, MarginMode, PlaceOrder, ProtocolConfig, RelayerCloseReason, Side,
    UserAccount,
};
use phoenix_cpi::{
    conditional_orders_address, trader_address, EMBER_PROGRAM_ID, EMBER_STATE, EMBER_VAULT,
    FLIGHT_GLOBAL_STATE, FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID, PHOENIX_GLOBAL_CONFIGURATION,
    PHOENIX_LOG_AUTHORITY, PHOENIX_PROGRAM_ID, USDC_MINT,
};

use crate::*;

pub const ADMIN: &str = "hgrid-admin";
pub const RELAYER: &str = "hgrid-relayer";
pub const FEE_BPS: u16 = 5;
/// Deposit cooldown the fixture sets (`setWithdrawCooldown`), in slots; 0 on mainnet today.
pub const COOLDOWN_SLOTS: u64 = 150;
const BPF_LOADER_UPGRADEABLE: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

pub type TxResult = Result<TransactionMetadata, FailedTransactionMetadata>;

/// A wallet with an hgrid UserAccount.
#[derive(Debug, Clone)]
pub struct User {
    pub seed: String,
    pub key: Pubkey,
    pub account: Pubkey,
    pub cross: Pubkey,
    /// The wallet's USDC ATA.
    pub usdc: Pubkey,
}

/// The trader a grid runs on: an isolated child (a plain `u8` converts), or the cross trader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Child(u8),
    Cross,
}

pub const CROSS: Slot = Slot::Cross;

impl From<u8> for Slot {
    fn from(index: u8) -> Self {
        Slot::Child(index)
    }
}

impl User {
    pub fn child(&self, index: u8) -> Pubkey {
        trader_address(&self.account, index)
    }

    /// The isolated grid on child `index`.
    pub fn grid(&self, index: u8) -> Pubkey {
        grid_address(&self.account, index)
    }

    /// The Phoenix trader of `slot`.
    pub fn trader(&self, slot: impl Into<Slot>) -> Pubkey {
        match slot.into() {
            Slot::Child(index) => self.child(index),
            Slot::Cross => self.cross,
        }
    }
}

/// ComputeBudget `RequestHeapFrame`: hgrid's allocator grows past 32 KiB only when asked (more
/// than about five orders in one `grid_place_orders`).
pub fn heap_frame_ix(bytes: u32) -> Instruction {
    let mut data = vec![1];
    data.extend_from_slice(&bytes.to_le_bytes());
    Instruction {
        program_id: Pubkey::from_str_const("ComputeBudget111111111111111111111111111111"),
        accounts: vec![],
        data,
    }
}

pub fn config_address() -> Pubkey {
    Pubkey::find_program_address(&[b"config"], &HGRID_PROGRAM_ID).0
}

pub fn user_address(owner: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"user", owner.as_ref()], &HGRID_PROGRAM_ID).0
}

pub fn grid_address(user_account: &Pubkey, index: u8) -> Pubkey {
    let seed = Grid::seed(MarginMode::Isolated, index, 0);
    Pubkey::find_program_address(&[b"grid", user_account.as_ref(), &seed], &HGRID_PROGRAM_ID).0
}

/// The user's cross grid on market `asset_id`.
pub fn cross_grid_address(user_account: &Pubkey, asset_id: u32) -> Pubkey {
    let seed = Grid::seed(MarginMode::Cross, 0, asset_id);
    Pubkey::find_program_address(&[b"grid", user_account.as_ref(), &seed], &HGRID_PROGRAM_ID).0
}

pub fn ok(label: &str, result: &TxResult) {
    assert!(result.is_ok(), "{label}: {}", logs(result));
}

/// Asserts the transaction failed with the Anchor error `name` (e.g. "FeeTooHigh").
pub fn err(label: &str, result: &TxResult, name: &str) {
    assert!(result.is_err(), "{label}: expected {name}, succeeded");
    let all = logs(result);
    assert!(
        all.contains(&format!("Error Code: {name}")),
        "{label}: expected {name}: {all}"
    );
}

pub fn has_log(result: &TxResult, needle: &str) -> bool {
    logs(result).contains(needle)
}

/// Neutral SOL grid around $150: levels $145..$155 by $1, 1 SOL a level, start in the middle.
pub fn sol_args(h: &HgridHarness, child_index: u8, mode: GridMode, margin: u64) -> GridCreateArgs {
    GridCreateArgs {
        margin: GridMarginArgs::Isolated {
            child_index,
            amount: margin,
        },
        mode,
        lower_ticks: h.price_ticks(SOL, 145.0),
        step_ticks: h.price_ticks(SOL, 1.0),
        levels: 10,
        size_lots: 100,
        start_level: 5,
        open_worst_price_ticks: match mode {
            GridMode::Short => h.price_ticks(SOL, 140.0),
            _ => h.price_ticks(SOL, 160.0),
        },
        stop_loss_ticks: 0,
        take_profit_ticks: 0,
    }
}

/// A cross grid on `symbol` around `mid_usd`: 10 levels `step_usd` apart, start in the middle,
/// `size_lots` a level, opening (Long/Short) capped 2% past the mid.
pub fn cross_args(
    h: &HgridHarness,
    symbol: &str,
    mode: GridMode,
    mid_usd: f64,
    step_usd: f64,
    size_lots: u64,
) -> GridCreateArgs {
    GridCreateArgs {
        margin: GridMarginArgs::Cross {
            asset_id: h.asset_id(symbol),
        },
        mode,
        lower_ticks: h.price_ticks(symbol, mid_usd - 5.0 * step_usd),
        step_ticks: h.price_ticks(symbol, step_usd),
        levels: 10,
        size_lots,
        start_level: 5,
        open_worst_price_ticks: match mode {
            GridMode::Short => h.price_ticks(symbol, mid_usd * 0.98),
            _ => h.price_ticks(symbol, mid_usd * 1.02),
        },
        stop_loss_ticks: 0,
        take_profit_ticks: 0,
    }
}

/// Cross SOL grid with [sol_args]' levels.
pub fn sol_cross_args(h: &HgridHarness, mode: GridMode) -> GridCreateArgs {
    GridCreateArgs {
        margin: GridMarginArgs::Cross {
            asset_id: h.asset_id(SOL),
        },
        ..sol_args(h, 0, mode, 0)
    }
}

impl HgridHarness {
    /// The grid of `user` on `slot`: the isolated grid of a child, or the cross grid on `symbol`.
    pub fn grid_key(&self, user: &User, slot: impl Into<Slot>, symbol: &str) -> Pubkey {
        match slot.into() {
            Slot::Child(index) => user.grid(index),
            Slot::Cross => cross_grid_address(&user.account, self.asset_id(symbol)),
        }
    }

    /// Harness with hgrid's config initialized: fee 5 bps, one relayer, the fixture builder.
    pub fn with_config() -> Self {
        let mut h = Self::without_config();
        let result = h.config_initialize(ADMIN, FEE_BPS);
        ok("config_initialize", &result);
        h
    }

    /// Harness with hgrid deployed under the upgradeable loader, upgrade authority = [ADMIN].
    pub fn without_config() -> Self {
        let mut h = Self::new();
        let admin = h.ctx.add_signer(ADMIN, 100_000_000_000);
        h.ctx.add_signer(RELAYER, 100_000_000_000);
        h.set_upgrade_authority(&admin);
        h
    }

    fn set_upgrade_authority(&mut self, authority: &Pubkey) {
        let program_data =
            Pubkey::find_program_address(&[HGRID_PROGRAM_ID.as_ref()], &BPF_LOADER_UPGRADEABLE).0;
        if self.ctx.svm.get_account(&program_data).is_none() {
            let bytes = std::fs::read(format!(
                "{}/../../target/deploy/hgrid.so",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap();
            self.ctx.svm.add_program(HGRID_PROGRAM_ID, &bytes).unwrap();
        }
        let mut account = self.ctx.svm.get_account(&program_data).unwrap();
        account.data[12] = 1;
        account.data[13..45].copy_from_slice(authority.as_ref());
        self.ctx.svm.set_account(program_data, account).unwrap();
    }

    pub fn signer(&self, seed: &str) -> Pubkey {
        self.ctx.signer_pubkey(seed)
    }

    // Admin

    pub fn config_initialize(&mut self, signer_seed: &str, fee_bps: u16) -> TxResult {
        let authority = self.signer(signer_seed);
        let program_data =
            Pubkey::find_program_address(&[HGRID_PROGRAM_ID.as_ref()], &BPF_LOADER_UPGRADEABLE).0;
        let relayer = self.signer(RELAYER);
        let ix = program_ix(
            HGRID_PROGRAM_ID,
            acc::ConfigInitialize {
                authority,
                config: config_address(),
                program_data,
                system_program: SYSTEM_PROGRAM,
            },
            ixs::ConfigInitialize {
                args: ConfigInitializeArgs {
                    admin: self.signer(ADMIN),
                    relayers: [relayer, Pubkey::default(), Pubkey::default(), Pubkey::default()],
                    fee_bps,
                    flight_builder_authority: self.builder.authority,
                    flight_builder_state: self.builder.state,
                    flight_builder_trader: self.builder.trader,
                },
            },
        );
        self.send(&[ix], signer_seed)
    }

    pub fn config_update(&mut self, signer_seed: &str, args: ConfigUpdateArgs) -> TxResult {
        let ix = program_ix(
            HGRID_PROGRAM_ID,
            acc::ConfigUpdate {
                admin: self.signer(signer_seed),
                config: config_address(),
            },
            ixs::ConfigUpdate { args },
        );
        self.send(&[ix], signer_seed)
    }

    pub fn set_paused(&mut self, paused: u8) {
        let result = self.config_update(
            ADMIN,
            ConfigUpdateArgs {
                paused: Some(paused),
                ..Default::default()
            },
        );
        ok("pause", &result);
    }

    pub fn admin_propose(&mut self, signer_seed: &str, new_admin: Pubkey) -> TxResult {
        let ix = program_ix(
            HGRID_PROGRAM_ID,
            acc::AdminPropose {
                admin: self.signer(signer_seed),
                config: config_address(),
            },
            ixs::AdminPropose { new_admin },
        );
        self.send(&[ix], signer_seed)
    }

    pub fn admin_accept(&mut self, signer_seed: &str) -> TxResult {
        let ix = program_ix(
            HGRID_PROGRAM_ID,
            acc::AdminAccept {
                pending_admin: self.signer(signer_seed),
                config: config_address(),
            },
            ixs::AdminAccept {},
        );
        self.send(&[ix], signer_seed)
    }

    fn anchor_account<T: AccountDeserialize>(&self, address: &Pubkey) -> T {
        let data = self.ctx.account_data(address);
        T::try_deserialize(&mut data.as_slice()).unwrap()
    }

    pub fn config(&self) -> ProtocolConfig {
        self.anchor_account(&config_address())
    }

    pub fn user_account(&self, user: &User) -> UserAccount {
        self.anchor_account(&user.account)
    }

    pub fn grid(&self, address: &Pubkey) -> Grid {
        self.anchor_account(address)
    }

    pub fn token_balance(&self, address: &Pubkey) -> u64 {
        self.ctx
            .svm
            .get_account(address)
            .map(|account| u64::from_le_bytes(account.data[64..72].try_into().unwrap()))
            .unwrap_or(0)
    }

    fn phoenix_accounts(&self) -> acc::PhoenixAccounts {
        acc::PhoenixAccounts {
            phoenix_program: PHOENIX_PROGRAM_ID,
            log_authority: PHOENIX_LOG_AUTHORITY,
            global_config: PHOENIX_GLOBAL_CONFIGURATION,
        }
    }

    fn market_accounts(&self, symbol: &str) -> acc::MarketAccounts {
        let market = self.market(symbol);
        acc::MarketAccounts {
            perp_asset_map: self.exchange.perp_asset_map,
            orderbook: market.orderbook,
            spline_collection: market.spline_collection,
        }
    }

    fn flight_accounts(&self) -> acc::FlightAccountsGroup {
        acc::FlightAccountsGroup {
            flight_program: FLIGHT_PROGRAM_ID,
            flight_global_state: FLIGHT_GLOBAL_STATE,
            builder_authority: self.builder.authority,
            builder_trader: self.builder.trader,
            builder_state: self.builder.state,
            hawkeye_program: HAWKEYE_PROGRAM_ID,
        }
    }

    fn hgrid_ix(&self, accounts: impl ToAccountMetas, data: impl InstructionData, tail: bool) -> Instruction {
        let mut ix = program_ix(HGRID_PROGRAM_ID, accounts, data);
        if tail {
            ix.accounts.extend(
                self.exchange
                    .tail()
                    .into_iter()
                    .map(|key| AccountMeta::new(key, false)),
            );
        }
        ix
    }

    /// Warps past Phoenix's deposit cooldown, keeping SOL at $150.
    pub fn past_cooldown(&mut self) {
        self.warp(COOLDOWN_SLOTS + 1, 150.0);
    }

    // User

    /// A new wallet, its ATAs, `usdc` minted into its USDC ATA. No UserAccount yet.
    pub fn new_wallet(&mut self, usdc: u64) -> User {
        let wallet = self.wallet();
        self.create_atas(&wallet.key);
        let usdc_ata = ata(&wallet.key, &USDC_MINT);
        if usdc > 0 {
            self.mint_usdc(&usdc_ata, usdc);
        }
        let account = user_address(&wallet.key);
        User {
            seed: wallet.seed,
            key: wallet.key,
            account,
            cross: trader_address(&account, 0),
            usdc: usdc_ata,
        }
    }

    /// A wallet with a UserAccount and `usdc` deposited into its cross account.
    pub fn new_user(&mut self, usdc: u64) -> User {
        let user = self.new_wallet(usdc);
        ok("user_initialize", &self.user_initialize(&user));
        if usdc > 0 {
            ok("user_deposit", &self.user_deposit(&user, usdc));
        }
        user
    }

    pub fn user_initialize(&mut self, user: &User) -> TxResult {
        let ix = self.hgrid_ix(
            acc::UserInitialize {
                owner: user.key,
                user_account: user.account,
                cross_trader: user.cross,
                user_usdc: ata(&user.account, &USDC_MINT),
                user_canonical: ata(&user.account, &self.exchange.canonical_mint),
                usdc_mint: USDC_MINT,
                canonical_mint: self.exchange.canonical_mint,
                phoenix: self.phoenix_accounts(),
                token_program: TOKEN_PROGRAM,
                associated_token_program: ASSOCIATED_TOKEN_PROGRAM,
                system_program: SYSTEM_PROGRAM,
            },
            ixs::UserInitialize {},
            false,
        );
        self.send(&[ix], &user.seed)
    }

    /// `user_deposit` signed by `signer_seed`.
    pub fn user_deposit_as(&mut self, user: &User, signer_seed: &str, amount: u64) -> TxResult {
        let ix = self.hgrid_ix(
            acc::UserDeposit {
                owner: self.signer(signer_seed),
                user_account: user.account,
                cross_trader: user.cross,
                owner_usdc: user.usdc,
                user_usdc: ata(&user.account, &USDC_MINT),
                user_canonical: ata(&user.account, &self.exchange.canonical_mint),
                usdc_mint: USDC_MINT,
                canonical_mint: self.exchange.canonical_mint,
                global_vault: self.exchange.global_vault,
                ember_program: EMBER_PROGRAM_ID,
                ember_state: EMBER_STATE,
                ember_vault: EMBER_VAULT,
                phoenix: self.phoenix_accounts(),
                token_program: TOKEN_PROGRAM,
            },
            ixs::UserDeposit { amount },
            true,
        );
        self.send(&[ix], signer_seed)
    }

    pub fn user_deposit(&mut self, user: &User, amount: u64) -> TxResult {
        self.user_deposit_as(user, &user.seed.clone(), amount)
    }

    pub fn user_withdraw(&mut self, user: &User, amount: u64) -> TxResult {
        let ix = self.hgrid_ix(
            acc::UserWithdraw {
                owner: user.key,
                user_account: user.account,
                cross_trader: user.cross,
                owner_usdc: user.usdc,
                user_usdc: ata(&user.account, &USDC_MINT),
                user_canonical: ata(&user.account, &self.exchange.canonical_mint),
                usdc_mint: USDC_MINT,
                canonical_mint: self.exchange.canonical_mint,
                global_vault: self.exchange.global_vault,
                perp_asset_map: self.exchange.perp_asset_map,
                withdraw_queue: self.exchange.withdraw_queue,
                ember_program: EMBER_PROGRAM_ID,
                ember_state: EMBER_STATE,
                ember_vault: EMBER_VAULT,
                phoenix: self.phoenix_accounts(),
                token_program: TOKEN_PROGRAM,
            },
            ixs::UserWithdraw { amount },
            true,
        );
        self.send(&[ix], &user.seed)
    }

    pub fn user_claim_withdrawal(&mut self, user: &User) -> TxResult {
        let ix = self.hgrid_ix(
            acc::UserClaimWithdrawal {
                owner: user.key,
                user_account: user.account,
                owner_usdc: user.usdc,
                user_usdc: ata(&user.account, &USDC_MINT),
                user_canonical: ata(&user.account, &self.exchange.canonical_mint),
                usdc_mint: USDC_MINT,
                canonical_mint: self.exchange.canonical_mint,
                ember_program: EMBER_PROGRAM_ID,
                ember_state: EMBER_STATE,
                ember_vault: EMBER_VAULT,
                global_config: PHOENIX_GLOBAL_CONFIGURATION,
                token_program: TOKEN_PROGRAM,
            },
            ixs::UserClaimWithdrawal {},
            false,
        );
        self.send(&[ix], &user.seed)
    }

    pub fn user_close(&mut self, user: &User) -> TxResult {
        let ix = self.hgrid_ix(
            acc::UserClose {
                owner: user.key,
                user_account: user.account,
                cross_trader: user.cross,
                user_usdc: ata(&user.account, &USDC_MINT),
                user_canonical: ata(&user.account, &self.exchange.canonical_mint),
                global_config: PHOENIX_GLOBAL_CONFIGURATION,
                token_program: TOKEN_PROGRAM,
            },
            ixs::UserClose {},
            false,
        );
        self.send(&[ix], &user.seed)
    }

    // Grid owner

    pub fn grid_create_ix(&self, user: &User, symbol: &str, args: GridCreateArgs) -> Instruction {
        let slot = match args.margin {
            GridMarginArgs::Isolated { child_index, .. } => Slot::Child(child_index),
            GridMarginArgs::Cross { .. } => Slot::Cross,
        };
        let trader = user.trader(slot);
        let grid = match args.margin {
            GridMarginArgs::Isolated { child_index, .. } => user.grid(child_index),
            GridMarginArgs::Cross { asset_id } => cross_grid_address(&user.account, asset_id),
        };
        self.hgrid_ix(
            acc::GridCreate {
                owner: user.key,
                config: config_address(),
                user_account: user.account,
                grid,
                cross_trader: user.cross,
                trader,
                conditional_orders: conditional_orders_address(&trader),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
                flight: self.flight_accounts(),
                system_program: SYSTEM_PROGRAM,
            },
            ixs::GridCreate { args },
            true,
        )
    }

    pub fn grid_create(&mut self, user: &User, symbol: &str, args: GridCreateArgs) -> TxResult {
        let ix = self.grid_create_ix(user, symbol, args);
        self.send(&[ix], &user.seed)
    }

    /// `grid_add_margin` on `user`'s grid `index`, signed by `signer_seed`.
    pub fn grid_add_margin_ix(&self, user: &User, signer_seed: &str, index: impl Into<Slot> + Copy, symbol: &str, amount: u64) -> Instruction {
        self.hgrid_ix(
            acc::GridAddMargin {
                owner: self.signer(signer_seed),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                cross_trader: user.cross,
                trader: user.trader(index),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
            },
            ixs::GridAddMargin { amount },
            true,
        )
    }

    pub fn grid_add_margin(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, amount: u64) -> TxResult {
        let ix = self.grid_add_margin_ix(user, &user.seed.clone(), index, symbol, amount);
        self.send(&[ix], &user.seed)
    }

    /// `grid_set_stops` on `user`'s grid `index`, signed by `signer_seed`.
    pub fn grid_set_stops_ix(
        &self,
        user: &User,
        signer_seed: &str,
        index: impl Into<Slot> + Copy,
        symbol: &str,
        stop_loss_ticks: u64,
        take_profit_ticks: u64,
    ) -> Instruction {
        let child = user.trader(index);
        self.hgrid_ix(
            acc::GridSetStops {
                owner: self.signer(signer_seed),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: child,
                conditional_orders: conditional_orders_address(&child),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
                system_program: SYSTEM_PROGRAM,
            },
            ixs::GridSetStops {
                args: GridSetStopsArgs {
                    stop_loss_ticks,
                    take_profit_ticks,
                },
            },
            true,
        )
    }

    pub fn grid_set_stops(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, stop_loss_ticks: u64, take_profit_ticks: u64) -> TxResult {
        let ix = self.grid_set_stops_ix(user, &user.seed.clone(), index, symbol, stop_loss_ticks, take_profit_ticks);
        self.send(&[ix], &user.seed)
    }

    /// `grid_stop` on `user`'s grid `index`, signed by `signer_seed`.
    pub fn grid_stop_ix(&self, user: &User, signer_seed: &str, index: impl Into<Slot> + Copy, symbol: &str) -> Instruction {
        let child = user.trader(index);
        self.hgrid_ix(
            acc::GridStop {
                owner: self.signer(signer_seed),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: child,
                conditional_orders: conditional_orders_address(&child),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
            },
            ixs::GridStop {},
            true,
        )
    }

    pub fn grid_stop(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str) -> TxResult {
        let ix = self.grid_stop_ix(user, &user.seed.clone(), index, symbol);
        self.send(&[ix], &user.seed)
    }

    /// `grid_close_position` signed by `signer_seed`; `with_flight` passes Flight's accounts
    /// (builder fee charged), otherwise the IOC goes straight to Phoenix.
    #[allow(clippy::too_many_arguments)]
    pub fn grid_close_position_ix(
        &self,
        user: &User,
        signer_seed: &str,
        index: impl Into<Slot> + Copy,
        symbol: &str,
        lots: u64,
        worst_price_ticks: u64,
        with_flight: bool,
    ) -> Instruction {
        let flight = self.flight_accounts();
        let some = |key: Pubkey| with_flight.then_some(key);
        let accounts = acc::GridClosePosition {
            owner: self.signer(signer_seed),
            config: config_address(),
            user_account: user.account,
            grid: self.grid_key(user, index, symbol),
            trader: user.trader(index),
            phoenix: self.phoenix_accounts(),
            market: self.market_accounts(symbol),
            flight_program: some(flight.flight_program),
            flight_global_state: some(flight.flight_global_state),
            builder_authority: some(flight.builder_authority),
            builder_trader: some(flight.builder_trader),
            builder_state: some(flight.builder_state),
            hawkeye_program: some(flight.hawkeye_program),
        };
        self.hgrid_ix(
            accounts,
            ixs::GridClosePosition {
                args: GridClosePositionArgs { lots, worst_price_ticks },
            },
            true,
        )
    }

    pub fn grid_close_position(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, lots: u64, worst_price_ticks: u64) -> TxResult {
        let ix = self.grid_close_position_ix(user, &user.seed.clone(), index, symbol, lots, worst_price_ticks, true);
        self.send(&[ix], &user.seed)
    }

    /// `grid_close_position` without Flight: no builder fee.
    pub fn grid_close_position_direct(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, lots: u64, worst_price_ticks: u64) -> TxResult {
        let ix = self.grid_close_position_ix(user, &user.seed.clone(), index, symbol, lots, worst_price_ticks, false);
        self.send(&[ix], &user.seed)
    }

    pub fn grid_close_ix(&self, user: &User, signer_seed: &str, index: impl Into<Slot> + Copy, symbol: &str) -> Instruction {
        self.hgrid_ix(
            acc::GridClose {
                owner: self.signer(signer_seed),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                cross_trader: user.cross,
                trader: user.trader(index),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
            },
            ixs::GridClose {},
            true,
        )
    }

    pub fn grid_close(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str) -> TxResult {
        let ix = self.grid_close_ix(user, &user.seed.clone(), index, symbol);
        self.send(&[ix], &user.seed)
    }

    // Relayer

    /// `grid_place_orders` on `user`'s grid `index`, signed by `signer_seed`.
    pub fn grid_place_orders_ix(&self, user: &User, signer_seed: &str, index: impl Into<Slot> + Copy, symbol: &str, orders: &[(u16, Side)]) -> Instruction {
        let orders = orders
            .iter()
            .map(|(level, side)| PlaceOrder { level: *level, side: *side })
            .collect();
        self.hgrid_ix(
            acc::GridPlaceOrders {
                relayer: self.signer(signer_seed),
                config: config_address(),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: user.trader(index),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
                flight: self.flight_accounts(),
            },
            ixs::GridPlaceOrders { orders },
            true,
        )
    }

    pub fn grid_place_orders(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, orders: &[(u16, Side)]) -> TxResult {
        let ix = self.grid_place_orders_ix(user, RELAYER, index, symbol, orders);
        self.send(&[heap_frame_ix(256 * 1024), ix], RELAYER)
    }

    pub fn grid_cancel_orders(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, mode: CancelArg) -> TxResult {
        let ix = self.hgrid_ix(
            acc::GridCancelOrders {
                relayer: self.signer(RELAYER),
                config: config_address(),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: user.trader(index),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
            },
            ixs::GridCancelOrders { mode },
            true,
        );
        self.send(&[ix], RELAYER)
    }

    pub fn grid_halt(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str, reason: HaltReason) -> TxResult {
        let ix = self.hgrid_ix(
            acc::GridHalt {
                relayer: self.signer(RELAYER),
                config: config_address(),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: user.trader(index),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
            },
            ixs::GridHalt { reason },
            true,
        );
        self.send(&[ix], RELAYER)
    }

    /// `grid_arm_stops` on `user`'s grid `index`, signed by `signer_seed`.
    pub fn grid_arm_stops_ix(&self, user: &User, signer_seed: &str, index: impl Into<Slot> + Copy, symbol: &str) -> Instruction {
        let child = user.trader(index);
        self.hgrid_ix(
            acc::GridArmStops {
                relayer: self.signer(signer_seed),
                config: config_address(),
                user_account: user.account,
                grid: self.grid_key(user, index, symbol),
                trader: child,
                conditional_orders: conditional_orders_address(&child),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
                system_program: SYSTEM_PROGRAM,
            },
            ixs::GridArmStops {},
            true,
        )
    }

    pub fn grid_arm_stops(&mut self, user: &User, index: impl Into<Slot> + Copy, symbol: &str) -> TxResult {
        let ix = self.grid_arm_stops_ix(user, RELAYER, index, symbol);
        self.send(&[ix], RELAYER)
    }

    /// `grid_relayer_close` on `user`'s grid `index`, signed by `signer_seed`; `with_flight`
    /// passes Flight's accounts (builder fee charged), otherwise the IOC goes straight to Phoenix.
    #[allow(clippy::too_many_arguments)]
    pub fn grid_relayer_close_ix(
        &self,
        user: &User,
        signer_seed: &str,
        index: impl Into<Slot> + Copy,
        symbol: &str,
        worst_price_ticks: u64,
        reason: RelayerCloseReason,
        with_flight: bool,
    ) -> Instruction {
        let trader = user.trader(index);
        let flight = self.flight_accounts();
        let some = |key: Pubkey| with_flight.then_some(key);
        self.hgrid_ix(
            acc::GridRelayerClose {
                relayer: self.signer(signer_seed),
                config: config_address(),
                user_account: user.account,
                owner: user.key,
                grid: self.grid_key(user, index, symbol),
                cross_trader: user.cross,
                trader,
                conditional_orders: conditional_orders_address(&trader),
                phoenix: self.phoenix_accounts(),
                market: self.market_accounts(symbol),
                flight_program: some(flight.flight_program),
                flight_global_state: some(flight.flight_global_state),
                builder_authority: some(flight.builder_authority),
                builder_trader: some(flight.builder_trader),
                builder_state: some(flight.builder_state),
                hawkeye_program: some(flight.hawkeye_program),
            },
            ixs::GridRelayerClose {
                args: GridRelayerCloseArgs {
                    worst_price_ticks,
                    reason,
                },
            },
            true,
        )
    }

    /// `grid_relayer_close` through Flight, signed by [RELAYER].
    pub fn grid_relayer_close(
        &mut self,
        user: &User,
        index: impl Into<Slot> + Copy,
        symbol: &str,
        worst_price_ticks: u64,
        reason: RelayerCloseReason,
    ) -> TxResult {
        let ix =
            self.grid_relayer_close_ix(user, RELAYER, index, symbol, worst_price_ticks, reason, true);
        self.send(&[ix], RELAYER)
    }

    /// Sets the `isolated_only` risk parameter of `symbol`'s market in the perp asset map.
    pub fn set_isolated_only(&mut self, symbol: &str, isolated_only: bool) {
        use phoenix_cpi::perp_asset_map_layout::*;

        let address = self.exchange.perp_asset_map;
        let orderbook = self.market(symbol).orderbook;
        let mut account = self.ctx.svm.get_account(&address).unwrap();
        let slots = u32::from_le_bytes(account.data[SLOTS_USED..SLOTS_USED + 4].try_into().unwrap());
        let entry = (0..slots as usize)
            .map(|i| HEADER_LEN + i * ENTRY_LEN)
            .find(|entry| account.data[entry + MARKET_ACCOUNT..entry + MARKET_ACCOUNT + 32] == *orderbook.as_ref())
            .expect("market in the perp asset map");
        account.data[entry + ISOLATED_ONLY] = isolated_only as u8;
        self.ctx.svm.set_account(address, account).unwrap();
    }

    /// Index of the armed conditional order on `user`'s trader `index`, on any market.
    pub fn armed_stop(&self, user: &User, index: impl Into<Slot> + Copy) -> Option<u8> {
        let data = self
            .ctx
            .account_data(&conditional_orders_address(&user.trader(index)));
        phoenix_cpi::parse_armed_conditional_order(&data, None)
    }

    /// Index of the armed conditional order on `user`'s trader `index`, on `symbol`'s market.
    pub fn armed_stop_on(&self, user: &User, index: impl Into<Slot> + Copy, symbol: &str) -> Option<u8> {
        let data = self
            .ctx
            .account_data(&conditional_orders_address(&user.trader(index)));
        phoenix_cpi::parse_armed_conditional_order(&data, Some(self.asset_id(symbol)))
    }

    /// Resting orders of `trader_account` on `symbol` as `(side, price_ticks, base_lots,
    /// client_order_id)`... the fixture's book view doesn't expose owners, so this counts the
    /// book's bids and asks instead; see [HgridHarness::book_depth].
    pub fn grid_orders_resting(&self, symbol: &str) -> (usize, usize) {
        self.book_depth(symbol)
    }

    // withdraw queue

    /// Replays the fixture's withdraw throttle update with a smaller budget, in quote lots.
    pub fn set_withdraw_budget(&mut self, max_budget: u64, replenish_per_slot: u64) {
        let mut update = self.fixture_instruction("updateWithdrawRateLimits");
        update.data.truncate(8);
        for value in [max_budget, replenish_per_slot] {
            update.data.push(1);
            update.data.extend_from_slice(&value.to_le_bytes());
        }
        self.ctx
            .send_instructions(vec![update], "payer", "update-withdraw-rate-limits");
    }

    /// Puts canonical tokens in `owner_account`'s canonical ATA the way the withdraw queue crank
    /// pays out a queued withdrawal: the fixture payer wraps USDC through Ember and transfers it.
    pub fn deliver_canonical(&mut self, user_account: &Pubkey, amount: u64) {
        let payer = self.ctx.signer_pubkey("payer");
        let payer_usdc = ata(&payer, &USDC_MINT);
        let payer_canonical = ata(&payer, &self.exchange.canonical_mint);
        if !self.account_exists(&payer_usdc) {
            self.create_atas(&payer);
        }
        self.mint_usdc(&payer_usdc, amount);

        let mut ember_deposit = vec![242, 35, 198, 137, 82, 225, 242, 182];
        ember_deposit.extend_from_slice(&amount.to_le_bytes());
        let mut transfer = vec![3];
        transfer.extend_from_slice(&amount.to_le_bytes());
        self.ctx.send_instructions(
            vec![
                Instruction {
                    program_id: EMBER_PROGRAM_ID,
                    accounts: vec![
                        AccountMeta::new_readonly(payer, true),
                        AccountMeta::new_readonly(EMBER_STATE, false),
                        AccountMeta::new_readonly(USDC_MINT, false),
                        AccountMeta::new(self.exchange.canonical_mint, false),
                        AccountMeta::new(payer_usdc, false),
                        AccountMeta::new(payer_canonical, false),
                        AccountMeta::new(EMBER_VAULT, false),
                        AccountMeta::new_readonly(TOKEN_PROGRAM, false),
                    ],
                    data: ember_deposit,
                },
                Instruction {
                    program_id: TOKEN_PROGRAM,
                    accounts: vec![
                        AccountMeta::new(payer_canonical, false),
                        AccountMeta::new(ata(user_account, &self.exchange.canonical_mint), false),
                        AccountMeta::new_readonly(payer, true),
                    ],
                    data: transfer,
                },
            ],
            "payer",
            "deliver-canonical",
        );
    }
}
