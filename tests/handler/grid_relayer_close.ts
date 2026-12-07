import { BN } from "@anchor-lang/core";
import { flightAccounts } from "../../utils/flight";
import { getPhoenixTrader, usdToTicks } from "../../utils/phoenix";
import { getContext } from "./context";
import { CLOSE_POSITION } from "./params";
import { connection, log, program, run } from "./setup";

/// RELAYER_CLOSE_REASON: takeProfit, stopLoss or other (default). CLOSE_DIRECT=true sends the IOC
/// straight to Phoenix (no builder fee); otherwise it goes through Flight at the grid's fee.
const REASON = process.env.RELAYER_CLOSE_REASON ?? "other";
const DIRECT = process.env.CLOSE_DIRECT === "true";

/// Relayer only: cancels the grid's orders and stop, closes its whole position at market down to
/// CLOSE_POSITION.worstUsd and closes the grid, its rent to the owner.
describe("hgrid", () => {
  it("grid_relayer_close", async () => {
    const { exchange, market, accounts, requireConfig, requireGrid, user } = await getContext();
    const grid = requireGrid();
    if (!["takeProfit", "stopLoss", "other"].includes(REASON)) throw new Error(`Unknown RELAYER_CLOSE_REASON ${REASON}`);
    if (!CLOSE_POSITION.worstUsd) throw new Error("Set CLOSE_POSITION.worstUsd in params.ts");

    const trader = await getPhoenixTrader(connection, user.trader);
    log("Position (lots)", trader?.positions.find((p) => p.assetId === grid.assetId)?.baseLots ?? 0n);
    log("Reason", REASON);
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
      .gridRelayerClose({
        worstPriceTicks: new BN(usdToTicks(market, CLOSE_POSITION.worstUsd)),
        reason: { [REASON]: {} } as any,
      })
      .accountsPartial({ ...accounts.gridRelayerClose(), ...flight })
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
