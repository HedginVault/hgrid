import { AccountMeta, Connection, PublicKey } from "@solana/web3.js";
import {
  CAPABILITY_HOT,
  PHOENIX_API_URL,
  PHOENIX_GLOBAL_CONFIGURATION,
  PHOENIX_PROGRAM_ID,
  TRADER_READY_FLAGS,
  USDC_DECIMALS,
} from "./constants";
import { getSplineCollectionPda } from "./pda";

const readKey = (data: Buffer, offset: number) => new PublicKey(data.subarray(offset, offset + 32));
const find = (seeds: Buffer[]) => PublicKey.findProgramAddressSync(seeds, PHOENIX_PROGRAM_ID)[0];

export type PhoenixExchange = {
  canonicalMint: PublicKey;
  globalVault: PublicKey;
  perpAssetMap: PublicKey;
  withdrawQueue: PublicKey;
  globalTraderIndex: PublicKey[];
  activeTraderBuffer: PublicKey[];
  /// Global trader index then active trader buffer, headers first: every hgrid instruction that
  /// touches a trader passes it as remaining accounts.
  tail: AccountMeta[];
};

export type PhoenixMarket = {
  symbol: string;
  assetId: number;
  orderbook: PublicKey;
  splineCollection: PublicKey;
  /// Quote atoms per base lot per tick, as the perp API reports it.
  tickSize: number;
  baseLotsDecimals: number;
};

export type PhoenixTrader = {
  address: PublicKey;
  authority: PublicKey;
  quoteLotCollateral: bigint;
  flags: number;
  withdrawQueueNode: number;
  maxPositions: number;
  pdaIndex: number;
  subaccountIndex: number;
  /// `(assetId, baseLots, virtualQuoteLots)` of each open position.
  positions: { assetId: number; baseLots: bigint; virtualQuoteLots: bigint }[];
  isReady: boolean;
  isHot: boolean;
};

/// Arena accounts are PDAs `[seed, [index]]`, index 0 being the header the global config names;
/// the header's `min(num_arenas, num_active_arenas)` counts the header itself.
async function getArenaAccounts(connection: Connection, header: PublicKey, seed: string) {
  const data = (await connection.getAccountInfo(header))!.data;
  const count = Math.min(data.readUInt16LE(52), data.readUInt16LE(54));
  const arenas = Array.from({ length: count - 1 }, (_, i) => find([Buffer.from(seed), Buffer.from([i + 1])]));
  return [header, ...arenas];
}

/// Exchange-wide accounts, read from the Phoenix global configuration the way the program checks them.
export async function getPhoenixExchange(connection: Connection): Promise<PhoenixExchange> {
  const data = (await connection.getAccountInfo(PHOENIX_GLOBAL_CONFIGURATION))!.data;
  const globalTraderIndex = await getArenaAccounts(connection, readKey(data, 392), "global_trader_index");
  const activeTraderBuffer = await getArenaAccounts(connection, readKey(data, 424), "active_trader_buffer");

  return {
    canonicalMint: readKey(data, 296),
    globalVault: readKey(data, 328),
    perpAssetMap: readKey(data, 360),
    withdrawQueue: readKey(data, 472),
    globalTraderIndex,
    activeTraderBuffer,
    tail: [...globalTraderIndex, ...activeTraderBuffer].map((pubkey) => ({
      pubkey,
      isSigner: false,
      isWritable: true,
    })),
  };
}

export async function getPhoenixMarket(symbol: string): Promise<PhoenixMarket> {
  const response = await fetch(`${PHOENIX_API_URL}/v1/view/exchange/market/${encodeURIComponent(symbol)}`);
  if (!response.ok) throw new Error(`Phoenix market ${symbol}: ${response.status} ${await response.text()}`);

  const market = await response.json();
  const orderbook = new PublicKey(market.marketPubkey);

  return {
    symbol: market.symbol,
    assetId: market.assetId,
    orderbook,
    splineCollection: getSplineCollectionPda(orderbook),
    tickSize: market.tickSize,
    baseLotsDecimals: market.baseLotsDecimals,
  };
}

// Unit conversions, the same formula as the Rise fixture's `price_usd_to_ticks`:
// ticks = usd × 10^quote_decimals / (tick_size × 10^base_lots_decimals).

const ticksPerUsd = (market: PhoenixMarket) =>
  10 ** USDC_DECIMALS / (market.tickSize * 10 ** market.baseLotsDecimals);

export const usdToTicks = (market: PhoenixMarket, usd: number) => Math.floor(usd * ticksPerUsd(market) + 1e-9);

export const ticksToUsd = (market: PhoenixMarket, ticks: number | bigint) => Number(ticks) / ticksPerUsd(market);

export const baseToLots = (market: PhoenixMarket, base: number) =>
  Math.round(base * 10 ** market.baseLotsDecimals);

export const lotsToBase = (market: PhoenixMarket, lots: number | bigint) =>
  Number(lots) / 10 ** market.baseLotsDecimals;

/// Phoenix collateral is in quote lots of 1 USDC atom.
export const quoteLotsToUsd = (lots: number | bigint) => Number(lots) / 10 ** USDC_DECIMALS;

export function parsePhoenixTrader(address: PublicKey, data: Buffer): PhoenixTrader {
  const flags = data.readUInt32LE(96);
  const count = Number(data.readBigUInt64LE(224));
  const positions = Array.from({ length: count }, (_, i) => 240 + 40 * i)
    .filter((entry) => entry + 40 <= data.length)
    .map((entry) => ({
      assetId: Number(data.readBigUInt64LE(entry)),
      baseLots: data.readBigInt64LE(entry + 8),
      virtualQuoteLots: data.readBigInt64LE(entry + 16),
    }))
    .filter((position) => position.assetId < 0xff00_0000);

  return {
    address,
    authority: readKey(data, 56),
    quoteLotCollateral: data.readBigInt64LE(88),
    flags,
    withdrawQueueNode: data.readUInt32LE(108),
    maxPositions: data.readUInt32LE(112),
    pdaIndex: data[154],
    subaccountIndex: data[155],
    positions,
    isReady: (flags & TRADER_READY_FLAGS) === TRADER_READY_FLAGS,
    isHot: (flags & CAPABILITY_HOT) !== 0,
  };
}

export async function getPhoenixTrader(connection: Connection, address: PublicKey): Promise<PhoenixTrader | null> {
  const info = await connection.getAccountInfo(address);
  return info ? parsePhoenixTrader(address, info.data) : null;
}

/// Slot of the first armed conditional order (slot 0 is reserved), as phoenix-cpi parses it.
export function parseArmedConditionalOrder(
  data: Buffer,
  assetId?: number
): { index: number; side: "bid" | "ask" } | null {
  const slots = Math.floor((data.length - 96) / 112);
  for (let index = 1; index < Math.min(slots, 255); index++) {
    const order = 96 + index * 112;
    // a cross account's stops cover several markets; the order's asset id is a u32 at 56
    if (assetId !== undefined && data.readUInt32LE(order + 56) !== assetId) continue;
    for (const trigger of [64, 88]) {
      const flags = data[order + trigger + 17];
      if (flags & 1) return { index, side: flags & (1 << 2) ? "bid" : "ask" };
    }
  }
  return null;
}

async function phoenixApi(path: string, body?: object) {
  const response = await fetch(`${PHOENIX_API_URL}${path}`, {
    method: body ? "POST" : "GET",
    headers: body ? { "Content-Type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!response.ok) throw new Error(`Phoenix ${path}: ${response.status} ${await response.text()}`);
  return response.json();
}

/// hgrid registers cross accounts with 32 positions (`CROSS_MAX_POSITIONS`).
const MAX_POSITIONS = 32;

/// Phoenix's public builder API returns the onboarding instructions, co-signed later by its onboarder.
export const buildPhoenixRegisterIxs = (traderAuthority: PublicKey, txFeePayer: PublicKey) =>
  phoenixApi("/v1/exchange/build-register-ixs", {
    traderAuthority: traderAuthority.toBase58(),
    txFeePayer: txFeePayer.toBase58(),
    maxPositions: MAX_POSITIONS,
  });

export const sendPhoenixRegisterIxs = (transaction: string, traderAuthority: PublicKey, txFeePayer: PublicKey) =>
  phoenixApi("/v1/exchange/send-register-ixs", {
    transaction,
    traderAuthority: traderAuthority.toBase58(),
    txFeePayer: txFeePayer.toBase58(),
    maxPositions: MAX_POSITIONS,
    traderPdaIndex: 0,
    traderSubaccountIndex: 0,
  });

/// Indexed state of every subaccount of `authority` (positions, resting orders, escrow requests).
/// It reflects mainnet, not a local fork.
export const getPhoenixTraderState = (authority: PublicKey) =>
  phoenixApi(`/v1/trader/state/${authority.toBase58()}`);
