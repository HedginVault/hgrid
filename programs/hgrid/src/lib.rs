//! hgrid: grid trading on Phoenix, each grid on its own isolated child account or on the user's
//! cross account (one cross grid per market). A listed relayer places a grid's orders, at the
//! grid's prices and size only, and can close a grid at market; the owner alone moves funds and
//! can always exit. See docs/accounts.md and docs/lifecycle.md.
pub mod constants;
pub mod error;
pub mod events;
pub mod instructions;
pub mod protocol;
pub mod state;
pub mod utils;

use anchor_lang::prelude::*;

pub use instructions::*;
pub use state::*;
pub use utils::*;

declare_id!("HgrdMpm6AmB7PXhtdh8KJHhTBdn3M9iFqTvEsZkaWZmC");

#[program]
pub mod hgrid {
    use super::*;

    // Admin

    pub fn config_initialize(
        ctx: Context<ConfigInitialize>,
        args: ConfigInitializeArgs,
    ) -> Result<()> {
        ConfigInitialize::handler(ctx, args)
    }

    pub fn config_update(ctx: Context<ConfigUpdate>, args: ConfigUpdateArgs) -> Result<()> {
        ConfigUpdate::handler(ctx, args)
    }

    pub fn admin_propose(ctx: Context<AdminPropose>, new_admin: Pubkey) -> Result<()> {
        AdminPropose::handler(ctx, new_admin)
    }

    pub fn admin_accept(ctx: Context<AdminAccept>) -> Result<()> {
        AdminAccept::handler(ctx)
    }

    // User

    pub fn user_initialize<'info>(ctx: Context<'info, UserInitialize<'info>>) -> Result<()> {
        UserInitialize::handler(ctx)
    }

    pub fn user_deposit<'info>(ctx: Context<'info, UserDeposit<'info>>, amount: u64) -> Result<()> {
        UserDeposit::handler(ctx, amount)
    }

    pub fn user_withdraw<'info>(
        ctx: Context<'info, UserWithdraw<'info>>,
        amount: u64,
    ) -> Result<()> {
        UserWithdraw::handler(ctx, amount)
    }

    pub fn user_claim_withdrawal<'info>(
        ctx: Context<'info, UserClaimWithdrawal<'info>>,
    ) -> Result<()> {
        UserClaimWithdrawal::handler(ctx)
    }

    pub fn user_close<'info>(ctx: Context<'info, UserClose<'info>>) -> Result<()> {
        UserClose::handler(ctx)
    }

    // Grid owner

    pub fn grid_create<'info>(
        ctx: Context<'info, GridCreate<'info>>,
        args: GridCreateArgs,
    ) -> Result<()> {
        GridCreate::handler(ctx, args)
    }

    pub fn grid_add_margin<'info>(
        ctx: Context<'info, GridAddMargin<'info>>,
        amount: u64,
    ) -> Result<()> {
        GridAddMargin::handler(ctx, amount)
    }

    pub fn grid_set_stops<'info>(
        ctx: Context<'info, GridSetStops<'info>>,
        args: GridSetStopsArgs,
    ) -> Result<()> {
        GridSetStops::handler(ctx, args)
    }

    /// Never checks `paused`.
    pub fn grid_stop<'info>(ctx: Context<'info, GridStop<'info>>) -> Result<()> {
        GridStop::handler(ctx)
    }

    /// The Flight accounts are optional: without them the IOC goes straight to Phoenix.
    pub fn grid_close_position<'info>(
        ctx: Context<'info, GridClosePosition<'info>>,
        args: GridClosePositionArgs,
    ) -> Result<()> {
        GridClosePosition::handler(ctx, args)
    }

    pub fn grid_close<'info>(ctx: Context<'info, GridClose<'info>>) -> Result<()> {
        GridClose::handler(ctx)
    }

    // Relayer

    pub fn grid_place_orders<'info>(
        ctx: Context<'info, GridPlaceOrders<'info>>,
        orders: Vec<PlaceOrder>,
    ) -> Result<()> {
        GridPlaceOrders::handler(ctx, orders)
    }

    pub fn grid_cancel_orders<'info>(
        ctx: Context<'info, GridCancelOrders<'info>>,
        mode: CancelArg,
    ) -> Result<()> {
        GridCancelOrders::handler(ctx, mode)
    }

    pub fn grid_halt<'info>(
        ctx: Context<'info, GridHalt<'info>>,
        reason: HaltReason,
    ) -> Result<()> {
        GridHalt::handler(ctx, reason)
    }

    pub fn grid_arm_stops<'info>(ctx: Context<'info, GridArmStops<'info>>) -> Result<()> {
        GridArmStops::handler(ctx)
    }

    /// Any status; blocked by `pause::RELAYER_CLOSE`.
    pub fn grid_relayer_close<'info>(
        ctx: Context<'info, GridRelayerClose<'info>>,
        args: GridRelayerCloseArgs,
    ) -> Result<()> {
        GridRelayerClose::handler(ctx, args)
    }
}
