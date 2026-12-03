//! Phase 1 spike program. Every instruction signs as the PDA `["probe", owner]`, which is the
//! Phoenix trader authority of its cross account (subaccount 0) and its isolated children.
//! Phoenix's trader index and active trader buffer come as remaining accounts (the tail).
//!
//! Throwaway: no validation beyond what Phoenix and Flight do themselves.
use anchor_lang::{prelude::*, solana_program::program::get_return_data};
use phoenix_cpi::{
    ember::EmberCpi,
    flight::{self, FlightAccounts},
    MatchingEngineResponse, OrderPacket, PhoenixCancelMode, PhoenixConditionalSize, PhoenixCpi,
    PhoenixMarket, PhoenixPositionConditionalOrder, PhoenixSide, PhoenixTriggerKind,
    PhoenixTriggerOrder,
};

declare_id!("HjVxffDGyGuuuEz7ts2DwBXnYNVGdxMAwTjPq7rsKGwN");

pub const PROBE_SEED: &[u8] = b"probe";

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct ProbeOrder {
    /// 0 = bid, 1 = ask
    pub side: u8,
    pub price_ticks: u64,
    pub lots: u64,
}

fn side(side: u8) -> PhoenixSide {
    if side == 0 {
        PhoenixSide::Bid
    } else {
        PhoenixSide::Ask
    }
}

macro_rules! seeds {
    ($ctx:expr) => {
        &[&[
            PROBE_SEED,
            $ctx.accounts.owner.key.as_ref(),
            &[$ctx.bumps.authority],
        ][..]][..]
    };
}

#[program]
pub mod probe {
    use super::*;

    /// Registers the cross trader (subaccount 0).
    pub fn init<'info>(ctx: Context<'info, Register<'info>>, max_positions: u32) -> Result<()> {
        let cpi = ctx.accounts.cpi(&[]);
        cpi.register_trader(
            &ctx.accounts.owner.to_account_info(),
            &ctx.accounts.system_program.to_account_info(),
            0,
            max_positions,
            seeds!(ctx),
        )
    }

    /// Registers isolated child `idx` with one position.
    pub fn register_child<'info>(ctx: Context<'info, Register<'info>>, idx: u8) -> Result<()> {
        let cpi = ctx.accounts.cpi(&[]);
        cpi.register_trader(
            &ctx.accounts.owner.to_account_info(),
            &ctx.accounts.system_program.to_account_info(),
            idx,
            1,
            seeds!(ctx),
        )
    }

    /// Wraps `amount` USDC already in the PDA's USDC ATA and deposits it into the cross account.
    pub fn deposit<'info>(ctx: Context<'info, Deposit<'info>>, amount: u64) -> Result<()> {
        let a = &ctx.accounts;
        EmberCpi {
            ember_program: a.ember_program.to_account_info(),
            trader: a.authority.to_account_info(),
            ember_state: a.ember_state.to_account_info(),
            usdc_mint: a.usdc_mint.to_account_info(),
            canonical_mint: a.canonical_mint.to_account_info(),
            trader_usdc_account: a.authority_usdc.to_account_info(),
            trader_canonical_account: a.authority_canonical.to_account_info(),
            ember_vault: a.ember_vault.to_account_info(),
            token_program: a.token_program.to_account_info(),
        }
        .deposit(amount, seeds!(ctx))?;

        PhoenixCpi {
            phoenix_program: a.phoenix_program.to_account_info(),
            log_authority: a.log_authority.to_account_info(),
            global_config: a.global_config.to_account_info(),
            trader: a.authority.to_account_info(),
            trader_account: a.trader_account.to_account_info(),
            tail: ctx.remaining_accounts,
        }
        .deposit_funds(
            &a.authority_canonical.to_account_info(),
            &a.global_vault.to_account_info(),
            &a.token_program.to_account_info(),
            amount,
            seeds!(ctx),
        )
    }

    /// `sync_parent_to_child` onto child `trader_account`.
    pub fn sync<'info>(ctx: Context<'info, Pair<'info>>, idx: u8) -> Result<()> {
        msg!("sync child {}", idx);
        let cpi = ctx.accounts.cpi(ctx.remaining_accounts);
        cpi.sync_parent_to_child(&ctx.accounts.parent_trader.to_account_info(), seeds!(ctx))
    }

    /// `transfer_collateral` of `amount` quote lots from the parent to child `trader_account`.
    pub fn transfer<'info>(ctx: Context<'info, Pair<'info>>, idx: u8, amount: u64) -> Result<()> {
        msg!("transfer {} to child {}", amount, idx);
        let a = &ctx.accounts;
        let cpi = PhoenixCpi {
            trader_account: a.parent_trader.to_account_info(),
            ..a.cpi(ctx.remaining_accounts)
        };
        cpi.transfer_collateral(
            &a.trader_account.to_account_info(),
            &a.perp_asset_map.to_account_info(),
            amount,
            seeds!(ctx),
        )
    }

    /// `transfer_collateral_child_to_parent` from child `trader_account`.
    pub fn sweep<'info>(ctx: Context<'info, Pair<'info>>, idx: u8) -> Result<()> {
        msg!("sweep child {}", idx);
        let cpi = ctx.accounts.cpi(ctx.remaining_accounts);
        cpi.transfer_collateral_child_to_parent(
            &ctx.accounts.parent_trader.to_account_info(),
            &ctx.accounts.perp_asset_map.to_account_info(),
            seeds!(ctx),
        )
    }

    /// A limit order straight on Phoenix, post-only (no slide) or plain limit.
    pub fn place_direct<'info>(
        ctx: Context<'info, Trade<'info>>,
        idx: u8,
        order_side: u8,
        price_ticks: u64,
        lots: u64,
        post_only: bool,
    ) -> Result<()> {
        msg!("place_direct on {}", idx);
        let packet = limit_packet(order_side, price_ticks, lots, post_only, idx as u128);
        let response = ctx.accounts.cpi(ctx.remaining_accounts).place_order(
            &ctx.accounts.market(),
            &packet,
            seeds!(ctx),
        )?;
        log_response(&response);
        Ok(())
    }

    /// A limit order through Flight. `fee_bps = Some` uses `proxy_instruction_with_fee_override`,
    /// `None` plain `proxy_instruction`.
    pub fn place_via_flight<'info>(
        ctx: Context<'info, Trade<'info>>,
        idx: u8,
        order_side: u8,
        price_ticks: u64,
        lots: u64,
        post_only: bool,
        fee_bps: Option<u64>,
    ) -> Result<()> {
        msg!("place_via_flight on {}", idx);
        let packet = limit_packet(order_side, price_ticks, lots, post_only, idx as u128);
        ctx.accounts
            .flight_order(ctx.remaining_accounts, &packet, fee_bps, seeds!(ctx))?;
        log_return_data();
        Ok(())
    }

    /// Several post-only orders through Flight in one instruction, as `place_orders` will.
    pub fn place_many_via_flight<'info>(
        ctx: Context<'info, Trade<'info>>,
        idx: u8,
        orders: Vec<ProbeOrder>,
        fee_bps: u64,
    ) -> Result<()> {
        msg!("place_many_via_flight {} on {}", orders.len(), idx);
        for (level, order) in orders.iter().enumerate() {
            let packet = limit_packet(order.side, order.price_ticks, order.lots, true, level as u128);
            ctx.accounts
                .flight_order(ctx.remaining_accounts, &packet, Some(fee_bps), seeds!(ctx))?;
        }
        Ok(())
    }

    /// An IOC through Flight that must fill `lots` completely, capped at `worst_price_ticks`.
    pub fn ioc_via_flight<'info>(
        ctx: Context<'info, Trade<'info>>,
        idx: u8,
        order_side: u8,
        worst_price_ticks: u64,
        lots: u64,
        fee_bps: u64,
        reduce_only: bool,
    ) -> Result<()> {
        msg!("ioc_via_flight on {}", idx);
        let packet = OrderPacket::ioc(side(order_side), worst_price_ticks, lots, lots, reduce_only);
        ctx.accounts
            .flight_order(ctx.remaining_accounts, &packet, Some(fee_bps), seeds!(ctx))?;
        log_return_data();
        Ok(())
    }

    pub fn create_conditional<'info>(
        ctx: Context<'info, Conditional<'info>>,
        idx: u8,
        capacity: u8,
    ) -> Result<()> {
        msg!("create_conditional on {}", idx);
        let a = &ctx.accounts;
        a.cpi(ctx.remaining_accounts).create_conditional_orders_account(
            &a.owner.to_account_info(),
            &a.conditional_orders.to_account_info(),
            &a.system_program.to_account_info(),
            capacity,
            seeds!(ctx),
        )
    }

    /// A position conditional order for 100% of the position; a trigger of 0 is left out.
    #[allow(clippy::too_many_arguments)]
    pub fn place_conditional<'info>(
        ctx: Context<'info, Conditional<'info>>,
        idx: u8,
        asset_id: u32,
        trade_side: u8,
        less_trigger_ticks: u64,
        less_execution_ticks: u64,
        greater_trigger_ticks: u64,
        greater_execution_ticks: u64,
    ) -> Result<()> {
        msg!("place_conditional on {}", idx);
        let trigger = |trigger_price_in_ticks: u64, execution_price_in_ticks: u64| {
            (trigger_price_in_ticks != 0).then_some(PhoenixTriggerOrder {
                trade_side: side(trade_side),
                kind: PhoenixTriggerKind::Ioc,
                trigger_price_in_ticks,
                execution_price_in_ticks,
            })
        };
        let order = PhoenixPositionConditionalOrder {
            asset_id,
            greater: trigger(greater_trigger_ticks, greater_execution_ticks),
            less: trigger(less_trigger_ticks, less_execution_ticks),
            size: PhoenixConditionalSize::Percent(100),
        };
        let a = &ctx.accounts;
        a.cpi(ctx.remaining_accounts).place_position_conditional_order(
            &PhoenixMarket {
                perp_asset_map: a.perp_asset_map.to_account_info(),
                orderbook: a.orderbook.to_account_info(),
                spline_collection: a.spline_collection.to_account_info(),
            },
            &a.owner.to_account_info(),
            &a.conditional_orders.to_account_info(),
            &a.system_program.to_account_info(),
            &order,
            seeds!(ctx),
        )
    }

    /// `mode = 0` does nothing (CU baseline); `mode = 1` reads the position with
    /// `phoenix_cpi::trader_position` and logs it.
    pub fn read_position<'info>(
        ctx: Context<'info, Read<'info>>,
        idx: u8,
        asset_id: u32,
        mode: u8,
    ) -> Result<()> {
        if mode == 1 {
            let position =
                phoenix_cpi::trader_position(&ctx.accounts.trader_account.to_account_info(), asset_id)?;
            msg!("position child={} asset={} base_lots={}", idx, asset_id, position);
        }
        Ok(())
    }

    pub fn cancel_all<'info>(ctx: Context<'info, Trade<'info>>, idx: u8) -> Result<()> {
        msg!("cancel_all on {}", idx);
        ctx.accounts.cpi(ctx.remaining_accounts).cancel_orders(
            &ctx.accounts.market(),
            &PhoenixCancelMode::All,
            seeds!(ctx),
        )
    }
}

fn limit_packet(order_side: u8, price_ticks: u64, lots: u64, post_only: bool, client_order_id: u128) -> OrderPacket {
    if post_only {
        OrderPacket::post_only(side(order_side), price_ticks, lots, client_order_id)
    } else {
        OrderPacket::Limit {
            side: side(order_side),
            price_in_ticks: price_ticks,
            num_base_lots: lots,
            self_trade_behavior: phoenix_cpi::PhoenixSelfTradeBehavior::Abort,
            match_limit: None,
            client_order_id,
            last_valid_slot: None,
            order_flags: 0,
            cancel_existing: false,
        }
    }
}

fn log_response(response: &MatchingEngineResponse) {
    msg!(
        "fill base_lots={} quote_lots={} posted_base_lots={} price={} seq={}",
        response.base_lots_filled(),
        response.quote_lots_filled(),
        response.num_base_lots_posted,
        response.price_in_ticks,
        response.order_sequence_number
    );
}

fn log_return_data() {
    match get_return_data() {
        Some((program_id, data)) => {
            msg!("return_data program={} len={}", program_id, data.len());
            match MatchingEngineResponse::parse(&data) {
                Ok(response) => log_response(&response),
                Err(_) => msg!("return_data not a matching engine response"),
            }
        }
        None => msg!("return_data none"),
    }
}

#[derive(Accounts)]
pub struct Register<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: the trader authority PDA
    #[account(seeds = [PROBE_SEED, owner.key().as_ref()], bump)]
    pub authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix trader account
    #[account(mut)]
    pub trader_account: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub global_config: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> Register<'info> {
    fn cpi<'a>(&self, tail: &'a [AccountInfo<'info>]) -> PhoenixCpi<'a, 'info> {
        PhoenixCpi {
            phoenix_program: self.phoenix_program.to_account_info(),
            log_authority: self.log_authority.to_account_info(),
            global_config: self.global_config.to_account_info(),
            trader: self.authority.to_account_info(),
            trader_account: self.trader_account.to_account_info(),
            tail,
        }
    }
}

#[derive(Accounts)]
pub struct Deposit<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: the trader authority PDA
    #[account(seeds = [PROBE_SEED, owner.key().as_ref()], bump)]
    pub authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix cross trader
    #[account(mut)]
    pub trader_account: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub global_config: UncheckedAccount<'info>,
    /// CHECK: Ember
    pub ember_program: UncheckedAccount<'info>,
    /// CHECK: Ember
    pub ember_state: UncheckedAccount<'info>,
    /// CHECK: USDC
    pub usdc_mint: UncheckedAccount<'info>,
    /// CHECK: Phoenix canonical mint
    #[account(mut)]
    pub canonical_mint: UncheckedAccount<'info>,
    /// CHECK: the PDA's USDC ATA
    #[account(mut)]
    pub authority_usdc: UncheckedAccount<'info>,
    /// CHECK: the PDA's canonical ATA
    #[account(mut)]
    pub authority_canonical: UncheckedAccount<'info>,
    /// CHECK: Ember
    #[account(mut)]
    pub ember_vault: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub global_vault: UncheckedAccount<'info>,
    /// CHECK: SPL Token
    pub token_program: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Pair<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: the trader authority PDA
    #[account(seeds = [PROBE_SEED, owner.key().as_ref()], bump)]
    pub authority: UncheckedAccount<'info>,
    /// CHECK: the cross trader
    #[account(mut)]
    pub parent_trader: UncheckedAccount<'info>,
    /// CHECK: the child trader
    #[account(mut)]
    pub trader_account: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub perp_asset_map: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub global_config: UncheckedAccount<'info>,
}

impl<'info> Pair<'info> {
    fn cpi<'a>(&self, tail: &'a [AccountInfo<'info>]) -> PhoenixCpi<'a, 'info> {
        PhoenixCpi {
            phoenix_program: self.phoenix_program.to_account_info(),
            log_authority: self.log_authority.to_account_info(),
            global_config: self.global_config.to_account_info(),
            trader: self.authority.to_account_info(),
            trader_account: self.trader_account.to_account_info(),
            tail,
        }
    }
}

#[derive(Accounts)]
pub struct Trade<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: the trader authority PDA
    #[account(seeds = [PROBE_SEED, owner.key().as_ref()], bump)]
    pub authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix trader account
    #[account(mut)]
    pub trader_account: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub perp_asset_map: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub orderbook: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub spline_collection: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub global_config: UncheckedAccount<'info>,
    /// CHECK: Hawkeye, for IOC margin checks
    pub hawkeye_program: UncheckedAccount<'info>,
    /// CHECK: Flight
    pub flight_program: UncheckedAccount<'info>,
    /// CHECK: Flight
    pub flight_global_state: UncheckedAccount<'info>,
    /// CHECK: Flight builder
    pub builder_authority: UncheckedAccount<'info>,
    /// CHECK: Flight builder's Phoenix trader
    #[account(mut)]
    pub builder_trader: UncheckedAccount<'info>,
    /// CHECK: Flight builder state
    pub builder_state: UncheckedAccount<'info>,
}

impl<'info> Trade<'info> {
    fn cpi<'a>(&self, tail: &'a [AccountInfo<'info>]) -> PhoenixCpi<'a, 'info> {
        PhoenixCpi {
            phoenix_program: self.phoenix_program.to_account_info(),
            log_authority: self.log_authority.to_account_info(),
            global_config: self.global_config.to_account_info(),
            trader: self.authority.to_account_info(),
            trader_account: self.trader_account.to_account_info(),
            tail,
        }
    }

    fn market(&self) -> PhoenixMarket<'info> {
        PhoenixMarket {
            perp_asset_map: self.perp_asset_map.to_account_info(),
            orderbook: self.orderbook.to_account_info(),
            spline_collection: self.spline_collection.to_account_info(),
        }
    }

    fn flight_order(
        &self,
        tail: &[AccountInfo<'info>],
        packet: &OrderPacket,
        fee_bps: Option<u64>,
        signer_seeds: &[&[&[u8]]],
    ) -> Result<()> {
        let cpi = self.cpi(tail);
        let market = self.market();
        let inner = cpi.place_order_ix(&market, packet)?;
        let mut inner_infos = cpi.place_order_infos(&market);
        inner_infos.push(self.hawkeye_program.to_account_info());

        flight::proxy(
            &FlightAccounts {
                flight_program: self.flight_program.to_account_info(),
                global_state: self.flight_global_state.to_account_info(),
                builder_authority: self.builder_authority.to_account_info(),
                builder_trader: self.builder_trader.to_account_info(),
                builder_state: self.builder_state.to_account_info(),
            },
            &self.phoenix_program.to_account_info(),
            &self.authority.to_account_info(),
            inner,
            &inner_infos,
            fee_bps,
            signer_seeds,
        )
    }
}

#[derive(Accounts)]
pub struct Conditional<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: the trader authority PDA
    #[account(seeds = [PROBE_SEED, owner.key().as_ref()], bump)]
    pub authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix trader account
    #[account(mut)]
    pub trader_account: UncheckedAccount<'info>,
    /// CHECK: Phoenix conditional orders account of the trader
    #[account(mut)]
    pub conditional_orders: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub perp_asset_map: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub orderbook: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub spline_collection: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix
    #[account(mut)]
    pub global_config: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> Conditional<'info> {
    fn cpi<'a>(&self, tail: &'a [AccountInfo<'info>]) -> PhoenixCpi<'a, 'info> {
        PhoenixCpi {
            phoenix_program: self.phoenix_program.to_account_info(),
            log_authority: self.log_authority.to_account_info(),
            global_config: self.global_config.to_account_info(),
            trader: self.authority.to_account_info(),
            trader_account: self.trader_account.to_account_info(),
            tail,
        }
    }
}

#[derive(Accounts)]
pub struct Read<'info> {
    pub owner: Signer<'info>,
    /// CHECK: Phoenix trader account
    pub trader_account: UncheckedAccount<'info>,
}
