# hgrid

Anchor program for grid trading on Phoenix Perpetuals through isolated child accounts. A listed
relayer places a grid's orders (the grid's prices and size only); the owner alone moves funds and
can always exit; the protocol fee is a Phoenix Flight builder fee.

- Design: [docs/superpowers/specs/2026-12-03-hgrid-program-design.md](docs/superpowers/specs/2026-12-03-hgrid-program-design.md)
- Accounts: [docs/accounts.md](docs/accounts.md) · Instructions and flows: [docs/lifecycle.md](docs/lifecycle.md)
- Phoenix/Flight findings and mainnet evidence: [docs/spikes.md](docs/spikes.md)

## Layout

- `programs/hgrid`: the program
- `crates/phoenix-cpi`: Phoenix, Flight, Ember and Hawkeye CPIs for Anchor 1.2
- `tests/phoenix`: LiteSVM integration tests against the mainnet Phoenix, Ember, Hawkeye and Flight
  binaries (detached crate, Rust ≥ 1.93)

## Build and test

```sh
anchor build                                   # target/deploy/hgrid.so
cargo test -p hgrid -p phoenix-cpi             # unit tests
cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test
```

The first integration run fetches and caches the mainnet binaries under `tests/phoenix/target/deploy/.cache`.
Environment:

- `PHOENIX_MAINNET_BPF_PROGRAMS=1`: required, loads the mainnet binaries.
- `PHOENIX_MAINNET_RPC_URL`: RPC to fetch them from (default: the public mainnet RPC).
- `PHOENIX_MAINNET_BPF_PROGRAM_CACHE_DIR`: overrides the cache directory.

## Operations (off-program)

- The builder authority claims pending maker-fill fees (Phoenix `AcceptEscrowRequest`).
- `MAX_FEE_BPS` (10) must stay at or below Flight's global fee cap.
- Relayer `place_orders` calls of more than about five orders add `RequestHeapFrame(262144)`.
