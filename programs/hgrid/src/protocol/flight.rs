//! Flight, Phoenix's builder proxy: the account group and the fee-override order path.
use anchor_lang::prelude::*;
use phoenix_cpi::{
    flight::{self, FlightAccounts},
    OrderPacket, PhoenixCpi, PhoenixMarket, FLIGHT_GLOBAL_STATE, FLIGHT_PROGRAM_ID,
    HAWKEYE_PROGRAM_ID,
};

use crate::{error::HgridError, state::ProtocolConfig};

/// Flight's accounts with the protocol's builder, and Hawkeye for the proxied Phoenix order.
#[derive(Accounts)]
pub struct FlightAccountsGroup<'info> {
    /// CHECK: Flight program
    #[account(address = FLIGHT_PROGRAM_ID @ HgridError::InvalidFlightAccount)]
    pub flight_program: UncheckedAccount<'info>,
    /// CHECK: Flight global state
    #[account(address = FLIGHT_GLOBAL_STATE @ HgridError::InvalidFlightAccount)]
    pub flight_global_state: UncheckedAccount<'info>,
    /// CHECK: checked against the config
    pub builder_authority: UncheckedAccount<'info>,
    /// CHECK: checked against the config
    #[account(mut)]
    pub builder_trader: UncheckedAccount<'info>,
    /// CHECK: checked against the config
    pub builder_state: UncheckedAccount<'info>,
    /// CHECK: Hawkeye, passed to Phoenix order instructions
    #[account(address = HAWKEYE_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub hawkeye_program: UncheckedAccount<'info>,
}

impl<'info> FlightAccountsGroup<'info> {
    pub fn checked(&self, config: &ProtocolConfig) -> Result<FlightAccounts<'info>> {
        checked_flight(
            config,
            self.flight_program.to_account_info(),
            self.flight_global_state.to_account_info(),
            self.builder_authority.to_account_info(),
            self.builder_trader.to_account_info(),
            self.builder_state.to_account_info(),
        )
    }
}

/// Flight's accounts, with the builder's checked against the config.
pub fn checked_flight<'info>(
    config: &ProtocolConfig,
    flight_program: AccountInfo<'info>,
    global_state: AccountInfo<'info>,
    builder_authority: AccountInfo<'info>,
    builder_trader: AccountInfo<'info>,
    builder_state: AccountInfo<'info>,
) -> Result<FlightAccounts<'info>> {
    config.validate_flight_builder(
        builder_authority.key(),
        builder_trader.key(),
        builder_state.key(),
    )?;

    Ok(FlightAccounts {
        flight_program,
        global_state,
        builder_authority,
        builder_trader,
        builder_state,
    })
}

/// Sends `packet` on the trader account of `cpi` through Flight with a fee override.
pub fn flight_order<'info>(
    cpi: &PhoenixCpi<'_, 'info>,
    market: &PhoenixMarket<'info>,
    flight_accounts: &FlightAccounts<'info>,
    hawkeye_program: &AccountInfo<'info>,
    packet: &OrderPacket,
    fee_bps: u64,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    let inner = cpi.place_order_ix(market, packet)?;
    let mut inner_infos = cpi.place_order_infos(market);
    inner_infos.push(hawkeye_program.clone());

    flight::proxy_with_fee_override(
        flight_accounts,
        &cpi.phoenix_program,
        &cpi.trader,
        inner,
        &inner_infos,
        fee_bps,
        signer_seeds,
    )
}
