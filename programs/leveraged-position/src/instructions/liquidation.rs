use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};
use pyth_solana_receiver_sdk::price_update::{get_feed_id_from_hex, PriceUpdateV2};
use crate::{
    constants::*,
    errors::ProtocolError,
    events::PositionLiquidated,
    math::*,
    state::{PoolState, Position, ProtocolConfig},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct LiquidatePositionParams {
    /// Minimum collateral the liquidator expects back from the swap
    pub minimum_collateral_out: u64,
    /// Pyth feed ID hex for the TARGET token (the token being longed)
    pub target_feed_id: String,
    /// Decimals of the target token
    pub target_decimals: u32,
}

#[derive(Accounts)]
#[instruction(params: LiquidatePositionParams)]
pub struct LiquidatePosition<'info> {
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        mut,
        seeds = [SEED_POOL_STATE, collateral_mint.key().as_ref()],
        bump  = pool_state.bump,
    )]
    pub pool_state: Account<'info, PoolState>,

    /// Position to liquidate — validated against owner and target_mint
    #[account(
        mut,
        seeds = [SEED_POSITION, position.owner.as_ref(), position.target_mint.as_ref()],
        bump  = position.bump,
        constraint = position.swap_recorded @ ProtocolError::SwapOutputNotRecorded,
        close  = liquidator, // rent goes to liquidator as additional incentive
    )]
    pub position: Account<'info, Position>,

    /// The vault holding the target tokens
    #[account(
        mut,
        seeds = [SEED_POSITION_VAULT, position.owner.as_ref(), position.target_mint.as_ref()],
        bump,
        token::authority = vault_authority,
        token::mint      = target_mint,
    )]
    pub position_vault: Account<'info, TokenAccount>,

    /// Collateral vault (receives swap proceeds from Jupiter)
    #[account(
        mut,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    /// Liquidator's collateral token account (receives bonus)
    #[account(
        mut,
        token::mint = collateral_mint,
    )]
    pub liquidator_collateral_account: Account<'info, TokenAccount>,

    /// Position owner's collateral token account (receives remainder if any)
    #[account(
        mut,
        token::mint = collateral_mint,
    )]
    pub owner_collateral_account: Account<'info, TokenAccount>,

    /// CHECK: PDA signer
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    pub collateral_mint: Account<'info, Mint>,
    pub target_mint:     Account<'info, Mint>,

    /// Current price of the TARGET token (used to check health factor)
    pub price_update: Account<'info, PriceUpdateV2>,

    #[account(mut)]
    pub liquidator: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn handler(ctx: Context<LiquidatePosition>, params: LiquidatePositionParams) -> Result<()> {
    let clock  = Clock::get()?;
    let config = &ctx.accounts.protocol_config;
    let position = &ctx.accounts.position;

    // ── 1. Validate Pyth price of TARGET token ────────────────────────────
    let feed_id = get_feed_id_from_hex(&params.target_feed_id)
        .map_err(|_| error!(ProtocolError::WrongFeedId))?;

    let price = ctx
        .accounts
        .price_update
        .get_price_no_older_than(&clock, MAX_PRICE_AGE_SECONDS, &feed_id)
        .map_err(|_| error!(ProtocolError::StalePriceError))?;

    validate_confidence(&price)?;

    // ── 2. Calculate health factor — must be < 10_000 to liquidate ────────
    let health_factor = calculate_health_factor(
        position.target_token_amount,
        &price,
        position.borrow_amount,
        config.liquidation_threshold_bps,
        params.target_decimals,
    )?;

    require!(health_factor < BPS_DENOMINATOR, ProtocolError::PositionHealthy);

    msg!("Health factor: {} — position is liquidatable", health_factor);

    // ── 3. The Jupiter swap (target → collateral) runs BEFORE this ix ─────
    // We read how much collateral came back from the swap
    let pool_balance = ctx.accounts.liquidity_pool.amount;
    let borrow_amount = position.borrow_amount;

    require!(
        pool_balance >= params.minimum_collateral_out,
        ProtocolError::SlippageExceeded
    );

    // Collateral proceeds available for distribution
    let collateral_proceeds = pool_balance
        .checked_sub(
            ctx.accounts
                .pool_state
                .total_deposits
                .saturating_sub(position.collateral_amount),
        )
        .unwrap_or(pool_balance);

    // ── 4. Calculate liquidation bonus and remainder ───────────────────────
    let liquidator_bonus = calculate_fee(collateral_proceeds, config.liquidation_bonus_bps)?;

    // Repay borrow from proceeds
    let after_repay = collateral_proceeds.saturating_sub(borrow_amount);

    // Bonus comes from post-repay remainder
    let actual_bonus = liquidator_bonus.min(after_repay);
    let owner_remainder = after_repay.saturating_sub(actual_bonus);

    let vault_bump   = ctx.bumps.vault_authority;
    let seeds: &[&[u8]]     = &[SEED_VAULT_AUTHORITY, &[vault_bump]];
    let signer: &[&[&[u8]]] = &[seeds];

    // ── 5. Send bonus to liquidator ───────────────────────────────────────
    if actual_bonus > 0 {
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from:      ctx.accounts.liquidity_pool.to_account_info(),
                    to:        ctx.accounts.liquidator_collateral_account.to_account_info(),
                    authority: ctx.accounts.vault_authority.to_account_info(),
                },
                signer,
            ),
            actual_bonus,
        )?;
    }

    // ── 6. Return any remainder to position owner ─────────────────────────
    if owner_remainder > 0 {
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from:      ctx.accounts.liquidity_pool.to_account_info(),
                    to:        ctx.accounts.owner_collateral_account.to_account_info(),
                    authority: ctx.accounts.vault_authority.to_account_info(),
                },
                signer,
            ),
            owner_remainder,
        )?;
    }

    // ── 7. Update pool state ──────────────────────────────────────────────
    let pool = &mut ctx.accounts.pool_state;
    pool.total_deposits = pool
        .total_deposits
        .checked_sub(position.collateral_amount)
        .ok_or(error!(ProtocolError::MathUnderflow))?;
    pool.total_borrows = pool
        .total_borrows
        .checked_sub(borrow_amount)
        .ok_or(error!(ProtocolError::MathUnderflow))?;

    emit!(PositionLiquidated {
        position_owner:              position.owner,
        liquidator:                  ctx.accounts.liquidator.key(),
        position:                    ctx.accounts.position.key(),
        borrow_repaid:               borrow_amount,
        liquidator_bonus:            actual_bonus,
        owner_remainder,
        health_factor_at_liquidation: health_factor,
        timestamp:                   clock.unix_timestamp,
    });

    msg!(
        "Liquidated. bonus={} owner_remainder={} health={}",
        actual_bonus,
        owner_remainder,
        health_factor
    );

    Ok(())
}
