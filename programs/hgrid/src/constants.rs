//! Program constants.
use anchor_lang::prelude::*;

/// Layout versions of hgrid's accounts, stored in each for future migrations.
pub const CONFIG_VERSION: u8 = 1;
pub const USER_VERSION: u8 = 1;
pub const GRID_VERSION: u8 = 1;

pub const MAX_RELAYERS: usize = 4;
/// At most Flight's global fee cap (10 bps on mainnet, read 2026-12-03): an override above it
/// fails every order.
pub const MAX_FEE_BPS: u16 = 10;

/// Phoenix's minimum, and the most markets a user's cross grids can trade at once.
pub const CROSS_MAX_POSITIONS: u32 = 32;
pub const CHILD_MAX_POSITIONS: u32 = 1;
pub const MIN_CHILD_INDEX: u8 = 1;
pub const MAX_CHILD_INDEX: u8 = 100;
/// Slot 0 is reserved, so capacity 2 holds the one stop (capacity 1 grows on first use, S9).
pub const CONDITIONAL_ORDERS_CAPACITY: u8 = 2;
/// The cross trader's conditional-orders account holds one stop per cross grid's market: capacity
/// 8 holds 7 (992 bytes). Past that Phoenix grows it, at the placing signer's expense (S9).
pub const CROSS_CONDITIONAL_ORDERS_CAPACITY: u8 = 8;

/// About 85k CU per order through Flight (S8): 12 fit in 1.4M CU with room for hgrid's checks.
pub const MAX_ORDERS_PER_CALL: usize = 12;
/// Worst price of a fired stop's IOC, past its trigger.
pub const STOP_SLIPPAGE_BPS: u64 = 1_000;
/// The opening IOC goes through Flight without a fee: a just-funded child can't pay one during
/// Phoenix's deposit cooldown (S2).
pub const OPENING_FEE_BPS: u64 = 0;
/// An isolated grid's first orders (`grid_create`) go through Flight without a fee too: one that
/// crosses fills inside the create, and its fee transfer would fail the create during Phoenix's
/// deposit cooldown (S2). Forgone: the builder fee on the first fill of at most two orders.
pub const INITIAL_ORDERS_FEE_BPS: u64 = 0;

/// Bits of `ProtocolConfig::paused`.
pub mod pause {
    /// Blocks `grid_create`.
    pub const NEW_GRIDS: u8 = 1;
    /// Blocks `grid_place_orders`.
    pub const PLACE: u8 = 2;
    /// Blocks `grid_relayer_close`, so the admin can stop relayer closes (say, a suspected leaked
    /// relayer key) without stopping order placement.
    pub const RELAYER_CLOSE: u8 = 4;
}

/// BPF upgradeable loader, owner of the program's ProgramData account.
pub const BPF_LOADER_UPGRADEABLE: Pubkey = pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");
pub const TOKEN_PROGRAM_ID: Pubkey = pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const ASSOCIATED_TOKEN_PROGRAM_ID: Pubkey =
    pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
