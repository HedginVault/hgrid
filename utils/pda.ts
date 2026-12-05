import { PublicKey } from "@solana/web3.js";
import {
  BPF_LOADER_UPGRADEABLE,
  FLIGHT_PROGRAM_ID,
  HGRID_PROGRAM_ID,
  PHOENIX_PROGRAM_ID,
} from "./constants";

const find = (seeds: Buffer[], programId = HGRID_PROGRAM_ID) =>
  PublicKey.findProgramAddressSync(seeds, programId)[0];

// hgrid

export const getConfigPda = () => find([Buffer.from("config")]);

export const getUserAccountPda = (owner: PublicKey) => find([Buffer.from("user"), owner.toBuffer()]);

/// An isolated grid: `["grid", user_account, [child_index]]`.
export const getGridPda = (userAccount: PublicKey, childIndex: number) =>
  find([Buffer.from("grid"), userAccount.toBuffer(), Buffer.from([childIndex])]);

/// A cross grid, one per market: `["grid", user_account, [0, asset_id (u32 LE)]]`.
export const getCrossGridPda = (userAccount: PublicKey, assetId: number) => {
  const seed = Buffer.alloc(5);
  seed.writeUInt32LE(assetId, 1);
  return find([Buffer.from("grid"), userAccount.toBuffer(), seed]);
};

export const getProgramDataPda = () => find([HGRID_PROGRAM_ID.toBuffer()], BPF_LOADER_UPGRADEABLE);

// Phoenix

/// `["trader", authority, [pda_index, subaccount]]`: subaccount 0 is the cross account, 1..=100 the children.
export const getTraderPda = (authority: PublicKey, subaccountIndex: number, pdaIndex = 0) =>
  find([Buffer.from("trader"), authority.toBuffer(), Buffer.from([pdaIndex, subaccountIndex])], PHOENIX_PROGRAM_ID);

export const getConditionalOrdersPda = (traderAccount: PublicKey) =>
  find([Buffer.from("conditional_orders"), traderAccount.toBuffer()], PHOENIX_PROGRAM_ID);

export const getSplineCollectionPda = (orderbook: PublicKey) =>
  find([Buffer.from("spline"), orderbook.toBuffer()], PHOENIX_PROGRAM_ID);

export const getEscrowPda = (authority: PublicKey) =>
  find([Buffer.from("escrow"), authority.toBuffer()], PHOENIX_PROGRAM_ID);

// Flight

/// `[PHOENIX_PROGRAM_ID, authority, "builder_state"]` under Flight.
export const getFlightBuilderStatePda = (builderAuthority: PublicKey) =>
  find(
    [PHOENIX_PROGRAM_ID.toBuffer(), builderAuthority.toBuffer(), Buffer.from("builder_state")],
    FLIGHT_PROGRAM_ID
  );
