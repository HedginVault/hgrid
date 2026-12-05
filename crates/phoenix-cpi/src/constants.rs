//! Program ids, discriminators and account layouts.
use anchor_lang::prelude::*;

pub const PHOENIX_PROGRAM_ID: Pubkey = pubkey!("EtrnLzgbS7nMMy5fbD42kXiUzGg8XQzJ972Xtk1cjWih");
pub const PHOENIX_LOG_AUTHORITY: Pubkey = pubkey!("GdxfTLSsdSY37G6fZoYtdGDSfgFnbT2EmRpuePZxWShS");
pub const PHOENIX_GLOBAL_CONFIGURATION: Pubkey =
    pubkey!("2zskx2iyCvb6Stg7RBZkt1f6MrF4dpYtMG3yMvKwqtUZ");
pub const HAWKEYE_PROGRAM_ID: Pubkey = pubkey!("RiSeVw3ZjNfsaXPRb4mgaqYaEEt41pNNJoDvVh7pgQj");
pub const EMBER_PROGRAM_ID: Pubkey = pubkey!("EMBERpYNE6ehWmXymZZS2skiFmCa9V5dp14e1iduM5qy");
/// PDA `[PHOENIX_PROGRAM_ID, "state"]` under Ember.
pub const EMBER_STATE: Pubkey = pubkey!("6ur7v6AXNpnHeEb6xuk7PyezvZ1i5GrgYyWZkNCpzbRz");
/// PDA `[PHOENIX_PROGRAM_ID, "vault"]` under Ember, the USDC custody.
pub const EMBER_VAULT: Pubkey = pubkey!("FKcEb4TdPDTRuMnQDpSEPQBcrm15S73xiUD6Qf8ZLUkq");
/// The only collateral Ember wraps 1:1 into the Phoenix canonical token.
pub const USDC_MINT: Pubkey = pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

pub const FLIGHT_PROGRAM_ID: Pubkey = pubkey!("F1ightu9cujFYo34k9CabifLrJT8qzfDVM2Q7BqhJn2W");
/// PDA `[PHOENIX_PROGRAM_ID, "global_state"]` under Flight.
pub const FLIGHT_GLOBAL_STATE: Pubkey = pubkey!("8nccjm9jfLCCLvwEsuWy9N6Afanv32FkCBSvryuZeQc5");

/// Every hgrid trader uses PDA index 0; the subaccount picks cross (0) or an isolated child.
pub const TRADER_PDA_INDEX: u8 = 0;
pub const CROSS_SUBACCOUNT_INDEX: u8 = 0;
pub const MAX_CHILD_SUBACCOUNT_INDEX: u8 = 100;

pub const CAPABILITY_CAN_PLACE_LIMIT: u32 = 1 << 1;
pub const CAPABILITY_CAN_PLACE_MARKET: u32 = 1 << 2;
pub const CAPABILITY_CAN_RISK_INCREASE: u32 = 1 << 3;
pub const CAPABILITY_CAN_DEPOSIT: u32 = 1 << 4;
pub const CAPABILITY_CAN_WITHDRAW: u32 = 1 << 5;
/// Flags an onboarded trader holds, a freshly registered one may have none.
pub const TRADER_READY_FLAGS: u32 =
    CAPABILITY_CAN_PLACE_MARKET | CAPABILITY_CAN_DEPOSIT | CAPABILITY_CAN_WITHDRAW;

pub const ORDER_FLAG_NONE: u8 = 0;
pub const ORDER_FLAG_REDUCE_ONLY: u8 = 128;

pub const MAX_CANCEL_ORDER_IDS: usize = 100;

/// `sha256("global:<name>")[..8]`
pub mod ix_discriminator {
    pub const REGISTER_TRADER: [u8; 8] = [75, 243, 224, 167, 1, 5, 51, 32];
    pub const DEPOSIT_FUNDS: [u8; 8] = [202, 39, 52, 211, 53, 20, 250, 88];
    pub const WITHDRAW_FUNDS: [u8; 8] = [241, 36, 29, 111, 208, 31, 104, 217];
    pub const PLACE_MARKET_ORDER: [u8; 8] = [90, 118, 192, 252, 192, 99, 39, 145];
    pub const PLACE_LIMIT_ORDER: [u8; 8] = [108, 176, 33, 186, 146, 229, 1, 197];
    pub const CANCEL_ALL: [u8; 8] = [98, 191, 75, 220, 115, 40, 71, 237];
    pub const CANCEL_UP_TO: [u8; 8] = [26, 209, 244, 253, 59, 175, 227, 54];
    pub const CANCEL_ORDERS_BY_ID: [u8; 8] = [234, 204, 126, 94, 222, 22, 141, 24];
    pub const CREATE_CONDITIONAL_ORDERS_ACCOUNT: [u8; 8] = [201, 6, 112, 61, 231, 15, 57, 248];
    pub const PLACE_POSITION_CONDITIONAL_ORDER: [u8; 8] = [65, 108, 83, 129, 76, 193, 92, 143];
    pub const CANCEL_CONDITIONAL_ORDER: [u8; 8] = [82, 104, 25, 51, 248, 54, 66, 184];
    pub const SYNC_PARENT_TO_CHILD: [u8; 8] = [175, 137, 217, 11, 235, 39, 150, 19];
    pub const TRANSFER_COLLATERAL: [u8; 8] = [157, 163, 63, 27, 242, 72, 251, 97];
    pub const TRANSFER_COLLATERAL_CHILD_TO_PARENT: [u8; 8] =
        [51, 100, 177, 115, 139, 135, 247, 139];
    pub const EMBER_DEPOSIT: [u8; 8] = [242, 35, 198, 137, 82, 225, 242, 182];
    pub const EMBER_WITHDRAW: [u8; 8] = [183, 18, 70, 156, 148, 109, 161, 34];
    pub const HAWKEYE_VIEW_MARGIN: [u8; 8] = [178, 10, 124, 173, 236, 210, 117, 6];
    pub const FLIGHT_PROXY_INSTRUCTION: [u8; 8] = [24, 154, 56, 104, 106, 8, 35, 7];
    pub const FLIGHT_PROXY_INSTRUCTION_WITH_FEE_OVERRIDE: [u8; 8] =
        [225, 237, 101, 127, 134, 17, 167, 68];
}

/// `sha256("account:<name>")[..8]`
pub mod account_discriminator {
    pub const GLOBAL_CONFIGURATION: [u8; 8] = [37, 146, 212, 210, 47, 136, 111, 20];
    pub const TRADER: [u8; 8] = [41, 97, 73, 105, 110, 214, 112, 9];
    pub const GLOBAL_TRADER_INDEX: [u8; 8] = [145, 92, 169, 6, 5, 144, 1, 205];
    pub const ACTIVE_TRADER_BUFFER: [u8; 8] = [192, 255, 205, 165, 80, 154, 131, 5];
    pub const ORDERBOOK: [u8; 8] = [65, 1, 40, 241, 166, 14, 86, 188];
    pub const PERP_ASSET_MAP: [u8; 8] = [142, 54, 115, 223, 124, 239, 108, 38];
}

/// `OrderbookHeader`: discriminant, status, base lot decimals, padding, sequence number (16), then
/// `asset_id: u32`.
pub mod orderbook_layout {
    pub const ASSET_ID: usize = 32;
}

/// `PerpAssetMap` (phoenix-rise-accounts 0.6.5): a 48-byte header (discriminant, sequence number
/// (16), `num_assets: u16`, padding, then `{ slots_used: u32, tombstones: u32, capacity: u64 }`),
/// then 1,584-byte entries `{ symbol: [u8; 16], metadata }`. Entry offsets: the metadata starts at
/// 16; `StaticMarketParams` sits at metadata + 904 (`market_account` first), `RiskParams` at
/// metadata + 1016 (`isolated_only` at + 192), the short-map metadata at metadata + 1448
/// (`is_tombstoned` at + 2).
pub mod perp_asset_map_layout {
    pub const HEADER_LEN: usize = 48;
    pub const SLOTS_USED: usize = 32;
    pub const ENTRY_LEN: usize = 1_584;
    pub const MARKET_ACCOUNT: usize = 920;
    pub const ISOLATED_ONLY: usize = 1_224;
    pub const IS_TOMBSTONED: usize = 1_466;
}

/// `sha256("return:phoenix_hawkeye_margin")[..8]`
pub const VIEW_MARGIN_RETURN_MAGIC: [u8; 8] = [63, 37, 255, 61, 157, 91, 95, 149];
pub const VIEW_MARGIN_RETURN_VERSION: u16 = 1;
/// 16-byte header followed by twelve 8-byte margin fields.
pub const VIEW_MARGIN_RETURN_LEN: usize = 112;
pub const VIEW_MARGIN_IS_LIQUIDATABLE_OFFSET: usize = 14;

pub const MATCHING_ENGINE_RESPONSE_LEN: usize = 64;

pub mod global_config_layout {
    pub const LEN: usize = 776;
    pub const CANONICAL_MINT: usize = 296;
    pub const GLOBAL_VAULT: usize = 328;
    pub const PERP_ASSET_MAP: usize = 360;
    pub const GLOBAL_TRADER_INDEX: usize = 392;
    pub const ACTIVE_TRADER_BUFFER: usize = 424;
    pub const WITHDRAW_QUEUE: usize = 472;
}

pub mod multi_arena_layout {
    pub const LEN: usize = 80;
    pub const NUM_ARENAS: usize = 52;
    pub const NUM_ACTIVE_ARENAS: usize = 54;
}

/// `TraderHeader` (224 bytes), then the position map `{ len: u64, capacity: u64 }` and
/// `capacity` entries of `{ asset_id: u64, base_lot_position: i64, .. }` (40 bytes each).
pub mod trader_layout {
    pub const LEN: usize = 240;
    pub const AUTHORITY: usize = 56;
    pub const QUOTE_LOT_COLLATERAL: usize = 88;
    pub const FLAGS: usize = 96;
    pub const WITHDRAW_QUEUE_NODE: usize = 108;
    pub const MAX_POSITIONS: usize = 112;
    pub const TRADER_PREFERENCE_BITS: usize = 116;
    pub const PDA_INDEX: usize = 154;
    pub const SUBACCOUNT_INDEX: usize = 155;
    pub const POSITION_COUNT: usize = 224;
    pub const POSITION_CAPACITY: usize = 232;
    pub const POSITION_ENTRIES: usize = 240;
    pub const POSITION_ENTRY_LEN: usize = 40;
    pub const ENTRY_ASSET_ID: usize = 0;
    pub const ENTRY_BASE_LOT_POSITION: usize = 8;
    pub const ENTRY_VIRTUAL_QUOTE_LOT_POSITION: usize = 16;
}

/// Conditional-orders account: `ConditionalOrderHeader` (96 bytes), then `capacity` orders of 112
/// bytes (phoenix-rise-accounts 0.6.5 `conditional_orders.rs`).
pub mod conditional_orders_layout {
    pub const HEADER_LEN: usize = 96;
    pub const ORDER_LEN: usize = 112;
    pub const GREATER_TRIGGER: usize = 64;
    pub const LESS_TRIGGER: usize = 88;
    /// `ConditionalOrder::asset_id`, after the sequence number, order id and sizes.
    pub const ASSET_ID: usize = 56;
    pub const TRIGGER_FLAGS: usize = 17;
    /// Trigger flag bits: active, fires on a rise, buys.
    pub const FLAG_ACTIVE: u8 = 1;
    pub const FLAG_BID: u8 = 1 << 2;
}
