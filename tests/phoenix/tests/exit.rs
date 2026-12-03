//! Task 10: owner grid controls and exit.
use hgrid::{constants::pause, instruction as ixs, GridMode, GridStatus, Side::*};
use hgrid_phoenix_tests::*;
use anchor_lang::prelude::Pubkey;

const MARGIN: u64 = 3_000 * USDC;
const DEPOSIT: u64 = 10_000 * USDC;

fn long_grid(h: &mut HgridHarness) -> User {
    let user = h.new_user(DEPOSIT);
    let mut args = sol_args(h, 1, GridMode::Long, MARGIN);
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    ok("create", &h.create_grid(&user, SOL, args));
    ok(
        "relayer ladder",
        &h.place_orders(&user, 1, SOL, &[(0, Bid), (1, Bid), (6, Ask), (7, Ask)]),
    );
    user
}

fn stop_trigger_less(h: &HgridHarness, user: &User, index: u8) -> u64 {
    let data = h
        .ctx
        .account_data(&phoenix_cpi::conditional_orders_address(&user.child(1)));
    let at = 96 + 112 * index as usize + 88;
    u64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

/// The owner exits alone: no relayer signs anything after the ladder.
fn exit(h: &mut HgridHarness, user: &User) {
    let before = h.book_orders(SOL).len();
    ok("stop", &h.stop_grid(user, 1, SOL));
    assert!(h.book_orders(SOL).len() <= before - 4, "grid orders cancelled");
    assert_eq!(h.armed_stop(user, 1), None, "stop cancelled");
    assert_eq!(h.grid(&user.grid(1)).status, GridStatus::Stopped);

    h.past_cooldown();
    let lots = h.trader(&user.child(1)).position(h.asset_id(SOL)) as u64;
    let result = h.close_position(user, 1, SOL, lots, h.price_ticks(SOL, 140.0));
    ok("close position", &result);
    assert!(has_log(&result, "collected fee"), "close_position pays the builder fee");
    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), 0);

    let rent = h.lamports(&user.grid(1));
    let wallet_before = h.lamports(&user.key);
    ok("close grid", &h.close_grid(user, 1, SOL));
    assert!(!h.account_exists(&user.grid(1)));
    assert!(h.lamports(&user.key) + 10_000 >= wallet_before + rent, "grid rent back");
    assert_eq!(h.trader(&user.child(1)).header.quote_lot_collateral, 0);
    let account = h.user_account(user);
    assert_eq!((account.children_in_use, account.open_grids), (0, 0));

    h.past_cooldown();
    let cross = h.trader(&user.cross).header.quote_lot_collateral as u64;
    ok("withdraw", &h.withdraw(user, cross));
    let back = h.token_balance(&user.usdc);
    assert!(
        back > DEPOSIT - 20 * USDC && back < DEPOSIT,
        "USDC back less fees and PnL: {back}"
    );
    ok("close user", &h.close_user(user));
}

#[test]
fn full_exit_without_relayer() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    exit(&mut h, &user);
}

/// Review Focus 3: every exit instruction works with `NEW_GRIDS | PLACE` paused.
#[test]
fn exit_while_paused() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    h.set_paused(pause::NEW_GRIDS | pause::PLACE);
    exit(&mut h, &user);
}

#[test]
fn close_grid_with_position_rejected() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    err("running", &h.close_grid(&user, 1, SOL), "GridNotStopped");
    ok("stop", &h.stop_grid(&user, 1, SOL));
    err("with position", &h.close_grid(&user, 1, SOL), "PositionNotFlat");
}

#[test]
fn close_position_on_running_rejected() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let result = h.close_position(&user, 1, SOL, 100, h.price_ticks(SOL, 140.0));
    err("running", &result, "GridNotStopped");
}

#[test]
fn add_margin_moves_collateral() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let child = h.trader(&user.child(1)).header.quote_lot_collateral;
    let cross = h.trader(&user.cross).header.quote_lot_collateral;
    ok("add", &h.add_margin(&user, 1, SOL, 500 * USDC));
    assert_eq!(
        h.trader(&user.child(1)).header.quote_lot_collateral,
        child + 500 * USDC as i64
    );
    assert_eq!(
        h.trader(&user.cross).header.quote_lot_collateral,
        cross - 500 * USDC as i64
    );
    assert_eq!(h.grid(&user.grid(1)).margin_quote_lots, MARGIN + 500 * USDC);
}

#[test]
fn set_stops_replaces_order() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let index = h.armed_stop(&user, 1).expect("armed at creation");
    assert_eq!(stop_trigger_less(&h, &user, index), h.price_ticks(SOL, 140.0));

    let result = h.set_stops(&user, 1, SOL, h.price_ticks(SOL, 138.0), h.price_ticks(SOL, 165.0));
    ok("set", &result);
    let index = h.armed_stop(&user, 1).expect("re-armed");
    assert_eq!(stop_trigger_less(&h, &user, index), h.price_ticks(SOL, 138.0));
    assert_eq!(
        h.data_len(&phoenix_cpi::conditional_orders_address(&user.child(1))),
        320,
        "the cancelled slot is reused"
    );
    let grid = h.grid(&user.grid(1));
    assert_eq!(
        (grid.stop_loss_ticks, grid.take_profit_ticks),
        (h.price_ticks(SOL, 138.0), h.price_ticks(SOL, 165.0))
    );

    ok("clear", &h.set_stops(&user, 1, SOL, 0, 0));
    assert_eq!(h.armed_stop(&user, 1), None);
}

#[test]
fn set_stops_on_flat_grid_only_stores() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(DEPOSIT);
    ok("create", &h.create_grid(&user, SOL, sol_args(&h, 1, GridMode::Neutral, MARGIN)));
    ok("set", &h.set_stops(&user, 1, SOL, h.price_ticks(SOL, 140.0), 0));
    assert_eq!(h.armed_stop(&user, 1), None);
    assert_eq!(h.grid(&user.grid(1)).stop_loss_ticks, h.price_ticks(SOL, 140.0));
}

#[test]
fn other_owner_rejected() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let stranger = h.new_user(0);
    let seed = stranger.seed.clone();
    let cases = [
        ("add_margin", h.owner_grid_ix(&user, &seed, 1, SOL, ixs::AddMargin { amount: 1 })),
        (
            "set_stops",
            h.owner_grid_ix(&user, &seed, 1, SOL, ixs::SetStops { stop_loss_ticks: 0, take_profit_ticks: 0 }),
        ),
        ("stop_grid", h.owner_grid_ix(&user, &seed, 1, SOL, ixs::StopGrid {})),
        ("close_position", h.close_position_ix(&user, &seed, 1, SOL, 1, 1, true)),
        ("close_position direct", h.close_position_ix(&user, &seed, 1, SOL, 1, 1, false)),
        ("close_grid", h.close_grid_ix(&user, &seed, 1, SOL)),
    ];
    for (name, ix) in cases {
        err(name, &h.send(&[ix], &seed), "Unauthorized");
    }
}

/// Review M2: with no Flight accounts the owner's IOC goes straight to Phoenix, no builder fee.
#[test]
fn close_position_without_flight() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("stop", &h.stop_grid(&user, 1, SOL));
    h.past_cooldown();
    let builder_before = h.builder_collateral();
    let lots = h.trader(&user.child(1)).position(h.asset_id(SOL)) as u64;
    let result = h.close_position_direct(&user, 1, SOL, lots, h.price_ticks(SOL, 140.0));
    ok("close position direct", &result);
    assert!(!has_log(&result, "Phoenix Flight: Proxy"));
    assert_eq!(h.builder_collateral(), builder_before, "no builder fee");
    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), 0);
    ok("close grid", &h.close_grid(&user, 1, SOL));
}

/// Review M2: an admin pointing the config at a builder Flight doesn't know can't trap a
/// position: the Flight path is refused, the direct path still closes it.
#[test]
fn close_position_with_bogus_builder() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("stop", &h.stop_grid(&user, 1, SOL));
    let bogus = Pubkey::new_unique();
    let result = h.update_config(
        ADMIN,
        hgrid::UpdateConfigArgs {
            flight_builder_authority: Some(bogus),
            flight_builder_state: Some(phoenix_cpi::flight_builder_state_address(&bogus)),
            flight_builder_trader: Some(Pubkey::new_unique()),
            ..Default::default()
        },
    );
    ok("bogus builder", &result);
    h.past_cooldown();
    let lots = h.trader(&user.child(1)).position(h.asset_id(SOL)) as u64;
    let worst = h.price_ticks(SOL, 140.0);
    err("via Flight", &h.close_position(&user, 1, SOL, lots, worst), "InvalidFlightAccount");
    ok("direct", &h.close_position_direct(&user, 1, SOL, lots, worst));
    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), 0);
}

/// Some Flight accounts but not all is refused rather than guessed at.
#[test]
fn close_position_partial_flight_rejected() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("stop", &h.stop_grid(&user, 1, SOL));
    let mut ix = h.close_position_ix(&user, &user.seed.clone(), 1, SOL, 100, 1, true);
    // the hawkeye slot (last before the tail) set to "None"
    let hawkeye = ix
        .accounts
        .iter()
        .position(|meta| meta.pubkey == phoenix_cpi::HAWKEYE_PROGRAM_ID)
        .unwrap();
    ix.accounts[hawkeye] = anchor_lang::solana_program::instruction::AccountMeta::new_readonly(HGRID_PROGRAM_ID, false);
    err("partial", &h.send(&[ix], &user.seed), "InvalidFlightAccount");
}

/// Review L2: margin can be added to a stopped grid that still holds a position.
#[test]
fn add_margin_on_stopped_grid() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    ok("stop", &h.stop_grid(&user, 1, SOL));
    ok("add", &h.add_margin(&user, 1, SOL, 100 * USDC));
    assert_eq!(h.grid(&user.grid(1)).margin_quote_lots, MARGIN + 100 * USDC);
}

/// Review L1: stop prices above twice the grid's top price are refused.
#[test]
fn stop_price_above_ceiling_rejected() {
    let mut h = HgridHarness::with_config();
    let user = long_grid(&mut h);
    let grid = h.grid(&user.grid(1));
    let ceiling = 2 * (grid.lower_ticks + grid.levels as u64 * grid.step_ticks);
    let stop = h.price_ticks(SOL, 140.0);
    err("tp", &h.set_stops(&user, 1, SOL, stop, ceiling + 1), "InvalidGridParams");
    ok("tp at ceiling", &h.set_stops(&user, 1, SOL, stop, ceiling));
}
