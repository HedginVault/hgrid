//! Cross grids: a grid on the user's cross trader, one per market, next to isolated grids.
use hgrid::{GridMarginArgs, GridMode, GridStatus, HaltReason, MarginMode, Side::*};
use hgrid_phoenix_tests::*;
use phoenix_cpi::{conditional_orders_address, perp_asset_map_layout::*};

const DEPOSIT: u64 = 10_000 * USDC;

/// Past the deposit cooldown, with every market's oracle fresh: a cross trader's margin check
/// reads every market it holds a position on.
fn past_cooldown_all(h: &mut HgridHarness) {
    h.past_cooldown();
    h.move_price(BTC, 100_000.0);
    h.move_price(ETH, 3_500.0);
}

fn setup() -> (HgridHarness, User) {
    let mut h = HgridHarness::with_config();
    let user = h.new_user(DEPOSIT);
    (h, user)
}

/// Long BTC: $97,500..$102,500 by $500, 0.001 BTC a level (opens 0.005 BTC).
fn btc_long(h: &HgridHarness) -> hgrid::GridCreateArgs {
    cross_args(h, BTC, GridMode::Long, 100_000.0, 500.0, 10)
}

/// Short ETH: $3,450..$3,550 by $10, 0.1 ETH a level (opens 0.5 ETH).
fn eth_short(h: &HgridHarness) -> hgrid::GridCreateArgs {
    cross_args(h, ETH, GridMode::Short, 3_500.0, 10.0, 100)
}

/// The user's example: one long BTC grid and one short ETH grid, both on the cross balance.
#[test]
fn long_btc_and_short_eth_share_the_cross_account() {
    let (mut h, user) = setup();

    let result = h.grid_create(&user, BTC, btc_long(&h));
    ok("BTC long", &result);
    println!("grid_create (cross, long) cu={}", compute_units(&result));
    ok("ETH short", &h.grid_create(&user, ETH, eth_short(&h)));

    let cross = h.trader(&user.cross);
    assert_eq!(cross.position(h.asset_id(BTC)), 50);
    assert_eq!(cross.position(h.asset_id(ETH)), -500);
    // nothing moved off the cross balance but Phoenix's taker fees
    let collateral = cross.header.quote_lot_collateral;
    assert!(collateral < DEPOSIT as i64 && collateral > (DEPOSIT - 10 * USDC) as i64);

    for symbol in [BTC, ETH] {
        let grid = h.grid(&h.grid_key(&user, CROSS, symbol));
        assert_eq!(grid.margin_mode, MarginMode::Cross);
        assert_eq!((grid.child_index, grid.trader), (0, user.cross));
        assert_eq!(grid.conditional_orders, conditional_orders_address(&user.cross));
        assert_eq!(grid.margin_quote_lots, 0);
        assert_eq!(grid.asset_id, h.asset_id(symbol));
        assert_eq!(grid.status, GridStatus::Running);
    }

    let account = h.user_account(&user);
    assert_eq!(account.open_grids, 2);
    assert_eq!((account.children_registered, account.children_in_use), (0, 0));
    assert_eq!(
        h.data_len(&conditional_orders_address(&user.cross)),
        96 + 8 * 112,
        "cross capacity 8"
    );
}

#[test]
fn second_cross_grid_on_a_market_rejected() {
    let (mut h, user) = setup();
    ok("first", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral)));
    let result = h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Long));
    assert!(has_log(&result, "already in use"), "{}", logs(&result));
}

/// The cross trader and a child are separate Phoenix accounts, so a market can carry one cross
/// grid and any number of isolated ones.
#[test]
fn cross_and_isolated_grids_on_one_market() {
    let (mut h, user) = setup();
    ok("isolated", &h.grid_create(&user, SOL, sol_args(&h, 1, GridMode::Long, 3_000 * USDC)));
    ok("cross", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Short)));

    assert_eq!(h.trader(&user.child(1)).position(h.asset_id(SOL)), 500);
    assert_eq!(h.trader(&user.cross).position(h.asset_id(SOL)), -500);
    assert_eq!(h.user_account(&user).open_grids, 2);
}

#[test]
fn cross_asset_id_must_match_the_orderbook() {
    let (mut h, user) = setup();
    let mut args = sol_cross_args(&h, GridMode::Neutral);
    args.margin = GridMarginArgs::Cross {
        asset_id: h.asset_id(ETH),
    };
    let result = h.grid_create(&user, SOL, args);
    err("ETH id on SOL", &result, "InvalidGridParams");
}

#[test]
fn cross_grid_must_trade_on_the_cross_trader() {
    let (mut h, user) = setup();
    let mut ix = h.grid_create_ix(&user, SOL, sol_cross_args(&h, GridMode::Neutral));
    // trader, conditional orders: a child's instead of the cross trader's
    ix.accounts[5].pubkey = user.child(1);
    ix.accounts[6].pubkey = conditional_orders_address(&user.child(1));
    err("child as trader", &h.send(&[ix], &user.seed), "InvalidPhoenixAccount");
}

#[test]
fn add_margin_rejected_on_a_cross_grid() {
    let (mut h, user) = setup();
    ok("create", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral)));
    let result = h.grid_add_margin(&user, CROSS, SOL, 100 * USDC);
    err("add margin", &result, "CrossGrid");
}

/// Cancel-all on the cross trader is per orderbook: halting one cross grid leaves the other
/// market's orders resting.
#[test]
fn relayer_on_one_cross_grid_leaves_the_other_market_alone() {
    let (mut h, user) = setup();
    ok("SOL", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral)));
    ok("ETH", &h.grid_create(&user, ETH, cross_args(&h, ETH, GridMode::Neutral, 3_500.0, 10.0, 100)));
    past_cooldown_all(&mut h);
    // the fixture's own resting orders
    let (sol_book, eth_book) = (h.book_depth(SOL), h.book_depth(ETH));
    let plus = |(bids, asks): (usize, usize), (b, a): (usize, usize)| (bids + b, asks + a);

    ok("SOL ladder", &h.grid_place_orders(&user, CROSS, SOL, &[(3, Bid), (4, Bid), (6, Ask)]));
    ok("ETH ladder", &h.grid_place_orders(&user, CROSS, ETH, &[(4, Bid), (6, Ask)]));
    assert_eq!(h.book_depth(SOL), plus(sol_book, (2, 1)));
    assert_eq!(h.book_depth(ETH), plus(eth_book, (1, 1)));

    ok("halt SOL", &h.grid_halt(&user, CROSS, SOL, HaltReason::Other));
    assert_eq!(h.book_depth(SOL), sol_book);
    assert_eq!(h.book_depth(ETH), plus(eth_book, (1, 1)), "ETH orders untouched");
    assert_eq!(h.grid(&h.grid_key(&user, CROSS, ETH)).status, GridStatus::Running);
}

/// The band is read from the cross trader's position on the grid's market only.
#[test]
fn band_holds_on_the_cross_position() {
    let (mut h, user) = setup();
    // a Long BTC grid holds +50 lots; the ETH grid's band is unaffected by it
    ok("BTC", &h.grid_create(&user, BTC, btc_long(&h)));
    ok("ETH", &h.grid_create(&user, ETH, cross_args(&h, ETH, GridMode::Neutral, 3_500.0, 10.0, 100)));

    // the Flight fee leaves the cross trader, which Phoenix blocks during the deposit cooldown (S2)
    past_cooldown_all(&mut h);

    // Neutral from level 5 of 10: 500 lots short at most. A sell crossing the book fills at once,
    // and the check still counts the order's size on top of the position it filled into, so four
    // fills fit and the fifth is refused.
    let asks: Vec<_> = (0..4).map(|_| (0u16, Ask)).collect();
    ok("four fills", &h.grid_place_orders(&user, CROSS, ETH, &asks));
    assert_eq!(h.trader(&user.cross).position(h.asset_id(ETH)), -400);
    assert_eq!(h.trader(&user.cross).position(h.asset_id(BTC)), 50, "BTC untouched");
    let result = h.grid_place_orders(&user, CROSS, ETH, &[(0, Ask)]);
    err("fifth", &result, "PositionBandExceeded");
}

/// Each cross grid's stop sits in the cross trader's one conditional-orders account; stopping a
/// grid cancels its own market's stop only.
#[test]
fn stops_are_per_market_on_the_cross_trader() {
    let (mut h, user) = setup();
    let mut btc = btc_long(&h);
    btc.stop_loss_ticks = h.price_ticks(BTC, 95_000.0);
    let mut eth = eth_short(&h);
    eth.stop_loss_ticks = h.price_ticks(ETH, 3_700.0);
    ok("BTC", &h.grid_create(&user, BTC, btc));
    ok("ETH", &h.grid_create(&user, ETH, eth));

    let btc_stop = h.armed_stop_on(&user, CROSS, BTC).expect("BTC stop");
    let eth_stop = h.armed_stop_on(&user, CROSS, ETH).expect("ETH stop");
    assert_ne!(btc_stop, eth_stop);

    // re-arming BTC is refused (armed on its closing side), not confused by ETH's stop
    err("re-arm", &h.grid_arm_stops(&user, CROSS, BTC), "StopArmed");

    ok("stop BTC", &h.grid_stop(&user, CROSS, BTC));
    assert_eq!(h.armed_stop_on(&user, CROSS, BTC), None);
    assert_eq!(h.armed_stop_on(&user, CROSS, ETH), Some(eth_stop), "ETH stop kept");
}

/// Stop, close the position, close the grid: the collateral never left the cross trader, and
/// the market is free for a new cross grid.
#[test]
fn cross_grid_exit_and_reopen() {
    let (mut h, user) = setup();
    let mut args = sol_cross_args(&h, GridMode::Long);
    args.stop_loss_ticks = h.price_ticks(SOL, 140.0);
    ok("create", &h.grid_create(&user, SOL, args));
    let grid = h.grid_key(&user, CROSS, SOL);

    err("close while running", &h.grid_close(&user, CROSS, SOL), "GridNotStopped");
    ok("stop", &h.grid_stop(&user, CROSS, SOL));
    err("close with position", &h.grid_close(&user, CROSS, SOL), "PositionNotFlat");

    h.past_cooldown();
    ok(
        "close position",
        &h.grid_close_position(&user, CROSS, SOL, 500, h.price_ticks(SOL, 140.0)),
    );
    assert_eq!(h.trader(&user.cross).position(h.asset_id(SOL)), 0);

    let collateral = h.trader(&user.cross).header.quote_lot_collateral;
    ok("close", &h.grid_close(&user, CROSS, SOL));
    assert!(!h.account_exists(&grid));
    assert_eq!(h.trader(&user.cross).header.quote_lot_collateral, collateral, "no sweep");
    assert_eq!(h.user_account(&user).open_grids, 0);

    ok("reopen", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral)));
}

/// `user_close` waits for cross grids too.
#[test]
fn user_close_waits_for_cross_grids() {
    let (mut h, user) = setup();
    ok("create", &h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral)));
    err("user_close", &h.user_close(&user), "OpenGridsRemain");
}

/// hgrid's perp-asset-map offsets agree with Phoenix's own decoder on every fixture market.
#[test]
fn perp_asset_map_offsets_match_phoenix() {
    use phoenix_rise_accounts::perp_asset_map::PerpAssetMap;

    let h = HgridHarness::new();
    let data = h.ctx.account_data(&h.exchange.perp_asset_map);
    let mut aligned = vec![0u64; data.len().div_ceil(8)];
    let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut aligned);
    bytes[..data.len()].copy_from_slice(&data);
    let map = PerpAssetMap::try_from_account_bytes(&bytes[..data.len()]).unwrap();

    assert_eq!(&data[..8], &phoenix_cpi::account_discriminator::PERP_ASSET_MAP);
    let slots = u32::from_le_bytes(data[SLOTS_USED..SLOTS_USED + 4].try_into().unwrap());
    assert_eq!(slots, map.slots_used());

    let mut seen = 0;
    for entry in map.iter() {
        let metadata = entry.unwrap().metadata;
        let slot = (0..slots as usize)
            .map(|i| HEADER_LEN + i * ENTRY_LEN)
            .find(|start| data[start + 16..start + ENTRY_LEN] == *metadata.as_bytes())
            .expect("entry in its slot");
        let market = metadata.static_market_params().market_account;
        assert_eq!(data[slot + MARKET_ACCOUNT..slot + MARKET_ACCOUNT + 32], market);
        assert_eq!(data[slot + ISOLATED_ONLY], metadata.risk_params().isolated_only);
        assert_eq!(data[slot + IS_TOMBSTONED] != 0, metadata.is_tombstoned());
        assert_eq!(
            phoenix_cpi::parse_market_is_isolated_only(&data, &market.into()).unwrap(),
            metadata.risk_params().isolated_only != 0
        );
        seen += 1;
    }
    assert!(seen >= 3, "BTC, ETH, SOL");
}

/// Isolated-only markets (GOLD, SILVER, ...) take isolated grids only.
#[test]
fn isolated_only_market_rejected_for_cross() {
    let (mut h, user) = setup();
    h.set_isolated_only(SOL, true);

    let result = h.grid_create(&user, SOL, sol_cross_args(&h, GridMode::Neutral));
    err("cross", &result, "IsolatedOnlyMarket");
}
