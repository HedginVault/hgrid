import { ticksToUsd } from "../../utils/phoenix";
import { getContext, gridOrders } from "./context";
import { PLACE_ORDERS } from "./params";
import { log, program, run } from "./setup";

/// Relayer only (the provider wallet must be in config.relayers). Limit orders at the grid's level
/// prices and size, through Flight at the grid's fee; more than 5 orders add RequestHeapFrame(262144).
describe("hgrid", () => {
  it("grid_place_orders", async () => {
    const { exchange, market, accounts, requireGrid } = await getContext();
    const grid = requireGrid();

    const { orders, heapFrameBytes, levels } = gridOrders(PLACE_ORDERS, grid.levels, grid.startLevel);
    const price = (level: number) => ticksToUsd(market, grid.lowerTicks.toNumber() + level * grid.stepTicks.toNumber());
    log("Orders", levels.map(({ level, side }) => `${side} level ${level} @ $${price(level)}`));

    const ix = await program.methods
      .gridPlaceOrders(orders as any)
      .accountsPartial(accounts.gridPlaceOrders())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix], { heapFrameBytes });
  });
});
