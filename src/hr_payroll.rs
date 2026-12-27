//! Pure HR payroll, BPJS wage-cap, overtime, and PPh 21 TER / Pasal 17 engine (`ADR-024`, `PRD-F-30`).
//!
//! Zero I/O, exact `rust_decimal` arithmetic throughout (no floating-point anywhere).

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;
use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TerCategory {
    A,
    B,
    C,
}

impl TerCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PostingMode {
    None,
    CashLedger,
    DoubleEntryGl,
}

impl PostingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::CashLedger => "CASH_LEDGER",
            Self::DoubleEntryGl => "DOUBLE_ENTRY_GL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind {
    Earning,
    Deduction,
    CompanyContribution,
}

#[derive(Debug, Clone)]
pub struct TerBracketInput {
    pub ter_category: TerCategory,
    pub gross_min: Decimal,
    pub gross_max: Option<Decimal>,
    pub rate_percent: Decimal,
}

#[derive(Debug, Clone)]
pub struct PayrollComponentInput {
    pub code: String,
    pub component_type: ComponentKind,
    pub is_taxable: bool,
    pub rate_percent: Option<Decimal>,
    pub fixed_amount: Option<Decimal>,
    pub wage_cap_amount: Option<Decimal>,
    pub is_jht_or_jp_deduction: bool,
}

#[derive(Debug, Clone)]
pub struct EmployeePayrollInput {
    pub ptkp_status: String,
    pub base_salary: Decimal,
    pub overtime_pay: Decimal,
    pub components: Vec<PayrollComponentInput>,
    pub ter_brackets: Vec<TerBracketInput>,
    pub cash_advance_remaining: Decimal,
    pub cash_advance_installment: Decimal,
    pub is_true_up_period: bool,
    pub months_worked_in_year: u32,
    pub ytd_gross_before_current: Decimal,
    pub ytd_pension_deductions_before_current: Decimal,
    pub ytd_tax_paid_before_current: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentBreakdownItem {
    pub code: String,
    pub kind: String,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmployeePayrollCalc {
    pub other_earnings: Decimal,
    pub gross_pay: Decimal,
    pub bpjs_company: Decimal,
    pub bpjs_employee: Decimal,
    pub pph21_ter: Decimal,
    pub cash_advance_deduction: Decimal,
    pub other_deductions: Decimal,
    pub net_pay: Decimal,
    pub tax_method: &'static str,
    pub ter_category: TerCategory,
    pub applied_ter_rate: Decimal,
    pub breakdown: Vec<ComponentBreakdownItem>,
}

fn round_idr(val: Decimal) -> Decimal {
    val.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
}

fn floor_1000(val: Decimal) -> Decimal {
    if val <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let thousand = Decimal::from(1000);
    (val / thousand).floor() * thousand
}

/// Maps Indonesian PTKP status to PP 58/2023 TER monthly category (`A`, `B`, or `C`).
pub fn ptkp_to_ter_category(ptkp: &str) -> Result<TerCategory, CoreError> {
    match ptkp.trim().to_ascii_uppercase().as_str() {
        "TK/0" | "TK/1" | "K/0" => Ok(TerCategory::A),
        "TK/2" | "TK/3" | "K/1" | "K/2" => Ok(TerCategory::B),
        "K/3" => Ok(TerCategory::C),
        other => Err(CoreError::InvalidInput(format!(
            "Status PTKP tidak dikenali: {other}"
        ))),
    }
}

/// Returns statutory annual PTKP deduction in IDR (`PMK 168/2023`).
pub fn ptkp_annual_amount(ptkp: &str) -> Result<Decimal, CoreError> {
    let val = match ptkp.trim().to_ascii_uppercase().as_str() {
        "TK/0" => 54_000_000i64,
        "TK/1" | "K/0" => 58_500_000i64,
        "TK/2" | "K/1" => 63_000_000i64,
        "TK/3" | "K/2" => 67_500_000i64,
        "K/3" => 72_000_000i64,
        other => {
            return Err(CoreError::InvalidInput(format!(
                "Status PTKP tidak dikenali: {other}"
            )));
        }
    };
    Ok(Decimal::from(val))
}

/// Looks up the PP 58/2023 effective monthly rate percent for `(category, monthly_gross)`.
pub fn lookup_ter_rate(
    brackets: &[TerBracketInput],
    category: TerCategory,
    monthly_gross: Decimal,
) -> Decimal {
    if monthly_gross <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    for b in brackets {
        if b.ter_category != category {
            continue;
        }
        let ge_min = if b.gross_min == Decimal::ZERO {
            monthly_gross >= Decimal::ZERO
        } else {
            monthly_gross > b.gross_min
        };
        let le_max = match b.gross_max {
            Some(mx) => monthly_gross <= mx,
            None => true,
        };
        if ge_min && le_max {
            return b.rate_percent;
        }
    }
    Decimal::ZERO
}

/// Computes annual progressive PPh 21 under UU HPP Pasal 17 (5%, 15%, 25%, 30%, 35%).
pub fn compute_pasal17_annual_tax(taxable_annual_pkp: Decimal) -> Decimal {
    let pkp = floor_1000(taxable_annual_pkp);
    if pkp <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let tiers: [(Option<i64>, i64); 5] = [
        (Some(60_000_000), 5),
        (Some(190_000_000), 15),
        (Some(250_000_000), 25),
        (Some(4_500_000_000), 30),
        (None, 35),
    ];
    let mut remaining = pkp;
    let mut tax = Decimal::ZERO;
    let hundred = Decimal::from(100);
    for (cap_opt, pct) in tiers {
        if remaining <= Decimal::ZERO {
            break;
        }
        let slice = match cap_opt {
            Some(cap) => remaining.min(Decimal::from(cap)),
            None => remaining,
        };
        tax += slice * Decimal::from(pct) / hundred;
        remaining -= slice;
    }
    round_idr(tax)
}

/// Computes a configurable salary/BPJS component respecting `wage_cap_amount`.
pub fn compute_component_amount(
    basis_amount: Decimal,
    rate_percent: Option<Decimal>,
    fixed_amount: Option<Decimal>,
    wage_cap_amount: Option<Decimal>,
) -> Decimal {
    let mut total = fixed_amount.unwrap_or(Decimal::ZERO);
    if let Some(rate) = rate_percent {
        if rate > Decimal::ZERO && basis_amount > Decimal::ZERO {
            let capped_basis = match wage_cap_amount {
                Some(cap) if cap > Decimal::ZERO => basis_amount.min(cap),
                _ => basis_amount,
            };
            total += capped_basis * rate / Decimal::from(100);
        }
    }
    round_idr(total.max(Decimal::ZERO))
}

/// Indonesian statutory hourly overtime formula (`PP 35/2021`): `(base_salary / 173) * hours * multiplier`.
pub fn compute_overtime_pay(base_salary: Decimal, hours: Decimal, multiplier: Decimal) -> Decimal {
    if base_salary <= Decimal::ZERO || hours <= Decimal::ZERO || multiplier <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    round_idr((base_salary / Decimal::from(173)) * hours * multiplier)
}

/// Freezes the payroll posting mode at `DRAFT -> APPROVED` (`ADR-024`).
pub fn resolve_payroll_posting_mode(finance_tier: &str, gl_cutover_active: bool) -> PostingMode {
    match finance_tier.trim().to_ascii_uppercase().as_str() {
        "FULL" if gl_cutover_active => PostingMode::DoubleEntryGl,
        "FULL" | "LITE" => PostingMode::CashLedger,
        _ => PostingMode::None,
    }
}

/// Computes one employee's payroll item with exact decimal math, BPJS caps, Kasbon clamping, and TER/Pasal 17.
pub fn compute_employee_payroll_item(input: &EmployeePayrollInput) -> Result<EmployeePayrollCalc, CoreError> {
    let ter_category = ptkp_to_ter_category(&input.ptkp_status)?;
    let ptkp_annual = ptkp_annual_amount(&input.ptkp_status)?;
    let hundred = Decimal::from(100);

    let mut other_earnings = Decimal::ZERO;
    let mut bpjs_company = Decimal::ZERO;
    let mut bpjs_employee = Decimal::ZERO;
    let mut other_deductions = Decimal::ZERO;
    let mut current_pension_ded = Decimal::ZERO;
    let mut breakdown = Vec::new();

    if input.base_salary > Decimal::ZERO {
        breakdown.push(ComponentBreakdownItem {
            code: "BASE_SALARY".to_owned(),
            kind: "EARNING".to_owned(),
            amount: round_idr(input.base_salary),
        });
    }
    if input.overtime_pay > Decimal::ZERO {
        breakdown.push(ComponentBreakdownItem {
            code: "OVERTIME".to_owned(),
            kind: "EARNING".to_owned(),
            amount: round_idr(input.overtime_pay),
        });
    }

    for c in &input.components {
        let amt = compute_component_amount(
            input.base_salary,
            c.rate_percent,
            c.fixed_amount,
            c.wage_cap_amount,
        );
        if amt <= Decimal::ZERO {
            continue;
        }
        let kind_label = match c.component_type {
            ComponentKind::Earning => {
                other_earnings += amt;
                "EARNING"
            }
            ComponentKind::CompanyContribution => {
                bpjs_company += amt;
                "COMPANY_CONTRIBUTION"
            }
            ComponentKind::Deduction => {
                if c.code.to_ascii_uppercase().starts_with("BPJS") {
                    bpjs_employee += amt;
                } else {
                    other_deductions += amt;
                }
                if c.is_jht_or_jp_deduction {
                    current_pension_ded += amt;
                }
                "DEDUCTION"
            }
        };
        breakdown.push(ComponentBreakdownItem {
            code: c.code.clone(),
            kind: kind_label.to_owned(),
            amount: amt,
        });
    }

    let gross_pay = round_idr(input.base_salary + input.overtime_pay + other_earnings);

    let (pph21_ter, applied_ter_rate, tax_method) = if input.is_true_up_period {
        let months = input.months_worked_in_year.clamp(1, 12);
        let annual_gross = input.ytd_gross_before_current + gross_pay;
        let max_biaya_jabatan = Decimal::from(500_000i64 * i64::from(months));
        let biaya_jabatan = (annual_gross * Decimal::from(5) / hundred).min(max_biaya_jabatan);
        let pension_ded = input.ytd_pension_deductions_before_current + current_pension_ded;
        let annual_net = (annual_gross - biaya_jabatan - pension_ded).max(Decimal::ZERO);
        let pkp = (annual_net - ptkp_annual).max(Decimal::ZERO);
        let annual_tax = compute_pasal17_annual_tax(pkp);
        let true_up = round_idr(annual_tax - input.ytd_tax_paid_before_current);
        (true_up, Decimal::ZERO, "PASAL17_TRUE_UP")
    } else {
        let rate = lookup_ter_rate(&input.ter_brackets, ter_category, gross_pay);
        let tax = round_idr(gross_pay * rate / hundred);
        (tax, rate, "PP58_TER")
    };

    let pre_kasbon_net = gross_pay - bpjs_employee - other_deductions - pph21_ter;
    let max_kasbon_allowed = input
        .cash_advance_remaining
        .min(input.cash_advance_installment)
        .max(Decimal::ZERO);
    let cash_advance_deduction = if pre_kasbon_net > Decimal::ZERO {
        round_idr(max_kasbon_allowed.min(pre_kasbon_net))
    } else {
        Decimal::ZERO
    };

    let net_pay = round_idr((pre_kasbon_net - cash_advance_deduction).max(Decimal::ZERO));
    if let Some(check_f) = net_pay.to_i64() {
        let _ = check_f;
    }

    Ok(EmployeePayrollCalc {
        other_earnings,
        gross_pay,
        bpjs_company,
        bpjs_employee,
        pph21_ter,
        cash_advance_deduction,
        other_deductions,
        net_pay,
        tax_method,
        ter_category,
        applied_ter_rate,
        breakdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_brackets() -> Vec<TerBracketInput> {
        vec![
            TerBracketInput {
                ter_category: TerCategory::A,
                gross_min: Decimal::ZERO,
                gross_max: Some(Decimal::from(5_400_000)),
                rate_percent: Decimal::ZERO,
            },
            TerBracketInput {
                ter_category: TerCategory::A,
                gross_min: Decimal::from(5_400_000),
                gross_max: Some(Decimal::from(5_650_000)),
                rate_percent: "0.25".parse().unwrap(),
            },
            TerBracketInput {
                ter_category: TerCategory::B,
                gross_min: Decimal::from(6_200_000),
                gross_max: Some(Decimal::from(6_500_000)),
                rate_percent: "0.25".parse().unwrap(),
            },
            TerBracketInput {
                ter_category: TerCategory::C,
                gross_min: Decimal::ZERO,
                gross_max: Some(Decimal::from(6_600_000)),
                rate_percent: Decimal::ZERO,
            },
        ]
    }

    #[test]
    fn maps_ptkp_and_calculates_bpjs_wage_cap_and_overtime() {
        assert_eq!(ptkp_to_ter_category("TK/0").unwrap(), TerCategory::A);
        assert_eq!(ptkp_to_ter_category("K/1").unwrap(), TerCategory::B);
        assert_eq!(ptkp_to_ter_category("K/3").unwrap(), TerCategory::C);
        assert!(ptkp_to_ter_category("INVALID").is_err());

        // BPJS Kesehatan 1% capped at Rp 12.000.000 even for Rp 20.000.000 salary
        assert_eq!(
            compute_component_amount(
                Decimal::from(20_000_000),
                Some(Decimal::from(1)),
                None,
                Some(Decimal::from(12_000_000))
            ),
            Decimal::from(120_000)
        );
        // Overtime: 5.190.000 / 173 * 2 * 1.5 = 90.000
        assert_eq!(
            compute_overtime_pay(
                Decimal::from(5_190_000),
                Decimal::from(2),
                "1.5".parse().unwrap()
            ),
            Decimal::from(90_000)
        );
    }

    #[test]
    fn computes_ter_kasbon_clamping_and_pasal17_true_up() {
        let calc = compute_employee_payroll_item(&EmployeePayrollInput {
            ptkp_status: "TK/0".to_owned(),
            base_salary: Decimal::from(5_500_000),
            overtime_pay: Decimal::from(100_000),
            components: vec![
                PayrollComponentInput {
                    code: "BPJS_KES_COMP".to_owned(),
                    component_type: ComponentKind::CompanyContribution,
                    is_taxable: false,
                    rate_percent: Some(Decimal::from(4)),
                    fixed_amount: None,
                    wage_cap_amount: Some(Decimal::from(12_000_000)),
                    is_jht_or_jp_deduction: false,
                },
                PayrollComponentInput {
                    code: "BPJS_KES_EMP".to_owned(),
                    component_type: ComponentKind::Deduction,
                    is_taxable: false,
                    rate_percent: Some(Decimal::from(1)),
                    fixed_amount: None,
                    wage_cap_amount: Some(Decimal::from(12_000_000)),
                    is_jht_or_jp_deduction: false,
                },
            ],
            ter_brackets: sample_brackets(),
            cash_advance_remaining: Decimal::from(1_000_000),
            cash_advance_installment: Decimal::from(300_000),
            is_true_up_period: false,
            months_worked_in_year: 11,
            ytd_gross_before_current: Decimal::ZERO,
            ytd_pension_deductions_before_current: Decimal::ZERO,
            ytd_tax_paid_before_current: Decimal::ZERO,
        })
        .unwrap();
        assert_eq!(calc.gross_pay, Decimal::from(5_600_000));
        assert_eq!(calc.bpjs_company, Decimal::from(220_000));
        assert_eq!(calc.bpjs_employee, Decimal::from(55_000));
        assert_eq!(calc.pph21_ter, Decimal::from(14_000)); // 5.6M * 0.25%
        assert_eq!(calc.cash_advance_deduction, Decimal::from(300_000));
        assert_eq!(calc.net_pay, Decimal::from(5_231_000));
        assert_eq!(calc.tax_method, "PP58_TER");

        // December / resign true-up (TK/0, 12 months * 10M = 120M gross, 6M biaya jabatan, 0 pension)
        // Net = 114M, PTKP = 54M, PKP = 60M -> 5% = 3.000.000 annual; paid prior 2.500.000 -> due 500.000
        let dec = compute_employee_payroll_item(&EmployeePayrollInput {
            ptkp_status: "TK/0".to_owned(),
            base_salary: Decimal::from(10_000_000),
            overtime_pay: Decimal::ZERO,
            components: vec![],
            ter_brackets: sample_brackets(),
            cash_advance_remaining: Decimal::ZERO,
            cash_advance_installment: Decimal::ZERO,
            is_true_up_period: true,
            months_worked_in_year: 12,
            ytd_gross_before_current: Decimal::from(110_000_000),
            ytd_pension_deductions_before_current: Decimal::ZERO,
            ytd_tax_paid_before_current: Decimal::from(2_500_000),
        })
        .unwrap();
        assert_eq!(dec.tax_method, "PASAL17_TRUE_UP");
        assert_eq!(dec.pph21_ter, Decimal::from(500_000));

        // Posting mode resolution matrix
        assert_eq!(resolve_payroll_posting_mode("OFF", false), PostingMode::None);
        assert_eq!(resolve_payroll_posting_mode("LITE", false), PostingMode::CashLedger);
        assert_eq!(resolve_payroll_posting_mode("FULL", false), PostingMode::CashLedger);
        assert_eq!(resolve_payroll_posting_mode("FULL", true), PostingMode::DoubleEntryGl);
    }
}
