import { createHash } from "crypto";
import { PublicKey, TransactionInstruction } from "@solana/web3.js";
import { PHOENIX_GLOBAL_CONFIGURATION, PHOENIX_LOG_AUTHORITY, PHOENIX_PROGRAM_ID } from "../../utils/constants";
import { getEscrowPda, getTraderPda } from "../../utils/pda";
import { getPhoenixExchange, getPhoenixTraderState } from "../../utils/phoenix";
import { fetchConfig } from "./context";
import { connection, log, run, wallet } from "./setup";

/// Phoenix `AcceptEscrowRequest`, encoded like @ellipsis-labs/rise's `buildAcceptEscrowRequestIx`
/// (no args; accounts as below). Hand-rolled because the SDK is ESM/@solana/kit only.
const ACCEPT_ESCROW_REQUEST = createHash("sha256").update("global:accept_escrow_request").digest().subarray(0, 8);

/// Not a program instruction. Phoenix bills the builder fee on resting (maker) fills off chain and
/// pays it as escrow requests to the builder authority, which must accept each one. Run with the
/// provider wallet = config.flightBuilderAuthority. Pending requests come from Phoenix's indexer.
describe("hgrid", () => {
  it("builder_claim_fees", async () => {
    const config = await fetchConfig();
    if (!config) throw new Error("ProtocolConfig not initialized");
    const builder = config.flightBuilderAuthority;
    log("Builder authority", builder);
    if (!builder.equals(wallet.publicKey)) log("Warning", "the provider wallet is not the builder authority");

    const state = await getPhoenixTraderState(builder);
    const requests: any[] = (state?.snapshot?.subaccounts ?? []).flatMap((subaccount: any) =>
      (subaccount.escrowRequests ?? []).map((request: any) => ({ ...request, receiverSubaccountIndex: subaccount.subaccountIndex }))
    );
    log("Pending escrow requests", requests);
    if (!requests.length) return;

    const exchange = await getPhoenixExchange(connection);
    const instructions = requests.map((request) => {
      const sender = new PublicKey(request.senderAuthority);
      return new TransactionInstruction({
        programId: PHOENIX_PROGRAM_ID,
        keys: [
          { pubkey: PHOENIX_PROGRAM_ID, isSigner: false, isWritable: false },
          { pubkey: PHOENIX_LOG_AUTHORITY, isSigner: false, isWritable: false },
          { pubkey: PHOENIX_GLOBAL_CONFIGURATION, isSigner: false, isWritable: false },
          { pubkey: sender, isSigner: false, isWritable: false },
          {
            pubkey: getTraderPda(sender, request.senderSubaccountIndex, request.senderPdaIndex),
            isSigner: false,
            isWritable: true,
          },
          { pubkey: builder, isSigner: true, isWritable: false },
          { pubkey: getTraderPda(builder, request.receiverSubaccountIndex), isSigner: false, isWritable: true },
          { pubkey: getEscrowPda(builder), isSigner: false, isWritable: true },
          { pubkey: exchange.perpAssetMap, isSigner: false, isWritable: false },
          ...exchange.tail,
        ],
        data: Buffer.from(ACCEPT_ESCROW_REQUEST),
      });
    });

    // One request per transaction: Phoenix accepts them in sequence order.
    for (const [i, ix] of instructions.entries()) {
      log("Accepting", requests[i].sequenceNumber);
      await run([ix], { computeUnits: 400_000 });
    }
  });
});
