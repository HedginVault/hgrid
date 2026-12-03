import { getContext } from "./context";
import { program, run } from "./setup";

/// Relayer only: cancels all of the child's resting orders (`CancelArg::All`).
describe("hgrid", () => {
  it("cancel_orders", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();

    const ix = await program.methods
      .cancelOrders({ all: {} } as any)
      .accountsPartial(accounts.relayerGrid())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
