//! Phoenix instructions issued on behalf of a trader authority PDA.
use anchor_lang::{
    prelude::*,
    solana_program::{
        instruction::Instruction,
        program::{get_return_data, invoke_signed},
    },
};

use crate::{
    accounts::{global_trader_index_len, PhoenixMarket},
    constants::*,
    error::PhoenixCpiError,
    ix,
    orders::{
        parse_is_liquidatable, MatchingEngineResponse, OrderPacket, PhoenixCancelMode,
        PhoenixConditionalOrderCancel, PhoenixPositionConditionalOrder,
    },
    validate,
};

/// Phoenix instructions issued on behalf of `trader` (the authority PDA) on `trader_account`.
pub struct PhoenixCpi<'a, 'info> {
    pub phoenix_program: AccountInfo<'info>,
    pub log_authority: AccountInfo<'info>,
    pub global_config: AccountInfo<'info>,
    /// The trader authority, a PDA of the calling program.
    pub trader: AccountInfo<'info>,
    pub trader_account: AccountInfo<'info>,
    /// Global trader index and active trader buffer accounts, see
    /// [crate::PhoenixGlobalConfig::validate_trader_tail].
    pub tail: &'a [AccountInfo<'info>],
}

pub(crate) fn keys(infos: &[AccountInfo]) -> Vec<Pubkey> {
    infos.iter().map(|info| info.key()).collect()
}

pub(crate) fn invoke(
    instruction: &Instruction,
    infos: &[AccountInfo],
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    invoke_signed(instruction, infos, signer_seeds)?;
    Ok(())
}

impl<'a, 'info> PhoenixCpi<'a, 'info> {
    fn base_infos(&self) -> Vec<AccountInfo<'info>> {
        vec![
            self.phoenix_program.clone(),
            self.log_authority.clone(),
            self.global_config.clone(),
            self.trader.clone(),
            self.trader_account.clone(),
        ]
    }

    fn with(&self, extra: &[&AccountInfo<'info>], tail: bool) -> Vec<AccountInfo<'info>> {
        let mut infos = self.base_infos();
        infos.extend(extra.iter().map(|info| (*info).clone()));
        if tail {
            infos.extend(self.tail.iter().cloned());
        }
        infos
    }

    pub fn tail_keys(&self) -> Vec<Pubkey> {
        keys(self.tail)
    }

    fn market_storage(&self, market: &PhoenixMarket<'info>) -> MarketStorage {
        MarketStorage {
            trader: self.trader.key(),
            trader_account: self.trader_account.key(),
            perp_asset_map: market.perp_asset_map.key(),
            orderbook: market.orderbook.key(),
            spline_collection: market.spline_collection.key(),
            tail: self.tail_keys(),
        }
    }

    fn market_infos(&self, market: &PhoenixMarket<'info>) -> Vec<AccountInfo<'info>> {
        self.with(
            &[
                &market.perp_asset_map,
                &market.orderbook,
                &market.spline_collection,
            ],
            true,
        )
    }

    /// Registers `self.trader_account` as subaccount `subaccount_index` of `self.trader`.
    /// Phoenix only reads `trader`; `payer` funds the account.
    pub fn register_trader(
        &self,
        payer: &AccountInfo<'info>,
        system_program: &AccountInfo<'info>,
        subaccount_index: u8,
        max_positions: u32,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::register_trader(
            payer.key,
            self.trader.key,
            self.trader_account.key,
            subaccount_index,
            max_positions,
        )?;

        invoke(
            &instruction,
            &self.with(&[payer, system_program], false),
            signer_seeds,
        )
    }

    /// Copies the parent's capabilities onto the child, `self.trader_account`.
    pub fn sync_parent_to_child(
        &self,
        parent_trader_account: &AccountInfo<'info>,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let global_trader_index = &self.tail[..global_trader_index_len(self.tail)?];
        let instruction = ix::sync_parent_to_child(
            self.trader.key,
            parent_trader_account.key,
            self.trader_account.key,
            &keys(global_trader_index),
        );

        let mut infos = self.with(&[parent_trader_account], false);
        infos.extend(global_trader_index.iter().cloned());
        invoke(&instruction, &infos, signer_seeds)
    }

    /// Moves `amount` quote lots from the parent, `self.trader_account`, to `dst_trader_account`.
    pub fn transfer_collateral(
        &self,
        dst_trader_account: &AccountInfo<'info>,
        perp_asset_map: &AccountInfo<'info>,
        amount: u64,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::transfer_collateral(
            self.trader.key,
            self.trader_account.key,
            dst_trader_account.key,
            perp_asset_map.key,
            &self.tail_keys(),
            amount,
        );

        invoke(
            &instruction,
            &self.with(&[dst_trader_account, perp_asset_map], true),
            signer_seeds,
        )
    }

    /// Sweeps the child's (`self.trader_account`) whole collateral back to the parent.
    pub fn transfer_collateral_child_to_parent(
        &self,
        parent_trader_account: &AccountInfo<'info>,
        perp_asset_map: &AccountInfo<'info>,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::transfer_collateral_child_to_parent(
            self.trader.key,
            self.trader_account.key,
            parent_trader_account.key,
            perp_asset_map.key,
            &self.tail_keys(),
        );

        invoke(
            &instruction,
            &self.with(&[parent_trader_account, perp_asset_map], true),
            signer_seeds,
        )
    }

    /// Phoenix only reads `trader`; `payer` funds the conditional orders account.
    pub fn create_conditional_orders_account(
        &self,
        payer: &AccountInfo<'info>,
        conditional_orders: &AccountInfo<'info>,
        system_program: &AccountInfo<'info>,
        capacity: u8,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::create_conditional_orders_account(
            payer.key,
            self.trader.key,
            self.trader_account.key,
            conditional_orders.key,
            capacity,
        )?;

        invoke(
            &instruction,
            &self.with(&[payer, conditional_orders, system_program], false),
            signer_seeds,
        )
    }

    pub fn deposit_funds(
        &self,
        trader_token_account: &AccountInfo<'info>,
        global_vault: &AccountInfo<'info>,
        token_program: &AccountInfo<'info>,
        amount: u64,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::deposit_funds(
            self.trader.key,
            trader_token_account.key,
            self.trader_account.key,
            global_vault.key,
            token_program.key,
            &self.tail_keys(),
            amount,
        )?;

        invoke(
            &instruction,
            &self.with(&[trader_token_account, global_vault, token_program], true),
            signer_seeds,
        )
    }

    /// Either pays `amount` into `trader_token_account` now or queues it behind the
    /// exchange withdraw throttle.
    #[allow(clippy::too_many_arguments)]
    pub fn withdraw_funds(
        &self,
        perp_asset_map: &AccountInfo<'info>,
        global_vault: &AccountInfo<'info>,
        trader_token_account: &AccountInfo<'info>,
        token_program: &AccountInfo<'info>,
        withdraw_queue: &AccountInfo<'info>,
        amount: u64,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::withdraw_funds(
            self.trader.key,
            self.trader_account.key,
            perp_asset_map.key,
            global_vault.key,
            trader_token_account.key,
            token_program.key,
            &self.tail_keys(),
            withdraw_queue.key,
            amount,
        )?;

        invoke(
            &instruction,
            &self.with(
                &[
                    perp_asset_map,
                    global_vault,
                    trader_token_account,
                    token_program,
                    withdraw_queue,
                ],
                true,
            ),
            signer_seeds,
        )
    }

    /// Builds a Phoenix order instruction without invoking it, so Flight can wrap it.
    pub fn place_order_ix(
        &self,
        market: &PhoenixMarket<'info>,
        packet: &OrderPacket,
    ) -> Result<Instruction> {
        let storage = self.market_storage(market);
        ix::place_order(&storage.keys(), packet)
    }

    /// Every account a Phoenix market action on this trader needs, for wrapping CPIs.
    pub fn place_order_infos(&self, market: &PhoenixMarket<'info>) -> Vec<AccountInfo<'info>> {
        self.market_infos(market)
    }

    /// Places an order straight on Phoenix (no Flight) and returns its fill summary.
    pub fn place_order(
        &self,
        market: &PhoenixMarket<'info>,
        packet: &OrderPacket,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<MatchingEngineResponse> {
        let instruction = self.place_order_ix(market, packet)?;
        invoke(&instruction, &self.market_infos(market), signer_seeds)?;

        MatchingEngineResponse::from_return_data()
    }

    pub fn cancel_orders(
        &self,
        market: &PhoenixMarket<'info>,
        mode: &PhoenixCancelMode,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let storage = self.market_storage(market);
        let instruction = ix::cancel_orders(&storage.keys(), mode)?;

        invoke(&instruction, &self.market_infos(market), signer_seeds)
    }

    /// `payer` funds the account's growth when it is full, `trader` signs for the position.
    pub fn place_position_conditional_order(
        &self,
        market: &PhoenixMarket<'info>,
        payer: &AccountInfo<'info>,
        conditional_orders: &AccountInfo<'info>,
        system_program: &AccountInfo<'info>,
        order: &PhoenixPositionConditionalOrder,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let storage = self.market_storage(market);
        let instruction = ix::place_position_conditional_order(
            &storage.keys(),
            payer.key,
            conditional_orders.key,
            order.instruction_data()?,
        );

        let mut infos = self.market_infos(market);
        infos.extend([
            payer.clone(),
            conditional_orders.clone(),
            system_program.clone(),
        ]);
        invoke(&instruction, &infos, signer_seeds)
    }

    pub fn cancel_conditional_order(
        &self,
        orderbook: &AccountInfo<'info>,
        conditional_orders: &AccountInfo<'info>,
        cancel: &PhoenixConditionalOrderCancel,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let instruction = ix::cancel_conditional_order(
            self.trader.key,
            self.trader_account.key,
            orderbook.key,
            conditional_orders.key,
            cancel.instruction_data()?,
        );

        invoke(
            &instruction,
            &self.with(&[orderbook, conditional_orders], false),
            signer_seeds,
        )
    }

    /// Hawkeye margin view of the trader account at current marks.
    pub fn is_liquidatable(
        &self,
        hawkeye_program: &AccountInfo<'info>,
        perp_asset_map: &AccountInfo<'info>,
    ) -> Result<bool> {
        let instruction = ix::hawkeye_view_margin(
            &self.tail_keys(),
            perp_asset_map.key,
            self.trader_account.key,
        );

        let mut infos = self.with(&[hawkeye_program, perp_asset_map], true);
        infos.retain(|info| info.key != self.trader.key);
        invoke(&instruction, &infos, &[])?;

        let (program_id, data) =
            get_return_data().ok_or(PhoenixCpiError::PhoenixReturnDataInvalid)?;
        validate!(
            program_id == HAWKEYE_PROGRAM_ID,
            PhoenixCpiError::PhoenixReturnDataInvalid
        )?;

        parse_is_liquidatable(&data)
    }
}

struct MarketStorage {
    trader: Pubkey,
    trader_account: Pubkey,
    perp_asset_map: Pubkey,
    orderbook: Pubkey,
    spline_collection: Pubkey,
    tail: Vec<Pubkey>,
}

impl MarketStorage {
    fn keys(&self) -> ix::MarketKeys<'_> {
        ix::MarketKeys {
            trader: &self.trader,
            trader_account: &self.trader_account,
            perp_asset_map: &self.perp_asset_map,
            tail: &self.tail,
            orderbook: &self.orderbook,
            spline_collection: &self.spline_collection,
        }
    }
}
