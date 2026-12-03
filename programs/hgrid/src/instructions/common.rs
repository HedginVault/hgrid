//! Account groups and CPI helpers shared by the instructions.
use anchor_lang::{
    prelude::*,
    solana_program::{instruction::Instruction, program::invoke_signed},
};
use phoenix_cpi::{
    flight::{self, FlightAccounts},
    OrderPacket, PhoenixCpi, PhoenixGlobalConfig, PhoenixMarket, FLIGHT_GLOBAL_STATE,
    FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID, PHOENIX_GLOBAL_CONFIGURATION, PHOENIX_LOG_AUTHORITY,
    PHOENIX_PROGRAM_ID,
};

use crate::{
    constants::*,
    error::HgridError,
    state::{Grid, ProtocolConfig},
};

/// Signer seeds of a UserAccount PDA.
#[macro_export]
macro_rules! user_seeds {
    ($user:expr) => {
        &[&[
            $crate::constants::USER_SEED,
            $user.owner.as_ref(),
            &[$user.bump],
        ][..]][..]
    };
}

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
    pub fn checked(&self, global: &PhoenixGlobalConfig) -> Result<PhoenixMarket<'info>> {
        let market = PhoenixMarket {
            perp_asset_map: self.perp_asset_map.to_account_info(),
            orderbook: self.orderbook.to_account_info(),
            spline_collection: self.spline_collection.to_account_info(),
        };
        market.validate(global)?;
        Ok(market)
    }

    pub fn checked_for(
        &self,
        global: &PhoenixGlobalConfig,
        grid: &Grid,
    ) -> Result<PhoenixMarket<'info>> {
        require_keys_eq!(
            self.orderbook.key(),
            grid.orderbook,
            HgridError::InvalidPhoenixAccount
        );
        self.checked(global)
    }
}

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
    require!(
        builder_authority.key() == config.flight_builder_authority
            && builder_trader.key() == config.flight_builder_trader
            && builder_state.key() == config.flight_builder_state,
        HgridError::InvalidFlightAccount
    );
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

pub fn token_balance(token_account: &AccountInfo) -> Result<u64> {
    let data = token_account.try_borrow_data()?;
    require!(
        *token_account.owner == TOKEN_PROGRAM_ID && data.len() >= 72,
        HgridError::InvalidPhoenixAccount
    );
    Ok(u64::from_le_bytes(data[64..72].try_into().unwrap()))
}

pub fn token_transfer<'info>(
    token_program: &AccountInfo<'info>,
    from: &AccountInfo<'info>,
    to: &AccountInfo<'info>,
    authority: &AccountInfo<'info>,
    amount: u64,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    let mut data = vec![3];
    data.extend_from_slice(&amount.to_le_bytes());
    let instruction = Instruction {
        program_id: TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(from.key(), false),
            AccountMeta::new(to.key(), false),
            AccountMeta::new_readonly(authority.key(), true),
        ],
        data,
    };
    invoke_signed(
        &instruction,
        &[from.clone(), to.clone(), authority.clone(), token_program.clone()],
        signer_seeds,
    )?;
    Ok(())
}

pub fn token_close<'info>(
    token_program: &AccountInfo<'info>,
    account: &AccountInfo<'info>,
    destination: &AccountInfo<'info>,
    authority: &AccountInfo<'info>,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    let instruction = Instruction {
        program_id: TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(account.key(), false),
            AccountMeta::new(destination.key(), false),
            AccountMeta::new_readonly(authority.key(), true),
        ],
        data: vec![9],
    };
    invoke_signed(
        &instruction,
        &[
            account.clone(),
            destination.clone(),
            authority.clone(),
            token_program.clone(),
        ],
        signer_seeds,
    )?;
    Ok(())
}

pub fn ata_address(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[wallet.as_ref(), TOKEN_PROGRAM_ID.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN_PROGRAM_ID,
    )
    .0
}

/// Associated token program `CreateIdempotent`.
#[allow(clippy::too_many_arguments)]
pub fn create_ata<'info>(
    ata_program: &AccountInfo<'info>,
    payer: &AccountInfo<'info>,
    ata: &AccountInfo<'info>,
    wallet: &AccountInfo<'info>,
    mint: &AccountInfo<'info>,
    system_program: &AccountInfo<'info>,
    token_program: &AccountInfo<'info>,
) -> Result<()> {
    require_keys_eq!(
        ata.key(),
        ata_address(wallet.key, mint.key),
        HgridError::InvalidPhoenixAccount
    );
    let instruction = Instruction {
        program_id: ASSOCIATED_TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(payer.key(), true),
            AccountMeta::new(ata.key(), false),
            AccountMeta::new_readonly(wallet.key(), false),
            AccountMeta::new_readonly(mint.key(), false),
            AccountMeta::new_readonly(system_program.key(), false),
            AccountMeta::new_readonly(token_program.key(), false),
        ],
        data: vec![1],
    };
    invoke_signed(
        &instruction,
        &[
            payer.clone(),
            ata.clone(),
            wallet.clone(),
            mint.clone(),
            system_program.clone(),
            token_program.clone(),
            ata_program.clone(),
        ],
        &[],
    )?;
    Ok(())
}
