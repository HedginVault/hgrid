//! Task 8: grid_create with isolated child, opening and stops.
use hgrid::{constants::pause, events::OrdersPlaced, grid_math, GridMode, GridStatus};
use hgrid_phoenix_tests::*;

const MARGIN: u64 = 3_000 * USDC;

fn setup() -> (HgridHarness, User) {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(10_000 * USDC);
    (h, user)
}

#[test]
fn create_neutral_grid_funds_child() {
    let (mut h, user) = setup();
    let args = sol_args(&h, 1, GridMode::Neutral, MARGIN);
    let result = h.grid_create(&user, SOL, args.clone());
    ok("create", &result);
    println!("grid_create (new child, neutral) cu={}", compute_units(&result));

    let child = h.trader(&user.child(1));
    assert_eq!(child.header.authority, user.account);
    assert_eq!(child.header.max_positions, 1);
    assert_eq!(child.header.quote_lot_collateral, MARGIN as i64);
    assert!(has_log(&result, "Synced fee tier for child trader"));
    assert_eq!(
        h.data_len(&phoenix_cpi::conditional_orders_address(&user.child(1))),
        320,
        "capacity 2"
    );

    let grid = h.grid(&user.grid(1));
    assert_eq!(grid.status, GridStatus::Running);
    assert_eq!(grid.fee_bps, FEE_BPS);
    assert_eq!(grid.asset_id, h.asset_id(SOL));
    assert_eq!(grid.orderbook, h.market(SOL).orderbook);
    assert_eq!(
        (grid.lower_ticks, grid.step_ticks, grid.levels, grid.size_lots, grid.start_level),
        (args.lower_ticks, args.step_ticks, args.levels, args.size_lots, args.start_level)
    );
    assert_eq!(
        (grid.max_long_lots, grid.max_short_lots),
        grid_math::band(GridMode::Neutral, 10, 5, 100)
    );
    assert_eq!((grid.open_base_lots, grid.open_quote_lots), (0, 0));
    assert_eq!(grid.margin_quote_lots, MARGIN);

    let account = h.user_account(&user);
    assert_eq!(account.children_registered, 1 << 1);
    assert_eq!(account.children_in_use, 1 << 1);
    assert_eq!(account.open_grids, 1);
}

/// The opening goes through Flight with fee 0 (S2) and is read from the position entry (S6).
#[test]
fn create_long_grid_opens_position() {
    let (mut h, user) = setup();
    let builder_before = h.builder_collateral();
    let result = h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Long, MARGIN));
    ok("create", &result);
    println!("grid_create (new child, long) cu={}", compute_units(&result));
    assert!(has_log(&result, "Phoenix Flight: Proxy"), "opening went through Flight");
    assert!(!has_log(&result, "collected fee"), "fee-0 opening");
    assert_eq!(h.builder_collateral(), builder_before, "nothing charged");

    let child = user.child(1);
    let position = h.trader(&child).position(h.asset_id(SOL));
    assert_eq!(position, 500);
    let grid = h.grid(&user.grid(1));
    assert_eq!(grid.open_base_lots, 500);
    assert_eq!(
        grid.open_quote_lots as i64,
        -h.virtual_quote_lots(&child, h.asset_id(SOL))
    );
    assert!(grid.open_quote_lots > 0);
}

#[test]
fn create_short_grid_opens_position() {
    let (mut h, user) = setup();
    ok("create", &h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Short, MARGIN)));
    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), -500);
    assert_eq!(h.grid(&user.grid(1)).open_base_lots, -500);
}

#[test]
fn opening_not_filled_creates_nothing() {
    let (mut h, user) = setup();
    let mut args = sol_args(&h, 1, GridMode::Long, MARGIN);
    args.open_worst_price_ticks = h.price_ticks(SOL, 140.0);
    let cross_before = h.trader(&user.cross).header.quote_lot_collateral;
    let result = h.grid_create(&user, SOL, args);
    assert!(result.is_err(), "worst price below the ask");

    assert!(!h.account_exists(&user.grid(1)));
    assert_eq!(h.trader(&user.cross).header.quote_lot_collateral, cross_before);
    assert!(!h.account_exists(&user.child(1)), "registration rolled back");
    assert_eq!(h.user_account(&user).children_in_use, 0);
}

/// Review Focus 2: a Long grid at its top level has nothing to open and is still created.
#[test]
fn long_at_top_creates_without_opening() {
    let (mut h, user) = setup();
    let mut args = sol_args(&h, 1, GridMode::Long, MARGIN);
    args.start_level = 10;
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    let result = h.grid_create(&user, SOL, args);
    ok("create", &result);
    // no opening; its first order, a bid one level down, crosses the ask and fills inside the
    // create at fee 0, so the deposit cooldown can't fail it (INITIAL_ORDERS_FEE_BPS)
    assert_eq!(event::<OrdersPlaced>(&result).map(|e| e.levels), Some(vec![9]));
    assert!(!has_log(&result, "collected fee"), "fee-0 first orders");
    let grid = h.grid(&user.grid(1));
    assert_eq!(grid.open_base_lots, 0);
    assert_eq!((grid.max_long_lots, grid.max_short_lots), (1_000, 0));
    assert_eq!(grid.stop_loss_ticks, h.price_ticks(SOL, 140.0), "stored");
    assert_eq!(h.armed_stop(&user, 1), None, "not placed on a flat child (S9)");

    let mut args = sol_args(&h, 2, GridMode::Short, MARGIN);
    args.start_level = 0;
    let result = h.grid_create(&user, SOL, args);
    ok("short at bottom", &result);
    assert_eq!(event::<OrdersPlaced>(&result).map(|e| e.levels), Some(vec![1]));
    assert_eq!(h.grid(&user.grid(2)).open_base_lots, 0);
}

#[test]
fn child_in_use_rejected() {
    let (mut h, user) = setup();
    ok("first", &h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN)));
    let result = h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN));
    // The live Grid PDA is the first line: Anchor's `init` runs before the `ChildInUse`
    // constraint, so the System Program refuses first ("already in use").
    assert!(result.is_err());
    assert!(has_log(&result, "already in use"), "{}", logs(&result));
    assert_eq!(h.trader(&user.child(1)).header.quote_lot_collateral, MARGIN as i64);
}

#[test]
fn child_index_0_or_101_rejected() {
    let (mut h, user) = setup();
    for index in [0, 101] {
        let result = h.grid_create(&user, SOL, sol_args(&h, index, GridMode::Neutral, MARGIN));
        err(&format!("child {index}"), &result, "InvalidChildIndex");
    }
}

#[test]
fn paused_new_grids_rejected() {
    let (mut h, user) = setup();
    h.set_paused(pause::NEW_GRIDS);
    let result = h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN));
    err("paused", &result, "Paused");
}

#[test]
fn other_owner_rejected() {
    let (mut h, user) = setup();
    let stranger = h.new_user(0);
    let mut ix = h.grid_create_ix(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN));
    ix.accounts[0].pubkey = stranger.key;
    err("stranger", &h.send(&[ix], &stranger.seed), "Unauthorized");
}

/// A Long grid opens a position, so its stops are placed right away as one Percent(100) order.
#[test]
fn stops_placed_on_child() {
    let (mut h, user) = setup();
    let mut args = sol_args(&h, 1, GridMode::Long, MARGIN);
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    args.take_profit_ticks = h.price_ticks(SOL, 160.0);
    let result = h.grid_create(&user, SOL, args);
    ok("create", &result);
    assert_eq!(h.armed_stop(&user, 1), Some(1));
    assert_eq!(
        h.data_len(&phoenix_cpi::conditional_orders_address(&user.child(1))),
        320,
        "capacity 2 holds it without growing"
    );
    let size = h.transaction_size(&[h.grid_create_ix(&user, SOL, sol_args(&h, 2, GridMode::Long, MARGIN))], &user.key);
    println!("grid_create with stops cu={} size={size}", compute_units(&result));
}

#[test]
fn neutral_stops_stored_not_placed() {
    let (mut h, user) = setup();
    let mut args = sol_args(&h, 1, GridMode::Neutral, MARGIN);
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    args.take_profit_ticks = h.price_ticks(SOL, 160.0);
    ok("create", &h.grid_create(&user, SOL, args));
    assert_eq!(h.armed_stop(&user, 1), None);
    assert_eq!(h.grid(&user.grid(1)).take_profit_ticks, h.price_ticks(SOL, 160.0));
}

#[test]
fn inverted_stops_rejected() {
    let (mut h, user) = setup();
    let mut args = sol_args(&h, 1, GridMode::Long, MARGIN);
    args.stop_loss_ticks = h.price_ticks(SOL, 160.0);
    args.take_profit_ticks = h.price_ticks(SOL, 140.0);
    err("inverted", &h.grid_create(&user, SOL, args), "InvalidGridParams");
}

/// The book's orders that `after` has and `before` hasn't (one of each).
fn added(before: &[(bool, u64, u64)], after: &[(bool, u64, u64)]) -> Vec<(bool, u64, u64)> {
    let mut left = before.to_vec();
    after
        .iter()
        .filter(|order| match left.iter().position(|o| o == *order) {
            Some(i) => {
                left.remove(i);
                false
            }
            None => true,
        })
        .copied()
        .collect()
}

/// Dec 10, SOXL #4393: a funded child with no position and no order is swept back to its parent
/// by Phoenix's crank before the relayer's orders arrive. An isolated grid's create places the
/// nearest bid and ask itself, at fee 0, so the child is never idle.
#[test]
fn isolated_create_places_its_first_orders() {
    let (mut h, user) = setup();
    let before = h.book_orders(SOL);
    let result = h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN));
    ok("create", &result);
    println!("grid_create (new child, neutral, first orders) cu={}", compute_units(&result));
    assert_eq!(event::<OrdersPlaced>(&result).map(|e| e.levels), Some(vec![4, 6]));
    assert_eq!(
        added(&before, &h.book_orders(SOL)),
        vec![(false, h.price_ticks(SOL, 151.0), 100), (true, h.price_ticks(SOL, 149.0), 100)]
            .into_iter()
            .fold(Vec::new(), |mut v, o| {
                v.push(o);
                v.sort();
                v
            })
    );
    assert!(!has_log(&result, "collected fee"), "fee-0 first orders");
    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), 0, "both rest");
}

/// With placement paused the create places nothing, as the relayer can't either.
#[test]
fn create_while_placement_paused_places_nothing() {
    let (mut h, user) = setup();
    h.set_paused(pause::PLACE);
    let before = h.book_orders(SOL);
    let result = h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN));
    ok("create", &result);
    assert!(event::<OrdersPlaced>(&result).is_none());
    assert_eq!(h.book_orders(SOL), before);
}

/// A cross grid trades on the parent itself: nothing to sweep, so its create places no orders.
#[test]
fn cross_create_places_no_orders() {
    let (mut h, user) = setup();
    let before = h.book_orders(SOL);
    let result = h.grid_create(&user, SOL, cross_args(&h, SOL, GridMode::Neutral, 150.0, 1.0, 100));
    ok("create", &result);
    assert!(event::<OrdersPlaced>(&result).is_none());
    assert_eq!(h.book_orders(SOL), before);
}

/// The relayer then places the rest of the levels next to them: one order per level.
#[test]
fn relayer_places_the_rest_after_create() {
    use hgrid::Side::*;
    let (mut h, user) = setup();
    let before = h.book_orders(SOL);
    ok("create", &h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN)));
    let rest = [(0, Bid), (1, Bid), (2, Bid), (3, Bid), (7, Ask), (8, Ask), (9, Ask), (10, Ask)];
    ok("place", &h.grid_place_orders(&user, 1, SOL, &rest));
    let mut want: Vec<_> = (0..=10u16)
        .filter(|level| *level != 5)
        .map(|level| (level < 5, h.price_ticks(SOL, 145.0 + level as f64), 100))
        .collect();
    want.sort();
    assert_eq!(added(&before, &h.book_orders(SOL)), want);
}
