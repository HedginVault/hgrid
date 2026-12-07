//! The exit steps the owner's `grid_stop`, `grid_close_position` and `grid_close` share with the
//! relayer's `grid_relayer_close`, so the two paths can't drift apart.
use anchor_lang::prelude::*;
use phoenix_cpi::{
    flight::FlightAccounts, trader_position_entry, OrderPacket, PhoenixCancelMode, PhoenixCpi,
    PhoenixMarket, PhoenixSide, Trader,
};

use crate::{
    error::HgridError,
    protocol::{flight::*, phoenix::*},
    validate, Grid, ProtocolConfig, UserAccount,
};

/// Cancels the trader's orders on the grid's market and the grid's stop. The cancel also settles
/// pending maker fills into the position (S7); on a cross trader it only touches this market's
/// orders and stop, which are this grid's (one cross grid per market).
pub(crate) fn cancel_orders_and_stop<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    phoenix_market: &PhoenixMarket<'info>,
    conditional_orders: &AccountInfo<'info>,
    asset_id: u32,
    seeds: &[&[&[u8]]],
) -> Result<()> {
    cpi.cancel_orders(phoenix_market, &PhoenixCancelMode::All, seeds)?;
    cancel_stop(
        cpi,
        &phoenix_market.orderbook,
        conditional_orders,
        asset_id,
        seeds,
    )?;

    Ok(())
}

/// Flight's accounts and Hawkeye when all six optional accounts are given, `None` when none are;
/// anything in between is refused rather than guessed at.
pub(crate) fn flight_from_optional<'info>(
    config: &ProtocolConfig,
    program: Option<&UncheckedAccount<'info>>,
    global_state: Option<&UncheckedAccount<'info>>,
    authority: Option<&UncheckedAccount<'info>>,
    trader: Option<&UncheckedAccount<'info>>,
    state: Option<&UncheckedAccount<'info>>,
    hawkeye: Option<&UncheckedAccount<'info>>,
) -> Result<Option<(FlightAccounts<'info>, AccountInfo<'info>)>> {
    match (program, global_state, authority, trader, state, hawkeye) {
        (None, None, None, None, None, None) => Ok(None),
        (
            Some(program),
            Some(global_state),
            Some(authority),
            Some(trader),
            Some(state),
            Some(hawkeye),
        ) => Ok(Some((
            checked_flight(
                config,
                program.to_account_info(),
                global_state.to_account_info(),
                authority.to_account_info(),
                trader.to_account_info(),
                state.to_account_info(),
            )?,
            hawkeye.to_account_info(),
        ))),
        _ => err!(HgridError::InvalidFlightAccount),
    }
}

/// A reduce-only IOC of `lots` against the position of the trader of `cpi` on `asset_id`:
/// through Flight at `fee_bps` when given its accounts, straight to Phoenix with no builder fee
/// otherwise. Returns the base and quote lots it closed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn close_position_ioc<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    phoenix_market: &PhoenixMarket<'info>,
    flight: Option<(FlightAccounts<'info>, AccountInfo<'info>)>,
    asset_id: u32,
    lots: u64,
    worst_price_ticks: u64,
    fee_bps: u16,
    seeds: &[&[&[u8]]],
) -> Result<(i64, i64)> {
    let before = trader_position_entry(&cpi.trader_account, asset_id)?;

    validate!(before.base_lots != 0, HgridError::NoPosition)?;

    let side = if before.base_lots > 0 {
        PhoenixSide::Ask
    } else {
        PhoenixSide::Bid
    };
    let packet = OrderPacket::ioc(side, worst_price_ticks, lots, 0, true);

    match &flight {
        Some((flight_accounts, hawkeye)) => flight_order(
            cpi,
            phoenix_market,
            flight_accounts,
            hawkeye,
            &packet,
            fee_bps as u64,
            seeds,
        )?,
        None => {
            cpi.place_order(phoenix_market, &packet, seeds)?;
        }
    }

    let after = trader_position_entry(&cpi.trader_account, asset_id)?;

    Ok((
        before.base_lots - after.base_lots,
        before.virtual_quote_lots - after.virtual_quote_lots,
    ))
}

/// Cancels the grid's orders, requires its market flat and frees its slot. Isolated: sweeps the
/// child back to the cross trader; the sweep is silently skipped while the child has orders or a
/// position (S3), so the child must end with nothing. Cross: nothing to sweep, the collateral is
/// already on the cross trader. Returns the swept quote lots.
pub(crate) fn close_grid_flat<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    phoenix_market: &PhoenixMarket<'info>,
    cross_trader: &AccountInfo<'info>,
    grid: &Grid,
    user_account: &mut UserAccount,
    seeds: &[&[&[u8]]],
) -> Result<u64> {
    let trader = &cpi.trader_account;

    // cancel_all also settles pending maker fills into the position (S7); on a cross trader it
    // only touches this market's orders, which are this grid's (one cross grid per market)
    cpi.cancel_orders(phoenix_market, &PhoenixCancelMode::All, seeds)?;

    validate!(
        trader_position_entry(trader, grid.asset_id)?.base_lots == 0,
        HgridError::PositionNotFlat
    )?;

    let mut swept = 0;

    if grid.child().is_some() {
        swept = Trader::load(trader)?.quote_lot_collateral.max(0) as u64;
        cpi.transfer_collateral_child_to_parent(
            cross_trader,
            &phoenix_market.perp_asset_map,
            seeds,
        )?;

        validate!(
            Trader::load(trader)?.quote_lot_collateral == 0,
            HgridError::ChildNotEmpty
        )?;
    }

    user_account.close_grid(grid.child());

    Ok(swept)
}
