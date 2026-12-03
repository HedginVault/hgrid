//! Task 6: protocol config and admin.
use hgrid::{constants::MAX_FEE_BPS, UpdateConfigArgs};
use hgrid_phoenix_tests::*;
use anchor_lang::prelude::Pubkey;

#[test]
fn initialize_config_by_upgrade_authority() {
    let h = HgridHarness::with_config();
    let config = h.config();
    assert_eq!(config.admin, h.signer(ADMIN));
    assert_eq!(config.fee_bps, FEE_BPS);
    assert!(config.is_relayer(&h.signer(RELAYER)));
    assert_eq!(config.flight_builder_trader, h.builder.trader);
    assert_eq!(config.paused, 0);
}

#[test]
fn initialize_config_rejects_other_signer() {
    let mut h = HgridHarness::without_config();
    let result = h.initialize_config(RELAYER, FEE_BPS);
    err("stranger", &result, "Unauthorized");
    ok("upgrade authority", &h.initialize_config(ADMIN, FEE_BPS));
}

#[test]
fn fee_above_max_rejected() {
    let mut h = HgridHarness::without_config();
    err(
        "init",
        &h.initialize_config(ADMIN, MAX_FEE_BPS + 1),
        "FeeTooHigh",
    );
    ok("init at max", &h.initialize_config(ADMIN, MAX_FEE_BPS));
    let result = h.update_config(
        ADMIN,
        UpdateConfigArgs {
            fee_bps: Some(MAX_FEE_BPS + 1),
            ..Default::default()
        },
    );
    err("update", &result, "FeeTooHigh");
}

#[test]
fn update_config_admin_only() {
    let mut h = HgridHarness::with_config();
    let args = UpdateConfigArgs {
        fee_bps: Some(3),
        paused: Some(1),
        ..Default::default()
    };
    err(
        "relayer",
        &h.update_config(RELAYER, args.clone()),
        "Unauthorized",
    );
    ok("admin", &h.update_config(ADMIN, args));
    assert_eq!((h.config().fee_bps, h.config().paused), (3, 1));
}

#[test]
fn admin_two_step() {
    let mut h = HgridHarness::with_config();
    let new_admin = h.ctx.add_signer("new-admin", 10_000_000_000);
    err("none pending", &h.accept_admin("new-admin"), "NoPendingAdmin");

    ok("propose", &h.propose_admin(ADMIN, new_admin));
    err("wrong signer", &h.accept_admin(RELAYER), "Unauthorized");
    ok("accept", &h.accept_admin("new-admin"));
    assert_eq!(h.config().admin, new_admin);
    assert_eq!(h.config().pending_admin, Default::default());
    err(
        "old admin",
        &h.propose_admin(ADMIN, new_admin),
        "Unauthorized",
    );
}

/// Review M2: the builder state must be Flight's PDA for the builder authority.
#[test]
fn builder_state_must_be_flight_pda() {
    let mut h = HgridHarness::with_config();
    let result = h.update_config(
        ADMIN,
        UpdateConfigArgs {
            flight_builder_state: Some(Pubkey::new_unique()),
            ..Default::default()
        },
    );
    err("state", &result, "InvalidFlightAccount");
    let result = h.update_config(
        ADMIN,
        UpdateConfigArgs {
            flight_builder_authority: Some(Pubkey::new_unique()),
            ..Default::default()
        },
    );
    err("authority alone", &result, "InvalidFlightAccount");
}
