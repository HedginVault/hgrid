import { PublicKey } from "@solana/web3.js";

// Inputs under test, update before running a handler. Prices are in USD and sizes in base units
// (e.g. SOL); handlers convert them to ticks and lots with the market's Phoenix parameters.
// `PublicKey.default` placeholders are either required (checked by requireParam) or, where noted,
// mean "the provider wallet".

/// Phoenix perp market symbol, see https://perp-api.phoenix.trade/v1/view/exchange/markets.
export const SYMBOL = "SOL";

/// Owner of the UserAccount the grid handlers act on. Default: the provider wallet. Set it when
/// running the relayer handlers from a relayer wallet.
export const OWNER = new PublicKey("11111111111111111111111111111111");

/// Child subaccount (1..=100) of the isolated grid the grid handlers act on, one grid per child; or
/// 0 for the cross grid on SYMBOL (on the cross account, one per market, no margin of its own).
export const CHILD_INDEX = 1;

// admin

/// config_initialize. Admin default: the provider wallet. Relayers: up to 4, the wallet when empty.
export const CONFIG = {
  admin: new PublicKey("11111111111111111111111111111111"),
  relayers: [] as PublicKey[],
  feeBps: 5, // at most MAX_FEE_BPS (10) = Flight's global cap
};

/// Flight builder that collects the fee: required by config_initialize. Its state is Flight's PDA
/// for the authority; its trader defaults to the authority's Phoenix cross account.
export const FLIGHT_BUILDER_AUTHORITY = new PublicKey("11111111111111111111111111111111");
export const FLIGHT_BUILDER_TRADER = new PublicKey("11111111111111111111111111111111");

/// config_update: only the fields set here change (null = keep).
export const UPDATE_CONFIG = {
  feeBps: null as number | null,
  relayers: null as PublicKey[] | null,
  paused: null as number | null, // bit 1 new grids, bit 2 grid_place_orders
};

/// admin_propose; admin_accept is then signed by this wallet.
export const NEW_ADMIN = new PublicKey("11111111111111111111111111111111");

// owner: funds

export const DEPOSIT_USDC = 100;
export const WITHDRAW_USDC = 50;

// owner: grids

/// grid_create. Levels are lowerUsd + i × stepUsd for i in 0..=levels; Neutral rests bids below
/// the start level and asks above it, Long and Short open a position first (IOC, worst price).
export const GRID = {
  mode: "neutral" as "neutral" | "long" | "short",
  lowerUsd: 52, // levels $52..$72 around SOL at ~$62 (2026-12-03), recentre before running
  stepUsd: 2,
  levels: 10,
  sizeBase: 0.1,
  startLevel: 5,
  openWorstUsd: 0, // Long: above the market, Short: below; ignored by Neutral
  marginUsdc: 50, // isolated only: moved from the cross account into the child
  stopLossUsd: 0, // 0 = none
  takeProfitUsd: 0, // 0 = none
};

/// grid_add_margin, isolated grids only.
export const ADD_MARGIN_USDC = 10;

/// grid_set_stops, 0 clears one.
export const STOPS = { stopLossUsd: 0, takeProfitUsd: 0 };

/// grid_close_position: base size to close (0 = the whole position) and the IOC's worst price.
/// CLOSE_DIRECT=true goes straight to Phoenix without Flight (no builder fee).
export const CLOSE_POSITION = { sizeBase: 0, worstUsd: 0 };

// relayer

/// grid_place_orders: grid levels and sides, at most 12 per call. Empty: bids on the levels below
/// GRID.startLevel and asks above it, nearest first, capped at 12.
export const PLACE_ORDERS: { level: number; side: "bid" | "ask" }[] = [];

export const HALT_REASON: "stopFired" | "liquidated" | "other" = "other";
