use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order_side, trader_position, OrderPacket, PhoenixCancelId, PhoenixCancelMode,
    PhoenixSide,
};

use super::{
    common::*,
    stops::{cancel_stop, place_stop},
};
use crate::{
    constants::*,
    error::HgridError,
    events::*,
    grid_math,
    state::*,
    user_seeds,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct PlaceOrder {
    pub level: u16,
    pub side: Side,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub enum CancelArg {
    All,
    ById(Vec<PhoenixCancelId>),
}

#[derive(Accounts)]
pub struct RelayerGrid<'info> {
    #[account(mut)]
    pub relayer: Signer<'info>,
    #[account(
        seeds = [CONFIG_SEED],
        bump = config.bump,
        constraint = config.is_relayer(&relayer.key()) @ HgridError::NotRelayer
    )]
    pub config: Account<'info, ProtocolConfig>,
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, has_one = user_account @ HgridError::InvalidPhoenixAccount)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's child trader
    #[account(mut, address = grid.child_trader @ HgridError::InvalidPhoenixAccount)]
    pub child_trader: UncheckedAccount<'info>,
    /// CHECK: the child's conditional-orders account
    #[account(mut, address = grid.conditional_orders @ HgridError::InvalidPhoenixAccount)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    pub flight: FlightAccountsGroup<'info>,
    pub system_program: Program<'info, System>,
}

/// Limit orders on the grid's levels at its size, through Flight at the grid's fee. The band is
/// checked on the position read after each order's CPI, which settles earlier maker fills (S7).
pub fn handle_place_orders<'info>(
    ctx: Context<'info, RelayerGrid<'info>>,
    orders: Vec<PlaceOrder>,
) -> Result<()> {
    let a = &ctx.accounts;
    let grid = &a.grid;
    require!(
        !orders.is_empty() && orders.len() <= MAX_ORDERS_PER_CALL,
        HgridError::InvalidGridParams
    );
    require!(!a.config.is_paused(pause::PLACE), HgridError::Paused);
    require!(grid.status == GridStatus::Running, HgridError::GridNotRunning);

    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, grid)?;
    let flight = a.flight.checked(&a.config)?;
    let user = &a.user_account;
    let child = a.child_trader.to_account_info();
    let cpi = a.phoenix.cpi(&user.to_account_info(), &child, tail);

    for order in &orders {
        let price = grid_math::level_price(grid.lower_ticks, grid.step_ticks, grid.levels, order.level)?;
        let packet = OrderPacket::limit(
            order.side.into(),
            price,
            grid.size_lots,
            order.level as u128,
        );
        flight_order(
            &cpi,
            &market,
            &flight,
            &a.flight.hawkeye_program,
            &packet,
            grid.fee_bps as u64,
            user_seeds!(user),
        )?;
        let position = trader_position(&child, grid.asset_id)?;
        require!(
            grid_math::band_allows(
                position,
                order.side,
                grid.size_lots,
                grid.max_long_lots,
                grid.max_short_lots
            ),
            HgridError::PositionBandExceeded
        );
    }

    emit!(OrdersPlaced {
        grid: grid.key(),
        levels: orders.iter().map(|order| order.level).collect(),
    });
    Ok(())
}

pub fn handle_cancel_orders<'info>(
    ctx: Context<'info, RelayerGrid<'info>>,
    mode: CancelArg,
) -> Result<()> {
    let a = &ctx.accounts;
    require!(a.grid.status != GridStatus::Stopped, HgridError::GridStopped);
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, &a.grid)?;
    let user = &a.user_account;
    let mode = match mode {
        CancelArg::All => PhoenixCancelMode::All,
        CancelArg::ById(orders) => PhoenixCancelMode::ById { orders },
    };
    a.phoenix
        .cpi(&user.to_account_info(), &a.child_trader, tail)
        .cancel_orders(&market, &mode, user_seeds!(user))
}

pub fn handle_halt_grid<'info>(
    ctx: Context<'info, RelayerGrid<'info>>,
    reason: HaltReason,
) -> Result<()> {
    let a = &ctx.accounts;
    require!(a.grid.status == GridStatus::Running, HgridError::GridNotRunning);
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, &a.grid)?;
    let user = &a.user_account;
    a.phoenix
        .cpi(&user.to_account_info(), &a.child_trader, tail)
        .cancel_orders(&market, &PhoenixCancelMode::All, user_seeds!(user))?;

    let grid = &mut ctx.accounts.grid;
    grid.status = GridStatus::Halted;
    grid.halt_reason = reason;
    emit!(GridHalted {
        grid: grid.key(),
        reason
    });
    Ok(())
}

/// Places the grid's stored stop prices once the child holds a position. A stop already armed
/// on the closing side is left alone (`StopArmed`); one on the wrong side, after a Neutral grid's
/// position flipped sign, is cancelled and re-placed. The relayer pays the (refundable) growth of
/// the conditional-orders account, if any; it can't choose a price.
pub fn handle_arm_stops<'info>(ctx: Context<'info, RelayerGrid<'info>>) -> Result<()> {
    let a = &ctx.accounts;
    let grid = &a.grid;
    require!(grid.status == GridStatus::Running, HgridError::GridNotRunning);
    require!(grid.has_stops(), HgridError::NoStops);
    let conditional = a.conditional_orders.to_account_info();
    let child = a.child_trader.to_account_info();
    let position = trader_position(&child, grid.asset_id)?;
    require!(position != 0, HgridError::NoPosition);
    let closing_side = if position > 0 {
        PhoenixSide::Ask
    } else {
        PhoenixSide::Bid
    };
    let armed = armed_conditional_order_side(&conditional)?;
    require!(
        !matches!(armed, Some((_, side)) if side == closing_side),
        HgridError::StopArmed
    );

    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, grid)?;
    let user = &a.user_account;
    let cpi = a.phoenix.cpi(&user.to_account_info(), &child, tail);
    if armed.is_some() {
        cancel_stop(&cpi, &a.market.orderbook, &conditional, user_seeds!(user))?;
    }
    place_stop(
        &cpi,
        &market,
        &a.relayer.to_account_info(),
        &conditional,
        &a.system_program.to_account_info(),
        grid.mode,
        grid.asset_id,
        grid.stop_loss_ticks,
        grid.take_profit_ticks,
        position,
        user_seeds!(user),
    )?;

    emit!(StopsArmed {
        grid: grid.key(),
        stop_loss_ticks: grid.stop_loss_ticks,
        take_profit_ticks: grid.take_profit_ticks,
    });
    Ok(())
}
