//! Ember wraps USDC 1:1 into the Phoenix canonical token and back, on behalf of `trader`.
use anchor_lang::prelude::*;

use crate::{ix, phoenix::invoke};

pub struct EmberCpi<'info> {
    pub ember_program: AccountInfo<'info>,
    pub trader: AccountInfo<'info>,
    pub ember_state: AccountInfo<'info>,
    pub usdc_mint: AccountInfo<'info>,
    pub canonical_mint: AccountInfo<'info>,
    pub trader_usdc_account: AccountInfo<'info>,
    pub trader_canonical_account: AccountInfo<'info>,
    pub ember_vault: AccountInfo<'info>,
    pub token_program: AccountInfo<'info>,
}

impl<'info> EmberCpi<'info> {
    fn keys(&self) -> ix::EmberKeys<'_> {
        ix::EmberKeys {
            trader: self.trader.key,
            canonical_mint: self.canonical_mint.key,
            trader_usdc_account: self.trader_usdc_account.key,
            trader_canonical_account: self.trader_canonical_account.key,
            token_program: self.token_program.key,
        }
    }

    fn infos(&self) -> [AccountInfo<'info>; 9] {
        [
            self.ember_program.clone(),
            self.trader.clone(),
            self.ember_state.clone(),
            self.usdc_mint.clone(),
            self.canonical_mint.clone(),
            self.trader_usdc_account.clone(),
            self.trader_canonical_account.clone(),
            self.ember_vault.clone(),
            self.token_program.clone(),
        ]
    }

    /// Wraps `amount` USDC into canonical tokens.
    pub fn deposit(&self, amount: u64, signer_seeds: &[&[&[u8]]]) -> Result<()> {
        invoke(
            &ix::ember_deposit(&self.keys(), amount)?,
            &self.infos(),
            signer_seeds,
        )
    }

    /// Unwraps canonical tokens; `None` unwraps the whole balance.
    pub fn withdraw(&self, amount: Option<u64>, signer_seeds: &[&[&[u8]]]) -> Result<()> {
        invoke(
            &ix::ember_withdraw(&self.keys(), amount)?,
            &self.infos(),
            signer_seeds,
        )
    }
}
