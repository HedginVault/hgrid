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
| S1 | Flight charges post-only resting fills | **FAIL** (on chain); gate **resolved**, see [Mainnet evidence](#mainnet-evidence-on-flight-maker-fills) | A post-only order sent through `proxy_instruction_with_fee_override(5)` is accepted and rests (posted 100 lots). A taker then fills it, and **nothing is charged for the builder**: the child pays only Phoenix's maker fee (7,495 quote lots on $149.90, which is 0.5 bps), the builder trader's collateral doesn't move, and the builder-state account is byte-identical. The child's next settlement changes none of this. A plain (not post-only) limit order that rests and fills later behaves the same. Flight only charges what fills **inside its own call**: after the inner order, it moves the fee with a Phoenix `transfer_collateral` from the trader account to the builder trader ("Found trade amount …, collected fee: …"). No pending or T+1 balance shows up anywhere on chain. An off-chain T+1 payout keyed on the proxy transaction can't be seen from LiteSVM, so only Phoenix can confirm or rule it out. | The fee model (D) as written collects nothing on a grid's maker fills, which is nearly all of its volume. Only the opening IOC and `close_position` would pay. **Gate: stop.** Falling back to plain limit orders doesn't help: resting limit fills aren't charged either. Options for the user: (1) ask Phoenix whether Flight-proxied maker fills are billed off chain, T+1, and how they're attributed; (2) charge in the program from position changes (the S7 read is exact after a settle); (3) let the relayer report fills, capped by notional (B). |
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

**S1 failed on chain, and the gate is now resolved** (2026-12-03): the user kept the Flight fee
design (D) after the mainnet research below showed that resting fills are billed by Phoenix's
backend as pending builder payments, which LiteSVM can't see. Phase 2 goes ahead with these
design changes, folded into the spec, accounts.md and lifecycle.md:

- Relayer orders are plain **limit** orders (not post-only): price = level price, size =
  `size_lots`, `client_order_id = level`, self-trade `CancelProvide` (what the vault app sends
  for limit orders), through `proxy_instruction_with_fee_override(grid.fee_bps)`. That is the
  order type Phoenix documents as billed on the pending path.
- `place_orders` takes at most 12 orders (S8) and checks the band on the position read **after**
  each order's CPI (S7); a breach reverts the transaction.
- `create_grid` opens through Flight with fee override **0** (S2 cooldown) and reads the opening
  from the child's position entry (S6). No `prepare_child` split (S8).
- Stops are stored on the Grid and placed only on a non-flat child (S9): at `create_grid` after
  an opening, by the owner's `set_stops`, or by the relayer's `arm_stops` (stored prices only).
  Conditional-orders accounts have capacity 2.
- `close_grid` cancels all, sweeps, and requires the child's collateral to be 0 (S3).

## Mainnet evidence on Flight maker fills

Gathered after the gate, from mainnet transactions and Phoenix's docs:

- **Flight charges on chain only what fills inside its proxied call.** Of 300 sampled mainnet
  Flight transactions (309 proxy calls), 233 logged `Found trade amount N, collected fee: N`,
  always 5 bps of the in-transaction fill. The 76 whose order rested logged only
  `Phoenix Flight: Proxy`. This matches S1.
- **Resting (maker) fills are billed by Phoenix's backend.** docs.phoenix.trade/builder-codes.md:
  "Limit order | The portion that rests and fills later | Pending", and "Phoenix collects the fee
  together with the exchange fee when the order fills, then sends it to your builder authority as
  a pending payment… T+1… You must claim a pending payment before you can withdraw it". The claim
  is Phoenix `AcceptEscrowRequest` (SDK `buildAcceptEscrowRequest`). Mainnet holds 5,897 Phoenix
  escrow accounts, and the operator key `3YEzhoty9QzpeMrP1stVVmTjJw4Ef3druJK29X4Bk7FH` creates
  escrow requests hourly.
- Flight's TypeScript README says "Post-only orders remain native Phoenix instructions", so only
  plain limit orders are the documented pending path. hgrid's relayer orders are plain limits.
- **Not verifiable locally:** the exact maker amounts and who funds them (the child's collateral
  at match time, or Phoenix's exchange fee share). The first mainnet claims will show.
- **Ops:** the protocol's builder authority must claim each escrow payment (`AcceptEscrowRequest`)
  before it can withdraw it. That is off-program work for the protocol's operations.

### Mainnet parameters read by RPC (2026-12-03)

- **Phoenix deposit cooldown: 0 slots.** `deposit_cooldown_period_in_slots` at offset 512 of the
  global configuration `2zskx2iy…` (the fixture's `setWithdrawCooldown` writes 150 there). So
  the S2 caveat doesn't bite on mainnet today, but Phoenix can raise it at any time; hgrid's
  fee-0 opening doesn't depend on it.
- **Flight global max fee cap: 10 bps.** The `u64` at offset 104 of Flight's global state
  `8nccjm9j…` (the fixture's `init_flight(100)` writes 100 there). hgrid's `MAX_FEE_BPS` is
  therefore **10**: an override above the cap fails every order (S2).

### Onboarding of a PDA trader on mainnet (S5, still open)

- Phoenix onboarding is a capability update, `SetTraderCapabilitiesDelegated` (rise-ix
  `create_onboard_trader_delegated_ix`), signed by a **delegated authority** holding a
  "Trader onboarding" permission account, not by the trader. The trader's authority doesn't sign.
- Flight's mainnet binary has `OnboardTrader` ("Phoenix Flight: Onboard Trader"): it spends the
  builder's onboarding budget ("Builder has no onboarding budget remaining") and must be signed by
  the builder's **onboarder signer** (`SetOnboarderSigner`, "Onboarder signer key mismatch"). Its
  account list isn't in rise-ix 0.6.5 and wasn't decoded.
- Consequence: hgrid doesn't need to CPI it. `init_user` does a plain `register_trader`. If
  mainnet registers traders without the trading flags, the **fallback** is off-program: the
  protocol's onboarder signer calls Flight `OnboardTrader` for each new cross account (a child
  gets its flags from `sync_parent_to_child` in `create_grid`). Setting the onboarder signer to an
  hgrid PDA would also allow a CPI from `init_user`, if ever wanted. Check the flags of the first
  mainnet cross account (`Trader.flags`, 62 = ready) before launch.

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

## Phase 2 notes (program build)

- **Heap.** Each Flight-proxied order allocates and Solana's bump heap never frees, so the default
  32 KiB ran out after about six orders in one `place_orders` ("memory allocation failed"). hgrid
  ships its own allocator (`programs/hgrid/src/heap.rs`, feature `custom-heap`, on by default) that
  grows **upward** to 256 KiB: calls that fit in 32 KiB need nothing, larger relayer calls add
  ComputeBudget `RequestHeapFrame(262144)`. 12 orders: 977k CU.
- **Compute, measured in hgrid:** `create_grid` on a new child: Neutral 100k CU, Long 180k, Long
  with stops 211k (973-byte transaction); `place_orders` 5 orders 414k, 12 orders 977k.
- **`ChildInUse`** is defence in depth: Anchor's `init` of the live Grid PDA refuses first.
- **Stops:** the armed state is read from the conditional-orders account (slot 1 with capacity 2;
  a cancelled slot is reused, the account stays 320 bytes). The Grid stores no index. Stop IOCs use
  a worst price 10% past the trigger (`STOP_SLIPPAGE_BPS`).
- **Review Focus 1 (liquidation):** the fixture can't liquidate (rise-ix 0.6.5 has no builder for
  `liquidate_via_market_order`, and the fixture's markets set `max_liquidation_size_base_lots = 0`).
  `liquidated_child_reused_clean` stands in a keeper-executed stop that closes the position at a
  loss; the sweep returns the remainder and the reused child starts clean.
- **Not asserted on chain:** `client_order_id = level` (the orderbook account doesn't store it; it is
  set in `place_orders` and visible in Phoenix's fill events).
