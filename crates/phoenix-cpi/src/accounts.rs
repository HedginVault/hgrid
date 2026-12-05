//! Readers for the Phoenix accounts hgrid checks, and the PDAs it derives.
use anchor_lang::prelude::*;

use crate::{constants::*, error::PhoenixCpiError, validate, PhoenixSide};

/// PDA `["trader", authority, [pda_index, subaccount_index]]` under Phoenix.
pub fn trader_address(authority: &Pubkey, subaccount_index: u8) -> Pubkey {
    Pubkey::find_program_address(
        &[
            b"trader",
            authority.as_ref(),
            &[TRADER_PDA_INDEX, subaccount_index],
        ],
        &PHOENIX_PROGRAM_ID,
    )
    .0
}

/// PDA `["spline", orderbook]` under Phoenix.
pub fn spline_collection_address(orderbook: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"spline", orderbook.as_ref()], &PHOENIX_PROGRAM_ID).0
}

/// PDA `["conditional_orders", trader_account]` under Phoenix.
pub fn conditional_orders_address(trader_account: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"conditional_orders", trader_account.as_ref()],
        &PHOENIX_PROGRAM_ID,
    )
    .0
}

/// PDA `[PHOENIX_PROGRAM_ID, authority, "builder_state"]` under Flight.
pub fn flight_builder_state_address(builder_authority: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            PHOENIX_PROGRAM_ID.as_ref(),
            builder_authority.as_ref(),
            b"builder_state",
        ],
        &FLIGHT_PROGRAM_ID,
    )
    .0
}

pub(crate) fn read_pubkey(data: &[u8], offset: usize) -> Pubkey {
    Pubkey::new_from_array(data[offset..offset + 32].try_into().unwrap())
}

pub(crate) fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(data[offset..offset + 2].try_into().unwrap())
}

pub(crate) fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

pub(crate) fn read_u64(data: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap())
}

pub(crate) fn read_i64(data: &[u8], offset: usize) -> i64 {
    i64::from_le_bytes(data[offset..offset + 8].try_into().unwrap())
}

fn validate_account_data(data: &[u8], discriminator: [u8; 8], min_len: usize) -> Result<()> {
    validate!(
        data.len() >= min_len && data[..8] == discriminator,
        PhoenixCpiError::InvalidPhoenixAccount
    )
}

pub fn validate_owner(account: &AccountInfo) -> Result<()> {
    validate!(
        *account.owner == PHOENIX_PROGRAM_ID,
        PhoenixCpiError::InvalidPhoenixAccount
    )
}

/// Exchange-wide accounts named by the Phoenix global configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoenixGlobalConfig {
    pub canonical_mint: Pubkey,
    pub global_vault: Pubkey,
    pub perp_asset_map: Pubkey,
    pub global_trader_index: Pubkey,
    pub active_trader_buffer: Pubkey,
    pub withdraw_queue: Pubkey,
}

impl PhoenixGlobalConfig {
    pub fn load(account: &AccountInfo) -> Result<Self> {
        validate_owner(account)?;
        Self::parse(&account.try_borrow_data()?)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        use global_config_layout::*;

        validate_account_data(data, account_discriminator::GLOBAL_CONFIGURATION, LEN)?;

        Ok(Self {
            canonical_mint: read_pubkey(data, CANONICAL_MINT),
            global_vault: read_pubkey(data, GLOBAL_VAULT),
            perp_asset_map: read_pubkey(data, PERP_ASSET_MAP),
            global_trader_index: read_pubkey(data, GLOBAL_TRADER_INDEX),
            active_trader_buffer: read_pubkey(data, ACTIVE_TRADER_BUFFER),
            withdraw_queue: read_pubkey(data, WITHDRAW_QUEUE),
        })
    }

    pub fn validate_account(expected: Pubkey, key: Pubkey) -> Result<()> {
        validate!(expected == key, PhoenixCpiError::InvalidPhoenixAccount)
    }

    /// Checks the dynamic tail every trading and collateral instruction takes:
    /// `[GTI header, GTI arenas.., ATB header, ATB arenas..]`, where each header's active arena
    /// count includes the header itself. Returns the number of global trader index accounts.
    pub fn validate_trader_tail(&self, tail: &[AccountInfo]) -> Result<usize> {
        let global_trader_index_count = arena_count(
            tail.first(),
            self.global_trader_index,
            account_discriminator::GLOBAL_TRADER_INDEX,
        )?;
        let active_trader_buffer_count = arena_count(
            tail.get(global_trader_index_count),
            self.active_trader_buffer,
            account_discriminator::ACTIVE_TRADER_BUFFER,
        )?;

        validate!(
            tail.len() == global_trader_index_count + active_trader_buffer_count,
            PhoenixCpiError::InvalidPhoenixRemainingAccounts
        )?;

        Ok(global_trader_index_count)
    }
}

fn arena_count(
    header: Option<&AccountInfo>,
    expected_key: Pubkey,
    discriminator: [u8; 8],
) -> Result<usize> {
    let header = header.ok_or(PhoenixCpiError::InvalidPhoenixRemainingAccounts)?;

    validate!(
        header.key() == expected_key,
        PhoenixCpiError::InvalidPhoenixRemainingAccounts
    )?;
    validate_owner(header)?;

    parse_arena_count(&header.try_borrow_data()?, discriminator)
}

/// Number of global trader index accounts at the start of a tail, read from its header.
pub fn global_trader_index_len(tail: &[AccountInfo]) -> Result<usize> {
    let header = tail
        .first()
        .ok_or(PhoenixCpiError::InvalidPhoenixRemainingAccounts)?;
    let count = parse_arena_count(
        &header.try_borrow_data()?,
        account_discriminator::GLOBAL_TRADER_INDEX,
    )?;
    validate!(
        count <= tail.len(),
        PhoenixCpiError::InvalidPhoenixRemainingAccounts
    )?;

    Ok(count)
}

pub fn parse_arena_count(data: &[u8], discriminator: [u8; 8]) -> Result<usize> {
    validate_account_data(data, discriminator, multi_arena_layout::LEN)?;

    // the SDK resolves `min(num_arenas, num_active_arenas)` accounts, the header first
    let num_arenas = read_u16(data, multi_arena_layout::NUM_ARENAS)
        .min(read_u16(data, multi_arena_layout::NUM_ACTIVE_ARENAS)) as usize;
    validate!(
        num_arenas > 0,
        PhoenixCpiError::InvalidPhoenixRemainingAccounts
    )?;

    Ok(num_arenas)
}

/// Header fields of a Phoenix trader account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trader {
    pub authority: Pubkey,
    pub quote_lot_collateral: i64,
    pub flags: u32,
    pub withdraw_queue_node: u32,
    pub max_positions: u32,
    pub trader_preference_bits: u32,
    pub trader_pda_index: u8,
    pub trader_subaccount_index: u8,
    pub position_count: u64,
}

impl Trader {
    pub fn load(account: &AccountInfo) -> Result<Self> {
        validate_owner(account)?;
        Self::parse(&account.try_borrow_data()?)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        use trader_layout::*;

        validate_account_data(data, account_discriminator::TRADER, LEN)?;

        Ok(Self {
            authority: read_pubkey(data, AUTHORITY),
            quote_lot_collateral: read_i64(data, QUOTE_LOT_COLLATERAL),
            flags: read_u32(data, FLAGS),
            withdraw_queue_node: read_u32(data, WITHDRAW_QUEUE_NODE),
            max_positions: read_u32(data, MAX_POSITIONS),
            trader_preference_bits: read_u32(data, TRADER_PREFERENCE_BITS),
            trader_pda_index: data[PDA_INDEX],
            trader_subaccount_index: data[SUBACCOUNT_INDEX],
            position_count: read_u64(data, POSITION_COUNT),
        })
    }

    pub fn validate_authority(&self, authority: Pubkey, subaccount_index: u8) -> Result<()> {
        validate!(
            self.authority == authority
                && self.trader_pda_index == TRADER_PDA_INDEX
                && self.trader_subaccount_index == subaccount_index,
            PhoenixCpiError::InvalidPhoenixTrader
        )
    }

    pub fn is_ready(&self) -> Result<()> {
        validate!(
            self.flags & TRADER_READY_FLAGS == TRADER_READY_FLAGS,
            PhoenixCpiError::PhoenixTraderNotReady
        )
    }

    pub fn is_empty(&self) -> Result<()> {
        validate!(
            self.quote_lot_collateral == 0
                && self.position_count == 0
                && self.withdraw_queue_node == 0,
            PhoenixCpiError::PhoenixTraderNotEmpty
        )
    }
}

/// The trader's position on `asset_id`, in signed base lots (0 when it holds none), read from
/// the trader account's position map: `len` at 224, then 40-byte entries from 240 whose first
/// `len` slots are the active ones (`{ asset_id: u64, base_lot_position: i64, .. }`).
pub fn trader_position(trader_account: &AccountInfo, asset_id: u32) -> Result<i64> {
    validate_owner(trader_account)?;
    let data = trader_account.try_borrow_data()?;
    parse_trader_position(&data, asset_id)
}

pub fn parse_trader_position(data: &[u8], asset_id: u32) -> Result<i64> {
    Ok(parse_trader_position_entry(data, asset_id)?.base_lots)
}

/// A position entry: signed base lots and the signed virtual quote lots (the position's cost,
/// before fees; negative for a long).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PositionEntry {
    pub base_lots: i64,
    pub virtual_quote_lots: i64,
}

pub fn trader_position_entry(trader_account: &AccountInfo, asset_id: u32) -> Result<PositionEntry> {
    validate_owner(trader_account)?;
    let data = trader_account.try_borrow_data()?;
    parse_trader_position_entry(&data, asset_id)
}

pub fn parse_trader_position_entry(data: &[u8], asset_id: u32) -> Result<PositionEntry> {
    use trader_layout::*;

    validate_account_data(data, account_discriminator::TRADER, LEN)?;
    let len = read_u64(data, POSITION_COUNT) as usize;
    validate!(
        data.len() >= POSITION_ENTRIES + len.saturating_mul(POSITION_ENTRY_LEN),
        PhoenixCpiError::InvalidPhoenixAccount
    )?;

    Ok((0..len)
        .map(|i| POSITION_ENTRIES + i * POSITION_ENTRY_LEN)
        .find(|entry| read_u64(data, entry + ENTRY_ASSET_ID) == asset_id as u64)
        .map(|entry| PositionEntry {
            base_lots: read_i64(data, entry + ENTRY_BASE_LOT_POSITION),
            virtual_quote_lots: read_i64(data, entry + ENTRY_VIRTUAL_QUOTE_LOT_POSITION),
        })
        .unwrap_or_default())
}

/// Index of the first conditional order with an armed trigger, on `asset_id` when given or on any
/// market when `None`. The account is a 96-byte header followed by 112-byte orders; slot 0 is
/// reserved. Each order carries its asset id (u32 at 56) and two 24-byte trigger orders (at 64 and
/// 88) whose flag byte (at +17) has bit 0 set while armed. A cross trader's account holds the stops
/// of every market it trades, so its callers pass the market.
pub fn armed_conditional_order(
    conditional_orders: &AccountInfo,
    asset_id: Option<u32>,
) -> Result<Option<u8>> {
    validate_owner(conditional_orders)?;
    let data = conditional_orders.try_borrow_data()?;
    Ok(parse_armed_conditional_order(&data, asset_id))
}

pub fn parse_armed_conditional_order(data: &[u8], asset_id: Option<u32>) -> Option<u8> {
    use conditional_orders_layout::*;

    let slots = data.len().saturating_sub(HEADER_LEN) / ORDER_LEN;
    (1..slots.min(u8::MAX as usize)).find_map(|index| {
        let order = HEADER_LEN + index * ORDER_LEN;
        let on_market = asset_id.is_none_or(|id| read_u32(data, order + ASSET_ID) == id);
        let armed = [GREATER_TRIGGER, LESS_TRIGGER]
            .iter()
            .any(|trigger| data[order + trigger + TRIGGER_FLAGS] & 1 != 0);
        (on_market && armed).then_some(index as u8)
    })
}

/// The first armed conditional order on `asset_id` as `(index, trade side)`; the side is that of
/// its first active trigger (a `Percent(100)` stop's triggers share one side).
pub fn armed_conditional_order_side(
    conditional_orders: &AccountInfo,
    asset_id: u32,
) -> Result<Option<(u8, PhoenixSide)>> {
    validate_owner(conditional_orders)?;
    let data = conditional_orders.try_borrow_data()?;
    Ok(parse_armed_conditional_order_side(&data, asset_id))
}

pub fn parse_armed_conditional_order_side(data: &[u8], asset_id: u32) -> Option<(u8, PhoenixSide)> {
    use conditional_orders_layout::*;

    let index = parse_armed_conditional_order(data, Some(asset_id))?;
    let order = HEADER_LEN + index as usize * ORDER_LEN;
    [GREATER_TRIGGER, LESS_TRIGGER].iter().find_map(|trigger| {
        let flags = data[order + trigger + TRIGGER_FLAGS];
        (flags & FLAG_ACTIVE != 0).then(|| {
            let side = if flags & FLAG_BID != 0 {
                PhoenixSide::Bid
            } else {
                PhoenixSide::Ask
            };
            (index, side)
        })
    })
}

/// Whether Phoenix marks the market of `orderbook` isolated-only (no cross-margin positions).
pub fn market_is_isolated_only(perp_asset_map: &AccountInfo, orderbook: &Pubkey) -> Result<bool> {
    validate_owner(perp_asset_map)?;
    let data = perp_asset_map.try_borrow_data()?;
    parse_market_is_isolated_only(&data, orderbook)
}

/// Scans the perp asset map's used, non-tombstoned slots for the entry whose market account is
/// `orderbook` and reads its `RiskParams::isolated_only` (phoenix-rise-accounts 0.6.5 layout).
pub fn parse_market_is_isolated_only(data: &[u8], orderbook: &Pubkey) -> Result<bool> {
    use perp_asset_map_layout::*;

    validate_account_data(data, account_discriminator::PERP_ASSET_MAP, HEADER_LEN)?;
    let slots = read_u32(data, SLOTS_USED) as usize;
    validate!(
        data.len() >= HEADER_LEN + slots.saturating_mul(ENTRY_LEN),
        PhoenixCpiError::InvalidPhoenixAccount
    )?;

    let entry = (0..slots)
        .map(|i| HEADER_LEN + i * ENTRY_LEN)
        .find(|entry| {
            data[entry + IS_TOMBSTONED] == 0
                && read_pubkey(data, entry + MARKET_ACCOUNT) == *orderbook
        })
        .ok_or(PhoenixCpiError::InvalidPhoenixAccount)?;

    Ok(data[entry + ISOLATED_ONLY] != 0)
}

/// Phoenix asset id of the market whose orderbook this is.
pub fn orderbook_asset_id(orderbook: &AccountInfo) -> Result<u32> {
    validate_owner(orderbook)?;
    let data = orderbook.try_borrow_data()?;
    parse_orderbook_asset_id(&data)
}

pub fn parse_orderbook_asset_id(data: &[u8]) -> Result<u32> {
    validate_account_data(
        data,
        account_discriminator::ORDERBOOK,
        orderbook_layout::ASSET_ID + 4,
    )?;
    Ok(read_u32(data, orderbook_layout::ASSET_ID))
}

/// The accounts Phoenix needs to act on one market.
pub struct PhoenixMarket<'info> {
    pub perp_asset_map: AccountInfo<'info>,
    pub orderbook: AccountInfo<'info>,
    pub spline_collection: AccountInfo<'info>,
}

impl<'info> PhoenixMarket<'info> {
    pub fn validate(&self, global_config: &PhoenixGlobalConfig) -> Result<()> {
        PhoenixGlobalConfig::validate_account(
            global_config.perp_asset_map,
            self.perp_asset_map.key(),
        )?;
        validate!(
            self.spline_collection.key() == spline_collection_address(self.orderbook.key),
            PhoenixCpiError::InvalidPhoenixAccount
        )
    }
}
