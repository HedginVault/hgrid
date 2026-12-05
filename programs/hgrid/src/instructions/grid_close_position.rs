use anchor_lang::prelude::*;
use phoenix_cpi::{
    trader_position_entry, OrderPacket, PhoenixSide, FLIGHT_GLOBAL_STATE, FLIGHT_PROGRAM_ID,
    HAWKEYE_PROGRAM_ID,
};

use crate::{
    error::HgridError,
    events::PositionClosed,
    protocol::{flight::*, phoenix::*},
    user_seeds,
    utils::seeds::{CONFIG, USER},
    validate, Grid, ProtocolConfig, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct GridClosePositionArgs {
    /// Base lots to close, at most the position (the order is reduce-only).
    pub lots: u64,
    pub worst_price_ticks: u64,
}

/// The owner's reduce-only IOC on a stopped grid. The Flight accounts are optional so the owner
/// can always exit: with them the IOC goes through Flight at the grid's fee; without them it goes
/// straight to Phoenix with no builder fee (a misconfigured or deregistered builder, or a Flight
/// fee cap below the grid's fee, can't trap a position).
#[derive(Accounts)]
pub struct GridClosePosition<'info> {
    pub owner: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    #[account(has_one = user_account @ HgridError::Unauthorized)]
    pub grid: Account<'info, Grid>,
    /// CHECK: the grid's trader (its child, or the cross trader)
    #[account(mut, address = grid.trader @ HgridError::InvalidPhoenixAccount)]
    pub trader: UncheckedAccount<'info>,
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

impl<'info> GridClosePosition<'info> {
    pub fn handler(ctx: Context<'info, Self>, args: GridClosePositionArgs) -> Result<()> {
        let GridClosePosition {
            owner,
            config,
            user_account,
            grid,
            trader,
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

        user_account.validate_owner(owner.key())?;
        grid.validate_stopped()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;

        // all six Flight accounts or none
        let flight = match (
            flight_program,
            flight_global_state,
            builder_authority,
            builder_trader,
            builder_state,
            hawkeye_program,
        ) {
            (None, None, None, None, None, None) => None,
            (
                Some(program),
                Some(global_state),
                Some(authority),
                Some(trader),
                Some(state),
                Some(hawkeye),
            ) => Some((
                checked_flight(
                    config,
                    program.to_account_info(),
                    global_state.to_account_info(),
                    authority.to_account_info(),
                    trader.to_account_info(),
                    state.to_account_info(),
                )?,
                hawkeye.to_account_info(),
            )),
            _ => return err!(HgridError::InvalidFlightAccount),
        };

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let trader = trader.to_account_info();

        let before = trader_position_entry(&trader, grid.asset_id)?;

        validate!(before.base_lots != 0, HgridError::NoPosition)?;

        let side = if before.base_lots > 0 {
            PhoenixSide::Ask
        } else {
            PhoenixSide::Bid
        };
        let packet = OrderPacket::ioc(side, args.worst_price_ticks, args.lots, 0, true);
        let cpi = phoenix.cpi(&user_account.to_account_info(), &trader, tail);

        match &flight {
            Some((flight_accounts, hawkeye)) => flight_order(
                &cpi,
                &phoenix_market,
                flight_accounts,
                hawkeye,
                &packet,
                grid.fee_bps as u64,
                signer_seeds,
            )?,
            None => {
                cpi.place_order(&phoenix_market, &packet, signer_seeds)?;
            }
        }

        let after = trader_position_entry(&trader, grid.asset_id)?;

        emit!(PositionClosed {
            grid: grid.key(),
            base_lots: before.base_lots - after.base_lots,
            quote_lots: before.virtual_quote_lots - after.virtual_quote_lots,
        });

        Ok(())
    }
}
