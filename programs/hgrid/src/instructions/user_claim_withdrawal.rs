use anchor_lang::prelude::*;
use phoenix_cpi::{
    ember::EmberCpi, PhoenixGlobalConfig, EMBER_PROGRAM_ID, EMBER_STATE, EMBER_VAULT,
    PHOENIX_GLOBAL_CONFIGURATION, USDC_MINT,
};

use crate::{
    constants::TOKEN_PROGRAM_ID,
    error::HgridError,
    events::WithdrawalClaimed,
    user_seeds,
    utils::{ata_address, seeds::USER, token_balance, token_transfer},
    validate, UserAccount,
};

/// Pays out canonical tokens a queued withdrawal delivered to the UserAccount's ATA: Ember
/// unwrap, then USDC to the owner.
#[derive(Accounts)]
pub struct UserClaimWithdrawal<'info> {
    pub owner: Signer<'info>,
    #[account(seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    /// CHECK: the owner's USDC token account (SPL Token checks the mint on transfer)
    #[account(mut)]
    pub owner_usdc: UncheckedAccount<'info>,
    /// CHECK: the UserAccount's USDC ATA
    #[account(mut, address = ata_address(&user_account.key(), &USDC_MINT) @ HgridError::InvalidPhoenixAccount)]
    pub user_usdc: UncheckedAccount<'info>,
    /// CHECK: the UserAccount's canonical-token ATA, checked in the handler
    #[account(mut)]
    pub user_canonical: UncheckedAccount<'info>,
    /// CHECK: USDC
    #[account(address = USDC_MINT @ HgridError::InvalidPhoenixAccount)]
    pub usdc_mint: UncheckedAccount<'info>,
    /// CHECK: checked against the Phoenix global configuration
    #[account(mut)]
    pub canonical_mint: UncheckedAccount<'info>,
    /// CHECK: Ember
    #[account(address = EMBER_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub ember_program: UncheckedAccount<'info>,
    /// CHECK: Ember state
    #[account(address = EMBER_STATE @ HgridError::InvalidPhoenixAccount)]
    pub ember_state: UncheckedAccount<'info>,
    /// CHECK: Ember USDC vault
    #[account(mut, address = EMBER_VAULT @ HgridError::InvalidPhoenixAccount)]
    pub ember_vault: UncheckedAccount<'info>,
    /// CHECK: Phoenix global configuration, read for the canonical mint
    #[account(address = PHOENIX_GLOBAL_CONFIGURATION @ HgridError::InvalidPhoenixAccount)]
    pub global_config: UncheckedAccount<'info>,
    /// CHECK: SPL Token
    #[account(address = TOKEN_PROGRAM_ID)]
    pub token_program: UncheckedAccount<'info>,
}

impl<'info> UserClaimWithdrawal<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let UserClaimWithdrawal {
            owner,
            user_account,
            owner_usdc,
            user_usdc,
            user_canonical,
            usdc_mint,
            canonical_mint,
            ember_program,
            ember_state,
            ember_vault,
            global_config,
            token_program,
        } = ctx.accounts;

        user_account.validate_owner(owner.key())?;

        let global = PhoenixGlobalConfig::load(global_config)?;

        validate!(
            canonical_mint.key() == global.canonical_mint
                && user_canonical.key() == ata_address(&user_account.key(), &global.canonical_mint),
            HgridError::InvalidPhoenixAccount
        )?;

        let amount = token_balance(user_canonical)?;

        validate!(amount > 0, HgridError::NothingToClaim)?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let authority = user_account.to_account_info();

        EmberCpi {
            ember_program: ember_program.to_account_info(),
            trader: authority.clone(),
            ember_state: ember_state.to_account_info(),
            usdc_mint: usdc_mint.to_account_info(),
            canonical_mint: canonical_mint.to_account_info(),
            trader_usdc_account: user_usdc.to_account_info(),
            trader_canonical_account: user_canonical.to_account_info(),
            ember_vault: ember_vault.to_account_info(),
            token_program: token_program.to_account_info(),
        }
        .withdraw(Some(amount), signer_seeds)?;

        token_transfer(
            token_program,
            user_usdc,
            owner_usdc,
            &authority,
            amount,
            signer_seeds,
        )?;

        emit!(WithdrawalClaimed {
            owner: owner.key(),
            amount
        });

        Ok(())
    }
}
