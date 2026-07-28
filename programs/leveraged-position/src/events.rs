use anchor_lang::prelude::*;

#[event]
pub struct ProtocolInitialized {
    pub admin: Pubkey,
    pub collateral_ratio_bps: u16,
    pub liquidation_threshold_bps: u16,
    pub timestamp: i64,
}

#[event]
pub struct ProtocolPauseChanged {
    pub admin: Pubkey,
    pub paused: bool,
    pub timestamp: i64,
}

#[event]
pub struct LiquidityDeposited {
    pub provider: Pubkey,
    pub mint: Pubkey,
    pub amount: u64,
    pub total_pool_deposits: u64,
    pub timestamp: i64,
}

#[event]
pub struct LiquidityWithdrawn {
    pub provider: Pubkey,
    pub mint: Pubkey,
    pub amount: u64,
    pub total_pool_deposits: u64,
    pub timestamp: i64,
}

#[event]
pub struct PositionOpened {
    pub owner: Pubkey,
    pub collateral_mint: Pubkey,
    pub target_mint: Pubkey,
    pub collateral_amount: u64,
    pub borrow_amount: u64,
    pub total_swap_amount: u64,
    pub leverage_bps: u16,
    pub entry_price: i64,
    pub entry_price_expo: i32,
    pub opened_at_slot: u64,
    pub timestamp: i64,
}

#[event]
pub struct SwapOutputRecorded {
    pub owner: Pubkey,
    pub position: Pubkey,
    pub target_token_amount: u64,
    pub timestamp: i64,
}

#[event]
pub struct PositionClosed {
    pub owner: Pubkey,
    pub position: Pubkey,
    pub collateral_returned: u64,
    pub borrow_repaid: u64,
    pub protocol_fee: u64,
    pub pnl: i64,
    pub timestamp: i64,
}

#[event]
pub struct PositionLiquidated {
    pub position_owner: Pubkey,
    pub liquidator: Pubkey,
    pub position: Pubkey,
    pub borrow_repaid: u64,
    pub liquidator_bonus: u64,
    pub owner_remainder: u64,
    pub health_factor_at_liquidation: u64,
    pub timestamp: i64,
}

#[event]
pub struct SurplusHarvested {
    pub owner: Pubkey,
    pub position: Pubkey,
    pub surplus_vault: Pubkey,
    /// Amount of TARGET token swapped
    pub target_tokens_swapped: u64,
    /// USDC received and deposited into surplus_vault
    pub usdc_deposited: u64,
    /// Cumulative USDC in vault after this harvest
    pub vault_total_deposited: u64,
    /// Collateral value of position at time of harvest (in USDC atomic units)
    pub collateral_value_at_harvest: u64,
    pub borrow_amount: u64,
    pub timestamp: i64,
}

#[event]
pub struct SurplusWithdrawn {
    pub owner: Pubkey,
    pub position: Pubkey,
    pub surplus_vault: Pubkey,
    pub usdc_withdrawn: u64,
    pub vault_remaining: u64,
    pub timestamp: i64,
}

#[event]
pub struct HarvestConfigUpdated {
    pub owner: Pubkey,
    pub position: Pubkey,
    pub surplus_threshold_bps: u16,
    pub safety_buffer_bps: u16,
    pub timestamp: i64,
}

#[event]
pub struct TokenCreated {
    pub mint: Pubkey,
    pub authority: Pubkey,
    pub decimals: u8,
    pub initial_supply: u64,
    pub token_account: Pubkey,
    pub timestamp: i64,
}

#[event]
pub struct TokenPairCreated {
    pub mint_a: Pubkey,
    pub mint_b: Pubkey,
    pub authority: Pubkey,
    pub decimals_a: u8,
    pub initial_supply_a: u64,
    pub token_account_a: Pubkey,
    pub decimals_b: u8,
    pub initial_supply_b: u64,
    pub token_account_b: Pubkey,
    pub timestamp: i64,
}

#[event]
pub struct TokensMinted {
    pub mint: Pubkey,
    pub authority: Pubkey,
    pub token_account: Pubkey,
    pub amount: u64,
    pub timestamp: i64,
}
