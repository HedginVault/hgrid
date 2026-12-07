//! `grid_relayer_close`: the relayer cancels a grid's orders and stop, closes its whole position
//! at market (reduce-only) and closes the grid, all or nothing.
use hgrid::{
    constants::pause, events::GridRelayerClosed, GridMode, GridStatus, HaltReason,
    RelayerCloseReason, Side::*,
};
use hgrid_phoenix_tests::*;

const MARGIN: u64 = 3_000 * USDC;
const DEPOSIT: u64 = 10_000 * USDC;

/// A Long isolated SOL grid on child 1 with a stop-loss at $140 (armed at creation) and four
/// resting orders.
fn long_grid(h: &mut HgridHarness) -> User {
    let user = h.new_user(DEPOSIT);
    let mut args = sol_args(h, 1, GridMode::Long, MARGIN);
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    ok("create", &h.grid_create(&user, SOL, args));
    ok(
        "relayer ladder",
        &h.grid_place_orders(&user, 1, SOL, &[(0, Bid), (1, Bid), (6, Ask), (7, Ask)]),
    );
    user
}

fn sol_position(h: &HgridHarness, user: &User, slot: impl Into<Slot>) -> i64 {
    h.trader(&user.trader(slot)).position(h.asset_id(SOL))
}

/// The relayer's close of `user`'s SOL grid `slot`, selling a long down to $140.
fn relayer_close(h: &mut HgridHarness, user: &User, slot: impl Into<Slot> + Copy) -> TxResult {
    let worst = h.price_ticks(SOL, 140.0);
    h.grid_relayer_close(user, slot, SOL, worst, RelayerCloseReason::TakeProfit)
}

/// The grid on child 1 is gone, its rent went to the owner, and its slot is free.
fn assert_closed(
    h: &HgridHarness,
    user: &User,
    grid: &anchor_lang::prelude::Pubkey,
    rent: u64,
    owner_before: u64,
) {
    assert!(!h.account_exists(grid), "grid account closed");
    assert_eq!(
        h.lamports(&user.key),
        owner_before + rent,
        "the owner gets the rent"
    );
    assert_eq!(sol_position(h, user, 1), 0, "flat");
    assert_eq!(
        h.trader(&user.child(1)).header.quote_lot_collateral,
        0,
        "child swept"
    );
    let account = h.user_account(user);
    assert_eq!(
        (account.children_in_use, account.open_grids),
        (0, 0),
        "slot free"
    );
}

#[test]
fn closes_running_isolated_with_position() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.past_cooldown();
    assert!(sol_position(&h, &user, 1) > 0);
    assert!(h.armed_stop(&user, 1).is_some());

    let grid = user.grid(1);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);
    let position = sol_position(&h, &user, 1);
    let child_before = h.trader(&user.child(1)).header.quote_lot_collateral;
    let cross_before = h.trader(&user.cross).header.quote_lot_collateral;
    let book_before = h.book_orders(SOL).len();

    let result = relayer_close(&mut h, &user, 1);
    ok("relayer close", &result);
    assert!(
        has_log(&result, "collected fee"),
        "the IOC went through Flight"
    );

    assert_closed(&h, &user, &grid, rent, owner_before);
    assert_eq!(h.armed_stop(&user, 1), None, "stop cancelled");
    assert!(
        h.book_orders(SOL).len() <= book_before - 4,
        "grid orders cancelled"
    );
    let swept = h.trader(&user.cross).header.quote_lot_collateral - cross_before;
    assert!(
        (swept - child_before).abs() < 30 * USDC as i64,
        "the child's collateral, less fees and PnL, moved to the cross trader: {swept} vs {child_before}"
    );

    let event: GridRelayerClosed = event(&result).expect("GridRelayerClosed");
    assert_eq!(event.grid, grid);
    assert_eq!(event.reason, RelayerCloseReason::TakeProfit);
    assert_eq!(event.base_lots, position, "the whole long was sold");
    // the long's cost was negative; selling ~5 SOL near $150 (1 base lot x 1 tick = 10 quote lots)
    let notional = h.price_ticks(SOL, 150.0) as i64 * position * 10;
    assert!(
        event.quote_lots < 0 && (-event.quote_lots - notional).abs() < notional / 20,
        "quote_lots {} vs notional {notional}",
        event.quote_lots
    );
    assert_eq!(
        event.swept_quote_lots as i64, swept,
        "the event reports the sweep"
    );
}

#[test]
fn closes_running_cross_with_position() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(DEPOSIT);
    let mut sol = sol_cross_args(&h, GridMode::Long);
    sol.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    ok("SOL cross", &h.grid_create(&user, SOL, sol));
    let mut eth = cross_args(&h, ETH, GridMode::Short, 3_500.0, 10.0, 100);
    eth.stop_loss_ticks = h.price_ticks(ETH, 3_600.0);
    ok("ETH cross", &h.grid_create(&user, ETH, eth));
    ok(
        "SOL ladder",
        &h.grid_place_orders(&user, CROSS, SOL, &[(0, Bid), (9, Ask)]),
    );
    ok(
        "ETH ladder",
        &h.grid_place_orders(&user, CROSS, ETH, &[(0, Bid), (1, Bid)]),
    );
    h.past_cooldown();
    h.move_price(BTC, 100_000.0);
    h.move_price(ETH, 3_500.0);

    let eth_book = h.book_orders(ETH);
    let eth_position = h.trader(&user.cross).position(h.asset_id(ETH));
    assert_eq!(eth_position, -500);
    assert!(h.armed_stop_on(&user, CROSS, ETH).is_some());
    let grid = h.grid_key(&user, CROSS, SOL);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);

    ok("relayer close", &relayer_close(&mut h, &user, CROSS));

    assert!(!h.account_exists(&grid), "SOL grid closed");
    assert_eq!(
        h.lamports(&user.key),
        owner_before + rent,
        "the owner gets the rent"
    );
    assert_eq!(
        sol_position(&h, &user, CROSS),
        0,
        "SOL flat on the cross trader"
    );
    assert_eq!(
        h.armed_stop_on(&user, CROSS, SOL),
        None,
        "SOL stop cancelled"
    );

    assert_eq!(
        h.trader(&user.cross).position(h.asset_id(ETH)),
        eth_position,
        "ETH untouched"
    );
    assert!(
        h.armed_stop_on(&user, CROSS, ETH).is_some(),
        "ETH stop untouched"
    );
    assert_eq!(h.book_orders(ETH), eth_book, "ETH orders untouched");
    assert_eq!(
        h.grid(&h.grid_key(&user, CROSS, ETH)).status,
        GridStatus::Running
    );
    assert_eq!(h.user_account(&user).open_grids, 1);
}

#[test]
fn closes_flat_grid() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(DEPOSIT);
    ok(
        "create",
        &h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN)),
    );
    ok(
        "ladder",
        &h.grid_place_orders(&user, 1, SOL, &[(0, Bid), (10, Ask)]),
    );
    assert_eq!(sol_position(&h, &user, 1), 0);
    let grid = user.grid(1);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);

    let result = relayer_close(&mut h, &user, 1);
    ok("relayer close", &result);
    assert!(
        !has_log(&result, "Phoenix Flight: Proxy"),
        "no IOC on a flat grid"
    );
    assert_closed(&h, &user, &grid, rent, owner_before);
}

#[test]
fn closes_halted_grid() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("halt", &h.grid_halt(&user, 1, SOL, HaltReason::Other));
    assert!(
        h.armed_stop(&user, 1).is_some(),
        "a halt leaves the stop armed"
    );
    h.past_cooldown();
    let grid = user.grid(1);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);

    ok("relayer close", &relayer_close(&mut h, &user, 1));
    assert_closed(&h, &user, &grid, rent, owner_before);
    assert_eq!(h.armed_stop(&user, 1), None);
}

#[test]
fn closes_stopped_grid_after_owner_part_close() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("owner stops", &h.grid_stop(&user, 1, SOL));
    h.past_cooldown();
    let position = sol_position(&h, &user, 1);
    let quarter = position as u64 / 4;
    ok(
        "owner closes 25%",
        &h.grid_close_position(&user, 1, SOL, quarter, h.price_ticks(SOL, 140.0)),
    );
    assert_eq!(sol_position(&h, &user, 1), position - quarter as i64);
    let grid = user.grid(1);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);

    ok("relayer closes the rest", &relayer_close(&mut h, &user, 1));
    assert_closed(&h, &user, &grid, rent, owner_before);
}

/// An IOC that can't fill within `worst_price_ticks` leaves the position, so the flat check fails
/// and the whole instruction reverts: the grid still runs with its orders and stop.
#[test]
fn thin_book_reverts_everything() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.past_cooldown();
    let position = sol_position(&h, &user, 1);
    let book = h.book_orders(SOL);
    let stop = h.armed_stop(&user, 1);
    assert!(stop.is_some());

    // a sell no lower than $200 can't fill at a $150 market
    let worst = h.price_ticks(SOL, 200.0);
    let result = h.grid_relayer_close(&user, 1, SOL, worst, RelayerCloseReason::StopLoss);
    err("thin book", &result, "PositionNotFlat");

    let grid = h.grid(&user.grid(1));
    assert_eq!(grid.status, GridStatus::Running);
    assert_eq!(sol_position(&h, &user, 1), position);
    assert_eq!(h.book_orders(SOL), book, "orders still rest");
    assert_eq!(h.armed_stop(&user, 1), stop, "stop still armed");
    assert_eq!(h.user_account(&user).open_grids, 1);
}

#[test]
fn refuses_non_relayer() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let worst = h.price_ticks(SOL, 140.0);
    let ix = h.grid_relayer_close_ix(
        &user,
        &user.seed,
        1,
        SOL,
        worst,
        RelayerCloseReason::Other,
        true,
    );
    err("owner as relayer", &h.send(&[ix], &user.seed), "NotRelayer");
    assert!(h.account_exists(&user.grid(1)));
}

/// `RELAYER_CLOSE` blocks the relayer's close on its own; `PLACE` doesn't.
#[test]
fn refuses_when_paused() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.past_cooldown();
    h.set_paused(pause::RELAYER_CLOSE);
    err("paused", &relayer_close(&mut h, &user, 1), "Paused");
    h.set_paused(pause::PLACE);
    ok("PLACE alone", &relayer_close(&mut h, &user, 1));
    assert!(!h.account_exists(&user.grid(1)));
}

/// The worst case in one instruction: orders, an armed stop and a position, closed through
/// Flight, then the sweep.
#[test]
fn fits_compute() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.past_cooldown();
    let worst = h.price_ticks(SOL, 140.0);
    let ix = h.grid_relayer_close_ix(
        &user,
        RELAYER,
        1,
        SOL,
        worst,
        RelayerCloseReason::TakeProfit,
        true,
    );
    let size = h.transaction_size(&[ix.clone()], &h.signer(RELAYER));
    let accounts = ix.accounts.len();
    let result = h.send(&[ix], RELAYER);
    ok("relayer close", &result);
    let cu = compute_units(&result);
    println!(
        "grid_relayer_close cu={cu} accounts={accounts} tx_bytes={size} depth={}",
        max_invoke_depth(&result)
    );
    assert!(cu < 1_400_000, "{cu} CU");
    assert!(size <= 1_232, "{size} bytes");
}

/// Another wallet passed as `owner` can't take the grid's rent.
#[test]
fn refuses_wrong_owner() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let thief = h.wallet();
    let worst = h.price_ticks(SOL, 140.0);
    let mut ix = h.grid_relayer_close_ix(
        &user,
        RELAYER,
        1,
        SOL,
        worst,
        RelayerCloseReason::Other,
        true,
    );
    let owner = ix
        .accounts
        .iter()
        .position(|meta| meta.pubkey == user.key)
        .unwrap();
    ix.accounts[owner].pubkey = thief.key;
    err("wrong owner", &h.send(&[ix], RELAYER), "Unauthorized");
    assert!(h.account_exists(&user.grid(1)));
}

/// A grid of another user can't be closed through this user's accounts.
#[test]
fn refuses_grid_of_another_user() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let other = long_grid(&mut h);
    let worst = h.price_ticks(SOL, 140.0);
    let mut ix = h.grid_relayer_close_ix(
        &user,
        RELAYER,
        1,
        SOL,
        worst,
        RelayerCloseReason::Other,
        true,
    );
    let grid = ix
        .accounts
        .iter()
        .position(|meta| meta.pubkey == user.grid(1))
        .unwrap();
    ix.accounts[grid].pubkey = other.grid(1);
    err(
        "other user's grid",
        &h.send(&[ix], RELAYER),
        "InvalidPhoenixAccount",
    );
    assert!(h.account_exists(&user.grid(1)));
    assert!(h.account_exists(&other.grid(1)));
}

/// Without the Flight accounts the IOC goes straight to Phoenix: no builder fee.
#[test]
fn closes_without_flight() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.past_cooldown();
    let grid = user.grid(1);
    let rent = h.lamports(&grid);
    let owner_before = h.lamports(&user.key);
    let builder_before = h.builder_collateral();
    let worst = h.price_ticks(SOL, 140.0);
    let ix = h.grid_relayer_close_ix(
        &user,
        RELAYER,
        1,
        SOL,
        worst,
        RelayerCloseReason::StopLoss,
        false,
    );

    let result = h.send(&[ix], RELAYER);
    ok("relayer close direct", &result);
    assert!(!has_log(&result, "Phoenix Flight: Proxy"));
    assert_eq!(h.builder_collateral(), builder_before, "no builder fee");
    assert_closed(&h, &user, &grid, rent, owner_before);
    let event: GridRelayerClosed = event(&result).expect("GridRelayerClosed");
    assert_eq!(event.reason, RelayerCloseReason::StopLoss);
    assert!(event.base_lots > 0);
}
