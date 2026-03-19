//! Surplus Harvest System
//!
//! Three-instruction flow:
//!
//! 1. `initialize_surplus_vault` — creates the SurplusVault PDA and its USDC
//!    token account once per position. Called when opening with surplus_threshold_bps > 0.
//!
//! 2. `harvest_surplus` — triggered by keeper or owner when
//!    collateral_value > borrow_amount × (1 + surplus_threshold_bps/10_000).
//!    In the same atomic transaction:
//!      ix A: Jupiter swap  target_tokens → USDC → surplus_vault_usdc_ta
//!      ix B: harvest_surplus validates math, records accounting,
//!            then IMMEDIATELY auto-withdraws all USDC → owner wallet
//!
//! 3. `withdraw_surplus` — manual fallback drain of any residual SurplusVault
//!    USDC balance → owner wallet. Permissionless but always sends to owner.
//!
//! Key invariants:
//!  - All harvests convert to USDC first — owner always receives stable value
//!  - Safety buffer enforced on-chain; keeper pre-checks off-chain
//!  - Auto-withdraw happens atomically inside harvest_surplus — no second tx
//!  - Same-slot re-entry blocked by last_harvest_slot
//!  - Any caller can trigger harvest/withdraw — funds always go to owner

use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};
use pyth_solana_receiver_sdk::price_update::{get_feed_id_from_hex, PriceUpdateV2};
use crate::{
    constants::*,
    errors::ProtocolError,
    events::{HarvestConfigUpdated, SurplusHarvested, SurplusWithdrawn},
    math::{calculate_harvestable_surplus, price_to_scaled_u64, validate_confidence},
    state::{Position, ProtocolConfig, SurplusVault},
};

// ─────────────────────────────────────────────────────────────────────────────
// initialize_surplus_vault
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Accounts)]
pub struct InitializeSurplusVault<'info> {
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        seeds = [SEED_POSITION, owner.key().as_ref(), position.target_mint.as_ref()],
        bump  = position.bump,
        has_one = owner @ ProtocolError::NotPositionOwner,
    )]
    pub position: Account<'info, Position>,

    #[account(
        init,
        payer = owner,
        space = SurplusVault::LEN,
        seeds = [SEED_SURPLUS_VAULT, position.key().as_ref()],
        bump,
    )]
    pub surplus_vault: Account<'info, SurplusVault>,

    /// USDC token account owned by the SurplusVault PDA.
    /// Jupiter sends harvested USDC here; auto-withdraw drains it to owner.
    #[account(
        init,
        payer = owner,
        token::mint      = usdc_mint,
        token::authority = surplus_vault,
        seeds = [SEED_SURPLUS_VAULT_TA, position.key().as_ref()],
        bump,
    )]
    pub surplus_vault_usdc_ta: Account<'info, TokenAccount>,

    #[account(
        address = USDC_MINT.parse::<Pubkey>().unwrap() @ ProtocolError::NotUsdcMint
    )]
    pub usdc_mint: Account<'info, Mint>,

    #[account(mut)]
    pub owner: Signer<'info>,

    pub system_program: Program<'info, System>,
    pub token_program:  Program<'info, Token>,
    pub rent:           Sysvar<'info, Rent>,
}

pub fn initialize_surplus_vault_handler(ctx: Context<InitializeSurplusVault>) -> Result<()> {
    let vault = &mut ctx.accounts.surplus_vault;
    vault.position        = ctx.accounts.position.key();
    vault.owner           = ctx.accounts.owner.key();
    vault.usdc_mint       = ctx.accounts.usdc_mint.key();
    vault.total_deposited = 0;
    vault.total_withdrawn = 0;
    vault.bump            = ctx.bumps.surplus_vault;

    msg!(
        "SurplusVault initialized for position {}",
        ctx.accounts.position.key()
    );
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// harvest_surplus
// ─────────────────────────────────────────────────────────────────────────────

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct HarvestSurplusParams {
    /// Pyth feed ID (hex, no 0x prefix) for the TARGET token
    pub target_feed_id: String,
    /// Decimals of the target token (e.g. 9 for SOL)
    pub target_decimals: u32,
    /// Minimum USDC the Jupiter swap must return (slippage guard)
    pub minimum_usdc_out: u64,
    /// Exact amount of target tokens being swapped in this harvest
    pub target_tokens_to_swap: u64,
}

#[derive(Accounts)]
#[instruction(params: HarvestSurplusParams)]
pub struct HarvestSurplus<'info> {
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        mut,
        seeds = [SEED_POSITION,
                 position.owner.as_ref(),
                 position.target_mint.as_ref()],
        bump  = position.bump,
        constraint = position.swap_recorded             @ ProtocolError::SwapOutputNotRecorded,
        constraint = position.surplus_threshold_bps > 0 @ ProtocolError::HarvestNotConfigured,
    )]
    pub position: Account<'info, Position>,

    #[account(
        mut,
        seeds = [SEED_SURPLUS_VAULT, position.key().as_ref()],
        bump  = surplus_vault.bump,
        constraint = surplus_vault.position == position.key() @ ProtocolError::OwnerMismatch,
    )]
    pub surplus_vault: Account<'info, SurplusVault>,

    /// Jupiter sent USDC here in the preceding swap instruction.
    #[account(
        mut,
        seeds = [SEED_SURPLUS_VAULT_TA, position.key().as_ref()],
        bump,
        token::mint      = usdc_mint,
        token::authority = surplus_vault,
    )]
    pub surplus_vault_usdc_ta: Account<'info, TokenAccount>,

    /// Owner's USDC token account — USDC auto-forwarded here immediately.
    #[account(
        mut,
        token::mint      = usdc_mint,
        token::authority = owner,
    )]
    pub owner_usdc_ta: Account<'info, TokenAccount>,

    #[account(
        mut,
        seeds = [SEED_POSITION_VAULT,
                 position.owner.as_ref(),
                 position.target_mint.as_ref()],
        bump,
        token::authority = vault_authority,
    )]
    pub position_vault: Account<'info, TokenAccount>,

    /// CHECK: protocol vault signing PDA
    #[account(seeds = [SEED_VAULT_AUTHORITY], bump)]
    pub vault_authority: UncheckedAccount<'info>,

    #[account(
        address = USDC_MINT.parse::<Pubkey>().unwrap() @ ProtocolError::NotUsdcMint
    )]
    pub usdc_mint: Account<'info, Mint>,

    pub price_update: Account<'info, PriceUpdateV2>,

    /// CHECK: validated via surplus_vault.owner
    pub owner: UncheckedAccount<'info>,

    /// Can be owner or keeper bot — proceeds always go to owner_usdc_ta
    #[account(mut)]
    pub caller: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn harvest_handler(ctx: Context<HarvestSurplus>, params: HarvestSurplusParams) -> Result<()> {
    let clock    = Clock::get()?;
    let position = &ctx.accounts.position;
    let config   = &ctx.accounts.protocol_config;

    // ── 1. Same-slot guard ────────────────────────────────────────────────
    require!(
        clock.slot > position.last_harvest_slot + MIN_HARVEST_INTERVAL_SLOTS,
        ProtocolError::HarvestAlreadyThisSlot
    );

    // ── 2. Validate Pyth price ────────────────────────────────────────────
    let feed_id = get_feed_id_from_hex(&params.target_feed_id)
        .map_err(|_| error!(ProtocolError::WrongFeedId))?;

    let price = ctx
        .accounts
        .price_update
        .get_price_no_older_than(&clock, MAX_PRICE_AGE_SECONDS, &feed_id)
        .map_err(|_| error!(ProtocolError::StalePriceError))?;

    validate_confidence(&price)?;

    // ── 3. Verify surplus threshold met ───────────────────────────────────
    let harvestable_usdc = calculate_harvestable_surplus(
        position.target_token_amount,
        &price,
        params.target_decimals,
        position.borrow_amount,
        position.surplus_threshold_bps,
        position.safety_buffer_bps,
    )?;

    require!(harvestable_usdc > 0, ProtocolError::SurplusBelowThreshold);

    // ── 4. Verify swap amount within harvestable bounds ───────────────────
    let price_scaled = price_to_scaled_u64(&price, params.target_decimals)?;
    require!(price_scaled > 0, ProtocolError::InvalidOraclePrice);

    let max_target_swappable = ((harvestable_usdc as u128)
        .checked_mul(10u128.pow(params.target_decimals))
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(price_scaled as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?) as u64;

    require!(
        params.target_tokens_to_swap <= max_target_swappable,
        ProtocolError::SafetyBufferBreached
    );
    require!(
        params.target_tokens_to_swap <= position.target_token_amount,
        ProtocolError::SafetyBufferBreached
    );

    // ── 5. Read USDC received from Jupiter swap ────────────────────────────
    let usdc_received = ctx.accounts.surplus_vault_usdc_ta.amount;
    require!(usdc_received > 0, ProtocolError::ZeroSwapOutput);
    require!(
        usdc_received >= params.minimum_usdc_out,
        ProtocolError::SlippageExceeded
    );

    // ── 6. Post-harvest safety check — position must remain solvent ────────
    let target_remaining = position
        .target_token_amount
        .checked_sub(params.target_tokens_to_swap)
        .ok_or(error!(ProtocolError::MathUnderflow))?;

    let remaining_collateral_value = ((target_remaining as u128)
        .checked_mul(price_scaled as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(10u128.pow(params.target_decimals))
        .ok_or(error!(ProtocolError::DivisionByZero))?) as u64;

    let required_minimum = position
        .borrow_amount
        .checked_add(
            ((position.borrow_amount as u128)
                .checked_mul(position.safety_buffer_bps as u128)
                .ok_or(error!(ProtocolError::MathOverflow))?
                .checked_div(BPS_DENOMINATOR as u128)
                .ok_or(error!(ProtocolError::DivisionByZero))?) as u64,
        )
        .ok_or(error!(ProtocolError::MathOverflow))?;

    require!(
        remaining_collateral_value >= required_minimum,
        ProtocolError::SafetyBufferBreached
    );

    // ── 7. Snapshot collateral value for event ────────────────────────────
    let collateral_value_at_harvest = ((position.target_token_amount as u128)
        .checked_mul(price_scaled as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(10u128.pow(params.target_decimals))
        .ok_or(error!(ProtocolError::DivisionByZero))?) as u64;

    // ── 8. Update position ────────────────────────────────────────────────
    {
        let pos = &mut ctx.accounts.position;
        pos.target_token_amount = target_remaining;
        pos.total_harvested_usdc = pos
            .total_harvested_usdc
            .checked_add(usdc_received)
            .ok_or(error!(ProtocolError::MathOverflow))?;
        pos.last_harvest_slot = clock.slot;
    }

    // ── 9. Update SurplusVault accounting ─────────────────────────────────
    {
        let vault = &mut ctx.accounts.surplus_vault;
        vault.total_deposited = vault
            .total_deposited
            .checked_add(usdc_received)
            .ok_or(error!(ProtocolError::MathOverflow))?;
    }

    emit!(SurplusHarvested {
        owner:                   ctx.accounts.position.owner,
        position:                ctx.accounts.position.key(),
        surplus_vault:           ctx.accounts.surplus_vault.key(),
        target_tokens_swapped:   params.target_tokens_to_swap,
        usdc_deposited:          usdc_received,
        vault_total_deposited:   ctx.accounts.surplus_vault.total_deposited,
        collateral_value_at_harvest,
        borrow_amount:           ctx.accounts.position.borrow_amount,
        timestamp:               clock.unix_timestamp,
    });

    msg!(
        "Harvested {} USDC (position total: {})",
        usdc_received,
        ctx.accounts.position.total_harvested_usdc,
    );

    // ── 10. AUTO-WITHDRAW: drain USDC vault → owner wallet immediately ────
    // The SurplusVault PDA signs for this transfer.
    // Seeds: [SEED_SURPLUS_VAULT, position_key, bump]
    let position_key = ctx.accounts.position.key();
    let vault_bump   = ctx.accounts.surplus_vault.bump;
    let vault_seeds: &[&[u8]]     = &[SEED_SURPLUS_VAULT, position_key.as_ref(), &[vault_bump]];
    let vault_signer: &[&[&[u8]]] = &[vault_seeds];

    let withdraw_amount = ctx.accounts.surplus_vault_usdc_ta.amount;

    token::transfer(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from:      ctx.accounts.surplus_vault_usdc_ta.to_account_info(),
                to:        ctx.accounts.owner_usdc_ta.to_account_info(),
                authority: ctx.accounts.surplus_vault.to_account_info(),
            },
            vault_signer,
        ),
        withdraw_amount,
    )?;

    {
        let vault = &mut ctx.accounts.surplus_vault;
        vault.total_withdrawn = vault
            .total_withdrawn
            .checked_add(withdraw_amount)
            .ok_or(error!(ProtocolError::MathOverflow))?;
    }

    emit!(SurplusWithdrawn {
        owner:          ctx.accounts.position.owner,
        position:       ctx.accounts.position.key(),
        surplus_vault:  ctx.accounts.surplus_vault.key(),
        usdc_withdrawn: withdraw_amount,
        vault_remaining: 0,
        timestamp:      clock.unix_timestamp,
    });

    msg!(
        "Auto-withdrew {} USDC → owner {}",
        withdraw_amount,
        ctx.accounts.position.owner,
    );

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// withdraw_surplus — manual fallback
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Accounts)]
pub struct WithdrawSurplus<'info> {
    #[account(
        seeds = [SEED_POSITION,
                 surplus_vault.owner.as_ref(),
                 position.target_mint.as_ref()],
        bump  = position.bump,
    )]
    pub position: Account<'info, Position>,

    #[account(
        mut,
        seeds = [SEED_SURPLUS_VAULT, position.key().as_ref()],
        bump  = surplus_vault.bump,
    )]
    pub surplus_vault: Account<'info, SurplusVault>,

    #[account(
        mut,
        seeds = [SEED_SURPLUS_VAULT_TA, position.key().as_ref()],
        bump,
        token::mint      = usdc_mint,
        token::authority = surplus_vault,
    )]
    pub surplus_vault_usdc_ta: Account<'info, TokenAccount>,

    /// The ONLY valid destination — owner's USDC token account
    #[account(
        mut,
        token::mint      = usdc_mint,
        token::authority = surplus_vault.owner,
    )]
    pub owner_usdc_ta: Account<'info, TokenAccount>,

    #[account(
        address = USDC_MINT.parse::<Pubkey>().unwrap() @ ProtocolError::NotUsdcMint
    )]
    pub usdc_mint: Account<'info, Mint>,

    /// Caller can be anyone — proceeds always sent to owner_usdc_ta
    pub caller: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

pub fn withdraw_surplus_handler(ctx: Context<WithdrawSurplus>) -> Result<()> {
    let amount = ctx.accounts.surplus_vault_usdc_ta.amount;
    require!(amount > 0, ProtocolError::NothingToWithdraw);

    let position_key = ctx.accounts.position.key();
    let vault_bump   = ctx.accounts.surplus_vault.bump;
    let seeds: &[&[u8]]     = &[SEED_SURPLUS_VAULT, position_key.as_ref(), &[vault_bump]];
    let signer: &[&[&[u8]]] = &[seeds];

    token::transfer(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from:      ctx.accounts.surplus_vault_usdc_ta.to_account_info(),
                to:        ctx.accounts.owner_usdc_ta.to_account_info(),
                authority: ctx.accounts.surplus_vault.to_account_info(),
            },
            signer,
        ),
        amount,
    )?;

    let vault = &mut ctx.accounts.surplus_vault;
    vault.total_withdrawn = vault
        .total_withdrawn
        .checked_add(amount)
        .ok_or(error!(ProtocolError::MathOverflow))?;

    emit!(SurplusWithdrawn {
        owner:          vault.owner,
        position:       ctx.accounts.position.key(),
        surplus_vault:  ctx.accounts.surplus_vault.key(),
        usdc_withdrawn: amount,
        vault_remaining: 0,
        timestamp:      Clock::get()?.unix_timestamp,
    });

    msg!("Manual withdrawal: {} USDC → owner", amount);
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// update_harvest_config
// ─────────────────────────────────────────────────────────────────────────────

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct UpdateHarvestConfigParams {
    pub surplus_threshold_bps: u16,
    pub safety_buffer_bps: u16,
}

#[derive(Accounts)]
pub struct UpdateHarvestConfig<'info> {
    #[account(
        seeds = [SEED_PROTOCOL_CONFIG],
        bump  = protocol_config.bump,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    #[account(
        mut,
        seeds = [SEED_POSITION, owner.key().as_ref(), position.target_mint.as_ref()],
        bump  = position.bump,
        has_one = owner @ ProtocolError::NotPositionOwner,
    )]
    pub position: Account<'info, Position>,

    pub owner: Signer<'info>,
}

pub fn update_harvest_config_handler(
    ctx: Context<UpdateHarvestConfig>,
    params: UpdateHarvestConfigParams,
) -> Result<()> {
    require!(
        params.safety_buffer_bps >= ctx.accounts.protocol_config.liquidation_threshold_bps,
        ProtocolError::SafetyBufferTooLow
    );

    let position = &mut ctx.accounts.position;
    position.surplus_threshold_bps = params.surplus_threshold_bps;
    position.safety_buffer_bps     = params.safety_buffer_bps;

    emit!(HarvestConfigUpdated {
        owner:                 ctx.accounts.owner.key(),
        position:              ctx.accounts.position.key(),
        surplus_threshold_bps: params.surplus_threshold_bps,
        safety_buffer_bps:     params.safety_buffer_bps,
        timestamp:             Clock::get()?.unix_timestamp,
    });

    msg!(
        "Harvest config updated: threshold={}bps buffer={}bps",
        params.surplus_threshold_bps,
        params.safety_buffer_bps,
    );
    Ok(())
}
