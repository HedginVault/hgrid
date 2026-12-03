//! Smoke test of the harness: the fixture boots with the mainnet binaries, Flight and the builder.
use hgrid_phoenix_tests::*;

#[test]
fn harness_boots_with_flight() {
    let h = HgridHarness::new();
    assert!(h.flight_global_state_exists(), "Flight global state");
    assert!(h.account_exists(&h.builder.state), "builder state");
    assert!(h.account_exists(&h.builder.trader), "builder trader");
    assert!(
        h.account_exists(&phoenix_cpi::USDC_MINT),
        "USDC at its mainnet address"
    );
}
