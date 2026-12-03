import { Connection, PublicKey } from "@solana/web3.js";
import { FLIGHT_GLOBAL_STATE, FLIGHT_PROGRAM_ID, HAWKEYE_PROGRAM_ID } from "./constants";
import { getFlightBuilderStatePda, getTraderPda } from "./pda";

export type FlightBuilder = {
  authority: PublicKey;
  state: PublicKey;
  /// The builder's Phoenix trader that collects the fee.
  trader: PublicKey;
};

/// A builder from its authority: state is Flight's PDA, trader defaults to the authority's
/// Phoenix cross account `["trader", authority, [0, 0]]`.
export const flightBuilder = (authority: PublicKey, trader = getTraderPda(authority, 0)): FlightBuilder => ({
  authority,
  state: getFlightBuilderStatePda(authority),
  trader,
});

/// The program's `FlightAccountsGroup`, builder accounts as stored in the ProtocolConfig.
export const flightAccounts = (config: {
  flightBuilderAuthority: PublicKey;
  flightBuilderTrader: PublicKey;
  flightBuilderState: PublicKey;
}) => ({
  flightProgram: FLIGHT_PROGRAM_ID,
  flightGlobalState: FLIGHT_GLOBAL_STATE,
  builderAuthority: config.flightBuilderAuthority,
  builderTrader: config.flightBuilderTrader,
  builderState: config.flightBuilderState,
  hawkeyeProgram: HAWKEYE_PROGRAM_ID,
});

/// Flight's global max fee cap in bps: the u64 at offset 104 of its global state.
export async function getFlightFeeCapBps(connection: Connection): Promise<number | null> {
  const info = await connection.getAccountInfo(FLIGHT_GLOBAL_STATE);
  return info ? Number(info.data.readBigUInt64LE(104)) : null;
}
