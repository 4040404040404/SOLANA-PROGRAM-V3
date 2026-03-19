use anchor_lang::prelude::*;
use crate::{
    constants::*,
    errors::ProtocolError,
    events::ProtocolPauseChanged,
    state::ProtocolConfig,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct UpdateProtocolConfigParams {
    pub collateral_ratio_bps: u16,
    pub liquidation_threshold_bps: u16,
    pub liquidation_bonus_bps: u16,
    pub protocol_fee_bps: u16,
    pub max_leverage_bps: u16,
    pub fee_recipient: Pubkey,
}

#[derive(Accounts)]
pub struct UpdateProtocolConfig<'info> {
    #[account(
        mut,
        seeds = [SEED_PROTOCOL_CONFIG],
        bump = protocol_config.bump,
        has_one = admin @ ProtocolError::Unauthorized,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    pub admin: Signer<'info>,
}

pub fn update_config_handler(
    ctx: Context<UpdateProtocolConfig>,
    params: UpdateProtocolConfigParams,
) -> Result<()> {
    require!(
        params.collateral_ratio_bps > params.liquidation_threshold_bps,
        ProtocolError::InvalidCollateralRatio
    );
    require!(
        params.liquidation_threshold_bps > BPS_DENOMINATOR as u16,
        ProtocolError::InvalidLiquidationThreshold
    );
    require!(
        params.protocol_fee_bps <= 500,
        ProtocolError::InvalidFeeConfig
    );

    let config = &mut ctx.accounts.protocol_config;
    config.collateral_ratio_bps      = params.collateral_ratio_bps;
    config.liquidation_threshold_bps  = params.liquidation_threshold_bps;
    config.liquidation_bonus_bps      = params.liquidation_bonus_bps;
    config.protocol_fee_bps           = params.protocol_fee_bps;
    config.max_leverage_bps           = params.max_leverage_bps;
    config.fee_recipient              = params.fee_recipient;

    msg!("Protocol config updated");
    Ok(())
}

#[derive(Accounts)]
pub struct SetPaused<'info> {
    #[account(
        mut,
        seeds = [SEED_PROTOCOL_CONFIG],
        bump = protocol_config.bump,
        has_one = admin @ ProtocolError::Unauthorized,
    )]
    pub protocol_config: Account<'info, ProtocolConfig>,

    pub admin: Signer<'info>,
}

pub fn set_paused_handler(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
    ctx.accounts.protocol_config.paused = paused;

    emit!(ProtocolPauseChanged {
        admin: ctx.accounts.admin.key(),
        paused,
        timestamp: Clock::get()?.unix_timestamp,
    });

    msg!("Protocol paused={}", paused);
    Ok(())
}
