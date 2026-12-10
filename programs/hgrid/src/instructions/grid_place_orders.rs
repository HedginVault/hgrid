use anchor_lang::prelude::*;
use phoenix_cpi::{flight::FlightAccounts, trader_position, OrderPacket, PhoenixCpi, PhoenixMarket};

use crate::{
    constants::{pause, MAX_ORDERS_PER_CALL},
    error::HgridError,
    events::OrdersPlaced,
    protocol::{flight::*, phoenix::*},
    user_seeds,
    utils::{grid_math, seeds::CONFIG},
    validate, Grid, ProtocolConfig, Side, UserAccount,
};

/// One grid order: the level sets the price, the grid sets the size.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct PlaceOrder {
    pub level: u16,
    pub side: Side,
}

/// Limit orders on the grid's levels at its size, through Flight at the grid's fee. The band is
/// checked on the position read after each order's CPI, which settles earlier maker fills (S7).
#[derive(Accounts)]
pub struct GridPlaceOrders<'info> {
    pub relayer: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    pub user_account: Account<'info, UserAccount>,
    #[account(has_one = user_account @ HgridError::InvalidPhoenixAccount)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    pub flight: FlightAccountsGroup<'info>,
}

impl<'info> GridPlaceOrders<'info> {
    pub fn handler(ctx: Context<'info, Self>, orders: Vec<PlaceOrder>) -> Result<()> {
        let GridPlaceOrders {
            relayer,
            config,
            user_account,
            grid,
            trader,
            phoenix,
            market,
            flight,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        config.validate_relayer(relayer.key())?;
        validate!(
            !orders.is_empty() && orders.len() <= MAX_ORDERS_PER_CALL,
            HgridError::InvalidGridParams
        )?;
        config.validate_not_paused(pause::PLACE)?;
        grid.validate_running()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;
        let flight_accounts = flight.checked(config)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let trader = trader.to_account_info();
        let cpi = phoenix.cpi(&user_account.to_account_info(), &trader, tail);

        let shape = GridShape::of(grid);

        for order in &orders {
            place_grid_order(
                &cpi,
                &phoenix_market,
                &flight_accounts,
                &flight.hawkeye_program,
                &trader,
                &shape,
                order.level,
                order.side,
                signer_seeds,
            )?;
        }

        emit!(OrdersPlaced {
            grid: grid.key(),
            levels: orders.iter().map(|order| order.level).collect(),
        });

        Ok(())
    }
}

/// What placing a grid order needs of its grid: the level prices, the size, the band on its
/// trader's position and the fee. Built from the stored Grid, or in `grid_create` before it is.
pub struct GridShape {
    pub lower_ticks: u64,
    pub step_ticks: u64,
    pub levels: u16,
    pub size_lots: u64,
    pub asset_id: u32,
    pub max_long_lots: u64,
    pub max_short_lots: u64,
    pub fee_bps: u64,
}

impl GridShape {
    pub fn of(grid: &Grid) -> Self {
        Self {
            lower_ticks: grid.lower_ticks,
            step_ticks: grid.step_ticks,
            levels: grid.levels,
            size_lots: grid.size_lots,
            asset_id: grid.asset_id,
            max_long_lots: grid.max_long_lots,
            max_short_lots: grid.max_short_lots,
            fee_bps: grid.fee_bps as u64,
        }
    }
}

/// One grid order: a limit on `level` at the grid's size through Flight at the grid's fee (a
/// plain limit, so Phoenix bills the builder fee on its resting fills), then the band checked on
/// the position read after it, which settles earlier maker fills (S7).
#[allow(clippy::too_many_arguments)]
pub fn place_grid_order<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    market: &PhoenixMarket<'info>,
    flight_accounts: &FlightAccounts<'info>,
    hawkeye_program: &AccountInfo<'info>,
    trader: &AccountInfo<'info>,
    shape: &GridShape,
    level: u16,
    side: Side,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    let price = grid_math::level_price(shape.lower_ticks, shape.step_ticks, shape.levels, level)?;
    let packet = OrderPacket::limit(side.into(), price, shape.size_lots, level as u128);

    flight_order(
        cpi,
        market,
        flight_accounts,
        hawkeye_program,
        &packet,
        shape.fee_bps,
        signer_seeds,
    )?;

    let position = trader_position(trader, shape.asset_id)?;

    validate!(
        grid_math::band_allows(
            position,
            side,
            shape.size_lots,
            shape.max_long_lots,
            shape.max_short_lots
        ),
        HgridError::PositionBandExceeded
    )?;

    Ok(())
}
