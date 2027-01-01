//! Pure Enterprise Finance GL, depreciation, and gateway clearing math engine (`ADR-025`, `PRD-F-28`).
//!
//! Guarantees exact `rust_decimal` precision, strict `PRIBADI` isolation, and zero I/O.

use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;

use crate::CoreError;

#[derive(Debug, Clone)]
pub struct CoaTemplateRow {
    pub code: &'static str,
    pub name: &'static str,
    pub account_type: &'static str,
    pub normal_balance: &'static str,
}

#[derive(Debug, Clone)]
pub struct MappingTemplateRow {
    pub event_type: &'static str,
    pub debit_code: &'static str,
    pub credit_code: &'static str,
}

pub const STANDARD_BAKERY_COA: &[CoaTemplateRow] = &[
    CoaTemplateRow { code: "1100", name: "Kas & Bank Bisnis", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1110", name: "Clearing Gateway In-Transit", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1200", name: "Piutang Usaha B2B", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1210", name: "Piutang Karyawan (Kasbon)", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1300", name: "Persediaan Bahan & Barang Jadi", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1310", name: "Persediaan Dalam Perjalanan Outlet", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1500", name: "Aset Tetap Operasional", account_type: "ASSET", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "1510", name: "Akumulasi Penyusutan Aset", account_type: "ASSET", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "2100", name: "Utang Usaha Supplier", account_type: "LIABILITY", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "2110", name: "Utang Gaji & Tunjangan", account_type: "LIABILITY", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "2200", name: "Titipan DP Pre-Order", account_type: "LIABILITY", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "3100", name: "Modal Pemilik", account_type: "EQUITY", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "3200", name: "Prive Pemilik", account_type: "EQUITY", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "3300", name: "Laba Ditahan", account_type: "EQUITY", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "4100", name: "Pendapatan Penjualan", account_type: "REVENUE", normal_balance: "CREDIT" },
    CoaTemplateRow { code: "5100", name: "HPP Langsung (Direct COGS)", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "5200", name: "Beban Waste & Selisih Opname", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "6100", name: "Beban Operasional Usaha", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "6200", name: "Beban Gaji & BPJS", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "6300", name: "Beban Penyusutan Aset", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "6400", name: "Beban Fee & PPN Gateway", account_type: "EXPENSE", normal_balance: "DEBIT" },
    CoaTemplateRow { code: "6410", name: "Selisih Rekonsiliasi Gateway", account_type: "EXPENSE", normal_balance: "DEBIT" },
];

/// Complete 18 canonical event-to-account mapping rules (`ADR-025`, `Enh-27` AR B2B).
pub const STANDARD_MAPPING_EVENTS: &[MappingTemplateRow] = &[
    MappingTemplateRow { event_type: "pos_sale", debit_code: "1100", credit_code: "4100" },
    MappingTemplateRow { event_type: "pos_cogs", debit_code: "5100", credit_code: "1300" },
    MappingTemplateRow { event_type: "purchase_receive", debit_code: "1300", credit_code: "2100" },
    MappingTemplateRow { event_type: "supplier_payment", debit_code: "2100", credit_code: "1100" },
    MappingTemplateRow { event_type: "waste_write_off", debit_code: "5200", credit_code: "1300" },
    MappingTemplateRow { event_type: "stock_opname_adjustment", debit_code: "5200", credit_code: "1300" },
    MappingTemplateRow { event_type: "stock_transfer_inter_outlet", debit_code: "1310", credit_code: "1300" },
    MappingTemplateRow { event_type: "capex_depreciation", debit_code: "6300", credit_code: "1510" },
    MappingTemplateRow { event_type: "cash_advance_disbursement", debit_code: "1210", credit_code: "1100" },
    MappingTemplateRow { event_type: "payroll_accrual", debit_code: "6200", credit_code: "2110" },
    MappingTemplateRow { event_type: "payroll_payment", debit_code: "2110", credit_code: "1100" },
    MappingTemplateRow { event_type: "gateway_clearing_sale", debit_code: "1110", credit_code: "4100" },
    MappingTemplateRow { event_type: "gateway_settlement", debit_code: "1100", credit_code: "1110" },
    MappingTemplateRow { event_type: "gateway_reconciliation_variance", debit_code: "6410", credit_code: "1110" },
    MappingTemplateRow { event_type: "owner_draw_prive", debit_code: "3200", credit_code: "1100" },
    MappingTemplateRow { event_type: "owner_capital_deposit", debit_code: "1100", credit_code: "3100" },
    MappingTemplateRow { event_type: "ar_invoice", debit_code: "1200", credit_code: "4100" },
    MappingTemplateRow { event_type: "ar_payment", debit_code: "1100", credit_code: "1200" },
];

#[derive(Debug, Clone)]
pub struct JournalLineCheck {
    pub debit: Decimal,
    pub credit: Decimal,
}

#[derive(Debug, Clone)]
pub struct SettlementLineInput {
    pub gross_amount: Decimal,
    pub fee_amount: Decimal,
    pub ppn_fee_amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementTotals {
    pub gross_total: Decimal,
    pub fee_total: Decimal,
    pub ppn_total: Decimal,
    pub expected_net: Decimal,
    pub variance_amount: Decimal,
}

/// Strictly blocks personal (`PRIBADI`) wallet entries from entering business GL (`ADR-025`).
pub fn is_allocation_allowed_in_gl(allocation_or_source: &str) -> bool {
    !allocation_or_source.trim().eq_ignore_ascii_case("PRIBADI")
}

/// Validates line invariants and exact `SUM(debit) == SUM(credit)` balance.
pub fn validate_journal_lines(lines: &[JournalLineCheck]) -> Result<(Decimal, Decimal), CoreError> {
    if lines.len() < 2 {
        return Err(CoreError::InvalidInput(
            "Jurnal wajib memiliki minimal 2 baris (debit dan kredit)".to_owned(),
        ));
    }
    let mut sum_dr = Decimal::ZERO;
    let mut sum_cr = Decimal::ZERO;
    for l in lines {
        if l.debit < Decimal::ZERO || l.credit < Decimal::ZERO {
            return Err(CoreError::InvalidInput(
                "Nilai debit dan kredit tidak boleh negatif".to_owned(),
            ));
        }
        if l.debit > Decimal::ZERO && l.credit > Decimal::ZERO {
            return Err(CoreError::InvalidInput(
                "Satu baris jurnal tidak boleh mengisi debit dan kredit sekaligus".to_owned(),
            ));
        }
        sum_dr += l.debit;
        sum_cr += l.credit;
    }
    if sum_dr <= Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Total jurnal harus lebih dari 0".to_owned(),
        ));
    }
    if sum_dr != sum_cr {
        return Err(CoreError::InvalidInput(format!(
            "Jurnal tidak seimbang: total debit ({sum_dr}) != total kredit ({sum_cr})"
        )));
    }
    Ok((sum_dr, sum_cr))
}

/// Computes straight-line monthly asset depreciation rounded to exact whole rupiah.
pub fn compute_straight_line_depreciation(
    acquisition_cost: Decimal,
    salvage_value: Decimal,
    useful_life_months: i32,
) -> Result<Decimal, CoreError> {
    if useful_life_months <= 0 {
        return Err(CoreError::InvalidInput(
            "Masa manfaat aset wajib > 0 bulan".to_owned(),
        ));
    }
    if acquisition_cost <= Decimal::ZERO || salvage_value < Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Harga perolehan harus > 0 dan nilai residu tidak boleh negatif".to_owned(),
        ));
    }
    let depreciable = (acquisition_cost - salvage_value).max(Decimal::ZERO);
    Ok((depreciable / Decimal::from(useful_life_months))
        .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero))
}

/// Aggregates gateway settlement items (supporting negative refunds/chargebacks) and computes variance.
pub fn compute_gateway_settlement_totals(
    items: &[SettlementLineInput],
    actual_bank_received: Decimal,
) -> SettlementTotals {
    let mut gross_total = Decimal::ZERO;
    let mut fee_total = Decimal::ZERO;
    let mut ppn_total = Decimal::ZERO;
    for i in items {
        gross_total += i.gross_amount;
        fee_total += i.fee_amount;
        ppn_total += i.ppn_fee_amount;
    }
    let expected_net = gross_total - fee_total - ppn_total;
    let variance_amount = actual_bank_received - expected_net;
    SettlementTotals {
        gross_total,
        fee_total,
        ppn_total,
        expected_net,
        variance_amount,
    }
}

/// Computes the signed contribution of an `order_payments` row to clearing account `1110`.
/// Excludes `DP_FORFEIT` (other income, not clearing) and negates `REFUND`.
pub fn compute_net_unsettled_amount(payment_kind: &str, amount: Decimal) -> Decimal {
    match payment_kind.trim().to_ascii_uppercase().as_str() {
        "REFUND" => -amount.abs(),
        "DP_FORFEIT" => Decimal::ZERO,
        _ => amount,
    }
}

/// Validates sign & fee invariants for a gateway settlement line item (`Enh-30`).
pub fn validate_settlement_item(
    item_kind: &str,
    gross_amount: Decimal,
    fee_amount: Decimal,
    ppn_fee_amount: Decimal,
) -> Result<(), CoreError> {
    if fee_amount < Decimal::ZERO || ppn_fee_amount < Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Biaya MDR dan PPN gateway tidak boleh negatif".to_owned(),
        ));
    }
    match item_kind.trim().to_ascii_uppercase().as_str() {
        "PAYMENT" => {
            if gross_amount <= Decimal::ZERO {
                return Err(CoreError::InvalidInput(
                    "Nominal bruto item Pembayaran (PAYMENT) wajib lebih dari 0".to_owned(),
                ));
            }
        }
        "REFUND" | "CHARGEBACK" => {
            if gross_amount >= Decimal::ZERO {
                return Err(CoreError::InvalidInput(
                    "Nominal bruto item Refund/Chargeback wajib negatif (< 0)".to_owned(),
                ));
            }
        }
        "FEE_ADJUSTMENT" => {
            if gross_amount == Decimal::ZERO && fee_amount == Decimal::ZERO && ppn_fee_amount == Decimal::ZERO {
                return Err(CoreError::InvalidInput(
                    "Baris penyesuaian fee wajib memiliki nominal tidak nol".to_owned(),
                ));
            }
        }
        other => {
            return Err(CoreError::InvalidInput(format!(
                "Jenis item settlement '{other}' tidak dikenali"
            )));
        }
    }
    Ok(())
}

/// Inverts debit/credit sides of a settlement journal for append-only batch reversal.
pub fn invert_journal_lines(lines: &[BuiltJournalLine]) -> Vec<BuiltJournalLine> {
    lines
        .iter()
        .map(|l| BuiltJournalLine {
            account_code: l.account_code,
            debit: l.credit,
            credit: l.debit,
            memo: l.memo,
        })
        .collect()
}

/// Returns true only for online payment gateway clearing channels (`T+1/T+2`).
/// Excludes `CASH`, `STATIC_QRIS`, and `MANUAL_TRANSFER` to prevent double-counting with cash `1100`.
pub fn is_online_gateway_channel(channel_type: &str) -> bool {
    matches!(
        channel_type.trim().to_ascii_uppercase().as_str(),
        "DYNAMIC_QRIS" | "VIRTUAL_ACCOUNT" | "EWALLET"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltJournalLine {
    pub account_code: &'static str,
    pub debit: Decimal,
    pub credit: Decimal,
    pub memo: &'static str,
}

/// Builds a single strictly balanced compound journal entry for a gateway settlement batch:
/// - `Dr 1100` (`net_received`)
/// - `Dr 6400` (`fee_total + ppn_total`)
/// - `Dr 6410` if `variance < 0` (bank received less than expected) or `Cr 6410` if `variance > 0`
/// - `Cr 1110` (`gross_total`, or `Dr 1110` when net batch is negative due to refunds)
pub fn build_gateway_settlement_journal_lines(
    gross_total: Decimal,
    fee_total: Decimal,
    ppn_total: Decimal,
    net_received: Decimal,
) -> Result<(Vec<BuiltJournalLine>, Decimal), CoreError> {
    let total_fee = fee_total + ppn_total;
    if total_fee < Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Total fee dan PPN gateway tidak boleh negatif".to_owned(),
        ));
    }
    let expected_net = gross_total - total_fee;
    let variance = net_received - expected_net;
    let mut lines = Vec::new();

    if net_received > Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "1100", debit: net_received, credit: Decimal::ZERO, memo: "Kas bersih settlement bank" });
    } else if net_received < Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "1100", debit: Decimal::ZERO, credit: -net_received, memo: "Debet balik settlement negatif" });
    }
    if total_fee > Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "6400", debit: total_fee, credit: Decimal::ZERO, memo: "Beban MDR & PPN gateway" });
    }
    if variance < Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "6410", debit: -variance, credit: Decimal::ZERO, memo: "Selisih kurang settlement" });
    } else if variance > Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "6410", debit: Decimal::ZERO, credit: variance, memo: "Selisih lebih settlement" });
    }
    if gross_total > Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "1110", debit: Decimal::ZERO, credit: gross_total, memo: "Pelunasan clearing gateway" });
    } else if gross_total < Decimal::ZERO {
        lines.push(BuiltJournalLine { account_code: "1110", debit: -gross_total, credit: Decimal::ZERO, memo: "Pembalikan clearing refund" });
    }

    if lines.len() >= 2 {
        let checks: Vec<JournalLineCheck> = lines
            .iter()
            .map(|l| JournalLineCheck { debit: l.debit, credit: l.credit })
            .collect();
        validate_journal_lines(&checks)?;
    }
    Ok((lines, variance))
}

#[derive(Debug, Clone)]
pub struct ClosingAccountBalance {
    pub account_type: String,
    pub debit_total: Decimal,
    pub credit_total: Decimal,
}

/// Computes exact net income (`SUM(REVENUE credit-debit) - SUM(EXPENSE debit-credit)`) for Year-End Closing.
pub fn compute_year_end_net_income(balances: &[ClosingAccountBalance]) -> Decimal {
    let mut net = Decimal::ZERO;
    for b in balances {
        match b.account_type.as_str() {
            "REVENUE" => net += b.credit_total - b.debit_total,
            "EXPENSE" => net -= b.debit_total - b.credit_total,
            _ => {}
        }
    }
    net
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_balance_pribadi_isolation_depreciation_and_settlement_refunds() {
        assert_eq!(STANDARD_MAPPING_EVENTS.len(), 18);
        assert!(!is_allocation_allowed_in_gl("PRIBADI"));
        assert!(!is_allocation_allowed_in_gl("pribadi"));
        assert!(is_allocation_allowed_in_gl("BISNIS"));

        let balanced = vec![
            JournalLineCheck { debit: Decimal::from(150_000), credit: Decimal::ZERO },
            JournalLineCheck { debit: Decimal::ZERO, credit: Decimal::from(150_000) },
        ];
        assert_eq!(validate_journal_lines(&balanced).unwrap(), (Decimal::from(150_000), Decimal::from(150_000)));

        let unbalanced = vec![
            JournalLineCheck { debit: Decimal::from(150_000), credit: Decimal::ZERO },
            JournalLineCheck { debit: Decimal::ZERO, credit: Decimal::from(149_999) },
        ];
        assert!(validate_journal_lines(&unbalanced).is_err());

        let both_sides = vec![
            JournalLineCheck { debit: Decimal::from(100), credit: Decimal::from(100) },
            JournalLineCheck { debit: Decimal::ZERO, credit: Decimal::ZERO },
        ];
        assert!(validate_journal_lines(&both_sides).is_err());

        // Straight-line: (18,500,000 - 500,000) / 36 = 500,000/month
        assert_eq!(
            compute_straight_line_depreciation(
                Decimal::from(18_500_000),
                Decimal::from(500_000),
                36
            )
            .unwrap(),
            Decimal::from(500_000)
        );

        // Settlement with positive payment + negative refund + rounding variance
        let totals = compute_gateway_settlement_totals(
            &[
                SettlementLineInput {
                    gross_amount: Decimal::from(500_000),
                    fee_amount: Decimal::from(3_500),
                    ppn_fee_amount: Decimal::from(385),
                },
                SettlementLineInput {
                    gross_amount: Decimal::from(-100_000),
                    fee_amount: Decimal::ZERO,
                    ppn_fee_amount: Decimal::ZERO,
                },
            ],
            Decimal::from(396_100),
        );
        assert_eq!(totals.gross_total, Decimal::from(400_000));
        assert_eq!(totals.expected_net, Decimal::from(396_115));
        assert_eq!(totals.variance_amount, Decimal::from(-15));

        assert!(is_online_gateway_channel("DYNAMIC_QRIS"));
        assert!(is_online_gateway_channel("VIRTUAL_ACCOUNT"));
        assert!(is_online_gateway_channel("EWALLET"));
        assert!(!is_online_gateway_channel("CASH"));
        assert!(!is_online_gateway_channel("STATIC_QRIS"));
        assert!(!is_online_gateway_channel("MANUAL_TRANSFER"));

        // Compound settlement with negative variance (bank received 15 less than expected)
        let (sl_neg, var_neg) = build_gateway_settlement_journal_lines(
            Decimal::from(400_000), Decimal::from(3_500), Decimal::from(385), Decimal::from(396_100),
        ).unwrap();
        assert_eq!(var_neg, Decimal::from(-15));
        assert_eq!(sl_neg.iter().map(|l| l.debit).sum::<Decimal>(), sl_neg.iter().map(|l| l.credit).sum::<Decimal>());
        assert_eq!(sl_neg.iter().find(|l| l.account_code == "1110").unwrap().credit, Decimal::from(400_000));

        // Compound settlement with positive variance (bank received 100 more)
        let (sl_pos, var_pos) = build_gateway_settlement_journal_lines(
            Decimal::from(400_000), Decimal::from(3_500), Decimal::from(385), Decimal::from(396_215),
        ).unwrap();
        assert_eq!(var_pos, Decimal::from(100));
        assert_eq!(sl_pos.iter().find(|l| l.account_code == "6410").unwrap().credit, Decimal::from(100));

        // Year-end net income
        let ni = compute_year_end_net_income(&[
            ClosingAccountBalance { account_type: "REVENUE".to_owned(), debit_total: Decimal::from(50_000), credit_total: Decimal::from(1_000_000) },
            ClosingAccountBalance { account_type: "EXPENSE".to_owned(), debit_total: Decimal::from(600_000), credit_total: Decimal::from(20_000) },
        ]);
        assert_eq!(ni, Decimal::from(370_000));

        // Enh-30 settlement item sign validation, net unsettled, and journal inversion
        assert_eq!(compute_net_unsettled_amount("FULL", Decimal::from(50_000)), Decimal::from(50_000));
        assert_eq!(compute_net_unsettled_amount("REFUND", Decimal::from(20_000)), Decimal::from(-20_000));
        assert_eq!(compute_net_unsettled_amount("DP_FORFEIT", Decimal::from(10_000)), Decimal::ZERO);

        assert!(validate_settlement_item("PAYMENT", Decimal::from(100_000), Decimal::from(700), Decimal::from(77)).is_ok());
        assert!(validate_settlement_item("PAYMENT", Decimal::from(-10_000), Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_settlement_item("REFUND", Decimal::from(-10_000), Decimal::ZERO, Decimal::ZERO).is_ok());
        assert!(validate_settlement_item("REFUND", Decimal::from(10_000), Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_settlement_item("CHARGEBACK", Decimal::from(-5_000), Decimal::from(1_000), Decimal::ZERO).is_ok());
        assert!(validate_settlement_item("CHARGEBACK", Decimal::from(5_000), Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_settlement_item("FEE_ADJUSTMENT", Decimal::ZERO, Decimal::from(500), Decimal::ZERO).is_ok());
        assert!(validate_settlement_item("FEE_ADJUSTMENT", Decimal::ZERO, Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_settlement_item("PAYMENT", Decimal::from(10_000), Decimal::from(-1), Decimal::ZERO).is_err());
        assert!(validate_settlement_item("UNKNOWN", Decimal::from(10_000), Decimal::ZERO, Decimal::ZERO).is_err());

        let rev = invert_journal_lines(&sl_neg);
        assert_eq!(rev.iter().map(|l| l.debit).sum::<Decimal>(), rev.iter().map(|l| l.credit).sum::<Decimal>());
        assert_eq!(rev.iter().find(|l| l.account_code == "1110").unwrap().debit, Decimal::from(400_000));
        assert_eq!(rev.iter().find(|l| l.account_code == "1100").unwrap().credit, Decimal::from(396_100));
    }
}
