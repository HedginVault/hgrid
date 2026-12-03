use anchor_lang::prelude::*;

use crate::{events::AdminTransferred, utils::seeds::CONFIG, ProtocolConfig};

/// Completes the two-step admin transfer started by `admin_propose`.
#[derive(Accounts)]
pub struct AdminAccept<'info> {
    pub pending_admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
}

impl<'info> AdminAccept<'info> {
    pub fn handler(ctx: Context<Self>) -> Result<()> {
        let AdminAccept {
            pending_admin,
            config,
        } = ctx.accounts;

        config.accept_admin(pending_admin.key())?;

        emit!(AdminTransferred {
            admin: config.admin
        });

        Ok(())
    }
}
