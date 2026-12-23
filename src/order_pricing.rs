use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::round_scale4;

/// Inputs for server-authoritative order pricing (`ADR-002`, `ADR-017`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OrderPricingInput {
    pub subtotal: Decimal,
    pub delivery_fee: Decimal,
    pub tax_enabled: bool,
    pub tax_rate_pct: Decimal,
    pub service_charge_pct: Decimal,
}

/// Deterministic, rounded-to-4dp totals shared by POS and Public Storefront.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderPricingResult {
    pub subtotal_amount: Decimal,
    pub service_charge_amount: Decimal,
    pub tax_amount: Decimal,
    pub delivery_fee_amount: Decimal,
    pub total_amount: Decimal,
}

/// Computes canonical order totals using exact `rust_decimal` arithmetic.
///
/// Rule: service charge applies to subtotal; when tax is enabled, tax applies
/// to `(subtotal + service_charge)` consistently across all channels.
pub fn compute_order_totals(input: OrderPricingInput) -> OrderPricingResult {
    let hundred = Decimal::from(100);
    let subtotal_amount = round_scale4(input.subtotal.max(Decimal::ZERO));
    let delivery_fee_amount = round_scale4(input.delivery_fee.max(Decimal::ZERO));
    let service_charge_amount =
        round_scale4(subtotal_amount * input.service_charge_pct.max(Decimal::ZERO) / hundred);
    let tax_amount = if input.tax_enabled {
        round_scale4(
            (subtotal_amount + service_charge_amount) * input.tax_rate_pct.max(Decimal::ZERO)
                / hundred,
        )
    } else {
        Decimal::ZERO
    };
    let total_amount =
        round_scale4(subtotal_amount + service_charge_amount + tax_amount + delivery_fee_amount);

    OrderPricingResult {
        subtotal_amount,
        service_charge_amount,
        tax_amount,
        delivery_fee_amount,
        total_amount,
    }
}
