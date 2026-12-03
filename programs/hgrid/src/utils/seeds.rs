//! PDA seeds of hgrid's accounts and their signer-seed macros.
pub const CONFIG: &[u8] = b"config";
pub const USER: &[u8] = b"user";
pub const GRID: &[u8] = b"grid";

/// Seeds of the ProtocolConfig PDA.
#[macro_export]
macro_rules! config_seeds {
    ($bump: expr) => {
        &[$crate::utils::seeds::CONFIG, &[$bump]]
    };
}

/// Seeds of a UserAccount PDA, the trader authority hgrid signs Phoenix and Ember calls with.
#[macro_export]
macro_rules! user_seeds {
    ($owner: expr, $bump: expr) => {
        &[$crate::utils::seeds::USER, $owner.as_ref(), &[$bump]]
    };
}

/// Seeds of a Grid PDA.
#[macro_export]
macro_rules! grid_seeds {
    ($user_account: expr, $child_index: expr, $bump: expr) => {
        &[
            $crate::utils::seeds::GRID,
            $user_account.as_ref(),
            &[$child_index],
            &[$bump],
        ]
    };
}
