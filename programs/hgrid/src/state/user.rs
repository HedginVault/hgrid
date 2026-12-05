use anchor_lang::prelude::*;

use crate::{
    constants::{MAX_CHILD_INDEX, MIN_CHILD_INDEX, USER_VERSION},
    error::HgridError,
    validate,
};

#[account]
#[derive(InitSpace)]
pub struct UserAccount {
    /// Wallet that owns the account, the only signer that moves its funds or runs its grids.
    pub owner: Pubkey,
    /// The user's Phoenix cross trader (subaccount 0), where deposits land and cross grids trade.
    pub cross_trader: Pubkey,
    /// Bit `i`: child `i` is registered on Phoenix.
    pub children_registered: u128,
    /// Bit `i`: child `i` has a live Grid.
    pub children_in_use: u128,
    /// Number of live Grids, isolated and cross, which must reach zero before `user_close`.
    pub open_grids: u16,
    /// PDA bump of `["user", owner]`.
    pub bump: u8,
    /// Layout version, see [USER_VERSION].
    pub version: u8,
    /// Room for future fields.
    reserve: [u8; 64],
}

impl UserAccount {
    pub fn new(owner: Pubkey, cross_trader: Pubkey, bump: u8) -> Self {
        Self {
            owner,
            cross_trader,
            children_registered: 0,
            children_in_use: 0,
            open_grids: 0,
            bump,
            version: USER_VERSION,
            reserve: [0; 64],
        }
    }

    pub fn child_bit(child_index: u8) -> u128 {
        1u128 << child_index
    }

    pub fn is_valid_child_index(child_index: u8) -> bool {
        (MIN_CHILD_INDEX..=MAX_CHILD_INDEX).contains(&child_index)
    }

    pub fn is_child_registered(&self, child_index: u8) -> bool {
        self.children_registered & Self::child_bit(child_index) != 0
    }

    pub fn is_child_in_use(&self, child_index: u8) -> bool {
        self.children_in_use & Self::child_bit(child_index) != 0
    }

    pub fn validate_owner(&self, owner: Pubkey) -> Result<()> {
        validate!(self.owner == owner, HgridError::Unauthorized)?;

        Ok(())
    }

    pub fn validate_no_open_grids(&self) -> Result<()> {
        validate!(self.open_grids == 0, HgridError::OpenGridsRemain)?;

        Ok(())
    }

    /// Counts a new grid and marks its child, if any (`None` for a cross grid), registered and in
    /// use.
    pub fn open_grid(&mut self, child: Option<u8>) -> Result<()> {
        if let Some(child_index) = child {
            let bit = Self::child_bit(child_index);
            self.children_registered |= bit;
            self.children_in_use |= bit;
        }
        self.open_grids = self
            .open_grids
            .checked_add(1)
            .ok_or(HgridError::MathOverflow)?;

        Ok(())
    }

    /// Uncounts a closed grid and frees its child, if any, for the next grid; the child stays
    /// registered.
    pub fn close_grid(&mut self, child: Option<u8>) {
        if let Some(child_index) = child {
            self.children_in_use &= !Self::child_bit(child_index);
        }
        self.open_grids = self.open_grids.saturating_sub(1);
    }
}
