use anchor_lang::prelude::*;

#[error_code]
pub enum ProtocolError {
    // ── Protocol State ─────────────────────────────────────────────────────
    #[msg("Protocol is currently paused")]
    ProtocolPaused,

    #[msg("Unauthorized: caller is not the admin")]
    Unauthorized,

    #[msg("Protocol has already been initialized")]
    AlreadyInitialized,

    // ── Leverage & Collateral ──────────────────────────────────────────────
    #[msg("Leverage exceeds maximum allowed (10x)")]
    LeverageTooHigh,

    #[msg("Leverage is below minimum allowed (1.1x)")]
    LeverageTooLow,

    #[msg("Collateral ratio insufficient for this borrow")]
    InsufficientCollateral,

    #[msg("Insufficient liquidity in pool for this borrow")]
    InsufficientPoolLiquidity,

    #[msg("Collateral amount must be greater than zero")]
    ZeroCollateral,

    // ── Position ───────────────────────────────────────────────────────────
    #[msg("Position is healthy — cannot liquidate")]
    PositionHealthy,

    #[msg("Position has no outstanding borrow")]
    NoActiveBorrow,

    #[msg("Caller is not the position owner")]
    NotPositionOwner,

    #[msg("Position was opened too recently — minimum hold period not met")]
    HoldPeriodNotMet,

    #[msg("Position vault has unexpected balance before swap")]
    UnexpectedVaultBalance,

    #[msg("Swap output not yet recorded — call record_swap_output first")]
    SwapOutputNotRecorded,

    #[msg("Swap output already recorded for this position")]
    SwapAlreadyRecorded,

    // ── Oracle ─────────────────────────────────────────────────────────────
    #[msg("Price feed is stale — fetch a fresh update from Hermes")]
    StalePriceError,

    #[msg("Price confidence interval is too wide — market may be volatile")]
    PriceConfidenceTooWide,

    #[msg("Price returned by oracle is zero or negative")]
    InvalidOraclePrice,

    #[msg("Oracle feed ID does not match expected collateral token")]
    WrongFeedId,

    // ── Swap / Slippage ────────────────────────────────────────────────────
    #[msg("Slippage tolerance exceeded — received less than minimum_amount_out")]
    SlippageExceeded,

    #[msg("Swap output is zero — route may be invalid")]
    ZeroSwapOutput,

    #[msg("Invalid Jupiter program ID — possible spoofing attempt")]
    InvalidJupiterProgram,

    // ── Math ───────────────────────────────────────────────────────────────
    #[msg("Integer overflow in calculation")]
    MathOverflow,

    #[msg("Integer underflow in calculation")]
    MathUnderflow,

    #[msg("Division by zero")]
    DivisionByZero,

    #[msg("Scaled price conversion failed — exponent out of range")]
    PriceScaleError,

    // ── Config ─────────────────────────────────────────────────────────────
    #[msg("Collateral ratio must be greater than liquidation threshold")]
    InvalidCollateralRatio,

    #[msg("Liquidation threshold must be greater than 10000 bps (100%)")]
    InvalidLiquidationThreshold,

    #[msg("Fee configuration is invalid")]
    InvalidFeeConfig,

    // ── Accounts ───────────────────────────────────────────────────────────
    #[msg("Token mint mismatch — wrong token account provided")]
    MintMismatch,

    #[msg("Account owner mismatch")]
    OwnerMismatch,

    // ── Surplus Harvest ────────────────────────────────────────────────────
    #[msg("Surplus is below the configured threshold — nothing to harvest yet")]
    SurplusBelowThreshold,

    #[msg("Harvest not configured — set surplus_threshold_bps > 0 via update_harvest_config")]
    HarvestNotConfigured,

    #[msg("Safety buffer would be breached — cannot harvest this amount safely")]
    SafetyBufferBreached,

    #[msg("Harvest already executed this slot — wait for next slot")]
    HarvestAlreadyThisSlot,

    #[msg("Safety buffer bps must be >= protocol liquidation threshold bps")]
    SafetyBufferTooLow,

    #[msg("Surplus vault has no USDC to withdraw")]
    NothingToWithdraw,

    #[msg("Surplus vault token account mint must be USDC")]
    NotUsdcMint,
}
