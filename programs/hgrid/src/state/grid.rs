use anchor_lang::prelude::*;

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMode {
    Neutral,
    Long,
    Short,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridStatus {
    Running,
    Halted,
    Stopped,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HaltReason {
    None,
    StopFired,
    Liquidated,
    Other,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Bid,
    Ask,
}

impl From<Side> for phoenix_cpi::PhoenixSide {
    fn from(side: Side) -> Self {
        match side {
            Side::Bid => Self::Bid,
            Side::Ask => Self::Ask,
        }
    }
}

#[account]
#[derive(InitSpace)]
pub struct Grid {
    pub user_account: Pubkey,
    pub child_index: u8,
    pub child_trader: Pubkey,
    pub conditional_orders: Pubkey,
    pub orderbook: Pubkey,
    pub asset_id: u32,
    pub mode: GridMode,
    pub status: GridStatus,
    pub lower_ticks: u64,
    pub step_ticks: u64,
    pub levels: u16,
    pub size_lots: u64,
    pub start_level: u16,
    pub max_long_lots: u64,
    pub max_short_lots: u64,
    pub fee_bps: u16,
    pub margin_quote_lots: u64,
    pub open_base_lots: i64,
    pub open_quote_lots: u64,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
    pub halt_reason: HaltReason,
    pub created_at: i64,
    pub bump: u8,
}

impl Grid {
    pub fn has_stops(&self) -> bool {
        self.stop_loss_ticks != 0 || self.take_profit_ticks != 0
    }
}
