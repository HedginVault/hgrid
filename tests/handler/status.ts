import { getFlightFeeCapBps } from "../../utils/flight";
import { getConditionalOrdersPda, getConfigPda, getTraderPda, getUserAccountPda } from "../../utils/pda";
import {
  getPhoenixMarket,
  getPhoenixTrader,
  getPhoenixTraderState,
  lotsToBase,
  parseArmedConditionalOrder,
  PhoenixMarket,
  quoteLotsToUsd,
  ticksToUsd,
} from "../../utils/phoenix";
import { PHOENIX_API_URL } from "../../utils/constants";
import { fetchConfig } from "./context";
import { OWNER } from "./params";
import { connection, log, orWallet, program } from "./setup";

/// Indices of the set bits of a u128 bitmap.
function bits(mask: { toString(): string }) {
  const value = BigInt(mask.toString());
  const set: number[] = [];
  for (let i = 0; i < 128; i++) if ((value >> BigInt(i)) & BigInt(1)) set.push(i);
  return set;
}

const variant = (value: object) => Object.keys(value)[0];

async function marketSymbols(): Promise<Map<number, string>> {
  const response = await fetch(`${PHOENIX_API_URL}/v1/view/exchange/markets`);
  const markets: any[] = response.ok ? await response.json() : [];
  return new Map(markets.map((market) => [market.assetId, market.symbol]));
}

/// Read-only: ProtocolConfig, the UserAccount (bitmaps decoded), each Grid with its child's
/// collateral, position, armed stop and resting orders. Resting orders come from Phoenix's indexer
/// (`/v1/trader/state`), so they reflect mainnet, not a local fork.
describe("hgrid", () => {
  it("status", async () => {
    const config = await fetchConfig();
    log("ProtocolConfig", config ? { address: getConfigPda(), ...config } : "not initialized");
    log("Flight fee cap (bps)", await getFlightFeeCapBps(connection));

    const owner = orWallet(OWNER);
    const address = getUserAccountPda(owner);
    const user = await program.account.userAccount.fetchNullable(address);
    if (!user) return log("UserAccount", `none for ${owner.toBase58()}`);

    log("UserAccount", {
      address,
      owner: user.owner,
      crossTrader: user.crossTrader,
      openGrids: user.openGrids,
      childrenRegistered: bits(user.childrenRegistered),
      childrenInUse: bits(user.childrenInUse),
    });

    const cross = await getPhoenixTrader(connection, getTraderPda(address, 0));
    log(
      "Cross trader",
      cross && {
        collateralUsdc: quoteLotsToUsd(cross.quoteLotCollateral),
        flags: cross.flags,
        isReady: cross.isReady,
        withdrawQueueNode: cross.withdrawQueueNode,
      }
    );

    let indexed: any = null;
    try {
      indexed = await getPhoenixTraderState(address);
    } catch (error) {
      log("Phoenix indexer", `unavailable: ${(error as Error).message.slice(0, 120)}`);
    }

    const symbols = await marketSymbols();
    const markets = new Map<string, PhoenixMarket>();
    const grids = await program.account.grid.all([{ memcmp: { offset: 8, bytes: address.toBase58() } }]);
    // cross grids (child index 0) first, by market
    grids.sort((a, b) => a.account.childIndex - b.account.childIndex || a.account.assetId - b.account.assetId);
    if (!grids.length) log("Grids", "none");

    for (const { publicKey, account: grid } of grids) {
      const symbol = symbols.get(grid.assetId) ?? null;
      let market: PhoenixMarket | null = null;
      if (symbol) {
        market = markets.get(symbol) ?? (await getPhoenixMarket(symbol));
        markets.set(symbol, market);
      }
      const usd = (ticks: { toString(): string }) =>
        market ? ticksToUsd(market, BigInt(ticks.toString())) : ticks.toString();
      const base = (lots: { toString(): string }) =>
        market ? lotsToBase(market, BigInt(lots.toString())) : lots.toString();

      const isCross = "cross" in grid.marginMode;
      const label = isCross ? `cross ${symbol ?? grid.assetId}` : `${grid.childIndex}`;

      log(`Grid ${label}`, {
        address: publicKey,
        symbol,
        marginMode: variant(grid.marginMode),
        mode: variant(grid.mode),
        status: variant(grid.status),
        haltReason: variant(grid.haltReason),
        lowerUsd: usd(grid.lowerTicks),
        stepUsd: usd(grid.stepTicks),
        levels: grid.levels,
        startLevel: grid.startLevel,
        size: base(grid.sizeLots),
        maxLong: base(grid.maxLongLots),
        maxShort: base(grid.maxShortLots),
        feeBps: grid.feeBps,
        marginUsdc: quoteLotsToUsd(BigInt(grid.marginQuoteLots.toString())),
        openBase: base(grid.openBaseLots),
        stopLossUsd: usd(grid.stopLossTicks),
        takeProfitUsd: usd(grid.takeProfitTicks),
      });

      const trader = await getPhoenixTrader(connection, grid.trader);
      const position = trader?.positions.find((entry) => entry.assetId === grid.assetId);
      const conditional = await connection.getAccountInfo(getConditionalOrdersPda(grid.trader));
      log(
        isCross ? `Cross trader (${symbol ?? grid.assetId})` : `Child ${grid.childIndex}`,
        trader && {
          address: grid.trader,
          collateralUsdc: quoteLotsToUsd(trader.quoteLotCollateral),
          position: position ? base(position.baseLots) : 0,
          entryNotionalUsdc: position ? quoteLotsToUsd(-position.virtualQuoteLots) : 0,
          flags: trader.flags,
          hot: trader.isHot,
          armedStop: conditional ? parseArmedConditionalOrder(conditional.data, grid.assetId) : null,
        }
      );

      const subaccount = indexed?.snapshot?.subaccounts?.find((s: any) => s.subaccountIndex === grid.childIndex);
      const rows = (subaccount?.orders ?? [])
        .filter((event: any) => !symbol || event.symbol === symbol)
        .flatMap((event: any) => event.orders ?? []);
      log(
        `Resting orders ${label} (indexer)`,
        rows.map((row: any) => `${row.side} ${row.sizeRemainingLots} lots @ $${row.priceUsd}`)
      );
    }
  });
});
