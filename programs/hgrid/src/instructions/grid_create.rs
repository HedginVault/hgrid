use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order, conditional_orders_address, market_is_isolated_only,
    orderbook_asset_id, trader_address, trader_position_entry, OrderPacket, Trader,
};

use crate::{
    constants::{
        pause, CHILD_MAX_POSITIONS, CONDITIONAL_ORDERS_CAPACITY, CROSS_CONDITIONAL_ORDERS_CAPACITY,
        INITIAL_ORDERS_FEE_BPS, OPENING_FEE_BPS,
    },
    error::HgridError,
    events::{GridCreated, OrdersPlaced},
    instructions::grid_place_orders::{place_grid_order, GridShape},
    protocol::{flight::*, phoenix::*},
    user_seeds,
    utils::{
        grid_math,
        seeds::{CONFIG, GRID, USER},
    },
    validate, Grid, GridMode, MarginMode, NewGridArgs, ProtocolConfig, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMarginArgs {
    /// On child `child_index` (1..=100, free in the UserAccount), funded with `amount` quote lots
    /// from the cross trader.
    Isolated { child_index: u8, amount: u64 },
    /// On the cross trader, backed by its whole balance. `asset_id` is the orderbook's (it seeds
    /// the Grid, so a user has at most one cross grid per market).
    Cross { asset_id: u32 },
}

impl GridMarginArgs {
    pub fn margin_mode(&self) -> MarginMode {
        match self {
            Self::Isolated { .. } => MarginMode::Isolated,
            Self::Cross { .. } => MarginMode::Cross,
        }
    }

    /// See [Grid::seed].
    pub fn grid_seed(&self) -> Vec<u8> {
        match *self {
            Self::Isolated { child_index, .. } => Grid::seed(MarginMode::Isolated, child_index, 0),
            Self::Cross { asset_id } => Grid::seed(MarginMode::Cross, 0, asset_id),
        }
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct GridCreateArgs {
    pub margin: GridMarginArgs,
    pub mode: GridMode,
    pub lower_ticks: u64,
    pub step_ticks: u64,
    pub levels: u16,
    pub size_lots: u64,
    pub start_level: u16,
    /// Worst price of the Long/Short opening IOC; ignored for Neutral.
    pub open_worst_price_ticks: u64,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
}

/// Isolated: registers the child on first use and funds it from the cross trader. Cross: trades on
/// the cross trader itself, on a market where it holds no position or stop. Either way it opens
/// a Long/Short position through Flight (no fee) and places the stop, in one instruction. An
/// isolated grid also places its first orders (`grid_math::initial_orders`), so its funded child is
/// never idle for Phoenix's crank to sweep.
#[derive(Accounts)]
#[instruction(args: GridCreateArgs)]
pub struct GridCreate<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(
        mut,
        seeds = [USER, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized
    )]
    pub user_account: Account<'info, UserAccount>,
    #[account(
        init,
        payer = owner,
        space = 8 + Grid::INIT_SPACE,
        seeds = [GRID, user_account.key().as_ref(), args.margin.grid_seed().as_slice()],
        bump
    )]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's trader, checked in the handler: the child PDA (Isolated), or the cross
    /// trader again (Cross)
    #[account(mut)]
    pub trader: UncheckedAccount<'info>,
    /// CHECK: the trader's conditional-orders PDA, checked in the handler
    #[account(mut)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    pub flight: FlightAccountsGroup<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> GridCreate<'info> {
    pub fn handler(ctx: Context<'info, Self>, args: GridCreateArgs) -> Result<()> {
        let GridCreate {
            owner,
            config,
            user_account,
            grid,
            cross_trader,
            trader,
            conditional_orders,
            phoenix,
            market,
            flight,
            system_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        // 1. checks
        config.validate_not_paused(pause::NEW_GRIDS)?;
        grid_math::validate_params(
            args.levels,
            args.lower_ticks,
            args.step_ticks,
            args.size_lots,
            args.start_level,
        )?;
        grid_math::validate_stops(
            args.mode,
            args.stop_loss_ticks,
            args.take_profit_ticks,
            args.lower_ticks,
            args.step_ticks,
            args.levels,
        )?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked(&global)?;
        let flight_accounts = flight.checked(config)?;
        let asset_id = orderbook_asset_id(&market.orderbook)?;

        let user_key = user_account.key();
        let trader = trader.to_account_info();
        let conditional = conditional_orders.to_account_info();

        validate!(
            conditional.key() == conditional_orders_address(&trader.key()),
            HgridError::InvalidPhoenixAccount
        )?;

        let (child, margin_amount) = match args.margin {
            GridMarginArgs::Isolated {
                child_index,
                amount,
            } => {
                validate!(
                    UserAccount::is_valid_child_index(child_index),
                    HgridError::InvalidChildIndex
                )?;
                validate!(
                    !user_account.is_child_in_use(child_index),
                    HgridError::ChildInUse
                )?;
                validate!(amount > 0, HgridError::InvalidGridParams)?;
                validate!(
                    trader.key() == trader_address(&user_key, child_index),
                    HgridError::InvalidPhoenixAccount
                )?;

                (Some(child_index), amount)
            }
            GridMarginArgs::Cross {
                asset_id: seeded_asset_id,
            } => {
                validate!(seeded_asset_id == asset_id, HgridError::InvalidGridParams)?;
                validate!(
                    trader.key() == user_account.cross_trader,
                    HgridError::InvalidPhoenixAccount
                )?;
                validate!(
                    !market_is_isolated_only(&market.perp_asset_map, &market.orderbook.key())?,
                    HgridError::IsolatedOnlyMarket
                )?;

                (None, 0)
            }
        };

        let owner_key = user_account.owner;
        let user_bump = user_account.bump;
        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(owner_key, user_bump)];
        let authority = user_account.to_account_info();
        let payer = owner.to_account_info();
        let system = system_program.to_account_info();
        let trader_cpi = phoenix.cpi(&authority, &trader, tail);

        match child {
            // 2. child: register (or adopt) on first use, require it empty, then fund it
            Some(child_index) => {
                if !user_account.is_child_registered(child_index) {
                    if trader.data_is_empty() {
                        trader_cpi.register_trader(
                            &payer,
                            &system,
                            child_index,
                            CHILD_MAX_POSITIONS,
                            signer_seeds,
                        )?;
                    } else {
                        Trader::load(&trader)?.validate_authority(user_key, child_index)?;
                    }

                    if conditional.data_is_empty() {
                        trader_cpi.create_conditional_orders_account(
                            &payer,
                            &conditional,
                            &system,
                            CONDITIONAL_ORDERS_CAPACITY,
                            signer_seeds,
                        )?;
                    }
                }

                let child_trader = Trader::load(&trader)?;
                child_trader.validate_authority(user_key, child_index)?;

                // a reused child may have traded another market: nothing may remain on any
                validate!(
                    child_trader.quote_lot_collateral == 0
                        && trader_position_entry(&trader, asset_id)?.base_lots == 0
                        && armed_conditional_order(&conditional, None)?.is_none(),
                    HgridError::ChildNotEmpty
                )?;

                trader_cpi.sync_parent_to_child(cross_trader, signer_seeds)?;

                phoenix
                    .cpi(&authority, cross_trader, tail)
                    .transfer_collateral(
                        &trader,
                        &market.perp_asset_map,
                        margin_amount,
                        signer_seeds,
                    )?;
            }
            // 2. cross: the market must be free on the cross trader (one cross grid per market)
            None => {
                if conditional.data_is_empty() {
                    trader_cpi.create_conditional_orders_account(
                        &payer,
                        &conditional,
                        &system,
                        CROSS_CONDITIONAL_ORDERS_CAPACITY,
                        signer_seeds,
                    )?;
                }

                validate!(
                    trader_position_entry(&trader, asset_id)?.base_lots == 0
                        && armed_conditional_order(&conditional, Some(asset_id))?.is_none(),
                    HgridError::CrossMarketInUse
                )?;
            }
        }

        // 3. open (Long/Short), through Flight without a fee (S2); read the fill from the position (S6)
        let mut open_base_lots = 0;
        let mut open_quote_lots = 0;

        if let Some((side, lots)) =
            grid_math::opening(args.mode, args.levels, args.start_level, args.size_lots)
        {
            let packet =
                OrderPacket::ioc(side.into(), args.open_worst_price_ticks, lots, lots, false);

            flight_order(
                &trader_cpi,
                &phoenix_market,
                &flight_accounts,
                &flight.hawkeye_program,
                &packet,
                OPENING_FEE_BPS,
                signer_seeds,
            )?;

            let entry = trader_position_entry(&trader, asset_id)?;

            validate!(
                entry.base_lots.unsigned_abs() == lots,
                HgridError::OpeningNotFilled
            )?;

            open_base_lots = entry.base_lots;
            open_quote_lots = entry.virtual_quote_lots.unsigned_abs();
        }

        // 4. stops: stored always, placed only on a position (S9)
        let stops_armed = place_stop(
            &trader_cpi,
            &phoenix_market,
            &payer,
            &conditional,
            &system,
            args.mode,
            asset_id,
            args.stop_loss_ticks,
            args.take_profit_ticks,
            open_base_lots,
            signer_seeds,
        )?;

        // 5. an isolated grid's first orders, through Flight like the relayer's but without a fee
        // (INITIAL_ORDERS_FEE_BPS): a funded child with neither a position nor a resting order is
        // swept back to its parent by Phoenix's crank before the relayer's orders arrive (Dec 10,
        // SOXL #4393). Skipped while placement is paused, as the relayer's are.
        let (max_long_lots, max_short_lots) =
            grid_math::band(args.mode, args.levels, args.start_level, args.size_lots);
        let fee_bps = config.fee_bps;
        let mut placed: Vec<u16> = Vec::new();

        if child.is_some() && !config.is_paused(pause::PLACE) {
            let shape = GridShape {
                lower_ticks: args.lower_ticks,
                step_ticks: args.step_ticks,
                levels: args.levels,
                size_lots: args.size_lots,
                asset_id,
                max_long_lots,
                max_short_lots,
                fee_bps: INITIAL_ORDERS_FEE_BPS,
            };

            for (level, side) in grid_math::initial_orders(args.levels, args.start_level) {
                place_grid_order(
                    &trader_cpi,
                    &phoenix_market,
                    &flight_accounts,
                    &flight.hawkeye_program,
                    &trader,
                    &shape,
                    level,
                    side,
                    signer_seeds,
                )?;
                placed.push(level);
            }
        }

        // 6. store
        let orderbook = market.orderbook.key();
        let margin_mode = args.margin.margin_mode();
        let child_index = child.unwrap_or(0);

        grid.set_inner(Grid::new(NewGridArgs {
            user_account: user_key,
            margin_mode,
            child_index,
            trader: trader.key(),
            conditional_orders: conditional.key(),
            orderbook,
            asset_id,
            mode: args.mode,
            lower_ticks: args.lower_ticks,
            step_ticks: args.step_ticks,
            levels: args.levels,
            size_lots: args.size_lots,
            start_level: args.start_level,
            max_long_lots,
            max_short_lots,
            fee_bps,
            margin_quote_lots: margin_amount,
            open_base_lots,
            open_quote_lots,
            stop_loss_ticks: args.stop_loss_ticks,
            take_profit_ticks: args.take_profit_ticks,
            created_at: Clock::get()?.unix_timestamp,
            bump: ctx.bumps.grid,
        }));

        user_account.open_grid(child)?;

        emit!(GridCreated {
            user: user_key,
            grid: grid.key(),
            margin_mode,
            child_index,
            orderbook,
            mode: args.mode,
            levels: args.levels,
            size_lots: args.size_lots,
            fee_bps,
            open_base_lots,
            open_quote_lots,
            stops_armed,
        });

        if !placed.is_empty() {
            emit!(OrdersPlaced {
                grid: grid.key(),
                levels: placed,
            });
        }

        Ok(())
    }
}
