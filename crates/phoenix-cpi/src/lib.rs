//! Hand-rolled Phoenix Perpetuals, Flight, Ember and Hawkeye CPIs, mirroring the Rise SDK
//! (`phoenix-rise-ix`), whose Pinocchio-based CPI helpers don't fit Anchor programs.
//!
//! Ported from the Hedgin vault's `protocol/phoenix.rs`, with the isolated-child instructions
//! (`register_trader` for any subaccount, `sync_parent_to_child`, `transfer_collateral`,
//! `transfer_collateral_child_to_parent`) and Flight's proxy added.
//!
//! Every instruction is built by a pure function in [ix] (keys in, `Instruction` out), so the
//! encodings can be compared against `phoenix-rise-ix` off chain; the CPI wrappers in [phoenix],
//! [flight] and [ember] only add the account infos and the signature.

pub mod accounts;
pub mod constants;
pub mod ember;
pub mod error;
pub mod flight;
pub mod ix;
pub mod orders;
pub mod phoenix;

pub use accounts::*;
pub use constants::*;
pub use error::PhoenixCpiError;
pub use orders::*;
pub use phoenix::PhoenixCpi;

macro_rules! validate {
    ($cond:expr, $err:expr) => {
        if $cond {
            Ok(())
        } else {
            Err(anchor_lang::error::Error::from($err))
        }
    };
}
pub(crate) use validate;

#[cfg(test)]
mod tests;
