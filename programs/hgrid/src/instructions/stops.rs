//! Placing and cancelling a grid's stop on its child.
use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order, PhoenixConditionalOrderCancel, PhoenixCpi, PhoenixMarket,
};

use crate::{grid_math, state::GridMode};

/// Places the stored stop prices as a `Percent(100)` conditional order when `position` isn't
/// flat and a price is set. Returns whether one was placed.
#[allow(clippy::too_many_arguments)]
pub fn place_stop<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    market: &PhoenixMarket<'info>,
    payer: &AccountInfo<'info>,
    conditional_orders: &AccountInfo<'info>,
    system_program: &AccountInfo<'info>,
    mode: GridMode,
    asset_id: u32,
    stop_loss: u64,
    take_profit: u64,
    position: i64,
    signer_seeds: &[&[&[u8]]],
) -> Result<bool> {
    let Some(order) = grid_math::stop_order(mode, asset_id, stop_loss, take_profit, position)?
    else {
        return Ok(false);
    };
    cpi.place_position_conditional_order(
        market,
        payer,
        conditional_orders,
        system_program,
        &order,
        signer_seeds,
    )?;
    Ok(true)
}

/// Cancels the armed stop, if any. Returns whether one was cancelled.
pub fn cancel_stop<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    orderbook: &AccountInfo<'info>,
    conditional_orders: &AccountInfo<'info>,
    signer_seeds: &[&[&[u8]]],
) -> Result<bool> {
    let Some(index) = armed_conditional_order(conditional_orders)? else {
        return Ok(false);
    };
    cpi.cancel_conditional_order(
        orderbook,
        conditional_orders,
        &PhoenixConditionalOrderCancel {
            conditional_order_index: index,
            greater: true,
            less: true,
        },
        signer_seeds,
    )?;
    Ok(true)
}
