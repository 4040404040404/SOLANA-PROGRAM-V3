use anchor_lang::prelude::*;
use crate::constants::DISCRIMINATOR;

// ─────────────────────────────────────────────────────────────────────────────
// ProtocolConfig — global singleton, one per deployment
// ─────────────────────────────────────────────────────────────────────────────
#[account]
#[derive(Default)]
pub struct ProtocolConfig {
    /// Admin pubkey — can update config and pause protocol
    pub admin: Pubkey,              // 32

    /// Minimum collateral ratio in bps (e.g. 12500 = 125%)
    /// Borrow is only allowed when collateral_value * 10000 >= borrow * this
    pub collateral_ratio_bps: u16, // 2

    /// Health factor below which liquidation is allowed (e.g. 11000 = 110%)
    /// Must be strictly less than collateral_ratio_bps
    pub liquidation_threshold_bps: u16, // 2

    /// Bonus paid to liquidators in bps (e.g. 500 = 5%)
    pub liquidation_bonus_bps: u16, // 2

    /// Protocol fee on close/liquidation in bps (e.g. 30 = 0.3%)
    pub protocol_fee_bps: u16,     // 2

    /// Maximum leverage allowed in bps (e.g. 50000 = 5x)
    pub max_leverage_bps: u16,     // 2

    /// Fee recipient — receives protocol_fee_bps on each close/liquidation
    pub fee_recipient: Pubkey,     // 32

    /// Whether the protocol is paused (blocks open_position)
    pub paused: bool,              // 1

    /// Bump for this PDA
    pub bump: u8,                  // 1

    /// Reserved for future upgrades — do not use
    pub _reserved: [u8; 64],      // 64
}

impl ProtocolConfig {
    pub const LEN: usize = DISCRIMINATOR
        + 32  // admin
        + 2   // collateral_ratio_bps
        + 2   // liquidation_threshold_bps
        + 2   // liquidation_bonus_bps
        + 2   // protocol_fee_bps
        + 2   // max_leverage_bps
        + 32  // fee_recipient
        + 1   // paused
        + 1   // bump
        + 64; // _reserved
}

// ─────────────────────────────────────────────────────────────────────────────
// PoolState — tracks liquidity pool balances
// ─────────────────────────────────────────────────────────────────────────────
#[account]
#[derive(Default)]
pub struct PoolState {
    /// Token mint this pool holds
    pub mint: Pubkey,           // 32

    /// Total deposited liquidity (lamports / atomic units)
    pub total_deposits: u64,   // 8

    /// Total outstanding borrows (lamports / atomic units)
    pub total_borrows: u64,    // 8

    /// Accumulated protocol fees not yet withdrawn
    pub accumulated_fees: u64, // 8

    /// Bump for this PDA
    pub bump: u8,              // 1

    pub _reserved: [u8; 32],  // 32
}

impl PoolState {
    pub const LEN: usize = DISCRIMINATOR + 32 + 8 + 8 + 8 + 1 + 32;

    /// Available liquidity = total_deposits - total_borrows
    pub fn available_liquidity(&self) -> u64 {
        self.total_deposits.saturating_sub(self.total_borrows)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Position — one per (user, target_mint) pair
// ─────────────────────────────────────────────────────────────────────────────
#[account]
#[derive(Default)]
pub struct Position {
    /// Owner of this position
    pub owner: Pubkey,               // 32

    /// Token used as collateral (e.g. USDC)
    pub collateral_mint: Pubkey,     // 32

    /// Amount of collateral deposited (atomic units)
    pub collateral_amount: u64,      // 8

    /// Amount borrowed from the pool (atomic units)
    pub borrow_amount: u64,          // 8

    /// Token being longed (e.g. SOL, JUP)
    pub target_mint: Pubkey,         // 32

    /// Amount of target token held in position vault (atomic units)
    /// Set to 0 until record_swap_output is called
    pub target_token_amount: u64,    // 8

    /// Pyth price at position open (raw i64, scale by 10^entry_price_expo)
    pub entry_price: i64,            // 8

    /// Pyth price exponent at open (usually -8)
    pub entry_price_expo: i32,       // 4

    /// Leverage in bps at open (e.g. 20000 = 2x)
    pub leverage_bps: u16,           // 2

    /// Solana slot when position was opened (for hold period enforcement)
    pub opened_at_slot: u64,         // 8

    /// Unix timestamp when position was opened
    pub opened_at: i64,              // 8

    /// Whether the swap output has been recorded via record_swap_output
    pub swap_recorded: bool,         // 1

    // ── Surplus Harvest Config ────────────────────────────────────────────

    /// Surplus threshold in bps above borrow_amount before harvest triggers.
    /// e.g. 1000 = harvest when surplus > 10% of borrow_amount.
    /// Set to 0 to disable automatic harvesting.
    pub surplus_threshold_bps: u16,  // 2

    /// Safety buffer maintained in position after every harvest, in bps of borrow.
    /// e.g. 11500 = always keep at least 115% collateral coverage after harvest.
    /// Must be >= protocol liquidation_threshold_bps to prevent instant liquidation.
    pub safety_buffer_bps: u16,      // 2

    /// Cumulative USDC harvested into SurplusVault over position lifetime
    pub total_harvested_usdc: u64,   // 8

    /// Last slot a harvest was executed (prevents same-slot double harvest)
    pub last_harvest_slot: u64,      // 8

    /// PDA bump
    pub bump: u8,                    // 1

    pub _reserved: [u8; 16],        // 16
}

impl Position {
    pub const LEN: usize = DISCRIMINATOR
        + 32  // owner
        + 32  // collateral_mint
        + 8   // collateral_amount
        + 8   // borrow_amount
        + 32  // target_mint
        + 8   // target_token_amount
        + 8   // entry_price
        + 4   // entry_price_expo
        + 2   // leverage_bps
        + 8   // opened_at_slot
        + 8   // opened_at
        + 1   // swap_recorded
        + 2   // surplus_threshold_bps
        + 2   // safety_buffer_bps
        + 8   // total_harvested_usdc
        + 8   // last_harvest_slot
        + 1   // bump
        + 16; // _reserved
}

// ─────────────────────────────────────────────────────────────────────────────
// SurplusVault — one per position, holds harvested USDC until auto-withdrawn
// ─────────────────────────────────────────────────────────────────────────────
#[account]
#[derive(Default)]
pub struct SurplusVault {
    /// The position this vault belongs to
    pub position: Pubkey,               // 32

    /// Owner of the position (receives auto-withdrawals)
    pub owner: Pubkey,                  // 32

    /// USDC mint (always USDC — all harvests convert to USDC first)
    pub usdc_mint: Pubkey,              // 32

    /// Total USDC ever deposited into this vault
    pub total_deposited: u64,           // 8

    /// Total USDC ever withdrawn from this vault
    pub total_withdrawn: u64,           // 8

    /// PDA bump
    pub bump: u8,                       // 1

    pub _reserved: [u8; 16],           // 16
}

impl SurplusVault {
    pub const LEN: usize = DISCRIMINATOR
        + 32  // position
        + 32  // owner
        + 32  // usdc_mint
        + 8   // total_deposited
        + 8   // total_withdrawn
        + 1   // bump
        + 16; // _reserved

    /// Current USDC balance = total_deposited - total_withdrawn
    pub fn claimable_balance(&self) -> u64 {
        self.total_deposited.saturating_sub(self.total_withdrawn)
    }
}
