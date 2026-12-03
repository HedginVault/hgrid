import { getContext } from "./context";
import { HALT_REASON } from "./params";
import { log, program, run } from "./setup";

/// Relayer only: cancels the grid's orders and marks it Halted with a reason.
describe("hgrid", () => {
  it("grid_halt", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();
    log("Reason", HALT_REASON);

    const ix = await program.methods
      .gridHalt({ [HALT_REASON]: {} } as any)
      .accountsPartial(accounts.gridHalt())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
