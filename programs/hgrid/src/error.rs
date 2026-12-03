use anchor_lang::prelude::*;

#[error_code]
#[derive(PartialEq, Eq)]
pub enum HgridError {
    #[msg("Signer is not allowed to do this")]
    Unauthorized,
    #[msg("Signer is not a listed relayer")]
    NotRelayer,
    #[msg("Paused")]
    Paused,
    #[msg("Fee above MAX_FEE_BPS")]
    FeeTooHigh,
    #[msg("No admin transfer is pending")]
    NoPendingAdmin,
    #[msg("Invalid grid parameters")]
    InvalidGridParams,
    #[msg("Child index must be 1..=100")]
    InvalidChildIndex,
    #[msg("Child is already used by a grid")]
    ChildInUse,
    #[msg("Child trader is not empty")]
    ChildNotEmpty,
    #[msg("Grid is not running")]
    GridNotRunning,
    #[msg("Grid is not stopped")]
    GridNotStopped,
    #[msg("Grid is stopped")]
    GridStopped,
    #[msg("Level above the grid's top level")]
    LevelOutOfRange,
    #[msg("Order would take the position past the grid's band")]
    PositionBandExceeded,
    #[msg("Child still holds a position")]
    PositionNotFlat,
    #[msg("Child holds no position")]
    NoPosition,
    #[msg("Close the user's grids first")]
    OpenGridsRemain,
    #[msg("Trader account is not empty")]
    TraderNotEmpty,
    #[msg("Account is not the expected Phoenix account")]
    InvalidPhoenixAccount,
    #[msg("Account is not the expected Flight account")]
    InvalidFlightAccount,
    #[msg("Opening order did not fill completely")]
    OpeningNotFilled,
    #[msg("A stop is already armed")]
    StopArmed,
    #[msg("The grid has no stop prices")]
    NoStops,
    #[msg("Nothing to claim")]
    NothingToClaim,
    #[msg("Arithmetic overflow")]
    MathOverflow,
}
