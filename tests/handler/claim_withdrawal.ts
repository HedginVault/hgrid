import { getContext } from "./context";
import { program, run } from "./setup";

/// Pays out a queued withdrawal once Phoenix's crank delivered the canonical tokens.
describe("hgrid", () => {
  it("claim_withdrawal", async () => {
    const { exchange, accounts } = await getContext();

    const ix = await program.methods
      .claimWithdrawal()
      .accountsPartial(accounts.funds())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
