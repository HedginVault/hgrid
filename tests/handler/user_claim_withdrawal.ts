import { getContext } from "./context";
import { program, run } from "./setup";

/// Pays out a queued withdrawal once Phoenix's crank delivered the canonical tokens.
describe("hgrid", () => {
  it("user_claim_withdrawal", async () => {
    const { accounts } = await getContext();

    const ix = await program.methods
      .userClaimWithdrawal()
      .accountsPartial(accounts.userClaimWithdrawal())
      .instruction();

    await run([ix]);
  });
});
