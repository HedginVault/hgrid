<div align="center">

<img src="docs/hagrid.jpg" alt="hgrid" width="720" />

# hgrid

**Non-custodial grid trading on Phoenix Perpetuals.**

[![Solana mainnet](https://img.shields.io/badge/Solana-mainnet-9945FF?logo=solana&logoColor=white)](https://solscan.io/account/HgrdMpm6AmB7PXhtdh8KJHhTBdn3M9iFqTvEsZkaWZmC)
[![Anchor 1.2](https://img.shields.io/badge/Anchor-1.2-blue)](https://www.anchor-lang.com/)
[![Rust 1.89](https://img.shields.io/badge/Rust-1.89-orange?logo=rust&logoColor=white)](rust-toolchain.toml)

[Accounts](docs/accounts.md) · [Instructions and flows](docs/lifecycle.md) · [Design](docs/design.md) · [Solscan](https://solscan.io/account/HgrdMpm6AmB7PXhtdh8KJHhTBdn3M9iFqTvEsZkaWZmC)

</div>

---

hgrid is an Anchor program that runs grid strategies on [Phoenix](https://phoenix.trade) perpetual
markets. A user deposits USDC, picks a price range, a step and an order size, and a relayer keeps the
grid's buy and sell orders on the book as they fill.

- **The owner keeps custody.** A PDA derived from the owner's wallet is the authority of their Phoenix
  accounts. Only the owner deposits, withdraws and sets a grid's parameters.
- **The relayer is constrained.** It passes a level index and a side, never a price or a size. The program
  computes both from the grid and checks the resulting position against the grid's band. The relayer can
  also close a grid at market, reduce-only, for the owner's P&L targets.
- **The owner can always exit.** Stopping a grid, closing its position and withdrawing need neither the
  relayer nor the admin, and are never blocked by a pause.
- **Fees are charged on filled volume only**, as a [Phoenix Flight](https://docs.phoenix.trade) builder
  fee of at most 10 bps. The program keeps no fee accounting.

| | |
|---|---|
| Program ID | [`HgrdMpm6AmB7PXhtdh8KJHhTBdn3M9iFqTvEsZkaWZmC`](https://solscan.io/account/HgrdMpm6AmB7PXhtdh8KJHhTBdn3M9iFqTvEsZkaWZmC) |
| Network | Solana mainnet |
| Framework | Anchor 1.2 |

## How it works

```mermaid
flowchart LR
    O([Owner]) -->|"funds, create, stop, exit"| H
    R([Relayer]) -->|"place and cancel grid orders, close at market"| H
    A([Admin]) -->|"fee, relayers, pause"| H
    H[hgrid]
    H -->|"orders, with the builder fee"| F[Phoenix Flight]
    F --> P[Phoenix Perpetuals]
    H -->|"collateral, cancels, stops"| P
    subgraph T["Phoenix trader accounts of the user's PDA"]
        C["Cross account: deposits, withdrawals, cross grids"]
        I["Isolated children 1..100: one grid each"]
    end
    P --- T
```

Each grid trades on one of two kinds of Phoenix trader account, chosen at creation:

| | Isolated grid | Cross grid |
|---|---|---|
| Trades on | its own child account, funded from the cross account | the user's cross account |
| Loss contained to | the grid's margin | the cross balance |
| Grids per market | any number | one |

A grid is **Neutral**, **Long** or **Short**. Long and Short grids open their starting position inside
`grid_create`, all or nothing, so a grid is never half-built. Optional stop-loss and take-profit prices
are stored on the grid and placed as Phoenix conditional orders.

## Roles

| Role | Key | Can | Cannot |
|---|---|---|---|
| **Owner** | the user's wallet | deposit and withdraw, create grids, add margin, set stops, stop and close grids | |
| **Relayer** | up to 4 keys listed in the config | place a grid's orders at the grid's prices and size, cancel them, halt a grid, arm its stored stops, close a grid at market | move funds out of the user's Phoenix accounts, choose a price or a size, change a grid or its fee |
| **Admin** | the config's admin key, meant to be a multisig | set the fee for new grids (at most 10 bps), rotate relayers, pause new grids, order placement or relayer closes | touch user funds, block an owner's exit |

## Instructions

| Signer | Instruction | Does |
|---|---|---|
| Owner | `user_initialize` | Creates the UserAccount and registers its Phoenix cross account |
| Owner | `user_deposit`, `user_withdraw`, `user_claim_withdrawal` | Moves USDC between the wallet and the cross account |
| Owner | `grid_create` | Creates a grid, funds its child (isolated), opens the starting position and places the stops |
| Owner | `grid_add_margin`, `grid_set_stops` | Tops up an isolated grid; sets the stop-loss and take-profit prices |
| Owner | `grid_stop`, `grid_close_position`, `grid_close` | The exit: cancel everything, flatten the position, sweep the margin back and close the grid |
| Owner | `user_close` | Closes an empty UserAccount |
| Relayer | `grid_place_orders`, `grid_cancel_orders` | Places limit orders on the grid's levels (12 per call at most) and cancels them |
| Relayer | `grid_halt`, `grid_arm_stops` | Halts a grid after a stop or liquidation; arms the grid's stored stops |
| Relayer | `grid_relayer_close` | Closes the whole position at market and closes the grid |
| Admin | `config_initialize`, `config_update` | Creates and updates the protocol config |
| Admin | `admin_propose`, `admin_accept` | Two-step admin transfer |

Checks, CPIs and sequence diagrams for each one are in [docs/lifecycle.md](docs/lifecycle.md).

## Documentation

| Document | Covers |
|---|---|
| [docs/accounts.md](docs/accounts.md) | Accounts, seeds, fields, rent, margin modes, who can change what |
| [docs/lifecycle.md](docs/lifecycle.md) | Every instruction with its checks and CPIs, fees, flows from setup to exit, errors |
| [docs/design.md](docs/design.md) | Goals, non-goals and the decisions behind the design |
| [docs/spikes.md](docs/spikes.md) | Phoenix and Flight behaviour measured against the mainnet binaries |
| [docs/qa.md](docs/qa.md) | Per-instruction scripts for mainnet or a Surfpool fork |

## Repository layout

| Path | Contents |
|---|---|
| `programs/hgrid` | The program: `instructions/` (one file per instruction), `state/`, `protocol/` (Phoenix and Flight account groups and CPI helpers), `utils/` |
| `crates/phoenix-cpi` | Phoenix, Flight, Ember and Hawkeye CPIs for Anchor 1.2 |
| `tests/phoenix` | LiteSVM integration tests against the mainnet Phoenix, Ember, Hawkeye and Flight binaries |
| `tests/handler`, `utils` | TypeScript QA scripts, one per instruction ([docs/qa.md](docs/qa.md)) |

## Build and test

Requires Rust 1.89 (pinned in `rust-toolchain.toml`), Anchor CLI 1.2, Solana CLI 3.1, and Node.js with
Yarn for the QA scripts. The integration tests are a detached crate that needs Rust 1.93 or newer.

```sh
anchor build                                   # target/deploy/hgrid.so
cargo test -p hgrid -p phoenix-cpi             # unit tests
cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test   # integration tests
```

The first integration run fetches the mainnet binaries and caches them under
`tests/phoenix/target/deploy/.cache`.

| Variable | Effect |
|---|---|
| `PHOENIX_MAINNET_BPF_PROGRAMS=1` | Required. Loads the mainnet binaries. |
| `PHOENIX_MAINNET_RPC_URL` | RPC to fetch them from (default: the public mainnet RPC). |
| `PHOENIX_MAINNET_BPF_PROGRAM_CACHE_DIR` | Overrides the cache directory. |

## Operations

These run outside the program:

- The builder authority claims pending maker-fill fees (Phoenix `AcceptEscrowRequest`).
- `MAX_FEE_BPS` (10) must stay at or below Flight's global fee cap.
- A `grid_place_orders` call of more than about five orders must carry `RequestHeapFrame(262144)`.
