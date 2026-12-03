import { PublicKey, TransactionInstruction, TransactionMessage, VersionedTransaction } from "@solana/web3.js";
import { getTraderPda, getUserAccountPda } from "../../utils/pda";
import { buildPhoenixRegisterIxs, getPhoenixTrader, sendPhoenixRegisterIxs } from "../../utils/phoenix";
import { OWNER } from "./params";
import { connection, log, orWallet, SEND, wallet } from "./setup";

/// Not a program instruction: Phoenix's builder API enables the capability flags of the UserAccount's
/// cross trader (traderAuthority = the UserAccount PDA, maxPositions 32) and its onboarder co-signs;
/// the wallet only pays the fee. On mainnet a PDA trader needs this after user_initialize. Children
/// inherit the capabilities through sync_parent_to_child in grid_create. Doesn't work on a fork
/// (use fork_enable_trader there).
describe("hgrid", () => {
  it("phoenix_onboard", async () => {
    const userAccount = getUserAccountPda(orWallet(OWNER));
    const cross = getTraderPda(userAccount, 0);
    log("UserAccount", userAccount);

    const trader = await getPhoenixTrader(connection, cross);
    log("Cross trader", trader && { address: cross, flags: trader.flags, isReady: trader.isReady });
    if (!trader) throw new Error("No cross trader, run user-initialize first");
    if (trader.isReady) return log("Onboarding", "trader is already ready");

    const built = await buildPhoenixRegisterIxs(userAccount, wallet.publicKey);
    log("Onboarder", built.traderOnboarder);
    log("Includes RegisterTrader", built.includeRegisterTrader);

    const instructions = built.instructions.map(
      (ix: any) =>
        new TransactionInstruction({
          programId: new PublicKey(ix.programId),
          keys: ix.keys.map((key: any) => ({ ...key, pubkey: new PublicKey(key.pubkey) })),
          data: Buffer.from(ix.data),
        })
    );

    const { blockhash, lastValidBlockHeight } = await connection.getLatestBlockhash("finalized");
    const tx = new VersionedTransaction(
      new TransactionMessage({ payerKey: wallet.publicKey, recentBlockhash: blockhash, instructions }).compileToV0Message()
    );

    // The onboarder signs later on Phoenix's side, so simulate without signature checks.
    const simulated = await connection.simulateTransaction(tx, { sigVerify: false, replaceRecentBlockhash: true });
    simulated.value.logs?.forEach((line) => console.log(line));
    if (simulated.value.err) throw new Error(`Simulation failed: ${JSON.stringify(simulated.value.err)}`);

    if (!SEND) return log("Onboarding", "SEND=true signs as fee payer and submits through the Phoenix API");

    const signed = await wallet.signTransaction(tx);
    const sent = await sendPhoenixRegisterIxs(
      Buffer.from(signed.serialize()).toString("base64"),
      userAccount,
      wallet.publicKey
    );
    log("Signature", sent.signature);

    // The API returns once submitted, so wait for the landing before re-reading the trader.
    await connection.confirmTransaction({ signature: sent.signature, blockhash, lastValidBlockHeight }, "confirmed");
    log("Trader ready", (await getPhoenixTrader(connection, cross))?.isReady);
  });
});
