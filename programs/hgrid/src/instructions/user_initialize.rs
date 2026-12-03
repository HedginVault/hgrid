use anchor_lang::prelude::*;
use phoenix_cpi::{trader_address, Trader, USDC_MINT};

use crate::{
    constants::{ASSOCIATED_TOKEN_PROGRAM_ID, CROSS_MAX_POSITIONS, TOKEN_PROGRAM_ID},
    error::HgridError,
    events::UserInitialized,
    protocol::phoenix::*,
    user_seeds,
    utils::{create_ata, seeds::USER},
    validate, UserAccount,
};

/// Creates the owner's UserAccount, its USDC and canonical-token ATAs, and registers (or adopts)
/// its Phoenix cross trader.
#[derive(Accounts)]
pub struct UserInitialize<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        init,
        payer = owner,
        space = 8 + UserAccount::INIT_SPACE,
        seeds = [USER, owner.key().as_ref()],
        bump
    )]
    pub user_account: Account<'info, UserAccount>,
    /// CHECK: the cross trader PDA, checked in the handler
    #[account(mut)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: created here as the UserAccount's USDC ATA
    #[account(mut)]
    pub user_usdc: UncheckedAccount<'info>,
    /// CHECK: created here as the UserAccount's canonical-token ATA
    #[account(mut)]
    pub user_canonical: UncheckedAccount<'info>,
    /// CHECK: USDC
    #[account(address = USDC_MINT @ HgridError::InvalidPhoenixAccount)]
    pub usdc_mint: UncheckedAccount<'info>,
    /// CHECK: checked against the Phoenix global configuration
    pub canonical_mint: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    /// CHECK: SPL Token
    #[account(address = TOKEN_PROGRAM_ID)]
    pub token_program: UncheckedAccount<'info>,
    /// CHECK: Associated Token Account program
    #[account(address = ASSOCIATED_TOKEN_PROGRAM_ID)]
    pub associated_token_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> UserInitialize<'info> {
    pub fn handler(ctx: Context<'info, Self>) -> Result<()> {
        let UserInitialize {
            owner,
            user_account,
            cross_trader,
            user_usdc,
            user_canonical,
            usdc_mint,
            canonical_mint,
            phoenix,
            token_program,
            associated_token_program,
            system_program,
        } = ctx.accounts;

        let user_key = user_account.key();
        let global = phoenix.global()?;

        validate!(
            canonical_mint.key() == global.canonical_mint,
            HgridError::InvalidPhoenixAccount
        )?;
        validate!(
            cross_trader.key() == trader_address(&user_key, 0),
            HgridError::InvalidPhoenixAccount
        )?;

        let owner_key = owner.key();
        let user_bump = ctx.bumps.user_account;
        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(owner_key, user_bump)];
        let authority = user_account.to_account_info();

        for (ata, mint) in [
            (&*user_usdc, &*usdc_mint),
            (&*user_canonical, &*canonical_mint),
        ] {
            create_ata(
                associated_token_program,
                owner,
                ata,
                &authority,
                mint,
                system_program,
                token_program,
            )?;
        }

        let cross = cross_trader.to_account_info();
        if cross.data_is_empty() {
            phoenix.cpi(&authority, &cross, &[]).register_trader(
                owner,
                system_program,
                0,
                CROSS_MAX_POSITIONS,
                signer_seeds,
            )?;
        } else {
            // a re-created UserAccount adopts the cross trader it left behind
            Trader::load(&cross)?.validate_authority(user_key, 0)?;
        }

        user_account.set_inner(UserAccount::new(owner_key, cross.key(), user_bump));

        emit!(UserInitialized { owner: owner_key });

        Ok(())
    }
}
