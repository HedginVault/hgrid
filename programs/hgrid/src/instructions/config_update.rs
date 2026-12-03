use anchor_lang::prelude::*;

use crate::{constants::MAX_RELAYERS, events::ConfigUpdated, utils::seeds::CONFIG, ProtocolConfig};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Default)]
pub struct ConfigUpdateArgs {
    pub fee_bps: Option<u16>,
    pub relayers: Option<[Pubkey; MAX_RELAYERS]>,
    pub flight_builder_authority: Option<Pubkey>,
    pub flight_builder_state: Option<Pubkey>,
    pub flight_builder_trader: Option<Pubkey>,
    pub paused: Option<u8>,
}

#[derive(Accounts)]
pub struct ConfigUpdate<'info> {
    pub admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
}

impl<'info> ConfigUpdate<'info> {
    pub fn handler(ctx: Context<Self>, args: ConfigUpdateArgs) -> Result<()> {
        let ConfigUpdate { admin, config } = ctx.accounts;

        config.validate_admin(admin.key())?;

        if let Some(fee_bps) = args.fee_bps {
            ProtocolConfig::validate_fee_bps(fee_bps)?;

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

        ProtocolConfig::validate_builder_state(
            &config.flight_builder_authority,
            &config.flight_builder_state,
        )?;

        if let Some(paused) = args.paused {
            config.paused = paused;
        }

        emit!(ConfigUpdated {
            fee_bps: config.fee_bps,
            paused: config.paused,
        });

        Ok(())
    }
}
