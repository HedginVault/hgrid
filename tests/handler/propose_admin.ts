import { getConfigPda } from "../../utils/pda";
import { NEW_ADMIN } from "./params";
import { log, program, requireParam, run, wallet } from "./setup";

describe("hgrid", () => {
  it("propose_admin", async () => {
    requireParam("NEW_ADMIN", NEW_ADMIN);
    log("New admin", NEW_ADMIN);

    const ix = await program.methods
      .proposeAdmin(NEW_ADMIN)
      .accountsPartial({ admin: wallet.publicKey, config: getConfigPda() })
      .instruction();

    await run([ix]);
  });
});
