//! Task 11: two users, three grids, from creation to everyone's exit.
use hgrid::{GridMode, HaltReason, Side::*};
use hgrid_phoenix_tests::*;
use phoenix_cpi::PhoenixSide;

fn warp_all(h: &mut HgridHarness, slots: u64, sol: f64, eth: f64) {
    h.warp(slots, sol);
    h.move_price(ETH, eth);
}

fn assert_in_band(h: &HgridHarness, user: &User, index: u8) {
    let grid = h.grid(&user.grid(index));
    let position = h.trader(&user.child(index)).position(grid.asset_id);
    assert!(
        position <= grid.max_long_lots as i64 && position >= -(grid.max_short_lots as i64),
        "child {index} position {position} outside [-{}, {}]",
        grid.max_short_lots,
        grid.max_long_lots
    );
}

fn relay(h: &mut HgridHarness, user: &User, index: u8, symbol: &str, orders: &[(u16, hgrid::Side)]) {
    ok("relayer", &h.grid_place_orders(user, index, symbol, orders));
    assert_in_band(h, user, index);
}

fn exit_grid(h: &mut HgridHarness, user: &User, index: u8, symbol: &str, buy_cap: f64, sell_cap: f64) {
    let grid = h.grid(&user.grid(index));
    if grid.status != hgrid::GridStatus::Stopped {
        ok("stop", &h.grid_stop(user, index, symbol));
    }
    let position = h.trader(&user.child(index)).position(grid.asset_id);
    if position != 0 {
        let cap = if position > 0 { sell_cap } else { buy_cap };
        let result = h.grid_close_position(user, index, symbol, position.unsigned_abs(), h.price_ticks(symbol, cap));
        ok("close position", &result);
    }
    ok("close grid", &h.grid_close(user, index, symbol));
}

#[test]
fn two_users_three_grids() {
    let mut h = HgridHarness::with_config();
    h.move_price(ETH, 3_500.0);
    let builder_start = h.builder_collateral();
    let a = h.new_wallet(20_000 * USDC);
    let a_lamports = h.lamports(&a.key);
    ok("A init", &h.user_initialize(&a));
    ok("A deposit", &h.user_deposit(&a, 20_000 * USDC));
    let b = h.new_user(10_000 * USDC);

    // A: Neutral and Long on SOL (children 1 and 2), levels $145.90 + k
    let mut neutral = sol_args(&h, 1, GridMode::Neutral, 3_000 * USDC);
    neutral.lower_ticks = h.price_ticks(SOL, 145.9);
    ok("A neutral", &h.grid_create(&a, SOL, neutral));
    let mut long = sol_args(&h, 2, GridMode::Long, 3_000 * USDC);
    long.lower_ticks = h.price_ticks(SOL, 145.9);
    long.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    ok("A long", &h.grid_create(&a, SOL, long));
    assert_eq!(h.armed_stop(&a, 2), Some(1));

    // B: Short on ETH, $3,450..$3,550 by $10
    let short = hgrid::GridCreateArgs {
        margin: hgrid::GridMarginArgs::Isolated {
            child_index: 1,
            amount: 3_000 * USDC,
        },
        mode: GridMode::Short,
        lower_ticks: h.price_ticks(ETH, 3_450.0),
        step_ticks: h.price_ticks(ETH, 10.0),
        levels: 10,
        size_lots: 10,
        start_level: 5,
        open_worst_price_ticks: h.price_ticks(ETH, 3_400.0),
        stop_loss_ticks: h.price_ticks(ETH, 3_700.0),
        take_profit_ticks: 0,
    };
    ok("B short", &h.grid_create(&b, ETH, short));
    assert_eq!(h.trader(&b.child(1)).position(h.asset_id(ETH)), -50);
    warp_all(&mut h, COOLDOWN_SLOTS + 1, 150.0, 3_500.0);

    // the relayer lays the ladders
    relay(&mut h, &a, 1, SOL, &[(0, Bid), (1, Bid), (2, Bid), (3, Bid), (4, Bid), (6, Ask), (7, Ask), (8, Ask), (9, Ask), (10, Ask)]);
    relay(&mut h, &a, 2, SOL, &[(0, Bid), (1, Bid), (2, Bid), (3, Bid), (4, Bid), (6, Ask), (7, Ask), (8, Ask), (9, Ask), (10, Ask)]);
    relay(&mut h, &b, 1, ETH, &[(0, Bid), (1, Bid), (2, Bid), (3, Bid), (4, Bid), (6, Ask), (7, Ask)]);

    // fills on A's grids produce counter orders
    let level4 = h.price_ticks(SOL, 149.9);
    ok("taker sells", &h.taker_ioc(SOL, PhoenixSide::Ask, 200, Some(level4)));
    relay(&mut h, &a, 1, SOL, &[(5, Ask)]);
    relay(&mut h, &a, 2, SOL, &[(5, Ask)]);
    assert_eq!(h.trader(&a.child(1)).position(h.asset_id(SOL)), 100);
    assert_eq!(h.trader(&a.child(2)).position(h.asset_id(SOL)), 600);
    ok("relayer resets A's neutral book", &h.grid_cancel_orders(&a, 1, SOL, hgrid::CancelArg::All));
    relay(&mut h, &a, 1, SOL, &[(3, Bid), (5, Ask)]);

    // B's grid: a taker lifts its ask at level 6 if it's the best; counter one level down
    let eth_before = h.trader(&b.child(1)).position(h.asset_id(ETH));
    ok("taker buys ETH", &h.taker_ioc(ETH, PhoenixSide::Bid, 10, Some(h.price_ticks(ETH, 3_510.0))));
    relay(&mut h, &b, 1, ETH, &[(4, Bid)]);
    let eth_after = h.trader(&b.child(1)).position(h.asset_id(ETH));
    println!("B ETH position {eth_before} -> {eth_after}");

    // A's Long hits its stop-loss: the keeper fires it, the relayer halts, the owner closes
    h.move_price(SOL, 139.0);
    let execute = h.execute_conditional_ix(&a.child(2), SOL, 1, true);
    ok("keeper fires the stop", &h.send(&[execute], "payer"));
    assert_eq!(h.trader(&a.child(2)).position(h.asset_id(SOL)), 0);
    ok("halt", &h.grid_halt(&a, 2, SOL, HaltReason::StopFired));
    exit_grid(&mut h, &a, 2, SOL, 160.0, 130.0);
    assert_eq!(h.trader(&a.child(2)).header.quote_lot_collateral, 0);

    // A reuses child 2
    warp_all(&mut h, 1, 150.0, 3_500.0);
    ok("A reuses child 2", &h.grid_create(&a, SOL, sol_args(&h, 2, GridMode::Neutral, 1_000 * USDC)));
    relay(&mut h, &a, 2, SOL, &[(0, Bid), (10, Ask)]);

    // everyone exits
    warp_all(&mut h, COOLDOWN_SLOTS + 1, 150.0, 3_500.0);
    exit_grid(&mut h, &a, 1, SOL, 160.0, 140.0);
    exit_grid(&mut h, &a, 2, SOL, 160.0, 140.0);
    exit_grid(&mut h, &b, 1, ETH, 3_600.0, 3_400.0);
    assert!(h.builder_collateral() > builder_start, "builder fees earned");

    warp_all(&mut h, COOLDOWN_SLOTS + 1, 150.0, 3_500.0);
    for user in [&a, &b] {
        let cross = h.trader(&user.cross).header.quote_lot_collateral as u64;
        ok("withdraw", &h.user_withdraw(user, cross));
        assert_eq!(h.trader(&user.cross).header.quote_lot_collateral, 0);
        ok("close user", &h.user_close(user));
        assert!(!h.account_exists(&user.account));
    }
    println!(
        "A got back {} USDC of 20,000; B {} of 10,000",
        h.token_balance(&a.usdc) as f64 / USDC as f64,
        h.token_balance(&b.usdc) as f64 / USDC as f64
    );
    // Grid and UserAccount rent came back; what A paid for is Phoenix's (trader and
    // conditional-orders accounts) plus transaction fees
    let phoenix_rent: u64 = [a.cross, a.child(1), a.child(2)]
        .iter()
        .map(|key| h.lamports(key))
        .chain(
            [a.child(1), a.child(2)]
                .iter()
                .map(|child| h.lamports(&phoenix_cpi::conditional_orders_address(child))),
        )
        .sum();
    let spent = a_lamports - h.lamports(&a.key);
    assert!(
        spent >= phoenix_rent && spent < phoenix_rent + 2_000_000,
        "only Phoenix rent and fees stay out: spent {spent}, phoenix {phoenix_rent}"
    );
}
