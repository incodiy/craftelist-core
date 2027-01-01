//! Pure Rust CapEx lifecycle, proportional ROI, and straight-line depreciation engine (`PRD-F-18`, `PRD-F-28`).
//! Zero floating-point arithmetic, zero database/network I/O, and zero system-clock reads.

use chrono::{Datelike, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;
use crate::money::round_scale4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CapexStatus {
    Active,
    UnderMaintenance,
    Disposed,
}

impl CapexStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "ACTIVE",
            Self::UnderMaintenance => "UNDER_MAINTENANCE",
            Self::Disposed => "DISPOSED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "ACTIVE" => Ok(Self::Active),
            "UNDER_MAINTENANCE" => Ok(Self::UnderMaintenance),
            "DISPOSED" => Ok(Self::Disposed),
            other => Err(CoreError::InvalidInput(format!("Status aset CapEx '{other}' tidak valid"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DepreciationStatus {
    Depreciable,
    NotStarted,
    FullyDepreciated,
    NonDepreciable,
    Disposed,
}

impl DepreciationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Depreciable => "DEPRECIABLE",
            Self::NotStarted => "NOT_STARTED",
            Self::FullyDepreciated => "FULLY_DEPRECIATED",
            Self::NonDepreciable => "NON_DEPRECIABLE",
            Self::Disposed => "DISPOSED",
        }
    }
}

/// Validates CapEx FSM transitions. `DISPOSED` is terminal.
pub fn validate_capex_transition(current: CapexStatus, next: CapexStatus) -> Result<(), CoreError> {
    let err = || CoreError::InvalidStateTransition {
        entity: "capex_asset",
        from: current.as_str().to_owned(),
        to: next.as_str().to_owned(),
    };
    if current == next {
        return Err(err());
    }
    match (current, next) {
        (CapexStatus::Active, CapexStatus::UnderMaintenance)
        | (CapexStatus::UnderMaintenance, CapexStatus::Active)
        | (CapexStatus::Active, CapexStatus::Disposed)
        | (CapexStatus::UnderMaintenance, CapexStatus::Disposed) => Ok(()),
        _ => Err(err()),
    }
}

/// Validates core financial constraints before inserting or updating a CapEx asset.
pub fn validate_capex_financials(
    acquisition_cost: Decimal,
    salvage_value: Decimal,
    useful_life_months: Option<i32>,
    target_payback_months: Option<i32>,
) -> Result<(), CoreError> {
    if acquisition_cost <= Decimal::ZERO {
        return Err(CoreError::InvalidInput("Nilai akuisisi CapEx wajib lebih besar dari 0".to_owned()));
    }
    if salvage_value < Decimal::ZERO {
        return Err(CoreError::InvalidInput("Nilai residu (salvage) tidak boleh negatif".to_owned()));
    }
    if salvage_value > acquisition_cost {
        return Err(CoreError::InvalidInput(
            "Nilai residu (salvage) tidak boleh melebihi nilai akuisisi".to_owned(),
        ));
    }
    if let Some(life) = useful_life_months {
        if !(1..=600).contains(&life) {
            return Err(CoreError::InvalidInput("Masa manfaat wajib antara 1 hingga 600 bulan".to_owned()));
        }
    }
    if let Some(target) = target_payback_months {
        if !(1..=600).contains(&target) {
            return Err(CoreError::InvalidInput("Target balik modal wajib antara 1 hingga 600 bulan".to_owned()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct DepreciationPeriodInput {
    pub status: CapexStatus,
    pub acquisition_cost: Decimal,
    pub salvage_value: Decimal,
    pub useful_life_months: Option<i32>,
    pub depreciation_start_date: NaiveDate,
    pub already_depreciated: Decimal,
    pub months_already_run: i64,
    pub period_year: i32,
    pub period_month: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepreciationPeriodResult {
    pub status: DepreciationStatus,
    pub amount: Decimal,
    pub net_book_value_after: Decimal,
    pub is_final_adjustment: bool,
    pub reason: Option<String>,
}

fn ym_index(year: i32, month: u32) -> i32 {
    year * 12 + (month as i32 - 1)
}

fn round_idr(val: Decimal) -> Decimal {
    val.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
}

fn skip_result(status: DepreciationStatus, nbv: Decimal, reason: String) -> DepreciationPeriodResult {
    DepreciationPeriodResult {
        status,
        amount: Decimal::ZERO,
        net_book_value_after: round_scale4(nbv),
        is_final_adjustment: false,
        reason: Some(reason),
    }
}

/// Evaluates straight-line depreciation for a single accounting month with start-date guard,
/// useful-life cap, cumulative cap (`cost - salvage`), and final-month catch-up.
pub fn compute_straight_line_period_depreciation(
    input: &DepreciationPeriodInput,
) -> Result<DepreciationPeriodResult, CoreError> {
    if !(1..=12).contains(&input.period_month) {
        return Err(CoreError::InvalidInput("Bulan periode wajib 1–12".to_owned()));
    }
    let cost = round_scale4(input.acquisition_cost);
    let salvage = round_scale4(input.salvage_value);
    let already = round_scale4(input.already_depreciated.max(Decimal::ZERO));
    let current_nbv = (cost - already).max(salvage.min(cost));

    if input.status == CapexStatus::Disposed {
        return Ok(skip_result(DepreciationStatus::Disposed, current_nbv, "Aset sudah dilepas (DISPOSED)".to_owned()));
    }
    let Some(life) = input.useful_life_months else {
        return Ok(skip_result(DepreciationStatus::NonDepreciable, current_nbv, "Masa manfaat belum diisi".to_owned()));
    };
    if life <= 0 || salvage >= cost {
        return Ok(skip_result(
            DepreciationStatus::NonDepreciable,
            current_nbv,
            "Nilai residu >= nilai akuisisi (dasar susut Rp 0)".to_owned(),
        ));
    }
    let start_ym = ym_index(input.depreciation_start_date.year(), input.depreciation_start_date.month());
    if ym_index(input.period_year, input.period_month) < start_ym {
        return Ok(skip_result(
            DepreciationStatus::NotStarted,
            current_nbv,
            format!(
                "Belum mulai disusutkan (mulai {:04}-{:02})",
                input.depreciation_start_date.year(),
                input.depreciation_start_date.month()
            ),
        ));
    }

    let depreciable_base = round_scale4(cost - salvage);
    let remaining = round_scale4((depreciable_base - already).max(Decimal::ZERO));
    if remaining <= Decimal::ZERO || input.months_already_run >= life as i64 {
        return Ok(skip_result(
            DepreciationStatus::FullyDepreciated,
            salvage,
            format!("Sudah habis disusutkan ({}/{} bln)", input.months_already_run, life),
        ));
    }

    let is_final = input.months_already_run + 1 >= life as i64;
    let raw_monthly = round_idr(depreciable_base / Decimal::from(life));
    let amount = if is_final || raw_monthly >= remaining { remaining } else { raw_monthly };
    let final_amt = round_scale4(amount.max(Decimal::ZERO));
    Ok(DepreciationPeriodResult {
        status: DepreciationStatus::Depreciable,
        amount: final_amt,
        net_book_value_after: round_scale4((cost - already - final_amt).max(salvage)),
        is_final_adjustment: is_final || raw_monthly != amount,
        reason: None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepreciationScheduleRow {
    pub month_index: i32,
    pub period_year: i32,
    pub period_month: u32,
    pub amount: Decimal,
    pub accumulated: Decimal,
    pub net_book_value: Decimal,
    pub is_final_adjustment: bool,
}

/// Generates a deterministic full straight-line schedule whose sum equals `cost - salvage`.
pub fn generate_depreciation_schedule(
    acquisition_cost: Decimal,
    salvage_value: Decimal,
    useful_life_months: Option<i32>,
    depreciation_start_date: NaiveDate,
) -> Result<Vec<DepreciationScheduleRow>, CoreError> {
    let Some(life) = useful_life_months else {
        return Ok(Vec::new());
    };
    if life <= 0 || salvage_value >= acquisition_cost || acquisition_cost <= Decimal::ZERO {
        return Ok(Vec::new());
    }
    let clamped_life = life.min(600);
    let mut rows = Vec::with_capacity(clamped_life as usize);
    let mut accumulated = Decimal::ZERO;
    let start_idx = ym_index(depreciation_start_date.year(), depreciation_start_date.month());
    for m in 0..clamped_life {
        let cur = start_idx + m;
        let year = cur.div_euclid(12);
        let month = (cur.rem_euclid(12) + 1) as u32;
        let res = compute_straight_line_period_depreciation(&DepreciationPeriodInput {
            status: CapexStatus::Active,
            acquisition_cost,
            salvage_value,
            useful_life_months: Some(clamped_life),
            depreciation_start_date,
            already_depreciated: accumulated,
            months_already_run: m as i64,
            period_year: year,
            period_month: month,
        })?;
        accumulated = round_scale4(accumulated + res.amount);
        rows.push(DepreciationScheduleRow {
            month_index: m + 1,
            period_year: year,
            period_month: month,
            amount: res.amount,
            accumulated,
            net_book_value: res.net_book_value_after,
            is_final_adjustment: res.is_final_adjustment,
        });
    }
    Ok(rows)
}

#[derive(Debug, Clone)]
pub struct AssetRoiAllocation {
    pub asset_id: Uuid,
    pub cost_weight_pct: Decimal,
    pub allocated_net_profit: Decimal,
    pub remaining_to_payback: Decimal,
    pub payback_progress_pct: Decimal,
    pub estimated_months_to_payback: Option<Decimal>,
    pub is_paid_back: bool,
}

#[derive(Debug, Clone)]
pub struct PortfolioRoiResult {
    pub total_active_cost: Decimal,
    pub portfolio_net_profit: Decimal,
    pub remaining_to_payback: Decimal,
    pub payback_progress_pct: Decimal,
    pub is_paid_back: bool,
    pub allocations: Vec<AssetRoiAllocation>,
}

/// Allocates business/outlet net profit proportionally across active assets by acquisition cost
/// (zero double-counting: `SUM(allocated_net_profit) == portfolio_net_profit`).
pub fn compute_portfolio_and_allocated_roi(
    portfolio_net_profit: Decimal,
    assets: &[(Uuid, Decimal, i64)],
) -> PortfolioRoiResult {
    let total_cost = round_scale4(assets.iter().map(|(_, c, _)| (*c).max(Decimal::ZERO)).sum());
    let profit = round_scale4(portfolio_net_profit);
    let pos_total = profit.max(Decimal::ZERO);
    let p_remaining = round_scale4((total_cost - pos_total).max(Decimal::ZERO));
    let p_paid = total_cost > Decimal::ZERO && pos_total >= total_cost;
    let p_pct = if total_cost > Decimal::ZERO {
        ((pos_total * Decimal::from(100)) / total_cost).min(Decimal::from(100)).round_dp(2)
    } else {
        Decimal::ZERO
    };
    if total_cost <= Decimal::ZERO || assets.is_empty() {
        return PortfolioRoiResult {
            total_active_cost: total_cost,
            portfolio_net_profit: profit,
            remaining_to_payback: p_remaining,
            payback_progress_pct: p_pct,
            is_paid_back: p_paid,
            allocations: Vec::new(),
        };
    }
    let largest_idx = assets.iter().enumerate().max_by(|a, b| a.1 .1.cmp(&b.1 .1)).map(|(i, _)| i).unwrap_or(0);
    let mut raw_allocs: Vec<Decimal> = assets
        .iter()
        .map(|(_, c, _)| round_scale4((profit * (*c).max(Decimal::ZERO)) / total_cost))
        .collect();
    let allocated_sum: Decimal = raw_allocs.iter().copied().sum();
    raw_allocs[largest_idx] = round_scale4(raw_allocs[largest_idx] + (profit - allocated_sum));

    let allocations = assets
        .iter()
        .enumerate()
        .map(|(idx, (id, cost, elapsed_days))| {
            let clean_cost = round_scale4((*cost).max(Decimal::ZERO));
            let weight = ((clean_cost * Decimal::from(100)) / total_cost).round_dp(2);
            let alloc_profit = raw_allocs[idx];
            let pos = alloc_profit.max(Decimal::ZERO);
            let rem = round_scale4((clean_cost - pos).max(Decimal::ZERO));
            let paid = clean_cost > Decimal::ZERO && pos >= clean_cost;
            let pct = if clean_cost > Decimal::ZERO {
                ((pos * Decimal::from(100)) / clean_cost).min(Decimal::from(100)).round_dp(2)
            } else {
                Decimal::ZERO
            };
            let est_months = if paid {
                Some(Decimal::ZERO.round_dp(2))
            } else if pos > Decimal::ZERO && *elapsed_days > 0 {
                let elapsed_mo = (Decimal::from(*elapsed_days) / Decimal::from(30)).max(Decimal::new(1, 2));
                let monthly_rate = pos / elapsed_mo;
                (monthly_rate > Decimal::ZERO).then(|| (rem / monthly_rate).round_dp(2))
            } else {
                None
            };
            AssetRoiAllocation {
                asset_id: *id,
                cost_weight_pct: weight,
                allocated_net_profit: alloc_profit,
                remaining_to_payback: rem,
                payback_progress_pct: pct,
                estimated_months_to_payback: est_months,
                is_paid_back: paid,
            }
        })
        .collect();

    PortfolioRoiResult {
        total_active_cost: total_cost,
        portfolio_net_profit: profit,
        remaining_to_payback: p_remaining,
        payback_progress_pct: p_pct,
        is_paid_back: p_paid,
        allocations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
    }

    #[test]
    fn validates_financial_constraints_and_fsm() {
        assert!(validate_capex_financials(Decimal::from(1000), Decimal::from(1000), Some(12), Some(6)).is_ok());
        assert!(validate_capex_financials(Decimal::from(5000), Decimal::from(500000), Some(36), Some(12)).is_err());
        assert!(validate_capex_financials(Decimal::ZERO, Decimal::ZERO, Some(12), None).is_err());
        assert!(validate_capex_transition(CapexStatus::Active, CapexStatus::UnderMaintenance).is_ok());
        assert!(validate_capex_transition(CapexStatus::Active, CapexStatus::Disposed).is_ok());
        assert!(validate_capex_transition(CapexStatus::Disposed, CapexStatus::Active).is_err());
    }

    #[test]
    fn schedule_catches_up_residual_and_stops_after_useful_life() {
        let rows = generate_depreciation_schedule(Decimal::from(100_000), Decimal::ZERO, Some(3), d(2026, 1, 15)).expect("schedule");
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].amount, rows[1].amount, rows[2].amount), (Decimal::from(33_333), Decimal::from(33_333), Decimal::from(33_334)));
        assert!(rows[2].is_final_adjustment);
        assert_eq!(rows[2].net_book_value, Decimal::ZERO);

        let before = compute_straight_line_period_depreciation(&DepreciationPeriodInput {
            status: CapexStatus::Active, acquisition_cost: Decimal::from(100_000), salvage_value: Decimal::ZERO,
            useful_life_months: Some(3), depreciation_start_date: d(2026, 1, 15),
            already_depreciated: Decimal::ZERO, months_already_run: 0, period_year: 2025, period_month: 12,
        }).expect("before");
        assert_eq!(before.status, DepreciationStatus::NotStarted);
        assert_eq!(before.amount, Decimal::ZERO);

        let after = compute_straight_line_period_depreciation(&DepreciationPeriodInput {
            status: CapexStatus::Active, acquisition_cost: Decimal::from(100_000), salvage_value: Decimal::ZERO,
            useful_life_months: Some(3), depreciation_start_date: d(2026, 1, 15),
            already_depreciated: Decimal::from(100_000), months_already_run: 3, period_year: 2026, period_month: 4,
        }).expect("after");
        assert_eq!(after.status, DepreciationStatus::FullyDepreciated);
        assert_eq!(after.amount, Decimal::ZERO);
    }

    #[test]
    fn allocates_portfolio_profit_without_double_counting() {
        let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let res = compute_portfolio_and_allocated_roi(
            Decimal::from(1_000_000),
            &[(a, Decimal::from(100_000), 60), (b, Decimal::from(100_000), 60), (c, Decimal::from(100_000), 60)],
        );
        assert_eq!(res.allocations.iter().map(|x| x.allocated_net_profit).sum::<Decimal>(), Decimal::from(1_000_000));
        assert!(res.is_paid_back);
        let loss = compute_portfolio_and_allocated_roi(
            Decimal::from(-593_689),
            &[(a, Decimal::from(10_000), 100), (b, Decimal::from(5_000), 100)],
        );
        assert_eq!(loss.payback_progress_pct, Decimal::ZERO);
        assert_eq!(loss.remaining_to_payback, Decimal::from(15_000));
        assert_eq!(loss.allocations.iter().map(|x| x.allocated_net_profit).sum::<Decimal>(), Decimal::from(-593_689));
    }
}
