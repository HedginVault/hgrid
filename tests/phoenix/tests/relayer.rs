//! Task 9: relayer place, cancel, halt and arm_stops.
use hgrid::{constants::pause, GridMode, GridStatus, HaltReason, Side::*};
use hgrid_phoenix_tests::*;
use phoenix_cpi::PhoenixSide;

const MARGIN: u64 = 3_000 * USDC;

fn grid(mode: GridMode) -> (HgridHarness, User) {
    grid_with(mode, |_, _| {})
}

fn grid_with(
    mode: GridMode,
    edit: impl FnOnce(&HgridHarness, &mut hgrid::CreateGridArgs),
) -> (HgridHarness, User) {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(10_000 * USDC);
    let mut args = sol_args(&h, 1, mode, MARGIN);
    edit(&h, &mut args);
    ok("create", &h.create_grid(&user, SOL, args));
    (h, user)
}

/// Levels at $145.90 + k: level 4 ($149.90) sits just under the fixture's spline, so a taker
/// sell capped there fills the grid's bid rather than the spline.
fn near_spread(h: &HgridHarness, args: &mut hgrid::CreateGridArgs) {
    args.lower_ticks = h.price_ticks(SOL, 145.9);
}

/// Orders in `after` that aren't in `before` (multiset difference).
fn added(before: &[(bool, u64, u64)], after: &[(bool, u64, u64)]) -> Vec<(bool, u64, u64)> {
    let mut rest = before.to_vec();
    let mut added = vec![];
    for order in after {
        match rest.iter().position(|o| o == order) {
            Some(i) => {
                rest.remove(i);
            }
            None => added.push(*order),
        }
    }
    added.sort();
    added
}

fn price(h: &HgridHarness, user: &User, level: u16) -> u64 {
    let grid = h.grid(&user.grid(1));
    grid.lower_ticks + level as u64 * grid.step_ticks
}

fn position(h: &HgridHarness, user: &User) -> i64 {
    h.trader(&user.child(1)).position(h.asset_id(SOL))
}

#[test]
fn place_neutral_ladder() {
    let (mut h, user) = grid(GridMode::Neutral);
    let before = h.book_orders(SOL);

    let buys: Vec<_> = (0..5).map(|level| (level, Bid)).collect();
    let result = h.place_orders(&user, 1, SOL, &buys);
    ok("buys", &result);
    assert!(has_log(&result, "Phoenix Flight: Proxy"));
    println!("place_orders x5 cu={}", compute_units(&result));
    let sells: Vec<_> = (6..=10).map(|level| (level, Ask)).collect();
    ok("sells", &h.place_orders(&user, 1, SOL, &sells));

    let mut expected: Vec<_> = (0..5)
        .map(|level| (true, price(&h, &user, level), 100))
        .chain((6..=10).map(|level| (false, price(&h, &user, level), 100)))
        .collect();
    expected.sort();
    assert_eq!(added(&before, &h.book_orders(SOL)), expected);
    assert_eq!(position(&h, &user), 0);
}

/// S8: 12 orders fit one call; a 13th is refused.
#[test]
fn twelve_orders_per_call() {
    let (mut h, user) = grid(GridMode::Neutral);
    let mut orders: Vec<_> = (0..5).map(|level| (level, Bid)).collect();
    orders.extend((6..=10).map(|level| (level, Ask)));
    orders.extend([(0, Bid), (10, Ask)]);
    let result = h.place_orders(&user, 1, SOL, &orders);
    ok("12 orders", &result);
    println!("place_orders x12 cu={}", compute_units(&result));
    orders.push((1, Bid));
    err("13 orders", &h.place_orders(&user, 1, SOL, &orders), "InvalidGridParams");
}

/// A taker fills the grid's buy at level 4; the relayer counters at level 5. The maker fill pays
/// no builder fee on chain (S1: it goes Phoenix's off-chain pending path); every order went
/// through the Flight proxy.
#[test]
fn fill_and_counter() {
    let (mut h, user) = grid_with(GridMode::Neutral, near_spread);
    h.past_cooldown();
    ok("buy at 4", &h.place_orders(&user, 1, SOL, &[(4, Bid)]));
    let builder_before = h.builder_collateral();

    let fill = h.taker_ioc(SOL, PhoenixSide::Ask, 100, Some(price(&h, &user, 4)));
    ok("taker fills the buy", &fill);

    let before = h.book_orders(SOL);
    let result = h.place_orders(&user, 1, SOL, &[(5, Ask)]);
    ok("counter sell at 5", &result);
    assert!(has_log(&result, "Phoenix Flight: Proxy"));
    assert_eq!(position(&h, &user), 100, "the maker fill settled before the band read");
    assert_eq!(
        added(&before, &h.book_orders(SOL)),
        vec![(false, price(&h, &user, 5), 100)],
        "the counter order rests"
    );
    assert_eq!(h.builder_collateral(), builder_before, "no on-chain maker fee (S1)");
}

#[test]
fn level_above_n_rejected() {
    let (mut h, user) = grid(GridMode::Neutral);
    let before = h.book_orders(SOL);
    err("level 11", &h.place_orders(&user, 1, SOL, &[(11, Ask)]), "LevelOutOfRange");
    assert_eq!(h.book_orders(SOL), before);
}

/// Review Focus 4 (revised): a wrong-side order is a plain limit order, so it fills at once at
/// the level price or better, pays the Flight fee directly, and stays inside the band.
#[test]
fn crossing_order_fills_inside_band() {
    let (mut h, user) = grid(GridMode::Neutral);
    h.past_cooldown();
    let before = h.book_orders(SOL);
    let builder_before = h.builder_collateral();
    let result = h.place_orders(&user, 1, SOL, &[(0, Ask)]);
    ok("sell below the market", &result);
    assert!(has_log(&result, "collected fee"), "Flight charged the taker fill");
    assert!(h.builder_collateral() > builder_before);
    assert_eq!(position(&h, &user), -100);
    let virtual_quote = h.virtual_quote_lots(&user.child(1), h.asset_id(SOL));
    assert!(
        // 1 tick × 1 base lot = 10 quote lots ($0.001 × 0.01 SOL)
        virtual_quote as u64 >= price(&h, &user, 0) * 100 * 10,
        "sold at the level price or better"
    );
    let resting = added(&before, &h.book_orders(SOL));
    assert!(
        !resting.contains(&(false, price(&h, &user, 0), 100)),
        "nothing rests: {resting:?}"
    );
}

/// Review Focus 4: on a Long grid already at `+size × n`, a further buy is refused and nothing
/// rests.
#[test]
fn band_exceeded_rejected() {
    let (mut h, user) = grid_with(GridMode::Long, |_, args| args.start_level = 0);
    assert_eq!(position(&h, &user), 1_000);
    let before = h.book_orders(SOL);
    err(
        "buy past the band",
        &h.place_orders(&user, 1, SOL, &[(0, Bid)]),
        "PositionBandExceeded",
    );
    assert_eq!(h.book_orders(SOL), before);
    ok("a sell is fine", &h.place_orders(&user, 1, SOL, &[(10, Ask)]));
}

#[test]
fn non_relayer_rejected() {
    let (mut h, user) = grid(GridMode::Neutral);
    let ix = h.relayer_ix(
        &user,
        &user.seed,
        1,
        SOL,
        hgrid::instruction::PlaceOrders {
            orders: vec![hgrid::PlaceOrder { level: 0, side: Bid }],
        },
    );
    err("owner as relayer", &h.send(&[ix], &user.seed), "NotRelayer");
}

#[test]
fn paused_place_rejected() {
    let (mut h, user) = grid(GridMode::Neutral);
    h.set_paused(pause::PLACE);
    err("paused", &h.place_orders(&user, 1, SOL, &[(0, Bid)]), "Paused");
    ok("cancel still works", &h.cancel_all(&user, 1, SOL));
}

#[test]
fn halted_grid_place_rejected() {
    let (mut h, user) = grid(GridMode::Neutral);
    ok("halt", &h.halt_grid(&user, 1, SOL, HaltReason::Other));
    err("place", &h.place_orders(&user, 1, SOL, &[(0, Bid)]), "GridNotRunning");
    err("halt again", &h.halt_grid(&user, 1, SOL, HaltReason::Other), "GridNotRunning");
}

#[test]
fn halt_cancels_all() {
    let (mut h, user) = grid(GridMode::Neutral);
    let before = h.book_orders(SOL);
    ok("ladder", &h.place_orders(&user, 1, SOL, &[(0, Bid), (1, Bid), (9, Ask)]));
    ok("halt", &h.halt_grid(&user, 1, SOL, HaltReason::StopFired));
    assert_eq!(h.book_orders(SOL), before);
    let grid = h.grid(&user.grid(1));
    assert_eq!(grid.status, GridStatus::Halted);
    assert_eq!(grid.halt_reason, HaltReason::StopFired);
}

/// S9: a Neutral grid stores its stops; the relayer arms them (stored prices only) once the
/// child holds a position, and only Phoenix's keeper fires them. Resting orders survive.
#[test]
fn arm_stops_after_first_fill() {
    let (mut h, user) = grid_with(GridMode::Neutral, |h, args| {
        near_spread(h, args);
        args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
        args.take_profit_ticks = h.price_ticks(SOL, 160.0);
    });
    h.past_cooldown();
    err("flat", &h.arm_stops(&user, 1, SOL), "NoPosition");

    ok("buys", &h.place_orders(&user, 1, SOL, &[(4, Bid), (3, Bid)]));
    ok("fill", &h.taker_ioc(SOL, PhoenixSide::Ask, 100, Some(price(&h, &user, 4))));
    // the place settles the maker fill; arm_stops in the same transaction then sees it
    let place = h.relayer_ix(
        &user,
        RELAYER,
        1,
        SOL,
        hgrid::instruction::PlaceOrders {
            orders: vec![hgrid::PlaceOrder { level: 5, side: Ask }],
        },
    );
    let arm = h.relayer_ix(&user, RELAYER, 1, SOL, hgrid::instruction::ArmStops {});
    let result = h.send(&[place, arm], RELAYER);
    ok("place + arm", &result);
    assert_eq!(h.armed_stop(&user, 1), Some(1));
    err("armed twice", &h.arm_stops(&user, 1, SOL), "StopArmed");

    // the keeper fires the stop-loss below 140; the grid's resting orders survive
    h.move_price(SOL, 139.0);
    let resting = h.book_orders(SOL).len();
    let execute = h.execute_conditional_ix(&user.child(1), SOL, 1, true);
    ok("keeper executes", &h.send(&[execute], "payer"));
    assert_eq!(position(&h, &user), 0);
    assert_eq!(h.armed_stop(&user, 1), None);
    assert!(h.book_orders(SOL).len() >= resting - 1, "resting orders survive the stop");
    ok("halt", &h.halt_grid(&user, 1, SOL, HaltReason::StopFired));
}

#[test]
fn arm_stops_without_prices_rejected() {
    let (mut h, user) = grid(GridMode::Long);
    err("no prices", &h.arm_stops(&user, 1, SOL), "NoStops");
}

/// Review Focus 1: a child freed by `close_grid` after it was stopped out at a loss, then reused.
/// Stand-in for a liquidation: the fixture can't liquidate (no builder for Phoenix's
/// `liquidate_via_market_order`, and its markets set `max_liquidation_size_base_lots = 0`), so a
/// keeper-executed stop closes the position at a loss instead. What the test checks is the same:
/// the sweep returns what was left and the reused child starts clean.
#[test]
fn liquidated_child_reused_clean() {
    let (mut h, user) = grid_with(GridMode::Long, |h, args| {
        args.margin_amount = 400 * USDC;
        args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    });
    h.past_cooldown();
    ok("ladder", &h.place_orders(&user, 1, SOL, &[(0, Bid), (9, Ask)]));
    h.move_price(SOL, 138.0);
    let execute = h.execute_conditional_ix(&user.child(1), SOL, 1, true);
    ok("stopped out", &h.send(&[execute], "payer"));
    ok("halt", &h.halt_grid(&user, 1, SOL, HaltReason::Liquidated));

    let cross_before = h.trader(&user.cross).header.quote_lot_collateral;
    ok("stop", &h.stop_grid(&user, 1, SOL));
    ok("close", &h.close_grid(&user, 1, SOL));
    let left = h.trader(&user.cross).header.quote_lot_collateral - cross_before;
    assert!(left > 0 && left < 400 * USDC as i64, "swept the remainder: {left}");
    assert_eq!(h.trader(&user.child(1)).header.quote_lot_collateral, 0);

    h.warp(1, 150.0);
    ok(
        "reuse child 1",
        &h.create_grid(&user, SOL, sol_args(&h, 1, GridMode::Neutral, 500 * USDC)),
    );
    let child = h.trader(&user.child(1));
    assert_eq!(child.position(h.asset_id(SOL)), 0);
    assert_eq!(child.header.quote_lot_collateral, 500 * USDC as i64);
    assert_eq!(h.armed_stop(&user, 1), None);
}

fn armed_side(h: &HgridHarness, user: &User) -> Option<PhoenixSide> {
    let data = h
        .ctx
        .account_data(&phoenix_cpi::conditional_orders_address(&user.child(1)));
    phoenix_cpi::parse_armed_conditional_order_side(&data).map(|(_, side)| side)
}

/// Review M1: a Neutral grid armed while long, then flipped short, gets its stop re-armed on the
/// buy side; re-arming on the right side is still refused.
#[test]
fn neutral_stop_rearmed_after_flip() {
    let (mut h, user) = grid_with(GridMode::Neutral, |h, args| {
        near_spread(h, args);
        args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
        args.take_profit_ticks = h.price_ticks(SOL, 160.0);
    });
    h.past_cooldown();
    ok("buy", &h.place_orders(&user, 1, SOL, &[(4, Bid)]));
    ok("fill", &h.taker_ioc(SOL, PhoenixSide::Ask, 100, Some(price(&h, &user, 4))));
    let place = h.relayer_ix(
        &user,
        RELAYER,
        1,
        SOL,
        hgrid::instruction::PlaceOrders {
            orders: vec![hgrid::PlaceOrder { level: 9, side: Ask }],
        },
    );
    let arm = h.relayer_ix(&user, RELAYER, 1, SOL, hgrid::instruction::ArmStops {});
    ok("place + arm", &h.send(&[place, arm], RELAYER));
    assert_eq!(position(&h, &user), 100);
    assert_eq!(armed_side(&h, &user), Some(PhoenixSide::Ask));

    // two sells below the market fill at once: +100 -> -100
    ok("flip", &h.place_orders(&user, 1, SOL, &[(0, Ask), (0, Ask)]));
    assert_eq!(position(&h, &user), -100);
    ok("re-arm", &h.arm_stops(&user, 1, SOL));
    assert_eq!(armed_side(&h, &user), Some(PhoenixSide::Bid));
    assert_eq!(h.armed_stop(&user, 1), Some(1), "the cancelled slot is reused");
    err("same side", &h.arm_stops(&user, 1, SOL), "StopArmed");
}
