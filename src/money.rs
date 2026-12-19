use rust_decimal::{Decimal, RoundingStrategy};

use crate::CoreError;

/// Round a monetary value to whole Rupiah using commercial half-away-from-zero rounding.
pub fn round_idr_unit(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
}

/// Round a monetary, unit-cost, or quantity value to 4 decimal places (`NUMERIC(18,4)`).
pub fn round_scale4(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
}

/// Format a Decimal amount as Indonesian Rupiah with dot thousand separators (e.g. `Rp 35.027`).
pub fn format_idr(value: Decimal) -> String {
    let rounded = round_idr_unit(value);
    let is_neg = rounded.is_sign_negative() && !rounded.is_zero();
    let digits = rounded.abs().to_string();
    let int_part = digits.split('.').next().unwrap_or("0");
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (idx, ch) in int_part.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let formatted: String = grouped.chars().rev().collect();
    if is_neg {
        format!("-Rp {formatted}")
    } else {
        format!("Rp {formatted}")
    }
}

/// Safe division that returns `CoreError::DivisionByZero` instead of panicking.
pub fn safe_div(numerator: Decimal, denominator: Decimal, ctx: &str) -> Result<Decimal, CoreError> {
    if denominator.is_zero() {
        return Err(CoreError::DivisionByZero(ctx.to_owned()));
    }
    Ok(numerator / denominator)
}

/// Reject negative decimal values for prices, quantities, weights, or percentages.
pub fn ensure_non_negative(value: Decimal, field: &'static str) -> Result<Decimal, CoreError> {
    if value.is_sign_negative() && !value.is_zero() {
        return Err(CoreError::NegativeValueNotAllowed { field });
    }
    Ok(value)
}

/// Reject zero or negative decimal values (e.g. yield, package size).
pub fn ensure_positive(value: Decimal, field: &'static str) -> Result<Decimal, CoreError> {
    if value <= Decimal::ZERO {
        return Err(CoreError::InvalidInput(format!(
            "'{field}' must be greater than zero"
        )));
    }
    Ok(value)
}
