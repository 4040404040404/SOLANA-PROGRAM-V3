use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, Token, TokenAccount, Transfer},
    token_interface,
};
use pyth_solana_receiver_sdk::price_update::{get_feed_id_from_hex, PriceUpdateV2};

pub mod constants;
pub mod errors;
pub mod events;
pub mod instructions;
pub mod math;
pub mod state;

use instructions::*;

declare_id!("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");

#[program]
pub mod leveraged_position {
    use super::*;

    /// Initialize the global protocol configuration.
    pub fn initialize_protocol(
        ctx: Context<InitializeProtocol>,
        params: InitializeProtocolParams,
    ) -> Result<()> {
        instructions::initialize::handler(ctx, params)
    }

    /// Update protocol configuration parameters. Admin-only.
    pub fn update_protocol_config(
        ctx: Context<UpdateProtocolConfig>,
        params: UpdateProtocolConfigParams,
    ) -> Result<()> {
        instructions::admin::update_config_handler(ctx, params)
    }

    /// Pause or unpause the protocol. Admin-only.
    pub fn set_paused(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
        instructions::admin::set_paused_handler(ctx, paused)
    }

    /// Deposit tokens into the lending pool (liquidity providers).
    pub fn deposit_liquidity(ctx: Context<DepositLiquidity>, amount: u64) -> Result<()> {
        instructions::liquidity::deposit_handler(ctx, amount)
    }

    /// Withdraw tokens from the lending pool.
    pub fn withdraw_liquidity(ctx: Context<WithdrawLiquidity>, amount: u64) -> Result<()> {
        instructions::liquidity::withdraw_handler(ctx, amount)
    }

    /// Open a leveraged long position.
    pub fn open_position(
        ctx: Context<OpenPosition>,
        params: OpenPositionParams,
    ) -> Result<()> {
        instructions::position::open_handler(ctx, params)
    }

    /// Record the output of the Jupiter swap after open_position.
    pub fn record_swap_output(
        ctx: Context<RecordSwapOutput>,
        minimum_amount_out: u64,
    ) -> Result<()> {
        instructions::position::record_swap_handler(ctx, minimum_amount_out)
    }

    /// Close a leveraged position.
    pub fn close_position(
        ctx: Context<ClosePosition>,
        params: ClosePositionParams,
    ) -> Result<()> {
        instructions::position::close_handler(ctx, params)
    }

    /// Liquidate an unhealthy position.
    pub fn liquidate_position(
        ctx: Context<LiquidatePosition>,
        params: LiquidatePositionParams,
    ) -> Result<()> {
        instructions::liquidation::handler(ctx, params)
    }

    /// Harvest surplus profit from a position.
    /// Triggered when collateral_value > borrow × (1 + surplus_threshold_bps/10_000).
    /// Jupiter swap (target → USDC) must precede this in the same tx.
    /// USDC is auto-withdrawn to owner's wallet in the same instruction.
    pub fn harvest_surplus(
        ctx: Context<HarvestSurplus>,
        params: HarvestSurplusParams,
    ) -> Result<()> {
        instructions::harvest::harvest_handler(ctx, params)
    }

    /// Initialize the SurplusVault PDA for a position.
    /// Must be called once before harvest_surplus can be used.
    pub fn initialize_surplus_vault(
        ctx: Context<InitializeSurplusVault>,
    ) -> Result<()> {
        instructions::harvest::initialize_surplus_vault_handler(ctx)
    }

    /// Manual fallback withdrawal of any residual USDC in the SurplusVault.
    /// Permissionless — anyone can call, but USDC always goes to the position owner.
    pub fn withdraw_surplus(ctx: Context<WithdrawSurplus>) -> Result<()> {
        instructions::harvest::withdraw_surplus_handler(ctx)
    }

    /// Update the harvest threshold and safety buffer for an existing position.
    /// Only callable by the position owner.
    pub fn update_harvest_config(
        ctx: Context<UpdateHarvestConfig>,
        params: UpdateHarvestConfigParams,
    ) -> Result<()> {
        instructions::harvest::update_harvest_config_handler(ctx, params)
    }

    /// Create a new SPL token mint and associated token account, optionally minting an initial supply.
    pub fn create_token(
        ctx: Context<CreateToken>,
        params: CreateTokenParams,
    ) -> Result<()> {
        instructions::create_token::create_token_handler(ctx, params)
    }

    /// Create two new SPL token mints (a pair) and their associated token accounts in a single atomic transaction.
    pub fn create_token_pair(
        ctx: Context<CreateTokenPair>,
        params: CreateTokenPairParams,
    ) -> Result<()> {
        instructions::create_token::create_token_pair_handler(ctx, params)
    }

    /// Mint additional tokens from an existing SPL token mint to a target token account.
    pub fn mint_token(
        ctx: Context<MintToken>,
        params: MintTokenParams,
    ) -> Result<()> {
        instructions::create_token::mint_token_handler(ctx, params)
    }
}
