import { getContext } from "./context";
import { program, run } from "./setup";

/// Cancels the grid's resting orders and its stop; the position stays (grid-close-position exits it).
describe("hgrid", () => {
  it("grid_stop", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .gridStop()
      .accountsPartial(accounts.gridStop())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
