import { getContext, usdc } from "./context";
import { DEPOSIT_USDC } from "./params";
import { log, program, run } from "./setup";

/// Owner USDC -> Ember canonical -> the cross account.
describe("hgrid", () => {
  it("user_deposit", async () => {
    const { exchange, accounts } = await getContext();
    log("Amount (USDC)", DEPOSIT_USDC);

    const ix = await program.methods
      .userDeposit(usdc(DEPOSIT_USDC))
      .accountsPartial(accounts.userDeposit())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
