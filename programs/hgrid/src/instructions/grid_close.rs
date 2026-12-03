use anchor_lang::prelude::*;
use phoenix_cpi::{trader_position_entry, PhoenixCancelMode, Trader};

use crate::{
    error::HgridError, events::GridClosed, protocol::phoenix::*, user_seeds, utils::seeds::USER,
    validate, Grid, UserAccount,
};

/// Cancels, sweeps the child back to the cross trader and frees it. The sweep is silently
/// skipped while the child has orders or a position (S3), so the child must end with nothing.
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
    /// CHECK: the grid's child trader
    #[account(mut, address = grid.child_trader @ HgridError::InvalidPhoenixAccount)]
    pub child_trader: UncheckedAccount<'info>,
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
            child_trader,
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
        let child = child_trader.to_account_info();
        let cpi = phoenix.cpi(&user_account.to_account_info(), &child, tail);

        // cancel_all also settles pending maker fills into the position (S7)
        cpi.cancel_orders(&phoenix_market, &PhoenixCancelMode::All, signer_seeds)?;

        validate!(
            trader_position_entry(&child, grid.asset_id)?.base_lots == 0,
            HgridError::PositionNotFlat
        )?;

        let swept = Trader::load(&child)?.quote_lot_collateral.max(0) as u64;
        cpi.transfer_collateral_child_to_parent(
            cross_trader,
            &market.perp_asset_map,
            signer_seeds,
        )?;

        validate!(
            Trader::load(&child)?.quote_lot_collateral == 0,
            HgridError::ChildNotEmpty
        )?;

        user_account.close_grid(grid.child_index);

        emit!(GridClosed {
            grid: grid.key(),
            child_index: grid.child_index,
            swept_quote_lots: swept
        });

        Ok(())
    }
}
