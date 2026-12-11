# QA scripts

`tests/handler/` has one script per instruction for testing against a live cluster where hgrid is
deployed (mainnet, or a Surfpool mainnet fork). Each script builds one transaction, simulates it and
prints the logs and compute units. It only sends when `SEND=true`.

1. `yarn install`, and `anchor build` so `target/idl` and `target/types` are current.
2. Set the wallet under `[provider]` in `Anchor.toml` and pick the cluster per run with
   `--provider.cluster <url>` (Anchor.toml stays on `localnet`).
3. Fill in `tests/handler/params.ts`: market `SYMBOL`, `CHILD_INDEX` (1..=100 for an isolated grid,
   0 for the cross grid on `SYMBOL`), `FLIGHT_BUILDER_AUTHORITY`
   (required by config-initialize), grid prices in USD and sizes in base units (converted to ticks
   and lots with the market's Phoenix parameters), amounts in USDC. `PLACE_ORDERS` is a list of
   `{ level, side }`; empty places bids below the start level and asks above it (12 at most).
4. Run a handler by kebab-case name:

```sh
anchor run status --provider.cluster <url>                     # read-only
anchor run grid-create --provider.cluster <url>                # simulate only
SEND=true anchor run grid-create --provider.cluster <url>      # simulate and send
CLOSE_DIRECT=true anchor run grid-close-position --provider.cluster <url>  # skip Flight
RELAYER_CLOSE_REASON=takeProfit anchor run grid-relayer-close --provider.cluster <url>  # worst price: CLOSE_POSITION.worstUsd
```

Full flow: `config-initialize` → `user-initialize` → `phoenix-onboard` → `user-deposit` → `grid-create` →
`grid-place-orders` → (`grid-set-stops`, `grid-arm-stops`, `grid-add-margin`, `grid-cancel-orders`, `grid-halt`) →
`grid-stop` → `grid-close-position` → `grid-close` → `user-withdraw` (→ `user-claim-withdrawal` if queued) →
`user-close`. Relayer handlers (`grid-place-orders`, `grid-cancel-orders`, `grid-halt`, `grid-arm-stops`, `grid-relayer-close`) need the
wallet in `config.relayers`; set `OWNER` to act on another wallet's UserAccount.

Actions that aren't program instructions:

- `phoenix-onboard`: onboards the UserAccount's cross trader through Phoenix's builder API
  (mainnet; PDA traders need it after `user-initialize`, children inherit through `sync_parent_to_child`).
- `builder-claim-fees`: accepts the Phoenix escrow requests that pay maker-fill builder fees,
  signed by the builder authority.
- `status`: config, UserAccount, grids, children and resting orders (orders from Phoenix's indexer,
  so mainnet only).
- `fork-enable-trader`: **fork only**, writes the onboarded flags into the cross and child traders
  with Surfpool's `surfnet_setAccount` in place of `phoenix-onboard`.

On a Surfpool fork (`surfpool start --rpc-url <mainnet rpc> --no-tui`), deploy
`target/deploy/hgrid.so` at the program id with your wallet as upgrade authority, fund the wallet's
USDC with `surfnet_setTokenAccount`, then run the flow above with `fork-enable-trader` instead of
`phoenix-onboard`. Phoenix, Flight and Hawkeye are SBPF v3 programs on mainnet: Surfpool 1.0.1
can't load them ("invalid account data"), so use a Surfpool release that executes SBPF v3. Solana
CLI 3.1 also refuses to deploy a v3 `hgrid.so`; build a copy with
`cargo build-sbf --manifest-path programs/hgrid/Cargo.toml --arch v1 --sbf-out-dir <dir>` for the fork.

## Environment

| Variable | Effect |
|---|---|
| `SEND=true` | Sends the transaction after simulating it. Without it, every script only simulates. |
| `CLOSE_DIRECT=true` | `grid-close-position` and `grid-relayer-close` go straight to Phoenix, without Flight and without the builder fee. |
| `RELAYER_CLOSE_REASON` | Reason emitted by `grid-relayer-close` (`takeProfit`, `stopLoss`, `other`). |
