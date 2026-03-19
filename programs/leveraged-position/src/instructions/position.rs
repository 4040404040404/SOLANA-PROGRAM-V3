use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, Token, TokenAccount, Transfer},
};
use pyth_solana_receiver_sdk::price_update::{get_feed_id_from_hex, PriceUpdateV2};
use crate::{
    constants::*,
    errors::ProtocolError,
    events::*,
    math::*,
    state::{PoolState, Position, ProtocolConfig},
};

// ─────────────────────────────────────────────────────────────────────────────
// Open Position
// Design: open_position deposits collateral + issues borrow → records position state.
// The Jupiter swap runs as a SEPARATE instruction in the same transaction (Flash-Fill style).
// After the swap, record_swap_output must be called to finalize the position.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct OpenPositionParams {
    pub collateral_amount: u64,
    pub leverage_bps: u16,
    /// Pyth feed ID hex string for the collateral token
    pub collateral_feed_id: String,
    /// Decimals of the collateral token (e.g. 6 for USDC, 9 for SOL)
    pub collateral_decimals: u32,

    // ── Harvest config ────────────────────────────────────────────────────
    /// Surplus threshold in bps above borrow before harvest triggers.
    /// e.g. 1000 = harvest when surplus > 10% of borrow_amount.
    /// Set to 0 to disable automatic harvesting.
    pub surplus_threshold_bps: u16,

    /// Safety buffer maintained above borrow after every harvest (bps).
    /// Must be >= protocol liquidation_threshold_bps.
    /// e.g. 11500 = always keep 115% collateral coverage after harvest.
    pub safety_buffer_bps: u16,
}

#[derive(Accounts)]
#[instruction(params: OpenPositionParams)]
pub struct OpenPosition<'info> {
    // ── Protocol state ───────────────────────────────────────────────────
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
        constraint = !protocol_config.paused @ ProtocolError::ProtocolPaused,
        constraint = params.leverage_bps <= protocol_config.max_leverage_bps
                     @ ProtocolError::LeverageTooHigh,
        constraint = params.leverage_bps >= MIN_LEVERAGE_BPS
                     @ ProtocolError::LeverageTooLow,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        mut,
        seeds = [SEED_POOL_STATE, collateral_mint.key().as_ref()],
        bump  = pool_state.bump,
        constraint = pool_state.mint == collateral_mint.key() @ ProtocolError::MintMismatch,
    )]
    pub pool_state: Account<'info, PoolState>,

    // ── Position PDA ─────────────────────────────────────────────────────
    #[account(
        init,
        payer = user,
        space = Position::LEN,
        seeds = [SEED_POSITION, user.key().as_ref(), target_mint.key().as_ref()],
        bump,
    )]
    pub position: Account<'info, Position>,

    // ── Vault for target tokens (holds the longed token after swap) ───────
    #[account(
        init,
        payer = user,
        token::mint      = target_mint,
        token::authority = vault_authority,
        seeds = [SEED_POSITION_VAULT, user.key().as_ref(), target_mint.key().as_ref()],
        bump,
    )]
    pub position_vault: Account<'info, TokenAccount>,

    // ── Token accounts ────────────────────────────────────────────────────
    #[account(
        mut,
        token::mint      = collateral_mint,
        token::authority = user,
    )]
    pub user_collateral_account: Account<'info, TokenAccount>,

    #[account(
        mut,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    // ── Signing PDA ───────────────────────────────────────────────────────
    /// CHECK: Pure signing authority PDA — no data
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    // ── Mints ─────────────────────────────────────────────────────────────
    pub collateral_mint: Account<'info, Mint>,
    pub target_mint:     Account<'info, Mint>,

    // ── Pyth price oracle ─────────────────────────────────────────────────
    // Anchor validates ownership by Pyth Pull Oracle program automatically.
    pub price_update: Account<'info, PriceUpdateV2>,

    // ── System accounts ───────────────────────────────────────────────────
    #[account(mut)]
    pub user: Signer<'info>,

    pub system_program:  Program<'info, System>,
    pub token_program:   Program<'info, Token>,
    pub rent:            Sysvar<'info, Rent>,
}

pub fn open_handler(ctx: Context<OpenPosition>, params: OpenPositionParams) -> Result<()> {
    require!(params.collateral_amount > 0, ProtocolError::ZeroCollateral);

    let clock = Clock::get()?;

    // ── 1. Validate Pyth price ────────────────────────────────────────────
    let feed_id = get_feed_id_from_hex(&params.collateral_feed_id)
        .map_err(|_| error!(ProtocolError::WrongFeedId))?;

    let price = ctx
        .accounts
        .price_update
        .get_price_no_older_than(&clock, MAX_PRICE_AGE_SECONDS, &feed_id)
        .map_err(|_| error!(ProtocolError::StalePriceError))?;

    validate_confidence(&price)?;

    // ── 2. Calculate borrow amount ────────────────────────────────────────
    let borrow_amount = calculate_borrow_amount(params.collateral_amount, params.leverage_bps)?;

    // ── 3. Validate pool has enough liquidity ────────────────────────────
    require!(
        ctx.accounts.pool_state.available_liquidity() >= borrow_amount,
        ProtocolError::InsufficientPoolLiquidity
    );

    // ── 4. Validate collateral ratio ──────────────────────────────────────
    let collateral_value = price_to_scaled_u64(&price, params.collateral_decimals)?;
    let total_collateral_value = (params.collateral_amount as u128)
        .checked_mul(collateral_value as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(10u128.pow(params.collateral_decimals))
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    let min_required = minimum_collateral_for_borrow(
        borrow_amount,
        ctx.accounts.protocol_config.collateral_ratio_bps,
    )?;

    require!(
        total_collateral_value >= min_required as u128,
        ProtocolError::InsufficientCollateral
    );

    // ── 5. Transfer collateral from user → vault ──────────────────────────
    token::transfer(
        CpiContext::new(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from:      ctx.accounts.user_collateral_account.to_account_info(),
                to:        ctx.accounts.liquidity_pool.to_account_info(),
                authority: ctx.accounts.user.to_account_info(),
            },
        ),
        params.collateral_amount,
    )?;

    // ── 6. Update pool state ──────────────────────────────────────────────
    let pool = &mut ctx.accounts.pool_state;
    pool.total_deposits = pool
        .total_deposits
        .checked_add(params.collateral_amount)
        .ok_or(error!(ProtocolError::MathOverflow))?;
    pool.total_borrows = pool
        .total_borrows
        .checked_add(borrow_amount)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    // ── 7. Record position state ──────────────────────────────────────────
    let position = &mut ctx.accounts.position;
    position.owner                = ctx.accounts.user.key();
    position.collateral_mint      = ctx.accounts.collateral_mint.key();
    position.collateral_amount    = params.collateral_amount;
    position.borrow_amount        = borrow_amount;
    position.target_mint          = ctx.accounts.target_mint.key();
    position.target_token_amount  = 0; // set by record_swap_output
    position.entry_price          = price.price;
    position.entry_price_expo     = price.exponent;
    position.leverage_bps         = params.leverage_bps;
    position.opened_at_slot       = clock.slot;
    position.opened_at            = clock.unix_timestamp;
    position.swap_recorded        = false;
    position.bump                 = ctx.bumps.position;

    // ── Harvest config ────────────────────────────────────────────────────
    if params.surplus_threshold_bps > 0 {
        require!(
            params.safety_buffer_bps >= ctx.accounts.protocol_config.liquidation_threshold_bps,
            ProtocolError::SafetyBufferTooLow
        );
    }
    position.surplus_threshold_bps = params.surplus_threshold_bps;
    position.safety_buffer_bps     = params.safety_buffer_bps;
    position.total_harvested_usdc  = 0;
    position.last_harvest_slot     = 0;

    let total_swap_amount = params
        .collateral_amount
        .checked_add(borrow_amount)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    emit!(PositionOpened {
        owner:             ctx.accounts.user.key(),
        collateral_mint:   ctx.accounts.collateral_mint.key(),
        target_mint:       ctx.accounts.target_mint.key(),
        collateral_amount: params.collateral_amount,
        borrow_amount,
        total_swap_amount,
        leverage_bps:      params.leverage_bps,
        entry_price:       price.price,
        entry_price_expo:  price.exponent,
        opened_at_slot:    clock.slot,
        timestamp:         clock.unix_timestamp,
    });

    msg!(
        "Position opened: collateral={} borrow={} total_swap={}",
        params.collateral_amount,
        borrow_amount,
        total_swap_amount
    );

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Record Swap Output
// Called AFTER the Jupiter swap instruction in the same transaction.
// Reads vault balance to determine actual tokens received.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Accounts)]
pub struct RecordSwapOutput<'info> {
    #[account(
        mut,
        seeds = [SEED_POSITION, user.key().as_ref(), position.target_mint.as_ref()],
        bump  = position.bump,
        has_one = owner @ ProtocolError::NotPositionOwner,
        constraint = !position.swap_recorded @ ProtocolError::SwapAlreadyRecorded,
    )]
    pub position: Account<'info, Position>,

    #[account(
        seeds = [SEED_POSITION_VAULT, user.key().as_ref(), position.target_mint.as_ref()],
        bump,
        token::authority = vault_authority,
    )]
    pub position_vault: Account<'info, TokenAccount>,

    /// CHECK: PDA signer
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    /// CHECK: validated by position.owner == owner
    pub owner: UncheckedAccount<'info>,

    #[account(mut)]
    pub user: Signer<'info>,
}

pub fn record_swap_handler(ctx: Context<RecordSwapOutput>, minimum_amount_out: u64) -> Result<()> {
    // Vault balance IS the swap output — vault delta method
    let vault_balance = ctx.accounts.position_vault.amount;

    require!(vault_balance > 0, ProtocolError::ZeroSwapOutput);
    require!(
        vault_balance >= minimum_amount_out,
        ProtocolError::SlippageExceeded
    );

    let position = &mut ctx.accounts.position;
    position.target_token_amount = vault_balance;
    position.swap_recorded = true;

    emit!(SwapOutputRecorded {
        owner:               position.owner,
        position:            ctx.accounts.position.key(),
        target_token_amount: vault_balance,
        timestamp:           Clock::get()?.unix_timestamp,
    });

    msg!("Swap output recorded: {} target tokens", vault_balance);
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Close Position
// Repays borrow, releases collateral, sends net PnL to user.
// Jupiter swap (target → collateral) must precede this instruction in same tx.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct ClosePositionParams {
    pub minimum_collateral_out: u64, // slippage protection on the exit swap
}

#[derive(Accounts)]
pub struct ClosePosition<'info> {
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
        seeds = [SEED_POSITION, user.key().as_ref(), position.target_mint.as_ref()],
        bump  = position.bump,
        has_one = owner @ ProtocolError::NotPositionOwner,
        constraint = position.swap_recorded @ ProtocolError::SwapOutputNotRecorded,
        close  = user,
    )]
    pub position: Account<'info, Position>,

    // Collateral vault (holds the returned collateral post-swap)
    #[account(
        mut,
        seeds = [SEED_LIQUIDITY_POOL, collateral_mint.key().as_ref()],
        bump,
        token::mint      = collateral_mint,
        token::authority = vault_authority,
    )]
    pub liquidity_pool: Account<'info, TokenAccount>,

    // User's collateral destination
    #[account(
        mut,
        token::mint      = collateral_mint,
        token::authority = user,
    )]
    pub user_collateral_account: Account<'info, TokenAccount>,

    // Fee recipient account
    #[account(
        mut,
        token::mint = collateral_mint,
    )]
    pub fee_recipient_account: Account<'info, TokenAccount>,

    /// CHECK: PDA signer
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    pub collateral_mint: Account<'info, Mint>,

    /// CHECK: validated via has_one on position
    pub owner: UncheckedAccount<'info>,

    #[account(mut)]
    pub user: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn close_handler(ctx: Context<ClosePosition>, params: ClosePositionParams) -> Result<()> {
    let clock  = Clock::get()?;
    let config = &ctx.accounts.protocol_config;

    // ── 1. Enforce hold period ────────────────────────────────────────────
    require!(
        clock.slot > ctx.accounts.position.opened_at_slot + MIN_HOLD_SLOTS,
        ProtocolError::HoldPeriodNotMet
    );

    // ── 2. Read collateral available in vault BEFORE any transfers ────────
    // The exit Jupiter swap (target → collateral) must have run before this ix.
    // The returned collateral lands in the liquidity_pool vault.
    let pool_balance = ctx.accounts.liquidity_pool.amount;
    let borrow_amount = ctx.accounts.position.borrow_amount;
    let collateral_deposited = ctx.accounts.position.collateral_amount;

    // The pool balance includes: original deposits + returned swap proceeds
    // "returned proceeds" = pool_balance - (total_deposits - collateral_deposited - borrow_amount)
    // For simplicity: user gets pool_balance - borrow_amount (covers the outstanding borrow)
    // then gets their collateral_deposited back (net of fees)
    require!(
        pool_balance >= borrow_amount,
        ProtocolError::InsufficientPoolLiquidity
    );

    // Proceeds from swap that came back
    // We assume the Jupiter swap sent proceeds directly into the liquidity_pool
    let swap_proceeds = pool_balance
        .checked_sub(
            ctx.accounts.pool_state.total_deposits
                .checked_sub(collateral_deposited)
                .unwrap_or(0),
        )
        .unwrap_or(0);

    let total_returned = swap_proceeds
        .checked_add(collateral_deposited)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    require!(
        total_returned >= params.minimum_collateral_out,
        ProtocolError::SlippageExceeded
    );

    // ── 3. Calculate fee and net proceeds ────────────────────────────────
    let fee = calculate_fee(total_returned, config.protocol_fee_bps)?;
    let user_proceeds = total_returned
        .checked_sub(borrow_amount)
        .ok_or(error!(ProtocolError::MathUnderflow))?
        .checked_sub(fee)
        .ok_or(error!(ProtocolError::MathUnderflow))?;

    let vault_bump   = ctx.bumps.vault_authority;
    let seeds: &[&[u8]]     = &[SEED_VAULT_AUTHORITY, &[vault_bump]];
    let signer: &[&[&[u8]]] = &[seeds];

    // ── 4. Send fee to protocol fee recipient ─────────────────────────────
    if fee > 0 {
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from:      ctx.accounts.liquidity_pool.to_account_info(),
                    to:        ctx.accounts.fee_recipient_account.to_account_info(),
                    authority: ctx.accounts.vault_authority.to_account_info(),
                },
                signer,
            ),
            fee,
        )?;
    }

    // ── 5. Transfer net proceeds to user ──────────────────────────────────
    if user_proceeds > 0 {
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from:      ctx.accounts.liquidity_pool.to_account_info(),
                    to:        ctx.accounts.user_collateral_account.to_account_info(),
                    authority: ctx.accounts.vault_authority.to_account_info(),
                },
                signer,
            ),
            user_proceeds,
        )?;
    }

    // ── 6. Update pool state ──────────────────────────────────────────────
    let pool = &mut ctx.accounts.pool_state;
    pool.total_deposits = pool
        .total_deposits
        .checked_sub(collateral_deposited)
        .ok_or(error!(ProtocolError::MathUnderflow))?;
    pool.total_borrows = pool
        .total_borrows
        .checked_sub(borrow_amount)
        .ok_or(error!(ProtocolError::MathUnderflow))?;
    pool.accumulated_fees = pool
        .accumulated_fees
        .checked_add(fee)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    let pnl = user_proceeds as i64 - collateral_deposited as i64;

    emit!(PositionClosed {
        owner:              ctx.accounts.user.key(),
        position:           ctx.accounts.position.key(),
        collateral_returned: user_proceeds,
        borrow_repaid:      borrow_amount,
        protocol_fee:       fee,
        pnl,
        timestamp:          clock.unix_timestamp,
    });

    msg!("Position closed. PnL={} fee={}", pnl, fee);
    Ok(())
}
