use anchor_lang::prelude::*;

use crate::{utils::seeds::CONFIG, ProtocolConfig};

/// Starts the two-step admin transfer completed by `admin_accept`. Proposing the default key
/// cancels a pending transfer.
#[derive(Accounts)]
pub struct AdminPropose<'info> {
    pub admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
}

impl<'info> AdminPropose<'info> {
    pub fn handler(ctx: Context<Self>, new_admin: Pubkey) -> Result<()> {
        let AdminPropose { admin, config } = ctx.accounts;

        config.validate_admin(admin.key())?;

        config.propose_admin(new_admin);

        Ok(())
    }
}
