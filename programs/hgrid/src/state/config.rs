use anchor_lang::prelude::*;

use crate::constants::MAX_RELAYERS;

#[account]
#[derive(InitSpace)]
pub struct ProtocolConfig {
    pub admin: Pubkey,
    pub pending_admin: Pubkey,
    pub relayers: [Pubkey; MAX_RELAYERS],
    pub fee_bps: u16,
    pub flight_builder_authority: Pubkey,
    pub flight_builder_state: Pubkey,
    pub flight_builder_trader: Pubkey,
    pub paused: u8,
    pub bump: u8,
}

impl ProtocolConfig {
    /// A default key is an empty slot and never matches.
    pub fn is_relayer(&self, key: &Pubkey) -> bool {
        *key != Pubkey::default() && self.relayers.contains(key)
    }

    pub fn is_paused(&self, flag: u8) -> bool {
        self.paused & flag != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_relayer_ignores_empty_slots() {
        let relayer = Pubkey::new_unique();
        let config = ProtocolConfig {
            admin: Pubkey::new_unique(),
            pending_admin: Pubkey::default(),
            relayers: [relayer, Pubkey::default(), Pubkey::default(), Pubkey::default()],
            fee_bps: 5,
            flight_builder_authority: Pubkey::default(),
            flight_builder_state: Pubkey::default(),
            flight_builder_trader: Pubkey::default(),
            paused: 0,
            bump: 255,
        };
        assert!(config.is_relayer(&relayer));
        assert!(!config.is_relayer(&Pubkey::default()));
        assert!(!config.is_relayer(&Pubkey::new_unique()));
    }
}
