# hgrid Program Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An Anchor program that lets listed relayers place a user's grid orders on Phoenix through
isolated child accounts, with the protocol fee charged by Phoenix Flight.

**Architecture:**
- **Phase 1** proves the nine Phoenix/Flight behaviours the design rests on, with a throwaway probe
  program in LiteSVM against the real mainnet Phoenix, Ember, Hawkeye and Flight binaries. It ends at a
  gate where a failure goes back to the user.
- **Phase 2** builds `programs/hgrid` on a shared `phoenix-cpi` crate: config, user and funds, grid
  creation, relayer instructions, owner exit.

**Tech Stack:**
- Anchor 1.2.0, Rust 1.89.0
- `phoenix-rise-litesvm-test` =0.6.5 (Phoenix's fixture) and LiteSVM 0.16, in a detached test crate
- `phoenix-rise-ix` 0.6.5 as the reference for instruction encodings, tests only

**Spec:**
- `docs/superpowers/specs/2026-12-03-hgrid-program-design.md`
- `docs/accounts.md`, `docs/lifecycle.md` (field lists, instruction checks and flows; read them first)

## Global Constraints

- Phoenix `EtrnLzgbS7nMMy5fbD42kXiUzGg8XQzJ972Xtk1cjWih`
- Flight `F1ightu9cujFYo34k9CabifLrJT8qzfDVM2Q7BqhJn2W`
- USDC `EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v`
- The other constants (log authority, global configuration, Hawkeye, Ember) are carried over from
  `hedge_vault-approval/programs/hedge_vault/src/protocol/phoenix.rs`.
- Seeds:
  - `["config"]`
  - `["user", owner]`
  - `["grid", user_account, [child_index]]`
  - Phoenix trader `["trader", user_account, [0, subaccount]]`
- Cross account: subaccount 0, `max_positions = 32`. Child: subaccount `1..=100`, `max_positions = 1`.
- `MAX_RELAYERS = 4`. `MAX_FEE_BPS = 10` (Flight's mainnet global cap; was 100 before the spikes); `fee_bps ≤ MAX_FEE_BPS`
  is checked in `initialize_config` and `update_config`.
- The relayer never passes a price or a size: price = `lower_ticks + level × step_ticks`, size =
  `size_lots`.
- Every order hgrid sends goes through Flight `proxy_instruction_with_fee_override`: relayer orders and
  `close_position` with `grid.fee_bps`, the opening IOC with 0 (S2).
- Relayer orders are plain limit orders (revised after S1), `CancelProvide`, `client_order_id = level`,
  at most 12 per call, band checked after the CPI (S7). Stops: see `arm_stops` (S9).
- The opening IOC has `min_base_lots_to_fill` = the full opening size and is not reduce-only;
  `close_position` is reduce-only.
- `stop_grid`, `close_position`, `close_grid`, `withdraw`, `claim_withdrawal` and `close_user` never
  read `paused` and never take a relayer account.
- No fee accounting anywhere in hgrid; no deposit cap.

## Review Focus

1. A child freed by `close_grid` after a liquidation, then reused by `create_grid`: the grid must start
   clean, and the sweep must return whatever collateral was left. Test in Task 9.
2. A Long grid with `start_level == levels`, or a Short grid with `start_level == 0`: no opening order,
   the grid is still created. Test in Task 8.
3. `paused = PLACE | NEW_GRIDS` during an owner's full exit: every exit instruction still succeeds.
   Test in Task 10.
4. A relayer sending `level > levels`, a side that crosses the book, or an order past the band: rejected,
   nothing rests. Test in Task 9.
5. A withdrawal Phoenix queues, followed by `claim_withdrawal`: the owner ends with the USDC. Test in
   Task 7.

---

## File Structure

```
Cargo.toml                                workspace: add crates/*, programs/*
crates/phoenix-cpi/                       shared Phoenix + Flight CPI layer (lib, anchor-lang 1.2)
  src/lib.rs                              re-exports
  src/constants.rs                        program ids, discriminators, account offsets
  src/accounts.rs                         GlobalConfig, Trader header + position read, tail validation
  src/orders.rs                           OrderPacket, cancel modes, MatchingEngineResponse
  src/phoenix.rs                          PhoenixCpi: register, sync, transfers, deposit, withdraw, orders, conditionals
  src/flight.rs                           FlightAccounts, proxy_with_fee_override
  src/ember.rs                            Ember wrap/unwrap
  src/error.rs                            PhoenixCpiError
programs/probe/                           Phase 1 only, deleted in Task 5
programs/hgrid/src/
  lib.rs, constants.rs, error.rs, events.rs
  state/{config.rs, user.rs, grid.rs}
  grid_math.rs                            pure: level price, band, opening, param checks
  instructions/{admin.rs, user.rs, funds.rs, create_grid.rs, relayer.rs, owner_grid.rs}
tests/phoenix/                            detached crate ([workspace]), LiteSVM + Phoenix fixture
  Cargo.toml, src/lib.rs (HgridHarness)
  tests/{encoding.rs, spikes_children.rs, spikes_flight.rs, config.rs, funds.rs, create_grid.rs,
         relayer.rs, exit.rs, full_cycle.rs}
docs/spikes.md                            Phase 1 findings
```

The scaffold's counter (`instructions/initialize.rs`, `increment.rs`, `state.rs` Counter,
`tests/test_initialize.rs`) is removed in Task 1.

How to run things:
- Build: `anchor build` (produces `target/deploy/hgrid.so`, and `probe.so` in Phase 1).
- Integration tests: `cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test --test <file>`.
  The first run fetches and caches the mainnet binaries. It uses `PHOENIX_MAINNET_RPC_URL` if set,
  otherwise the public RPC.
- Unit tests: `cargo test -p hgrid --lib` and `cargo test -p phoenix-cpi`.

---

# Phase 1: Spikes

### Task 1: `phoenix-cpi` crate, scaffold cleanup, encoding tests

**Files:**
- Create: `crates/phoenix-cpi/**` (see File Structure)
- Modify: `Cargo.toml` (members `["programs/*", "crates/*"]`)
- Delete: `programs/hgrid/src/instructions/{initialize,increment}.rs`, `programs/hgrid/src/state.rs`, `programs/hgrid/tests/test_initialize.rs`; strip `lib.rs`, `constants.rs` and `error.rs` to an empty `#[program]`
- Create: `tests/phoenix/Cargo.toml`, `tests/phoenix/tests/encoding.rs`

**Interfaces:**
- Produces (crate `phoenix_cpi`):
  - `PhoenixCpi<'a,'info> { phoenix_program, log_authority, global_config, trader /*authority PDA*/, trader_account, tail: &'a [AccountInfo<'info>] }` with methods taking `signer_seeds: &[&[&[u8]]]`:
    - `register_trader(payer, system_program, subaccount: u8, max_positions: u32)`
    - `sync_parent_to_child(parent_trader_account: &AccountInfo)`
    - `transfer_collateral(dst_trader_account: &AccountInfo, amount: u64)` (from the parent, `self.trader_account`)
    - `transfer_collateral_child_to_parent(parent_trader_account: &AccountInfo)`
    - `deposit_funds`, `withdraw_funds`, `cancel_orders(market, PhoenixCancelMode)`, `create_conditional_orders_account(capacity: u8)`, `place_position_conditional_order(...)`, `cancel_conditional_order(index)`: as in the vault module
    - `place_order_ix(market: &PhoenixMarket, packet: &OrderPacket) -> Instruction` (builds the instruction without invoking, so Flight can wrap it)
  - `flight::FlightAccounts<'info> { flight_program, global_state, builder_authority, builder_trader, builder_state }` and `flight::proxy_with_fee_override(accts: &FlightAccounts, phoenix_program: &AccountInfo, trader_wallet: &AccountInfo, inner: Instruction, inner_infos: &[AccountInfo], fee_bps: u64, signer_seeds) -> Result<()>`. The accounts are `[global_state, phoenix_program, builder_authority, builder_trader(w), builder_state, trader_wallet(signer)] + inner.accounts`; the data is the `PROXY_INSTRUCTION_WITH_FEE_OVERRIDE` discriminator + Borsh `Option<u64>` + `inner.data`.
  - `OrderPacket`, `PhoenixSide`, `PhoenixCancelMode`, `PhoenixCancelId`, `MatchingEngineResponse::from_return_data()` (vault's)
  - `Trader::load(&AccountInfo) -> Result<Trader>` (header fields as in the vault, plus `max_positions`) and `trader_position(trader_account: &AccountInfo, asset_id: u32) -> Result<i64>` (stub returning `Err(PhoenixCpiError::NotImplemented)` until Task 3 decides where the position is read)
  - `trader_address(authority: &Pubkey, subaccount: u8) -> Pubkey`, `conditional_orders_address(trader: &Pubkey) -> Pubkey`, `spline_collection_address(orderbook: &Pubkey) -> Pubkey`

- [ ] **Step 1: Port the module.** Copy `hedge_vault-approval/programs/hedge_vault/src/protocol/phoenix.rs` into the crate files above. Replace `HedgeVaultError` with `PhoenixCpiError` and drop `Delegate`/vault types. Make `trader_address` take a subaccount. Make the vault's `register_trader` take subaccount and `max_positions`. Keep the vault's unit tests, adapted.
- [ ] **Step 2: Add the new encodings** for `sync_parent_to_child`, `transfer_collateral`, `transfer_collateral_child_to_parent` and the Flight proxy. Take the discriminators, argument layouts and account order from `phoenix-rise-ix-0.6.5/src/{sync_parent_to_child.rs,transfer_collateral.rs,flight/proxy_instruction.rs}` (in `~/.cargo/registry/src/*/`).
- [ ] **Step 3: Write the failing encoding tests** in `tests/phoenix/tests/encoding.rs`. The `tests/phoenix` crate is detached (`[workspace]`) and depends on `phoenix-cpi` (path), `phoenix-rise-ix = { version = "=0.6.5", features = ["solana"] }`, `phoenix-rise-litesvm-test = "=0.6.5"`, `litesvm = "0.16"`, `anchor-lang = "1.2.0"`. For each of register (cross 32 and isolated 1), sync, transfer, child-to-parent, and a proxy wrapping a post-only limit order with `fee_bps_override = Some(5)`: build the same instruction with `phoenix-rise-ix` and with `phoenix-cpi`, and assert `data` and account metas are equal.

```rust
#[test] fn sync_parent_to_child_matches_rise_ix() { assert_eq!(ours.data, theirs.data); assert_eq!(metas(&ours), metas(&theirs)); }
```

- [ ] **Step 4: Run** `cd tests/phoenix && cargo test --test encoding`. Expected before Step 2 is complete: FAIL; after: PASS. Also run `cargo test -p phoenix-cpi` (PASS) and `anchor build` (succeeds with the empty program).
- [ ] **Step 5: Commit** `feat: phoenix-cpi crate with isolated-child and Flight encodings`

### Task 2: Probe program and test harness

**Files:**
- Create: `programs/probe/**` (Anchor program, its own `declare_id!`, depends on `phoenix-cpi`)
- Create: `tests/phoenix/src/lib.rs`
- Test: `tests/phoenix/tests/spikes_children.rs` (harness smoke test only, in this task)

**Interfaces:**
- Probe instructions. Every one signs as the PDA `["probe", owner]` and takes the Phoenix accounts as named accounts plus the tail as remaining accounts:
  - `init(subaccount_max_positions: u32)` registers the cross trader
  - `deposit(amount)`
  - `register_child(idx)`, `sync(idx)`, `transfer(idx, amount)`, `sweep(idx)`
  - `place_direct(idx, side, price_ticks, lots, post_only: bool)`
  - `place_via_flight(idx, side, price_ticks, lots, fee_bps: u64)`
  - `ioc_via_flight(idx, side, worst_price_ticks, lots, fee_bps)`: after the CPI, `msg!`s the program id and the length of the return data, and the parsed `MatchingEngineResponse`
  - `create_conditional(idx, capacity)`, `place_conditional(idx, asset_id, less_trigger_ticks, greater_trigger_ticks)`
  - `read_position(idx, asset_id)`: logs the result of the read being tested in Task 3
  - `cancel_all(idx)`
- Harness `HgridHarness` (modelled on `hedge_vault-approval/tests/litesvm-phoenix/src/lib.rs` `PhoenixVaultContext::new`):
  - `new() -> Self`:
    1. loads `hgrid.so` and `probe.so` through `SdkLocalnetContext::new_with_programs` and runs `execute_setup()`
    2. moves the fake USDC mint to the mainnet USDC address (`use_mainnet_usdc`, as the vault harness does)
    3. calls `setup_flight_builder("<builder actor>", 100, 5)`
    4. stores the builder's authority, trader and builder state
  - `owner(&mut self, seed) -> Keypair` (funded with SOL and USDC)
  - `send(&mut self, ixs, signers) -> Result<TransactionMetadata, FailedTransactionMetadata>`
  - `trader(&self, addr) -> Trader` (decoded with `phoenix-rise-accounts` through the fixture)
  - `taker_market_order(&mut self, symbol, side, lots)` (a fixture actor crossing the book)
  - `move_price(&mut self, symbol, usd)`
  - `builder_collateral(&self) -> u64`
  - `asset_id(symbol)`, `market(symbol)`
  - `probe_ix_*` builders for each probe instruction

- [ ] **Step 1: Write the failing smoke test** `harness_boots_with_flight`. Assert that Flight's global state and the builder state exist, and that `probe init` + `deposit(1_000 USDC)` succeed, after which the cross trader has collateral > 0.
- [ ] **Step 2: Run** `anchor build && cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test --test spikes_children harness_boots_with_flight`. Expected: FAIL (no harness).
- [ ] **Step 3: Implement the probe and the harness.**
- [ ] **Step 4: Run again.** Expected: PASS. If `init` fails on missing capability flags, note the error and go on: Task 3's onboarding spike covers it.
- [ ] **Step 5: Commit** `test: probe program and Phoenix+Flight LiteSVM harness`

### Task 3: Spikes on isolated children (S3, S5, S7, S9)

Each test asserts the behaviour the design expects. A failure is a finding, not something to fix in the
program. Record every outcome (pass, or the error and what was learned) as you go, for Task 5.

**Files:**
- Test: `tests/phoenix/tests/spikes_children.rs`
- Modify: `crates/phoenix-cpi/src/accounts.rs` (`trader_position`, from S7)

- [ ] **Step 1: Write the tests.**
  - `s3_child_register_sync_transfer_sweep`:
    - `register_child(1)` and `sync(1)` succeed; the child trader has `max_positions == 1` and the same capability flags as the cross account.
    - `transfer(1, 100 USDC)` leaves the child's collateral up by the transferred quote lots and the cross account's down by the same.
    - `sweep(1)` on a flat child returns the child's collateral to 0 and the cross account to its starting balance.
  - `s3_sweep_preconditions`: `sweep` with a resting order, and with an open position. Record whether each fails or succeeds.
  - `s5_pda_trader_can_trade`: `place_direct(0..)` from the cross account and `place_direct(1, post_only)` from a synced child both rest an order. If either fails on capability flags, record the flags, and whether `sync` or the fixture's onboarding path sets them.
  - `s7_position_read`:
    - Rest a buy on child 1. `taker_market_order` fills it.
    - `read_position(1, asset)` *before* any settle must equal `+lots`. Try the trader account first, then the active trader buffer.
    - Record where the position lives, whether it lags behind unsettled fills, and the CU of the read.
    - Implement `phoenix_cpi::trader_position` from the result and assert it in this test.
  - `s9_conditional_on_child`:
    - `create_conditional(1, 1)`, then `place_conditional(1, asset, below, above)` on a **flat** child: record success or failure.
    - Open a position, move the price through the trigger, and run whatever trigger path the fixture offers.
    - Assert the position is 0. Record whether resting grid orders survive.
    - Record the rent of the conditional-orders account.
- [ ] **Step 2: Run** `PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test --test spikes_children`. Write down every result.
- [ ] **Step 3: Commit** `test: isolated-child spikes`

### Task 4: Spikes on Flight (S1, S2, S4, S6, S8)

**Files:**
- Test: `tests/phoenix/tests/spikes_flight.rs`

- [ ] **Step 1: Write the tests.**
  - `s1_flight_charges_post_only_resting_fill`:
    - `place_via_flight(1, buy, p, lots, 5)` rests an order.
    - `taker_market_order` fills it.
    - The builder's earned fee (direct collateral, or the pending balance in Phoenix/Flight state) rises by `ceil(notional × 5 / 10_000)`.
    - Record which path it took and where the pending balance lives.
  - `s2_flight_cpi_pda_signer`: the call above lands with the probe PDA as `trader_wallet`. Also cover overrides:
    - `fee_bps` 0
    - above the builder's registered 5 (for example 20)
    - above the global cap 100

    Record which are accepted.
  - `s4_depth_ioc_via_flight`: `ioc_via_flight` succeeds. That is the probe → Flight → Phoenix → log self-CPI path, plus Hawkeye.
  - `s6_return_data_after_flight`: the `ioc_via_flight` logs show return data from the Phoenix program id with `base_lots_filled == lots`.
  - `s8_compute`: record `compute_units_consumed` for:
    - `place_via_flight` (one order)
    - 2, 3 and 4 orders in one transaction
    - the sequence `register_child + create_conditional + sync + transfer + ioc_via_flight + place_conditional` in one transaction (CU and transaction bytes)
- [ ] **Step 2: Run** `PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test --test spikes_flight`. Write down every result.
- [ ] **Step 3: Commit** `test: Flight spikes`

### Task 5: Findings and gate

**Files:**
- Create: `docs/spikes.md`
- Modify (only if a finding requires it): `docs/accounts.md`, `docs/lifecycle.md`, the spec
- Delete: `programs/probe/` and the probe parts of the harness; keep the spike tests that use only `phoenix-cpi` through hgrid later, otherwise delete them

- [ ] **Step 1: Write `docs/spikes.md`.** One row per spike S1–S9: what was tested, the result, and what it means for the design.
- [ ] **Step 2: Gate.** If S1, S2 or S3 failed, **stop**. Report the finding to the user with the options from the spec (for example: S1 failing means plain limit orders plus a check against the mark price). Don't start Phase 2 until the user decides. Otherwise, fold the details into the docs:
  - Orders per transaction for the relayer, from S8.
  - Whether `create_grid` splits into `prepare_child` + `create_grid` on a child's first use, from S8. If it must split, add `prepare_child(child_index)` (owner): register, conditional account, sync, and set the `children_registered` bit. `create_grid` then requires the bit set.
  - The position read location, from S7.
  - Conditional order sizing, from S9.
- [ ] **Step 3: Commit** `docs: spike findings`

---

# Phase 2: Program

### Task 6: State, errors, config and admin instructions

**Files:**
- Create: `programs/hgrid/src/{constants.rs,error.rs,events.rs}`, `state/{mod.rs,config.rs,user.rs,grid.rs}`, `instructions/{mod.rs,admin.rs}`
- Test: `tests/phoenix/tests/config.rs`

**Interfaces:**
- State (`#[account]`, fields exactly as in `docs/accounts.md`; `#[derive(InitSpace)]`):
  - `ProtocolConfig`
  - `UserAccount`, with bitmaps as `u128`; bit `i` means child `i`
  - `Grid`
- Enums (Borsh, `u8`):
  - `GridMode { Neutral, Long, Short }`
  - `GridStatus { Running, Halted, Stopped }`
  - `HaltReason { None, StopFired, Liquidated, Other }`
  - `Side { Bid, Ask }`
- `pub mod pause { pub const NEW_GRIDS: u8 = 1; pub const PLACE: u8 = 2; }`
- `HgridError`: `Unauthorized, NotRelayer, Paused, FeeTooHigh, NoPendingAdmin, InvalidGridParams, InvalidChildIndex, ChildInUse, ChildNotEmpty, GridNotRunning, GridNotStopped, GridStopped, LevelOutOfRange, PositionBandExceeded, PositionNotFlat, OpenGridsRemain, TraderNotEmpty, InvalidPhoenixAccount, InvalidFlightAccount, OpeningNotFilled`
- Instructions:
  - `initialize_config(args: InitConfigArgs { admin, relayers: [Pubkey; 4], fee_bps: u16, flight_builder_authority, flight_builder_state, flight_builder_trader })`: the signer must be the program's upgrade authority (pass `program` and `program_data`)
  - `update_config(args: UpdateConfigArgs { fee_bps: Option<u16>, relayers: Option<[Pubkey; 4]>, flight_builder_authority: Option<Pubkey>, flight_builder_state: Option<Pubkey>, flight_builder_trader: Option<Pubkey>, paused: Option<u8> })`: admin only
  - `propose_admin(new_admin: Pubkey)` (admin)
  - `accept_admin()` (signer == `pending_admin`)
- `ProtocolConfig::is_relayer(&self, key: &Pubkey) -> bool`. A default key never matches.
- Events: `ConfigUpdated { fee_bps, paused }`, `AdminTransferred { admin }`

- [ ] **Step 1: Write the failing tests.**
  - `initialize_config_by_upgrade_authority`; `initialize_config_rejects_other_signer`.
  - `fee_above_max_rejected` (`MAX_FEE_BPS + 1` gives `FeeTooHigh`, in both init and update).
  - `update_config_admin_only` (`Unauthorized`).
  - `admin_two_step` (propose, then a wrong signer accepting gives `Unauthorized`, then the right one; `accept_admin` with none pending gives `NoPendingAdmin`).
  - `is_relayer_ignores_empty_slots` (unit test in `state/config.rs`).
  LiteSVM's `add_program` loads programs as non-upgradeable, so these tests need hgrid under the
  upgradeable loader. In `HgridHarness::new`, write the `Program` and `ProgramData` accounts (upgrade
  authority = the harness's `admin` keypair) instead of loading through the fixture.
- [ ] **Step 2: Run** `anchor build && cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test --test config` and `cargo test -p hgrid --lib`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run again.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: protocol config and admin`

### Task 7: User account and funds

**Files:**
- Create: `programs/hgrid/src/instructions/{user.rs,funds.rs}`
- Test: `tests/phoenix/tests/funds.rs`

**Interfaces:**
- Consumes: `PhoenixCpi::{register_trader, deposit_funds, withdraw_funds}`, `ember` wrap/unwrap (Task 1); `UserAccount` (Task 6)
- Instructions (all signed by `owner`):
  - `init_user()`: creates `UserAccount` and its USDC and canonical ATAs; `register_trader(sub 0, 32)` only when the cross trader's data is empty, otherwise checks `Trader::load(..).authority == user_account`
  - `deposit(amount: u64)`
  - `withdraw(amount: u64)`
  - `claim_withdrawal()`
  - `close_user()`: requires `open_grids == 0` (`OpenGridsRemain`) and a cross trader with no collateral, no positions and no queued withdrawal (`TraderNotEmpty`); closes the ATAs and the UserAccount
- Events: `UserInitialized { owner }`, `Deposited { owner, amount }`, `Withdrawn { owner, amount, queued: bool }`, `WithdrawalClaimed { owner, amount }`

- [ ] **Step 1: Write the failing tests.**
  - `init_user_registers_cross_trader` (the cross trader exists, `max_positions == 32`, authority = the UserAccount).
  - `deposit_then_withdraw_round_trip` (the owner's USDC returns, less nothing).
  - **Review Focus 5:** `queued_withdrawal_then_claim`. Use the vault harness's withdraw-budget technique (`set_withdraw_budget`) to force the queue: `withdraw` emits `queued: true`, the delivered canonical tokens come later, `claim_withdrawal` ends with the owner's USDC up by the amount.
  - `close_user_requires_empty` (with collateral gives `TraderNotEmpty`).
  - `reinit_after_close_reuses_trader` (`close_user` then `init_user` succeeds, same trader address, no second registration).
  - `deposit_by_non_owner_rejected`.
- [ ] **Step 2: Run** `cargo test --test funds`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run again.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: user account, deposit and withdraw`

### Task 8: Grid math and `create_grid`

**Files:**
- Create: `programs/hgrid/src/grid_math.rs`, `instructions/create_grid.rs`
- Test: unit tests in `grid_math.rs`; `tests/phoenix/tests/create_grid.rs`

**Interfaces:**
- `grid_math` (pure; returns `Result<_, HgridError>`):
  - `validate_params(levels: u16, lower: u64, step: u64, size: u64, start: u16) -> Result<()>`: requires `levels ≥ 2`, `step > 0`, `size > 0`, `start ≤ levels`, and `lower + levels × step` must not overflow; otherwise `InvalidGridParams`
  - `level_price(lower: u64, step: u64, levels: u16, level: u16) -> Result<u64>`: `LevelOutOfRange` when `level > levels`
  - `band(mode, levels, start, size) -> (u64 /*max_long*/, u64 /*max_short*/)`, per the table in accounts.md
  - `opening(mode, levels, start, size) -> Option<(Side, u64)>`: Long `(Bid, size × (levels − start))`, Short `(Ask, size × start)`, `None` for Neutral or a zero size
  - `band_allows(position: i64, side: Side, size: u64, max_long: u64, max_short: u64) -> bool`
- `create_grid(args: CreateGridArgs { child_index: u8, margin_amount: u64, mode: GridMode, lower_ticks: u64, step_ticks: u64, levels: u16, size_lots: u64, start_level: u16, open_worst_price_ticks: u64, stop_loss_ticks: u64, take_profit_ticks: u64 })`. Owner-signed. Steps 1–7 of lifecycle.md § `create_grid`, adjusted by Task 5. Takes `FlightAccounts` checked against `ProtocolConfig`. The conditional-orders capacity is 1.
- Event: `GridCreated { user, grid, child_index, orderbook, mode, levels, size_lots, fee_bps, open_base_lots, open_quote_lots }`

- [ ] **Step 1: Write the failing unit tests.**
  - `band_neutral_long_short`: for `levels = 10, start = 5, size = 100`, Neutral is `(500, 500)`, Long `(1000, 0)`, Short `(0, 1000)`.
  - `opening_long_short`: Long gives `Some((Bid, 500))`, Short gives `Some((Ask, 500))`.
  - **Review Focus 2:** `opening_at_edge_is_none`: Long with `start = 10` and Short with `start = 0` both give `None`.
  - `level_price_bounds`: level 10 is fine, level 11 gives `LevelOutOfRange`.
  - `validate_rejects`: `levels = 1`, `step = 0`, `start > levels`, and an overflowing top price.
  - `band_allows_edges`: exactly at the cap is allowed; one lot past it isn't.
- [ ] **Step 2: Write the failing integration tests.**
  - `create_neutral_grid_funds_child`:
    - The child is registered and synced, with collateral == `margin_amount` quote lots.
    - The Grid's fields equal the args, with `fee_bps` copied, `status Running`, the band from `band()`.
    - `children_registered` and `children_in_use` have bit 1 set; `open_grids == 1`.
  - `create_long_grid_opens_position`: the child's position is `+size × (n − e)`; `open_quote_lots > 0`; the builder fee went up (the direct path).
  - `opening_not_filled_creates_nothing`: a worst price below the ask fails the transaction. No Grid, no transfer, child bit unset.
  - **Review Focus 2:** `long_at_top_creates_without_opening`.
  - `child_in_use_rejected` (`ChildInUse`); `child_index_0_or_101_rejected` (`InvalidChildIndex`); `paused_new_grids_rejected` (`Paused`).
  - `stops_placed_on_child`: a conditional order exists with the given triggers.
- [ ] **Step 3: Run** `cargo test -p hgrid --lib grid_math` and `cargo test --test create_grid`. Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run again.** Expected: PASS.
- [ ] **Step 6: Commit** `feat: grid math and create_grid with isolated child, opening and stops`

### Task 9: Relayer instructions

**Files:**
- Create: `programs/hgrid/src/instructions/relayer.rs`
- Test: `tests/phoenix/tests/relayer.rs`

**Interfaces:**
- Consumes: `grid_math::{level_price, band_allows}`, `phoenix_cpi::trader_position`, `flight::proxy_with_fee_override`, `PhoenixCpi::cancel_orders`
- `place_orders(orders: Vec<PlaceOrder { level: u16, side: Side }>)`: checks 1–6 of lifecycle.md § `place_orders`. The maximum length per call comes from S8; reject longer with `InvalidGridParams`.
- `cancel_orders(mode: CancelArg { All, ById(Vec<PhoenixCancelId>) })`: the grid must not be `Stopped` (`GridStopped`)
- `halt_grid(reason: HaltReason)`: the grid must be `Running`
- All three require `config.is_relayer(signer)` (`NotRelayer`).
- Events: `OrdersPlaced { grid, levels: Vec<u16> }`, `GridHalted { grid, reason }`

- [ ] **Step 1: Write the failing tests.**
  - `place_neutral_ladder`: on a Neutral grid (n = 10, e = 5), place buys at 0–4 and sells at 6–10 in batches. Each order rests at `level_price`, size `size_lots`, `client_order_id == level`.
  - `fill_and_counter`: taker fills the buy at level 4; the relayer places the sell at level 5; it rests. The builder's pending fee rises as S1 found.
  - **Review Focus 4:**
    - `level_above_n_rejected` (`LevelOutOfRange`)
    - `crossing_order_rejected` (a sell at a level below the market fails in Phoenix, nothing rests)
    - `band_exceeded_rejected`: on a Long grid with position `+size × n`, a further buy gives `PositionBandExceeded`
  - `non_relayer_rejected` (`NotRelayer`); `paused_place_rejected` (`Paused`); `halted_grid_place_rejected` (`GridNotRunning`).
  - `halt_cancels_all`: after `halt_grid(StopFired)` the child has no resting orders and the status is `Halted`.
  - **Review Focus 1:** `liquidated_child_reused_clean`:
    1. Grid on child 1 with a thin margin.
    2. Move the price to liquidate the child. Use the fixture's liquidation path, or skip with a recorded reason if the fixture has none.
    3. `halt_grid(Liquidated)`, `stop_grid`, `close_grid`: the remaining collateral is back in the cross account.
    4. `create_grid` on child 1 again: position 0, collateral == the new margin.

    This test needs Task 10's instructions; mark it `#[ignore]` until Task 10, and un-ignore it there.
- [ ] **Step 2: Run** `cargo test --test relayer`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run again.** Expected: PASS (except the ignored test).
- [ ] **Step 5: Commit** `feat: relayer place, cancel and halt`

### Task 10: Owner grid instructions and exit

**Files:**
- Create: `programs/hgrid/src/instructions/owner_grid.rs`
- Test: `tests/phoenix/tests/exit.rs`; un-ignore `liquidated_child_reused_clean` in `relayer.rs`

**Interfaces:**
- `add_margin(amount: u64)`: the grid must be `Running | Halted`; `transfer_collateral` cross → child; `margin_quote_lots += amount`
- `set_stops(stop_loss_ticks: u64, take_profit_ticks: u64)`: the grid must be `Running`; cancels the existing conditional order if `conditional_order_index != 255`, then places the new one (or none if both are 0)
- `stop_grid()`: the grid must be `Running | Halted`; `cancel_all` on the child, cancels the conditional order, status `Stopped`
- `close_position(lots: u64, worst_price_ticks: u64)`: the grid must be `Stopped` (`GridNotStopped`); Flight-proxied IOC, reduce-only, on the side opposite the child's position
- `close_grid()`: the grid must be `Stopped`; the child's position is 0 (`PositionNotFlat`); `transfer_collateral_child_to_parent`; clears the `children_in_use` bit; `open_grids − 1`; closes the Grid to the owner
- Events: `MarginAdded`, `StopsSet`, `GridStopped`, `PositionClosed { base_lots, quote_lots }`, `GridClosed { child_index, swept_quote_lots }`

- [ ] **Step 1: Write the failing tests.**
  - `full_exit_without_relayer`: Long grid with resting orders; then `stop_grid`, `close_position`, `close_grid`, `withdraw`. No relayer signer appears; the owner's USDC is back, less fees and PnL; the child bit is cleared.
  - **Review Focus 3:** `exit_while_paused`: the same sequence with `paused = NEW_GRIDS | PLACE` succeeds.
  - `close_grid_with_position_rejected` (`PositionNotFlat`); `close_position_on_running_rejected` (`GridNotStopped`).
  - `add_margin_moves_collateral`; `set_stops_replaces_order`.
  - `other_owner_rejected` on each instruction (`Unauthorized`).
- [ ] **Step 2: Run** `cargo test --test exit --test relayer`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run again.** Expected: PASS, including `liquidated_child_reused_clean`.
- [ ] **Step 5: Commit** `feat: owner grid controls and exit`

### Task 11: Full cycle and docs sync

**Files:**
- Test: `tests/phoenix/tests/full_cycle.rs`
- Modify: `docs/accounts.md`, `docs/lifecycle.md` (to match the code: instruction names, any `prepare_child` split, the orders-per-call limit, error names), `README.md` (create: build, test command, env vars)

- [ ] **Step 1: Write the test** `two_users_three_grids`.
  - User A runs a Neutral and a Long grid on SOL (children 1 and 2); user B runs a Short grid on ETH.
  - The relayer lays the ladders; fills on each grid produce counter orders.
  - A's Long grid hits its stop-loss: halt, stop, close.
  - A creates a new grid on child 2 (reuse).
  - Everyone exits.
  - Asserts:
    - Each child's position stays inside its band after every relayer call.
    - The builder trader's fee earnings are > 0.
    - Every cross account ends empty after withdrawal.
    - The Grid and UserAccount rent comes back.
- [ ] **Step 2: Run the whole suite:** `anchor build && cd tests/phoenix && PHOENIX_MAINNET_BPF_PROGRAMS=1 cargo test` and `cargo test -p hgrid -p phoenix-cpi`. Expected: all PASS.
- [ ] **Step 3: Update the docs** where the code diverged. Every instruction, account field and error name in the docs must match the program.
- [ ] **Step 4: Commit** `test: full cycle; docs: sync with program`
