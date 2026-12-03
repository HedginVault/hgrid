use anchor_lang::prelude::*;
use phoenix_cpi::{
    trader_position_entry, OrderPacket, PhoenixCancelMode, PhoenixSide, Trader, FLIGHT_GLOBAL_STATE,
    FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID,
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

#[derive(Accounts)]
pub struct OwnerGrid<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(
        mut,
        seeds = [USER_SEED, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized
    )]
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's child trader
    #[account(mut, address = grid.child_trader @ HgridError::InvalidPhoenixAccount)]
    pub child_trader: UncheckedAccount<'info>,
    /// CHECK: the child's conditional-orders account
    #[account(mut, address = grid.conditional_orders @ HgridError::InvalidPhoenixAccount)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    pub system_program: Program<'info, System>,
}

/// `close_position`: the owner-grid accounts, then Flight's. The Flight accounts are optional so
/// the owner can always exit: with them the IOC goes through Flight at the grid's fee; without
/// them it goes straight to Phoenix with no builder fee (a misconfigured or deregistered builder,
/// or a Flight fee cap below the grid's fee, can't trap a position).
#[derive(Accounts)]
pub struct ClosePosition<'info> {
    pub owner_grid: OwnerGrid<'info>,
    /// CHECK: Flight program
    #[account(address = FLIGHT_PROGRAM_ID @ HgridError::InvalidFlightAccount)]
    pub flight_program: Option<UncheckedAccount<'info>>,
    /// CHECK: Flight global state
    #[account(address = FLIGHT_GLOBAL_STATE @ HgridError::InvalidFlightAccount)]
    pub flight_global_state: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    pub builder_authority: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    #[account(mut)]
    pub builder_trader: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    pub builder_state: Option<UncheckedAccount<'info>>,
    /// CHECK: Hawkeye, passed to the proxied Phoenix order
    #[account(address = HAWKEYE_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub hawkeye_program: Option<UncheckedAccount<'info>>,
}

pub fn handle_add_margin<'info>(ctx: Context<'info, OwnerGrid<'info>>, amount: u64) -> Result<()> {
    let a = &ctx.accounts;
    require!(amount > 0, HgridError::InvalidGridParams);
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    a.market.checked_for(&global, &a.grid)?;
    let user = &a.user_account;
    a.phoenix
        .cpi(&user.to_account_info(), &a.cross_trader, tail)
        .transfer_collateral(&a.child_trader, &a.market.perp_asset_map, amount, user_seeds!(user))?;

    let grid = &mut ctx.accounts.grid;
    grid.margin_quote_lots = grid
        .margin_quote_lots
        .checked_add(amount)
        .ok_or(HgridError::MathOverflow)?;
    emit!(MarginAdded {
        grid: grid.key(),
        amount
    });
    Ok(())
}

/// Stores new stop prices; re-places the stop only if the child holds a position.
pub fn handle_set_stops<'info>(
    ctx: Context<'info, OwnerGrid<'info>>,
    stop_loss_ticks: u64,
    take_profit_ticks: u64,
) -> Result<()> {
    let a = &ctx.accounts;
    let grid = &a.grid;
    require!(grid.status == GridStatus::Running, HgridError::GridNotRunning);
    grid_math::validate_stops(
        grid.mode,
        stop_loss_ticks,
        take_profit_ticks,
        grid.lower_ticks,
        grid.step_ticks,
        grid.levels,
    )?;

    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, grid)?;
    let user = &a.user_account;
    let child = a.child_trader.to_account_info();
    let conditional = a.conditional_orders.to_account_info();
    let cpi = a.phoenix.cpi(&user.to_account_info(), &child, tail);

    cancel_stop(&cpi, &a.market.orderbook, &conditional, user_seeds!(user))?;
    let position = trader_position_entry(&child, grid.asset_id)?.base_lots;
    let armed = place_stop(
        &cpi,
        &market,
        &a.owner.to_account_info(),
        &conditional,
        &a.system_program.to_account_info(),
        grid.mode,
        grid.asset_id,
        stop_loss_ticks,
        take_profit_ticks,
        position,
        user_seeds!(user),
    )?;

    let grid = &mut ctx.accounts.grid;
    grid.stop_loss_ticks = stop_loss_ticks;
    grid.take_profit_ticks = take_profit_ticks;
    emit!(StopsSet {
        grid: grid.key(),
        stop_loss_ticks,
        take_profit_ticks,
        armed
    });
    Ok(())
}

/// Cancels the grid's orders and its stop. Never checks `paused`.
pub fn handle_stop_grid<'info>(ctx: Context<'info, OwnerGrid<'info>>) -> Result<()> {
    let a = &ctx.accounts;
    require!(
        a.grid.status != GridStatus::Stopped,
        HgridError::GridStopped
    );
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, &a.grid)?;
    let user = &a.user_account;
    let cpi = a
        .phoenix
        .cpi(&user.to_account_info(), &a.child_trader, tail);
    cpi.cancel_orders(&market, &PhoenixCancelMode::All, user_seeds!(user))?;
    cancel_stop(
        &cpi,
        &a.market.orderbook,
        &a.conditional_orders,
        user_seeds!(user),
    )?;

    let grid = &mut ctx.accounts.grid;
    grid.status = GridStatus::Stopped;
    emit!(GridStopped { grid: grid.key() });
    Ok(())
}

/// The owner's reduce-only IOC on a stopped grid: through Flight at the grid's fee when the
/// Flight accounts are passed, straight to Phoenix (no builder fee) when none are.
pub fn handle_close_position<'info>(
    ctx: Context<'info, ClosePosition<'info>>,
    lots: u64,
    worst_price_ticks: u64,
) -> Result<()> {
    let c = &ctx.accounts;
    let a = &c.owner_grid;
    let grid = &a.grid;
    require!(grid.status == GridStatus::Stopped, HgridError::GridNotStopped);
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, grid)?;
    let flight = match (
        &c.flight_program,
        &c.flight_global_state,
        &c.builder_authority,
        &c.builder_trader,
        &c.builder_state,
        &c.hawkeye_program,
    ) {
        (None, None, None, None, None, None) => None,
        (Some(program), Some(global_state), Some(authority), Some(trader), Some(state), Some(hawkeye)) => {
            Some((
                checked_flight(
                    &a.config,
                    program.to_account_info(),
                    global_state.to_account_info(),
                    authority.to_account_info(),
                    trader.to_account_info(),
                    state.to_account_info(),
                )?,
                hawkeye.to_account_info(),
            ))
        }
        _ => return err!(HgridError::InvalidFlightAccount),
    };
    let user = &a.user_account;
    let child = a.child_trader.to_account_info();

    let before = trader_position_entry(&child, grid.asset_id)?;
    require!(before.base_lots != 0, HgridError::NoPosition);
    let side = if before.base_lots > 0 {
        PhoenixSide::Ask
    } else {
        PhoenixSide::Bid
    };
    let packet = OrderPacket::ioc(side, worst_price_ticks, lots, 0, true);
    let cpi = a.phoenix.cpi(&user.to_account_info(), &child, tail);
    match &flight {
        Some((flight, hawkeye)) => flight_order(
            &cpi,
            &market,
            flight,
            hawkeye,
            &packet,
            grid.fee_bps as u64,
            user_seeds!(user),
        )?,
        None => {
            cpi.place_order(&market, &packet, user_seeds!(user))?;
        }
    }
    let after = trader_position_entry(&child, grid.asset_id)?;

    emit!(PositionClosed {
        grid: grid.key(),
        base_lots: before.base_lots - after.base_lots,
        quote_lots: before.virtual_quote_lots - after.virtual_quote_lots,
    });
    Ok(())
}

#[derive(Accounts)]
pub struct CloseGrid<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        mut,
        seeds = [USER_SEED, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized
    )]
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, close = owner, has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's child trader
    #[account(mut, address = grid.child_trader @ HgridError::InvalidPhoenixAccount)]
    pub child_trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

/// Cancels, sweeps the child back to the cross account and frees it. The sweep is silently
/// skipped while the child has orders or a position (S3), so the child must end with nothing.
pub fn handle_close_grid<'info>(ctx: Context<'info, CloseGrid<'info>>) -> Result<()> {
    let a = &ctx.accounts;
    let grid = &a.grid;
    require!(grid.status == GridStatus::Stopped, HgridError::GridNotStopped);
    let tail = ctx.remaining_accounts;
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked_for(&global, grid)?;
    let user = &a.user_account;
    let child = a.child_trader.to_account_info();
    let cpi = a.phoenix.cpi(&user.to_account_info(), &child, tail);

    // cancel_all also settles pending maker fills into the position (S7)
    cpi.cancel_orders(&market, &PhoenixCancelMode::All, user_seeds!(user))?;
    require!(
        trader_position_entry(&child, grid.asset_id)?.base_lots == 0,
        HgridError::PositionNotFlat
    );
    let swept = Trader::load(&child)?.quote_lot_collateral.max(0) as u64;
    cpi.transfer_collateral_child_to_parent(&a.cross_trader, &a.market.perp_asset_map, user_seeds!(user))?;
    require!(
        Trader::load(&child)?.quote_lot_collateral == 0,
        HgridError::ChildNotEmpty
    );

    let (grid_key, child_index) = (grid.key(), grid.child_index);
    let user = &mut ctx.accounts.user_account;
    user.children_in_use &= !child_bit(child_index);
    user.open_grids = user.open_grids.saturating_sub(1);
    emit!(GridClosed {
        grid: grid_key,
        child_index,
        swept_quote_lots: swept
    });
    Ok(())
}
