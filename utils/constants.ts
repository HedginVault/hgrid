import { PublicKey } from "@solana/web3.js";
import idl from "../target/idl/hgrid.json";

export const HGRID_PROGRAM_ID = new PublicKey(idl.address);

/// Mirrors programs/hgrid/src/constants.rs.
export const MAX_FEE_BPS = 10;
export const MAX_ORDERS_PER_CALL = 12;
export const MIN_CHILD_INDEX = 1;
export const MAX_CHILD_INDEX = 100;
export const PAUSE_NEW_GRIDS = 1;
export const PAUSE_PLACE = 2;
/// `grid_place_orders` with more than this many orders asks for a larger heap.
export const HEAP_FRAME_ORDER_THRESHOLD = 5;
export const HEAP_FRAME_BYTES = 256 * 1024;

export const USDC_MINT = new PublicKey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
export const USDC_DECIMALS = 6;

export const BPF_LOADER_UPGRADEABLE = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");

export const PHOENIX_PROGRAM_ID = new PublicKey("EtrnLzgbS7nMMy5fbD42kXiUzGg8XQzJ972Xtk1cjWih");
export const PHOENIX_LOG_AUTHORITY = new PublicKey("GdxfTLSsdSY37G6fZoYtdGDSfgFnbT2EmRpuePZxWShS");
export const PHOENIX_GLOBAL_CONFIGURATION = new PublicKey("2zskx2iyCvb6Stg7RBZkt1f6MrF4dpYtMG3yMvKwqtUZ");
export const PHOENIX_API_URL = "https://perp-api.phoenix.trade";
export const HAWKEYE_PROGRAM_ID = new PublicKey("RiSeVw3ZjNfsaXPRb4mgaqYaEEt41pNNJoDvVh7pgQj");
export const EMBER_PROGRAM_ID = new PublicKey("EMBERpYNE6ehWmXymZZS2skiFmCa9V5dp14e1iduM5qy");
export const EMBER_STATE = new PublicKey("6ur7v6AXNpnHeEb6xuk7PyezvZ1i5GrgYyWZkNCpzbRz");
export const EMBER_VAULT = new PublicKey("FKcEb4TdPDTRuMnQDpSEPQBcrm15S73xiUD6Qf8ZLUkq");
export const FLIGHT_PROGRAM_ID = new PublicKey("F1ightu9cujFYo34k9CabifLrJT8qzfDVM2Q7BqhJn2W");
export const FLIGHT_GLOBAL_STATE = new PublicKey("8nccjm9jfLCCLvwEsuWy9N6Afanv32FkCBSvryuZeQc5");

/// Phoenix trader capability bits (phoenix-cpi constants.rs).
export const CAPABILITY_HOT = 1 << 0;
export const CAPABILITY_CAN_PLACE_LIMIT = 1 << 1;
export const CAPABILITY_CAN_PLACE_MARKET = 1 << 2;
export const CAPABILITY_CAN_RISK_INCREASE = 1 << 3;
export const CAPABILITY_CAN_DEPOSIT = 1 << 4;
export const CAPABILITY_CAN_WITHDRAW = 1 << 5;
export const TRADER_READY_FLAGS = CAPABILITY_CAN_PLACE_MARKET | CAPABILITY_CAN_DEPOSIT | CAPABILITY_CAN_WITHDRAW;
/// What a fully onboarded trader holds (62).
export const TRADER_ALL_FLAGS =
  CAPABILITY_CAN_PLACE_LIMIT | TRADER_READY_FLAGS | CAPABILITY_CAN_RISK_INCREASE;
