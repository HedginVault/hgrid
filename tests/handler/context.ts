import { BN } from "@anchor-lang/core";
import { ASSOCIATED_TOKEN_PROGRAM_ID, getAssociatedTokenAddressSync, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import { PublicKey, SystemProgram } from "@solana/web3.js";
import {
  EMBER_PROGRAM_ID,
  EMBER_STATE,
  EMBER_VAULT,
  HEAP_FRAME_BYTES,
  HEAP_FRAME_ORDER_THRESHOLD,
  MAX_ORDERS_PER_CALL,
  PHOENIX_GLOBAL_CONFIGURATION,
  PHOENIX_LOG_AUTHORITY,
  PHOENIX_PROGRAM_ID,
  USDC_DECIMALS,
  USDC_MINT,
} from "../../utils/constants";
import { flightAccounts } from "../../utils/flight";
import {
  getConditionalOrdersPda,
  getConfigPda,
  getCrossGridPda,
  getGridPda,
  getTraderPda,
  getUserAccountPda,
} from "../../utils/pda";
import { getPhoenixExchange, getPhoenixMarket, PhoenixExchange, PhoenixMarket } from "../../utils/phoenix";
import { CHILD_INDEX, OWNER, SYMBOL } from "./params";
import { connection, log, orWallet, program, wallet } from "./setup";

export const usdc = (amount: number) => new BN(Math.round(amount * 10 ** USDC_DECIMALS));

export const phoenixAccounts = () => ({
  phoenixProgram: PHOENIX_PROGRAM_ID,
  logAuthority: PHOENIX_LOG_AUTHORITY,
  globalConfig: PHOENIX_GLOBAL_CONFIGURATION,
});

export const marketAccounts = (exchange: PhoenixExchange, market: PhoenixMarket) => ({
  perpAssetMap: exchange.perpAssetMap,
  orderbook: market.orderbook,
  splineCollection: market.splineCollection,
});

/// The owner's hgrid and Phoenix addresses: UserAccount, cross trader (subaccount 0), the grid's
/// trader and grid (child `childIndex`, or the cross grid on `assetId` when `childIndex` is 0),
/// and the UserAccount's USDC / canonical ATAs.
export function userAddresses(owner: PublicKey, childIndex: number, assetId: number, canonicalMint: PublicKey) {
  const account = getUserAccountPda(owner);
  const cross = getTraderPda(account, 0);
  const isCross = childIndex === 0;
  const trader = isCross ? cross : getTraderPda(account, childIndex);
  return {
    owner,
    account,
    cross,
    childIndex,
    isCross,
    trader,
    conditionalOrders: getConditionalOrdersPda(trader),
    grid: isCross ? getCrossGridPda(account, assetId) : getGridPda(account, childIndex),
    ownerUsdc: getAssociatedTokenAddressSync(USDC_MINT, owner, true),
    userUsdc: getAssociatedTokenAddressSync(USDC_MINT, account, true),
    userCanonical: getAssociatedTokenAddressSync(canonicalMint, account, true),
  };
}

export const fetchConfig = () => program.account.protocolConfig.fetchNullable(getConfigPda());

/// Everything a handler needs: Phoenix exchange accounts and tail, the market (from the grid when
/// it exists), the config, the user's addresses, and the accounts of each instruction.
export async function getContext(owner = orWallet(OWNER), childIndex = CHILD_INDEX) {
  const exchange = await getPhoenixExchange(connection);
  const market = await getPhoenixMarket(SYMBOL);
  const config = await fetchConfig();
  const user = userAddresses(owner, childIndex, market.assetId, exchange.canonicalMint);
  const grid = await program.account.grid.fetchNullable(user.grid);

  if (grid && !grid.orderbook.equals(market.orderbook))
    throw new Error(`Grid ${user.grid.toBase58()} trades another market than ${SYMBOL}, fix SYMBOL in params.ts`);

  log("Owner", user.owner);
  log("UserAccount", user.account);
  log(user.isCross ? "Cross" : `Child ${childIndex}`, user.trader);
  log("Grid", user.grid);

  const requireConfig = () => {
    if (!config) throw new Error("ProtocolConfig not initialized, run config-initialize first");
    return config;
  };

  // one builder per instruction, accounts in the program's order

  const userInitialize = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    crossTrader: user.cross,
    userUsdc: user.userUsdc,
    userCanonical: user.userCanonical,
    usdcMint: USDC_MINT,
    canonicalMint: exchange.canonicalMint,
    phoenix: phoenixAccounts(),
    tokenProgram: TOKEN_PROGRAM_ID,
    associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
    systemProgram: SystemProgram.programId,
  });

  const userDeposit = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    crossTrader: user.cross,
    ownerUsdc: user.ownerUsdc,
    userUsdc: user.userUsdc,
    userCanonical: user.userCanonical,
    usdcMint: USDC_MINT,
    canonicalMint: exchange.canonicalMint,
    globalVault: exchange.globalVault,
    emberProgram: EMBER_PROGRAM_ID,
    emberState: EMBER_STATE,
    emberVault: EMBER_VAULT,
    phoenix: phoenixAccounts(),
    tokenProgram: TOKEN_PROGRAM_ID,
  });

  const userWithdraw = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    crossTrader: user.cross,
    ownerUsdc: user.ownerUsdc,
    userUsdc: user.userUsdc,
    userCanonical: user.userCanonical,
    usdcMint: USDC_MINT,
    canonicalMint: exchange.canonicalMint,
    globalVault: exchange.globalVault,
    perpAssetMap: exchange.perpAssetMap,
    withdrawQueue: exchange.withdrawQueue,
    emberProgram: EMBER_PROGRAM_ID,
    emberState: EMBER_STATE,
    emberVault: EMBER_VAULT,
    phoenix: phoenixAccounts(),
    tokenProgram: TOKEN_PROGRAM_ID,
  });

  const userClaimWithdrawal = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    ownerUsdc: user.ownerUsdc,
    userUsdc: user.userUsdc,
    userCanonical: user.userCanonical,
    usdcMint: USDC_MINT,
    canonicalMint: exchange.canonicalMint,
    emberProgram: EMBER_PROGRAM_ID,
    emberState: EMBER_STATE,
    emberVault: EMBER_VAULT,
    globalConfig: PHOENIX_GLOBAL_CONFIGURATION,
    tokenProgram: TOKEN_PROGRAM_ID,
  });

  const userClose = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    crossTrader: user.cross,
    userUsdc: user.userUsdc,
    userCanonical: user.userCanonical,
    globalConfig: PHOENIX_GLOBAL_CONFIGURATION,
    tokenProgram: TOKEN_PROGRAM_ID,
  });

  const gridCreate = (signer = wallet.publicKey) => ({
    owner: signer,
    config: getConfigPda(),
    userAccount: user.account,
    grid: user.grid,
    crossTrader: user.cross,
    trader: user.trader,
    conditionalOrders: user.conditionalOrders,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
    flight: flightAccounts(requireConfig()),
    systemProgram: SystemProgram.programId,
  });

  const gridAddMargin = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    grid: user.grid,
    crossTrader: user.cross,
    trader: user.trader,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  const gridSetStops = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    grid: user.grid,
    trader: user.trader,
    conditionalOrders: user.conditionalOrders,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
    systemProgram: SystemProgram.programId,
  });

  const gridStop = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    grid: user.grid,
    trader: user.trader,
    conditionalOrders: user.conditionalOrders,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  /// Without the six optional Flight accounts, which the handler adds (or nulls).
  const gridClosePosition = (signer = wallet.publicKey) => ({
    owner: signer,
    config: getConfigPda(),
    userAccount: user.account,
    grid: user.grid,
    trader: user.trader,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  const gridClose = (signer = wallet.publicKey) => ({
    owner: signer,
    userAccount: user.account,
    grid: user.grid,
    crossTrader: user.cross,
    trader: user.trader,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  /// Accounts shared by the relayer instructions.
  const relayerGrid = (relayer: PublicKey) => ({
    relayer,
    config: getConfigPda(),
    userAccount: user.account,
    grid: user.grid,
    trader: user.trader,
  });

  const gridPlaceOrders = (relayer = wallet.publicKey) => ({
    ...relayerGrid(relayer),
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
    flight: flightAccounts(requireConfig()),
  });

  const gridCancelOrders = (relayer = wallet.publicKey) => ({
    ...relayerGrid(relayer),
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  const gridHalt = gridCancelOrders;

  /// Without the Flight accounts: the script adds them, or nulls for the direct path.
  const gridRelayerClose = (relayer = wallet.publicKey) => ({
    ...relayerGrid(relayer),
    owner: user.owner,
    crossTrader: user.cross,
    conditionalOrders: user.conditionalOrders,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
  });

  const gridArmStops = (relayer = wallet.publicKey) => ({
    ...relayerGrid(relayer),
    conditionalOrders: user.conditionalOrders,
    phoenix: phoenixAccounts(),
    market: marketAccounts(exchange, market),
    systemProgram: SystemProgram.programId,
  });

  return {
    exchange,
    market,
    config,
    requireConfig,
    user,
    grid,
    requireGrid: () => {
      if (!grid)
        throw new Error(`No ${user.isCross ? "cross grid" : `grid at child ${childIndex}`}, run grid-create first`);
      return grid;
    },
    accounts: {
      userInitialize,
      userDeposit,
      userWithdraw,
      userClaimWithdrawal,
      userClose,
      gridCreate,
      gridAddMargin,
      gridSetStops,
      gridStop,
      gridClosePosition,
      gridClose,
      gridPlaceOrders,
      gridCancelOrders,
      gridHalt,
      gridArmStops,
      gridRelayerClose,
    },
  };
}

export type Level = { level: number; side: "bid" | "ask" };

export const toSide = (side: "bid" | "ask") => (side === "bid" ? { bid: {} } : { ask: {} });

/// Level-based grid_place_orders input: `orders` as given, or, when empty, bids on the levels below
/// `startLevel` and asks above it, nearest first, at most 12.
export function gridOrders(orders: Level[], levels: number, startLevel: number) {
  const chosen: Level[] = orders.length
    ? orders
    : Array.from({ length: levels + 1 }, (_, level) => level)
        .filter((level) => level !== startLevel)
        .sort((a, b) => Math.abs(a - startLevel) - Math.abs(b - startLevel))
        .map((level) => ({ level, side: level < startLevel ? ("bid" as const) : ("ask" as const) }));
  const capped = chosen.slice(0, MAX_ORDERS_PER_CALL);

  return {
    orders: capped.map(({ level, side }) => ({ level, side: toSide(side) })),
    /// RequestHeapFrame(262144) above about five orders.
    heapFrameBytes: capped.length > HEAP_FRAME_ORDER_THRESHOLD ? HEAP_FRAME_BYTES : undefined,
    levels: capped,
  };
}
