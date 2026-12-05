import { BN } from "@anchor-lang/core";
import { flightAccounts } from "../../utils/flight";
import { baseToLots, getPhoenixTrader, usdToTicks } from "../../utils/phoenix";
import { getContext } from "./context";
import { CLOSE_POSITION } from "./params";
import { connection, log, program, run } from "./setup";

/// CLOSE_DIRECT=true sends the reduce-only IOC straight to Phoenix (no builder fee); otherwise it
/// goes through Flight at the grid's fee.
const DIRECT = process.env.CLOSE_DIRECT === "true";

describe("hgrid", () => {
  it("grid_close_position", async () => {
    const { exchange, market, accounts, requireConfig, requireGrid, user } = await getContext();
    const grid = requireGrid();
    if (!CLOSE_POSITION.worstUsd) throw new Error("Set CLOSE_POSITION.worstUsd in params.ts");

    const trader = await getPhoenixTrader(connection, user.trader);
    const position = trader?.positions.find((p) => p.assetId === grid.assetId)?.baseLots ?? 0n;
    const lots = CLOSE_POSITION.sizeBase ? BigInt(baseToLots(market, CLOSE_POSITION.sizeBase)) : position < 0n ? -position : position;
    log("Position (lots)", position);
    log("Closing (lots)", lots);
    log("Path", DIRECT ? "direct" : "Flight");

    const flight = DIRECT
      ? {
          flightProgram: null,
          flightGlobalState: null,
          builderAuthority: null,
          builderTrader: null,
          builderState: null,
          hawkeyeProgram: null,
        }
      : flightAccounts(requireConfig());

    const ix = await program.methods
      .gridClosePosition({
        lots: new BN(lots.toString()),
        worstPriceTicks: new BN(usdToTicks(market, CLOSE_POSITION.worstUsd)),
      })
      .accountsPartial({ ...accounts.gridClosePosition(), ...flight })
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
