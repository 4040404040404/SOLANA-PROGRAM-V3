use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, MintTo, Token, TokenAccount},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct CreateTokenParams {
    pub decimals: u8,
    pub initial_supply: u64,
}

#[derive(Accounts)]
#[instruction(params: CreateTokenParams)]
pub struct CreateToken<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(
        init,
        payer = payer,
        mint::decimals = params.decimals,
        mint::authority = payer,
        mint::freeze_authority = payer
    )]
    pub mint: Account<'info, Mint>,

    #[account(
        init_if_needed,
        payer = payer,
        associated_token::mint = mint,
        associated_token::authority = recipient
    )]
    pub token_account: Account<'info, TokenAccount>,

    pub recipient: SystemAccount<'info>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

pub fn create_token_handler(
    ctx: Context<CreateToken>,
    params: CreateTokenParams,
) -> Result<()> {
    msg!(
        "Creating SOL token mint {} with {} decimals",
        ctx.accounts.mint.key(),
        params.decimals
    );

    if params.initial_supply > 0 {
        msg!(
            "Minting initial supply of {} tokens to {}",
            params.initial_supply,
            ctx.accounts.token_account.key()
        );
        let cpi_accounts = MintTo {
            mint: ctx.accounts.mint.to_account_info(),
            to: ctx.accounts.token_account.to_account_info(),
            authority: ctx.accounts.payer.to_account_info(),
        };
        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);
        token::mint_to(cpi_ctx, params.initial_supply)?;
    }

    let clock = Clock::get()?;
    emit!(crate::events::TokenCreated {
        mint: ctx.accounts.mint.key(),
        authority: ctx.accounts.payer.key(),
        decimals: params.decimals,
        initial_supply: params.initial_supply,
        token_account: ctx.accounts.token_account.key(),
        timestamp: clock.unix_timestamp,
    });

    Ok(())
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct CreateTokenPairParams {
    pub decimals_a: u8,
    pub initial_supply_a: u64,
    pub decimals_b: u8,
    pub initial_supply_b: u64,
}

#[derive(Accounts)]
#[instruction(params: CreateTokenPairParams)]
pub struct CreateTokenPair<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(
        init,
        payer = payer,
        mint::decimals = params.decimals_a,
        mint::authority = payer,
        mint::freeze_authority = payer
    )]
    pub mint_a: Account<'info, Mint>,

    #[account(
        init_if_needed,
        payer = payer,
        associated_token::mint = mint_a,
        associated_token::authority = recipient
    )]
    pub token_account_a: Account<'info, TokenAccount>,

    #[account(
        init,
        payer = payer,
        mint::decimals = params.decimals_b,
        mint::authority = payer,
        mint::freeze_authority = payer
    )]
    pub mint_b: Account<'info, Mint>,

    #[account(
        init_if_needed,
        payer = payer,
        associated_token::mint = mint_b,
        associated_token::authority = recipient
    )]
    pub token_account_b: Account<'info, TokenAccount>,

    pub recipient: SystemAccount<'info>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

pub fn create_token_pair_handler(
    ctx: Context<CreateTokenPair>,
    params: CreateTokenPairParams,
) -> Result<()> {
    msg!(
        "Creating token pair: mint_a {} (dec {}) and mint_b {} (dec {})",
        ctx.accounts.mint_a.key(),
        params.decimals_a,
        ctx.accounts.mint_b.key(),
        params.decimals_b
    );

    if params.initial_supply_a > 0 {
        let cpi_accounts = MintTo {
            mint: ctx.accounts.mint_a.to_account_info(),
            to: ctx.accounts.token_account_a.to_account_info(),
            authority: ctx.accounts.payer.to_account_info(),
        };
        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);
        token::mint_to(cpi_ctx, params.initial_supply_a)?;
    }

    if params.initial_supply_b > 0 {
        let cpi_accounts = MintTo {
            mint: ctx.accounts.mint_b.to_account_info(),
            to: ctx.accounts.token_account_b.to_account_info(),
            authority: ctx.accounts.payer.to_account_info(),
        };
        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);
        token::mint_to(cpi_ctx, params.initial_supply_b)?;
    }

    let clock = Clock::get()?;
    emit!(crate::events::TokenPairCreated {
        mint_a: ctx.accounts.mint_a.key(),
        mint_b: ctx.accounts.mint_b.key(),
        authority: ctx.accounts.payer.key(),
        decimals_a: params.decimals_a,
        initial_supply_a: params.initial_supply_a,
        token_account_a: ctx.accounts.token_account_a.key(),
        decimals_b: params.decimals_b,
        initial_supply_b: params.initial_supply_b,
        token_account_b: ctx.accounts.token_account_b.key(),
        timestamp: clock.unix_timestamp,
    });

    Ok(())
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct MintTokenParams {
    pub amount: u64,
}

#[derive(Accounts)]
pub struct MintToken<'info> {
    pub mint_authority: Signer<'info>,

    #[account(
        mut,
        mint::authority = mint_authority
    )]
    pub mint: Account<'info, Mint>,

    #[account(
        mut,
        constraint = token_account.mint == mint.key()
    )]
    pub token_account: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
}

pub fn mint_token_handler(
    ctx: Context<MintToken>,
    params: MintTokenParams,
) -> Result<()> {
    msg!(
        "Minting {} tokens from mint {} to account {}",
        params.amount,
        ctx.accounts.mint.key(),
        ctx.accounts.token_account.key()
    );

    let cpi_accounts = MintTo {
        mint: ctx.accounts.mint.to_account_info(),
        to: ctx.accounts.token_account.to_account_info(),
        authority: ctx.accounts.mint_authority.to_account_info(),
    };
    let cpi_program = ctx.accounts.token_program.to_account_info();
    let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);
    token::mint_to(cpi_ctx, params.amount)?;

    let clock = Clock::get()?;
    emit!(crate::events::TokensMinted {
        mint: ctx.accounts.mint.key(),
        authority: ctx.accounts.mint_authority.key(),
        token_account: ctx.accounts.token_account.key(),
        amount: params.amount,
        timestamp: clock.unix_timestamp,
    });

    Ok(())
}
