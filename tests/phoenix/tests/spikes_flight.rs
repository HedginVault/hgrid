//! Spikes S1, S2, S4, S6, S8: orders through Phoenix Flight from a PDA.
//!
//! These tests pin what the mainnet binaries actually do. Where that differs from what the
//! design expected, the test says so and docs/spikes.md records the finding.
use hgrid_phoenix_tests::*;
use phoenix_cpi::PhoenixSide::{Ask, Bid};

/// Deposit withdraw cooldown the fixture sets (`setWithdrawCooldown`), in slots.
const COOLDOWN_SLOTS: u64 = 150;

fn ok(label: &str, result: &Result<TransactionMetadata, FailedTransactionMetadata>) {
    assert!(result.is_ok(), "{label}: {}", logs(result));
}

fn has_log(result: &Result<TransactionMetadata, FailedTransactionMetadata>, needle: &str) -> bool {
    HgridHarness::program_logs(result)
        .iter()
        .any(|line| line.contains(needle))
}

/// An owner with a funded child, past the deposit cooldown and with a fresh oracle.
fn funded(h: &mut HgridHarness) -> Owner {
    let owner = h.owner_with_child(10_000 * USDC, 1, 3_000 * USDC);
    h.warp(COOLDOWN_SLOTS + 1, 150.0);
    owner
}

fn ceil_bps(notional: u64, bps: u64) -> u64 {
    (notional * bps).div_ceil(10_000)
}

/// Finding: a post-only order sent through Flight rests normally, but when a taker fills it
/// nothing is charged for the builder on chain: the child pays only Phoenix's maker fee, and
/// neither the builder's trader nor its builder state changes, at the fill or at the child's
/// next settlement. The design expected a "pending" builder fee booked at match time.
#[test]
fn s1_flight_charges_post_only_resting_fill() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let child = owner.child(1);
    let lots = 100;
    let price = h.price_ticks(SOL, 149.9);
    let builder_before = h.builder_collateral();
    let builder_state_before = h.ctx.account_data(&h.builder.state);
    let child_before = h.trader(&child).header.quote_lot_collateral;

    let place = h.probe_place_via_flight_ix(&owner, 1, SOL, Bid, price, lots, true, Some(BUILDER_FEE_BPS));
    let result = h.send(&[place], &owner.seed);
    ok("post-only through Flight", &result);
    assert!(has_log(&result, "posted_base_lots=100"));
    assert_eq!(h.builder_collateral(), builder_before, "nothing charged at placement");

    ok("taker fills it", &h.taker_ioc(SOL, Ask, lots, Some(price)));
    // settle the child with any Phoenix instruction on it
    let touch = h.probe_place_direct_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 170.0), 1, true);
    ok("touch", &h.send(&[touch], &owner.seed));

    let notional = lots * price * 10; // quote lots: lots × ticks × tick size (10 quote lots)
    let maker_fee = ceil_bps(notional, 1) / 2; // 0.5 bps
    let child_paid = child_before - h.trader(&child).header.quote_lot_collateral;
    println!(
        "resting fill of {notional} quote lots: child paid {child_paid} (maker fee {maker_fee}), builder +{}",
        h.builder_collateral() - builder_before
    );
    assert_eq!(h.trader(&child).position(h.asset_id(SOL)), lots as i64);
    assert_eq!(child_paid as u64, maker_fee, "only Phoenix's maker fee");
    assert_eq!(
        h.builder_collateral(),
        builder_before,
        "design expected +{} for the builder",
        ceil_bps(notional, BUILDER_FEE_BPS)
    );
    assert_eq!(h.ctx.account_data(&h.builder.state), builder_state_before);
}

/// The same order as a plain limit (not post-only) through Flight, resting then filled: also no
/// builder fee. Post-only isn't the cause; Flight only charges what fills inside its own call.
#[test]
fn s1_flight_resting_limit_fill_also_uncharged() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let price = h.price_ticks(SOL, 149.9);
    let builder_before = h.builder_collateral();

    let place = h.probe_place_via_flight_ix(&owner, 1, SOL, Bid, price, 100, false, Some(BUILDER_FEE_BPS));
    ok("limit through Flight rests", &h.send(&[place], &owner.seed));
    ok("taker fills it", &h.taker_ioc(SOL, Ask, 100, Some(price)));
    let touch = h.probe_place_direct_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 170.0), 1, true);
    ok("touch", &h.send(&[touch], &owner.seed));
    assert_eq!(h.trader(&owner.child(1)).position(h.asset_id(SOL)), 100);
    assert_eq!(h.builder_collateral(), builder_before);
}

/// Flight accepts the CPI with the probe PDA as trader wallet and a child as trader account;
/// the taker fill inside the call is charged directly (`transfer_collateral` child → builder
/// trader). Overrides: 0 and anything up to the global cap are accepted, above the builder's
/// registered fee too; above the global cap is rejected; `None` charges the registered fee.
#[test]
fn s2_flight_cpi_pda_signer() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let child = owner.child(1);
    let asset = h.asset_id(SOL);
    let worst = h.price_ticks(SOL, 151.0);

    for (fee, accepted, charged_bps) in [
        (Some(5), true, 5),
        (Some(0), true, 0),
        (Some(20), true, 20),
        (Some(FLIGHT_MAX_FEE_CAP_BPS), true, FLIGHT_MAX_FEE_CAP_BPS),
        (Some(FLIGHT_MAX_FEE_CAP_BPS + 1), false, 0),
        (None, true, BUILDER_FEE_BPS),
    ] {
        let builder_before = h.builder_collateral();
        let order = match fee {
            Some(fee) => h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, fee, false),
            // plain `proxy_instruction` around a crossing limit order
            None => h.probe_place_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, false, None),
        };
        let result = h.send(&[order], &owner.seed);
        assert_eq!(result.is_ok(), accepted, "fee {fee:?}: {}", logs(&result));
        if !accepted {
            assert!(logs(&result).contains("Fee override exceeds global state max fee cap"));
            continue;
        }
        let notional = h.virtual_quote_lots(&child, asset).unsigned_abs();
        let earned = (h.builder_collateral() - builder_before) as u64;
        println!("fee {fee:?}: cu={} notional={notional} builder +{earned}", compute_units(&result));
        // Flight's base is the quote amount the taker paid, Phoenix's 3.5 bps taker fee included,
        // rounded down
        let trade_amount = notional + notional * 35 / 100_000;
        assert_eq!(earned, trade_amount * charged_bps / 10_000, "fee {fee:?}");
        if charged_bps > 0 {
            assert!(has_log(&result, "collected fee"));
        }

        // flatten for the next round
        let close = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 149.0), 100, 0, true);
        ok("flatten", &h.send(&[close], &owner.seed));
        assert_eq!(h.trader(&child).position(asset), 0);
    }
}

/// Finding: Flight's fee transfer is a Phoenix `transfer_collateral` out of the child, which
/// Phoenix blocks for `COOLDOWN_SLOTS` after collateral last came into it. A child funded in the
/// same transaction (or slot range) can't pay a builder fee yet, so an opening IOC with a fee
/// fails right after funding; with a 0 fee it goes through.
#[test]
fn s2_fee_blocked_by_deposit_cooldown() {
    let mut h = HgridHarness::new();
    let owner = h.owner_with_child(10_000 * USDC, 1, 3_000 * USDC);
    let worst = h.price_ticks(SOL, 151.0);

    let with_fee = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, BUILDER_FEE_BPS, false);
    let result = h.send(&[with_fee], &owner.seed);
    assert!(result.is_err());
    assert!(has_log(&result, "WithdrawDepositCooldownActive"));

    let no_fee = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, 0, false);
    ok("no fee, no transfer", &h.send(&[no_fee], &owner.seed));

    h.warp(COOLDOWN_SLOTS + 1, 150.0);
    let with_fee = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, BUILDER_FEE_BPS, false);
    ok("after the cooldown", &h.send(&[with_fee], &owner.seed));
}

/// probe → Flight → Phoenix → Phoenix's log self-CPI is 4 levels deep; Phoenix doesn't call
/// Hawkeye on an IOC.
#[test]
fn s4_depth_ioc_via_flight() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let ioc = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, h.price_ticks(SOL, 151.0), 100, BUILDER_FEE_BPS, false);
    let result = h.send(&[ioc], &owner.seed);
    ok("ioc via Flight", &result);
    let depth = max_invoke_depth(&result);
    println!("max invoke depth {depth}, cu={}", compute_units(&result));
    assert_eq!(depth, 4);
    assert!(!logs(&result).contains(&phoenix_cpi::HAWKEYE_PROGRAM_ID.to_string()));
}

/// Finding: the fill summary survives Flight only when no fee is collected. When Flight
/// collects the fee, its `transfer_collateral` CPI comes last and the caller sees no return
/// data. The fill is still readable from the child's position entry, which is current after a
/// taker fill (`base_lot_position`, `virtual_quote_lot_position`).
#[test]
fn s6_return_data_after_flight() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let child = owner.child(1);
    let asset = h.asset_id(SOL);
    let worst = h.price_ticks(SOL, 151.0);

    let no_fee = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, 0, false);
    let result = h.send(&[no_fee], &owner.seed);
    ok("ioc, no fee", &result);
    assert!(has_log(&result, &format!("return_data program={}", phoenix_cpi::PHOENIX_PROGRAM_ID)));
    assert!(has_log(&result, "fill base_lots=100"));
    let close = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Ask, h.price_ticks(SOL, 149.0), 100, 0, true);
    ok("flatten", &h.send(&[close], &owner.seed));

    let with_fee = h.probe_ioc_via_flight_ix(&owner, 1, SOL, Bid, worst, 100, BUILDER_FEE_BPS, false);
    let result = h.send(&[with_fee], &owner.seed);
    ok("ioc with fee", &result);
    assert!(has_log(&result, "return_data none"), "design expected Phoenix's fill summary");
    assert_eq!(h.trader(&child).position(asset), 100);
    println!(
        "position entry after the IOC: base {} virtual quote {}",
        h.trader(&child).position(asset),
        h.virtual_quote_lots(&child, asset)
    );
    assert!(h.virtual_quote_lots(&child, asset) != 0);
}

#[test]
fn s8_compute() {
    let mut h = HgridHarness::new();
    let owner = funded(&mut h);
    let fee = BUILDER_FEE_BPS;
    let bid = |h: &HgridHarness, i: u64| h.price_ticks(SOL, 149.0 - i as f64);

    // one post-only order through Flight, first on an idle child and then with orders resting
    for round in 0..3 {
        let place = h.probe_place_via_flight_ix(&owner, 1, SOL, Bid, bid(&h, round), 10, true, Some(fee));
        let result = h.send(&[place], &owner.seed);
        ok("one order", &result);
        println!("place_via_flight #{round}: {} CU", compute_units(&result));
    }

    for n in 2..=6u64 {
        let orders = (0..n)
            .map(|i| (Bid, h.price_ticks(SOL, 140.0 - i as f64), 10))
            .collect();
        let place = h.probe_place_many_via_flight_ix(&owner, 1, SOL, orders, fee);
        let size = h.transaction_size(std::slice::from_ref(&place), &owner.key);
        let result = h.send(&[place], &owner.seed);
        println!(
            "place_many_via_flight x{n}: ok={} {} CU, {} bytes",
            result.is_ok(),
            compute_units(&result),
            size
        );
        ok("many orders", &result);
    }

    // a child's first use: register, conditional account, sync, fund, opening IOC, stop
    let fresh = h.owner();
    h.onboard(&fresh, 10_000 * USDC).unwrap();
    let stop = h.price_ticks(SOL, 140.0);
    let sequence = |h: &HgridHarness, fee: u64| {
        vec![
            h.probe_register_ix(&fresh, 2, 1),
            h.probe_create_conditional_ix(&fresh, 2, 2),
            h.probe_sync_ix(&fresh, 2),
            h.probe_transfer_ix(&fresh, 2, 3_000 * USDC),
            h.probe_ioc_via_flight_ix(&fresh, 2, SOL, Bid, h.price_ticks(SOL, 151.0), 500, fee, false),
            h.probe_place_conditional_ix(&fresh, 2, SOL, Ask, (stop, stop / 100 * 90), (0, 0)),
        ]
    };
    let with_fee = sequence(&h, fee);
    let size = h.transaction_size(&with_fee, &fresh.key);
    let result = h.send(&with_fee, &fresh.seed);
    println!(
        "create sequence, fee {fee}: ok={} {} CU, {size} bytes (fails on the deposit cooldown)",
        result.is_ok(),
        compute_units(&result)
    );
    assert!(has_log(&result, "WithdrawDepositCooldownActive"));

    let without_fee = sequence(&h, 0);
    let size = h.transaction_size(&without_fee, &fresh.key);
    let result = h.send(&without_fee, &fresh.seed);
    ok("create sequence, fee 0", &result);
    println!(
        "create sequence, fee 0: {} CU, {size} bytes",
        compute_units(&result)
    );
    assert!(size <= 1232, "fits in one transaction");
}
