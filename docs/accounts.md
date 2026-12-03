# hgrid accounts

What the hgrid program stores, who owns each account, and how the accounts connect to Phoenix and Flight.
For the instructions and flows that read and write them, see [lifecycle.md](lifecycle.md).

hgrid is a facilitator. It holds no funds and keeps no fee accounting. Its job is to let a listed relayer
submit a grid's orders on the user's Phoenix account, and nothing beyond what the grid allows.

## The picture

```mermaid
erDiagram
    PROTOCOL_CONFIG ||--o{ USER_ACCOUNT : "governs"
    PROTOCOL_CONFIG ||--|| FLIGHT_BUILDER : "names"
    OWNER_WALLET ||--|| USER_ACCOUNT : "owns"
    USER_ACCOUNT ||--|| CROSS_TRADER : "authority of (subaccount 0)"
    USER_ACCOUNT ||--o{ CHILD_TRADER : "authority of (subaccounts 1..100)"
    USER_ACCOUNT ||--o{ GRID : "has, one per child in use"
    GRID ||--|| CHILD_TRADER : "trades through"
    CHILD_TRADER ||--|| CONDITIONAL_ORDERS : "has (stops)"
    CHILD_TRADER }o--|| PHOENIX_ORDERBOOK : "one position on"
    CROSS_TRADER ||--o{ CHILD_TRADER : "funds / is swept into"
    FLIGHT_BUILDER ||--|| BUILDER_TRADER : "collects fees into"
```

Three accounts belong to hgrid: **ProtocolConfig** (one), **UserAccount** (one per wallet) and **Grid** (one
per running grid). Everything else is Phoenix's or Flight's. hgrid only signs for them, with the
UserAccount PDA as trader authority.

| Account | Owner program | Seeds | One per | Rent |
|---|---|---|---|---|
| ProtocolConfig | hgrid | `["config"]` | program | 365 B, ~0.0025 SOL; never closed |
| UserAccount | hgrid | `["user", owner]` | wallet | 172 B, ~0.0015 SOL; refunded by `user_close` |
| Grid | hgrid | `["grid", user_account, [child_index]]` | live grid | 304 B, ~0.0022 SOL; refunded by `grid_close` |
| Phoenix **cross** trader | Phoenix | `["trader", user_account, [0, 0]]` | user | ~0.0084 SOL (32 positions, Phoenix's minimum); not refunded (Phoenix 0.6.5's `close_trader_account` is a possible future refund, out of scope) |
| Phoenix **isolated child** trader | Phoenix | `["trader", user_account, [0, i]]`, `i = 1..=100` | grid running at once | ~0.0021 SOL (280 B, 1 position); never refunded, **reused** by the next grid |
| Child's conditional-orders account | Phoenix | `["conditional_orders", child_trader]` | child | capacity 2 (slot 0 is reserved, so it holds one order): 320 B, ~0.0023 SOL; reused with the child. Capacity 1 is broken: the first order grows it to 3,792 B (S9) |
| UserAccount's USDC and canonical ATAs | Token | ATA of the UserAccount | user | refunded by `user_close` |
| Flight builder state and builder trader | Flight / Phoenix | Flight's, under the protocol's builder authority | protocol | set up once off-program |

The rent figures come from mainnet rent per byte, measured against a live trader account:
`(bytes + 128) × 5,080` lamports (mainnet `getMinimumBalanceForRentExemption`). A trader account is
`240 + 40 × max_positions` bytes. hgrid's own sizes include the 8-byte discriminator. LiteSVM charges 6,960 lamports per byte, so the test suite sees
higher figures (spikes.md, side measurements).

## How the two kinds of trader account divide the work

Phoenix keeps isolated margin in separate trader accounts. A **cross** account (subaccount 0) holds
collateral shared across positions. An **isolated child** (subaccounts 1–100) holds exactly one position
with its own collateral and its own liquidation. Losses on a child don't draw on the cross account.
hgrid uses them like this:

- **Cross account = the user's wallet on Phoenix.** Deposits land here and withdrawals leave from here. It
  holds no positions in hgrid's use.
- **One isolated child per running grid.** `grid_create` moves the grid's margin from the cross account
  to a free child, and the grid trades only there. When the grid ends, `grid_close` sweeps the child's
  collateral back to the cross account. The child stays registered and empty, ready for the next grid.

What that buys:

- **A grid's loss is contained to its own margin.** A liquidation takes one grid's child, never the others
  or the cross balance.
- **The relayer's worst case is one grid's margin** (see lifecycle.md § What a stolen relayer key can
  still do).
- **Several grids per market**, one per child.
- **Isolated-only markets** (GOLD, SILVER, WTIOIL, ...) work like any other.
- **Rent is paid per grid running at once, not per grid ever created**, because empty children are reused.

## ProtocolConfig

Set by the admin: the fee and the relayers. The admin can never touch a user's funds or a grid's
parameters.

| Field | Type | Meaning |
|---|---|---|
| `admin` | Pubkey | Can update this account. Meant to be a multisig. |
| `pending_admin` | Pubkey | Two-step admin transfer; default key when none is pending. |
| `relayers` | [Pubkey; 4] | Keys allowed to call the relayer instructions. Default key = empty slot. |
| `fee_bps` | u16 | Fee for **new** grids, on filled notional, charged through Flight. At most `MAX_FEE_BPS` = 10, Flight's mainnet global cap (an override above it fails every order). |
| `flight_builder_authority` | Pubkey | The protocol's Flight builder authority. |
| `flight_builder_state` | Pubkey | Flight's `builder_state` PDA for that authority. Stored, so no derivation per order. |
| `flight_builder_trader` | Pubkey | The protocol's Phoenix trader that receives builder fees. |
| `paused` | u8 (flags) | `NEW_GRIDS` blocks `grid_create`; `PLACE` blocks `grid_place_orders`. Never blocks an owner's exit. |
| `bump` | u8 | |
| `version` | u8 | Layout version (`CONFIG_VERSION` = 1), for future migrations. |
| `reserve` | [u8; 64] | Zeroed room for future fields. |

The fee is never held here. Phoenix charges it from the grid's child when an order fills and pays it to
`flight_builder_trader` ([lifecycle.md § Fees](lifecycle.md#fees)).

## UserAccount

The user's PDA, the trader authority of their cross account and all their children. Every Phoenix
instruction hgrid sends for the user is signed with its seeds.

| Field | Type | Meaning |
|---|---|---|
| `owner` | Pubkey | The wallet. The only signer for deposit, withdraw, grids and stops. |
| `cross_trader` | Pubkey | Phoenix trader `["trader", user_account, [0, 0]]`. |
| `children_registered` | u128 (bits 1..=100) | Child indexes registered on Phoenix. Registration is permanent. |
| `children_in_use` | u128 (bits 1..=100) | Child indexes with a live Grid. |
| `open_grids` | u16 | Live Grids. `user_close` requires 0. |
| `bump` | u8 | |
| `version` | u8 | Layout version (`USER_VERSION` = 1). |
| `reserve` | [u8; 64] | Zeroed room for future fields. |

The two bitmaps let `grid_create` reuse an empty child, or register a new one, without scanning Phoenix.
A child that is registered but not in use is empty by construction: `grid_close` only frees it after the
sweep.

Closing the UserAccount doesn't close the Phoenix traders. If the same wallet opens again, `user_initialize`
finds the cross trader at the same address and reuses it. Children whose accounts exist on Phoenix are
picked up as registered the first time `grid_create` touches them.

## Grid

One grid, trading through one isolated child. It holds the parameters the relayer has to follow, and no
funds or fee state.

| Field | Type | Meaning |
|---|---|---|
| `user_account` | Pubkey | Parent. |
| `child_index` | u8 | Phoenix subaccount index, 1..=100. Part of the seeds. |
| `child_trader` | Pubkey | `["trader", user_account, [0, child_index]]`. |
| `conditional_orders` | Pubkey | The child's conditional-orders account (stops). |
| `orderbook` | Pubkey | Phoenix market. |
| `asset_id` | u32 | Phoenix asset id of the market, read from the orderbook header at creation; for stops and the position read. |
| `mode` | u8 | `Neutral`, `Long`, `Short`. |
| `status` | u8 | `Running`, `Halted`, `Stopped` (below). |
| `lower_ticks` | u64 | Price of level 0. |
| `step_ticks` | u64 | Distance between levels. Level `k` = `lower_ticks + k × step_ticks`. |
| `levels` | u16 | `n`: the top level index. The grid has `n + 1` prices, `k = 0..=n`. |
| `size_lots` | u64 | Every grid order's size, in base lots. |
| `start_level` | u16 | `e`: the level nearest the mark at creation, empty at start. |
| `max_long_lots` | u64 | Longest position the grid may hold (below). |
| `max_short_lots` | u64 | Shortest position the grid may hold, as a positive number. |
| `fee_bps` | u16 | Copied from the config at creation; the rate every order of this grid is charged. |
| `margin_quote_lots` | u64 | Collateral moved into the child so far (creation plus `grid_add_margin`). Informational. |
| `open_base_lots` | i64 | Opening position bought (+) or sold (−) at creation; 0 for Neutral. |
| `open_quote_lots` | u64 | What the opening cost: the absolute virtual quote lots of the child's position entry after the IOC (S6). The entry, for P&L. |
| `stop_loss_ticks` | u64 | Stored stop-loss trigger; 0 = none. For a Neutral grid, the lower exit. |
| `take_profit_ticks` | u64 | Stored take-profit trigger; 0 = none. For a Neutral grid, the upper exit. |
| `halt_reason` | u8 | Why the relayer halted it (stop fired, liquidated, other); 0 otherwise. |
| `created_at` | i64 | Unix time. |
| `bump` | u8 | |
| `version` | u8 | Layout version (`GRID_VERSION` = 1). |
| `reserve` | [u8; 64] | Zeroed room for future fields. |

### What the mode becomes on chain

A mode decides where the grid is flat, and so which positions it may hold. The program stores that as the
position band `[−max_short_lots, +max_long_lots]` and nothing else. Relayer orders are checked against the
band, never against the mode.

| Mode | Flat at | Opening position at creation | `max_long_lots` | `max_short_lots` |
|---|---|---|---|---|
| Neutral | `e` | none | `size × e` | `size × (n − e)` |
| Long | top level `n` | buy `size × (n − e)` | `size × n` | `0` |
| Short | bottom level `0` | sell `size × e` | `0` | `size × n` |

The child holds only this grid's position, so the band reads the child's single position directly.

### Stops

The stop prices live on the Grid; Phoenix holds them only while the child has a position, because it
refuses a stop on a flat position (S9). They are placed as one `Percent(100)` position conditional order
(IOC, worst price 10% past the trigger) in slot 1 of the child's conditional-orders account, which hgrid
reads to tell whether a stop is armed (no index is stored). Long: the stop-loss fires below, the
take-profit above, selling. Short: the stop-loss fires above, the take-profit below, buying. Neutral: the
stop-loss price is the lower exit and the take-profit the upper exit, on whichever side the position is. When a
Neutral position flips sign, `grid_arm_stops` cancels the stop armed on the old side and re-places it on the
new closing side. Each stop price is 0 (unset) or at most twice the grid's top price.

### Status

```mermaid
stateDiagram-v2
    [*] --> Running: grid_create (child funded, opening filled if Long/Short)
    Running --> Halted: grid_halt (relayer: stop fired, liquidated, ...)
    Running --> Stopped: grid_stop (owner)
    Halted --> Stopped: grid_stop (owner)
    Stopped --> [*]: grid_close (owner: child flat, swept to cross, child freed)
```

- **Running**: the relayer may place and cancel the grid's orders.
- **Halted**: the relayer cancelled everything and stopped serving it. Only the owner acts from here.
- **Stopped**: the owner stopped it. No orders, and the stop order is cancelled. It stays until the
  owner flattens any position left and closes it.

## Phoenix and Flight accounts hgrid touches

hgrid passes these through, and checks their addresses so a caller can't substitute others.

| Account | Used by | Checked against |
|---|---|---|
| Phoenix program, log authority, global configuration | every CPI | constants |
| Global trader index and active trader buffer (the "tail") | collateral moves, orders | the global configuration's headers, as the Hedgin vault does |
| Perp asset map | orders, withdraw, stops | the global configuration |
| Orderbook, spline collection | orders, cancels, stops | `grid.orderbook`; spline derived from it |
| Global vault, withdraw queue, canonical mint | deposit, withdraw | the global configuration |
| Ember program, state, vault | deposit (wrap USDC), withdraw (unwrap) | constants |
| Hawkeye program | IOC orders (opening, close) | constant |
| Flight program, global state | every order | constants |
| Flight builder authority, builder state, builder trader | every order | `ProtocolConfig` |
| Cross trader, child trader | all of the above | derived from the UserAccount and `child_index` |

The Phoenix CPI layer (instruction encodings, account offsets, tail validation, return-data parsing) is
carried over from the Hedgin vault's `protocol/phoenix.rs`. New: the isolated-child instructions
(`register_trader` with isolated margin, `sync_parent_to_child`, `transfer_collateral`,
`transfer_collateral_child_to_parent`) and Flight's proxy.

## Who can change what

| | Owner | Relayer | Admin | Anyone |
|---|---|---|---|---|
| ProtocolConfig | | | all fields | read |
| UserAccount | create, close | | | read |
| Collateral (cross ↔ wallet) | deposit, withdraw | **nothing** | **nothing** | |
| Collateral (cross ↔ child) | into a child at creation and `grid_add_margin`; back at `grid_close` | **nothing** | **nothing** | |
| Grid parameters | set at creation; stops any time | arm the stored stops (`grid_arm_stops`) | | |
| Grid status | stop, close | halt | | |
| Grid orders | cancel (via stop) | place (checked), cancel | | |
| Fee rate of a grid | | | only for grids created after the change | |
