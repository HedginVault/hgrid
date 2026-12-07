use anchor_lang::prelude::*;
use phoenix_cpi::{trader_position, FLIGHT_GLOBAL_STATE, FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID};

use super::exit_steps::{
    cancel_orders_and_stop, close_grid_flat, close_position_ioc, flight_from_optional,
};
use crate::{
    constants::pause, error::HgridError, events::GridRelayerClosed, protocol::phoenix::*,
    user_seeds, utils::seeds::CONFIG, Grid, ProtocolConfig, RelayerCloseReason, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct GridRelayerCloseArgs {
    /// Worst price of the closing IOC, in Phoenix ticks.
    pub worst_price_ticks: u64,
    pub reason: RelayerCloseReason,
}

/// The relayer closes a grid in any status: cancels its orders and stop, closes the whole
/// position with a reduce-only IOC (sized from the position read here, after the cancel settled
/// pending fills), then requires the market flat, sweeps an isolated child and closes the grid
/// with its rent to the owner. An IOC that doesn't fill completely within `worst_price_ticks`
/// reverts it all. The Flight accounts are optional, as in `grid_close_position`.
#[derive(Accounts)]
pub struct GridRelayerClose<'info> {
    pub relayer: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(mut)]
    pub user_account: Account<'info, UserAccount>,
    /// CHECK: the grid's owner, who gets its rent
    #[account(mut, address = user_account.owner @ HgridError::Unauthorized)]
    pub owner: UncheckedAccount<'info>,
    #[account(mut, close = owner, has_one = user_account @ HgridError::InvalidPhoenixAccount)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
    /// CHECK: the trader's conditional-orders account
    #[account(mut, address = grid.conditional_orders @ HgridError::InvalidPhoenixAccount)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    /// CHECK: Flight program
    #[account(address = FLIGHT_PROGRAM_ID @ HgridError::InvalidFlightAccount)]
    pub flight_program: Option<UncheckedAccount<'info>>,
    /// CHECK: Flight global state
    #[account(address = FLIGHT_GLOBAL_STATE @ HgridError::InvalidFlightAccount)]
    pub flight_global_state: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    pub builder_authority: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    #[account(mut)]
    pub builder_trader: Option<UncheckedAccount<'info>>,
    /// CHECK: checked against the config
    pub builder_state: Option<UncheckedAccount<'info>>,
    /// CHECK: Hawkeye, passed to the proxied Phoenix order
    #[account(address = HAWKEYE_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub hawkeye_program: Option<UncheckedAccount<'info>>,
}

impl<'info> GridRelayerClose<'info> {
    pub fn handler(ctx: Context<'info, Self>, args: GridRelayerCloseArgs) -> Result<()> {
        let GridRelayerClose {
            relayer,
            config,
            user_account,
            owner: _,
            grid,
            cross_trader,
            trader,
            conditional_orders,
            phoenix,
            market,
            flight_program,
            flight_global_state,
            builder_authority,
            builder_trader,
            builder_state,
            hawkeye_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        config.validate_relayer(relayer.key())?;
        config.validate_not_paused(pause::RELAYER_CLOSE)?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        let flight = flight_from_optional(
            config,
            flight_program.as_ref(),
            flight_global_state.as_ref(),
            builder_authority.as_ref(),
            builder_trader.as_ref(),
            builder_state.as_ref(),
            hawkeye_program.as_ref(),
        )?;

        let owner_key = user_account.owner;
        let user_bump = user_account.bump;
        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(owner_key, user_bump)];
        let cpi = phoenix.cpi(&user_account.to_account_info(), trader, tail);

        cancel_orders_and_stop(
            &cpi,
            &phoenix_market,
            conditional_orders,
            grid.asset_id,
            signer_seeds,
        )?;

        let position = trader_position(trader, grid.asset_id)?;
        let (base_lots, quote_lots) = if position != 0 {
            close_position_ioc(
                &cpi,
                &phoenix_market,
                flight,
                grid.asset_id,
                position.unsigned_abs(),
                args.worst_price_ticks,
                grid.fee_bps,
                signer_seeds,
            )?
        } else {
            (0, 0)
        };

        // close_grid_flat's own cancel_all is deliberate: it settles the IOC's fills before the
        // flat check
        let swept = close_grid_flat(
            &cpi,
            &phoenix_market,
            cross_trader,
            grid,
            user_account,
            signer_seeds,
        )?;

        emit!(GridRelayerClosed {
            grid: grid.key(),
            reason: args.reason,
            base_lots,
            quote_lots,
            swept_quote_lots: swept,
        });

        Ok(())
    }
}
