//! Phoenix account groups and the CPI wrappers hgrid builds on `phoenix_cpi`.
use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order, PhoenixConditionalOrderCancel, PhoenixCpi, PhoenixGlobalConfig,
    PhoenixMarket, PHOENIX_GLOBAL_CONFIGURATION, PHOENIX_LOG_AUTHORITY, PHOENIX_PROGRAM_ID,
};

use crate::{
    error::HgridError,
    state::{Grid, GridMode},
    utils::grid_math,
};

/// The Phoenix program accounts every trader instruction carries.
#[derive(Accounts)]
pub struct PhoenixAccounts<'info> {
    /// CHECK: Phoenix program
    #[account(address = PHOENIX_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub phoenix_program: UncheckedAccount<'info>,
    /// CHECK: Phoenix log authority
    #[account(address = PHOENIX_LOG_AUTHORITY @ HgridError::InvalidPhoenixAccount)]
    pub log_authority: UncheckedAccount<'info>,
    /// CHECK: Phoenix global configuration
    #[account(mut, address = PHOENIX_GLOBAL_CONFIGURATION @ HgridError::InvalidPhoenixAccount)]
    pub global_config: UncheckedAccount<'info>,
}

impl<'info> PhoenixAccounts<'info> {
    pub fn global(&self) -> Result<PhoenixGlobalConfig> {
        PhoenixGlobalConfig::load(&self.global_config.to_account_info())
    }

    /// Loads the global configuration and checks the trader tail against it.
    pub fn checked_global(&self, tail: &[AccountInfo<'info>]) -> Result<PhoenixGlobalConfig> {
        let global = self.global()?;
        global.validate_trader_tail(tail)?;

        Ok(global)
    }

    /// Phoenix calls signed by `trader` (the UserAccount PDA) on `trader_account`.
    pub fn cpi<'a>(
        &self,
        trader: &AccountInfo<'info>,
        trader_account: &AccountInfo<'info>,
        tail: &'a [AccountInfo<'info>],
    ) -> PhoenixCpi<'a, 'info> {
        PhoenixCpi {
            phoenix_program: self.phoenix_program.to_account_info(),
            log_authority: self.log_authority.to_account_info(),
            global_config: self.global_config.to_account_info(),
            trader: trader.clone(),
            trader_account: trader_account.clone(),
            tail,
        }
    }
}

/// The accounts Phoenix needs to act on one market.
#[derive(Accounts)]
pub struct MarketAccounts<'info> {
    /// CHECK: checked against the Phoenix global configuration
    #[account(mut)]
    pub perp_asset_map: UncheckedAccount<'info>,
    /// CHECK: checked against the grid (or read for its asset id at creation)
    #[account(mut)]
    pub orderbook: UncheckedAccount<'info>,
    /// CHECK: derived from the orderbook
    #[account(mut)]
    pub spline_collection: UncheckedAccount<'info>,
}

impl<'info> MarketAccounts<'info> {
    /// The market, checked against the Phoenix global configuration.
    pub fn checked(&self, global: &PhoenixGlobalConfig) -> Result<PhoenixMarket<'info>> {
        let market = PhoenixMarket {
            perp_asset_map: self.perp_asset_map.to_account_info(),
            orderbook: self.orderbook.to_account_info(),
            spline_collection: self.spline_collection.to_account_info(),
        };
        market.validate(global)?;

        Ok(market)
    }

    /// The grid's market: [Self::checked] with the orderbook the grid trades.
    pub fn checked_for(
        &self,
        global: &PhoenixGlobalConfig,
        grid: &Grid,
    ) -> Result<PhoenixMarket<'info>> {
        grid.validate_orderbook(self.orderbook.key())?;

        self.checked(global)
    }
}

/// Places the stored stop prices as a `Percent(100)` conditional order when `position` isn't
/// flat and a price is set. Returns whether one was placed.
#[allow(clippy::too_many_arguments)]
pub fn place_stop<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    market: &PhoenixMarket<'info>,
    payer: &AccountInfo<'info>,
    conditional_orders: &AccountInfo<'info>,
    system_program: &AccountInfo<'info>,
    mode: GridMode,
    asset_id: u32,
    stop_loss: u64,
    take_profit: u64,
    position: i64,
    signer_seeds: &[&[&[u8]]],
) -> Result<bool> {
    let Some(order) = grid_math::stop_order(mode, asset_id, stop_loss, take_profit, position)?
    else {
        return Ok(false);
    };

    cpi.place_position_conditional_order(
        market,
        payer,
        conditional_orders,
        system_program,
        &order,
        signer_seeds,
    )?;

    Ok(true)
}

/// Cancels the stop armed on `asset_id`, if any (a cross trader's account holds other markets'
/// stops too). Returns whether one was cancelled.
pub fn cancel_stop<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    orderbook: &AccountInfo<'info>,
    conditional_orders: &AccountInfo<'info>,
    asset_id: u32,
    signer_seeds: &[&[&[u8]]],
) -> Result<bool> {
    let Some(index) = armed_conditional_order(conditional_orders, Some(asset_id))? else {
        return Ok(false);
    };

    cpi.cancel_conditional_order(
        orderbook,
        conditional_orders,
        &PhoenixConditionalOrderCancel {
            conditional_order_index: index,
            greater: true,
            less: true,
        },
        signer_seeds,
    )?;

    Ok(true)
}
