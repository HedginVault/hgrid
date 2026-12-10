//! Pure grid arithmetic: level prices, the position band, the opening order and the stop order.
use phoenix_cpi::{
    PhoenixConditionalSize, PhoenixPositionConditionalOrder, PhoenixSide, PhoenixTriggerKind,
    PhoenixTriggerOrder,
};

use crate::{
    constants::STOP_SLIPPAGE_BPS,
    error::HgridError,
    state::{GridMode, Side},
};

pub type MathResult<T> = core::result::Result<T, HgridError>;

pub fn validate_params(
    levels: u16,
    lower: u64,
    step: u64,
    size: u64,
    start: u16,
) -> MathResult<()> {
    let top = (levels as u64)
        .checked_mul(step)
        .and_then(|span| span.checked_add(lower));
    if levels < 2 || step == 0 || size == 0 || start > levels || top.is_none() {
        return Err(HgridError::InvalidGridParams);
    }
    // the band's largest value, size × levels, must fit too
    size.checked_mul(levels as u64)
        .filter(|lots| *lots <= i64::MAX as u64)
        .ok_or(HgridError::InvalidGridParams)?;
    Ok(())
}

pub fn level_price(lower: u64, step: u64, levels: u16, level: u16) -> MathResult<u64> {
    if level > levels {
        return Err(HgridError::LevelOutOfRange);
    }
    (level as u64)
        .checked_mul(step)
        .and_then(|span| span.checked_add(lower))
        .ok_or(HgridError::MathOverflow)
}

/// `(max_long_lots, max_short_lots)`; see accounts.md § What the mode becomes on chain.
pub fn band(mode: GridMode, levels: u16, start: u16, size: u64) -> (u64, u64) {
    let (n, e) = (levels as u64, start as u64);
    match mode {
        GridMode::Neutral => (size * e, size * (n - e)),
        GridMode::Long => (size * n, 0),
        GridMode::Short => (0, size * n),
    }
}

/// The opening order: Long buys `size × (n − e)`, Short sells `size × e`.
pub fn opening(mode: GridMode, levels: u16, start: u16, size: u64) -> Option<(Side, u64)> {
    let (side, lots) = match mode {
        GridMode::Neutral => return None,
        GridMode::Long => (Side::Bid, size * (levels - start) as u64),
        GridMode::Short => (Side::Ask, size * start as u64),
    };
    (lots > 0).then_some((side, lots))
}

/// The orders `grid_create` places on an isolated grid, so its funded child never sits without
/// a position or a resting order: Phoenix's crank moves an idle child's collateral back to its
/// parent, and the relayer's orders then find nothing to back them (Dec 10, SOXL #4393: swept 1 s
/// after the create). The nearest level below the start (a bid) and the nearest above (an ask),
/// those that exist; the relayer places the rest.
pub fn initial_orders(levels: u16, start: u16) -> Vec<(u16, Side)> {
    let mut orders = Vec::with_capacity(2);
    if start > 0 {
        orders.push((start - 1, Side::Bid));
    }
    if start < levels {
        orders.push((start + 1, Side::Ask));
    }
    orders
}

/// Whether an order of `size` on `side`, with the child at `position`, stays inside the band.
pub fn band_allows(position: i64, side: Side, size: u64, max_long: u64, max_short: u64) -> bool {
    let (position, size) = (position as i128, size as i128);
    match side {
        Side::Bid => position + size <= max_long as i128,
        Side::Ask => position - size >= -(max_short as i128),
    }
}

/// `(less, greater)` triggers of a grid's stop prices: the price that fires on a fall and the one
/// that fires on a rise. Long and Neutral: stop-loss below, take-profit above; Short: mirrored.
pub fn stop_triggers(mode: GridMode, stop_loss: u64, take_profit: u64) -> (u64, u64) {
    match mode {
        GridMode::Long | GridMode::Neutral => (stop_loss, take_profit),
        GridMode::Short => (take_profit, stop_loss),
    }
}

/// Stop prices are 0 (unset) or at most twice the grid's top price, and the fall trigger sits
/// below the rise trigger.
pub fn validate_stops(
    mode: GridMode,
    stop_loss: u64,
    take_profit: u64,
    lower: u64,
    step: u64,
    levels: u16,
) -> MathResult<()> {
    let ceiling = level_price(lower, step, levels, levels)?.saturating_mul(2);
    let (less, greater) = stop_triggers(mode, stop_loss, take_profit);
    if stop_loss > ceiling
        || take_profit > ceiling
        || (less != 0 && greater != 0 && less >= greater)
    {
        return Err(HgridError::InvalidGridParams);
    }
    Ok(())
}

/// The `Percent(100)` position conditional order closing a position of `position` base lots at
/// the grid's stored stop prices. `None` when no price is set or the position is flat.
pub fn stop_order(
    mode: GridMode,
    asset_id: u32,
    stop_loss: u64,
    take_profit: u64,
    position: i64,
) -> MathResult<Option<PhoenixPositionConditionalOrder>> {
    let (less, greater) = stop_triggers(mode, stop_loss, take_profit);
    if position == 0 || (less == 0 && greater == 0) {
        return Ok(None);
    }
    let trade_side = if position > 0 {
        PhoenixSide::Ask
    } else {
        PhoenixSide::Bid
    };
    let trigger = |price: u64| -> MathResult<Option<PhoenixTriggerOrder>> {
        if price == 0 {
            return Ok(None);
        }
        let factor = match trade_side {
            PhoenixSide::Ask => 10_000 - STOP_SLIPPAGE_BPS,
            PhoenixSide::Bid => 10_000 + STOP_SLIPPAGE_BPS,
        };
        let execution = u64::try_from(price as u128 * factor as u128 / 10_000)
            .map_err(|_| HgridError::MathOverflow)?;
        Ok(Some(PhoenixTriggerOrder {
            trade_side,
            kind: PhoenixTriggerKind::Ioc,
            trigger_price_in_ticks: price,
            execution_price_in_ticks: execution.max(1),
        }))
    };
    Ok(Some(PhoenixPositionConditionalOrder {
        asset_id,
        greater: trigger(greater)?,
        less: trigger(less)?,
        size: PhoenixConditionalSize::Percent(100),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_bounded_by_twice_the_top() {
        // top = 100 + 10 × 10 = 200
        assert!(validate_stops(GridMode::Long, 90, 400, 100, 10, 10).is_ok());
        assert_eq!(
            validate_stops(GridMode::Long, 90, 401, 100, 10, 10),
            Err(HgridError::InvalidGridParams)
        );
        assert_eq!(
            validate_stops(GridMode::Short, 401, 0, 100, 10, 10),
            Err(HgridError::InvalidGridParams)
        );
        assert!(validate_stops(GridMode::Neutral, 0, 0, 100, 10, 10).is_ok());
    }

    #[test]
    fn stop_execution_price_overflow_is_an_error() {
        let order = stop_order(GridMode::Short, 0, u64::MAX, 0, -1);
        assert_eq!(order.err(), Some(HgridError::MathOverflow));
    }

    #[test]
    fn initial_orders_nearest_each_side() {
        assert_eq!(initial_orders(10, 5), vec![(4, Side::Bid), (6, Side::Ask)]);
        assert_eq!(initial_orders(10, 0), vec![(1, Side::Ask)]);
        assert_eq!(initial_orders(10, 10), vec![(9, Side::Bid)]);
        assert_eq!(initial_orders(2, 1), vec![(0, Side::Bid), (2, Side::Ask)]);
    }

    #[test]
    fn band_neutral_long_short() {
        assert_eq!(band(GridMode::Neutral, 10, 5, 100), (500, 500));
        assert_eq!(band(GridMode::Long, 10, 5, 100), (1000, 0));
        assert_eq!(band(GridMode::Short, 10, 5, 100), (0, 1000));
    }

    #[test]
    fn opening_long_short() {
        assert_eq!(opening(GridMode::Long, 10, 5, 100), Some((Side::Bid, 500)));
        assert_eq!(opening(GridMode::Short, 10, 5, 100), Some((Side::Ask, 500)));
        assert_eq!(opening(GridMode::Neutral, 10, 5, 100), None);
    }

    #[test]
    fn opening_at_edge_is_none() {
        assert_eq!(opening(GridMode::Long, 10, 10, 100), None);
        assert_eq!(opening(GridMode::Short, 10, 0, 100), None);
    }

    #[test]
    fn level_price_bounds() {
        assert_eq!(level_price(1_000, 10, 10, 10), Ok(1_100));
        assert_eq!(level_price(1_000, 10, 10, 0), Ok(1_000));
        assert_eq!(
            level_price(1_000, 10, 10, 11),
            Err(HgridError::LevelOutOfRange)
        );
    }

    #[test]
    fn validate_rejects() {
        assert!(validate_params(10, 1_000, 10, 100, 5).is_ok());
        for (levels, lower, step, size, start) in [
            (1, 1_000, 10, 100, 0),
            (10, 1_000, 0, 100, 5),
            (10, 1_000, 10, 0, 5),
            (10, 1_000, 10, 100, 11),
            (10, u64::MAX - 50, 10, 100, 5),
            (10, 1_000, 10, u64::MAX / 5, 5),
        ] {
            assert_eq!(
                validate_params(levels, lower, step, size, start),
                Err(HgridError::InvalidGridParams),
                "{levels} {lower} {step} {size} {start}"
            );
        }
    }

    #[test]
    fn band_allows_edges() {
        assert!(band_allows(400, Side::Bid, 100, 500, 500));
        assert!(!band_allows(401, Side::Bid, 100, 500, 500));
        assert!(band_allows(-400, Side::Ask, 100, 500, 500));
        assert!(!band_allows(-401, Side::Ask, 100, 500, 500));
        // a Long grid can't go short
        assert!(!band_allows(0, Side::Ask, 100, 1000, 0));
    }

    #[test]
    fn stop_order_sides_and_prices() {
        // Long: sell, stop-loss below, take-profit above
        let order = stop_order(GridMode::Long, 3, 1_000, 2_000, 50)
            .unwrap()
            .unwrap();
        let less = order.less.unwrap();
        let greater = order.greater.unwrap();
        assert_eq!(less.trade_side, PhoenixSide::Ask);
        assert_eq!(
            (less.trigger_price_in_ticks, less.execution_price_in_ticks),
            (1_000, 900)
        );
        assert_eq!(
            (
                greater.trigger_price_in_ticks,
                greater.execution_price_in_ticks
            ),
            (2_000, 1_800)
        );
        assert_eq!(order.size, PhoenixConditionalSize::Percent(100));

        // Short: buy, stop-loss above, take-profit below
        let order = stop_order(GridMode::Short, 3, 2_000, 1_000, -50)
            .unwrap()
            .unwrap();
        let greater = order.greater.unwrap();
        assert_eq!(greater.trade_side, PhoenixSide::Bid);
        assert_eq!(
            (
                greater.trigger_price_in_ticks,
                greater.execution_price_in_ticks
            ),
            (2_000, 2_200)
        );
        assert_eq!(order.less.unwrap().trigger_price_in_ticks, 1_000);

        // only one price
        let order = stop_order(GridMode::Long, 3, 1_000, 0, 50)
            .unwrap()
            .unwrap();
        assert!(order.greater.is_none());

        // flat or no prices: nothing to place
        assert_eq!(
            stop_order(GridMode::Neutral, 3, 1_000, 2_000, 0).unwrap(),
            None
        );
        assert_eq!(stop_order(GridMode::Long, 3, 0, 0, 50).unwrap(), None);
    }

    #[test]
    fn validate_stops_orders_the_triggers() {
        assert!(validate_stops(GridMode::Long, 1_000, 2_000, 1_000, 100, 10).is_ok());
        assert!(validate_stops(GridMode::Long, 2_000, 1_000, 1_000, 100, 10).is_err());
        assert!(validate_stops(GridMode::Short, 2_000, 1_000, 1_000, 100, 10).is_ok());
        assert!(validate_stops(GridMode::Short, 1_000, 2_000, 1_000, 100, 10).is_err());
        assert!(validate_stops(GridMode::Neutral, 0, 5, 1_000, 100, 10).is_ok());
    }
}
