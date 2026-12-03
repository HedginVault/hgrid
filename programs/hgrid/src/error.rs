use anchor_lang::prelude::*;

#[error_code]
pub enum HgridError {
    #[msg("Unauthorized")]
    Unauthorized,
}
