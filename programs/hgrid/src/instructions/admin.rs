use anchor_lang::prelude::*;

use crate::{
    constants::*,
    error::HgridError,
    events::{AdminTransferred, ConfigUpdated},
    state::ProtocolConfig,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitConfigArgs {
    pub admin: Pubkey,
    pub relayers: [Pubkey; MAX_RELAYERS],
    pub fee_bps: u16,
    pub flight_builder_authority: Pubkey,
    pub flight_builder_state: Pubkey,
    pub flight_builder_trader: Pubkey,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Default)]
pub struct UpdateConfigArgs {
    pub fee_bps: Option<u16>,
    pub relayers: Option<[Pubkey; MAX_RELAYERS]>,
    pub flight_builder_authority: Option<Pubkey>,
    pub flight_builder_state: Option<Pubkey>,
    pub flight_builder_trader: Option<Pubkey>,
    pub paused: Option<u8>,
}

#[derive(Accounts)]
pub struct InitializeConfig<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,
    #[account(
        init,
        payer = authority,
        space = 8 + ProtocolConfig::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump
    )]
    pub config: Account<'info, ProtocolConfig>,
    /// CHECK: this program's ProgramData, whose upgrade authority must sign
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = BPF_LOADER_UPGRADEABLE,
        owner = BPF_LOADER_UPGRADEABLE
    )]
    pub program_data: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

/// `UpgradeableLoaderState::ProgramData { slot, upgrade_authority_address }`, bincode.
fn upgrade_authority(program_data: &AccountInfo) -> Result<Option<Pubkey>> {
    let data = program_data.try_borrow_data()?;
    require!(
        data.len() >= 45 && data[..4] == 3u32.to_le_bytes(),
        HgridError::Unauthorized
    );
    Ok((data[12] == 1).then(|| Pubkey::new_from_array(data[13..45].try_into().unwrap())))
}

/// The builder state must be Flight's PDA for the builder authority.
fn check_builder_state(authority: &Pubkey, state: &Pubkey) -> Result<()> {
    require!(
        phoenix_cpi::flight_builder_state_address(authority) == *state,
        HgridError::InvalidFlightAccount
    );
    Ok(())
}

pub fn handle_initialize_config(ctx: Context<InitializeConfig>, args: InitConfigArgs) -> Result<()> {
    require!(
        upgrade_authority(&ctx.accounts.program_data)? == Some(ctx.accounts.authority.key()),
        HgridError::Unauthorized
    );
    require!(args.fee_bps <= MAX_FEE_BPS, HgridError::FeeTooHigh);
    check_builder_state(&args.flight_builder_authority, &args.flight_builder_state)?;

    let config = &mut ctx.accounts.config;
    config.set_inner(ProtocolConfig {
        admin: args.admin,
        pending_admin: Pubkey::default(),
        relayers: args.relayers,
        fee_bps: args.fee_bps,
        flight_builder_authority: args.flight_builder_authority,
        flight_builder_state: args.flight_builder_state,
        flight_builder_trader: args.flight_builder_trader,
        paused: 0,
        bump: ctx.bumps.config,
    });

    emit!(ConfigUpdated {
        fee_bps: args.fee_bps,
        paused: 0,
    });
    Ok(())
}

#[derive(Accounts)]
pub struct AdminOnly<'info> {
    pub admin: Signer<'info>,
    #[account(
        mut,
        seeds = [CONFIG_SEED],
        bump = config.bump,
        has_one = admin @ HgridError::Unauthorized
    )]
    pub config: Account<'info, ProtocolConfig>,
}

pub fn handle_update_config(ctx: Context<AdminOnly>, args: UpdateConfigArgs) -> Result<()> {
    let config = &mut ctx.accounts.config;
    if let Some(fee_bps) = args.fee_bps {
        require!(fee_bps <= MAX_FEE_BPS, HgridError::FeeTooHigh);
        config.fee_bps = fee_bps;
    }
    if let Some(relayers) = args.relayers {
        config.relayers = relayers;
    }
    if let Some(key) = args.flight_builder_authority {
        config.flight_builder_authority = key;
    }
    if let Some(key) = args.flight_builder_state {
        config.flight_builder_state = key;
    }
    if let Some(key) = args.flight_builder_trader {
        config.flight_builder_trader = key;
    }
    check_builder_state(&config.flight_builder_authority, &config.flight_builder_state)?;
    if let Some(paused) = args.paused {
        config.paused = paused;
    }

    emit!(ConfigUpdated {
        fee_bps: config.fee_bps,
        paused: config.paused,
    });
    Ok(())
}

pub fn handle_propose_admin(ctx: Context<AdminOnly>, new_admin: Pubkey) -> Result<()> {
    ctx.accounts.config.pending_admin = new_admin;
    Ok(())
}

#[derive(Accounts)]
pub struct AcceptAdmin<'info> {
    pub new_admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
}

pub fn handle_accept_admin(ctx: Context<AcceptAdmin>) -> Result<()> {
    let config = &mut ctx.accounts.config;
    require!(
        config.pending_admin != Pubkey::default(),
        HgridError::NoPendingAdmin
    );
    require_keys_eq!(
        config.pending_admin,
        ctx.accounts.new_admin.key(),
        HgridError::Unauthorized
    );
    config.admin = config.pending_admin;
    config.pending_admin = Pubkey::default();

    emit!(AdminTransferred {
        admin: config.admin
    });
    Ok(())
}
