# Phase 1 spikes: findings

Date: 2026-12-03. Plan: [superpowers/plans/2026-12-03-hgrid-program.md](superpowers/plans/2026-12-03-hgrid-program.md),
Phase 1 (Tasks 1–5). Spec: [superpowers/specs/2026-12-03-hgrid-program-design.md](superpowers/specs/2026-12-03-hgrid-program-design.md#to-verify-first).

## How they were run

- A throwaway Anchor 1.2 program, `probe`, drove Phoenix through the new `crates/phoenix-cpi`. Every
  instruction signed as the PDA `["probe", owner]`, the trader authority of a cross account
  (subaccount 0) and isolated children.
- It ran in LiteSVM 0.16 on the Rise fixture (`phoenix-rise-litesvm-test` 0.6.5) with the **mainnet**
  Phoenix Eternal, Ember, Hawkeye and Flight binaries (`PHOENIX_MAINNET_BPF_PROGRAMS=1`, fetched on
  2026-12-03 from the public RPC).
- Flight was initialized with a 100 bps global cap. The fixture actor `taker1` was registered as the
  builder at 5 bps, and `taker0` was the taker crossing the book.
- Market: SOL at $150. 1 lot = 0.01 SOL, 1 tick = $0.001, 1 quote lot = 1 USDC atom.
- The probe and its tests were deleted in Task 5. They are in commits `4f685e2` (probe and harness),
  `7e574a0` (child spikes) and `e7aed52` (Flight spikes). `git checkout e7aed52 -- programs/probe tests/phoenix`
  brings them back to re-run a spike.
- The spike tests pin what the binaries do, so they pass. Where that differs from what the design
  expected, the test says so in a comment, and this file records it.

## Results

| # | Spike | Result | Finding | What it means for the design |
|---|---|---|---|---|
| S1 | Flight charges post-only resting fills | **FAIL** (on chain) | A post-only order sent through `proxy_instruction_with_fee_override(5)` is accepted and rests (posted 100 lots). A taker then fills it, and **nothing is charged for the builder**: the child pays only Phoenix's maker fee (7,495 quote lots on $149.90, which is 0.5 bps), the builder trader's collateral doesn't move, and the builder-state account is byte-identical. The child's next settlement changes none of this. A plain (not post-only) limit order that rests and fills later behaves the same. Flight only charges what fills **inside its own call**: after the inner order, it moves the fee with a Phoenix `transfer_collateral` from the trader account to the builder trader ("Found trade amount …, collected fee: …"). No pending or T+1 balance shows up anywhere on chain. An off-chain T+1 payout keyed on the proxy transaction can't be seen from LiteSVM, so only Phoenix can confirm or rule it out. | The fee model (D) as written collects nothing on a grid's maker fills, which is nearly all of its volume. Only the opening IOC and `close_position` would pay. **Gate: stop.** Falling back to plain limit orders doesn't help: resting limit fills aren't charged either. Options for the user: (1) ask Phoenix whether Flight-proxied maker fills are billed off chain, T+1, and how they're attributed; (2) charge in the program from position changes (the S7 read is exact after a settle); (3) let the relayer report fills, capped by notional (B). |
| S2 | Flight accepts a CPI with the PDA as trader wallet | **PASS**, with a caveat | Flight accepts the probe's CPI with the PDA as `trader_wallet` and a child as the trader account. The PDA's signature, carried on the inner instruction's trader meta, reaches Phoenix. Overrides measured on a 1 SOL IOC: `0` accepted, nothing charged. `5` accepted, 75,276. `20` (above the builder's registered 5) accepted, 301,105. `100` (= the global cap) accepted, 1,505,526. `101` and `10,000` are rejected ("Fee override exceeds global state max fee cap", `InvalidInstructionData`). `None` (plain `proxy_instruction`) charges the registered 5 bps. The fee base is the quote the taker paid, **Phoenix's taker fee included**, rounded down: `floor((notional + 3.5 bps) × bps / 10,000)`. **Caveat:** Flight's fee transfer out of the child is a regular `transfer_collateral`, which Phoenix blocks for the deposit cooldown after collateral last came in (`WithdrawDepositCooldownActive`; 150 slots in the fixture, the mainnet value is unknown). A child funded in the same transaction can't pay a fee yet. With fee 0 the same IOC goes through, and after 151 slots the fee is collected. | The override is fully under hgrid's control, up to Flight's global cap. `MAX_FEE_BPS` must stay ≤ that cap (100 bps in the fixture; read the mainnet value from Flight's global state). The cooldown breaks `create_grid` as written: fund the child and run the opening IOC with a fee, atomically. It also blocks `close_position` for a while after `add_margin`. |
| S3 | Isolated children through CPI | **PASS**, with caveats | The PDA signs `register_trader` for subaccount 1 with `max_positions = 1` (280 bytes, 2,839,680 lamports), plus `sync_parent_to_child` ("Synced fee tier for child trader"), `transfer_collateral` cross → child, and `transfer_collateral_child_to_parent`. Collateral moves exactly. In the fixture a child comes out of registration with the cross account's capability flags (62), and collateral moves into it before any sync. Sweep preconditions: on a child with a resting order or an open position, the sweep **succeeds without moving anything**. Phoenix logs "check_if_should_idempotent_fail … skipping transfer because the source trader has open orders: true, positions: false" and leaves the collateral in the child. After a cancel the sweep goes through. A stranger signing as `trader` gets `IncorrectAuthority`. New traders get preference bit 1 (`disable_position_authority_swap`); bit 0 (`disable_collateral_sweep`) stays off. | The design holds. `close_grid` must check the child's collateral is 0 **after** the sweep, because a skipped sweep doesn't fail. Phoenix 0.6.5 also lists `close_trader_account`, which the docs say doesn't exist ("Phoenix can't close one"). Untested; worth a look for rent. |
| S4 | Call depth | **PASS** | probe [1] → Flight [2] → Phoenix [3] → Phoenix's log self-CPI [4], and the same depth for Flight's fee transfer. Phoenix doesn't call Hawkeye on an IOC: no Hawkeye invoke, with or without the account passed. The direct Flight IOC with fee costs 128,418 CU. | hgrid's IOC paths fit, and Solana's limit of 5 leaves one level spare. The Hawkeye account isn't needed for IOCs. |
| S5 | Onboarding of a PDA trader | **PASS** (fixture) | In the fixture, `register_trader` through CPI gives the PDA's cross account flags 62: place limit, place market, risk-increase, deposit, withdraw. Deposits, post-only orders, IOCs and transfers all work without an onboarding step. Placing an order sets bit 0 ("hot"); `cancel_all` clears it. Post-only directly on Phoenix: 59,061 CU (cross), 59,798 CU (child). | Nothing for hgrid to do in the fixture. **Open:** whether mainnet's global configuration grants these flags at registration, or only after Phoenix's onboarding (and whether Flight's "onboarding allowance" covers a PDA). The fixture can't tell. The harness has `enable_capabilities` (the fixture's admin replay) for when it matters. |
| S6 | Return data through Flight | **PARTIAL** | With fee 0, the caller reads Phoenix's 64-byte fill summary from the Phoenix program id (`base_lots_filled = 100`). Flight re-returns Phoenix's data when it doesn't transfer. **With a fee, the caller sees no return data**: Flight's `transfer_collateral` CPI comes last and sets none. After a taker fill the child's position entry is current: `base_lot_position = 100`, `virtual_quote_lot_position = −150,500,000`, the notional before fees. | `create_grid` can't read `open_base_lots` and `open_quote_lots` from return data. Read the child's position entry after the IOC instead: base lots, and the entry's virtual quote lots. Both are exact for a taker fill. |
| S7 | Reading the child's position | **PARTIAL**: lives in the trader account, but lags | The position lives in the child's trader account: position map `len` at 224, 40-byte entries from 240, `{asset_id u64, base_lot_position i64, virtual_quote_lot_position i64, …}`. A **maker fill doesn't reach it at match time**: after a taker fills the child's resting bid, the entry still says 0 and the collateral is unchanged. The fill sits in Phoenix's active-trader state until the next Phoenix instruction on that trader, which settles it (position 100, collateral −7,495 maker fee). A read placed after any Phoenix CPI on the child in the same transaction sees the fill. `phoenix_cpi::trader_position` costs 1,048 CU. | `place_orders`' band check must read the position **after** a Phoenix CPI on the child in that instruction, not before. For example: place the order, then read and check the band, and the transaction reverts if it fails. Or do a cheap settling call first. `trader_position` reads the trader account (implemented, unit-tested). |
| S8 | Compute | **PASS** | One post-only order through Flight in one probe instruction: 98,308–99,995 CU. In one instruction: 2 orders 172,470 CU, 3 orders 256,059, 4 orders 340,775, 5 orders 426,958, 6 orders 514,948, so about 85k CU per extra order. Transaction size grows 17 bytes per order (793 → 861 bytes). A child's first use (`register_child + create_conditional(2) + sync + transfer + ioc_via_flight + place_conditional`) in one transaction: 233,292 CU and 1,026 bytes with fee 0. With fee 5 the same transaction fails on the S2 deposit cooldown; the fee transfer would add about 28k CU. | `place_orders`: about 85k CU per order, so 1.4M CU fits about 15. A cap of 12 per call leaves room for hgrid's own checks. `create_grid` fits one transaction by CU and size, so there's no `prepare_child` split for compute. The S2 cooldown is what may force a split, or a fee-free opening. |
| S9 | Position conditional orders on a child | **PARTIAL** | Placing one on a **flat** child fails with `StopLossNoPosition: A stop loss requires an open position`. Capacity 1 is full from the start (slot 0 is reserved; orders start at index 1), so the first order grows the account from 208 to 3,792 bytes (27,283,200 lamports) at the payer's expense. Capacity 2 holds one order in 320 bytes (3,118,080 lamports). `create_conditional_orders_account`: 22,606 CU; placing: 38,826 CU. Nothing fires on its own when the mark crosses the trigger. It takes `execute_conditional_orders`, signed by the **market authority** (a Phoenix keeper; a stranger is rejected). Its layout was reverse-engineered; see `execute_conditional_ix` in the harness. Executed, a `Percent(100)` stop closed the position as it stood at execution (150 lots, though the stop was placed at 100). The child's resting orders **survive** the stop. Execution: 58,513 CU. | Neutral grids can't get a stop at `create_grid` (flat), and neither can Long/Short grids whose opening is skipped at the edge. Stops need another moment: after the first fill, or never. Size them `Percent(100)`. Create the account with capacity 2, not 1. Resting grid orders outlive a fired stop, so `halt_grid` cancelling them matters, and there's a window in which they can refill. The rent of the conditional-orders account is 3,118,080 lamports. |

Side measurements: cross account with 32 positions is 1,520 bytes, 11,470,080 lamports. Rent is
6,960 lamports per byte (LiteSVM uses mainnet rent), not the 5,080 in accounts.md. `register_trader`
for a child costs 20,208 CU, sync 16,228, transfer 33,631, sweep 32,683. Phoenix's SDK lists
`place_position_conditional_order` as routable through Flight (untested).

## Gate

**S1 failed, so Phase 2 doesn't start.** Per the plan, the design docs aren't changed beyond this
file. The decision on the fee model goes back to the user, together with the S2 deposit-cooldown
caveat (it affects any Flight fee charged right after funding a child) and the S6/S7/S9 detail
changes listed above.

## Deviations from the plan

- **Toolchain:** `tests/phoenix` has its own `rust-toolchain.toml` on `stable` (1.93.1). LiteSVM
  0.16's `solana-syscalls` 4.2 needs Rust ≥ 1.93. The programs stay on 1.89.
- **Versions:** `phoenix-rise-{accounts,math,types}` are pinned to `=0.6.5`. Later 0.6.x releases
  break the fixture's `phoenix-rise-api` 0.6.5. `anchor-lang = "1.2.0"` resolves to 1.2.2.
- **Encoding tests:** they were written together with the encodings, so the "fails before Step 2"
  run never happened. rise-ix has no post-only builder (its limit builder always sends `Limit`),
  so the test serializes rise-ix's `OrderPacket::post_only` onto the limit order's accounts.
- **phoenix-cpi API:**
  - A pure `ix` module builds every instruction from keys, so encodings can be compared off chain;
    `PhoenixCpi` wraps it.
  - `transfer_collateral` and `transfer_collateral_child_to_parent` also take `perp_asset_map`.
  - `flight::proxy` takes `Option<u64>`, and `proxy_with_fee_override` wraps it.
  - `Trader` also carries `max_positions` and `trader_preference_bits`.
  - Errors use `#[error_code(offset = 7000)]`.
  - `FLIGHT_GLOBAL_STATE` is a constant (checked against rise-ix).
  - The Flight proxy's `trader_wallet` meta is read-only, as in rise-ix, not a signer as the plan
    wrote it. The signature travels on the inner instruction's trader meta.
- **Harness:**
  - The fixture keeps its keypairs, so wallets are fixture signers addressed by seed; `owner()`
    returned an `Owner { seed, key, authority, cross }` instead of a `Keypair`.
  - Builder actor `taker1`, taker `taker0`.
  - USDC was minted straight into the PDA's ATA before `deposit`.
- **Probe:**
  - `place_via_flight` took `post_only` and an `Option` fee.
  - `place_many_via_flight` was added for S8, and a `mode` argument on `read_position` gives a CU
    baseline.
  - `place_conditional` took both triggers and the trade side.
- **Spike tests:** they assert observed behaviour, as described above, and S9 creates the
  conditional account with capacity 2.
- **Task 5:** every spike test used the probe, so all were deleted with it. Kept: `crates/phoenix-cpi`
  (with `trader_position` implemented), `tests/phoenix/tests/encoding.rs`, and the probe-free
  harness: fixture boot, mainnet USDC, the Flight builder, the taker, price moves, the
  trader/position readers, `warp`, `execute_conditional_ix` and `enable_capabilities`. A
  `harness.rs` smoke test was added.
