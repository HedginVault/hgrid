//! Our hand-rolled encodings against `phoenix-rise-ix` 0.6.5, byte for byte and meta for meta.
use anchor_lang::{prelude::Pubkey, solana_program::instruction::Instruction};
use phoenix_cpi::{ix, OrderPacket, PhoenixSide};
use phoenix_rise_ix::{
    flight::{create_proxy_instruction_ix, ProxyInstructionParams},
    limit_order::{create_place_limit_order_ix, LimitOrderParams},
    order_packet::OrderPacket as RiseOrderPacket,
    register_trader::{create_register_trader_ix, RegisterTraderParams},
    sync_parent_to_child::{create_sync_parent_to_child_ix, SyncParentToChildParams},
    transfer_collateral::{
        create_transfer_collateral_child_to_parent_ix, create_transfer_collateral_ix,
        TransferCollateralChildToParentParams, TransferCollateralParams,
    },
    types::{OrderFlags, Side},
};

fn theirs(ix: phoenix_rise_ix::types::Instruction) -> Instruction {
    ix.into()
}

fn metas(ix: &Instruction) -> Vec<(Pubkey, bool, bool)> {
    ix.accounts
        .iter()
        .map(|meta| (meta.pubkey, meta.is_signer, meta.is_writable))
        .collect()
}

fn assert_same(ours: &Instruction, theirs: &Instruction) {
    assert_eq!(ours.program_id, theirs.program_id);
    assert_eq!(ours.data, theirs.data);
    assert_eq!(metas(ours), metas(theirs));
}

struct Keys {
    payer: Pubkey,
    user: Pubkey,
    cross: Pubkey,
    child: Pubkey,
    perp_asset_map: Pubkey,
    gti: Vec<Pubkey>,
    atb: Vec<Pubkey>,
    orderbook: Pubkey,
    spline: Pubkey,
}

impl Keys {
    fn new() -> Self {
        let user = Pubkey::new_unique();
        let orderbook = Pubkey::new_unique();
        Self {
            payer: Pubkey::new_unique(),
            user,
            cross: phoenix_cpi::trader_address(&user, 0),
            child: phoenix_cpi::trader_address(&user, 1),
            perp_asset_map: Pubkey::new_unique(),
            gti: vec![Pubkey::new_unique(), Pubkey::new_unique()],
            atb: vec![Pubkey::new_unique()],
            orderbook,
            spline: phoenix_cpi::spline_collection_address(&orderbook),
        }
    }

    fn tail(&self) -> Vec<Pubkey> {
        self.gti.iter().chain(&self.atb).copied().collect()
    }
}

fn register(keys: &Keys, trader_account: Pubkey, subaccount: u8, max_positions: u32) {
    let ours = ix::register_trader(
        &keys.payer,
        &keys.user,
        &trader_account,
        subaccount,
        max_positions,
    )
    .unwrap();
    let theirs = theirs(
        create_register_trader_ix(
            RegisterTraderParams::builder()
                .payer(keys.payer)
                .trader(keys.user)
                .trader_account(trader_account)
                .max_positions(max_positions as u64)
                .trader_pda_index(0)
                .subaccount_index(subaccount)
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    assert_same(&ours, &theirs);
}

#[test]
fn register_cross_trader_matches_rise_ix() {
    let keys = Keys::new();
    register(&keys, keys.cross, 0, 32);
}

#[test]
fn register_isolated_child_matches_rise_ix() {
    let keys = Keys::new();
    register(&keys, keys.child, 1, 1);
}

#[test]
fn sync_parent_to_child_matches_rise_ix() {
    let keys = Keys::new();
    let ours = ix::sync_parent_to_child(&keys.user, &keys.cross, &keys.child, &keys.gti);
    let theirs = theirs(
        create_sync_parent_to_child_ix(
            SyncParentToChildParams::builder()
                .trader_wallet(keys.user)
                .parent_trader_account(keys.cross)
                .child_trader_account(keys.child)
                .global_trader_index(keys.gti.clone())
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    assert_same(&ours, &theirs);
}

#[test]
fn transfer_collateral_matches_rise_ix() {
    let keys = Keys::new();
    let ours = ix::transfer_collateral(
        &keys.user,
        &keys.cross,
        &keys.child,
        &keys.perp_asset_map,
        &keys.tail(),
        123_456,
    );
    let theirs = theirs(
        create_transfer_collateral_ix(
            TransferCollateralParams::builder()
                .trader(keys.user)
                .src_trader_account(keys.cross)
                .dst_trader_account(keys.child)
                .perp_asset_map(keys.perp_asset_map)
                .global_trader_index(keys.gti.clone())
                .active_trader_buffer(keys.atb.clone())
                .amount(123_456)
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    assert_same(&ours, &theirs);
}

#[test]
fn transfer_collateral_child_to_parent_matches_rise_ix() {
    let keys = Keys::new();
    let ours = ix::transfer_collateral_child_to_parent(
        &keys.user,
        &keys.child,
        &keys.cross,
        &keys.perp_asset_map,
        &keys.tail(),
    );
    let theirs = theirs(
        create_transfer_collateral_child_to_parent_ix(
            TransferCollateralChildToParentParams::builder()
                .trader(keys.user)
                .child_trader_account(keys.child)
                .parent_trader_account(keys.cross)
                .perp_asset_map(keys.perp_asset_map)
                .global_trader_index(keys.gti.clone())
                .active_trader_buffer(keys.atb.clone())
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    assert_same(&ours, &theirs);
}

/// rise-ix's limit builder always sends `Limit`; its post-only packet is serialized by hand onto
/// the same accounts, as the TS SDK does for `place_limit_order` with post-only.
fn rise_post_only(
    keys: &Keys,
    side: Side,
    price: u64,
    lots: u64,
    client_order_id: u128,
) -> Instruction {
    let mut limit = theirs(
        create_place_limit_order_ix(
            LimitOrderParams::builder()
                .trader(keys.user)
                .trader_account(keys.child)
                .perp_asset_map(keys.perp_asset_map)
                .orderbook(keys.orderbook)
                .spline_collection(keys.spline)
                .global_trader_index(keys.gti.clone())
                .active_trader_buffer(keys.atb.clone())
                .side(side)
                .price_in_ticks(price)
                .num_base_lots(lots)
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    let packet = RiseOrderPacket::post_only(
        side,
        price,
        lots,
        client_order_id.to_le_bytes(),
        false,
        None,
        OrderFlags::None,
        false,
    );
    limit.data.truncate(8);
    limit.data.extend(borsh::to_vec(&packet).unwrap());
    limit
}

fn our_post_only(
    keys: &Keys,
    side: PhoenixSide,
    price: u64,
    lots: u64,
    client_order_id: u128,
) -> Instruction {
    let tail = keys.tail();
    ix::place_order(
        &ix::MarketKeys {
            trader: &keys.user,
            trader_account: &keys.child,
            perp_asset_map: &keys.perp_asset_map,
            tail: &tail,
            orderbook: &keys.orderbook,
            spline_collection: &keys.spline,
        },
        &OrderPacket::post_only(side, price, lots, client_order_id),
    )
    .unwrap()
}

#[test]
fn post_only_order_matches_rise_ix() {
    let keys = Keys::new();
    assert_same(
        &our_post_only(&keys, PhoenixSide::Bid, 1_500, 7, 4),
        &rise_post_only(&keys, Side::Bid, 1_500, 7, 4),
    );
}

#[test]
fn flight_proxy_with_fee_override_matches_rise_ix() {
    let keys = Keys::new();
    let builder_authority = Pubkey::new_unique();
    let builder_trader = Pubkey::new_unique();
    let builder_state = phoenix_cpi::flight_builder_state_address(&builder_authority);

    let ours = ix::flight_proxy(
        &builder_authority,
        &builder_trader,
        &builder_state,
        &keys.user,
        &our_post_only(&keys, PhoenixSide::Ask, 1_600, 3, 9),
        Some(5),
    );

    let inner = rise_post_only(&keys, Side::Ask, 1_600, 3, 9);
    let theirs = theirs(
        create_proxy_instruction_ix(
            ProxyInstructionParams::builder()
                .builder_authority(builder_authority)
                .builder_trader_account(builder_trader)
                .trader_wallet(keys.user)
                .inner_instruction(phoenix_rise_ix::types::Instruction {
                    program_id: inner.program_id,
                    accounts: inner
                        .accounts
                        .iter()
                        .map(|meta| phoenix_rise_ix::types::AccountMeta {
                            pubkey: meta.pubkey,
                            is_signer: meta.is_signer,
                            is_writable: meta.is_writable,
                        })
                        .collect(),
                    data: inner.data.clone(),
                })
                .fee_bps_override(5)
                .build()
                .unwrap(),
        )
        .unwrap(),
    );
    assert_same(&ours, &theirs);
}

#[test]
fn flight_global_state_matches_rise_ix() {
    assert_eq!(
        phoenix_cpi::FLIGHT_GLOBAL_STATE,
        phoenix_rise_ix::flight::get_flight_global_state_address().unwrap()
    );
    let authority = Pubkey::new_unique();
    assert_eq!(
        phoenix_cpi::flight_builder_state_address(&authority),
        phoenix_rise_ix::flight::get_flight_builder_state_address(&authority).unwrap()
    );
}
