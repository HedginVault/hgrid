//! Phoenix Flight: the builder-fee proxy every hgrid order goes through.
use anchor_lang::{prelude::*, solana_program::instruction::Instruction};

use crate::{constants::*, error::PhoenixCpiError, ix, phoenix::invoke, validate};

/// The protocol's Flight builder accounts.
pub struct FlightAccounts<'info> {
    pub flight_program: AccountInfo<'info>,
    pub global_state: AccountInfo<'info>,
    pub builder_authority: AccountInfo<'info>,
    pub builder_trader: AccountInfo<'info>,
    pub builder_state: AccountInfo<'info>,
}

impl<'info> FlightAccounts<'info> {
    pub fn validate_program_accounts(&self) -> Result<()> {
        validate!(
            self.flight_program.key() == FLIGHT_PROGRAM_ID
                && self.global_state.key() == FLIGHT_GLOBAL_STATE,
            PhoenixCpiError::InvalidFlightAccount
        )
    }
}

/// Sends `inner` (a Phoenix instruction) through Flight's `proxy_instruction_with_fee_override`,
/// with `trader_wallet` (the PDA signing through `signer_seeds`) as the trader.
///
/// `inner_infos` must hold every account of `inner`.
pub fn proxy_with_fee_override<'info>(
    accts: &FlightAccounts<'info>,
    phoenix_program: &AccountInfo<'info>,
    trader_wallet: &AccountInfo<'info>,
    inner: Instruction,
    inner_infos: &[AccountInfo<'info>],
    fee_bps: u64,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    proxy(
        accts,
        phoenix_program,
        trader_wallet,
        inner,
        inner_infos,
        Some(fee_bps),
        signer_seeds,
    )
}

/// `fee_bps_override = None` sends plain `proxy_instruction` (the builder's registered fee).
pub fn proxy<'info>(
    accts: &FlightAccounts<'info>,
    phoenix_program: &AccountInfo<'info>,
    trader_wallet: &AccountInfo<'info>,
    inner: Instruction,
    inner_infos: &[AccountInfo<'info>],
    fee_bps_override: Option<u64>,
    signer_seeds: &[&[&[u8]]],
) -> Result<()> {
    validate!(
        inner.program_id == PHOENIX_PROGRAM_ID,
        PhoenixCpiError::InvalidInstructionData
    )?;

    let instruction = ix::flight_proxy(
        accts.builder_authority.key,
        accts.builder_trader.key,
        accts.builder_state.key,
        trader_wallet.key,
        &inner,
        fee_bps_override,
    );

    let mut infos = Vec::with_capacity(7 + inner_infos.len());
    infos.extend([
        accts.flight_program.clone(),
        accts.global_state.clone(),
        phoenix_program.clone(),
        accts.builder_authority.clone(),
        accts.builder_trader.clone(),
        accts.builder_state.clone(),
        trader_wallet.clone(),
    ]);
    infos.extend(inner_infos.iter().cloned());

    invoke(&instruction, &infos, signer_seeds)
}
