import { PublicKey } from "@solana/web3.js";
import { getConfigPda } from "../../utils/pda";
import { UPDATE_CONFIG } from "./params";
import { log, program, run, wallet } from "./setup";

/// Admin only. Builder keys are changed together (the state must be Flight's PDA for the authority);
/// add them to `args` when rotating the builder.
describe("hgrid", () => {
  it("config_update", async () => {
    const args = {
      feeBps: UPDATE_CONFIG.feeBps,
      relayers: UPDATE_CONFIG.relayers
        ? [...UPDATE_CONFIG.relayers, ...Array(4).fill(PublicKey.default)].slice(0, 4)
        : null,
      flightBuilderAuthority: null,
      flightBuilderState: null,
      flightBuilderTrader: null,
      paused: UPDATE_CONFIG.paused,
    };
    log("Args", args);

    const ix = await program.methods
      .configUpdate(args)
      .accountsPartial({ admin: wallet.publicKey, config: getConfigPda() })
      .instruction();

    await run([ix]);
  });
});
