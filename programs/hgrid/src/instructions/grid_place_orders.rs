use anchor_lang::prelude::*;
use phoenix_cpi::{trader_position, OrderPacket};

use crate::{
    constants::{pause, MAX_ORDERS_PER_CALL},
    error::HgridError,
    events::OrdersPlaced,
    protocol::{flight::*, phoenix::*},
    user_seeds,
    utils::{grid_math, seeds::CONFIG},
    validate, Grid, ProtocolConfig, Side, UserAccount,
};

/// One grid order: the level sets the price, the grid sets the size.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct PlaceOrder {
    pub level: u16,
    pub side: Side,
}

/// Limit orders on the grid's levels at its size, through Flight at the grid's fee. The band is
/// checked on the position read after each order's CPI, which settles earlier maker fills (S7).
#[derive(Accounts)]
pub struct GridPlaceOrders<'info> {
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
    pub flight: FlightAccountsGroup<'info>,
}

impl<'info> GridPlaceOrders<'info> {
    pub fn handler(ctx: Context<'info, Self>, orders: Vec<PlaceOrder>) -> Result<()> {
        let GridPlaceOrders {
            relayer,
            config,
            user_account,
            grid,
            trader,
            phoenix,
            market,
            flight,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        config.validate_relayer(relayer.key())?;
        validate!(
            !orders.is_empty() && orders.len() <= MAX_ORDERS_PER_CALL,
            HgridError::InvalidGridParams
        )?;
        config.validate_not_paused(pause::PLACE)?;
        grid.validate_running()?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked_for(&global, grid)?;
        let flight_accounts = flight.checked(config)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let trader = trader.to_account_info();
        let cpi = phoenix.cpi(&user_account.to_account_info(), &trader, tail);

        for order in &orders {
            let price = grid_math::level_price(
                grid.lower_ticks,
                grid.step_ticks,
                grid.levels,
                order.level,
            )?;
            let packet = OrderPacket::limit(
                order.side.into(),
                price,
                grid.size_lots,
                order.level as u128,
            );

            flight_order(
                &cpi,
                &phoenix_market,
                &flight_accounts,
                &flight.hawkeye_program,
                &packet,
                grid.fee_bps as u64,
                signer_seeds,
            )?;

            let position = trader_position(&trader, grid.asset_id)?;

            validate!(
                grid_math::band_allows(
                    position,
                    order.side,
                    grid.size_lots,
                    grid.max_long_lots,
                    grid.max_short_lots
                ),
                HgridError::PositionBandExceeded
            )?;
        }

        emit!(OrdersPlaced {
            grid: grid.key(),
            levels: orders.iter().map(|order| order.level).collect(),
        });

        Ok(())
    }
}
