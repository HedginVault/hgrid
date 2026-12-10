# hgrid instructions and lifecycle

What each instruction does, who signs it, what it checks and what it calls on Phoenix and Flight; then
how a grid lives from setup to exit. The accounts are described in [accounts.md](accounts.md).

## Who does what

| Party | Holds | Signs |
|---|---|---|
| **Owner** | their wallet | `user_initialize`, `user_deposit`, `user_withdraw`, `user_claim_withdrawal`, `grid_create`, `grid_add_margin`, `grid_set_stops`, `grid_stop`, `grid_close_position`, `grid_close`, `user_close` |
| **Relayer** | one of up to 4 keys listed in `ProtocolConfig.relayers` | `grid_place_orders`, `grid_cancel_orders`, `grid_halt`, `grid_arm_stops`, `grid_relayer_close` |
| **Admin** | the config's admin key (a multisig) | `config_initialize`, `config_update`, `admin_propose`, `admin_accept` (by the proposed key) |

The rule the instructions are built around: **the relayer can only place the grid's own orders, at the
grid's own prices and size, cancel them, arm the grid's stored stops, and close a grid at market
(`grid_relayer_close`, for the owner's P&L targets, which live off chain). It can never move funds out of
the user's Phoenix accounts. The owner can always exit without the relayer, the app or the admin.**

## Instructions

### Admin

| Instruction | Does |
|---|---|
| `config_initialize(admin, relayers, fee_bps, flight_builder_authority, flight_builder_state, flight_builder_trader)` | Creates `ProtocolConfig`. Requires `fee_bps ≤ MAX_FEE_BPS` and `flight_builder_state` = Flight's builder-state PDA for `flight_builder_authority` (`InvalidFlightAccount`). Signed by the program's upgrade authority, once. |
| `config_update(...)` | Any of: `fee_bps` (≤ `MAX_FEE_BPS`; new grids only), `relayers`, the three Flight builder keys (the resulting state must still be the authority's builder-state PDA), `paused` flags. |
| `admin_propose(new)` / `admin_accept` | Two-step admin transfer. |

### Owner: account and funds

All funds enter and leave through the **cross account**. Children are funded from it and swept back into
it; cross grids trade on it directly.

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `user_initialize` | — | creates `UserAccount` and its USDC and canonical-token ATAs; Phoenix `register_trader` (cross, subaccount 0, 32 positions) **if the trader does not exist yet**, otherwise checks the existing trader's authority. No onboarding call (spikes.md § Onboarding) |
| `user_deposit(amount)` | owner signs | owner's USDC → UserAccount's USDC ATA → Ember wrap → Phoenix `deposit_funds` into the cross account |
| `user_withdraw(amount)` | owner signs; Phoenix applies its own margin check | Phoenix `withdraw_funds` from the cross account → Ember unwrap → owner's USDC. Phoenix either pays now or **queues the whole amount** |
| `user_claim_withdrawal` | owner signs | Ember `withdraw` of canonical tokens a queued withdrawal delivered later → USDC → owner |
| `user_close` | `open_grids == 0`; cross account empty (no collateral, position or queued withdrawal); both ATAs empty | closes the ATAs and `UserAccount`. The Phoenix traders stay and are reused by a later `user_initialize` |

### Owner: grids

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `grid_create(args)` | below | below |
| `grid_add_margin(amount)` | isolated grids only (`CrossGrid`); any status (a `Stopped` grid still holding a position can be topped up while it is closed out) | Phoenix `transfer_collateral` cross → child |
| `grid_set_stops(stop_loss_ticks, take_profit_ticks)` | grid `Running`; each price 0 (unset) or at most twice the grid's top price, the fall trigger below the rise trigger (`InvalidGridParams`) | stores the prices; Phoenix `cancel_conditional_order` (if one is armed on the grid's market), then `place_position_conditional_order` on the grid's trader **only if it holds a position on the market** and a price is set |
| `grid_stop` | grid `Running` or `Halted` | Phoenix `cancel_all` on the grid's trader and market; `cancel_conditional_order` if one is armed on the market. Status → `Stopped` |
| `grid_close_position(lots, worst_price_ticks)` | grid `Stopped`; owner chooses the size and the price cap; the six Flight accounts (Flight program, global state, builder authority, trader and state, Hawkeye) are optional: all or none (`InvalidFlightAccount`) | Phoenix IOC on the grid's trader, **reduce-only**, capped at `worst_price_ticks`. With the Flight accounts: through the Flight proxy at the grid's fee. Without them: straight to Phoenix, no builder fee. So the exit never depends on the admin's builder keys, the builder's Flight registration or Flight's fee cap |
| `grid_close` | grid `Stopped`; the trader has no position on the market (`PositionNotFlat`); isolated: **after the sweep the child's collateral is 0** (`ChildNotEmpty`) | Phoenix `cancel_all` on the grid's trader and market. Isolated: then `transfer_collateral_child_to_parent` (the child's whole balance back to cross; Phoenix silently skips it while orders or a position remain, S3), and frees the child. Cross: nothing to sweep. Closes the Grid, rent to owner; `open_grids − 1`; a cross grid's market is free for a new one |

There's no way to take margin out of a running isolated grid. Phoenix's sweep moves a child's whole balance and
needs the child flat. To shrink a grid, stop it and create it again.

**None of the owner's exit instructions (`grid_stop`, `grid_close_position`, `grid_close`, `user_withdraw`,
`user_claim_withdrawal`, `user_close`) checks `paused` or needs the relayer.**

#### `grid_create`

Arguments:
- `margin`, one of:
  - `Isolated { child_index, amount }`: `child_index` picked by the app (a free registered child first,
    otherwise the lowest unregistered index); `amount` moved into it from the cross account
  - `Cross { asset_id }`: the orderbook's asset id, which seeds the Grid (one cross grid per market)
- `mode`, `lower_ticks`, `step_ticks`, `levels` (`n`), `size_lots`
- `start_level` (`e`, the level nearest the mark, as the app computed it)
- `open_worst_price_ticks`, `stop_loss_ticks`, `take_profit_ticks`

1. **Checks.**
   - `paused` does not hold `NEW_GRIDS`.
   - `n ≥ 2`, `step > 0`, `size > 0`, `e ≤ n`, and the top price `lower + n × step` doesn't overflow.
   - `conditional_orders` is the `trader`'s conditional-orders PDA.
   - Isolated: `1 ≤ child_index ≤ 100` (`InvalidChildIndex`), its bit isn't set in `children_in_use`
     (`ChildInUse`), `amount > 0`, and `trader` is the child's PDA. In practice a child in use is
     refused first by its live Grid PDA ("already in use"), since Anchor creates the Grid before the
     handler runs.
   - Cross: `asset_id` is the orderbook's (`InvalidGridParams`), `trader` is the cross trader
     (`InvalidPhoenixAccount`), and the perp asset map doesn't mark the market isolated-only
     (`IsolatedOnlyMarket`). A second cross grid on the market is refused by its live Grid PDA
     ("already in use").
2. **Child (Isolated).**
   - If the child isn't registered: Phoenix `register_trader` (isolated, `max_positions = 1`,
     subaccount `child_index`) and `create_conditional_orders_account` (capacity 2), then set the bit
     in `children_registered`. A child or conditional-orders account that already exists on Phoenix
     (a re-created UserAccount) is adopted instead of registered.
   - If it's registered: the child must have no collateral (trader header), a flat position in this
     market (position entry) and no armed stop (conditional-orders account), else `ChildNotEmpty`.
     Resting orders aren't checked: `grid_close` cancels them before it frees a child, and an order
     can't rest on a child without collateral.
   - Either way, Phoenix `sync_parent_to_child`, which copies the cross account's capabilities onto the
     child.
   - **Fund.** Phoenix `transfer_collateral` of `amount` from the cross account to the child.
3. **Cross trader (Cross).** Creates the cross trader's conditional-orders account (capacity 8) on the
   first cross grid. The cross trader must hold no position and no armed stop on this market
   (`CrossMarketInUse`): a closed cross grid leaves its market flat, so this only trips on leftovers.
   Nothing is moved.
4. **Store.**
   - Writes the parameters and `fee_bps = config.fee_bps`; `asset_id` is read from the orderbook's
     header, so the band and stops always read the market's own position.
   - Works out the position band from the mode (accounts.md § What the mode becomes on chain).
   - Isolated: sets the bit in `children_in_use`. Either way `open_grids + 1`. Status is `Running`.
5. **Open (Long and Short only).** One order through Flight:
   `proxy_instruction_with_fee_override(0)` → Phoenix IOC on the grid's trader. The fee is 0 because a
   child funded in the same transaction can't pay a Flight fee during Phoenix's deposit cooldown (S2; 0
   slots on mainnet today, 150 in the fixture); cross grids open the same way. The opening pays only
   Phoenix's taker fee.
   - Long: buys `size × (n − e)`. Short: sells `size × e`.
   - The price is capped at `open_worst_price_ticks`.
   - **`min_base_lots_to_fill` = the full size**, so it fills completely or not at all. Not reduce-only.
   - The program reads the trader's position entry on the market after the IOC (base lots and virtual quote lots;
     return data is gone once Flight charges a fee, S6) and stores `open_base_lots` and `open_quote_lots`.
   - If the order doesn't fill completely, **the whole transaction fails**: no grid, no transfer, no
     position. A Long grid already at the top level (or a Short grid at the bottom) has nothing to open
     and skips this step.
6. **Stops.** The prices are always stored. If either is set **and the trader now holds a position on
   the market**, Phoenix `place_position_conditional_order` on the trader, `Percent(100)` (accounts.md
   § Stops).
   Otherwise (Neutral, or an opening skipped at the edge) nothing is placed: Phoenix refuses a stop on a
   flat position (S9), and the relayer arms it later with `grid_arm_stops`.
7. **First orders (Isolated only).** The nearest level below `e` gets a bid and the nearest above gets an
   ask (`grid_math::initial_orders`; one of them at the range's edge), each a plain limit at the
   level price and the grid's size through Flight, with the band checked after each, as
   `grid_place_orders` does. Why: a funded child with no position and no resting order is idle, and
   Phoenix's crank moves an idle child's collateral back to its parent ("Transfer Collateral Child to
   Parent"). On mainnet it did so 1 s after a create, before the relayer's first orders (Dec 10, SOXL
   #4393: every order then failed with 0x5001, not enough margin). Placed in the create, the child is
   never idle. The fee override is 0 (`INITIAL_ORDERS_FEE_BPS`), like the opening's: an order that
   crosses fills inside the create, and its fee transfer would fail the create during the deposit
   cooldown; this forgoes the builder fee on at most two orders' first fills. Skipped while `PLACE` is
   paused. Cross grids skip it: the cross trader is the parent, nothing sweeps it. The relayer places
   the other levels, and must not place these two again: two of a grid's orders on one level make a
   fired stop's IOC abort on Phoenix's self-trade check.
8. Emits `GridCreated`, then `OrdersPlaced` with the first orders' levels.

The app runs the pilot's margin check before this, sizing an isolated grid's `amount` so the grid isn't
liquidated inside its own range. The program doesn't repeat it: it would need the mark price and the
leverage tiers, and an isolated grid can only lose its own margin. For a cross grid the app checks the
cross account as a whole, every cross grid's range included; Phoenix's own initial-margin check on each
order is the only on-chain limit.

### Relayer

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `grid_place_orders(grid, orders: [(level, side)])` | below; at most 12 orders per call | per order: Flight proxy → Phoenix limit order on the grid's trader |
| `grid_cancel_orders(grid, All \| ById(ids))` | signer is a listed relayer; grid not `Stopped` | Phoenix `cancel_all` or `cancel_orders_by_id` on the grid's trader and market. On the cross trader `cancel_all` covers this market's orders only, which are this grid's |
| `grid_halt(grid, reason)` | signer is a listed relayer; grid `Running` | Phoenix `cancel_all` on the grid's trader and market. Status → `Halted`. The stop order is left in place |
| `grid_arm_stops(grid)` | signer is a listed relayer; grid `Running`; a stored price is set; the trader holds a position on the market; no stop armed on the market's closing side (`StopArmed`) | Phoenix `place_position_conditional_order` with the Grid's **stored** prices, `Percent(100)`. If a stop is armed on the wrong side (a Neutral grid whose position flipped sign since it was armed; the side is read from the conditional-orders account), it is cancelled first and re-placed on the closing side. The relayer can't choose a price |
| `grid_relayer_close(worst_price_ticks, reason)` | signer is a listed relayer; `paused` doesn't hold `RELAYER_CLOSE`; any status (`Running`, `Halted`, `Stopped`); `owner` (writable, not a signer) is `user_account.owner`; the six Flight accounts optional, all or none (`InvalidFlightAccount`); then as `grid_close` (`PositionNotFlat`, `ChildNotEmpty`) | The three owner exits in one instruction, through the same code: `grid_stop`'s cancels (`cancel_all`, the market's stop), then, if the position read after them (pending fills settled, S7) isn't flat, a reduce-only IOC for the **whole** position capped at `worst_price_ticks` (through Flight at the grid's fee, or straight to Phoenix), then `grid_close`'s flat check, sweep and close, rent to the owner. An IOC that doesn't fill completely fails the flat check and **reverts everything**: the grid keeps running with its orders and stop. Emits `GridRelayerClosed { grid, reason, base_lots, quote_lots, swept_quote_lots }`; `reason` (`TakeProfit`, `StopLoss`, `Other`) is only emitted |

#### `grid_place_orders`: the light checks

The relayer passes a **level index** and a side, never a price or a size. For each order:

1. The signer is in `config.relayers`, `paused` doesn't hold `PLACE`, and the grid is `Running`.
2. The orderbook and the trader are the grid's.
3. `level ≤ n`; price = `lower_ticks + level × step_ticks`; size = `size_lots`.
4. The order sent: a plain **limit** order at the level price, size `size_lots`,
   `client_order_id = level`, self-trade `CancelProvide`. Sent as Flight
   `proxy_instruction_with_fee_override(grid.fee_bps)` around Phoenix `place_limit_order`, with the
   UserAccount's seeds signing as trader authority. Phoenix's own checks (margin, order limits) apply on
   top. A buy above the market or a sell below it fills at once at the level price or better (taker).
5. **Position band, after the order.** The program then reads the trader's position `p` on the grid's
   market. The read comes after a Phoenix CPI on the trader, so earlier maker fills are settled into it
   (S7). A buy requires
   `p + size ≤ max_long_lots`; a sell requires `p − size ≥ −max_short_lots`. A breach fails the whole
   transaction, so nothing rests or fills.

Each check is a comparison against stored fields. There's no settle call, no mark-price read and no
per-level state. One order through Flight costs about 85k CU (S8), so a call takes at most 12 orders
(`MAX_ORDERS_PER_CALL`), leaving room in 1.4M CU for hgrid's own checks. Measured in hgrid: 5 orders
414k CU, 12 orders 977k CU. Each proxied order allocates and Solana's heap never frees, so hgrid grows
its heap upward to 256 KiB: a call of more than about five orders must carry ComputeBudget
`RequestHeapFrame(262144)`; smaller calls and every other instruction need nothing.

#### What a stolen relayer key can still do

| Abuse | Limit |
|---|---|
| Place an order at a price the owner did not choose | impossible: the price is computed from a level index |
| Send the wrong side so it fills at once | **accepted.** It fills at the level price or better (≤ level for a buy, ≥ for a sell), pays the taker fee and the builder fee, and the band still holds |
| Stack several orders at one level, so the position grows past the band when they fill | **accepted.** The band checks filled position only, not resting orders. Isolated grid: the loss is capped by the grid's margin; at worst that one child is liquidated, and the cross balance and other grids are untouched. **Cross grid: the loss is capped only by the cross balance**; at worst the cross account is liquidated, taking every cross grid's position and the free balance (isolated grids are untouched). Accepted for cross grids too (user decision, 2026-12-05): the owner opts into cross margin per grid |
| Churn place and cancel | costs the relayer its own transaction fees; nothing is charged for unfilled orders |
| Halt grids or stop serving them | orders already resting keep working; the owner can stop and exit alone |
| Arm stops | only the Grid's stored prices, only once; the owner sets them |
| Close any grid at a bad price (`grid_relayer_close` with a loose `worst_price_ticks`) | **accepted** (owner decision, 2026-12-08: the relayer is trusted to fire P&L targets). The IOC is reduce-only, so it can only close, never open or flip; the money stays in the user's cross account. The admin can block it alone with `pause::RELAYER_CLOSE`, leaving order placement running |
| Withdraw, move margin out, change a grid or the fee | no relayer instruction can (`grid_relayer_close` only sweeps a child back to the user's cross account) |

## Fees

The protocol is a **Phoenix Flight builder**. Every order hgrid sends goes through Flight's
`proxy_instruction_with_fee_override` with the grid's `fee_bps`. The program builds that call itself, so
the relayer can't change the rate.

**What is charged:** `fee_bps` of **filled** notional, on maker and taker fills alike, on top of Phoenix's
own fee (maker 0.5 bps, taker 3.5 bps). Orders that never fill, and cancelled orders, cost nothing.

**When and how it moves:**

| Fill | Path | Money moves |
|---|---|---|
| Opening IOC | none | sent with fee override 0 (S2); only Phoenix's taker fee |
| Owner's `grid_close_position` without Flight accounts | none | straight to Phoenix; only Phoenix's taker fee |
| Owner's `grid_close_position` or `grid_relayer_close` with Flight accounts, a relayer order that fills at once | Direct | Flight moves the fee from the grid's trader's collateral (the child, or the cross account) to `flight_builder_trader`, in the same transaction ("Found trade amount …, collected fee: …") |
| A grid's resting limit order filled later by someone else | Pending | Phoenix's backend collects it with the exchange fee when the order fills, and sends it to the builder authority as a pending escrow payment, T+1 (docs.phoenix.trade/builder-codes.md). Nothing shows on chain at the fill (S1) |

hgrid keeps **no fee accounting**: no owed balance, no collect instruction, no volume counters. Phoenix
measures the volume and does the collecting. The protocol withdraws its direct earnings from
`flight_builder_trader` like any Phoenix trader, outside this program.

**Ops:** pending payments must be **claimed** by the builder authority (Phoenix `AcceptEscrowRequest`,
SDK `buildAcceptEscrowRequest`) before they can be withdrawn. That is the protocol's off-program job.

**Example:** a SOL grid of 1 SOL orders at about $150, at 5 bps. Each fill pays the protocol $0.075 and
Phoenix's maker fee $0.0075. Sixty fills a day earn $4.50, whatever the relayer placed or cancelled.

## Flows

### 1. Protocol setup (once)

```mermaid
sequenceDiagram
    actor A as Admin
    participant F as Flight
    participant H as hgrid
    A->>F: register_builder(pda_index, subaccount, fee_bps) with the builder authority
    F-->>A: builder_state, builder trader
    A->>H: config_initialize(admin, relayers, fee_bps, builder keys)
```

### 2. A user joins and funds

```mermaid
sequenceDiagram
    actor O as Owner
    participant H as hgrid
    participant X as Phoenix
    participant E as Ember
    O->>H: user_initialize
    H->>X: register_trader (cross, subaccount 0)
    O->>H: user_deposit(1000 USDC)
    H->>E: wrap USDC (UserAccount ATAs)
    H->>X: deposit_funds → cross account
```

### 3. A grid is created

Long, with SOL at 95, a range of 90–100 and a $1 step (`n = 10`, `e = 5`, 1 SOL a level), $300 of margin,
in a fresh child:

```mermaid
sequenceDiagram
    actor O as Owner
    participant H as hgrid
    participant F as Flight
    participant X as Phoenix
    O->>H: grid_create(child 1, $300, Long, 90..100, step 1, 1 SOL, e=5, worst 95.05, SL 88)
    H->>X: register_trader (isolated, subaccount 1), create_conditional_orders_account
    H->>X: sync_parent_to_child(1)
    H->>X: transfer_collateral cross → child 1 ($300)
    H->>F: proxy(fee 0) IOC buy 5 SOL ≤ 95.05, all or nothing
    F->>X: place_market_order on child 1
    H->>H: read child position entry: +5 SOL, 475.10
    H->>X: place_position_conditional_order(child 1, stop-loss 88, whole position)
    Note over H: Grid Running, band [0, +10 SOL], open 5 SOL @ 95.02
```

A Neutral grid skips the opening order. A later grid reusing child 1 skips the registration.

A cross grid skips the child entirely: `grid_create(Cross { asset_id }, ...)` registers nothing, syncs
nothing and moves nothing. The opening IOC and the stop go to the cross trader, and the stop lands in the
cross trader's conditional-orders account (created by the user's first cross grid). The same user can run
a Long cross grid on BTC and a Short cross grid on ETH, both backed by one cross balance.

### 4. The relayer runs the grid

```mermaid
sequenceDiagram
    participant R as Relayer
    participant H as hgrid
    participant F as Flight
    participant X as Phoenix
    R-->>H: account subscription: new Grid
    R->>H: grid_place_orders([(0..4, buy), (6..10, sell)]), batched per transaction
    H->>F: proxy(fee_bps) limit order per level, band checked after
    F->>X: place_limit_order on the child
    Note over X: a taker sells into the buy at 94
    X-->>R: fill event (gRPC stream, the child is the maker)
    Note over X: Phoenix charges its maker fee; the builder fee goes the pending path
    R->>H: grid_place_orders([(5, sell)])  // counter order one level up
    H->>X: limit sell at 95
    R->>H: grid_arm_stops (if the child had been flat and a stop price is stored)
```

The counter-order rule, the empty level, the reconnect handling and the periodic book check (place what's
missing, cancel strays) are the relayer service's job, taken over from `hedgin_grid`. The program only
checks each order against the grid.

### 5. A stop fires, or the child is liquidated

```mermaid
sequenceDiagram
    participant X as Phoenix
    participant R as Relayer
    participant H as hgrid
    Note over X: mark falls through 88
    X->>X: conditional order closes the child's position
    X-->>R: child position now 0
    R->>H: grid_halt(reason = stop fired)
    H->>X: cancel_all(child)
    Note over H: Grid Halted
```

A liquidation goes the same way, with `reason = liquidated`. On an isolated grid it only ever takes this
child's collateral; the owner then calls `grid_stop` and `grid_close`, and whatever is left in the child
returns to the cross account. On a cross grid it takes the cross account: the relayer halts **every**
cross grid of the user, and each is stopped and closed the same way (nothing to sweep).

### 6. The owner leaves (no relayer needed)

```mermaid
sequenceDiagram
    actor O as Owner
    participant H as hgrid
    participant X as Phoenix
    O->>H: grid_stop
    H->>X: cancel_all(child), cancel_conditional_order
    O->>H: grid_close_position(lots, worst price)
    H->>X: IOC reduce-only on the child (through Flight)
    O->>H: grid_close
    H->>X: transfer_collateral_child_to_parent (child → cross)
    O->>H: user_withdraw(all)
    X-->>H: paid now, or queued
    O->>H: user_claim_withdrawal (if queued, later)
    O->>H: user_close (optional)
```

### 7. The relayer closes a grid (P&L target)

The grid service watches each grid's P&L % against the owner's targets (stored only in the service) and,
when one is hit, closes the grid in one instruction. The grid may be Running, Halted or Stopped (an owner
part-close before it is harmless: the close sizes itself from the position read inside the instruction).

```mermaid
sequenceDiagram
    participant R as Relayer
    participant H as hgrid
    participant F as Flight
    participant X as Phoenix
    Note over R: P&L % ≥ take profit (or ≤ −stop loss)
    R->>H: grid_relayer_close(worst = mark ∓ slippage, reason = TakeProfit)
    H->>X: cancel_all(trader), cancel_conditional_order (settles pending fills)
    H->>F: proxy(fee_bps) IOC reduce-only for the whole position ≤ worst
    F->>X: place_market_order on the trader
    H->>X: cancel_all, flat check; Isolated: transfer_collateral_child_to_parent
    Note over H: Grid closed, rent to the owner, slot free; GridRelayerClosed
```

If the book is too thin to fill the whole position within `worst_price_ticks`, the flat check fails and the
transaction reverts: the grid keeps running untouched, and the service retries. Measured in hgrid: an isolated
grid with resting orders, an armed stop and a position, through Flight, 251k CU, 22 accounts, 920 bytes.

### 8. Admin changes

- **Fee change:** `config_update(fee_bps)`. Running grids keep the rate stored on them; new grids get the
  new one.
- **Relayer rotation:** replace a key in `relayers`. The old key loses access immediately; nothing per
  grid changes.
- **Pause:** `PLACE` stops all relayer placing, for example during an incident. Resting orders stay and
  owners can still exit. `NEW_GRIDS` stops creation. `RELAYER_CLOSE` stops `grid_relayer_close` (say, a
  suspected leaked relayer key) while placing goes on; leave it off so P&L targets still fire.

## Errors

`HgridError`: `Unauthorized`, `NotRelayer`, `Paused`, `FeeTooHigh`, `NoPendingAdmin`,
`InvalidGridParams` (bad parameters, inverted stop prices or one above twice the top price, an empty or over-long `grid_place_orders`),
`InvalidChildIndex`, `ChildInUse`, `ChildNotEmpty`, `GridNotRunning`, `GridNotStopped`, `GridStopped`,
`LevelOutOfRange`, `PositionBandExceeded`, `PositionNotFlat` (`grid_close`, and `grid_relayer_close` when its IOC didn't fill), `NoPosition` (`grid_arm_stops`,
`grid_close_position` on a flat market), `OpenGridsRemain`, `TraderNotEmpty`, `InvalidPhoenixAccount`,
`InvalidFlightAccount`, `OpeningNotFilled`, `StopArmed`, `NoStops`, `NothingToClaim`,
`IsolatedOnlyMarket` (a cross grid on an isolated-only market), `CrossGrid` (`grid_add_margin` on a
cross grid), `CrossMarketInUse` (a cross grid on a market where the cross trader already holds a
position or stop), `MathOverflow`.
Errors of the shared CPI layer (`PhoenixCpiError`) start at 7000.

## Verified and open

Phase 1 checked the design against the mainnet binaries; the findings and what stays open (mainnet
maker-fee amounts, onboarding of a PDA trader) are in [spikes.md](spikes.md) and the spec's
[Open items](superpowers/specs/2026-12-03-hgrid-program-design.md#open-items).
