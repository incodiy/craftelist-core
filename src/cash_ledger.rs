//! Pure domain rules for Cash Ledger (`PRD-F-13`, `SP-07`) — zero I/O.
//!
//! Guarantees strict `BISNIS`/`PRIBADI` isolation, blocks illegal
//! `(allocation, direction, entry_kind)` tuples, and prevents manual creation
//! of system-linked entry kinds that would double-count P&L.

use rust_decimal::Decimal;

use crate::CoreError;

pub const ALL_CASH_ENTRY_KINDS: &[&str] = &[
    "OPERATIONAL_EXPENSE",
    "OWNER_DRAW",
    "PO_DEPOSIT_LIABILITY",
    "ORDER_REVENUE",
    "DP_FORFEIT_OTHER_INCOME",
    "SUPPLIER_PAYMENT",
    "REFUND_OUT",
    "CAPITAL_INJECTION",
    "CAPEX_OUT",
    "EMPLOYEE_CASH_ADVANCE",
    "PAYROLL_EXPENSE",
    "AR_PAYMENT",
];

pub const MANUAL_CASH_ENTRY_KINDS: &[&str] = &[
    "OPERATIONAL_EXPENSE",
    "OWNER_DRAW",
    "CAPITAL_INJECTION",
    "PO_DEPOSIT_LIABILITY",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CashEntryRule {
    pub entry_kind: &'static str,
    pub allocation: &'static str,
    pub normal_direction: &'static str,
    pub is_manual_allowed: bool,
    pub affects_pnl_opex: bool,
    pub affects_pnl_payroll: bool,
    pub source_module_hint: &'static str,
}

pub fn lookup_cash_entry_rule(entry_kind: &str) -> Option<CashEntryRule> {
    match entry_kind.trim().to_ascii_uppercase().as_str() {
        "OPERATIONAL_EXPENSE" => Some(CashEntryRule {
            entry_kind: "OPERATIONAL_EXPENSE",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: true,
            affects_pnl_opex: true,
            affects_pnl_payroll: false,
            source_module_hint: "manual",
        }),
        "OWNER_DRAW" => Some(CashEntryRule {
            entry_kind: "OWNER_DRAW",
            allocation: "PRIBADI",
            normal_direction: "OUT",
            is_manual_allowed: true,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "manual",
        }),
        "CAPITAL_INJECTION" => Some(CashEntryRule {
            entry_kind: "CAPITAL_INJECTION",
            allocation: "BISNIS",
            normal_direction: "IN",
            is_manual_allowed: true,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "manual",
        }),
        "PO_DEPOSIT_LIABILITY" => Some(CashEntryRule {
            entry_kind: "PO_DEPOSIT_LIABILITY",
            allocation: "BISNIS",
            normal_direction: "IN",
            is_manual_allowed: true,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "manual",
        }),
        "SUPPLIER_PAYMENT" => Some(CashEntryRule {
            entry_kind: "SUPPLIER_PAYMENT",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Pembelian & Utang Supplier (/inventory)",
        }),
        "CAPEX_OUT" => Some(CashEntryRule {
            entry_kind: "CAPEX_OUT",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "CapEx & ROI (/finance/capex)",
        }),
        "PAYROLL_EXPENSE" => Some(CashEntryRule {
            entry_kind: "PAYROLL_EXPENSE",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: true,
            source_module_hint: "Kasbon & Payroll (/hr/payroll)",
        }),
        "EMPLOYEE_CASH_ADVANCE" => Some(CashEntryRule {
            entry_kind: "EMPLOYEE_CASH_ADVANCE",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Kasbon & Payroll (/hr/payroll)",
        }),
        "ORDER_REVENUE" => Some(CashEntryRule {
            entry_kind: "ORDER_REVENUE",
            allocation: "BISNIS",
            normal_direction: "IN",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Pesanan & POS (/orders)",
        }),
        "AR_PAYMENT" => Some(CashEntryRule {
            entry_kind: "AR_PAYMENT",
            allocation: "BISNIS",
            normal_direction: "IN",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Utang & Piutang (/finance/payables-ar)",
        }),
        "REFUND_OUT" => Some(CashEntryRule {
            entry_kind: "REFUND_OUT",
            allocation: "BISNIS",
            normal_direction: "OUT",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Pesanan & Void/Refund (/orders)",
        }),
        "DP_FORFEIT_OTHER_INCOME" => Some(CashEntryRule {
            entry_kind: "DP_FORFEIT_OTHER_INCOME",
            allocation: "BISNIS",
            normal_direction: "IN",
            is_manual_allowed: false,
            affects_pnl_opex: false,
            affects_pnl_payroll: false,
            source_module_hint: "Pesanan & Void/Refund (/orders)",
        }),
        _ => None,
    }
}

/// Validates a manual cash ledger submission (`POST /api/v1/finance/cash-ledger`).
pub fn validate_manual_cash_entry(
    allocation: &str,
    direction: &str,
    entry_kind: &str,
    amount: Decimal,
) -> Result<CashEntryRule, CoreError> {
    let alloc = allocation.trim().to_ascii_uppercase();
    if alloc != "BISNIS" && alloc != "PRIBADI" {
        return Err(CoreError::InvalidInput(
            "Alokasi kas wajib dipilih: BISNIS atau PRIBADI (SP-07)".to_owned(),
        ));
    }
    let dir = direction.trim().to_ascii_uppercase();
    if dir != "IN" && dir != "OUT" {
        return Err(CoreError::InvalidInput(
            "Arah arus kas harus IN atau OUT".to_owned(),
        ));
    }
    if amount <= Decimal::ZERO {
        return Err(CoreError::InvalidInput(
            "Nominal kas wajib lebih besar dari 0".to_owned(),
        ));
    }
    let rule = lookup_cash_entry_rule(entry_kind).ok_or_else(|| {
        CoreError::InvalidInput("Jenis entri kas tidak valid".to_owned())
    })?;
    if !rule.is_manual_allowed {
        return Err(CoreError::InvalidInput(format!(
            "Jenis entri {} dikelola otomatis oleh modul {} dan tidak dapat dicatat manual untuk mencegah pencatatan ganda",
            rule.entry_kind, rule.source_module_hint
        )));
    }
    if alloc != rule.allocation {
        return Err(CoreError::InvalidInput(format!(
            "Jenis entri {} wajib memakai alokasi {} (bukan {})",
            rule.entry_kind, rule.allocation, alloc
        )));
    }
    if dir != rule.normal_direction {
        return Err(CoreError::InvalidInput(format!(
            "Jenis entri {} wajib berarah {} (gunakan fitur Balik Entri untuk koreksi)",
            rule.entry_kind, rule.normal_direction
        )));
    }
    Ok(rule)
}

/// Computes the opposite direction for an append-only reversal entry.
pub fn invert_cash_direction(direction: &str) -> Result<&'static str, CoreError> {
    match direction.trim().to_ascii_uppercase().as_str() {
        "IN" => Ok("OUT"),
        "OUT" => Ok("IN"),
        _ => Err(CoreError::InvalidInput(
            "Arah arus kas harus IN atau OUT".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_manual_matrix_and_blocks_system_kinds() {
        assert_eq!(ALL_CASH_ENTRY_KINDS.len(), 12);
        assert_eq!(MANUAL_CASH_ENTRY_KINDS.len(), 4);

        let r = validate_manual_cash_entry(
            "BISNIS",
            "OUT",
            "OPERATIONAL_EXPENSE",
            Decimal::from(150_000),
        )
        .unwrap();
        assert!(r.affects_pnl_opex);
        assert!(!r.affects_pnl_payroll);

        let draw = validate_manual_cash_entry(
            "PRIBADI",
            "OUT",
            "OWNER_DRAW",
            Decimal::from(50_000),
        )
        .unwrap();
        assert!(!draw.affects_pnl_opex);

        assert!(validate_manual_cash_entry(
            "BISNIS",
            "IN",
            "CAPITAL_INJECTION",
            Decimal::from(1_000_000),
        )
        .is_ok());
        assert!(validate_manual_cash_entry(
            "BISNIS",
            "IN",
            "PO_DEPOSIT_LIABILITY",
            Decimal::from(100_000),
        )
        .is_ok());

        // Illegal matrix combos
        assert!(validate_manual_cash_entry(
            "PRIBADI",
            "IN",
            "OPERATIONAL_EXPENSE",
            Decimal::from(10_000),
        )
        .is_err());
        assert!(validate_manual_cash_entry(
            "BISNIS",
            "OUT",
            "CAPITAL_INJECTION",
            Decimal::from(10_000),
        )
        .is_err());
        assert!(validate_manual_cash_entry(
            "BISNIS",
            "IN",
            "OPERATIONAL_EXPENSE",
            Decimal::from(10_000),
        )
        .is_err());
        assert!(validate_manual_cash_entry(
            "BISNIS",
            "OUT",
            "OWNER_DRAW",
            Decimal::from(10_000),
        )
        .is_err());

        // System-linked kinds must be rejected on manual entry
        for kind in [
            "PAYROLL_EXPENSE",
            "SUPPLIER_PAYMENT",
            "CAPEX_OUT",
            "EMPLOYEE_CASH_ADVANCE",
            "ORDER_REVENUE",
            "REFUND_OUT",
            "DP_FORFEIT_OTHER_INCOME",
        ] {
            assert!(
                validate_manual_cash_entry("BISNIS", "OUT", kind, Decimal::from(10_000)).is_err(),
                "expected {kind} to be blocked"
            );
        }

        // Amount & unknown validations
        assert!(validate_manual_cash_entry("BISNIS", "OUT", "OPERATIONAL_EXPENSE", Decimal::ZERO).is_err());
        assert!(validate_manual_cash_entry("OTHER", "OUT", "OPERATIONAL_EXPENSE", Decimal::from(10)).is_err());
        assert_eq!(invert_cash_direction("IN").unwrap(), "OUT");
        assert_eq!(invert_cash_direction("OUT").unwrap(), "IN");
    }
}
