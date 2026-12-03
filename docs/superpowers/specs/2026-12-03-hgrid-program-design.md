# hgrid: the grid trading program

Date: 2026-12-03
Status: design, approved in conversation; revised after the Phase 1 spikes ([docs/spikes.md](../../spikes.md)); program built in Phase 2.

How the program works is in two reference docs, which are part of this design:

- [docs/accounts.md](../../accounts.md): the accounts, their fields, seeds and who may change what.
- [docs/lifecycle.md](../../lifecycle.md): every instruction, its checks and CPIs, the fee path, and the
  flows from setup to exit.

This record keeps what they don't: why, what was weighed, and what must be verified first.

## Intent

The grid feature of the team's trading terminal, on chain. The program is a **facilitator**:
- A user's PDA is the authority of their Phoenix accounts.
- A protocol relayer submits the orders of the user's grids, and only those.
- The protocol earns a fee on the volume the grids trade, collected by Phoenix Flight.

It replaces the pilot's arrangement (`research/perps-grid`, `hedgin_grid`), where a Hedgin vault's
delegate can place **any** order.

Prior design this departs from:
`research/perps-grid/docs/superpowers/specs/2026-11-30-grid-product-design.md` (strict on-chain grid, fee
accrued by the program).

## Goals

- The owner creates, funds, stops and withdraws with their own wallet; no one else can move their funds.
- The relayer can only place limit orders on the grid's levels, at the grid's size, inside the grid's
  position band, and cancel them; and arm the grid's stored stops.
- Each grid's risk is contained to its own margin, in an isolated Phoenix child account.
- The owner can exit without the relayer, the app or the admin; pause never blocks exit.
- Light on compute: no settle, no mark read, no per-level state on the relayer's path.
- The protocol fee is charged on real filled volume, collected without program-side accounting.
- Neutral, Long and Short grids; Long and Short open their position at creation, atomically.

## Non-goals

- Manual trading from the user's accounts (grid-only).
- Deposit caps of any kind.
- Taking margin out of a running grid (stop and recreate).
- Geometric or custom levels; editing a running grid's parameters.
- On-chain margin check of a new grid (the app does it, as the pilot does).
- Open relaying; the relayer service itself (separate work, from `hedgin_grid`).

## Anti-goals

- Any relayer instruction that moves value, chooses a price, or chooses a size.
- An owner who can't exit because the relayer, the app or the admin is gone or paused.
- A grid half-built: a Long/Short grid whose opening didn't fill, or a position with no grid.
- A fee the relayer can inflate.
- One grid's loss reaching another grid or the user's free balance.

## Approaches and decisions

**How much the program constrains the relayer.**
- (A) strict: the program derives the empty level from a settled position and allows only the missing
  levels.
- (B) loose: the relayer is free inside the range.
- **Chosen: loose with light checks.** Level index instead of price, fixed size, and a band on the
  filled position from the mode, checked after the order (S7).
- Orders are plain limit orders, not post-only (revised after S1): only plain limits are on Phoenix's
  documented pending builder-fee path. A relayer sending the wrong side gets an immediate fill at the
  level price or better, pays the taker fee, and stays inside the band. Accepted.
- **Stacked resting orders at one level are an accepted risk.** Counting resting lots would need another
  read on the relayer's path, and one-order-per-level would need per-level state. Neither is worth it,
  because the damage is capped by the grid's isolated margin.

**How the fee measures volume.**
- (A) charge at placement: overcharges, and pays the protocol for churning orders.
- (B) the relayer reports fills, capped by notional placed: trust up to the cap.
- (C) the program works out volume from position changes: heavy, and it undercounts.
- (D) a Phoenix Flight builder fee.
- **Chosen: D.** Phoenix measures fills at match time and collects the fee itself, on maker fills too
  (the "pending" path, paid T+1). The program has no fee state.
- S1 showed no on-chain charge for a resting fill. Mainnet evidence (spikes.md § Mainnet evidence)
  shows maker fills of plain limit orders are billed off chain by Phoenix as pending escrow payments
  that the builder authority claims. **Kept D** (user decision, 2026-12-03).

**Phoenix account layout.**
- One cross account per user: shared margin, one grid per market, no isolated-only markets.
- One cross account per grid: costs ~0.0084 SOL each and never comes back.
- **Chosen: one cross account per user as the funding account, plus an isolated child (subaccounts
  1–100) per running grid.**
  - A child is 280 bytes (~0.0021 SOL), reused once empty, and its onboarding comes from the parent via
    `sync_parent_to_child`.
  - It contains each grid's loss and the relayer's worst case, allows several grids per market, and opens
    up the 13 isolated-only markets.
  - The cost: extra calls at creation (register, sync, transfer) and at close (sweep).

**Stops.**
- (A) Phoenix position conditional orders on the child.
- (B) the relayer triggers after reading the mark.
- **Chosen: A.** No extra power for the relayer and no compute for us. After a stop fires or the child is
  liquidated, the relayer only halts the grid (cancel all).
- Revised after S9: Phoenix refuses a stop on a flat position, so the prices are stored on the Grid and
  the stop is placed only once the child holds a position: at creation after an opening, by the owner's
  `set_stops`, or by the relayer's `arm_stops`, which can only place the stored prices, `Percent(100)`.
  Stops fire only through Phoenix's keeper (`execute_conditional_orders`), and the grid's resting
  orders survive a fired stop, so `halt_grid` matters.

**Long and Short opening.** The owner signs it inside `create_grid`: an IOC that fills all or nothing,
capped at the owner's worst price, sent through Flight with fee override 0 (a just-funded child can't
pay a Flight fee during Phoenix's deposit cooldown, S2). If it doesn't fill, nothing is created, so a grid
can't be half-built. This is the pilot's rule ("market order first, then the limit orders"), made atomic.

## Calls made in writing the docs (review these)

- `fee_bps` is copied onto each grid at creation; an admin change only affects new grids.
- Up to 4 relayer keys; two-step admin transfer; pause flags `NEW_GRIDS` and `PLACE`.
- The Grid PDA is seeded by child index (`["grid", user_account, [child_index]]`). The app picks the
  child; the program tracks children in two bitmaps on the UserAccount (registered, in use) and requires
  a reused child to be empty.
- `sync_parent_to_child` runs on every `grid_create`, not only on registration, so a reused child picks
  up the parent's current capabilities.
- `grid_add_margin` exists (cross → child); there is no partial margin removal, because Phoenix's sweep
  needs the child flat.
- `client_order_id = level`, so the relayer can map Phoenix orders back to levels.
- `grid_halt` cancels only and leaves the stop in place. A halted grid isn't resumed; the owner stops
  and closes it.
- `grid_close_position` is the owner's reduce-only IOC for leftovers. It goes through Flight, so it pays the
  builder fee like any fill.
- `user_close` leaves the Phoenix traders behind; `user_initialize` reuses them. Phoenix 0.6.5 lists
  `close_trader_account`, a possible future rent refund (untested, out of scope).
- The cross account is registered with 32 positions, Phoenix's minimum, since it holds none in hgrid's
  use.
- `MAX_FEE_BPS` is a constant in the program, at most Flight's global cap (10 bps on mainnet, read
  2026-12-03), so it is 10.

## To verify first

All nine were run in Phase 1; results in [docs/spikes.md](../../spikes.md). The S1 gate is resolved
(D kept). What stays open is listed under **Open items** below.


Each item is a small spike against a mainnet fork (LiteSVM with Phoenix and Flight dumped, as the Hedgin
vault's `tests/litesvm-phoenix` does), done before product code. They are ordered by how much depends on
them.

1. **Flight charges post-only resting fills.** Flight's README says "post-only orders remain native
   Phoenix instructions", yet the SDK routes `place_limit_order`, which carries post-only. If post-only
   orders through Flight are rejected or not charged, the grid must send plain limit orders and lose the
   post-only guard. That would bring back a check against the mark price.
2. **Flight accepts a CPI** from our program, with the UserAccount PDA as trader wallet and a child as the
   trader account, and the PDA's signature carries through to Phoenix. Also whether the override may
   differ from the builder's registered `fee_bps`.
3. **Isolated children through CPI.** The PDA can sign `register_trader` (isolated),
   `sync_parent_to_child`, `transfer_collateral` and `transfer_collateral_child_to_parent`. A synced child
   can trade without separate onboarding. And the sweep's exact preconditions.
4. **Call depth:** hgrid → Flight → Phoenix → Phoenix's own self-CPI for logs (and Hawkeye on IOC
   orders) has to fit Solana's limit on nested calls.
5. **Onboarding of the cross account:** whether a PDA-owned trader needs Phoenix's capability flags set,
   by whom, and whether Flight's "onboarding allowance" for builders covers it.
6. **Return data through Flight:** after the proxied IOC, the return data is still Phoenix's fill summary,
   needed for `open_base_lots` and `open_quote_lots`.
7. **Reading the child's position:** where it lives (trader account or active trader buffer), how much it
   trails unsettled fills, and what reading it costs.
8. **Compute:** CU of one `place_orders` order through Flight, which sets how many orders fit in a
   transaction; CU of `create_grid` with registration, sync, transfer, opening and stops, which may
   need splitting into two transactions on a child's first use.
9. **Position conditional orders on a child:** one can be placed on a flat position (Neutral at creation)
   and sized to the position at trigger time; what happens to resting orders when it fires; rent of the
   child's conditional-orders account.

## Open items

- **Maker-fill fee amounts on mainnet:** the pending path can't be observed locally; the first escrow
  claims show the amounts and who funds them.
- **Onboarding (S5):** whether mainnet gives a newly registered PDA trader its trading flags. Fallback:
  the protocol's Flight onboarder signer calls `OnboardTrader` off-program for each new cross account
  (spikes.md § Onboarding).
- **Ops:** the builder authority claims pending payments (Phoenix `AcceptEscrowRequest`) off-program.
- **Ops check:** Phoenix's deposit cooldown (0 slots on mainnet today) and Flight's global fee cap
  (10 bps) can change; `MAX_FEE_BPS` must follow the cap.

## Order of work

1. Spikes above. Item 1, 2 or 3 failing reshapes the design; others adjust details.
2. Program: config, user, deposit and withdraw, `create_grid` with child, opening and stops, relayer
   instructions, owner exit. Tests in LiteSVM against the dumped Phoenix and Flight programs.
3. Relayer service changes in `hedgin_grid` (subscribe to Grid accounts, trade per child, send
   `place_orders`).
4. App: the owner's side.
5. Audit.
