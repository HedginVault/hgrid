import { PublicKey } from "@solana/web3.js";
import { TRADER_ALL_FLAGS } from "../../utils/constants";
import { getTraderPda, getUserAccountPda } from "../../utils/pda";
import { getPhoenixTrader } from "../../utils/phoenix";
import { CHILD_INDEX, OWNER } from "./params";
import { connection, log, orWallet } from "./setup";

/// FORK ONLY (Surfpool): stands in for phoenix_onboard, which needs Phoenix's API and onboarder.
/// Writes the onboarded capability flags (62) into the UserAccount's cross trader, and into the
/// CHILD_INDEX child if it exists, with Surfpool's `surfnet_setAccount` cheatcode. Never sends a
/// transaction, and fails on a real cluster (the RPC method doesn't exist there).
async function enable(address: PublicKey) {
  const info = await connection.getAccountInfo(address);
  const trader = await getPhoenixTrader(connection, address);
  if (!info || !trader) return log("Skipped", `${address.toBase58()} does not exist`);

  const data = Buffer.from(info.data);
  data.writeUInt32LE(trader.flags | TRADER_ALL_FLAGS, 96);

  const response = await fetch(connection.rpcEndpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "surfnet_setAccount",
      params: [
        address.toBase58(),
        { lamports: info.lamports, data: data.toString("hex"), owner: info.owner.toBase58(), executable: false },
      ],
    }),
  });
  const result = await response.json();
  if (result.error) throw new Error(`surfnet_setAccount: ${JSON.stringify(result.error)}`);

  const after = await getPhoenixTrader(connection, address);
  log("Trader", { address, flagsBefore: trader.flags, flagsAfter: after?.flags, isReady: after?.isReady });
}

describe("hgrid", () => {
  it("fork_enable_trader", async () => {
    const userAccount = getUserAccountPda(orWallet(OWNER));
    await enable(getTraderPda(userAccount, 0));
    await enable(getTraderPda(userAccount, CHILD_INDEX));
  });
});
