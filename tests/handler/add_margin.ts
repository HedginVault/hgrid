import { getContext, usdc } from "./context";
import { ADD_MARGIN_USDC } from "./params";
import { log, program, run } from "./setup";

/// Moves USDC from the cross account into the grid's child.
describe("hgrid", () => {
  it("add_margin", async () => {
    const { exchange, accounts, requireGrid } = await getContext();
    requireGrid();
    log("Amount (USDC)", ADD_MARGIN_USDC);

    const ix = await program.methods
      .addMargin(usdc(ADD_MARGIN_USDC))
      .accountsPartial(accounts.ownerGrid())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
