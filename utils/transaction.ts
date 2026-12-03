import { AnchorProvider, web3 } from "@anchor-lang/core";
import {
  AddressLookupTableAccount,
  ComputeBudgetProgram,
  Signer,
  TransactionInstruction,
  VersionedTransaction,
} from "@solana/web3.js";

export type TransactionOptions = {
  computeUnits?: number;
  /// ComputeBudget RequestHeapFrame, in bytes (hgrid's allocator only grows past 32 KiB when asked).
  heapFrameBytes?: number;
  lookupTables?: AddressLookupTableAccount[];
};

export async function createTransaction(
  provider: AnchorProvider,
  instructions: TransactionInstruction[],
  { computeUnits = 1_400_000, heapFrameBytes, lookupTables = [] }: TransactionOptions = {}
): Promise<VersionedTransaction> {
  const { blockhash } = await provider.connection.getLatestBlockhash();
  const budget = [ComputeBudgetProgram.setComputeUnitLimit({ units: computeUnits })];
  if (heapFrameBytes) budget.push(ComputeBudgetProgram.requestHeapFrame({ bytes: heapFrameBytes }));

  const message = new web3.TransactionMessage({
    payerKey: provider.wallet.publicKey,
    recentBlockhash: blockhash,
    instructions: [...budget, ...instructions],
  }).compileToV0Message(lookupTables);

  return new web3.VersionedTransaction(message);
}

export async function simulateTransaction(provider: AnchorProvider, tx: VersionedTransaction): Promise<boolean> {
  const simulation = await provider.connection.simulateTransaction(tx, {
    sigVerify: false,
    replaceRecentBlockhash: true,
  });

  console.log("Simulation result:", simulation.value.err ? "Error" : "Success");
  console.log("Compute units:", simulation.value.unitsConsumed);
  console.log("Transaction size:", tx.serialize().length, "bytes");
  if (simulation.value.err) console.error("Simulation error:", JSON.stringify(simulation.value.err));
  simulation.value.logs?.forEach((log) => console.log(log));

  return !simulation.value.err;
}

export async function sendTransaction(
  provider: AnchorProvider,
  tx: VersionedTransaction,
  signers: Signer[] = []
): Promise<string> {
  const signature = await provider.sendAndConfirm(tx, signers, { skipPreflight: true });
  console.log("Transaction confirmed:", signature);
  return signature;
}
