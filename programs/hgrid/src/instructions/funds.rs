use anchor_lang::prelude::*;
use phoenix_cpi::{
    ember::EmberCpi, trader_address, Trader, EMBER_PROGRAM_ID, EMBER_STATE, EMBER_VAULT,
    USDC_MINT,
};

use super::common::*;
use crate::{
    constants::*,
    error::HgridError,
    events::*,
    state::UserAccount,
    user_seeds,
};

#[derive(Accounts)]
pub struct InitUser<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        init,
        payer = owner,
        space = 8 + UserAccount::INIT_SPACE,
        seeds = [USER_SEED, owner.key().as_ref()],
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

pub fn handle_init_user(ctx: Context<InitUser>) -> Result<()> {
    let a = &ctx.accounts;
    let user_key = a.user_account.key();
    let global = a.phoenix.global()?;
    require_keys_eq!(
        a.canonical_mint.key(),
        global.canonical_mint,
        HgridError::InvalidPhoenixAccount
    );
    require_keys_eq!(
        a.cross_trader.key(),
        trader_address(&user_key, 0),
        HgridError::InvalidPhoenixAccount
    );

    let user = UserAccount {
        owner: a.owner.key(),
        cross_trader: a.cross_trader.key(),
        children_registered: 0,
        children_in_use: 0,
        open_grids: 0,
        bump: ctx.bumps.user_account,
    };

    for (ata, mint) in [(&a.user_usdc, &a.usdc_mint), (&a.user_canonical, &a.canonical_mint)] {
        create_ata(
            &a.associated_token_program,
            &a.owner,
            ata,
            &a.user_account.to_account_info(),
            mint,
            &a.system_program,
            &a.token_program,
        )?;
    }

    let cross = a.cross_trader.to_account_info();
    if cross.data_is_empty() {
        a.phoenix
            .cpi(&a.user_account.to_account_info(), &cross, &[])
            .register_trader(
                &a.owner.to_account_info(),
                &a.system_program.to_account_info(),
                0,
                CROSS_MAX_POSITIONS,
                user_seeds!(user),
            )?;
    } else {
        // a re-created UserAccount adopts the cross trader it left behind
        Trader::load(&cross)?.validate_authority(user_key, 0)?;
    }

    ctx.accounts.user_account.set_inner(user);
    emit!(UserInitialized {
        owner: ctx.accounts.owner.key()
    });
    Ok(())
}

#[derive(Accounts)]
pub struct Funds<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        seeds = [USER_SEED, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized
    )]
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
    /// CHECK: checked against the Phoenix global configuration
    #[account(mut)]
    pub perp_asset_map: UncheckedAccount<'info>,
    /// CHECK: checked against the Phoenix global configuration
    #[account(mut)]
    pub withdraw_queue: UncheckedAccount<'info>,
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

impl<'info> Funds<'info> {
    fn check(&self) -> Result<()> {
        let global = self.phoenix.global()?;
        require!(
            self.canonical_mint.key() == global.canonical_mint
                && self.global_vault.key() == global.global_vault
                && self.perp_asset_map.key() == global.perp_asset_map
                && self.withdraw_queue.key() == global.withdraw_queue
                && self.user_canonical.key()
                    == ata_address(&self.user_account.key(), &global.canonical_mint),
            HgridError::InvalidPhoenixAccount
        );
        Ok(())
    }

    fn ember(&self) -> EmberCpi<'info> {
        EmberCpi {
            ember_program: self.ember_program.to_account_info(),
            trader: self.user_account.to_account_info(),
            ember_state: self.ember_state.to_account_info(),
            usdc_mint: self.usdc_mint.to_account_info(),
            canonical_mint: self.canonical_mint.to_account_info(),
            trader_usdc_account: self.user_usdc.to_account_info(),
            trader_canonical_account: self.user_canonical.to_account_info(),
            ember_vault: self.ember_vault.to_account_info(),
            token_program: self.token_program.to_account_info(),
        }
    }

    /// Unwraps `amount` canonical tokens and pays the USDC to the owner.
    fn pay_out(&self, amount: u64) -> Result<()> {
        let user = &self.user_account;
        self.ember().withdraw(Some(amount), user_seeds!(user))?;
        token_transfer(
            &self.token_program,
            &self.user_usdc,
            &self.owner_usdc,
            &self.user_account.to_account_info(),
            amount,
            user_seeds!(user),
        )
    }
}

/// owner's USDC → UserAccount's USDC ATA → Ember wrap → Phoenix deposit into the cross account.
pub fn handle_deposit<'info>(ctx: Context<'info, Funds<'info>>, amount: u64) -> Result<()> {
    let a = &ctx.accounts;
    a.check()?;
    a.phoenix.checked_global(ctx.remaining_accounts)?;
    let user = &a.user_account;

    token_transfer(
        &a.token_program,
        &a.owner_usdc,
        &a.user_usdc,
        &a.owner,
        amount,
        &[],
    )?;
    a.ember().deposit(amount, user_seeds!(user))?;
    a.phoenix
        .cpi(
            &user.to_account_info(),
            &a.cross_trader,
            ctx.remaining_accounts,
        )
        .deposit_funds(
            &a.user_canonical,
            &a.global_vault,
            &a.token_program,
            amount,
            user_seeds!(user),
        )?;

    emit!(Deposited {
        owner: a.owner.key(),
        amount
    });
    Ok(())
}

/// Phoenix withdraw from the cross account; pays the owner now, or Phoenix queues the amount and
/// `claim_withdrawal` pays it once delivered.
pub fn handle_withdraw<'info>(ctx: Context<'info, Funds<'info>>, amount: u64) -> Result<()> {
    let a = &ctx.accounts;
    a.check()?;
    a.phoenix.checked_global(ctx.remaining_accounts)?;
    let user = &a.user_account;

    let before = token_balance(&a.user_canonical)?;
    a.phoenix
        .cpi(
            &user.to_account_info(),
            &a.cross_trader,
            ctx.remaining_accounts,
        )
        .withdraw_funds(
            &a.perp_asset_map,
            &a.global_vault,
            &a.user_canonical,
            &a.token_program,
            &a.withdraw_queue,
            amount,
            user_seeds!(user),
        )?;
    let delivered = token_balance(&a.user_canonical)?.saturating_sub(before);
    if delivered > 0 {
        a.pay_out(delivered)?;
    }

    emit!(Withdrawn {
        owner: a.owner.key(),
        amount,
        queued: delivered == 0,
    });
    Ok(())
}

/// Pays out canonical tokens a queued withdrawal delivered to the UserAccount's ATA.
pub fn handle_claim_withdrawal<'info>(ctx: Context<'info, Funds<'info>>) -> Result<()> {
    let a = &ctx.accounts;
    a.check()?;
    let amount = token_balance(&a.user_canonical)?;
    require!(amount > 0, HgridError::NothingToClaim);
    a.pay_out(amount)?;

    emit!(WithdrawalClaimed {
        owner: a.owner.key(),
        amount
    });
    Ok(())
}

#[derive(Accounts)]
pub struct CloseUser<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        mut,
        close = owner,
        seeds = [USER_SEED, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized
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
    pub phoenix: PhoenixAccounts<'info>,
    /// CHECK: SPL Token
    #[account(address = TOKEN_PROGRAM_ID)]
    pub token_program: UncheckedAccount<'info>,
}

pub fn handle_close_user(ctx: Context<CloseUser>) -> Result<()> {
    let a = &ctx.accounts;
    let user = &a.user_account;
    require!(user.open_grids == 0, HgridError::OpenGridsRemain);
    let global = a.phoenix.global()?;
    require_keys_eq!(
        a.user_canonical.key(),
        ata_address(&user.key(), &global.canonical_mint),
        HgridError::InvalidPhoenixAccount
    );
    Trader::load(&a.cross_trader)?
        .is_empty()
        .map_err(|_| HgridError::TraderNotEmpty)?;
    require!(
        token_balance(&a.user_usdc)? == 0 && token_balance(&a.user_canonical)? == 0,
        HgridError::TraderNotEmpty
    );

    for ata in [&a.user_usdc, &a.user_canonical] {
        token_close(
            &a.token_program,
            ata,
            &a.owner,
            &user.to_account_info(),
            user_seeds!(user),
        )?;
    }
    Ok(())
}
