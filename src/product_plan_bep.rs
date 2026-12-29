//! Pure Rust 3-layer Break-Even Point (BEP) & Payback engine for Product Studio (`PRD-F-05`, Enh-13).
//!
//! Guarantees zero floating-point arithmetic (`rust_decimal`), zero I/O, and zero
//! double-counting between variable cost and monthly fixed overhead.

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::money::{ensure_non_negative, round_scale4};

/// Result status per BEP calculation layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BepLayerStatus {
    Ok,
    InvalidPrice,
    NonPositiveMargin,
    ZeroCapital,
    ZeroDailyTarget,
}

/// Inputs for 3-layer BEP calculation (all server-authoritative `Decimal` values).
#[derive(Debug, Clone)]
pub struct BepProjectionInput {
    pub selling_price_unit: Decimal,
    pub hpp_batch_high: Decimal,
    /// `(ingredients + packaging) / effective_yield_qty` — excludes ops overhead % to avoid double-counting.
    pub variable_cost_per_unit: Decimal,
    /// Full conservative HPP per unit (upper overhead bound).
    pub active_hpp_unit_high: Decimal,
    pub monthly_fixed_cost: Decimal,
    /// Share of tenant monthly fixed overhead borne by this product (`0.01..=100`).
    pub expense_share_pct: Decimal,
    pub capital_amount: Decimal,
    /// Share of CapEx / launch capital borne by this product (`0.01..=100`).
    pub capital_share_pct: Decimal,
    /// Forward mode: expected sales units per day.
    pub daily_target_units: Option<Decimal>,
    /// Goal-seek mode: target payback horizon in months.
    pub target_payback_months: Option<Decimal>,
    /// Working days per month (`1..=31`, default `30`).
    pub days_per_month: Option<u32>,
    /// Conservative mode: add monthly operational BEP units before capital payback starts.
    pub payback_after_fixed_bep: bool,
}

/// Deterministic 3-layer BEP & Payback output.
#[derive(Debug, Clone, Serialize)]
pub struct BepProjectionOutput {
    pub days_per_month_used: u32,
    pub payback_after_fixed_bep_used: bool,
    pub batch_status: BepLayerStatus,
    pub bep_batch_units: Option<u64>,
    pub batch_revenue_at_bep: Option<String>,
    pub contribution_margin_unit: String,
    pub allocated_monthly_fixed_cost: String,
    pub monthly_ops_status: BepLayerStatus,
    pub bep_monthly_units: Option<u64>,
    pub bep_monthly_daily_avg: Option<String>,
    pub net_profit_unit_high: String,
    pub effective_capital: String,
    pub payback_status: BepLayerStatus,
    pub payback_units: Option<u64>,
    pub estimated_payback_days: Option<u64>,
    pub estimated_payback_months: Option<String>,
    pub required_units_per_day: Option<u64>,
}

fn ensure_share_pct(value: Decimal, field: &'static str) -> Result<Decimal, CoreError> {
    let min_pct = Decimal::new(1, 2); // 0.01%
    let max_pct = Decimal::from(100);
    if value < min_pct || value > max_pct {
        return Err(CoreError::InvalidInput(format!(
            "'{field}' must be between 0.01 and 100"
        )));
    }
    Ok(value)
}

fn ceil_to_u64(value: Decimal) -> Result<u64, CoreError> {
    if value <= Decimal::ZERO {
        return Ok(0);
    }
    value
        .ceil()
        .to_u64()
        .ok_or_else(|| CoreError::InvalidInput("BEP result exceeds integer range".to_owned()))
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn dec_str(value: Decimal) -> String {
    round_scale4(value).normalize().to_string()
}

/// Computes Batch BEP, Monthly Operational BEP (contribution margin), and CapEx/Launch Payback.
pub fn compute_bep_projection(input: &BepProjectionInput) -> Result<BepProjectionOutput, CoreError> {
    ensure_non_negative(input.selling_price_unit, "selling_price_unit")?;
    ensure_non_negative(input.hpp_batch_high, "hpp_batch_high")?;
    ensure_non_negative(input.variable_cost_per_unit, "variable_cost_per_unit")?;
    ensure_non_negative(input.active_hpp_unit_high, "active_hpp_unit_high")?;
    ensure_non_negative(input.monthly_fixed_cost, "monthly_fixed_cost")?;
    ensure_non_negative(input.capital_amount, "capital_amount")?;
    let exp_share = ensure_share_pct(input.expense_share_pct, "expense_share_pct")?;
    let cap_share = ensure_share_pct(input.capital_share_pct, "capital_share_pct")?;
    if let Some(d) = input.daily_target_units {
        ensure_non_negative(d, "daily_target_units")?;
    }
    if let Some(m) = input.target_payback_months {
        ensure_non_negative(m, "target_payback_months")?;
    }

    let days_used = input.days_per_month.unwrap_or(30);
    if !(1..=31).contains(&days_used) {
        return Err(CoreError::InvalidInput(
            "'days_per_month' must be between 1 and 31".to_owned(),
        ));
    }
    let hundred = Decimal::from(100);
    let days_in_month = Decimal::from(days_used);
    let contribution = round_scale4(input.selling_price_unit - input.variable_cost_per_unit);
    let allocated_fixed = round_scale4(input.monthly_fixed_cost * (exp_share / hundred));
    let net_profit_high = round_scale4(input.selling_price_unit - input.active_hpp_unit_high);
    let eff_capital = round_scale4(input.capital_amount * (cap_share / hundred));

    if input.selling_price_unit <= Decimal::ZERO {
        return Ok(BepProjectionOutput {
            days_per_month_used: days_used,
            payback_after_fixed_bep_used: input.payback_after_fixed_bep,
            batch_status: BepLayerStatus::InvalidPrice,
            bep_batch_units: None,
            batch_revenue_at_bep: None,
            contribution_margin_unit: dec_str(contribution),
            allocated_monthly_fixed_cost: dec_str(allocated_fixed),
            monthly_ops_status: BepLayerStatus::InvalidPrice,
            bep_monthly_units: None,
            bep_monthly_daily_avg: None,
            net_profit_unit_high: dec_str(net_profit_high),
            effective_capital: dec_str(eff_capital),
            payback_status: BepLayerStatus::InvalidPrice,
            payback_units: None,
            estimated_payback_days: None,
            estimated_payback_months: None,
            required_units_per_day: None,
        });
    }

    // Layer 1: Batch BEP
    let bep_batch_units = ceil_to_u64(input.hpp_batch_high / input.selling_price_unit)?;
    let batch_revenue = round_scale4(Decimal::from(bep_batch_units) * input.selling_price_unit);

    // Layer 2: Monthly Operational BEP (contribution margin avoids double-counting ops %)
    let (monthly_ops_status, bep_monthly_units, bep_monthly_daily_avg) =
        if allocated_fixed.is_zero() {
            (BepLayerStatus::Ok, Some(0), Some("0".to_owned()))
        } else if contribution <= Decimal::ZERO {
            (BepLayerStatus::NonPositiveMargin, None, None)
        } else {
            let units = ceil_to_u64(allocated_fixed / contribution)?;
            let avg_day = round2(Decimal::from(units) / days_in_month)
                .normalize()
                .to_string();
            (BepLayerStatus::Ok, Some(units), Some(avg_day))
        };

    // Layer 3: CapEx / Launch Capital Payback
    let ops_buffer_units = if input.payback_after_fixed_bep {
        bep_monthly_units.unwrap_or(0)
    } else {
        0
    };
    let (payback_status, payback_units, est_days, est_months, req_per_day) =
        if eff_capital.is_zero() {
            (BepLayerStatus::ZeroCapital, None, None, None, None)
        } else if net_profit_high <= Decimal::ZERO {
            (BepLayerStatus::NonPositiveMargin, None, None, None, None)
        } else {
            let base_units = ceil_to_u64(eff_capital / net_profit_high)?;
            let units = base_units.saturating_add(ops_buffer_units);
            let units_dec = Decimal::from(units);
            let req_day = match input.target_payback_months {
                Some(m) if m > Decimal::ZERO => Some(ceil_to_u64(units_dec / (m * days_in_month))?),
                _ => None,
            };
            match input.daily_target_units {
                Some(d) if d > Decimal::ZERO => {
                    let days = ceil_to_u64(units_dec / d)?;
                    let months = round2(Decimal::from(days) / days_in_month)
                        .normalize()
                        .to_string();
                    (BepLayerStatus::Ok, Some(units), Some(days), Some(months), req_day)
                }
                Some(_) => (BepLayerStatus::ZeroDailyTarget, Some(units), None, None, req_day),
                None => (BepLayerStatus::Ok, Some(units), None, None, req_day),
            }
        };

    Ok(BepProjectionOutput {
        days_per_month_used: days_used,
        payback_after_fixed_bep_used: input.payback_after_fixed_bep,
        batch_status: BepLayerStatus::Ok,
        bep_batch_units: Some(bep_batch_units),
        batch_revenue_at_bep: Some(dec_str(batch_revenue)),
        contribution_margin_unit: dec_str(contribution),
        allocated_monthly_fixed_cost: dec_str(allocated_fixed),
        monthly_ops_status,
        bep_monthly_units,
        bep_monthly_daily_avg,
        net_profit_unit_high: dec_str(net_profit_high),
        effective_capital: dec_str(eff_capital),
        payback_status,
        payback_units,
        estimated_payback_days: est_days,
        estimated_payback_months: est_months,
        required_units_per_day: req_per_day,
    })
}
