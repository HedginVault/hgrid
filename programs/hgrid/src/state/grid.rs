use anchor_lang::prelude::*;

use crate::{constants::GRID_VERSION, error::HgridError, utils::grid_math, validate};

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
/// What the grid opens and which way its band leans, see accounts.md.
pub enum GridMode {
    Neutral,
    Long,
    Short,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
/// Running takes orders; Halted (by the relayer) and Stopped (by the owner) don't.
pub enum GridStatus {
    Running,
    Halted,
    Stopped,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
/// Why the relayer halted a grid.
pub enum HaltReason {
    None,
    StopFired,
    Liquidated,
    Other,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
/// Side of a grid order.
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

pub struct NewGridArgs {
    pub user_account: Pubkey,
    pub child_index: u8,
    pub child_trader: Pubkey,
    pub conditional_orders: Pubkey,
    pub orderbook: Pubkey,
    pub asset_id: u32,
    pub mode: GridMode,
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
    pub created_at: i64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Grid {
    /// The UserAccount whose child trades the grid.
    pub user_account: Pubkey,
    /// Phoenix subaccount index of the child, 1..=100.
    pub child_index: u8,
    /// The isolated child trader the grid trades on.
    pub child_trader: Pubkey,
    /// The child's conditional-orders account, which holds the grid's stop.
    pub conditional_orders: Pubkey,
    /// The Phoenix orderbook the grid trades.
    pub orderbook: Pubkey,
    /// Phoenix asset id of the orderbook.
    pub asset_id: u32,
    /// Neutral, Long or Short, fixed at creation.
    pub mode: GridMode,
    /// Running, Halted or Stopped.
    pub status: GridStatus,
    /// Price of level 0, in Phoenix ticks.
    pub lower_ticks: u64,
    /// Price step between levels, in Phoenix ticks.
    pub step_ticks: u64,
    /// Top level: levels run 0..=levels.
    pub levels: u16,
    /// Base lots of every grid order.
    pub size_lots: u64,
    /// Level the price sat at when the grid was created.
    pub start_level: u16,
    /// Largest long position the relayer's orders may reach, in base lots.
    pub max_long_lots: u64,
    /// Largest short position the relayer's orders may reach, in base lots.
    pub max_short_lots: u64,
    /// Builder fee charged through Flight on the grid's orders, denoted in basis points.
    pub fee_bps: u16,
    /// Margin moved from the cross trader into the child, in quote lots.
    pub margin_quote_lots: u64,
    /// Signed base lots the opening order filled; 0 for Neutral.
    pub open_base_lots: i64,
    /// Quote lots the opening order paid or received.
    pub open_quote_lots: u64,
    /// Stop-loss trigger in Phoenix ticks, 0 when unset.
    pub stop_loss_ticks: u64,
    /// Take-profit trigger in Phoenix ticks, 0 when unset.
    pub take_profit_ticks: u64,
    /// Set by `grid_halt`, None otherwise.
    pub halt_reason: HaltReason,
    /// Unix timestamp of `grid_create`.
    pub created_at: i64,
    /// PDA bump of `["grid", user_account, [child_index]]`.
    pub bump: u8,
    /// Layout version, see [GRID_VERSION].
    pub version: u8,
    /// Room for future fields.
    reserve: [u8; 64],
}

impl Grid {
    pub fn new(args: NewGridArgs) -> Self {
        Self {
            user_account: args.user_account,
            child_index: args.child_index,
            child_trader: args.child_trader,
            conditional_orders: args.conditional_orders,
            orderbook: args.orderbook,
            asset_id: args.asset_id,
            mode: args.mode,
            status: GridStatus::Running,
            lower_ticks: args.lower_ticks,
            step_ticks: args.step_ticks,
            levels: args.levels,
            size_lots: args.size_lots,
            start_level: args.start_level,
            max_long_lots: args.max_long_lots,
            max_short_lots: args.max_short_lots,
            fee_bps: args.fee_bps,
            margin_quote_lots: args.margin_quote_lots,
            open_base_lots: args.open_base_lots,
            open_quote_lots: args.open_quote_lots,
            stop_loss_ticks: args.stop_loss_ticks,
            take_profit_ticks: args.take_profit_ticks,
            halt_reason: HaltReason::None,
            created_at: args.created_at,
            bump: args.bump,
            version: GRID_VERSION,
            reserve: [0; 64],
        }
    }

    pub fn has_stops(&self) -> bool {
        self.stop_loss_ticks != 0 || self.take_profit_ticks != 0
    }

    pub fn validate_has_stops(&self) -> Result<()> {
        validate!(self.has_stops(), HgridError::NoStops)?;

        Ok(())
    }

    pub fn validate_running(&self) -> Result<()> {
        validate!(
            self.status == GridStatus::Running,
            HgridError::GridNotRunning
        )?;

        Ok(())
    }

    pub fn validate_stopped(&self) -> Result<()> {
        validate!(
            self.status == GridStatus::Stopped,
            HgridError::GridNotStopped
        )?;

        Ok(())
    }

    pub fn validate_not_stopped(&self) -> Result<()> {
        validate!(self.status != GridStatus::Stopped, HgridError::GridStopped)?;

        Ok(())
    }

    pub fn validate_orderbook(&self, orderbook: Pubkey) -> Result<()> {
        validate!(
            self.orderbook == orderbook,
            HgridError::InvalidPhoenixAccount
        )?;

        Ok(())
    }

    /// Stop prices this grid accepts, see [grid_math::validate_stops].
    pub fn validate_stop_prices(&self, stop_loss_ticks: u64, take_profit_ticks: u64) -> Result<()> {
        grid_math::validate_stops(
            self.mode,
            stop_loss_ticks,
            take_profit_ticks,
            self.lower_ticks,
            self.step_ticks,
            self.levels,
        )?;

        Ok(())
    }

    pub fn add_margin(&mut self, amount: u64) -> Result<()> {
        self.margin_quote_lots = self
            .margin_quote_lots
            .checked_add(amount)
            .ok_or(HgridError::MathOverflow)?;

        Ok(())
    }

    pub fn set_stops(&mut self, stop_loss_ticks: u64, take_profit_ticks: u64) {
        self.stop_loss_ticks = stop_loss_ticks;
        self.take_profit_ticks = take_profit_ticks;
    }

    pub fn stop(&mut self) {
        self.status = GridStatus::Stopped;
    }

    pub fn halt(&mut self, reason: HaltReason) {
        self.status = GridStatus::Halted;
        self.halt_reason = reason;
    }
}
