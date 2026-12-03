use anchor_lang::prelude::*;

/// Errors of the Phoenix CPI layer. Offset so they never collide with a program's own
/// `#[error_code]` (which starts at 6000).
#[error_code(offset = 7000)]
pub enum PhoenixCpiError {
    #[msg("Account is not the expected Phoenix account")]
    InvalidPhoenixAccount,
    #[msg("Phoenix trader index or buffer accounts are invalid")]
    InvalidPhoenixRemainingAccounts,
    #[msg("Phoenix trader does not belong to this authority")]
    InvalidPhoenixTrader,
    #[msg("Phoenix trader is not onboarded")]
    PhoenixTraderNotReady,
    #[msg("Phoenix trader is not empty")]
    PhoenixTraderNotEmpty,
    #[msg("Phoenix return data is missing or malformed")]
    PhoenixReturnDataInvalid,
    #[msg("Invalid Phoenix conditional order")]
    InvalidPhoenixConditionalOrder,
    #[msg("Invalid instruction data")]
    InvalidInstructionData,
    #[msg("Account is not the expected Flight account")]
    InvalidFlightAccount,
    #[msg("Not implemented")]
    NotImplemented,
}
