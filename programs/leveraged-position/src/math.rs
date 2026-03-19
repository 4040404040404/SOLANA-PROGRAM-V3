use anchor_lang::prelude::*;
use pyth_solana_receiver_sdk::price_update::Price;
use crate::{constants::*, errors::ProtocolError};

/// Convert a Pyth Price to a u64 value scaled to `target_decimals` decimal places.
/// Example: price.price=15_000_000_000, price.exponent=-8, target_decimals=6
///   → 15_000_000_000 * 10^(6 + (-8)) = 15_000_000_000 / 100 = 150_000_000
///   = $150.000000 in 6-decimal USDC terms
pub fn price_to_scaled_u64(price: &Price, target_decimals: u32) -> Result<u64> {
    require!(price.price > 0, ProtocolError::InvalidOraclePrice);

    let raw = price.price as u128;
    let net_exp: i32 = price.exponent + target_decimals as i32;

    let scaled = if net_exp >= 0 {
        raw.checked_mul(
            10u128
                .checked_pow(net_exp as u32)
                .ok_or(error!(ProtocolError::MathOverflow))?,
        )
        .ok_or(error!(ProtocolError::MathOverflow))?
    } else {
        let divisor = 10u128
            .checked_pow((-net_exp) as u32)
            .ok_or(error!(ProtocolError::PriceScaleError))?;
        raw.checked_div(divisor)
            .ok_or(error!(ProtocolError::DivisionByZero))?
    };

    u64::try_from(scaled).map_err(|_| error!(ProtocolError::MathOverflow))
}

/// Validate that the price's confidence interval is not too wide.
/// Rejects prices where conf/|price| > MAX_CONFIDENCE_RATIO_BPS (default 1%).
pub fn validate_confidence(price: &Price) -> Result<()> {
    require!(price.price > 0, ProtocolError::InvalidOraclePrice);

    // conf_bps = (conf * 10_000) / |price|
    let conf_bps = (price.conf as u128)
        .checked_mul(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(price.price.unsigned_abs() as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    require!(
        conf_bps <= MAX_CONFIDENCE_RATIO_BPS as u128,
        ProtocolError::PriceConfidenceTooWide
    );
    Ok(())
}

/// Calculate health factor as a u64 in bps.
/// health_factor = (collateral_value_scaled * 10_000) / (borrow_amount * liquidation_threshold / 10_000)
/// A health_factor < 10_000 means the position is undercollateralized and can be liquidated.
pub fn calculate_health_factor(
    collateral_amount: u64,
    current_price: &Price,
    borrow_amount: u64,
    liquidation_threshold_bps: u16,
    collateral_decimals: u32,
) -> Result<u64> {
    if borrow_amount == 0 {
        return Ok(u64::MAX);
    }

    let collateral_value = price_to_scaled_u64(current_price, collateral_decimals)?;

    // Scale by amount: collateral_usd = collateral_amount * price_per_unit
    // Both in the same decimal basis
    let total_collateral_value = (collateral_amount as u128)
        .checked_mul(collateral_value as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        // Normalize: divide by 10^collateral_decimals to get USD value in 6-decimal precision
        .checked_div(
            10u128
                .checked_pow(collateral_decimals)
                .ok_or(error!(ProtocolError::MathOverflow))?,
        )
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    // Required = borrow_amount * liquidation_threshold / 10_000
    let required_value = (borrow_amount as u128)
        .checked_mul(liquidation_threshold_bps as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    if required_value == 0 {
        return Ok(u64::MAX);
    }

    // health_factor_bps = (collateral * 10_000) / required
    let health_bps = total_collateral_value
        .checked_mul(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(required_value)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    Ok(health_bps.min(u64::MAX as u128) as u64)
}

/// Calculate borrow amount from collateral and leverage.
/// borrow = collateral * (leverage_bps - 10_000) / 10_000
/// Example: collateral=1000, leverage_bps=20_000 (2x) → borrow=1000
pub fn calculate_borrow_amount(collateral: u64, leverage_bps: u16) -> Result<u64> {
    require!(leverage_bps >= 10_000, ProtocolError::LeverageTooLow);

    let borrow = (collateral as u128)
        .checked_mul((leverage_bps - 10_000) as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    u64::try_from(borrow).map_err(|_| error!(ProtocolError::MathOverflow))
}

/// Calculate protocol fee amount.
/// fee = amount * fee_bps / 10_000
pub fn calculate_fee(amount: u64, fee_bps: u16) -> Result<u64> {
    let fee = (amount as u128)
        .checked_mul(fee_bps as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    Ok(fee as u64)
}

/// Calculate the harvestable surplus from a position.
///
/// Logic:
///   collateral_value  = target_token_amount * current_price (scaled)
///   surplus           = collateral_value - borrow_amount
///   trigger_threshold = borrow_amount * surplus_threshold_bps / 10_000
///   safety_reserve    = borrow_amount * safety_buffer_bps   / 10_000
///   extractable       = surplus - safety_reserve   (only if surplus > trigger_threshold)
///
/// Returns Ok(extractable_amount) or Ok(0) if threshold not met.
/// Returns Err if safety buffer would be breached.
pub fn calculate_harvestable_surplus(
    target_token_amount: u64,
    current_price: &Price,
    target_decimals: u32,
    borrow_amount: u64,
    surplus_threshold_bps: u16,
    safety_buffer_bps: u16,
) -> Result<u64> {
    if borrow_amount == 0 || surplus_threshold_bps == 0 {
        return Ok(0);
    }

    // collateral_value in same units as borrow_amount (collateral token atomic units)
    let price_scaled = price_to_scaled_u64(current_price, target_decimals)?;

    let collateral_value = (target_token_amount as u128)
        .checked_mul(price_scaled as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(10u128.pow(target_decimals))
        .ok_or(error!(ProtocolError::DivisionByZero))? as u64;

    // No surplus at all
    if collateral_value <= borrow_amount {
        return Ok(0);
    }

    let surplus = collateral_value - borrow_amount;

    // Trigger threshold: surplus must be > borrow * threshold_bps / 10_000
    let trigger_threshold = (borrow_amount as u128)
        .checked_mul(surplus_threshold_bps as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))? as u64;

    if surplus <= trigger_threshold {
        return Ok(0); // below threshold — nothing to harvest yet
    }

    // Safety reserve: always keep borrow * safety_buffer_bps / 10_000 as surplus
    let safety_reserve = (borrow_amount as u128)
        .checked_mul(safety_buffer_bps as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))? as u64;

    // Extractable = surplus above the safety reserve
    if surplus <= safety_reserve {
        return Ok(0); // would breach safety buffer
    }

    let extractable = surplus - safety_reserve;

    // Final sanity: after extraction, collateral_value must still cover borrow + safety_reserve
    let remaining_collateral = collateral_value
        .checked_sub(extractable)
        .ok_or(error!(ProtocolError::SafetyBufferBreached))?;

    require!(
        remaining_collateral >= borrow_amount + safety_reserve,
        ProtocolError::SafetyBufferBreached
    );

    Ok(extractable)
}
/// required = borrow * collateral_ratio_bps / 10_000
pub fn minimum_collateral_for_borrow(borrow: u64, ratio_bps: u16) -> Result<u64> {
    let required = (borrow as u128)
        .checked_mul(ratio_bps as u128)
        .ok_or(error!(ProtocolError::MathOverflow))?
        .checked_div(BPS_DENOMINATOR as u128)
        .ok_or(error!(ProtocolError::DivisionByZero))?;

    u64::try_from(required).map_err(|_| error!(ProtocolError::MathOverflow))
}
