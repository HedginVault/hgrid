import { BN } from "@anchor-lang/core";
import { usdToTicks } from "../../utils/phoenix";
import { getContext } from "./context";
import { STOPS } from "./params";
import { log, program, run } from "./setup";

/// Stores the stop prices (0 clears one) and re-arms the child's conditional order when it holds a position.
describe("hgrid", () => {
  it("grid_set_stops", async () => {
    const { exchange, market, accounts, requireGrid } = await getContext();
    requireGrid();
    const ticks = (usd: number) => new BN(usd ? usdToTicks(market, usd) : 0);
    log("Stops (USD)", STOPS);

    const ix = await program.methods
      .gridSetStops({ stopLossTicks: ticks(STOPS.stopLossUsd), takeProfitTicks: ticks(STOPS.takeProfitUsd) })
      .accountsPartial(accounts.gridSetStops())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
