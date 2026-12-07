use anchor_lang::prelude::*;

use super::exit_steps::close_grid_flat;
use crate::{
    error::HgridError, events::GridClosed, protocol::phoenix::*, user_seeds, utils::seeds::USER,
    Grid, UserAccount,
};

/// Cancels the grid's orders and requires its market flat. Isolated: sweeps the child back to the
/// cross trader and frees it; the sweep is silently skipped while the child has orders or a
/// position (S3), so the child must end with nothing. Cross: nothing to sweep, the collateral is
/// already on the cross trader.
#[derive(Accounts)]
pub struct GridClose<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(mut, seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, close = owner, has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

impl<'info> GridClose<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let GridClose {
            owner,
            user_account,
            grid,
            cross_trader,
            trader,
            phoenix,
            market,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        user_account.validate_owner(owner.key())?;
        grid.validate_stopped()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let owner_key = user_account.owner;
        let user_bump = user_account.bump;
        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(owner_key, user_bump)];
        let cpi = phoenix.cpi(&user_account.to_account_info(), trader, tail);

        let swept = close_grid_flat(
            &cpi,
            &phoenix_market,
            cross_trader,
            grid,
            user_account,
            signer_seeds,
        )?;

        emit!(GridClosed {
            grid: grid.key(),
            child_index: grid.child_index,
            swept_quote_lots: swept
        });

        Ok(())
    }
}
