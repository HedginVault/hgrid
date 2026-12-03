import { getContext } from "./context";
import { program, run } from "./setup";

/// Needs no open grid and an empty cross account (withdraw everything first).
describe("hgrid", () => {
  it("user_close", async () => {
    const { accounts } = await getContext();

    const ix = await program.methods.userClose().accountsPartial(accounts.userClose()).instruction();

    await run([ix]);
  });
});
