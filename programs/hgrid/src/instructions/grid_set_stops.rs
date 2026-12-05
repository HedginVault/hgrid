use anchor_lang::prelude::*;
use phoenix_cpi::trader_position_entry;

use crate::{
    error::HgridError, events::StopsSet, protocol::phoenix::*, user_seeds, utils::seeds::USER,
    Grid, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct GridSetStopsArgs {
    /// 0 clears the stop-loss.
    pub stop_loss_ticks: u64,
    /// 0 clears the take-profit.
    pub take_profit_ticks: u64,
}

/// Stores new stop prices on a running grid; re-places the stop only if the trader holds a
/// position on the grid's market.
#[derive(Accounts)]
pub struct GridSetStops<'info> {
    /// Pays the conditional-orders account's growth, if any.
    #[account(mut)]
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
    pub system_program: Program<'info, System>,
}

impl<'info> GridSetStops<'info> {
    pub fn handler(ctx: Context<'info, Self>, args: GridSetStopsArgs) -> Result<()> {
        let GridSetStops {
            owner,
            user_account,
            grid,
            trader,
            conditional_orders,
            phoenix,
            market,
            system_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        user_account.validate_owner(owner.key())?;
        grid.validate_running()?;
        grid.validate_stop_prices(args.stop_loss_ticks, args.take_profit_ticks)?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let trader = trader.to_account_info();
        let conditional = conditional_orders.to_account_info();
        let cpi = phoenix.cpi(&user_account.to_account_info(), &trader, tail);

        cancel_stop(
            &cpi,
            &market.orderbook,
            &conditional,
            grid.asset_id,
            signer_seeds,
        )?;

        let position = trader_position_entry(&trader, grid.asset_id)?.base_lots;
        let armed = place_stop(
            &cpi,
            &phoenix_market,
            &owner.to_account_info(),
            &conditional,
            &system_program.to_account_info(),
            grid.mode,
            grid.asset_id,
            args.stop_loss_ticks,
            args.take_profit_ticks,
            position,
            signer_seeds,
        )?;

        grid.set_stops(args.stop_loss_ticks, args.take_profit_ticks);

        emit!(StopsSet {
            grid: grid.key(),
            stop_loss_ticks: args.stop_loss_ticks,
            take_profit_ticks: args.take_profit_ticks,
            armed
        });

        Ok(())
    }
}
