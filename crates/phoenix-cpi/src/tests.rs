//! Unit tests ported from the Hedgin vault's `protocol/phoenix.rs`, plus the new encodings.
use anchor_lang::prelude::*;
use sha2::{Digest, Sha256};

use crate::{accounts::*, constants::*, error::PhoenixCpiError, ix, orders::*};

fn sighash(preimage: &str) -> [u8; 8] {
    Sha256::digest(preimage.as_bytes())[..8].try_into().unwrap()
}

fn assert_err<T: core::fmt::Debug>(result: Result<T>, error: PhoenixCpiError) {
    assert_eq!(result.unwrap_err(), anchor_lang::error::Error::from(error));
}

#[test]
fn discriminators_match_their_preimages() {
    use ix_discriminator::*;
    let cases = [
        (REGISTER_TRADER, "global:register_trader"),
        (DEPOSIT_FUNDS, "global:deposit_funds"),
        (WITHDRAW_FUNDS, "global:withdraw_funds"),
        (PLACE_MARKET_ORDER, "global:place_market_order"),
        (PLACE_LIMIT_ORDER, "global:place_limit_order"),
        (CANCEL_ALL, "global:cancel_all"),
        (CANCEL_UP_TO, "global:cancel_up_to"),
        (CANCEL_ORDERS_BY_ID, "global:cancel_orders_by_id"),
        (
            CREATE_CONDITIONAL_ORDERS_ACCOUNT,
            "global:create_conditional_orders_account",
        ),
        (
            PLACE_POSITION_CONDITIONAL_ORDER,
            "global:place_position_conditional_order",
        ),
        (CANCEL_CONDITIONAL_ORDER, "global:cancel_conditional_order"),
        (SYNC_PARENT_TO_CHILD, "global:sync_parent_to_child"),
        (TRANSFER_COLLATERAL, "global:transfer_collateral"),
        (
            TRANSFER_COLLATERAL_CHILD_TO_PARENT,
            "global:transfer_collateral_child_to_parent",
        ),
        (EMBER_DEPOSIT, "global:deposit"),
        (EMBER_WITHDRAW, "global:withdraw"),
        (HAWKEYE_VIEW_MARGIN, "global:view_margin"),
        (FLIGHT_PROXY_INSTRUCTION, "global:proxy_instruction"),
        (
            FLIGHT_PROXY_INSTRUCTION_WITH_FEE_OVERRIDE,
            "global:proxy_instruction_with_fee_override",
        ),
        (
            account_discriminator::GLOBAL_CONFIGURATION,
            "account:global_configuration",
        ),
        (account_discriminator::TRADER, "account:trader"),
        (
            account_discriminator::GLOBAL_TRADER_INDEX,
            "account:global_trader_index",
        ),
        (
            account_discriminator::ACTIVE_TRADER_BUFFER,
            "account:active_trader_buffer",
        ),
        (VIEW_MARGIN_RETURN_MAGIC, "return:phoenix_hawkeye_margin"),
    ];

    for (discriminator, preimage) in cases {
        assert_eq!(discriminator, sighash(preimage), "{preimage}");
    }
}

#[test]
fn derived_constants_match_their_seeds() {
    let ember = |seed: &[u8]| {
        Pubkey::find_program_address(&[PHOENIX_PROGRAM_ID.as_ref(), seed], &EMBER_PROGRAM_ID).0
    };

    assert_eq!(ember(b"state"), EMBER_STATE);
    assert_eq!(ember(b"vault"), EMBER_VAULT);
    assert_eq!(
        Pubkey::find_program_address(&[b"log"], &PHOENIX_PROGRAM_ID).0,
        PHOENIX_LOG_AUTHORITY
    );
    assert_eq!(
        Pubkey::find_program_address(&[b"global"], &PHOENIX_PROGRAM_ID).0,
        PHOENIX_GLOBAL_CONFIGURATION
    );
    assert_eq!(
        Pubkey::find_program_address(
            &[PHOENIX_PROGRAM_ID.as_ref(), b"global_state"],
            &FLIGHT_PROGRAM_ID
        )
        .0,
        FLIGHT_GLOBAL_STATE
    );
}

#[test]
fn register_trader_data_carries_subaccount_and_max_positions() {
    let data = ix::register_trader(
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        7,
        1,
    )
    .unwrap()
    .data;

    let mut expected = ix_discriminator::REGISTER_TRADER.to_vec();
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(&0u32.to_le_bytes());
    expected.extend_from_slice(&[0, 7]);

    assert_eq!(data, expected);
    assert_eq!(data.len(), 18);
}

#[test]
fn trader_address_uses_the_subaccount() {
    let authority = Pubkey::new_unique();
    assert_ne!(trader_address(&authority, 0), trader_address(&authority, 1));
    assert_eq!(
        trader_address(&authority, 3),
        Pubkey::find_program_address(
            &[b"trader", authority.as_ref(), &[0, 3]],
            &PHOENIX_PROGRAM_ID
        )
        .0
    );
}

#[test]
fn market_order_packet_matches_the_sdk_layout() {
    let packet = OrderPacket::ImmediateOrCancel {
        side: PhoenixSide::Ask,
        price_in_ticks: Some(50_000),
        num_base_lots: 1_000,
        num_quote_lots: None,
        min_base_lots_to_fill: 10,
        min_quote_lots_to_fill: 0,
        self_trade_behavior: PhoenixSelfTradeBehavior::DecrementTake,
        match_limit: None,
        client_order_id: 0x0102,
        last_valid_slot: Some(7),
        order_flags: OrderPacket::order_flags(true),
        cancel_existing: true,
    };

    let mut expected = ix_discriminator::PLACE_MARKET_ORDER.to_vec();
    expected.push(2); // ImmediateOrCancel
    expected.push(1); // Ask
    expected.push(1);
    expected.extend_from_slice(&50_000u64.to_le_bytes());
    expected.extend_from_slice(&1_000u64.to_le_bytes());
    expected.push(0);
    expected.extend_from_slice(&10u64.to_le_bytes());
    expected.extend_from_slice(&0u64.to_le_bytes());
    expected.push(2); // DecrementTake
    expected.push(0);
    expected.extend_from_slice(&0x0102u128.to_le_bytes());
    expected.push(1);
    expected.extend_from_slice(&7u64.to_le_bytes());
    expected.push(ORDER_FLAG_REDUCE_ONLY);
    expected.push(1);

    assert_eq!(packet.instruction_data().unwrap(), expected);
}

#[test]
fn limit_and_post_only_packets_share_the_limit_instruction() {
    let limit = OrderPacket::Limit {
        side: PhoenixSide::Bid,
        price_in_ticks: 100,
        num_base_lots: 5,
        self_trade_behavior: PhoenixSelfTradeBehavior::Abort,
        match_limit: Some(3),
        client_order_id: 0,
        last_valid_slot: None,
        order_flags: OrderPacket::order_flags(false),
        cancel_existing: false,
    }
    .instruction_data()
    .unwrap();

    let mut expected = ix_discriminator::PLACE_LIMIT_ORDER.to_vec();
    expected.push(1); // Limit
    expected.push(0); // Bid
    expected.extend_from_slice(&100u64.to_le_bytes());
    expected.extend_from_slice(&5u64.to_le_bytes());
    expected.push(0); // Abort
    expected.push(1);
    expected.extend_from_slice(&3u64.to_le_bytes());
    expected.extend_from_slice(&[0; 16]);
    expected.push(0);
    expected.push(ORDER_FLAG_NONE);
    expected.push(0);
    assert_eq!(limit, expected);

    let post_only = OrderPacket::post_only(PhoenixSide::Ask, 100, 5, 0)
        .instruction_data()
        .unwrap();

    let mut expected = ix_discriminator::PLACE_LIMIT_ORDER.to_vec();
    expected.push(0); // PostOnly
    expected.push(1); // Ask
    expected.extend_from_slice(&100u64.to_le_bytes());
    expected.extend_from_slice(&5u64.to_le_bytes());
    expected.extend_from_slice(&[0; 16]);
    expected.push(0); // slide = false
    expected.push(0);
    expected.push(ORDER_FLAG_NONE);
    expected.push(0);
    assert_eq!(post_only, expected);
}

#[test]
fn cancel_modes_encode_their_instruction() {
    assert_eq!(
        PhoenixCancelMode::All.instruction_data().unwrap(),
        ix_discriminator::CANCEL_ALL
    );

    let up_to = PhoenixCancelMode::UpTo {
        side: PhoenixSide::Ask,
        num_orders_to_cancel: None,
        tick_limit: Some(9),
    }
    .instruction_data()
    .unwrap();
    let mut expected = ix_discriminator::CANCEL_UP_TO.to_vec();
    expected.extend_from_slice(&[1, 0, 1]);
    expected.extend_from_slice(&9u64.to_le_bytes());
    assert_eq!(up_to, expected);

    let by_id = PhoenixCancelMode::ById {
        orders: vec![PhoenixCancelId {
            node_pointer: 4,
            price_in_ticks: 100,
            order_sequence_number: 42,
        }],
    }
    .instruction_data()
    .unwrap();
    let mut expected = ix_discriminator::CANCEL_ORDERS_BY_ID.to_vec();
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(&4u32.to_le_bytes());
    expected.extend_from_slice(&100u64.to_le_bytes());
    expected.extend_from_slice(&42u64.to_le_bytes());
    assert_eq!(by_id, expected);
}

#[test]
fn cancel_by_id_rejects_empty_and_oversized_lists() {
    let id = PhoenixCancelId {
        node_pointer: 0,
        price_in_ticks: 0,
        order_sequence_number: 0,
    };

    assert_err(
        PhoenixCancelMode::ById { orders: vec![] }.instruction_data(),
        PhoenixCpiError::InvalidInstructionData,
    );
    assert_err(
        PhoenixCancelMode::ById {
            orders: vec![id; MAX_CANCEL_ORDER_IDS + 1],
        }
        .instruction_data(),
        PhoenixCpiError::InvalidInstructionData,
    );
    assert!(PhoenixCancelMode::ById {
        orders: vec![id; MAX_CANCEL_ORDER_IDS],
    }
    .instruction_data()
    .is_ok());
}

fn trigger(trigger_price_in_ticks: u64, execution_price_in_ticks: u64) -> PhoenixTriggerOrder {
    PhoenixTriggerOrder {
        trade_side: PhoenixSide::Ask,
        kind: PhoenixTriggerKind::Ioc,
        trigger_price_in_ticks,
        execution_price_in_ticks,
    }
}

#[test]
fn position_conditional_order_matches_the_sdk_layout() {
    let greater = PhoenixPositionConditionalOrder {
        asset_id: 0,
        greater: Some(trigger(1_000, 999)),
        less: None,
        size: PhoenixConditionalSize::BaseLots(100),
    }
    .instruction_data()
    .unwrap();
    let mut expected = ix_discriminator::PLACE_POSITION_CONDITIONAL_ORDER.to_vec();
    expected.extend_from_slice(&0u32.to_le_bytes());
    expected.extend_from_slice(&[1, 0, 1, 0]);
    expected.extend_from_slice(&1_000u64.to_le_bytes());
    expected.extend_from_slice(&999u64.to_le_bytes());
    expected.push(0);
    expected.push(1);
    expected.extend_from_slice(&100u64.to_le_bytes());
    expected.push(0);
    assert_eq!(greater, expected);

    let less = PhoenixPositionConditionalOrder {
        asset_id: 2,
        greater: None,
        less: Some(PhoenixTriggerOrder {
            trade_side: PhoenixSide::Bid,
            kind: PhoenixTriggerKind::Limit,
            trigger_price_in_ticks: 7,
            execution_price_in_ticks: 8,
        }),
        size: PhoenixConditionalSize::Percent(50),
    }
    .instruction_data()
    .unwrap();
    let mut expected = ix_discriminator::PLACE_POSITION_CONDITIONAL_ORDER.to_vec();
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.push(0);
    expected.extend_from_slice(&[1, 1, 0, 1]);
    expected.extend_from_slice(&7u64.to_le_bytes());
    expected.extend_from_slice(&8u64.to_le_bytes());
    expected.push(0);
    expected.extend_from_slice(&[1, 50]);
    assert_eq!(less, expected);
}

#[test]
fn position_conditional_order_rejects_no_trigger_and_invalid_sizes() {
    let order = |greater, size| PhoenixPositionConditionalOrder {
        asset_id: 0,
        greater,
        less: None,
        size,
    };
    let armed = Some(trigger(1_000, 999));

    for invalid in [
        order(None, PhoenixConditionalSize::Percent(100)),
        order(armed, PhoenixConditionalSize::BaseLots(0)),
        order(armed, PhoenixConditionalSize::Percent(0)),
        order(armed, PhoenixConditionalSize::Percent(101)),
    ] {
        assert_err(
            invalid.instruction_data(),
            PhoenixCpiError::InvalidPhoenixConditionalOrder,
        );
    }

    assert!(order(armed, PhoenixConditionalSize::Percent(100))
        .instruction_data()
        .is_ok());
}

#[test]
fn conditional_order_cancel_matches_the_sdk_layout() {
    let cancel = PhoenixConditionalOrderCancel {
        conditional_order_index: 1,
        greater: true,
        less: false,
    }
    .instruction_data()
    .unwrap();
    let mut expected = ix_discriminator::CANCEL_CONDITIONAL_ORDER.to_vec();
    expected.extend_from_slice(&[1, 1, 0]);
    assert_eq!(cancel, expected);

    assert_err(
        PhoenixConditionalOrderCancel {
            conditional_order_index: 1,
            greater: false,
            less: false,
        }
        .instruction_data(),
        PhoenixCpiError::InvalidPhoenixConditionalOrder,
    );
}

#[test]
fn ember_data_encodes_amounts() {
    let keys = ix::EmberKeys {
        trader: &Pubkey::new_unique(),
        canonical_mint: &Pubkey::new_unique(),
        trader_usdc_account: &Pubkey::new_unique(),
        trader_canonical_account: &Pubkey::new_unique(),
        token_program: &Pubkey::new_unique(),
    };
    let deposit = ix::ember_deposit(&keys, 5).unwrap().data;
    assert_eq!(deposit.len(), 16);
    assert_eq!(deposit[8..], 5u64.to_le_bytes());

    let withdraw_all = ix::ember_withdraw(&keys, None).unwrap().data;
    assert_eq!(withdraw_all[8..], [0]);

    let withdraw = ix::ember_withdraw(&keys, Some(5)).unwrap().data;
    assert_eq!(withdraw.len(), 17);
}

#[test]
fn flight_proxy_prefixes_the_override_and_appends_the_inner_instruction() {
    let inner = ix::transfer_collateral(
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &[Pubkey::new_unique()],
        9,
    );
    let proxied = ix::flight_proxy(
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &inner,
        Some(5),
    );

    assert_eq!(proxied.program_id, FLIGHT_PROGRAM_ID);
    assert_eq!(
        proxied.data[..8],
        ix_discriminator::FLIGHT_PROXY_INSTRUCTION_WITH_FEE_OVERRIDE
    );
    assert_eq!(proxied.data[8], 1);
    assert_eq!(proxied.data[9..17], 5u64.to_le_bytes());
    assert_eq!(proxied.data[17..], inner.data[..]);
    assert_eq!(proxied.accounts.len(), 6 + inner.accounts.len());
    assert_eq!(proxied.accounts[6..], inner.accounts[..]);

    let plain = ix::flight_proxy(
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &Pubkey::new_unique(),
        &inner,
        None,
    );
    assert_eq!(plain.data[..8], ix_discriminator::FLIGHT_PROXY_INSTRUCTION);
    assert_eq!(plain.data[8..], inner.data[..]);
}

#[test]
fn global_config_reads_keys_at_their_offsets() {
    let mut data = vec![0u8; global_config_layout::LEN];
    data[..8].copy_from_slice(&account_discriminator::GLOBAL_CONFIGURATION);

    let keys: Vec<Pubkey> = (1..=6).map(|i| Pubkey::new_from_array([i; 32])).collect();
    for (offset, key) in [
        global_config_layout::CANONICAL_MINT,
        global_config_layout::GLOBAL_VAULT,
        global_config_layout::PERP_ASSET_MAP,
        global_config_layout::GLOBAL_TRADER_INDEX,
        global_config_layout::ACTIVE_TRADER_BUFFER,
        global_config_layout::WITHDRAW_QUEUE,
    ]
    .into_iter()
    .zip(&keys)
    {
        data[offset..offset + 32].copy_from_slice(key.as_ref());
    }

    assert_eq!(
        PhoenixGlobalConfig::parse(&data).unwrap(),
        PhoenixGlobalConfig {
            canonical_mint: keys[0],
            global_vault: keys[1],
            perp_asset_map: keys[2],
            global_trader_index: keys[3],
            active_trader_buffer: keys[4],
            withdraw_queue: keys[5],
        }
    );

    assert_err(
        PhoenixGlobalConfig::parse(&data[..global_config_layout::LEN - 1]),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
    data[0] ^= 1;
    assert_err(
        PhoenixGlobalConfig::parse(&data),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
}

fn arena_header(num_arenas: u16, num_active_arenas: u16) -> Vec<u8> {
    use multi_arena_layout::*;

    let mut data = vec![0u8; LEN];
    data[..8].copy_from_slice(&account_discriminator::GLOBAL_TRADER_INDEX);
    data[NUM_ARENAS..NUM_ARENAS + 2].copy_from_slice(&num_arenas.to_le_bytes());
    data[NUM_ACTIVE_ARENAS..NUM_ACTIVE_ARENAS + 2]
        .copy_from_slice(&num_active_arenas.to_le_bytes());

    data
}

#[test]
fn arena_count_reads_the_active_arenas_of_the_superblock() {
    let discriminator = account_discriminator::GLOBAL_TRADER_INDEX;

    assert_eq!(
        parse_arena_count(&arena_header(3, 3), discriminator).unwrap(),
        3
    );
    assert_eq!(
        parse_arena_count(&arena_header(3, 2), discriminator).unwrap(),
        2
    );
    assert_err(
        parse_arena_count(
            &arena_header(3, 3),
            account_discriminator::ACTIVE_TRADER_BUFFER,
        ),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
    assert_err(
        parse_arena_count(&arena_header(1, 0), discriminator),
        PhoenixCpiError::InvalidPhoenixRemainingAccounts,
    );
}

fn trader_data(trader: &Trader) -> Vec<u8> {
    use trader_layout::*;

    let mut data = vec![0u8; LEN];
    data[..8].copy_from_slice(&account_discriminator::TRADER);
    data[AUTHORITY..AUTHORITY + 32].copy_from_slice(trader.authority.as_ref());
    data[QUOTE_LOT_COLLATERAL..QUOTE_LOT_COLLATERAL + 8]
        .copy_from_slice(&trader.quote_lot_collateral.to_le_bytes());
    data[FLAGS..FLAGS + 4].copy_from_slice(&trader.flags.to_le_bytes());
    data[WITHDRAW_QUEUE_NODE..WITHDRAW_QUEUE_NODE + 4]
        .copy_from_slice(&trader.withdraw_queue_node.to_le_bytes());
    data[MAX_POSITIONS..MAX_POSITIONS + 4].copy_from_slice(&trader.max_positions.to_le_bytes());
    data[TRADER_PREFERENCE_BITS..TRADER_PREFERENCE_BITS + 4]
        .copy_from_slice(&trader.trader_preference_bits.to_le_bytes());
    data[PDA_INDEX] = trader.trader_pda_index;
    data[SUBACCOUNT_INDEX] = trader.trader_subaccount_index;
    data[POSITION_COUNT..POSITION_COUNT + 8].copy_from_slice(&trader.position_count.to_le_bytes());

    data
}

fn empty_trader(authority: Pubkey) -> Trader {
    Trader {
        authority,
        quote_lot_collateral: 0,
        flags: 0,
        withdraw_queue_node: 0,
        max_positions: 32,
        trader_preference_bits: 0,
        trader_pda_index: TRADER_PDA_INDEX,
        trader_subaccount_index: CROSS_SUBACCOUNT_INDEX,
        position_count: 0,
    }
}

#[test]
fn trader_header_round_trips_through_its_offsets() {
    let trader = Trader {
        quote_lot_collateral: -7,
        flags: TRADER_READY_FLAGS | 1,
        withdraw_queue_node: 3,
        max_positions: 1,
        trader_preference_bits: 1,
        trader_subaccount_index: 4,
        position_count: 2,
        ..empty_trader(Pubkey::new_unique())
    };

    assert_eq!(Trader::parse(&trader_data(&trader)).unwrap(), trader);
}

#[test]
fn trader_validates_authority_and_indices() {
    let user = Pubkey::new_unique();
    let trader = empty_trader(user);

    assert!(trader.validate_authority(user, 0).is_ok());
    assert_err(
        trader.validate_authority(Pubkey::new_unique(), 0),
        PhoenixCpiError::InvalidPhoenixTrader,
    );
    assert_err(
        trader.validate_authority(user, 1),
        PhoenixCpiError::InvalidPhoenixTrader,
    );
}

#[test]
fn trader_is_ready_only_with_every_ready_flag() {
    let trader = empty_trader(Pubkey::new_unique());

    assert_err(trader.is_ready(), PhoenixCpiError::PhoenixTraderNotReady);
    assert_err(
        Trader {
            flags: CAPABILITY_CAN_DEPOSIT | CAPABILITY_CAN_WITHDRAW,
            ..trader
        }
        .is_ready(),
        PhoenixCpiError::PhoenixTraderNotReady,
    );
    assert!(Trader {
        flags: TRADER_READY_FLAGS,
        ..trader
    }
    .is_ready()
    .is_ok());
}

#[test]
fn trader_is_empty_without_collateral_positions_or_queued_withdrawal() {
    let trader = empty_trader(Pubkey::new_unique());
    assert!(trader.is_empty().is_ok());

    for not_empty in [
        Trader {
            quote_lot_collateral: 1,
            ..trader
        },
        Trader {
            position_count: 1,
            ..trader
        },
        Trader {
            withdraw_queue_node: 1,
            ..trader
        },
    ] {
        assert_err(not_empty.is_empty(), PhoenixCpiError::PhoenixTraderNotEmpty);
    }
}

#[test]
fn matching_engine_response_reads_fills() {
    let words: [u64; 8] = [0, 0, 300, 0, 0, 5, 0, 0];
    let data: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();

    let response = MatchingEngineResponse::parse(&data).unwrap();
    assert_eq!(response.base_lots_filled(), 5);
    assert_eq!(response.quote_lots_filled(), 300);
    assert_eq!(response.order_sequence_number(), None);

    let words: [u64; 8] = [100, 42, 0, 0, 0, 0, 20, 2];
    let data: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();

    let response = MatchingEngineResponse::parse(&data).unwrap();
    assert_eq!(response.order_sequence_number(), Some(42));
    assert_eq!(response.num_base_lots_posted, 2);

    assert_err(
        MatchingEngineResponse::parse(&data[..63]),
        PhoenixCpiError::PhoenixReturnDataInvalid,
    );
}

/// `ViewMargin` return data captured from mainnet Hawkeye after a 1 SOL long.
const MAINNET_VIEW_MARGIN_RETURN: [u8; 112] = [
    63, 37, 255, 61, 157, 91, 95, 149, 1, 0, 1, 0, 0, 0, 0, 0, 61, 252, 153, 59, 0, 0, 0, 0, 29,
    91, 146, 59, 0, 0, 0, 0, 61, 234, 31, 59, 0, 0, 0, 0, 61, 234, 31, 59, 0, 0, 0, 0, 224, 112,
    114, 0, 0, 0, 0, 0, 112, 56, 57, 0, 0, 0, 0, 0, 72, 241, 62, 0, 0, 0, 0, 0, 96, 227, 22, 0, 0,
    0, 0, 0, 176, 113, 11, 0, 0, 0, 0, 0, 224, 94, 248, 255, 255, 255, 255, 255, 224, 94, 248, 255,
    255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0,
];

#[test]
fn view_margin_return_decodes_a_mainnet_response() {
    let mut data = MAINNET_VIEW_MARGIN_RETURN.to_vec();
    assert!(!parse_is_liquidatable(&data).unwrap());

    data[VIEW_MARGIN_IS_LIQUIDATABLE_OFFSET] = 1;
    assert!(parse_is_liquidatable(&data).unwrap());

    data[8] = 2;
    assert_err(
        parse_is_liquidatable(&data),
        PhoenixCpiError::PhoenixReturnDataInvalid,
    );
    assert_err(
        parse_is_liquidatable(&MAINNET_VIEW_MARGIN_RETURN[..111]),
        PhoenixCpiError::PhoenixReturnDataInvalid,
    );
}

#[test]
fn trader_position_reads_the_active_entries() {
    use trader_layout::*;

    let mut data = trader_data(&empty_trader(Pubkey::new_unique()));
    data.resize(POSITION_ENTRIES + 2 * POSITION_ENTRY_LEN, 0);
    data[POSITION_CAPACITY..POSITION_CAPACITY + 8].copy_from_slice(&2u64.to_le_bytes());
    let entry = |data: &mut Vec<u8>, slot: usize, asset: u64, lots: i64| {
        let at = POSITION_ENTRIES + slot * POSITION_ENTRY_LEN;
        data[at..at + 8].copy_from_slice(&asset.to_le_bytes());
        data[at + 8..at + 16].copy_from_slice(&lots.to_le_bytes());
    };
    entry(&mut data, 0, 2, -150);
    entry(&mut data, 1, 5, 40);

    // only the first `len` slots count
    data[POSITION_COUNT..POSITION_COUNT + 8].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(parse_trader_position(&data, 2).unwrap(), -150);
    assert_eq!(parse_trader_position(&data, 5).unwrap(), 0);

    data[POSITION_COUNT..POSITION_COUNT + 8].copy_from_slice(&2u64.to_le_bytes());
    assert_eq!(parse_trader_position(&data, 5).unwrap(), 40);
    assert_eq!(parse_trader_position(&data, 7).unwrap(), 0);

    // a length past the account is rejected
    data[POSITION_COUNT..POSITION_COUNT + 8].copy_from_slice(&3u64.to_le_bytes());
    assert_err(
        parse_trader_position(&data, 2),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
}

#[test]
fn trader_position_entry_reads_virtual_quote_lots() {
    use trader_layout::*;

    let mut data = trader_data(&empty_trader(Pubkey::new_unique()));
    data.resize(POSITION_ENTRIES + POSITION_ENTRY_LEN, 0);
    data[POSITION_COUNT..POSITION_COUNT + 8].copy_from_slice(&1u64.to_le_bytes());
    let at = POSITION_ENTRIES;
    data[at..at + 8].copy_from_slice(&3u64.to_le_bytes());
    data[at + 8..at + 16].copy_from_slice(&100i64.to_le_bytes());
    data[at + 16..at + 24].copy_from_slice(&(-150_500_000i64).to_le_bytes());

    assert_eq!(
        parse_trader_position_entry(&data, 3).unwrap(),
        PositionEntry {
            base_lots: 100,
            virtual_quote_lots: -150_500_000
        }
    );
    assert_eq!(
        parse_trader_position_entry(&data, 4).unwrap(),
        PositionEntry::default()
    );
}

#[test]
fn armed_conditional_order_scans_from_slot_one() {
    use conditional_orders_layout::*;

    let mut data = vec![0u8; HEADER_LEN + 3 * ORDER_LEN];
    assert_eq!(parse_armed_conditional_order(&data, None), None);

    // slot 0 is reserved and ignored
    data[HEADER_LEN + LESS_TRIGGER + TRIGGER_FLAGS] = 1;
    assert_eq!(parse_armed_conditional_order(&data, None), None);

    // an inactive trigger (flags without bit 0) doesn't count
    data[HEADER_LEN + 2 * ORDER_LEN + GREATER_TRIGGER + TRIGGER_FLAGS] = 0b110;
    assert_eq!(parse_armed_conditional_order(&data, None), None);

    data[HEADER_LEN + 2 * ORDER_LEN + LESS_TRIGGER + TRIGGER_FLAGS] = 1;
    assert_eq!(parse_armed_conditional_order(&data, None), Some(2));
    data[HEADER_LEN + ORDER_LEN + GREATER_TRIGGER + TRIGGER_FLAGS] = 0b11;
    assert_eq!(parse_armed_conditional_order(&data, None), Some(1));
}

#[test]
fn armed_conditional_order_filters_by_market() {
    use conditional_orders_layout::*;

    // a cross trader's stops: slot 1 on asset 3, slot 2 on asset 7
    let mut data = vec![0u8; HEADER_LEN + 3 * ORDER_LEN];
    for (slot, asset_id) in [(1usize, 3u32), (2, 7)] {
        let order = HEADER_LEN + slot * ORDER_LEN;
        data[order + ASSET_ID..order + ASSET_ID + 4].copy_from_slice(&asset_id.to_le_bytes());
        data[order + LESS_TRIGGER + TRIGGER_FLAGS] = FLAG_ACTIVE | FLAG_BID;
    }

    assert_eq!(parse_armed_conditional_order(&data, None), Some(1));
    assert_eq!(parse_armed_conditional_order(&data, Some(3)), Some(1));
    assert_eq!(parse_armed_conditional_order(&data, Some(7)), Some(2));
    assert_eq!(parse_armed_conditional_order(&data, Some(5)), None);
    assert_eq!(
        parse_armed_conditional_order_side(&data, 7),
        Some((2, PhoenixSide::Bid))
    );
    assert_eq!(parse_armed_conditional_order_side(&data, 5), None);
}

#[test]
fn market_is_isolated_only_finds_the_orderbook_entry() {
    use perp_asset_map_layout::*;

    assert_eq!(
        account_discriminator::PERP_ASSET_MAP,
        sighash("account:perp_asset_map")
    );
    let (sol, gold, gone) = (
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
    );
    let mut data = vec![0u8; HEADER_LEN + 3 * ENTRY_LEN];
    data[..8].copy_from_slice(&account_discriminator::PERP_ASSET_MAP);
    data[SLOTS_USED..SLOTS_USED + 4].copy_from_slice(&3u32.to_le_bytes());
    for (slot, market, isolated_only, tombstoned) in
        [(0, sol, 0u8, 0u8), (1, gold, 1, 0), (2, gone, 0, 1)]
    {
        let entry = HEADER_LEN + slot * ENTRY_LEN;
        data[entry + MARKET_ACCOUNT..entry + MARKET_ACCOUNT + 32].copy_from_slice(market.as_ref());
        data[entry + ISOLATED_ONLY] = isolated_only;
        data[entry + IS_TOMBSTONED] = tombstoned;
    }

    assert!(!parse_market_is_isolated_only(&data, &sol).unwrap());
    assert!(parse_market_is_isolated_only(&data, &gold).unwrap());
    // tombstoned and unknown markets aren't found
    for missing in [gone, Pubkey::new_unique()] {
        assert_err(
            parse_market_is_isolated_only(&data, &missing),
            PhoenixCpiError::InvalidPhoenixAccount,
        );
    }
    // only `slots_used` entries are scanned, and they must fit the account
    data[SLOTS_USED..SLOTS_USED + 4].copy_from_slice(&1u32.to_le_bytes());
    assert_err(
        parse_market_is_isolated_only(&data, &gold),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
    data[SLOTS_USED..SLOTS_USED + 4].copy_from_slice(&4u32.to_le_bytes());
    assert_err(
        parse_market_is_isolated_only(&data, &sol),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
}

#[test]
fn limit_packet_cancels_the_resting_side_on_self_trade() {
    match OrderPacket::limit(PhoenixSide::Bid, 10, 2, 7) {
        OrderPacket::Limit {
            self_trade_behavior,
            client_order_id,
            order_flags,
            ..
        } => {
            assert_eq!(self_trade_behavior, PhoenixSelfTradeBehavior::CancelProvide);
            assert_eq!(client_order_id, 7);
            assert_eq!(order_flags, ORDER_FLAG_NONE);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn orderbook_asset_id_reads_the_header() {
    assert_eq!(
        account_discriminator::ORDERBOOK,
        sighash("account:orderbook")
    );
    let mut data = vec![0u8; 64];
    data[..8].copy_from_slice(&account_discriminator::ORDERBOOK);
    data[32..36].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(parse_orderbook_asset_id(&data).unwrap(), 7);
    data[0] ^= 1;
    assert_err(
        parse_orderbook_asset_id(&data),
        PhoenixCpiError::InvalidPhoenixAccount,
    );
}

#[test]
fn armed_conditional_order_side_reads_the_bid_bit() {
    use conditional_orders_layout::*;

    let mut data = vec![0u8; HEADER_LEN + 2 * ORDER_LEN];
    assert_eq!(parse_armed_conditional_order_side(&data, 0), None);
    let less = HEADER_LEN + ORDER_LEN + LESS_TRIGGER + TRIGGER_FLAGS;
    data[less] = FLAG_ACTIVE;
    assert_eq!(
        parse_armed_conditional_order_side(&data, 0),
        Some((1, PhoenixSide::Ask))
    );
    data[less] = FLAG_ACTIVE | FLAG_BID;
    assert_eq!(
        parse_armed_conditional_order_side(&data, 0),
        Some((1, PhoenixSide::Bid))
    );
}
