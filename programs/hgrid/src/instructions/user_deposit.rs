use anchor_lang::prelude::*;
use phoenix_cpi::{ember::EmberCpi, EMBER_PROGRAM_ID, EMBER_STATE, EMBER_VAULT, USDC_MINT};

use crate::{
    constants::TOKEN_PROGRAM_ID,
    error::HgridError,
    events::Deposited,
    protocol::phoenix::*,
    user_seeds,
    utils::{ata_address, seeds::USER, token_transfer},
    validate, UserAccount,
};

/// owner's USDC → UserAccount's USDC ATA → Ember wrap → Phoenix deposit into the cross trader.
#[derive(Accounts)]
pub struct UserDeposit<'info> {
    pub owner: Signer<'info>,
    #[account(seeds = [USER, user_account.owner.as_ref()], bump = user_account.bump)]
    pub user_account: Account<'info, UserAccount>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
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
    /// CHECK: checked against the Phoenix global configuration
    #[account(mut)]
    pub global_vault: UncheckedAccount<'info>,
    /// CHECK: Ember
    #[account(address = EMBER_PROGRAM_ID @ HgridError::InvalidPhoenixAccount)]
    pub ember_program: UncheckedAccount<'info>,
    /// CHECK: Ember state
    #[account(address = EMBER_STATE @ HgridError::InvalidPhoenixAccount)]
    pub ember_state: UncheckedAccount<'info>,
    /// CHECK: Ember USDC vault
    #[account(mut, address = EMBER_VAULT @ HgridError::InvalidPhoenixAccount)]
    pub ember_vault: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    /// CHECK: SPL Token
    #[account(address = TOKEN_PROGRAM_ID)]
    pub token_program: UncheckedAccount<'info>,
}

impl<'info> UserDeposit<'info> {
    pub fn handler(ctx: Context<'info, Self>, amount: u64) -> Result<()> {
        let UserDeposit {
            owner,
            user_account,
            cross_trader,
            owner_usdc,
            user_usdc,
            user_canonical,
            usdc_mint,
            canonical_mint,
            global_vault,
            ember_program,
            ember_state,
            ember_vault,
            phoenix,
            token_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        user_account.validate_owner(owner.key())?;

        let global = phoenix.checked_global(tail)?;

        validate!(
            canonical_mint.key() == global.canonical_mint
                && global_vault.key() == global.global_vault
                && user_canonical.key() == ata_address(&user_account.key(), &global.canonical_mint),
            HgridError::InvalidPhoenixAccount
        )?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let authority = user_account.to_account_info();

        token_transfer(token_program, owner_usdc, user_usdc, owner, amount, &[])?;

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
        .deposit(amount, signer_seeds)?;

        phoenix.cpi(&authority, cross_trader, tail).deposit_funds(
            user_canonical,
            global_vault,
            token_program,
            amount,
            signer_seeds,
        )?;

        emit!(Deposited {
            owner: owner.key(),
            amount
        });

        Ok(())
    }
}
