use anchor_lang::prelude::*;
use phoenix_cpi::PhoenixCancelMode;

use crate::{
    error::HgridError, events::GridStopped, protocol::phoenix::*, user_seeds, utils::seeds::USER,
    Grid, UserAccount,
};

/// Cancels the grid's orders and its stop and marks it Stopped. Never checks `paused`.
#[derive(Accounts)]
pub struct GridStop<'info> {
    pub owner: Signer<'info>,
    #[account(seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    /// CHECK: the trader's conditional-orders account
    #[account(mut, address = grid.conditional_orders @ HgridError::InvalidPhoenixAccount)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

impl<'info> GridStop<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let GridStop {
            owner,
            user_account,
            grid,
            trader,
            conditional_orders,
            phoenix,
            market,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        user_account.validate_owner(owner.key())?;
        grid.validate_not_stopped()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let cpi = phoenix.cpi(&user_account.to_account_info(), trader, tail);

        cpi.cancel_orders(&phoenix_market, &PhoenixCancelMode::All, signer_seeds)?;
        cancel_stop(
            &cpi,
            &market.orderbook,
            conditional_orders,
            grid.asset_id,
            signer_seeds,
        )?;

        grid.stop();

        emit!(GridStopped { grid: grid.key() });

        Ok(())
    }
}
