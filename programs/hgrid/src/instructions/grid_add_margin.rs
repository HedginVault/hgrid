use anchor_lang::prelude::*;

use crate::{
    error::HgridError, events::MarginAdded, protocol::phoenix::*, user_seeds, utils::seeds::USER,
    validate, Grid, UserAccount,
};

/// Moves more collateral from the cross trader into the grid's child. Allowed in any status.
#[derive(Accounts)]
pub struct GridAddMargin<'info> {
    pub owner: Signer<'info>,
    #[account(seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    #[account(mut, has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's child trader
    #[account(mut, address = grid.child_trader @ HgridError::InvalidPhoenixAccount)]
    pub child_trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

impl<'info> GridAddMargin<'info> {
    pub fn handler(ctx: Context<'info, Self>, amount: u64) -> Result<()> {
        let GridAddMargin {
            owner,
            user_account,
            grid,
            cross_trader,
            child_trader,
            phoenix,
            market,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        user_account.validate_owner(owner.key())?;
        validate!(amount > 0, HgridError::InvalidGridParams)?;

        let global = phoenix.checked_global(tail)?;
        market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];

        phoenix
            .cpi(&user_account.to_account_info(), cross_trader, tail)
            .transfer_collateral(child_trader, &market.perp_asset_map, amount, signer_seeds)?;

        grid.add_margin(amount)?;

        emit!(MarginAdded {
            grid: grid.key(),
            amount
        });

        Ok(())
    }
}
