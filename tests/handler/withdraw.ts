import { getContext, usdc } from "./context";
import { WITHDRAW_USDC } from "./params";
import { log, program, run } from "./setup";

/// Withdraws from the cross account to the owner's USDC ATA; queued (claim-withdrawal later) when
/// Phoenix's withdraw throttle is exhausted.
describe("hgrid", () => {
  it("withdraw", async () => {
    const { exchange, accounts } = await getContext();
    log("Amount (USDC)", WITHDRAW_USDC);

    const ix = await program.methods
      .withdraw(usdc(WITHDRAW_USDC))
      .accountsPartial(accounts.funds())
      .remainingAccounts(exchange.tail)
      .instruction();

    await run([ix]);
  });
});
