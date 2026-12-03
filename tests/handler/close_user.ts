import { getContext } from "./context";
import { program, run } from "./setup";

/// Needs no open grid and an empty cross account (withdraw everything first).
describe("hgrid", () => {
  it("close_user", async () => {
    const { accounts } = await getContext();

    const ix = await program.methods.closeUser().accountsPartial(accounts.closeUser()).instruction();

    await run([ix]);
  });
});
