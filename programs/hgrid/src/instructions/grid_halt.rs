use anchor_lang::prelude::*;
use phoenix_cpi::PhoenixCancelMode;

use crate::{
    error::HgridError, events::GridHalted, protocol::phoenix::*, user_seeds, utils::seeds::CONFIG,
    Grid, HaltReason, ProtocolConfig, UserAccount,
};

/// Cancels a running grid's orders and marks it Halted with a reason. The stop stays armed.
#[derive(Accounts)]
pub struct GridHalt<'info> {
    pub relayer: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, has_one = user_account @ HgridError::InvalidPhoenixAccount)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

impl<'info> GridHalt<'info> {
    pub fn handler(ctx: Context<'info, Self>, reason: HaltReason) -> Result<()> {
        let GridHalt {
            relayer,
            config,
            user_account,
            grid,
            trader,
            phoenix,
            market,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        config.validate_relayer(relayer.key())?;
        grid.validate_running()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];

        phoenix
            .cpi(&user_account.to_account_info(), trader, tail)
            .cancel_orders(&phoenix_market, &PhoenixCancelMode::All, signer_seeds)?;

        grid.halt(reason);

        emit!(GridHalted {
            grid: grid.key(),
            reason
        });

        Ok(())
    }
}
