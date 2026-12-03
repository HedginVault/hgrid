# hgrid instructions and lifecycle

What each instruction does, who signs it, what it checks and what it calls on Phoenix and Flight; then
how a grid lives from setup to exit. The accounts are described in [accounts.md](accounts.md).

## Who does what

| Party | Holds | Signs |
|---|---|---|
| **Owner** | their wallet | `init_user`, `deposit`, `withdraw`, `claim_withdrawal`, `create_grid`, `add_margin`, `set_stops`, `stop_grid`, `close_position`, `close_grid`, `close_user` |
| **Relayer** | one of up to 4 keys listed in `ProtocolConfig.relayers` | `place_orders`, `cancel_orders`, `halt_grid` |
| **Admin** | the config's admin key (a multisig) | `initialize_config`, `update_config`, `propose_admin`, `accept_admin` (by the proposed key) |

The rule the instructions are built around: **the relayer can only place the grid's own orders, at the
grid's own prices and size, and cancel them. It can never move funds. The owner can always exit without
the relayer, the app or the admin.**

## Instructions

### Admin

| Instruction | Does |
|---|---|
| `initialize_config(admin, relayers, fee_bps, flight_builder_authority, flight_builder_state, flight_builder_trader)` | Creates `ProtocolConfig`. Requires `fee_bps ≤ MAX_FEE_BPS`. Signed by the program's upgrade authority, once. |
| `update_config(...)` | Any of: `fee_bps` (≤ `MAX_FEE_BPS`; new grids only), `relayers`, the three Flight builder keys, `paused` flags. |
| `propose_admin(new)` / `accept_admin` | Two-step admin transfer. |

### Owner: account and funds

All funds enter and leave through the **cross account**. Children are funded from it and swept back into
it.

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `init_user` | — | creates `UserAccount` and its USDC and canonical-token ATAs; Phoenix `register_trader` (cross, subaccount 0, 32 positions) **if the trader does not exist yet** |
| `deposit(amount)` | owner signs | owner's USDC → UserAccount's USDC ATA → Ember wrap → Phoenix `deposit_funds` into the cross account |
| `withdraw(amount)` | owner signs; Phoenix applies its own margin check | Phoenix `withdraw_funds` from the cross account → Ember unwrap → owner's USDC. Phoenix either pays now or **queues the whole amount** |
| `claim_withdrawal` | owner signs | Ember `withdraw` of canonical tokens a queued withdrawal delivered later → USDC → owner |
| `close_user` | `open_grids == 0`; cross account empty (no collateral, position or queued withdrawal) | closes the ATAs and `UserAccount`. The Phoenix traders stay (Phoenix cannot close them) and are reused by a later `init_user` |

### Owner: grids

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `create_grid(args)` | below | below |
| `add_margin(amount)` | grid `Running` or `Halted` | Phoenix `transfer_collateral` cross → child |
| `set_stops(stop_loss_ticks, take_profit_ticks)` | grid `Running` | Phoenix `cancel_conditional_order` (if one), then `place_position_conditional_order` on the child |
| `stop_grid` | grid `Running` or `Halted` | Phoenix `cancel_all` on the child; `cancel_conditional_order`. Status → `Stopped` |
| `close_position(lots, worst_price_ticks)` | grid `Stopped`; owner chooses the size and the price cap | Flight proxy → Phoenix IOC on the child, **reduce-only**, capped at `worst_price_ticks` |
| `close_grid` | grid `Stopped`; the child has no position | Phoenix `transfer_collateral_child_to_parent` (the child's whole balance back to cross); frees the child; closes the Grid, rent to owner; `open_grids − 1` |

There's no way to take margin out of a running grid. Phoenix's sweep moves a child's whole balance and
needs the child flat. To shrink a grid, stop it and create it again.

**None of the owner's exit instructions (`stop_grid`, `close_position`, `close_grid`, `withdraw`,
`claim_withdrawal`, `close_user`) checks `paused` or needs the relayer.**

#### `create_grid`

Arguments:
- `child_index`, picked by the app: a free registered child first, otherwise the lowest unregistered index
- `margin_amount`
- `mode`, `lower_ticks`, `step_ticks`, `levels` (`n`), `size_lots`
- `start_level` (`e`, the level nearest the mark, as the app computed it)
- `open_worst_price_ticks`, `stop_loss_ticks`, `take_profit_ticks`

1. **Checks.**
   - `paused` does not hold `NEW_GRIDS`.
   - `1 ≤ child_index ≤ 100`, and its bit isn't set in `children_in_use`.
   - `n ≥ 2`, `step > 0`, `size > 0`, `e ≤ n`, and the top price `lower + n × step` doesn't overflow.
   - `margin_amount > 0`.
2. **Child.**
   - If the child isn't registered: Phoenix `register_trader` (isolated, `max_positions = 1`,
     subaccount `child_index`) and `create_conditional_orders_account`, then set the bit in
     `children_registered`.
   - If it's registered: the child must be empty (no position, no orders), read from its trader header.
   - Either way, Phoenix `sync_parent_to_child`, which copies the cross account's capabilities onto the
     child.
3. **Fund.** Phoenix `transfer_collateral` of `margin_amount` from the cross account to the child.
4. **Store.**
   - Writes the parameters and `fee_bps = config.fee_bps`.
   - Works out the position band from the mode (accounts.md § What the mode becomes on chain).
   - Sets the bit in `children_in_use` and `open_grids + 1`. Status is `Running`.
5. **Open (Long and Short only).** One order through Flight:
   `proxy_instruction_with_fee_override(grid.fee_bps)` → Phoenix IOC on the child.
   - Long: buys `size × (n − e)`. Short: sells `size × e`.
   - The price is capped at `open_worst_price_ticks`.
   - **`min_base_lots_to_fill` = the full size**, so it fills completely or not at all. Not reduce-only.
   - The program reads Phoenix's fill from return data and stores `open_base_lots` and `open_quote_lots`.
   - If the order doesn't fill completely, **the whole transaction fails**: no grid, no transfer, no
     position. A Long grid already at the top level (or a Short grid at the bottom) has nothing to open
     and skips this step.
6. **Stops.** If either price is set, Phoenix `place_position_conditional_order` on the child for the
   whole position. Stop-loss below the range and take-profit above it for a Long grid, mirrored for a
   Short grid; for a Neutral grid, both outside the range.
7. Emits `GridCreated`.

The app runs the pilot's margin check before this, sizing `margin_amount` so the grid isn't liquidated
inside its own range. The program doesn't repeat it: it would need the mark price and the leverage tiers,
and a grid can only lose its own margin.

### Relayer

| Instruction | Checks | Phoenix / Flight calls |
|---|---|---|
| `place_orders(grid, orders: [(level, side)])` | below | per order: Flight proxy → Phoenix post-only limit order on the child |
| `cancel_orders(grid, All \| ById(ids))` | signer is a listed relayer; grid not `Stopped` | Phoenix `cancel_all` or `cancel_orders_by_id` on the child |
| `halt_grid(grid, reason)` | signer is a listed relayer; grid `Running` | Phoenix `cancel_all` on the child. Status → `Halted`. The stop order is left in place |

#### `place_orders`: the light checks

The relayer passes a **level index** and a side, never a price or a size. For each order:

1. The signer is in `config.relayers`, `paused` doesn't hold `PLACE`, and the grid is `Running`.
2. The orderbook and the child trader are the grid's.
3. `level ≤ n`; price = `lower_ticks + level × step_ticks`; size = `size_lots`.
4. **Position band.** The program reads the child's single position `p`. A buy requires
   `p + size ≤ max_long_lots`; a sell requires `p − size ≥ −max_short_lots`.
5. The order sent: **post-only, `slide = false`**, `client_order_id = level`. An order that would cross is
   rejected by Phoenix instead of moved or filled, so a buy above the market or a sell below it can't
   trade.
6. Sent as Flight `proxy_instruction_with_fee_override(grid.fee_bps)` around Phoenix `place_limit_order`,
   with the UserAccount's seeds signing as trader authority. Phoenix's own checks (margin, order limits)
   apply on top.

Each check is a comparison against stored fields. There's no settle call, no mark-price read and no
per-level state, so a place costs about the same as the Hedgin vault's (around 300k CU) plus Flight's
wrapper. The number of orders per transaction is set from measurement.

#### What a stolen relayer key can still do

| Abuse | Limit |
|---|---|
| Place an order at a price the owner did not choose | impossible: the price is computed from a level index |
| Take liquidity at a bad price | impossible: post-only without slide |
| Stack several orders at one level, so the position grows past the band when they fill | **accepted.** The band checks filled position only, not resting orders. The loss is capped by the grid's isolated margin: at worst that one child is liquidated, and the cross balance and other grids are untouched |
| Churn place and cancel | costs the relayer its own transaction fees; nothing is charged for unfilled orders |
| Halt grids or stop serving them | orders already resting keep working; the owner can stop and exit alone |
| Withdraw, move margin, change a grid or the fee | no relayer instruction can |

## Fees

The protocol is a **Phoenix Flight builder**. Every order hgrid sends goes through Flight's
`proxy_instruction_with_fee_override` with the grid's `fee_bps`. The program builds that call itself, so
the relayer can't change the rate.

**What is charged:** `fee_bps` of **filled** notional, on maker and taker fills alike, on top of Phoenix's
own fee (maker 0.5 bps, taker 3.5 bps). Orders that never fill, and cancelled orders, cost nothing.

**When and how it moves:**

| Fill | Path | Money moves |
|---|---|---|
| Opening IOC, owner's `close_position` | Direct | Flight moves the fee from the child's collateral to `flight_builder_trader`, in the same transaction |
| A grid's resting order filled later by someone else | Pending | Phoenix books it with its own exchange fee at match time, from the child's collateral; Flight pays the builder T+1 |

hgrid keeps **no fee accounting**: no owed balance, no collect instruction, no volume counters. Phoenix
measures the volume and does the collecting. The protocol withdraws its earnings from
`flight_builder_trader` like any Phoenix trader, outside this program.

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
    A->>H: initialize_config(admin, relayers, fee_bps, builder keys)
```

### 2. A user joins and funds

```mermaid
sequenceDiagram
    actor O as Owner
    participant H as hgrid
    participant X as Phoenix
    participant E as Ember
    O->>H: init_user
    H->>X: register_trader (cross, subaccount 0)
    O->>H: deposit(1000 USDC)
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
    O->>H: create_grid(child 1, $300, Long, 90..100, step 1, 1 SOL, e=5, worst 95.05, SL 88)
    H->>X: register_trader (isolated, subaccount 1), create_conditional_orders_account
    H->>X: sync_parent_to_child(1)
    H->>X: transfer_collateral cross → child 1 ($300)
    H->>F: proxy(fee_bps) IOC buy 5 SOL ≤ 95.05, all or nothing
    F->>X: place_market_order on child 1
    X-->>H: filled 5 SOL for 475.10 (return data)
    H->>X: place_position_conditional_order(child 1, stop-loss 88, whole position)
    Note over H: Grid Running, band [0, +10 SOL], open 5 SOL @ 95.02
```

A Neutral grid skips the opening order. A later grid reusing child 1 skips the registration.

### 4. The relayer runs the grid

```mermaid
sequenceDiagram
    participant R as Relayer
    participant H as hgrid
    participant F as Flight
    participant X as Phoenix
    R-->>H: account subscription: new Grid
    R->>H: place_orders([(0..4, buy), (6..10, sell)]), batched per transaction
    H->>F: proxy(fee_bps) post-only per level
    F->>X: place_limit_order on the child
    Note over X: a taker sells into the buy at 94
    X-->>R: fill event (gRPC stream, the child is the maker)
    Note over X: Phoenix charges maker fee + builder fee from the child's collateral
    R->>H: place_orders([(5, sell)])  // counter order one level up
    H->>X: post-only sell at 95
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
    R->>H: halt_grid(reason = stop fired)
    H->>X: cancel_all(child)
    Note over H: Grid Halted
```

A liquidation goes the same way, with `reason = liquidated`. It only ever takes this child's
collateral. The owner then calls `stop_grid` and `close_grid`, and whatever is left in the child returns
to the cross account.

### 6. The owner leaves (no relayer needed)

```mermaid
sequenceDiagram
    actor O as Owner
    participant H as hgrid
    participant X as Phoenix
    O->>H: stop_grid
    H->>X: cancel_all(child), cancel_conditional_order
    O->>H: close_position(lots, worst price)
    H->>X: IOC reduce-only on the child (through Flight)
    O->>H: close_grid
    H->>X: transfer_collateral_child_to_parent (child → cross)
    O->>H: withdraw(all)
    X-->>H: paid now, or queued
    O->>H: claim_withdrawal (if queued, later)
    O->>H: close_user (optional)
```

### 7. Admin changes

- **Fee change:** `update_config(fee_bps)`. Running grids keep the rate stored on them; new grids get the
  new one.
- **Relayer rotation:** replace a key in `relayers`. The old key loses access immediately; nothing per
  grid changes.
- **Pause:** `PLACE` stops all relayer placing, for example during an incident. Resting orders stay and
  owners can still exit. `NEW_GRIDS` stops creation.

## Not yet verified

The design depends on Phoenix and Flight behaving as their docs and SDK suggest. The design record lists
what has to be confirmed before building:
[docs/superpowers/specs/2026-12-03-hgrid-program-design.md](superpowers/specs/2026-12-03-hgrid-program-design.md#to-verify-first).
