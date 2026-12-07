use anchor_lang::prelude::*;

use crate::{
    constants::{CONFIG_VERSION, MAX_FEE_BPS, MAX_RELAYERS},
    error::HgridError,
    validate,
};

pub struct NewConfigArgs {
    pub admin: Pubkey,
    pub relayers: [Pubkey; MAX_RELAYERS],
    pub fee_bps: u16,
    pub flight_builder_authority: Pubkey,
    pub flight_builder_state: Pubkey,
    pub flight_builder_trader: Pubkey,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct ProtocolConfig {
    /// Authority allowed to update the config and propose a new admin.
    pub admin: Pubkey,
    /// Admin proposed through `admin_propose`, becomes admin once it signs `admin_accept`.
    /// Default pubkey when none.
    pub pending_admin: Pubkey,
    /// Wallets allowed to place, cancel and halt grids' orders, arm their stops and close grids.
    /// Default pubkey is an empty slot.
    pub relayers: [Pubkey; MAX_RELAYERS],
    /// Builder fee a new grid charges through Flight, denoted in basis points. Copied into the
    /// grid at creation, at most [MAX_FEE_BPS].
    pub fee_bps: u16,
    /// Authority of the protocol's Flight builder.
    pub flight_builder_authority: Pubkey,
    /// Flight's builder state PDA of [Self::flight_builder_authority].
    pub flight_builder_state: Pubkey,
    /// The builder's Phoenix trader account that collects the fee.
    pub flight_builder_trader: Pubkey,
    /// Bitmask of paused actions, see [crate::constants::pause]. Owner exits are never paused.
    pub paused: u8,
    /// PDA bump of `["config"]`.
    pub bump: u8,
    /// Layout version, see [CONFIG_VERSION].
    pub version: u8,
    /// Room for future fields.
    reserve: [u8; 64],
}

impl ProtocolConfig {
    pub fn new(args: NewConfigArgs) -> Self {
        Self {
            admin: args.admin,
            pending_admin: Pubkey::default(),
            relayers: args.relayers,
            fee_bps: args.fee_bps,
            flight_builder_authority: args.flight_builder_authority,
            flight_builder_state: args.flight_builder_state,
            flight_builder_trader: args.flight_builder_trader,
            paused: 0,
            bump: args.bump,
            version: CONFIG_VERSION,
            reserve: [0; 64],
        }
    }

    pub fn validate_admin(&self, admin: Pubkey) -> Result<()> {
        validate!(self.admin == admin, HgridError::Unauthorized)?;

        Ok(())
    }

    /// A default key is an empty slot and never matches.
    pub fn is_relayer(&self, key: &Pubkey) -> bool {
        *key != Pubkey::default() && self.relayers.contains(key)
    }

    pub fn validate_relayer(&self, relayer: Pubkey) -> Result<()> {
        validate!(self.is_relayer(&relayer), HgridError::NotRelayer)?;

        Ok(())
    }

    pub fn is_paused(&self, flag: u8) -> bool {
        self.paused & flag != 0
    }

    /// Fails when `flag` (a [crate::constants::pause] bit) is paused.
    pub fn validate_not_paused(&self, flag: u8) -> Result<()> {
        validate!(!self.is_paused(flag), HgridError::Paused)?;

        Ok(())
    }

    pub fn validate_fee_bps(fee_bps: u16) -> Result<()> {
        validate!(fee_bps <= MAX_FEE_BPS, HgridError::FeeTooHigh)?;

        Ok(())
    }

    /// The builder state must be Flight's PDA for the builder authority.
    pub fn validate_builder_state(authority: &Pubkey, state: &Pubkey) -> Result<()> {
        validate!(
            phoenix_cpi::flight_builder_state_address(authority) == *state,
            HgridError::InvalidFlightAccount
        )?;

        Ok(())
    }

    /// The Flight builder accounts passed to an instruction must be the configured ones.
    pub fn validate_flight_builder(
        &self,
        authority: Pubkey,
        trader: Pubkey,
        state: Pubkey,
    ) -> Result<()> {
        validate!(
            authority == self.flight_builder_authority
                && trader == self.flight_builder_trader
                && state == self.flight_builder_state,
            HgridError::InvalidFlightAccount
        )?;

        Ok(())
    }

    pub fn propose_admin(&mut self, new_admin: Pubkey) {
        self.pending_admin = new_admin;
    }

    pub fn accept_admin(&mut self, signer: Pubkey) -> Result<()> {
        validate!(
            self.pending_admin != Pubkey::default(),
            HgridError::NoPendingAdmin
        )?;
        validate!(self.pending_admin == signer, HgridError::Unauthorized)?;

        self.admin = signer;
        self.pending_admin = Pubkey::default();

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_relayer_ignores_empty_slots() {
        let relayer = Pubkey::new_unique();
        let config = ProtocolConfig::new(NewConfigArgs {
            admin: Pubkey::new_unique(),
            relayers: [
                relayer,
                Pubkey::default(),
                Pubkey::default(),
                Pubkey::default(),
            ],
            fee_bps: 5,
            flight_builder_authority: Pubkey::default(),
            flight_builder_state: Pubkey::default(),
            flight_builder_trader: Pubkey::default(),
            bump: 255,
        });
        assert!(config.is_relayer(&relayer));
        assert!(!config.is_relayer(&Pubkey::default()));
        assert!(!config.is_relayer(&Pubkey::new_unique()));
    }

    #[test]
    fn accept_admin_needs_the_pending_admin() {
        let mut config = ProtocolConfig::new(NewConfigArgs {
            admin: Pubkey::new_unique(),
            relayers: [Pubkey::default(); MAX_RELAYERS],
            fee_bps: 0,
            flight_builder_authority: Pubkey::default(),
            flight_builder_state: Pubkey::default(),
            flight_builder_trader: Pubkey::default(),
            bump: 255,
        });
        let next = Pubkey::new_unique();
        assert!(config.accept_admin(next).is_err());
        config.propose_admin(next);
        assert!(config.accept_admin(Pubkey::new_unique()).is_err());
        config.accept_admin(next).unwrap();
        assert_eq!(
            (config.admin, config.pending_admin),
            (next, Pubkey::default())
        );
    }
}
