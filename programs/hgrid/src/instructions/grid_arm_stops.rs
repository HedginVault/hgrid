use anchor_lang::prelude::*;
use phoenix_cpi::{armed_conditional_order_side, trader_position, PhoenixSide};

use crate::{
    error::HgridError, events::StopsArmed, protocol::phoenix::*, user_seeds, utils::seeds::CONFIG,
    validate, Grid, ProtocolConfig, UserAccount,
};

/// Places the grid's stored stop prices once its trader holds a position on the grid's market. A stop already armed
/// on the closing side is left alone (`StopArmed`); one on the wrong side, after a Neutral grid's
/// position flipped sign, is cancelled and re-placed. The relayer pays the (refundable) growth of
/// the conditional-orders account, if any; it can't choose a price.
#[derive(Accounts)]
pub struct GridArmStops<'info> {
    #[account(mut)]
    pub relayer: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    pub user_account: Account<'info, UserAccount>,
    #[account(has_one = user_account @ HgridError::InvalidPhoenixAccount)]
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

impl<'info> GridArmStops<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let GridArmStops {
            relayer,
            config,
            user_account,
            grid,
            trader,
            conditional_orders,
            phoenix,
            market,
            system_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        config.validate_relayer(relayer.key())?;
        grid.validate_running()?;
        grid.validate_has_stops()?;

        let conditional = conditional_orders.to_account_info();
        let trader = trader.to_account_info();
        let position = trader_position(&trader, grid.asset_id)?;

        validate!(position != 0, HgridError::NoPosition)?;

        let closing_side = if position > 0 {
            PhoenixSide::Ask
        } else {
            PhoenixSide::Bid
        };
        let armed = armed_conditional_order_side(&conditional, grid.asset_id)?;

        validate!(
            !matches!(armed, Some((_, side)) if side == closing_side),
            HgridError::StopArmed
        )?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let cpi = phoenix.cpi(&user_account.to_account_info(), &trader, tail);

        if armed.is_some() {
            cancel_stop(
                &cpi,
                &market.orderbook,
                &conditional,
                grid.asset_id,
                signer_seeds,
            )?;
        }

        place_stop(
            &cpi,
            &phoenix_market,
            &relayer.to_account_info(),
            &conditional,
            &system_program.to_account_info(),
            grid.mode,
            grid.asset_id,
            grid.stop_loss_ticks,
            grid.take_profit_ticks,
            position,
            signer_seeds,
        )?;

        emit!(StopsArmed {
            grid: grid.key(),
            stop_loss_ticks: grid.stop_loss_ticks,
            take_profit_ticks: grid.take_profit_ticks,
        });

        Ok(())
    }
}
