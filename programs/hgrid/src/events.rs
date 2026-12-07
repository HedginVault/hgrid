use anchor_lang::prelude::*;

use crate::state::{GridMode, HaltReason, MarginMode, RelayerCloseReason};

#[event]
pub struct ConfigUpdated {
    pub fee_bps: u16,
    pub paused: u8,
}

#[event]
pub struct AdminTransferred {
    pub admin: Pubkey,
}

#[event]
pub struct UserInitialized {
    pub owner: Pubkey,
}

#[event]
pub struct Deposited {
    pub owner: Pubkey,
    pub amount: u64,
}

#[event]
pub struct Withdrawn {
    pub owner: Pubkey,
    pub amount: u64,
    pub queued: bool,
}

#[event]
pub struct WithdrawalClaimed {
    pub owner: Pubkey,
    pub amount: u64,
}

#[event]
pub struct GridCreated {
    pub user: Pubkey,
    pub grid: Pubkey,
    pub margin_mode: MarginMode,
    /// 0 for a cross grid.
    pub child_index: u8,
    pub orderbook: Pubkey,
    pub mode: GridMode,
    pub levels: u16,
    pub size_lots: u64,
    pub fee_bps: u16,
    pub open_base_lots: i64,
    pub open_quote_lots: u64,
    pub stops_armed: bool,
}

#[event]
pub struct OrdersPlaced {
    pub grid: Pubkey,
    pub levels: Vec<u16>,
}

#[event]
pub struct GridHalted {
    pub grid: Pubkey,
    pub reason: HaltReason,
}

#[event]
pub struct StopsArmed {
    pub grid: Pubkey,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
}

#[event]
pub struct MarginAdded {
    pub grid: Pubkey,
    pub amount: u64,
}

#[event]
pub struct StopsSet {
    pub grid: Pubkey,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
    pub armed: bool,
}

#[event]
pub struct GridStopped {
    pub grid: Pubkey,
}

#[event]
pub struct PositionClosed {
    pub grid: Pubkey,
    pub base_lots: i64,
    pub quote_lots: i64,
}

#[event]
pub struct GridClosed {
    pub grid: Pubkey,
    pub child_index: u8,
    pub swept_quote_lots: u64,
}

#[event]
pub struct GridRelayerClosed {
    pub grid: Pubkey,
    pub reason: RelayerCloseReason,
    /// Base lots the closing IOC sold (positive) or bought (negative); 0 when already flat.
    pub base_lots: i64,
    pub quote_lots: i64,
    pub swept_quote_lots: u64,
}
