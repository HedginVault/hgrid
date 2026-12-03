import { PublicKey } from "@solana/web3.js";
import { MAX_FEE_BPS } from "../../utils/constants";
import { flightBuilder } from "../../utils/flight";
import { getConfigPda, getProgramDataPda } from "../../utils/pda";
import { CONFIG, FLIGHT_BUILDER_AUTHORITY, FLIGHT_BUILDER_TRADER } from "./params";
import { connection, log, orWallet, program, requireParam, run, wallet } from "./setup";

/// Signed by the program's upgrade authority (checked against ProgramData).
describe("hgrid", () => {
  it("initialize_config", async () => {
    requireParam("FLIGHT_BUILDER_AUTHORITY", FLIGHT_BUILDER_AUTHORITY);
    if (CONFIG.feeBps > MAX_FEE_BPS) throw new Error(`CONFIG.feeBps is above ${MAX_FEE_BPS}`);

    const builder = FLIGHT_BUILDER_TRADER.equals(PublicKey.default)
      ? flightBuilder(FLIGHT_BUILDER_AUTHORITY)
      : flightBuilder(FLIGHT_BUILDER_AUTHORITY, FLIGHT_BUILDER_TRADER);
    if (!(await connection.getAccountInfo(builder.state)))
      log("Warning", "the builder state doesn't exist: the builder isn't registered with Flight");

    const relayers = CONFIG.relayers.length ? CONFIG.relayers : [wallet.publicKey];
    const args = {
      admin: orWallet(CONFIG.admin),
      relayers: [...relayers, ...Array(4).fill(PublicKey.default)].slice(0, 4),
      feeBps: CONFIG.feeBps,
      flightBuilderAuthority: builder.authority,
      flightBuilderState: builder.state,
      flightBuilderTrader: builder.trader,
    };
    log("Config", getConfigPda());
    log("Args", args);

    const ix = await program.methods
      .initializeConfig(args)
      .accountsPartial({ authority: wallet.publicKey, config: getConfigPda(), programData: getProgramDataPda() })
      .instruction();

    await run([ix]);
  });
});
