import { getContext } from "./context";
import { program, run } from "./setup";

/// Needs a stopped grid with no position: sweeps the child's collateral back to the cross account
/// and closes the Grid (the child stays registered for reuse).
describe("hgrid", () => {
  it("grid_close", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .gridClose()
      .accountsPartial(accounts.gridClose())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
