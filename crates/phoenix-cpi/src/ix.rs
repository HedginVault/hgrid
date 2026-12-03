//! Pure instruction builders: keys in, `Instruction` out. Account order and flags mirror
//! `phoenix-rise-ix` 0.6.5; `tests/phoenix/tests/encoding.rs` checks them against it.
use anchor_lang::{prelude::*, solana_program::instruction::Instruction};

use crate::{
    constants::*,
    orders::{instruction_data, OrderPacket, PhoenixCancelMode},
};

#[derive(AnchorSerialize)]
struct RegisterTraderArgs {
    max_positions: u32,
    trader_preference_bits: u32,
    trader_pda_index: u8,
    subaccount_index: u8,
}

fn phoenix(accounts: Vec<AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: PHOENIX_PROGRAM_ID,
        accounts,
        data,
    }
}

fn log_group() -> [AccountMeta; 2] {
    [
        AccountMeta::new_readonly(PHOENIX_PROGRAM_ID, false),
        AccountMeta::new_readonly(PHOENIX_LOG_AUTHORITY, false),
    ]
}

/// `[phoenix_program, log_authority, global_config (mut), trader (signer)]`
fn market_prefix(trader: &Pubkey) -> Vec<AccountMeta> {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new_readonly(*trader, true),
    ]);
    accounts
}

fn writable(keys: &[Pubkey]) -> impl Iterator<Item = AccountMeta> + '_ {
    keys.iter().map(|key| AccountMeta::new(*key, false))
}

/// `payer` funds the trader account; Phoenix only reads `trader` (no signature).
pub fn register_trader(
    payer: &Pubkey,
    trader: &Pubkey,
    trader_account: &Pubkey,
    subaccount_index: u8,
    max_positions: u32,
) -> Result<Instruction> {
    let data = instruction_data(
        ix_discriminator::REGISTER_TRADER,
        &RegisterTraderArgs {
            max_positions,
            trader_preference_bits: 0,
            trader_pda_index: TRADER_PDA_INDEX,
            subaccount_index,
        },
    )?;
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(*trader, false),
        AccountMeta::new(*trader_account, false),
        AccountMeta::new_readonly(anchor_lang::system_program::ID, false),
    ]);

    Ok(phoenix(accounts, data))
}

/// Copies the parent's capabilities onto an isolated child. `global_trader_index` is only the
/// GTI part of the tail.
pub fn sync_parent_to_child(
    trader: &Pubkey,
    parent_trader_account: &Pubkey,
    child_trader_account: &Pubkey,
    global_trader_index: &[Pubkey],
) -> Instruction {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new_readonly(*trader, true),
        AccountMeta::new_readonly(*parent_trader_account, false),
        AccountMeta::new(*child_trader_account, false),
    ]);
    accounts.extend(writable(global_trader_index));

    phoenix(accounts, ix_discriminator::SYNC_PARENT_TO_CHILD.to_vec())
}

/// Moves `amount` quote lots of collateral from `src` to `dst` (parent to child).
pub fn transfer_collateral(
    trader: &Pubkey,
    src_trader_account: &Pubkey,
    dst_trader_account: &Pubkey,
    perp_asset_map: &Pubkey,
    tail: &[Pubkey],
    amount: u64,
) -> Instruction {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new_readonly(*trader, true),
        AccountMeta::new(*src_trader_account, false),
        AccountMeta::new(*dst_trader_account, false),
        AccountMeta::new_readonly(*perp_asset_map, false),
    ]);
    accounts.extend(writable(tail));

    let mut data = ix_discriminator::TRANSFER_COLLATERAL.to_vec();
    data.extend_from_slice(&amount.to_le_bytes());

    phoenix(accounts, data)
}

/// Sweeps the child's whole collateral back to its parent.
pub fn transfer_collateral_child_to_parent(
    trader: &Pubkey,
    child_trader_account: &Pubkey,
    parent_trader_account: &Pubkey,
    perp_asset_map: &Pubkey,
    tail: &[Pubkey],
) -> Instruction {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new_readonly(*trader, true),
        AccountMeta::new(*child_trader_account, false),
        AccountMeta::new(*parent_trader_account, false),
        AccountMeta::new_readonly(*perp_asset_map, false),
    ]);
    accounts.extend(writable(tail));

    phoenix(
        accounts,
        ix_discriminator::TRANSFER_COLLATERAL_CHILD_TO_PARENT.to_vec(),
    )
}

pub fn create_conditional_orders_account(
    payer: &Pubkey,
    trader: &Pubkey,
    trader_account: &Pubkey,
    conditional_orders: &Pubkey,
    capacity: u8,
) -> Result<Instruction> {
    let data = instruction_data(
        ix_discriminator::CREATE_CONDITIONAL_ORDERS_ACCOUNT,
        &capacity,
    )?;
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(*trader, false),
        AccountMeta::new_readonly(*trader_account, false),
        AccountMeta::new(*conditional_orders, false),
        AccountMeta::new_readonly(anchor_lang::system_program::ID, false),
    ]);

    Ok(phoenix(accounts, data))
}

pub fn deposit_funds(
    trader: &Pubkey,
    trader_token_account: &Pubkey,
    trader_account: &Pubkey,
    global_vault: &Pubkey,
    token_program: &Pubkey,
    tail: &[Pubkey],
    amount: u64,
) -> Result<Instruction> {
    let mut accounts = market_prefix(trader);
    accounts.extend([
        AccountMeta::new(*trader_token_account, false),
        AccountMeta::new(*trader_account, false),
        AccountMeta::new(*global_vault, false),
        AccountMeta::new_readonly(*token_program, false),
    ]);
    accounts.extend(writable(tail));

    Ok(phoenix(
        accounts,
        instruction_data(ix_discriminator::DEPOSIT_FUNDS, &amount)?,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn withdraw_funds(
    trader: &Pubkey,
    trader_account: &Pubkey,
    perp_asset_map: &Pubkey,
    global_vault: &Pubkey,
    trader_token_account: &Pubkey,
    token_program: &Pubkey,
    tail: &[Pubkey],
    withdraw_queue: &Pubkey,
    amount: u64,
) -> Result<Instruction> {
    let mut accounts = market_prefix(trader);
    accounts.extend([
        AccountMeta::new(*trader_account, false),
        AccountMeta::new(*perp_asset_map, false),
        AccountMeta::new(*global_vault, false),
        AccountMeta::new(*trader_token_account, false),
        AccountMeta::new_readonly(*token_program, false),
    ]);
    accounts.extend(writable(tail));
    accounts.push(AccountMeta::new(*withdraw_queue, false));

    Ok(phoenix(
        accounts,
        instruction_data(ix_discriminator::WITHDRAW_FUNDS, &amount)?,
    ))
}

/// Keys of one market action (order or cancel) on one trader account.
#[derive(Clone, Copy, Debug)]
pub struct MarketKeys<'a> {
    pub trader: &'a Pubkey,
    pub trader_account: &'a Pubkey,
    pub perp_asset_map: &'a Pubkey,
    pub tail: &'a [Pubkey],
    pub orderbook: &'a Pubkey,
    pub spline_collection: &'a Pubkey,
}

pub fn market_action(keys: &MarketKeys, data: Vec<u8>) -> Instruction {
    let mut accounts = market_prefix(keys.trader);
    accounts.extend([
        AccountMeta::new(*keys.trader_account, false),
        AccountMeta::new(*keys.perp_asset_map, false),
    ]);
    accounts.extend(writable(keys.tail));
    accounts.extend([
        AccountMeta::new(*keys.orderbook, false),
        AccountMeta::new(*keys.spline_collection, false),
    ]);

    phoenix(accounts, data)
}

pub fn place_order(keys: &MarketKeys, packet: &OrderPacket) -> Result<Instruction> {
    Ok(market_action(keys, packet.instruction_data()?))
}

pub fn cancel_orders(keys: &MarketKeys, mode: &PhoenixCancelMode) -> Result<Instruction> {
    Ok(market_action(keys, mode.instruction_data()?))
}

/// `payer` funds the account's growth when it is full, `trader` signs for the position.
pub fn place_position_conditional_order(
    keys: &MarketKeys,
    payer: &Pubkey,
    conditional_orders: &Pubkey,
    data: Vec<u8>,
) -> Instruction {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new(*payer, true),
        AccountMeta::new(*keys.trader_account, false),
        AccountMeta::new(*keys.perp_asset_map, false),
    ]);
    accounts.extend(writable(keys.tail));
    accounts.extend([
        AccountMeta::new(*keys.orderbook, false),
        AccountMeta::new(*keys.spline_collection, false),
        AccountMeta::new_readonly(*keys.trader, true),
        AccountMeta::new(*conditional_orders, false),
        AccountMeta::new_readonly(anchor_lang::system_program::ID, false),
    ]);

    phoenix(accounts, data)
}

pub fn cancel_conditional_order(
    trader: &Pubkey,
    trader_account: &Pubkey,
    orderbook: &Pubkey,
    conditional_orders: &Pubkey,
    data: Vec<u8>,
) -> Instruction {
    let mut accounts = log_group().to_vec();
    accounts.extend([
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
        AccountMeta::new(*trader_account, false),
        AccountMeta::new_readonly(*trader, true),
        AccountMeta::new(*orderbook, false),
        AccountMeta::new(*conditional_orders, false),
    ]);

    phoenix(accounts, data)
}

/// Flight `proxy_instruction` (no override) or `proxy_instruction_with_fee_override`.
///
/// Accounts: `[global_state, phoenix_program, builder_authority, builder_trader (mut),
/// builder_state, trader_wallet] + inner.accounts`. The trader wallet is listed read-only; its
/// signature travels on its entry in the inner accounts.
pub fn flight_proxy(
    builder_authority: &Pubkey,
    builder_trader_account: &Pubkey,
    builder_state: &Pubkey,
    trader_wallet: &Pubkey,
    inner: &Instruction,
    fee_bps_override: Option<u64>,
) -> Instruction {
    let mut accounts = Vec::with_capacity(6 + inner.accounts.len());
    accounts.extend([
        AccountMeta::new_readonly(FLIGHT_GLOBAL_STATE, false),
        AccountMeta::new_readonly(PHOENIX_PROGRAM_ID, false),
        AccountMeta::new_readonly(*builder_authority, false),
        AccountMeta::new(*builder_trader_account, false),
        AccountMeta::new_readonly(*builder_state, false),
        AccountMeta::new_readonly(*trader_wallet, false),
    ]);
    accounts.extend(inner.accounts.iter().cloned());

    let data = match fee_bps_override {
        Some(fee_bps) => {
            let mut data = Vec::with_capacity(17 + inner.data.len());
            data.extend_from_slice(&ix_discriminator::FLIGHT_PROXY_INSTRUCTION_WITH_FEE_OVERRIDE);
            data.push(1);
            data.extend_from_slice(&fee_bps.to_le_bytes());
            data.extend_from_slice(&inner.data);
            data
        }
        None => {
            let mut data = ix_discriminator::FLIGHT_PROXY_INSTRUCTION.to_vec();
            data.extend_from_slice(&inner.data);
            data
        }
    };

    Instruction {
        program_id: FLIGHT_PROGRAM_ID,
        accounts,
        data,
    }
}

/// Hawkeye `view_margin` of `trader_account`.
pub fn hawkeye_view_margin(
    tail: &[Pubkey],
    perp_asset_map: &Pubkey,
    trader_account: &Pubkey,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new_readonly(PHOENIX_PROGRAM_ID, false),
        AccountMeta::new_readonly(PHOENIX_GLOBAL_CONFIGURATION, false),
    ];
    accounts.extend(
        tail.iter()
            .map(|key| AccountMeta::new_readonly(*key, false)),
    );
    accounts.extend([
        AccountMeta::new_readonly(*perp_asset_map, false),
        AccountMeta::new_readonly(*trader_account, false),
    ]);

    Instruction {
        program_id: HAWKEYE_PROGRAM_ID,
        accounts,
        data: ix_discriminator::HAWKEYE_VIEW_MARGIN.to_vec(),
    }
}

/// Ember wraps USDC 1:1 into the Phoenix canonical token (`deposit`) and back (`withdraw`).
#[derive(Clone, Copy, Debug)]
pub struct EmberKeys<'a> {
    pub trader: &'a Pubkey,
    pub canonical_mint: &'a Pubkey,
    pub trader_usdc_account: &'a Pubkey,
    pub trader_canonical_account: &'a Pubkey,
    pub token_program: &'a Pubkey,
}

pub fn ember(keys: &EmberKeys, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: EMBER_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new_readonly(*keys.trader, true),
            AccountMeta::new_readonly(EMBER_STATE, false),
            AccountMeta::new_readonly(USDC_MINT, false),
            AccountMeta::new(*keys.canonical_mint, false),
            AccountMeta::new(*keys.trader_usdc_account, false),
            AccountMeta::new(*keys.trader_canonical_account, false),
            AccountMeta::new(EMBER_VAULT, false),
            AccountMeta::new_readonly(*keys.token_program, false),
        ],
        data,
    }
}

pub fn ember_deposit(keys: &EmberKeys, amount: u64) -> Result<Instruction> {
    Ok(ember(
        keys,
        instruction_data(ix_discriminator::EMBER_DEPOSIT, &amount)?,
    ))
}

/// `None` unwraps the whole canonical balance.
pub fn ember_withdraw(keys: &EmberKeys, amount: Option<u64>) -> Result<Instruction> {
    Ok(ember(
        keys,
        instruction_data(ix_discriminator::EMBER_WITHDRAW, &amount)?,
    ))
}
