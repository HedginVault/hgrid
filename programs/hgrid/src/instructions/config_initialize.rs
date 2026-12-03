use anchor_lang::prelude::*;

use crate::{
    constants::{BPF_LOADER_UPGRADEABLE, MAX_RELAYERS},
    error::HgridError,
    events::ConfigUpdated,
    utils::seeds::CONFIG,
    validate, NewConfigArgs, ProtocolConfig,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct ConfigInitializeArgs {
    pub admin: Pubkey,
    pub relayers: [Pubkey; MAX_RELAYERS],
    pub fee_bps: u16,
    pub flight_builder_authority: Pubkey,
    pub flight_builder_state: Pubkey,
    pub flight_builder_trader: Pubkey,
}

/// Creates the ProtocolConfig. Only the program's upgrade authority can.
#[derive(Accounts)]
pub struct ConfigInitialize<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,
    #[account(
        init,
        payer = authority,
        space = 8 + ProtocolConfig::INIT_SPACE,
        seeds = [CONFIG],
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

impl<'info> ConfigInitialize<'info> {
    pub fn handler(ctx: Context<Self>, args: ConfigInitializeArgs) -> Result<()> {
        let ConfigInitialize {
            authority,
            config,
            program_data,
            ..
        } = ctx.accounts;

        validate!(
            upgrade_authority(program_data)? == Some(authority.key()),
            HgridError::Unauthorized
        )?;
        ProtocolConfig::validate_fee_bps(args.fee_bps)?;
        ProtocolConfig::validate_builder_state(
            &args.flight_builder_authority,
            &args.flight_builder_state,
        )?;

        config.set_inner(ProtocolConfig::new(NewConfigArgs {
            admin: args.admin,
            relayers: args.relayers,
            fee_bps: args.fee_bps,
            flight_builder_authority: args.flight_builder_authority,
            flight_builder_state: args.flight_builder_state,
            flight_builder_trader: args.flight_builder_trader,
            bump: ctx.bumps.config,
        }));

        emit!(ConfigUpdated {
            fee_bps: args.fee_bps,
            paused: 0,
        });

        Ok(())
    }
}

/// `UpgradeableLoaderState::ProgramData { slot, upgrade_authority_address }`, bincode.
fn upgrade_authority(program_data: &AccountInfo) -> Result<Option<Pubkey>> {
    let data = program_data.try_borrow_data()?;
    validate!(
        data.len() >= 45 && data[..4] == 3u32.to_le_bytes(),
        HgridError::Unauthorized
    )?;

    Ok((data[12] == 1).then(|| Pubkey::new_from_array(data[13..45].try_into().unwrap())))
}
