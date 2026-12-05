use anchor_lang::prelude::*;
use phoenix_cpi::{PhoenixCancelId, PhoenixCancelMode};

use crate::{
    error::HgridError, protocol::phoenix::*, user_seeds, utils::seeds::CONFIG, Grid,
    ProtocolConfig, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub enum CancelArg {
    All,
    ById(Vec<PhoenixCancelId>),
}

/// Cancels some or all of the grid's resting orders, on a grid that isn't stopped.
#[derive(Accounts)]
pub struct GridCancelOrders<'info> {
    pub relayer: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    pub user_account: Account<'info, UserAccount>,
    #[account(has_one = user_account @ HgridError::InvalidPhoenixAccount)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
}

impl<'info> GridCancelOrders<'info> {
    pub fn handler(ctx: Context<'info, Self>, mode: CancelArg) -> Result<()> {
        let GridCancelOrders {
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
        grid.validate_not_stopped()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let mode = match mode {
            CancelArg::All => PhoenixCancelMode::All,
            CancelArg::ById(orders) => PhoenixCancelMode::ById { orders },
        };

        phoenix
            .cpi(&user_account.to_account_info(), trader, tail)
            .cancel_orders(&phoenix_market, &mode, signer_seeds)
    }
}
