pub mod config;
pub mod grid;
pub mod user;

pub use config::*;
pub use grid::*;
pub use user::*;

#[cfg(test)]
mod tests {
    use anchor_lang::Space;

    use super::*;

    /// Account sizes with the discriminator; docs/accounts.md quotes them for rent.
    #[test]
    fn account_sizes() {
        assert_eq!(8 + ProtocolConfig::INIT_SPACE, 365);
        assert_eq!(8 + UserAccount::INIT_SPACE, 172);
        assert_eq!(8 + Grid::INIT_SPACE, 304);
    }
}
