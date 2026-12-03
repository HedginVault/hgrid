import { getContext } from "./context";
import { program, run } from "./setup";

/// Relayer only: cancels all of the child's resting orders (`CancelArg::All`).
describe("hgrid", () => {
  it("grid_cancel_orders", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .gridCancelOrders({ all: {} } as any)
      .accountsPartial(accounts.gridCancelOrders())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
