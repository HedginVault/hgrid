import { BN } from "@anchor-lang/core";
import { baseToLots, usdToTicks } from "../../utils/phoenix";
import { getContext, usdc } from "./context";
import { CHILD_INDEX, GRID } from "./params";
import { log, program, run } from "./setup";

/// Isolated (CHILD_INDEX 1..=100): registers the child on first use and funds it with the margin
/// from the cross account. Cross (CHILD_INDEX 0): trades on the cross account. Then opens a
/// Long/Short position through Flight (fee 0) and arms the stops, in one transaction.
describe("hgrid", () => {
  it("grid_create", async () => {
    const { exchange, market, user, accounts } = await getContext();
    const ticks = (usd: number) => new BN(usd ? usdToTicks(market, usd) : 0);

    const args = {
      margin: user.isCross
        ? { cross: { assetId: market.assetId } }
        : {
            isolated: {
              childIndex: CHILD_INDEX,
              amount: usdc(GRID.marginUsdc),
            },
          },
      mode: { [GRID.mode]: {} } as any,
      lowerTicks: ticks(GRID.lowerUsd),
      stepTicks: ticks(GRID.stepUsd),
      levels: GRID.levels,
      sizeLots: new BN(baseToLots(market, GRID.sizeBase)),
      startLevel: GRID.startLevel,
      openWorstPriceTicks: ticks(GRID.openWorstUsd),
      stopLossTicks: ticks(GRID.stopLossUsd),
      takeProfitTicks: ticks(GRID.takeProfitUsd),
    };
    log("Market", market);
    log("Args", args);

    const ix = await program.methods
      .gridCreate(args)
      .accountsPartial(accounts.gridCreate())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
