//! Spikes S3, S5, S7, S9: isolated children driven by a PDA through CPI.
use hgrid_phoenix_tests::*;

#[test]
fn harness_boots_with_flight() {
    let mut h = HgridHarness::new();
    assert!(h.flight_global_state_exists(), "Flight global state");
    assert!(h.account_exists(&h.builder.state), "builder state");

    let owner = h.owner();
    let register = h.probe_register_ix(&owner, 0, 32);
    let result = h.send(&[register], &owner.seed);
    println!("init: {}", logs(&result));
    result.expect("probe init");

    let cross = h.trader(&owner.cross);
    println!("cross after init: {:?}", cross.header);

    let deposit = h.probe_deposit_ix(&owner, 1_000 * USDC);
    let result = h.send(&[deposit], &owner.seed);
    println!("deposit: {}", logs(&result));
    result.expect("probe deposit");

    let cross = h.trader(&owner.cross);
    println!("cross after deposit: {:?}", cross.header);
    assert!(cross.header.quote_lot_collateral > 0);
}
