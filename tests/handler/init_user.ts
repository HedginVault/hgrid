import { getContext } from "./context";
import { program, run } from "./setup";

/// Creates the UserAccount, its USDC and canonical ATAs, and registers its Phoenix cross trader.
/// On mainnet, run phoenix-onboard next so the cross trader gets its capability flags.
describe("hgrid", () => {
  it("init_user", async () => {
    const { accounts } = await getContext();

    const ix = await program.methods.initUser().accountsPartial(accounts.initUser()).instruction();

    await run([ix]);
  });
});
