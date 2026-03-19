/// Anchor discriminator size
pub const DISCRIMINATOR: usize = 8;

/// Jupiter V6 program ID on Solana mainnet
pub const JUPITER_PROGRAM_ID: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";

/// Pyth Pull Oracle program ID (mainnet + devnet)
pub const PYTH_PULL_ORACLE_ID: &str = "rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ";

/// Maximum staleness for Pyth prices (seconds)
pub const MAX_PRICE_AGE_SECONDS: u64 = 30;

/// Basis points denominator (10_000 = 100%)
pub const BPS_DENOMINATOR: u64 = 10_000;

/// Minimum leverage in basis points (1x = 10_000 bps)
pub const MIN_LEVERAGE_BPS: u16 = 11_000; // 1.1x

/// Maximum leverage in basis points (10x = 100_000 bps)
pub const MAX_LEVERAGE_BPS: u16 = 100_000;

/// Default collateral ratio in bps (125% = 12_500)
pub const DEFAULT_COLLATERAL_RATIO_BPS: u16 = 12_500;

/// Default liquidation threshold in bps (110% = 11_000)
pub const DEFAULT_LIQUIDATION_THRESHOLD_BPS: u16 = 11_000;

/// Default liquidation bonus in bps (5% = 500)
pub const DEFAULT_LIQUIDATION_BONUS_BPS: u16 = 500;

/// Default protocol fee in bps (0.3% = 30)
pub const DEFAULT_PROTOCOL_FEE_BPS: u16 = 30;

/// Minimum hold slots before a position can be closed (prevents same-block exploit)
pub const MIN_HOLD_SLOTS: u64 = 2;

/// PDA seeds
pub const SEED_PROTOCOL_CONFIG: &[u8] = b"protocol_config";
pub const SEED_VAULT_AUTHORITY: &[u8] = b"vault_authority";
pub const SEED_LIQUIDITY_POOL: &[u8] = b"liquidity_pool";
pub const SEED_POOL_STATE: &[u8] = b"pool_state";
pub const SEED_POSITION: &[u8] = b"position";
pub const SEED_COLLATERAL_RECORD: &[u8] = b"collateral_record";
pub const SEED_BORROW_RECORD: &[u8] = b"borrow_record";
pub const SEED_POSITION_VAULT: &[u8]   = b"position_vault";
pub const SEED_HARVEST_STAGING: &[u8]  = b"harvest_staging";
pub const SEED_SURPLUS_VAULT: &[u8]    = b"surplus_vault";
pub const SEED_SURPLUS_VAULT_TA: &[u8] = b"surplus_vault_ta";

/// USDC mainnet mint — all harvests convert to USDC before depositing
pub const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

/// Confidence interval max ratio in bps (100 = 1%)
pub const MAX_CONFIDENCE_RATIO_BPS: u64 = 100;

/// Minimum slots between harvests on the same position (prevents spam)
pub const MIN_HARVEST_INTERVAL_SLOTS: u64 = 1;

/// Minimum safety buffer in bps — must always be above liquidation threshold
/// Default: same as DEFAULT_LIQUIDATION_THRESHOLD_BPS (110%) + 500 bps buffer = 11_500
pub const MIN_SAFETY_BUFFER_BPS: u16 = 11_500;

/// Default surplus threshold — harvest only when surplus > 10% of borrow
pub const DEFAULT_SURPLUS_THRESHOLD_BPS: u16 = 1_000;

/// Default safety buffer — always keep 15% above borrow after harvest
pub const DEFAULT_SAFETY_BUFFER_BPS: u16 = 11_500;
pub const SOL_USD_FEED_ID: &str =
    "ef0d8b6fda2ceba41da15d4095d1da392a0d2f8ed0c6c7bc0f4cfac8c280b56d";
pub const USDC_USD_FEED_ID: &str =
    "eaa020c61cc479712813461ce153894a96a6c00b21ed0cfc2798d1f9a9e9c94a";
pub const BTC_USD_FEED_ID: &str =
    "e62df6c8b4a85fe1a67db44dc12de5db330f7ac66b72dc658afedf0f4a415b43";
pub const ETH_USD_FEED_ID: &str =
    "ff61491a931112ddf1bd8147cd1b641375f79f5825126d665480874634fd0ace";
