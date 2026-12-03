import { getContext } from "./context";
import { program, run } from "./setup";

/// Relayer only: places the grid's stored stops once the child holds a position.
describe("hgrid", () => {
  it("arm_stops", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .armStops()
      .accountsPartial(accounts.relayerGrid())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
