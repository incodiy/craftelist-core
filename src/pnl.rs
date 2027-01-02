//! Pure Profit & Loss calculation engine (`PRD-F-13`, `Enh-31`).
//!
//! Guarantees zero floating-point arithmetic, zero I/O, and deterministic
//! scale-4 rounding via `rust_decimal` (`ADR-002`, `ADR-016`).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::round_scale4;

/// Inputs aggregated from DB tables for a single P&L period.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PnlAmountsInput {
    /// `SUM(subtotal_amount - discount_amount + service_charge_amount)` on `COMPLETED`/`REFUNDED` orders.
    pub gross_revenue_completed: Decimal,
    /// `SUM(order_payments.amount)` where `payment_kind = 'REFUND'`.
    pub refund_contra_revenue: Decimal,
    /// `SUM(orders.total_direct_cogs_snapshot)` on `COMPLETED`/`REFUNDED` orders.
    pub direct_cogs_actual: Decimal,
    /// Net `BISNIS` + `OPERATIONAL_EXPENSE` cash ledger entries (`OUT - IN`).
    pub business_operational_expense: Decimal,
    /// Net `BISNIS` + `PAYROLL_EXPENSE` cash ledger entries (`OUT - IN`).
    pub payroll_expense: Decimal,
    /// `production_batches.waste_spoilage_expense` + eligible `lot_write_offs.value_written_off`.
    pub waste_spoilage_expense: Decimal,
    /// `SUM(asset_depreciation_runs.amount)` for periods intersecting `[date_from, date_to]`.
    pub depreciation_expense: Decimal,
    /// Net `gateway_settlements` (`total_mdr_fee + total_ppn_fee`, including negative reversals).
    pub gateway_fee_expense: Decimal,
    /// `SUM(order_payments.amount)` where `payment_kind = 'DP_FORFEIT'`.
    pub dp_forfeit_other_income: Decimal,
    /// Net `PRIBADI` cash ledger entries (`OUT - IN`), isolated from business profit (`ADR-016`).
    pub personal_cash_out: Decimal,
}

/// Server-authoritative computed P&L subtotals and bottom-line profit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PnlComputedTotals {
    pub gross_revenue_completed: Decimal,
    pub refund_contra_revenue: Decimal,
    pub net_revenue: Decimal,
    pub direct_cogs_actual: Decimal,
    pub gross_profit: Decimal,
    pub business_operational_expense: Decimal,
    pub payroll_expense: Decimal,
    pub waste_spoilage_expense: Decimal,
    pub depreciation_expense: Decimal,
    pub gateway_fee_expense: Decimal,
    pub total_operating_expenses: Decimal,
    pub dp_forfeit_other_income: Decimal,
    pub net_business_profit: Decimal,
    pub personal_cash_out: Decimal,
}

/// Computes double-count-free Dual-Costing P&L totals rounded to scale 4.
pub fn compute_pnl_totals(input: &PnlAmountsInput) -> PnlComputedTotals {
    let gross_revenue_completed = round_scale4(input.gross_revenue_completed);
    let refund_contra_revenue = round_scale4(input.refund_contra_revenue);
    let net_revenue = round_scale4(gross_revenue_completed - refund_contra_revenue);
    let direct_cogs_actual = round_scale4(input.direct_cogs_actual);
    let gross_profit = round_scale4(net_revenue - direct_cogs_actual);
    let business_operational_expense = round_scale4(input.business_operational_expense);
    let payroll_expense = round_scale4(input.payroll_expense);
    let waste_spoilage_expense = round_scale4(input.waste_spoilage_expense);
    let depreciation_expense = round_scale4(input.depreciation_expense);
    let gateway_fee_expense = round_scale4(input.gateway_fee_expense);
    let total_operating_expenses = round_scale4(
        business_operational_expense
            + payroll_expense
            + waste_spoilage_expense
            + depreciation_expense
            + gateway_fee_expense,
    );
    let dp_forfeit_other_income = round_scale4(input.dp_forfeit_other_income);
    let net_business_profit =
        round_scale4(gross_profit - total_operating_expenses + dp_forfeit_other_income);
    let personal_cash_out = round_scale4(input.personal_cash_out);

    PnlComputedTotals {
        gross_revenue_completed,
        refund_contra_revenue,
        net_revenue,
        direct_cogs_actual,
        gross_profit,
        business_operational_expense,
        payroll_expense,
        waste_spoilage_expense,
        depreciation_expense,
        gateway_fee_expense,
        total_operating_expenses,
        dp_forfeit_other_income,
        net_business_profit,
        personal_cash_out,
    }
}

/// Computes `numerator / denominator * 100` rounded to scale 4, returning `None` when denominator is zero.
pub fn compute_margin_pct(numerator: Decimal, denominator: Decimal) -> Option<Decimal> {
    if denominator.is_zero() {
        return None;
    }
    Some(round_scale4((numerator * Decimal::from(100)) / denominator))
}

/// Delta comparison between current and previous periods (`abs_delta`, `pct_delta`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PnlPeriodDelta {
    pub abs_delta: Decimal,
    pub pct_delta: Option<Decimal>,
}

/// Computes `current - previous` and percentage change against `|previous|`.
/// Returns `pct_delta = None` when `previous == 0` so UI never invents fake percentages.
pub fn compute_period_delta(current: Decimal, previous: Decimal) -> PnlPeriodDelta {
    let cur = round_scale4(current);
    let prev = round_scale4(previous);
    let abs_delta = round_scale4(cur - prev);
    let pct_delta = if prev.is_zero() {
        None
    } else {
        Some(round_scale4((abs_delta * Decimal::from(100)) / prev.abs()))
    };
    PnlPeriodDelta {
        abs_delta,
        pct_delta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).expect("valid decimal literal")
    }

    #[test]
    fn computes_oven_ibu_golden_vector_without_personal_leak() {
        let out = compute_pnl_totals(&PnlAmountsInput {
            gross_revenue_completed: d("1206000"),
            refund_contra_revenue: d("55000"),
            direct_cogs_actual: d("522289"),
            business_operational_expense: d("777000"),
            payroll_expense: d("0"),
            waste_spoilage_expense: d("48400"),
            depreciation_expense: d("286100"),
            gateway_fee_expense: d("3885"),
            dp_forfeit_other_income: d("50000"),
            personal_cash_out: d("524200"),
        });

        assert_eq!(out.net_revenue, d("1151000"));
        assert_eq!(out.gross_profit, d("628711"));
        assert_eq!(out.total_operating_expenses, d("1115385"));
        assert_eq!(out.net_business_profit, d("-436674"));
        // Personal cash out is preserved separately and never deducts business profit.
        assert_eq!(out.personal_cash_out, d("524200"));
    }

    #[test]
    fn handles_zero_revenue_and_negative_prior_period_delta() {
        let out = compute_pnl_totals(&PnlAmountsInput {
            refund_contra_revenue: d("20000"),
            ..Default::default()
        });
        assert_eq!(out.net_revenue, d("-20000"));
        assert_eq!(compute_margin_pct(out.gross_profit, Decimal::ZERO), None);

        let delta_zero = compute_period_delta(d("100000"), Decimal::ZERO);
        assert_eq!(delta_zero.abs_delta, d("100000"));
        assert_eq!(delta_zero.pct_delta, None);

        let delta_recovery = compute_period_delta(d("50000"), d("-100000"));
        assert_eq!(delta_recovery.abs_delta, d("150000"));
        assert_eq!(delta_recovery.pct_delta, Some(d("150")));
    }

    #[test]
    fn supports_negative_reversal_gateway_fee_and_opex() {
        let out = compute_pnl_totals(&PnlAmountsInput {
            gross_revenue_completed: d("500000"),
            direct_cogs_actual: d("200000"),
            gateway_fee_expense: d("-3885"),
            business_operational_expense: d("-10000"),
            ..Default::default()
        });
        assert_eq!(out.total_operating_expenses, d("-13885"));
        assert_eq!(out.net_business_profit, d("313885"));
        assert_eq!(compute_margin_pct(out.gross_profit, out.net_revenue), Some(d("60")));
    }
}
