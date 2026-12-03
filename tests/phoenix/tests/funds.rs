//! Task 7: user account, deposit and withdraw.
use hgrid_phoenix_tests::*;

#[test]
fn init_user_registers_cross_trader() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(0);
    let cross = h.trader(&user.cross);
    assert_eq!(cross.header.max_positions, 32);
    assert_eq!(cross.header.authority, user.account);
    assert_eq!(cross.header.trader_subaccount_index, 0);
    let account = h.user_account(&user);
    assert_eq!((account.owner, account.cross_trader), (user.key, user.cross));
    println!("cross flags after register: {}", cross.header.flags);
}

#[test]
fn deposit_then_withdraw_round_trip() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(1_000 * USDC);
    assert_eq!(h.token_balance(&user.usdc), 0);
    assert_eq!(
        h.trader(&user.cross).header.quote_lot_collateral,
        1_000 * USDC as i64
    );

    h.past_cooldown();
    let result = h.user_withdraw(&user, 1_000 * USDC);
    ok("withdraw", &result);
    assert_eq!(h.token_balance(&user.usdc), 1_000 * USDC);
    assert_eq!(h.trader(&user.cross).header.quote_lot_collateral, 0);
}

/// Review Focus 5: a withdrawal Phoenix queues, then `user_claim_withdrawal` pays the owner.
#[test]
fn queued_withdrawal_then_claim() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(1_000 * USDC);
    h.past_cooldown();
    h.set_withdraw_budget(100 * USDC, 1);
    ok("paid now", &h.user_withdraw(&user, 90 * USDC));
    assert_eq!(h.token_balance(&user.usdc), 90 * USDC);

    let result = h.user_withdraw(&user, 50 * USDC);
    ok("withdraw", &result);
    assert_eq!(h.token_balance(&user.usdc), 90 * USDC, "nothing paid yet");
    let cross = h.trader(&user.cross).header;
    assert!(has_log(&result, "queued") || cross.withdraw_queue_node != 0, "queued: {cross:?} {}", logs(&result));
    err("nothing to claim", &h.user_claim_withdrawal(&user), "NothingToClaim");

    h.deliver_canonical(&user.account, 50 * USDC);
    ok("claim", &h.user_claim_withdrawal(&user));
    assert_eq!(h.token_balance(&user.usdc), 140 * USDC);
}

#[test]
fn close_user_requires_empty() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(100 * USDC);
    err("with collateral", &h.user_close(&user), "TraderNotEmpty");
    h.past_cooldown();
    ok("withdraw", &h.user_withdraw(&user, 100 * USDC));
    ok("close", &h.user_close(&user));
    assert!(!h.account_exists(&user.account));
}

#[test]
fn reinit_after_close_reuses_trader() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(0);
    let lamports = h.lamports(&user.cross);
    ok("close", &h.user_close(&user));
    let result = h.user_initialize(&user);
    ok("re-init", &result);
    assert!(!has_log(&result, "RegisterTrader"), "no second registration");
    assert_eq!(h.lamports(&user.cross), lamports);
    ok("deposit after re-init", &{
        h.mint_usdc(&user.usdc, 10 * USDC);
        h.user_deposit(&user, 10 * USDC)
    });
}

#[test]
fn deposit_by_non_owner_rejected() {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(0);
    h.mint_usdc(&user.usdc, 10 * USDC);
    err(
        "relayer",
        &h.user_deposit_as(&user, RELAYER, 10 * USDC),
        "Unauthorized",
    );
}
