use anchor_lang::prelude::*;
use anchor_spl::token::{Mint, Token, TokenAccount};
use crate::{
    constants::*,
    errors::ProtocolError,
    events::ProtocolInitialized,
    state::{PoolState, ProtocolConfig},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitializeProtocolParams {
    pub collateral_ratio_bps: u16,
    pub liquidation_threshold_bps: u16,
    pub liquidation_bonus_bps: u16,
    pub protocol_fee_bps: u16,
    pub max_leverage_bps: u16,
    pub fee_recipient: Pubkey,
}

#[derive(Accounts)]
pub struct InitializeProtocol<'info> {
    #[account(
        init,
        payer = admin,
        space = ProtocolConfig::LEN,
        seeds = [SEED_PROTOCOL_CONFIG],
        bump,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        init,
        payer = admin,
        space = PoolState::LEN,
        seeds = [SEED_POOL_STATE, collateral_mint.key().as_ref()],
        bump,
    )]
    pub pool_state: Account<'info, PoolState>,

    /// The liquidity pool vault — holds deposited collateral tokens
    #[account(
        init,
        payer = admin,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    /// PDA that signs on behalf of the protocol vaults
    /// CHECK: pure signing PDA — no data stored
    #[account(
        seeds = [SEED_VAULT_AUTHORITY],
        bump,
    )]
    pub vault_authority: UncheckedAccount<'info>,

    pub collateral_mint: Account<'info, Mint>,

    #[account(mut)]
    pub admin: Signer<'info>,

    pub system_program:  Program<'info, System>,
    pub token_program:   Program<'info, Token>,
    pub rent:            Sysvar<'info, Rent>,
}

pub fn handler(ctx: Context<InitializeProtocol>, params: InitializeProtocolParams) -> Result<()> {
    // ── Validate params ───────────────────────────────────────────────────
    require!(
        params.collateral_ratio_bps > params.liquidation_threshold_bps,
        ProtocolError::InvalidCollateralRatio
    );
    require!(
        params.liquidation_threshold_bps > BPS_DENOMINATOR as u16,
        ProtocolError::InvalidLiquidationThreshold
    );
    require!(
        params.max_leverage_bps >= MIN_LEVERAGE_BPS
            && params.max_leverage_bps <= MAX_LEVERAGE_BPS,
        ProtocolError::LeverageTooHigh
    );
    require!(
        params.protocol_fee_bps <= 500, // max 5%
        ProtocolError::InvalidFeeConfig
    );

    // ── Write ProtocolConfig ──────────────────────────────────────────────
    let config = &mut ctx.accounts.protocol_config;
    config.admin                    = ctx.accounts.admin.key();
    config.collateral_ratio_bps     = params.collateral_ratio_bps;
    config.liquidation_threshold_bps = params.liquidation_threshold_bps;
    config.liquidation_bonus_bps    = params.liquidation_bonus_bps;
    config.protocol_fee_bps         = params.protocol_fee_bps;
    config.max_leverage_bps         = params.max_leverage_bps;
    config.fee_recipient            = params.fee_recipient;
    config.paused                   = false;
    config.bump                     = ctx.bumps.protocol_config;

    // ── Write PoolState ───────────────────────────────────────────────────
    let pool = &mut ctx.accounts.pool_state;
    pool.mint           = ctx.accounts.collateral_mint.key();
    pool.total_deposits = 0;
    pool.total_borrows  = 0;
    pool.accumulated_fees = 0;
    pool.bump           = ctx.bumps.pool_state;

    emit!(ProtocolInitialized {
        admin: ctx.accounts.admin.key(),
        collateral_ratio_bps: params.collateral_ratio_bps,
        liquidation_threshold_bps: params.liquidation_threshold_bps,
        timestamp: Clock::get()?.unix_timestamp,
    });

    msg!("Protocol initialized. Admin: {}", ctx.accounts.admin.key());
    Ok(())
}
