//! Spikes S3, S5, S7, S9: isolated children driven by a PDA through CPI.
//!
//! These tests pin what the mainnet binaries actually do. Where that differs from what the
//! design expected, the test says so and docs/spikes.md records the finding.
use hgrid_phoenix_tests::*;
use phoenix_cpi::PhoenixSide::{Ask, Bid};

fn ok(label: &str, result: &Result<TransactionMetadata, FailedTransactionMetadata>) {
    assert!(result.is_ok(), "{label}: {}", logs(result));
}

fn has_log(result: &Result<TransactionMetadata, FailedTransactionMetadata>, needle: &str) -> bool {
    HgridHarness::program_logs(result)
        .iter()
        .any(|line| line.contains(needle))
}

#[test]
fn harness_boots_with_flight() {
    let mut h = HgridHarness::new();
    assert!(h.flight_global_state_exists(), "Flight global state");
    assert!(h.account_exists(&h.builder.state), "builder state");

    let owner = h.owner();
    h.onboard(&owner, 1_000 * USDC).expect("probe init + deposit");

    let cross = h.trader(&owner.cross);
    assert!(cross.header.quote_lot_collateral > 0);
    println!(
        "cross: {:?}, {} bytes, {} lamports",
        cross.header, cross.data_len, cross.lamports
    );
}

#[test]
fn s3_child_register_sync_transfer_sweep() {
    let mut h = HgridHarness::new();
    let owner = h.owner();
    h.onboard(&owner, 1_000 * USDC).unwrap();
    let cross_start = h.trader(&owner.cross).header;

    let register = h.probe_register_ix(&owner, 1, 1);
    let result = h.send(&[register], &owner.seed);
    ok("register child", &result);
    println!("register_child cu={}", compute_units(&result));
    let child = h.trader(&owner.child(1));
    println!(
        "child: {} bytes, {} lamports, flags {} before sync",
        child.data_len, child.lamports, child.header.flags
    );
    assert_eq!(child.data_len, 280);

    let sync = h.probe_sync_ix(&owner, 1);
    let result = h.send(&[sync], &owner.seed);
    ok("sync", &result);
    println!("sync cu={}", compute_units(&result));
    assert!(has_log(&result, "Synced fee tier for child trader"));
    let child = h.trader(&owner.child(1)).header;
    assert_eq!(child.max_positions, 1);
    assert_eq!(child.trader_subaccount_index, 1);
    assert_eq!(child.authority, owner.authority);
    assert_eq!(child.flags, cross_start.flags, "child flags == cross flags");

    let amount = 100 * USDC;
    let transfer = h.probe_transfer_ix(&owner, 1, amount);
    let result = h.send(&[transfer], &owner.seed);
    ok("transfer", &result);
    println!("transfer cu={}", compute_units(&result));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, amount as i64);
    assert_eq!(
        h.trader(&owner.cross).header.quote_lot_collateral,
        cross_start.quote_lot_collateral - amount as i64
    );

    let sweep = h.probe_sweep_ix(&owner, 1);
    let result = h.send(&[sweep], &owner.seed);
    ok("sweep", &result);
    println!("sweep cu={}", compute_units(&result));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, 0);
    assert_eq!(
        h.trader(&owner.cross).header.quote_lot_collateral,
        cross_start.quote_lot_collateral
    );
}

/// Finding: in the fixture a child is registered with the same capability flags as the cross
/// account (62), and collateral moves into it before any sync.
#[test]
fn s3_child_is_ready_before_sync() {
    let mut h = HgridHarness::new();
    let owner = h.owner();
    h.onboard(&owner, 1_000 * USDC).unwrap();
    let register = h.probe_register_ix(&owner, 1, 1);
    h.send(&[register], &owner.seed).unwrap();

    let child = h.trader(&owner.child(1)).header;
    assert_eq!(child.flags, h.trader(&owner.cross).header.flags);
    // preference bit 1 (disable_position_authority_swap) is set by Phoenix; bit 0
    // (disable_collateral_sweep) is not
    assert_eq!(child.trader_preference_bits, 2);

    let transfer = h.probe_transfer_ix(&owner, 1, 10 * USDC);
    ok("transfer before sync", &h.send(&[transfer], &owner.seed));
}

/// Finding: the sweep doesn't fail on a child with resting orders or a position. Phoenix
/// skips it ("idempotent fail") and the transaction succeeds with the collateral still in the
/// child. hgrid's `close_grid` must check the child is empty after the sweep.
#[test]
fn s3_sweep_preconditions() {
    // with a resting order
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let bid = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 140.0), 100, true);
    ok("rest a bid", &h.send(&[bid], &owner.seed));
    let sweep = h.probe_sweep_ix(&owner, 1);
    let result = h.send(&[sweep], &owner.seed);
    ok("sweep with a resting order", &result);
    assert!(has_log(&result, "skipping transfer because the source trader has open orders: true"));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, 300 * USDC as i64);

    // after cancelling, the sweep goes through
    let cancel = h.probe_cancel_all_ix(&owner, 1, SOL);
    ok("cancel", &h.send(&[cancel], &owner.seed));
    let sweep = h.probe_sweep_ix(&owner, 1);
    ok("sweep after cancel", &h.send(&[sweep], &owner.seed));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, 0);

    // with an open position
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let buy = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 151.0), 100, false);
    ok("open a position", &h.send(&[buy], &owner.seed));
    let collateral = h.trader(&owner.child(1)).header.quote_lot_collateral;
    let sweep = h.probe_sweep_ix(&owner, 1);
    let result = h.send(&[sweep], &owner.seed);
    ok("sweep with a position", &result);
    assert!(has_log(&result, "positions: true"));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, collateral);
}

/// The "permissionless sweep" (preference bit 0 off) isn't open to any signer through
/// `transfer_collateral_child_to_parent`: a stranger signing as `trader` is rejected.
#[test]
fn s3_stranger_cannot_sweep() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 100 * USDC);
    let stranger = h.owner();
    let tail = h.exchange.tail();
    let sweep = phoenix_cpi::ix::transfer_collateral_child_to_parent(
        &stranger.key,
        &owner.child(1),
        &owner.cross,
        &h.exchange.perp_asset_map,
        &tail,
    );
    let result = h.send(&[sweep], &stranger.seed);
    assert!(result.is_err());
    assert!(logs(&result).contains("IncorrectAuthority"));
    assert_eq!(h.trader(&owner.child(1)).header.quote_lot_collateral, 100 * USDC as i64);
}

#[test]
fn s5_pda_trader_can_trade() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let bids_before = h.book_depth(SOL).0;

    let cross_bid = h.probe_place_direct_ix(&owner, 0, SOL, Bid, h.price_ticks(SOL, 140.0), 100, true);
    let result = h.send(&[cross_bid], &owner.seed);
    ok("cross account rests a post-only bid", &result);
    println!("cross post-only direct cu={}", compute_units(&result));

    let child_bid = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 141.0), 100, true);
    let result = h.send(&[child_bid], &owner.seed);
    ok("synced child rests a post-only bid", &result);
    println!("child post-only direct cu={}", compute_units(&result));
    assert!(has_log(&result, "posted_base_lots=100"));

    assert_eq!(h.book_depth(SOL).0, bids_before + 2);
    // resting orders make the trader "hot" (capability bit 0)
    assert_eq!(h.trader(&owner.child(1)).header.flags & 1, 1);
}

/// Finding: a maker fill doesn't reach the maker's trader account at match time. The trader
/// account keeps the old position (and collateral) until the next Phoenix instruction on that
/// trader, which brings it up to date. A read after a Phoenix CPI on the child, in the same
/// transaction, sees the fill.
#[test]
fn s7_position_read() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let asset = h.asset_id(SOL);
    let lots = 100;

    let bid = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 149.9), lots, true);
    ok("rest a bid", &h.send(&[bid], &owner.seed));
    let taker = h.taker_ioc(SOL, Ask, lots, Some(h.price_ticks(SOL, 149.9)));
    ok("taker fills it", &taker);

    // the trader account lags the fill
    let stale = h.trader(&owner.child(1));
    assert_eq!(stale.position(asset), 0, "design expected +lots here");
    assert_eq!(stale.header.quote_lot_collateral, 300 * USDC as i64);
    let read = h.probe_read_position_ix(&owner, 1, asset, 1);
    let result = h.send(&[read], &owner.seed);
    assert!(has_log(&result, "base_lots=0"));

    let baseline = h.probe_read_position_ix(&owner, 1, asset, 0);
    let baseline = compute_units(&h.send(&[baseline], &owner.seed));
    println!(
        "trader_position read: {} CU (instruction {} - baseline {})",
        compute_units(&result) - baseline,
        compute_units(&result),
        baseline
    );

    // any Phoenix instruction on the child settles it; a read after it in the same transaction
    // sees the fill
    let touch = h.probe_place_direct_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 170.0), 1, true);
    let read = h.probe_read_position_ix(&owner, 1, asset, 1);
    let result = h.send(&[touch, read], &owner.seed);
    ok("touch + read", &result);
    assert!(has_log(&result, &format!("base_lots={lots}")));

    let child = h.trader(&owner.child(1));
    assert_eq!(child.position(asset), lots as i64);
    // the maker fee (0.5 bps of 149.9 USD) came out with the settlement
    assert_eq!(child.header.quote_lot_collateral, 300 * USDC as i64 - 7_495);
}

/// Findings: a position conditional order can't be placed on a flat child
/// (`StopLossNoPosition`); capacity 1 is full from the start (slot 0 is reserved), so the first
/// order grows the account to 3,792 bytes at the payer's expense; capacity 2 holds one order in
/// 320 bytes. Triggers fire only through `execute_conditional_orders`, signed by the market
/// authority (a Phoenix keeper); a fired 100% stop closes the position as it is at execution
/// time.
#[test]
fn s9_conditional_on_child() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let child = owner.child(1);
    let conditional = phoenix_cpi::conditional_orders_address(&child);
    let asset = h.asset_id(SOL);

    let create = h.probe_create_conditional_ix(&owner, 1, 2);
    let result = h.send(&[create], &owner.seed);
    ok("create conditional orders account", &result);
    println!(
        "create_conditional(2) cu={}: {} bytes, {} lamports",
        compute_units(&result),
        h.data_len(&conditional),
        h.lamports(&conditional)
    );
    assert_eq!(h.data_len(&conditional), 320);

    let stop = h.price_ticks(SOL, 140.0);
    let take = h.price_ticks(SOL, 160.0);
    let bracket = |h: &HgridHarness| {
        h.probe_place_conditional_ix(&owner, 1, SOL, Ask, (stop, stop / 100 * 90), (take, take / 100 * 99))
    };

    // flat child, as a Neutral grid is at creation
    let result = h.send(&[bracket(&h)], &owner.seed);
    assert!(result.is_err(), "design expected a stop on a flat child to be accepted");
    assert!(has_log(&result, "StopLossNoPosition"));

    // long 1 SOL, a resting grid bid and ask
    let buy = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 151.0), 100, false);
    ok("open long", &h.send(&[buy], &owner.seed));
    let bid = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 145.0), 10, true);
    let ask = h.probe_place_direct_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 165.0), 10, true);
    ok("rest grid orders", &h.send(&[bid, ask], &owner.seed));

    let result = h.send(&[bracket(&h)], &owner.seed);
    ok("bracket on a long", &result);
    println!("place_conditional cu={}", compute_units(&result));
    assert_eq!(h.data_len(&conditional), 320, "capacity 2 holds one order");

    // the position grows after the stop is placed; Percent(100) follows it
    let more = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 151.0), 50, false);
    ok("add 0.5 SOL", &h.send(&[more], &owner.seed));
    assert_eq!(h.trader(&child).position(asset), 150);

    let depth_before = h.book_depth(SOL);
    h.move_price(SOL, 135.0);
    // nothing fires on its own
    ok("taker after the move", &h.taker_market_order(SOL, Ask, 1));
    assert_eq!(h.trader(&child).position(asset), 150);

    // a stranger can't execute it
    let stranger = h.owner();
    let mut execute = h.execute_conditional_ix(&child, SOL, 1, true);
    execute.accounts[3].pubkey = stranger.key;
    assert!(h.send(&[execute], &stranger.seed).is_err());

    let execute = h.execute_conditional_ix(&child, SOL, 1, true);
    let result = h.send(&[execute], "payer");
    ok("keeper executes the stop", &result);
    println!(
        "execute_conditional_orders cu={} logs={:?}",
        compute_units(&result),
        HgridHarness::program_logs(&result)
    );
    assert_eq!(h.trader(&child).position(asset), 0, "the whole (grown) position closed");
    let depth_after = h.book_depth(SOL);
    println!("book depth (bids, asks) before {depth_before:?} after {depth_after:?}");
}

#[test]
fn s9_capacity_one_grows_on_first_order() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(1_000 * USDC, 1, 300 * USDC);
    let conditional = phoenix_cpi::conditional_orders_address(&owner.child(1));
    let create = h.probe_create_conditional_ix(&owner, 1, 1);
    ok("create", &h.send(&[create], &owner.seed));
    assert_eq!(h.data_len(&conditional), 208);

    let buy = h.probe_place_direct_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 151.0), 100, false);
    ok("open long", &h.send(&[buy], &owner.seed));
    let stop = h.price_ticks(SOL, 140.0);
    let place = h.probe_place_conditional_ix(&owner, 1, SOL, Ask, (stop, stop / 100 * 90), (0, 0));
    ok("place", &h.send(&[place], &owner.seed));
    println!(
        "capacity 1 after one order: {} bytes, {} lamports",
        h.data_len(&conditional),
        h.lamports(&conditional)
    );
    assert_eq!(h.data_len(&conditional), 3_792);
}
