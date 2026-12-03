import { getContext } from "./context";
import { program, run } from "./setup";

/// Cancels the grid's resting orders and its stop; the position stays (close-position exits it).
describe("hgrid", () => {
  it("stop_grid", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .stopGrid()
      .accountsPartial(accounts.ownerGrid())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
