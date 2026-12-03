//! LiteSVM harness for hgrid against the real Phoenix, Ember, Hawkeye and Flight programs,
//! through the Rise SDK fixture (`phoenix-rise-litesvm-test`).
//!
//! The fixture deploys the exchange at its mainnet addresses, except for USDC: it wraps a fake
//! mint. [HgridHarness::new] moves that mint to the mainnet USDC address (as the Hedgin vault's
//! harness does), initializes Flight and registers the fixture actor [BUILDER] as the builder.
//!
//! Needs `anchor build` (for `target/deploy/*.so`) and `PHOENIX_MAINNET_BPF_PROGRAMS=1` to fetch
//! and cache the mainnet binaries on first run (`PHOENIX_MAINNET_RPC_URL` overrides the RPC).

pub use litesvm::types::{FailedTransactionMetadata, TransactionMetadata};
pub use phoenix_rise_litesvm_test::SdkLocalnetContext;

use anchor_lang::{
    prelude::Pubkey,
    solana_program::instruction::{AccountMeta, Instruction},
    InstructionData, ToAccountMetas,
};
use phoenix_cpi::{
    conditional_orders_address, ix, trader_address, OrderPacket, PhoenixSelfTradeBehavior,
    PhoenixSide, EMBER_PROGRAM_ID, EMBER_STATE, EMBER_VAULT, FLIGHT_GLOBAL_STATE,
    FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID, PHOENIX_GLOBAL_CONFIGURATION, PHOENIX_LOG_AUTHORITY,
    PHOENIX_PROGRAM_ID, USDC_MINT,
};
use phoenix_rise_litesvm_test::{
    decode_fixture_instruction, default_sdk_localnet_fixture, find_sdk_localnet_program_paths,
    parse_pubkey, SdkLocalnetProgram,
};

pub const USDC: u64 = 1_000_000;
pub const SOL: &str = "SOL";
/// Fixture actor that crosses the book against our resting orders.
pub const TAKER: &str = "taker0";
/// Fixture actor registered as the Flight builder (its trader collects the builder fee).
pub const BUILDER: &str = "taker1";
/// Flight's global cap and the builder's registered fee, in bps.
pub const FLIGHT_MAX_FEE_CAP_BPS: u64 = 100;
pub const BUILDER_FEE_BPS: u64 = 5;

pub const HGRID_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("CgwmnNvQEZcetBjkD283ZSZZLnKF1KbQAgkqMkf6VGNr");
pub const TOKEN_PROGRAM: Pubkey =
    Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const ASSOCIATED_TOKEN_PROGRAM: Pubkey =
    Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
pub const SYSTEM_PROGRAM: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");
const COMPUTE_BUDGET_PROGRAM: Pubkey =
    Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

fn deploy_path(name: &str) -> String {
    format!("{}/../../target/deploy/{name}.so", env!("CARGO_MANIFEST_DIR"))
}

pub fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), TOKEN_PROGRAM.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN_PROGRAM,
    )
    .0
}

pub fn probe_authority(owner: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[probe::PROBE_SEED, owner.as_ref()], &probe::ID).0
}

pub fn compute_budget_ix(units: u32) -> Instruction {
    let mut data = vec![2];
    data.extend_from_slice(&units.to_le_bytes());
    Instruction {
        program_id: COMPUTE_BUDGET_PROGRAM,
        accounts: vec![],
        data,
    }
}

fn program_ix(program_id: Pubkey, accounts: impl ToAccountMetas, data: impl InstructionData) -> Instruction {
    Instruction {
        program_id,
        accounts: accounts.to_account_metas(None),
        data: data.data(),
    }
}

/// Phoenix exchange accounts resolved from the fixture, the way a client resolves them.
#[derive(Debug, Clone)]
pub struct Exchange {
    pub canonical_mint: Pubkey,
    pub global_vault: Pubkey,
    pub perp_asset_map: Pubkey,
    pub withdraw_queue: Pubkey,
    pub global_trader_index: Vec<Pubkey>,
    pub active_trader_buffer: Vec<Pubkey>,
}

impl Exchange {
    pub fn tail(&self) -> Vec<Pubkey> {
        self.global_trader_index
            .iter()
            .chain(&self.active_trader_buffer)
            .copied()
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Market {
    pub orderbook: Pubkey,
    pub spline_collection: Pubkey,
    pub asset_id: u32,
}

/// The protocol's Flight builder.
#[derive(Debug, Clone, Copy)]
pub struct Builder {
    pub authority: Pubkey,
    pub trader: Pubkey,
    pub state: Pubkey,
}

/// A wallet driving the probe: its PDA is the trader authority of `cross` and its children.
#[derive(Debug, Clone)]
pub struct Owner {
    pub seed: String,
    pub key: Pubkey,
    pub authority: Pubkey,
    pub cross: Pubkey,
}

impl Owner {
    pub fn child(&self, idx: u8) -> Pubkey {
        trader_address(&self.authority, idx)
    }

    pub fn trader(&self, idx: u8) -> Pubkey {
        if idx == 0 {
            self.cross
        } else {
            self.child(idx)
        }
    }
}

/// A trader account's header plus its position entries `(asset_id, base_lots)`.
#[derive(Debug, Clone)]
pub struct TraderView {
    pub header: phoenix_cpi::Trader,
    pub positions: Vec<(u64, i64)>,
    pub data_len: usize,
    pub lamports: u64,
}

impl TraderView {
    pub fn position(&self, asset_id: u32) -> i64 {
        self.positions
            .iter()
            .find(|(asset, _)| *asset == asset_id as u64)
            .map(|(_, lots)| *lots)
            .unwrap_or(0)
    }
}

pub struct HgridHarness {
    pub ctx: SdkLocalnetContext,
    pub exchange: Exchange,
    pub builder: Builder,
    next_owner: u32,
}

impl Default for HgridHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl HgridHarness {
    pub fn new() -> Self {
        let fixture = default_sdk_localnet_fixture().unwrap();
        let program_paths = find_sdk_localnet_program_paths()
            .expect("set PHOENIX_MAINNET_BPF_PROGRAMS=1 to load the Phoenix programs");
        let mut ctx = SdkLocalnetContext::new_with_programs(
            fixture,
            program_paths,
            [
                SdkLocalnetProgram::new(HGRID_PROGRAM_ID, deploy_path("hgrid")),
                SdkLocalnetProgram::new(probe::ID, deploy_path("probe")),
            ],
        );
        ctx.execute_setup();

        let addresses = ctx.fixture.addresses.clone();
        let exchange = Exchange {
            canonical_mint: ctx.phoenix_collateral_mint(),
            global_vault: parse_pubkey(&addresses.global_vault).unwrap(),
            perp_asset_map: parse_pubkey(&addresses.perp_asset_map).unwrap(),
            withdraw_queue: parse_pubkey(&addresses.withdraw_queue).unwrap(),
            global_trader_index: addresses
                .global_trader_index
                .iter()
                .map(|key| parse_pubkey(key).unwrap())
                .collect(),
            active_trader_buffer: addresses
                .active_trader_buffer
                .iter()
                .map(|key| parse_pubkey(key).unwrap())
                .collect(),
        };

        let actor = ctx.setup_flight_builder(BUILDER, FLIGHT_MAX_FEE_CAP_BPS, BUILDER_FEE_BPS);
        let authority = parse_pubkey(&actor.pubkey).unwrap();
        let builder = Builder {
            authority,
            trader: parse_pubkey(&actor.trader_account).unwrap(),
            state: phoenix_cpi::flight_builder_state_address(&authority),
        };

        let mut harness = Self {
            ctx,
            exchange,
            builder,
            next_owner: 0,
        };
        harness.use_mainnet_usdc();
        harness
    }

    /// Moves the fixture's fake USDC mint to the mainnet USDC address and repoints Ember at it.
    fn use_mainnet_usdc(&mut self) {
        let fake_usdc = self.ctx.fake_usdc_mint();

        let mint = self.ctx.svm.get_account(&fake_usdc).unwrap();
        self.ctx.svm.set_account(USDC_MINT, mint).unwrap();

        for address in [EMBER_STATE, EMBER_VAULT] {
            let mut account = self.ctx.svm.get_account(&address).unwrap();
            let replaced = replace_key(&mut account.data, &fake_usdc, &USDC_MINT);
            assert!(replaced > 0, "{address} does not reference the fake USDC mint");
            self.ctx.svm.set_account(address, account).unwrap();
        }
    }

    pub fn flight_global_state_exists(&self) -> bool {
        self.account_exists(&FLIGHT_GLOBAL_STATE)
    }

    pub fn account_exists(&self, address: &Pubkey) -> bool {
        self.ctx
            .svm
            .get_account(address)
            .is_some_and(|account| account.lamports > 0)
    }

    pub fn lamports(&self, address: &Pubkey) -> u64 {
        self.ctx
            .svm
            .get_account(address)
            .map(|account| account.lamports)
            .unwrap_or(0)
    }

    pub fn data_len(&self, address: &Pubkey) -> usize {
        self.ctx
            .svm
            .get_account(address)
            .map(|account| account.data.len())
            .unwrap_or(0)
    }

    /// A new wallet with 100 SOL; its probe PDA gets USDC and canonical ATAs.
    pub fn owner(&mut self) -> Owner {
        self.next_owner += 1;
        let seed = format!("hgrid-owner-{}", self.next_owner);
        let key = self.ctx.add_signer(&seed, 100_000_000_000);
        let authority = probe_authority(&key);

        let payer = self.ctx.signer_pubkey("payer");
        let create_ata = |mint: Pubkey| Instruction {
            program_id: ASSOCIATED_TOKEN_PROGRAM,
            accounts: vec![
                AccountMeta::new(payer, true),
                AccountMeta::new(ata(&authority, &mint), false),
                AccountMeta::new_readonly(authority, false),
                AccountMeta::new_readonly(mint, false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM, false),
                AccountMeta::new_readonly(TOKEN_PROGRAM, false),
            ],
            data: vec![1],
        };
        let canonical = self.exchange.canonical_mint;
        self.ctx.send_instructions(
            vec![create_ata(USDC_MINT), create_ata(canonical)],
            "payer",
            "create-owner-atas",
        );

        Owner {
            seed,
            key,
            authority,
            cross: trader_address(&authority, 0),
        }
    }

    /// Mints USDC with the fixture payer, which is the fake (now mainnet-addressed) mint authority.
    pub fn mint_usdc(&mut self, token_account: &Pubkey, amount: u64) {
        let mut data = vec![7];
        data.extend_from_slice(&amount.to_le_bytes());
        self.ctx.send_instructions(
            vec![Instruction {
                program_id: TOKEN_PROGRAM,
                accounts: vec![
                    AccountMeta::new(USDC_MINT, false),
                    AccountMeta::new(*token_account, false),
                    AccountMeta::new_readonly(self.ctx.signer_pubkey("payer"), true),
                ],
                data,
            }],
            "payer",
            "mint-usdc",
        );
    }

    /// Sends `instructions` after a 1.4M CU budget, with `payer_seed` paying.
    pub fn send(
        &mut self,
        instructions: &[Instruction],
        payer_seed: &str,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let mut all = vec![compute_budget_ix(1_400_000)];
        all.extend_from_slice(instructions);
        self.ctx.try_send_instructions_with_metadata(all, payer_seed)
    }

    /// Serialized size of the transaction `send` would build, in bytes.
    pub fn transaction_size(&self, instructions: &[Instruction], payer: &Pubkey) -> usize {
        use solana_message_size::size;
        let mut all = vec![compute_budget_ix(1_400_000)];
        all.extend_from_slice(instructions);
        size(&all, payer)
    }

    pub fn trader(&self, address: &Pubkey) -> TraderView {
        let account = self.ctx.svm.get_account(address).expect("trader account");
        let data = &account.data;
        let header = phoenix_cpi::Trader::parse(data).unwrap();
        let read_u64 = |offset: usize| u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
        let len = read_u64(224) as usize;
        let positions = (0..len)
            .map(|i| {
                let entry = 240 + 40 * i;
                (read_u64(entry), read_u64(entry + 8) as i64)
            })
            .filter(|(asset, _)| *asset < 0xFF00_0000)
            .collect();

        TraderView {
            header,
            positions,
            data_len: data.len(),
            lamports: account.lamports,
        }
    }

    pub fn builder_collateral(&self) -> i64 {
        self.trader(&self.builder.trader).header.quote_lot_collateral
    }

    pub fn market(&self, symbol: &str) -> Market {
        let market = self.ctx.market(symbol);
        Market {
            orderbook: parse_pubkey(&market.orderbook).unwrap(),
            spline_collection: parse_pubkey(&market.spline).unwrap(),
            asset_id: self.asset_id(symbol),
        }
    }

    /// Phoenix numbers markets in fixture order.
    pub fn asset_id(&self, symbol: &str) -> u32 {
        self.ctx
            .fixture
            .markets
            .iter()
            .position(|market| market.symbol == symbol)
            .unwrap() as u32
    }

    pub fn price_ticks(&self, symbol: &str, usd: f64) -> u64 {
        let quote_decimals = self.ctx.fixture_mint("fakeUsdc").decimals;
        self.ctx.market(symbol).price_usd_to_ticks(usd, quote_decimals)
    }

    pub fn move_price(&mut self, symbol: &str, usd: f64) {
        self.ctx.move_market_price_usd(symbol, usd);
    }

    /// Number of resting bids and asks on the orderbook (spline liquidity excluded).
    pub fn book_depth(&self, symbol: &str) -> (usize, usize) {
        let data = self.ctx.account_data(&self.market(symbol).orderbook);
        // the zero-copy view needs 8-byte alignment
        let mut aligned = vec![0u64; data.len().div_ceil(8)];
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut aligned);
        bytes[..data.len()].copy_from_slice(&data);
        let book = phoenix_rise_accounts::orderbook::Orderbook::try_from_account_bytes(&bytes[..data.len()])
            .unwrap();
        (book.num_bids(), book.num_asks())
    }

    /// The fixture taker crosses the book with an IOC of `lots` at any price.
    pub fn taker_market_order(
        &mut self,
        symbol: &str,
        side: PhoenixSide,
        lots: u64,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.taker_ioc(symbol, side, lots, None)
    }

    /// The fixture taker's IOC of `lots`, capped at `price_ticks` when given.
    pub fn taker_ioc(
        &mut self,
        symbol: &str,
        side: PhoenixSide,
        lots: u64,
        price_ticks: Option<u64>,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let taker = self.ctx.actor(TAKER);
        let trader = parse_pubkey(&taker.pubkey).unwrap();
        let trader_account = parse_pubkey(&taker.trader_account).unwrap();
        let market = self.market(symbol);
        let tail = self.exchange.tail();
        let packet = OrderPacket::ImmediateOrCancel {
            side,
            price_in_ticks: price_ticks,
            num_base_lots: lots,
            num_quote_lots: None,
            min_base_lots_to_fill: 0,
            min_quote_lots_to_fill: 0,
            self_trade_behavior: PhoenixSelfTradeBehavior::Abort,
            match_limit: None,
            client_order_id: 0,
            last_valid_slot: None,
            order_flags: 0,
            cancel_existing: false,
        };
        let order = ix::place_order(
            &ix::MarketKeys {
                trader: &trader,
                trader_account: &trader_account,
                perp_asset_map: &self.exchange.perp_asset_map,
                tail: &tail,
                orderbook: &market.orderbook,
                spline_collection: &market.spline_collection,
            },
            &packet,
        )
        .unwrap();
        let all = vec![compute_budget_ix(1_400_000), order];
        self.ctx.try_send_instructions_with_metadata(all, &taker.seed)
    }

    /// Replays the fixture's capability-enabling instruction (an exchange admin action) for
    /// `trader_account`, as Phoenix onboarding does for a fixture actor.
    pub fn enable_capabilities(&mut self, trader_account: &Pubkey) {
        let taker_trader = self.ctx.actor_trader(TAKER);
        let mut enable = self.fixture_instruction("enableTaker0TraderCapabilities");
        for meta in &mut enable.accounts {
            if meta.pubkey == taker_trader {
                meta.pubkey = *trader_account;
            }
        }
        self.ctx
            .send_instructions(vec![enable], "payer", "enable-capabilities");
    }

    pub fn fixture_instruction(&self, name: &str) -> Instruction {
        let instruction = self
            .ctx
            .fixture
            .setup_transactions
            .iter()
            .flat_map(|transaction| &transaction.instructions)
            .find(|instruction| instruction.name == name)
            .unwrap_or_else(|| panic!("missing fixture instruction {name}"));
        decode_fixture_instruction(instruction).unwrap()
    }

    // Probe instructions

    fn with_tail(&self, mut instruction: Instruction) -> Instruction {
        instruction.accounts.extend(
            self.exchange
                .tail()
                .into_iter()
                .map(|key| AccountMeta::new(key, false)),
        );
        instruction
    }

    pub fn probe_register_ix(&self, owner: &Owner, idx: u8, max_positions: u32) -> Instruction {
        let accounts = probe::accounts::Register {
            owner: owner.key,
            authority: owner.authority,
            trader_account: owner.trader(idx),
            phoenix_program: PHOENIX_PROGRAM_ID,
            log_authority: PHOENIX_LOG_AUTHORITY,
            global_config: PHOENIX_GLOBAL_CONFIGURATION,
            system_program: SYSTEM_PROGRAM,
        };
        if idx == 0 {
            program_ix(probe::ID, accounts, probe::instruction::Init { max_positions })
        } else {
            program_ix(probe::ID, accounts, probe::instruction::RegisterChild { idx })
        }
    }

    /// Mints `amount` USDC into the owner's PDA ATA and deposits it into the cross account.
    pub fn probe_deposit_ix(&mut self, owner: &Owner, amount: u64) -> Instruction {
        self.mint_usdc(&ata(&owner.authority, &USDC_MINT), amount);
        self.with_tail(program_ix(
            probe::ID,
            probe::accounts::Deposit {
                owner: owner.key,
                authority: owner.authority,
                trader_account: owner.cross,
                phoenix_program: PHOENIX_PROGRAM_ID,
                log_authority: PHOENIX_LOG_AUTHORITY,
                global_config: PHOENIX_GLOBAL_CONFIGURATION,
                ember_program: EMBER_PROGRAM_ID,
                ember_state: EMBER_STATE,
                usdc_mint: USDC_MINT,
                canonical_mint: self.exchange.canonical_mint,
                authority_usdc: ata(&owner.authority, &USDC_MINT),
                authority_canonical: ata(&owner.authority, &self.exchange.canonical_mint),
                ember_vault: EMBER_VAULT,
                global_vault: self.exchange.global_vault,
                token_program: TOKEN_PROGRAM,
            },
            probe::instruction::Deposit { amount },
        ))
    }

    fn pair_accounts(&self, owner: &Owner, idx: u8) -> probe::accounts::Pair {
        probe::accounts::Pair {
            owner: owner.key,
            authority: owner.authority,
            parent_trader: owner.cross,
            trader_account: owner.child(idx),
            perp_asset_map: self.exchange.perp_asset_map,
            phoenix_program: PHOENIX_PROGRAM_ID,
            log_authority: PHOENIX_LOG_AUTHORITY,
            global_config: PHOENIX_GLOBAL_CONFIGURATION,
        }
    }

    pub fn probe_sync_ix(&self, owner: &Owner, idx: u8) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.pair_accounts(owner, idx),
            probe::instruction::Sync { idx },
        ))
    }

    pub fn probe_transfer_ix(&self, owner: &Owner, idx: u8, amount: u64) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.pair_accounts(owner, idx),
            probe::instruction::Transfer { idx, amount },
        ))
    }

    pub fn probe_sweep_ix(&self, owner: &Owner, idx: u8) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.pair_accounts(owner, idx),
            probe::instruction::Sweep { idx },
        ))
    }

    fn trade_accounts(&self, owner: &Owner, idx: u8, symbol: &str) -> probe::accounts::Trade {
        let market = self.market(symbol);
        probe::accounts::Trade {
            owner: owner.key,
            authority: owner.authority,
            trader_account: owner.trader(idx),
            perp_asset_map: self.exchange.perp_asset_map,
            orderbook: market.orderbook,
            spline_collection: market.spline_collection,
            phoenix_program: PHOENIX_PROGRAM_ID,
            log_authority: PHOENIX_LOG_AUTHORITY,
            global_config: PHOENIX_GLOBAL_CONFIGURATION,
            hawkeye_program: HAWKEYE_PROGRAM_ID,
            flight_program: FLIGHT_PROGRAM_ID,
            flight_global_state: FLIGHT_GLOBAL_STATE,
            builder_authority: self.builder.authority,
            builder_trader: self.builder.trader,
            builder_state: self.builder.state,
        }
    }

    pub fn probe_place_direct_ix(
        &self,
        owner: &Owner,
        idx: u8,
        symbol: &str,
        side: PhoenixSide,
        price_ticks: u64,
        lots: u64,
        post_only: bool,
    ) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.trade_accounts(owner, idx, symbol),
            probe::instruction::PlaceDirect {
                idx,
                order_side: side_u8(side),
                price_ticks,
                lots,
                post_only,
            },
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn probe_place_via_flight_ix(
        &self,
        owner: &Owner,
        idx: u8,
        symbol: &str,
        side: PhoenixSide,
        price_ticks: u64,
        lots: u64,
        post_only: bool,
        fee_bps: Option<u64>,
    ) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.trade_accounts(owner, idx, symbol),
            probe::instruction::PlaceViaFlight {
                idx,
                order_side: side_u8(side),
                price_ticks,
                lots,
                post_only,
                fee_bps,
            },
        ))
    }

    pub fn probe_place_many_via_flight_ix(
        &self,
        owner: &Owner,
        idx: u8,
        symbol: &str,
        orders: Vec<(PhoenixSide, u64, u64)>,
        fee_bps: u64,
    ) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.trade_accounts(owner, idx, symbol),
            probe::instruction::PlaceManyViaFlight {
                idx,
                orders: orders
                    .into_iter()
                    .map(|(side, price_ticks, lots)| probe::ProbeOrder {
                        side: side_u8(side),
                        price_ticks,
                        lots,
                    })
                    .collect(),
                fee_bps,
            },
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn probe_ioc_via_flight_ix(
        &self,
        owner: &Owner,
        idx: u8,
        symbol: &str,
        side: PhoenixSide,
        worst_price_ticks: u64,
        lots: u64,
        fee_bps: u64,
        reduce_only: bool,
    ) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.trade_accounts(owner, idx, symbol),
            probe::instruction::IocViaFlight {
                idx,
                order_side: side_u8(side),
                worst_price_ticks,
                lots,
                fee_bps,
                reduce_only,
            },
        ))
    }

    pub fn probe_cancel_all_ix(&self, owner: &Owner, idx: u8, symbol: &str) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.trade_accounts(owner, idx, symbol),
            probe::instruction::CancelAll { idx },
        ))
    }

    fn conditional_accounts(&self, owner: &Owner, idx: u8, symbol: &str) -> probe::accounts::Conditional {
        let market = self.market(symbol);
        let trader_account = owner.trader(idx);
        probe::accounts::Conditional {
            owner: owner.key,
            authority: owner.authority,
            trader_account,
            conditional_orders: conditional_orders_address(&trader_account),
            perp_asset_map: self.exchange.perp_asset_map,
            orderbook: market.orderbook,
            spline_collection: market.spline_collection,
            phoenix_program: PHOENIX_PROGRAM_ID,
            log_authority: PHOENIX_LOG_AUTHORITY,
            global_config: PHOENIX_GLOBAL_CONFIGURATION,
            system_program: SYSTEM_PROGRAM,
        }
    }

    pub fn probe_create_conditional_ix(&self, owner: &Owner, idx: u8, capacity: u8) -> Instruction {
        program_ix(
            probe::ID,
            self.conditional_accounts(owner, idx, SOL),
            probe::instruction::CreateConditional { idx, capacity },
        )
    }

    /// `(trigger, execution)` pairs; a zero trigger leaves that side out.
    pub fn probe_place_conditional_ix(
        &self,
        owner: &Owner,
        idx: u8,
        symbol: &str,
        trade_side: PhoenixSide,
        less: (u64, u64),
        greater: (u64, u64),
    ) -> Instruction {
        self.with_tail(program_ix(
            probe::ID,
            self.conditional_accounts(owner, idx, symbol),
            probe::instruction::PlaceConditional {
                idx,
                asset_id: self.asset_id(symbol),
                trade_side: side_u8(trade_side),
                less_trigger_ticks: less.0,
                less_execution_ticks: less.1,
                greater_trigger_ticks: greater.0,
                greater_execution_ticks: greater.1,
            },
        ))
    }

    pub fn probe_read_position_ix(&self, owner: &Owner, idx: u8, asset_id: u32, mode: u8) -> Instruction {
        program_ix(
            probe::ID,
            probe::accounts::Read {
                owner: owner.key,
                trader_account: owner.trader(idx),
            },
            probe::instruction::ReadPosition {
                idx,
                asset_id,
                mode,
            },
        )
    }

    /// Registers the owner's cross account (32 positions) and deposits `usdc`.
    pub fn onboard(&mut self, owner: &Owner, usdc: u64) -> Result<(), FailedTransactionMetadata> {
        let register = self.probe_register_ix(owner, 0, 32);
        self.send(&[register], &owner.seed)?;
        let deposit = self.probe_deposit_ix(owner, usdc);
        self.send(&[deposit], &owner.seed)?;
        Ok(())
    }
}

pub fn side_u8(side: PhoenixSide) -> u8 {
    match side {
        PhoenixSide::Bid => 0,
        PhoenixSide::Ask => 1,
    }
}

/// Program logs joined, for asserting on and printing.
pub fn logs(result: &Result<TransactionMetadata, FailedTransactionMetadata>) -> String {
    match result {
        Ok(meta) => meta.logs.join("\n"),
        Err(failed) => format!("ERR {:?}\n{}", failed.err, failed.meta.logs.join("\n")),
    }
}

pub fn compute_units(result: &Result<TransactionMetadata, FailedTransactionMetadata>) -> u64 {
    match result {
        Ok(meta) => meta.compute_units_consumed,
        Err(failed) => failed.meta.compute_units_consumed,
    }
}

fn replace_key(data: &mut [u8], from: &Pubkey, to: &Pubkey) -> usize {
    let mut replaced = 0;
    let mut offset = 0;
    while offset + 32 <= data.len() {
        if data[offset..offset + 32] == from.to_bytes() {
            data[offset..offset + 32].copy_from_slice(&to.to_bytes());
            replaced += 1;
            offset += 32;
        } else {
            offset += 1;
        }
    }
    replaced
}

/// Legacy transaction size without building a signed transaction.
mod solana_message_size {
    use super::*;

    fn shortvec_len(n: usize) -> usize {
        match n {
            0..=0x7f => 1,
            0x80..=0x3fff => 2,
            _ => 3,
        }
    }

    pub fn size(instructions: &[Instruction], payer: &Pubkey) -> usize {
        let mut keys: Vec<(Pubkey, bool)> = vec![(*payer, true)];
        for ix in instructions {
            for meta in &ix.accounts {
                match keys.iter_mut().find(|(key, _)| *key == meta.pubkey) {
                    Some(entry) => entry.1 |= meta.is_signer,
                    None => keys.push((meta.pubkey, meta.is_signer)),
                }
            }
            if !keys.iter().any(|(key, _)| *key == ix.program_id) {
                keys.push((ix.program_id, false));
            }
        }
        let signers = keys.iter().filter(|(_, signer)| *signer).count();
        let mut size = shortvec_len(signers) + 64 * signers;
        size += 3 + shortvec_len(keys.len()) + 32 * keys.len() + 32;
        size += shortvec_len(instructions.len());
        for ix in instructions {
            size += 1
                + shortvec_len(ix.accounts.len())
                + ix.accounts.len()
                + shortvec_len(ix.data.len())
                + ix.data.len();
        }
        size
    }
}

impl HgridHarness {
    /// A funded owner (cross account with `usdc`) and child `idx` registered, synced and holding
    /// `margin` quote lots.
    pub fn owner_with_child(&mut self, usdc: u64, idx: u8, margin: u64) -> Owner {
        let owner = self.owner();
        self.onboard(&owner, usdc).expect("onboard");
        let register = self.probe_register_ix(&owner, idx, 1);
        let sync = self.probe_sync_ix(&owner, idx);
        let transfer = self.probe_transfer_ix(&owner, idx, margin);
        let result = self.send(&[register, sync, transfer], &owner.seed);
        assert!(result.is_ok(), "child setup: {}", logs(&result));
        owner
    }

    /// Lines of the logs that came from `msg!` in the probe or Phoenix.
    pub fn program_logs(result: &Result<TransactionMetadata, FailedTransactionMetadata>) -> Vec<String> {
        let all = match result {
            Ok(meta) => &meta.logs,
            Err(failed) => &failed.meta.logs,
        };
        all.iter()
            .filter(|line| line.starts_with("Program log:"))
            .cloned()
            .collect()
    }
}

impl HgridHarness {
    /// Phoenix `execute_conditional_orders`, reverse-engineered against the mainnet binary: the
    /// signer must be the market authority (the fixture payer); data is
    /// `[conditional_order_index: u8, trigger: u8]` with trigger 1 = the `less` side
    /// (0 = `greater`). The account at index 2 of the group is accepted as the orderbook; its
    /// exact role is unknown.
    pub fn execute_conditional_ix(&self, trader_account: &Pubkey, symbol: &str, index: u8, less: bool) -> Instruction {
        let market = self.market(symbol);
        let mut accounts = vec![
            AccountMeta::new_readonly(PHOENIX_PROGRAM_ID, false),
            AccountMeta::new_readonly(PHOENIX_LOG_AUTHORITY, false),
            AccountMeta::new(PHOENIX_GLOBAL_CONFIGURATION, false),
            AccountMeta::new(self.ctx.signer_pubkey("payer"), true),
            AccountMeta::new(market.orderbook, false),
            AccountMeta::new(*trader_account, false),
            AccountMeta::new(self.exchange.perp_asset_map, false),
        ];
        accounts.extend(self.exchange.tail().into_iter().map(|key| AccountMeta::new(key, false)));
        accounts.extend([
            AccountMeta::new(market.orderbook, false),
            AccountMeta::new(market.spline_collection, false),
            AccountMeta::new(conditional_orders_address(trader_account), false),
        ]);
        let mut data = vec![0x65, 0xd6, 0x6e, 0x00, 0xbe, 0xe2, 0xb1, 0xec];
        data.extend([index, less as u8]);
        Instruction {
            program_id: PHOENIX_PROGRAM_ID,
            accounts,
            data,
        }
    }
}

impl HgridHarness {
    /// Advances `slots` and refreshes the SOL oracle and spline at `sol_usd`, so margin checks
    /// don't hit a stale mark.
    pub fn warp(&mut self, slots: u64, sol_usd: f64) {
        let slot = self.ctx.svm.get_sysvar::<anchor_lang::prelude::Clock>().slot;
        self.ctx.svm.warp_to_slot(slot + slots);
        self.move_price(SOL, sol_usd);
    }

    /// `virtual_quote_lot_position` of the trader's entry for `asset_id` (the position's cost).
    pub fn virtual_quote_lots(&self, trader_account: &Pubkey, asset_id: u32) -> i64 {
        let data = self.ctx.account_data(trader_account);
        let len = u64::from_le_bytes(data[224..232].try_into().unwrap()) as usize;
        (0..len)
            .map(|i| 240 + 40 * i)
            .find(|at| u64::from_le_bytes(data[*at..*at + 8].try_into().unwrap()) == asset_id as u64)
            .map(|at| i64::from_le_bytes(data[at + 16..at + 24].try_into().unwrap()))
            .unwrap_or(0)
    }
}

/// Deepest `invoke [n]` in the logs.
pub fn max_invoke_depth(result: &Result<TransactionMetadata, FailedTransactionMetadata>) -> u32 {
    let lines = match result {
        Ok(meta) => &meta.logs,
        Err(failed) => &failed.meta.logs,
    };
    lines
        .iter()
        .filter_map(|line| line.split("invoke [").nth(1))
        .filter_map(|rest| rest.trim_end_matches(']').parse().ok())
        .max()
        .unwrap_or(0)
}
