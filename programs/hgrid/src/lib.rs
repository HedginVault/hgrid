//! hgrid: grid trading on Phoenix through isolated child accounts. A listed relayer places a
//! grid's orders, at the grid's prices and size only; the owner alone moves funds and can always
//! exit. See docs/accounts.md and docs/lifecycle.md.
pub mod constants;
mod heap;
pub mod error;
pub mod events;
pub mod grid_math;
pub mod instructions;
pub mod state;

use anchor_lang::prelude::*;

pub use instructions::*;
pub use state::*;

declare_id!("CgwmnNvQEZcetBjkD283ZSZZLnKF1KbQAgkqMkf6VGNr");

#[program]
pub mod hgrid {
    use super::*;

    // admin

    pub fn initialize_config(ctx: Context<InitializeConfig>, args: InitConfigArgs) -> Result<()> {
        instructions::admin::handle_initialize_config(ctx, args)
    }

    pub fn update_config(ctx: Context<AdminOnly>, args: UpdateConfigArgs) -> Result<()> {
        instructions::admin::handle_update_config(ctx, args)
    }

    pub fn propose_admin(ctx: Context<AdminOnly>, new_admin: Pubkey) -> Result<()> {
        instructions::admin::handle_propose_admin(ctx, new_admin)
    }

    pub fn accept_admin(ctx: Context<AcceptAdmin>) -> Result<()> {
        instructions::admin::handle_accept_admin(ctx)
    }

    // owner: account and funds

    pub fn init_user(ctx: Context<InitUser>) -> Result<()> {
        instructions::funds::handle_init_user(ctx)
    }

    pub fn deposit<'info>(ctx: Context<'info, Funds<'info>>, amount: u64) -> Result<()> {
        instructions::funds::handle_deposit(ctx, amount)
    }

    pub fn withdraw<'info>(ctx: Context<'info, Funds<'info>>, amount: u64) -> Result<()> {
        instructions::funds::handle_withdraw(ctx, amount)
    }

    pub fn claim_withdrawal<'info>(ctx: Context<'info, Funds<'info>>) -> Result<()> {
        instructions::funds::handle_claim_withdrawal(ctx)
    }

    pub fn close_user(ctx: Context<CloseUser>) -> Result<()> {
        instructions::funds::handle_close_user(ctx)
    }

    // owner: grids

    pub fn create_grid<'info>(
        ctx: Context<'info, CreateGrid<'info>>,
        args: CreateGridArgs,
    ) -> Result<()> {
        instructions::create_grid::handle_create_grid(ctx, args)
    }

    pub fn add_margin<'info>(ctx: Context<'info, OwnerGrid<'info>>, amount: u64) -> Result<()> {
        instructions::owner_grid::handle_add_margin(ctx, amount)
    }

    pub fn set_stops<'info>(
        ctx: Context<'info, OwnerGrid<'info>>,
        stop_loss_ticks: u64,
        take_profit_ticks: u64,
    ) -> Result<()> {
        instructions::owner_grid::handle_set_stops(ctx, stop_loss_ticks, take_profit_ticks)
    }

    pub fn stop_grid<'info>(ctx: Context<'info, OwnerGrid<'info>>) -> Result<()> {
        instructions::owner_grid::handle_stop_grid(ctx)
    }

    pub fn close_position<'info>(
        ctx: Context<'info, ClosePosition<'info>>,
        lots: u64,
        worst_price_ticks: u64,
    ) -> Result<()> {
        instructions::owner_grid::handle_close_position(ctx, lots, worst_price_ticks)
    }

    pub fn close_grid<'info>(ctx: Context<'info, CloseGrid<'info>>) -> Result<()> {
        instructions::owner_grid::handle_close_grid(ctx)
    }

    // relayer

    pub fn place_orders<'info>(
        ctx: Context<'info, RelayerGrid<'info>>,
        orders: Vec<PlaceOrder>,
    ) -> Result<()> {
        instructions::relayer::handle_place_orders(ctx, orders)
    }

    pub fn cancel_orders<'info>(
        ctx: Context<'info, RelayerGrid<'info>>,
        mode: CancelArg,
    ) -> Result<()> {
        instructions::relayer::handle_cancel_orders(ctx, mode)
    }

    pub fn halt_grid<'info>(
        ctx: Context<'info, RelayerGrid<'info>>,
        reason: HaltReason,
    ) -> Result<()> {
        instructions::relayer::handle_halt_grid(ctx, reason)
    }

    pub fn arm_stops<'info>(ctx: Context<'info, RelayerGrid<'info>>) -> Result<()> {
        instructions::relayer::handle_arm_stops(ctx)
    }
}
