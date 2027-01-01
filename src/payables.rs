//! Pure AP/AR domain rules (`PRD-F-31`, `PRD-F-28`, `Enh-27`) — zero I/O.
//!
//! Provides exact `rust_decimal` validation, aging bucket classification,
//! effective receivable status derivation, and chronological installment
//! running-balance calculation shared across AP (Supplier Payables) and AR (B2B Receivables).

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use crate::money::round_scale4;
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgingBucket {
    NotDue,
    Days1To7,
    Days8To14,
    Days15To30,
    Over30Days,
}

impl AgingBucket {
    pub const ALL: [AgingBucket; 5] = [
        AgingBucket::NotDue,
        AgingBucket::Days1To7,
        AgingBucket::Days8To14,
        AgingBucket::Days15To30,
        AgingBucket::Over30Days,
    ];

    pub fn key(self) -> &'static str {
        match self {
            AgingBucket::NotDue => "not_due",
            AgingBucket::Days1To7 => "d1_7",
            AgingBucket::Days8To14 => "d8_14",
            AgingBucket::Days15To30 => "d15_30",
            AgingBucket::Over30Days => "gt_30",
        }
    }

    pub fn label_id(self) -> &'static str {
        match self {
            AgingBucket::NotDue => "Belum Jatuh Tempo",
            AgingBucket::Days1To7 => "Lewat 1–7 Hr",
            AgingBucket::Days8To14 => "Lewat 8–14 Hr",
            AgingBucket::Days15To30 => "Lewat 15–30 Hr",
            AgingBucket::Over30Days => "Lewat >30 Hr",
        }
    }
}

/// Computes overdue days (`<= 0` when due today or in the future or unset).
pub fn compute_days_overdue(due_date: Option<NaiveDate>, today: NaiveDate) -> i64 {
    match due_date {
        Some(due) => (today - due).num_days().max(0),
        None => 0,
    }
}

/// Classifies an unpaid document into a deterministic aging bucket relative to tenant `today`.
pub fn classify_aging_bucket(due_date: Option<NaiveDate>, today: NaiveDate) -> AgingBucket {
    let days = compute_days_overdue(due_date, today);
    if days <= 0 {
        AgingBucket::NotDue
    } else if days <= 7 {
        AgingBucket::Days1To7
    } else if days <= 14 {
        AgingBucket::Days8To14
    } else if days <= 30 {
        AgingBucket::Days15To30
    } else {
        AgingBucket::Over30Days
    }
}

/// Derives the displayed effective status of a B2B receivable so overdue invoices
/// are never masked as `OPEN` when `due_date < today`.
pub fn derive_receivable_effective_status(
    db_status: &str,
    due_date: NaiveDate,
    balance_due: Decimal,
    today: NaiveDate,
) -> &'static str {
    match db_status.trim().to_ascii_uppercase().as_str() {
        "PAID" => "PAID",
        "WRITTEN_OFF" => "WRITTEN_OFF",
        "PARTIAL" if balance_due > Decimal::ZERO && due_date < today => "OVERDUE",
        "PARTIAL" => "PARTIAL",
        "OPEN" if balance_due > Decimal::ZERO && due_date < today => "OVERDUE",
        "OVERDUE" if balance_due <= Decimal::ZERO => "PAID",
        "OVERDUE" => "OVERDUE",
        _ => "OPEN",
    }
}

/// Validates payment amount against remaining balance for both AP and AR.
pub fn validate_settlement_amount(amount: Decimal, balance_due: Decimal) -> Result<Decimal, CoreError> {
    if amount <= Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Nominal pembayaran wajib lebih besar dari 0".to_owned(),
        ));
    }
    let clean_amt = round_scale4(amount);
    let clean_bal = round_scale4(balance_due.max(Decimal::ZERO));
    if clean_amt > clean_bal {
        return Err(CoreError::InvalidInput(
            "Nominal pembayaran melebihi sisa tagihan".to_owned(),
        ));
    }
    Ok(clean_amt)
}

/// Validates that a reversal reason is meaningful and non-empty.
pub fn validate_reversal_reason(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.chars().count() < 5 {
        return Err(CoreError::InvalidInput(
            "Alasan pembalikan/hapus buku minimal 5 karakter".to_owned(),
        ));
    }
    if trimmed.chars().count() > 500 {
        return Err(CoreError::InvalidInput(
            "Alasan pembalikan/hapus buku maksimal 500 karakter".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

#[derive(Debug, Clone, Copy)]
pub struct InstallmentLedgerPoint {
    pub signed_amount: Decimal,
    pub paid_at: DateTime<Utc>,
    pub is_reversal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallmentSnapshot {
    pub cumulative_paid_after: Decimal,
    pub remaining_after: Decimal,
    pub status_after: &'static str,
}

/// Computes chronological running balance snapshots for AP/AR installments
/// so historical rows display exact post-payment state (not current PO/AR state).
/// Input slice must be ordered oldest -> newest (`paid_at ASC, created_at ASC`).
pub fn compute_installment_snapshots(
    total_amount: Decimal,
    points: &[InstallmentLedgerPoint],
    unpaid_label: &'static str,
    partial_label: &'static str,
    paid_label: &'static str,
) -> Vec<InstallmentSnapshot> {
    let total = round_scale4(total_amount.max(Decimal::ZERO));
    let mut cumulative = Decimal::ZERO;
    let mut out = Vec::with_capacity(points.len());
    for pt in points {
        cumulative = round_scale4((cumulative + pt.signed_amount).max(Decimal::ZERO));
        let rem = round_scale4((total - cumulative).max(Decimal::ZERO));
        let status_after = if rem == Decimal::ZERO && total > Decimal::ZERO {
            paid_label
        } else if cumulative > Decimal::ZERO {
            partial_label
        } else {
            unpaid_label
        };
        out.push(InstallmentSnapshot {
            cumulative_paid_after: cumulative,
            remaining_after: rem,
            status_after,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn classifies_aging_buckets_accurately() {
        let today = d(2027, 1, 2);
        assert_eq!(classify_aging_bucket(None, today), AgingBucket::NotDue);
        assert_eq!(classify_aging_bucket(Some(d(2027, 1, 5)), today), AgingBucket::NotDue);
        assert_eq!(classify_aging_bucket(Some(d(2027, 1, 2)), today), AgingBucket::NotDue);
        assert_eq!(classify_aging_bucket(Some(d(2026, 12, 29)), today), AgingBucket::Days1To7);
        assert_eq!(classify_aging_bucket(Some(d(2026, 12, 26)), today), AgingBucket::Days1To7);
        assert_eq!(classify_aging_bucket(Some(d(2026, 12, 25)), today), AgingBucket::Days8To14);
        assert_eq!(classify_aging_bucket(Some(d(2026, 12, 18)), today), AgingBucket::Days15To30);
        assert_eq!(classify_aging_bucket(Some(d(2026, 12, 1)), today), AgingBucket::Over30Days);
    }

    #[test]
    fn validates_settlement_and_reversal_reason() {
        assert_eq!(
            validate_settlement_amount(Decimal::from(50_000), Decimal::from(82_150)).unwrap(),
            Decimal::from(50_000)
        );
        assert!(validate_settlement_amount(Decimal::ZERO, Decimal::from(100)).is_err());
        assert!(validate_settlement_amount(Decimal::from(-10), Decimal::from(100)).is_err());
        assert!(validate_settlement_amount(Decimal::from(101), Decimal::from(100)).is_err());
        assert!(validate_reversal_reason("no").is_err());
        assert_eq!(validate_reversal_reason("  Salah input nominal  ").unwrap(), "Salah input nominal");
    }

    #[test]
    fn derives_effective_receivable_status() {
        let today = d(2027, 1, 2);
        assert_eq!(
            derive_receivable_effective_status("OPEN", d(2026, 12, 30), Decimal::from(1000), today),
            "OVERDUE"
        );
        assert_eq!(
            derive_receivable_effective_status("PARTIAL", d(2026, 12, 30), Decimal::from(500), today),
            "OVERDUE"
        );
        assert_eq!(
            derive_receivable_effective_status("OPEN", d(2027, 1, 10), Decimal::from(1000), today),
            "OPEN"
        );
        assert_eq!(
            derive_receivable_effective_status("PAID", d(2026, 12, 1), Decimal::ZERO, today),
            "PAID"
        );
        assert_eq!(
            derive_receivable_effective_status("WRITTEN_OFF", d(2026, 12, 1), Decimal::from(500), today),
            "WRITTEN_OFF"
        );
    }

    #[test]
    fn computes_chronological_installment_running_balances_with_reversal() {
        let now = DateTime::UNIX_EPOCH;
        let snaps = compute_installment_snapshots(
            Decimal::from(100_000),
            &[
                InstallmentLedgerPoint { signed_amount: Decimal::from(40_000), paid_at: now, is_reversal: false },
                InstallmentLedgerPoint { signed_amount: Decimal::from(60_000), paid_at: now, is_reversal: false },
                InstallmentLedgerPoint { signed_amount: Decimal::from(-60_000), paid_at: now, is_reversal: true },
            ],
            "TEMPO",
            "PARTIAL",
            "LUNAS",
        );
        assert_eq!(snaps[0].remaining_after, Decimal::from(60_000));
        assert_eq!(snaps[0].status_after, "PARTIAL");
        assert_eq!(snaps[1].remaining_after, Decimal::ZERO);
        assert_eq!(snaps[1].status_after, "LUNAS");
        assert_eq!(snaps[2].remaining_after, Decimal::from(60_000));
        assert_eq!(snaps[2].status_after, "PARTIAL");
    }
}
