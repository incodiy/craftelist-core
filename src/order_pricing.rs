use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::round_scale4;

/// Promotion calculation types (`PRD-F-22`, matches DB enum `promo_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromoKind {
    Percent,
    FixedAmount,
    Bundle,
}

/// Inputs for pure-Rust promo discount computation (`PRD-F-22`, `ADR-002`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PromoRuleInput {
    pub kind: PromoKind,
    pub discount_value: Decimal,
    pub min_order_amount: Decimal,
    pub total_item_qty: Decimal,
    #[serde(default)]
    pub max_discount_amount: Option<Decimal>,
    #[serde(default)]
    pub bundle_min_qty: Option<Decimal>,
}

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
    pub discount_amount: Decimal,
    pub service_charge_amount: Decimal,
    pub tax_amount: Decimal,
    pub delivery_fee_amount: Decimal,
    pub total_amount: Decimal,
}

/// Computes exact promo discount clamped to `[0, subtotal]` using `rust_decimal`.
///
/// - `Percent`: `min(subtotal * clamp(discount_value, 0..=100) / 100, max_discount_amount)`
/// - `FixedAmount`: `min(discount_value, subtotal)`
/// - `Bundle`: requires `total_item_qty >= bundle_min_qty` (default `2`); applies `min(discount_value, subtotal)`
///
/// Returns `Decimal::ZERO` if `subtotal < min_order_amount` or bundle qty `< bundle_min_qty`.
pub fn compute_promo_discount(subtotal: Decimal, rule: PromoRuleInput) -> Decimal {
    let sub = round_scale4(subtotal.max(Decimal::ZERO));
    let min_ord = round_scale4(rule.min_order_amount.max(Decimal::ZERO));
    if sub <= Decimal::ZERO || sub < min_ord {
        return Decimal::ZERO;
    }
    let val = rule.discount_value.max(Decimal::ZERO);
    let raw = match rule.kind {
        PromoKind::Percent => {
            let hundred = Decimal::from(100);
            let pct = val.min(hundred);
            let calc = round_scale4(sub * pct / hundred);
            match rule.max_discount_amount {
                Some(cap) if cap > Decimal::ZERO => calc.min(round_scale4(cap)),
                _ => calc,
            }
        }
        PromoKind::FixedAmount => round_scale4(val),
        PromoKind::Bundle => {
            let min_qty = rule
                .bundle_min_qty
                .filter(|q| *q >= Decimal::from(2))
                .unwrap_or_else(|| Decimal::from(2));
            if rule.total_item_qty < min_qty {
                return Decimal::ZERO;
            }
            round_scale4(val)
        }
    };
    round_scale4(raw.min(sub).max(Decimal::ZERO))
}

/// Computes canonical order totals using exact `rust_decimal` arithmetic with an explicit discount.
///
/// Rule: discount reduces subtotal first (clamped to `[0, subtotal]`); service charge applies to
/// discounted subtotal; when tax is enabled, tax applies to `(discounted_subtotal + service_charge)`.
pub fn compute_order_totals_with_discount(
    input: OrderPricingInput,
    discount: Decimal,
) -> OrderPricingResult {
    let hundred = Decimal::from(100);
    let subtotal_amount = round_scale4(input.subtotal.max(Decimal::ZERO));
    let discount_amount = round_scale4(discount.max(Decimal::ZERO).min(subtotal_amount));
    let net_subtotal = round_scale4((subtotal_amount - discount_amount).max(Decimal::ZERO));
    let delivery_fee_amount = round_scale4(input.delivery_fee.max(Decimal::ZERO));
    let service_charge_amount =
        round_scale4(net_subtotal * input.service_charge_pct.max(Decimal::ZERO) / hundred);
    let tax_amount = if input.tax_enabled {
        round_scale4(
            (net_subtotal + service_charge_amount) * input.tax_rate_pct.max(Decimal::ZERO)
                / hundred,
        )
    } else {
        Decimal::ZERO
    };
    let total_amount =
        round_scale4(net_subtotal + service_charge_amount + tax_amount + delivery_fee_amount);

    OrderPricingResult {
        subtotal_amount,
        discount_amount,
        service_charge_amount,
        tax_amount,
        delivery_fee_amount,
        total_amount,
    }
}

/// Backward-compatible helper for zero-discount order totals.
pub fn compute_order_totals(input: OrderPricingInput) -> OrderPricingResult {
    compute_order_totals_with_discount(input, Decimal::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: i64) -> Decimal {
        Decimal::from(n)
    }

    #[test]
    fn percent_discount_with_service_and_pb1_tax() {
        let disc = compute_promo_discount(
            d(100_000),
            PromoRuleInput {
                kind: PromoKind::Percent,
                discount_value: d(10),
                min_order_amount: d(50_000),
                total_item_qty: d(2),
                max_discount_amount: None,
                bundle_min_qty: None,
            },
        );
        assert_eq!(disc, round_scale4(d(10_000)));

        let res = compute_order_totals_with_discount(
            OrderPricingInput {
                subtotal: d(100_000),
                delivery_fee: d(15_000),
                tax_enabled: true,
                tax_rate_pct: d(10),
                service_charge_pct: d(5),
            },
            disc,
        );
        // Net subtotal = 90_000; service 5% = 4_500; tax 10% of 94_500 = 9_450; total = 118_950
        assert_eq!(res.discount_amount, round_scale4(d(10_000)));
        assert_eq!(res.service_charge_amount, round_scale4(d(4_500)));
        assert_eq!(res.tax_amount, round_scale4(d(9_450)));
        assert_eq!(res.total_amount, round_scale4(d(118_950)));
    }

    #[test]
    fn bundle_requires_two_items_and_clamps_fixed_discount() {
        let too_few = compute_promo_discount(
            d(120_000),
            PromoRuleInput {
                kind: PromoKind::Bundle,
                discount_value: d(12_000),
                min_order_amount: d(80_000),
                total_item_qty: d(1),
                max_discount_amount: None,
                bundle_min_qty: None,
            },
        );
        assert_eq!(too_few, Decimal::ZERO);

        let clamped = compute_promo_discount(
            d(10_000),
            PromoRuleInput {
                kind: PromoKind::FixedAmount,
                discount_value: d(25_000),
                min_order_amount: Decimal::ZERO,
                total_item_qty: d(1),
                max_discount_amount: None,
                bundle_min_qty: None,
            },
        );
        assert_eq!(clamped, round_scale4(d(10_000)));
    }

    #[test]
    fn percent_cap_and_custom_bundle_min_qty() {
        let capped_pct = compute_promo_discount(
            d(200_000),
            PromoRuleInput {
                kind: PromoKind::Percent,
                discount_value: d(25),
                min_order_amount: d(50_000),
                total_item_qty: d(2),
                max_discount_amount: Some(d(25_000)),
                bundle_min_qty: None,
            },
        );
        assert_eq!(capped_pct, round_scale4(d(25_000)));

        let bundle_miss = compute_promo_discount(
            d(150_000),
            PromoRuleInput {
                kind: PromoKind::Bundle,
                discount_value: d(20_000),
                min_order_amount: d(50_000),
                total_item_qty: d(2),
                max_discount_amount: None,
                bundle_min_qty: Some(d(3)),
            },
        );
        assert_eq!(bundle_miss, Decimal::ZERO);

        let bundle_hit = compute_promo_discount(
            d(150_000),
            PromoRuleInput {
                kind: PromoKind::Bundle,
                discount_value: d(20_000),
                min_order_amount: d(50_000),
                total_item_qty: d(3),
                max_discount_amount: None,
                bundle_min_qty: Some(d(3)),
            },
        );
        assert_eq!(bundle_hit, round_scale4(d(20_000)));
    }
}
