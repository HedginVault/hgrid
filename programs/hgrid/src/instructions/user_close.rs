use anchor_lang::prelude::*;
use phoenix_cpi::{PhoenixGlobalConfig, Trader, PHOENIX_GLOBAL_CONFIGURATION, USDC_MINT};

use crate::{
    constants::TOKEN_PROGRAM_ID,
    error::HgridError,
    user_seeds,
    utils::{ata_address, seeds::USER, token_balance, token_close},
    validate, UserAccount,
};

/// Closes the UserAccount and its empty ATAs once its grids are closed and its cross trader is
/// empty. The cross trader itself stays on Phoenix.
#[derive(Accounts)]
pub struct UserClose<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        mut,
        close = owner,
        seeds = [USER, user_account.owner.as_ref()],
        bump = user_account.bump
    )]
    pub user_account: Account<'info, UserAccount>,
    /// CHECK: the cross trader
    #[account(address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the UserAccount's USDC ATA
    #[account(mut, address = ata_address(&user_account.key(), &USDC_MINT) @ HgridError::InvalidPhoenixAccount)]
    pub user_usdc: UncheckedAccount<'info>,
    /// CHECK: the UserAccount's canonical-token ATA, checked in the handler
    #[account(mut)]
    pub user_canonical: UncheckedAccount<'info>,
    /// CHECK: Phoenix global configuration, read for the canonical mint
    #[account(address = PHOENIX_GLOBAL_CONFIGURATION @ HgridError::InvalidPhoenixAccount)]
    pub global_config: UncheckedAccount<'info>,
    /// CHECK: SPL Token
    #[account(address = TOKEN_PROGRAM_ID)]
    pub token_program: UncheckedAccount<'info>,
}

impl<'info> UserClose<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let UserClose {
            owner,
            user_account,
            cross_trader,
            user_usdc,
            user_canonical,
            global_config,
            token_program,
        } = ctx.accounts;

        user_account.validate_owner(owner.key())?;
        user_account.validate_no_open_grids()?;

        let global = PhoenixGlobalConfig::load(global_config)?;

        validate!(
            user_canonical.key() == ata_address(&user_account.key(), &global.canonical_mint),
            HgridError::InvalidPhoenixAccount
        )?;

        Trader::load(cross_trader)?
            .is_empty()
            .map_err(|_| HgridError::TraderNotEmpty)?;

        validate!(
            token_balance(user_usdc)? == 0 && token_balance(user_canonical)? == 0,
            HgridError::TraderNotEmpty
        )?;

        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(user_account.owner, user_account.bump)];
        let authority = user_account.to_account_info();

        for ata in [&*user_usdc, &*user_canonical] {
            token_close(token_program, ata, owner, &authority, signer_seeds)?;
        }

        Ok(())
    }
}
