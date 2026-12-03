use anchor_lang::prelude::*;

#[account]
#[derive(InitSpace)]
pub struct UserAccount {
    pub owner: Pubkey,
    pub cross_trader: Pubkey,
    /// Bit `i`: child `i` is registered on Phoenix.
    pub children_registered: u128,
    /// Bit `i`: child `i` has a live Grid.
    pub children_in_use: u128,
    pub open_grids: u16,
    pub bump: u8,
}

pub fn child_bit(child_index: u8) -> u128 {
    1u128 << child_index
}
