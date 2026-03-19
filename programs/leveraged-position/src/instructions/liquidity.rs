use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};
use crate::{
    constants::*,
    errors::ProtocolError,
    events::{LiquidityDeposited, LiquidityWithdrawn},
    state::{PoolState, ProtocolConfig},
};

// ─────────────────────────────────────────────────────────────────────────────
// Deposit Liquidity
// ─────────────────────────────────────────────────────────────────────────────
#[derive(Accounts)]
pub struct DepositLiquidity<'info> {
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
        constraint = !protocol_config.paused @ ProtocolError::ProtocolPaused,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        mut,
        seeds = [SEED_POOL_STATE, collateral_mint.key().as_ref()],
        bump  = pool_state.bump,
        constraint = pool_state.mint == collateral_mint.key() @ ProtocolError::MintMismatch,
    )]
    pub pool_state: Account<'info, PoolState>,

    #[account(
        mut,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    /// CHECK: Signing PDA — validated by seeds
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    #[account(
        mut,
        token::mint      = collateral_mint,
        token::authority = provider,
    )]
    pub provider_token_account: Account<'info, TokenAccount>,

    pub collateral_mint: Account<'info, Mint>,

    #[account(mut)]
    pub provider: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn deposit_handler(ctx: Context<DepositLiquidity>, amount: u64) -> Result<()> {
    require!(amount > 0, ProtocolError::ZeroCollateral);

    token::transfer(
        CpiContext::new(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from:      ctx.accounts.provider_token_account.to_account_info(),
                to:        ctx.accounts.liquidity_pool.to_account_info(),
                authority: ctx.accounts.provider.to_account_info(),
            },
        ),
        amount,
    )?;

    let pool = &mut ctx.accounts.pool_state;
    pool.total_deposits = pool
        .total_deposits
        .checked_add(amount)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    emit!(LiquidityDeposited {
        provider: ctx.accounts.provider.key(),
        mint:     ctx.accounts.collateral_mint.key(),
        amount,
        total_pool_deposits: pool.total_deposits,
        timestamp: Clock::get()?.unix_timestamp,
    });

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Withdraw Liquidity
// ─────────────────────────────────────────────────────────────────────────────
#[derive(Accounts)]
pub struct WithdrawLiquidity<'info> {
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

    #[account(
        mut,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    /// CHECK: Signing PDA
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    #[account(
        mut,
        token::mint      = collateral_mint,
        token::authority = provider,
    )]
    pub provider_token_account: Account<'info, TokenAccount>,

    pub collateral_mint: Account<'info, Mint>,

    #[account(mut)]
    pub provider: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn withdraw_handler(ctx: Context<WithdrawLiquidity>, amount: u64) -> Result<()> {
    require!(amount > 0, ProtocolError::ZeroCollateral);

    let pool = &ctx.accounts.pool_state;
    require!(
        pool.available_liquidity() >= amount,
        ProtocolError::InsufficientPoolLiquidity
    );

    let vault_bump = ctx.bumps.vault_authority;
    let seeds: &[&[u8]]     = &[SEED_VAULT_AUTHORITY, &[vault_bump]];
    let signer: &[&[&[u8]]] = &[seeds];

    token::transfer(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from:      ctx.accounts.liquidity_pool.to_account_info(),
                to:        ctx.accounts.provider_token_account.to_account_info(),
                authority: ctx.accounts.vault_authority.to_account_info(),
            },
            signer,
        ),
        amount,
    )?;

    let pool = &mut ctx.accounts.pool_state;
    pool.total_deposits = pool
        .total_deposits
        .checked_sub(amount)
        .ok_or(error!(ProtocolError::MathUnderflow))?;

    emit!(LiquidityWithdrawn {
        provider: ctx.accounts.provider.key(),
        mint:     ctx.accounts.collateral_mint.key(),
        amount,
        total_pool_deposits: pool.total_deposits,
        timestamp: Clock::get()?.unix_timestamp,
    });

    Ok(())
}
