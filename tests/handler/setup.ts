import * as anchor from "@anchor-lang/core";
import { Program } from "@anchor-lang/core";
import { PublicKey, Signer, TransactionInstruction } from "@solana/web3.js";
import { Hgrid } from "../../target/types/hgrid";
import {
  createTransaction,
  sendTransaction,
  simulateTransaction,
  TransactionOptions,
} from "../../utils/transaction";

/// Confirmed commitment for sends and reads, so a post-transaction fetch never sees a stale account.
export const provider = new anchor.AnchorProvider(
  new anchor.web3.Connection(process.env.ANCHOR_PROVIDER_URL!, "confirmed"),
  anchor.AnchorProvider.env().wallet,
  { commitment: "confirmed", preflightCommitment: "confirmed" }
);
anchor.setProvider(provider);

export const connection = provider.connection;
export const wallet = provider.wallet;
export const program = anchor.workspace.hgrid as Program<Hgrid>;

/// Set SEND=true to land the transaction, otherwise it is only simulated.
export const SEND = process.env.SEND === "true";

export async function run(
  instructions: TransactionInstruction[],
  options: TransactionOptions = {},
  signers: Signer[] = []
) {
  const tx = await createTransaction(provider, instructions, options);
  const simulated = await simulateTransaction(provider, tx);

  if (!simulated) throw new Error("Simulation failed");
  if (!SEND) return;

  return sendTransaction(provider, tx, signers);
}

const show = (value: unknown): unknown => {
  if (value instanceof PublicKey) return value.toBase58();
  if (anchor.BN.isBN(value)) return (value as anchor.BN).toString();
  if (typeof value === "bigint") return value.toString();
  if (Array.isArray(value)) return value.map(show);
  if (value && typeof value === "object" && !(value instanceof Buffer))
    return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, show(inner)]));
  return value;
};

export function log(label: string, value: unknown) {
  const shown = show(value);
  console.log(`${label}:`, typeof shown === "object" && shown !== null ? JSON.stringify(shown, null, 2) : shown);
}

/// Throws when a params.ts placeholder was left at the default pubkey.
export function requireParam(label: string, key: PublicKey) {
  if (key.equals(PublicKey.default)) {
    throw new Error(`${label} in tests/handler/params.ts is still the placeholder`);
  }
}

/// The default pubkey in params.ts means "the provider wallet".
export const orWallet = (key: PublicKey) => (key.equals(PublicKey.default) ? wallet.publicKey : key);
