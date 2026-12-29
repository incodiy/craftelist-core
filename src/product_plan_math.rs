//! Pure math helpers for Product Studio pack pricing, substitution ratios,
//! and 1-level `SUB_RECIPE` batch cost rollups (`PRD-F-04`, `PRD-F-05`).

use rust_decimal::Decimal;

use crate::error::CoreError;
use crate::hpp::ComponentKind;
use crate::money::{ensure_non_negative, ensure_positive, round_scale4, safe_div};
use crate::product_plan_types::PlanLineInput;

/// Computes exact cost per base unit (`pack_price / pack_size_base_qty`, rounded to 4 dp).
pub fn compute_unit_cost_from_pack(
    pack_price: Decimal,
    pack_size_base_qty: Decimal,
) -> Result<Decimal, CoreError> {
    ensure_non_negative(pack_price, "pack_price")?;
    ensure_positive(pack_size_base_qty, "pack_size_base_qty")?;
    Ok(round_scale4(safe_div(
        pack_price,
        pack_size_base_qty,
        "unit_cost_from_pack",
    )?))
}

/// Adjusts a sibling unit cost into target-item-equivalent cost using M:N substitution ratios.
///
/// Meaning: `sibling_ratio` units of sibling replace `target_ratio` units of target item.
/// Example: `0.8` g oil replaces `1.0` g butter -> oil effective cost = `oil_cost * 0.8 / 1.0`.
pub fn apply_substitution_ratio(
    sibling_unit_cost: Decimal,
    sibling_ratio: Decimal,
    target_ratio: Decimal,
) -> Result<Decimal, CoreError> {
    ensure_non_negative(sibling_unit_cost, "sibling_unit_cost")?;
    ensure_positive(sibling_ratio, "sibling_ratio")?;
    ensure_positive(target_ratio, "target_ratio")?;
    Ok(round_scale4((sibling_unit_cost * sibling_ratio) / target_ratio))
}

/// Computes the exact batch cost of a single `PlanLineInput`, expanding 1-level `SUB_RECIPE` lines.
pub fn compute_plan_line_batch_cost(line: &PlanLineInput, active_mult: Decimal) -> Decimal {
    let line_mult = if line.scale_with_multiplier {
        active_mult
    } else {
        Decimal::ONE
    };
    let total_qty = line.qty_per_recipe * line_mult;
    if line.kind == ComponentKind::SubRecipe {
        if let Some(spec) = &line.sub_recipe {
            let loss = line.sub_recipe_bake_loss_pct.unwrap_or(Decimal::ZERO);
            let factor = Decimal::ONE - (loss / Decimal::from(100));
            let eff_yield = if factor > Decimal::ZERO && loss > Decimal::ZERO {
                spec.yield_qty * factor
            } else {
                spec.yield_qty
            };
            if eff_yield > Decimal::ZERO {
                let sub_factor = total_qty / eff_yield;
                let mut total = Decimal::ZERO;
                for child in &spec.lines {
                    let c_mult = if child.scale_with_multiplier {
                        sub_factor
                    } else {
                        Decimal::ONE
                    };
                    let c_cost = child.unit_cost.unwrap_or(Decimal::ZERO);
                    total += child.qty_per_recipe * c_mult * c_cost;
                }
                return total;
            }
        }
    }
    line.active_unit_cost * total_qty
}
