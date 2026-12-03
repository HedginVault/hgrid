import { getConfigPda } from "../../utils/pda";
import { fetchConfig } from "./context";
import { log, program, run, wallet } from "./setup";

/// Signed by the pending admin: run with the provider wallet set to NEW_ADMIN.
describe("hgrid", () => {
  it("admin_accept", async () => {
    log("Pending admin", (await fetchConfig())?.pendingAdmin);

    const ix = await program.methods
      .adminAccept()
      .accountsPartial({ pendingAdmin: wallet.publicKey, config: getConfigPda() })
      .instruction();

    await run([ix]);
  });
});
