//! Pure server-authoritative Product Studio / R&D planning engine (`PRD-F-05`, `ADR-009`).
//!
//! Strictly reuses `hpp::simulate_hpp` and `gateway_fee::calculate_channel_fee` with
//! `rust_decimal` precision (zero floating-point math, zero duplicated formulas).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::gateway_fee::{calculate_channel_fee, ChannelFeeInput, FeeBearer, FeeCalcMode};
use crate::hpp::{
    simulate_hpp, ComponentKind, ExpandedLineResult, HppSimulationRequest, OverheadPercentages,
    RecipeLineInput, SubRecipeSpec,
};
use crate::money::{ensure_non_negative, ensure_positive, round_idr_unit, round_scale4, safe_div};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CostSourceKind {
    Override,
    SelectedQuote,
    PreferredSupplierQuote,
    Reference,
    SubRecipeExpanded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanCandidatePrice {
    pub source_label: String,
    pub supplier_name: Option<String>,
    pub item_code: String,
    pub item_name: String,
    pub unit_cost: Decimal,
    pub moq_pack_qty: Option<Decimal>,
    pub is_substitution: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanLineInput {
    pub item_code: String,
    pub item_name: String,
    pub kind: ComponentKind,
    pub qty_per_recipe: Decimal,
    pub weight_grams_per_unit: Decimal,
    pub weight_is_estimated: bool,
    pub scale_with_multiplier: bool,
    pub sub_recipe: Option<SubRecipeSpec>,
    pub sub_recipe_bake_loss_pct: Option<Decimal>,
    pub active_unit_cost: Decimal,
    pub active_source: CostSourceKind,
    pub candidates: Vec<PlanCandidatePrice>,
    pub missing_cost_reason: Option<String>,
    pub inactive_selected_quote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanChannelRuleInput {
    pub provider: String,
    pub channel_code: String,
    pub label: String,
    pub fee_mode: FeeCalcMode,
    pub flat_fee_amount: Decimal,
    pub percent_fee_rate: Decimal,
    pub include_ppn: bool,
    pub tax_rate_percent: Decimal,
    pub bearer: FeeBearer,
    pub split_merchant_pct: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanSimulationInput {
    pub sku_code: String,
    pub default_recipe_multiplier: Decimal,
    pub default_yield_qty: Decimal,
    pub bake_loss_pct: Decimal,
    pub selling_price_low: Decimal,
    pub selling_price_high: Decimal,
    pub overheads: OverheadPercentages,
    pub avg_order_qty: i32,
    pub lines: Vec<PlanLineInput>,
    pub skipped_candidate_warnings: Vec<String>,
    pub channels: Vec<PlanChannelRuleInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCostDriver {
    pub item_code: String,
    pub item_name: String,
    pub batch_cost: Decimal,
    pub share_pct: Decimal,
    pub cheapest_unit_cost: Decimal,
    pub potential_saving_batch: Decimal,
    pub cheapest_label: Option<String>,
    pub cheapest_moq_pack_qty: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanChannelPreview {
    pub provider: String,
    pub channel_code: String,
    pub label: String,
    pub bearer: FeeBearer,
    pub avg_order_qty: i32,
    pub fee_per_order: Decimal,
    pub fee_per_unit_merchant: Decimal,
    pub net_profit_unit_low_after_fee: Decimal,
    pub net_profit_unit_high_after_fee: Decimal,
    pub net_margin_pct_low_after_fee: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanSimulationOutput {
    pub sku_code: String,
    pub active_recipe_multiplier: Decimal,
    pub effective_yield_qty: Decimal,
    pub ingredients_subtotal: Decimal,
    pub packaging_subtotal: Decimal,
    pub direct_cogs_batch: Decimal,
    pub labor_low: Decimal,
    pub labor_high: Decimal,
    pub ops_low: Decimal,
    pub ops_high: Decimal,
    pub risk_cost: Decimal,
    pub active_hpp_batch_low: Decimal,
    pub active_hpp_batch_high: Decimal,
    pub active_hpp_unit_low: Decimal,
    pub active_hpp_unit_high: Decimal,
    pub active_hpp_unit_low_rounded: Decimal,
    pub active_hpp_unit_high_rounded: Decimal,
    pub best_case_material_batch: Decimal,
    pub worst_case_material_batch: Decimal,
    pub best_case_hpp_unit_low: Decimal,
    pub worst_case_hpp_unit_high: Decimal,
    pub recommended_price_unit_low: Decimal,
    pub recommended_price_unit_high: Decimal,
    pub benchmark_price_unit: Decimal,
    pub benchmark_margin_pct: Decimal,
    pub selling_price_low: Decimal,
    pub selling_price_high: Decimal,
    pub price_not_set: bool,
    pub net_profit_unit_low: Decimal,
    pub net_profit_unit_high: Decimal,
    pub net_profit_batch_low: Decimal,
    pub net_profit_batch_high: Decimal,
    pub net_margin_pct_low: Decimal,
    pub net_margin_pct_high: Decimal,
    pub take_home_batch_low: Decimal,
    pub take_home_unit_low_rounded: Decimal,
    pub is_margin_erosion: bool,
    pub raw_weight_batch_grams: Decimal,
    pub baked_weight_batch_grams: Decimal,
    pub net_weight_grams_per_unit: Decimal,
    pub cost_per_100g_active: Decimal,
    pub estimated_weight_items: Vec<String>,
    pub missing_cost_warnings: Vec<String>,
    pub skipped_candidate_warnings: Vec<String>,
    pub inactive_quote_items: Vec<String>,
    pub cost_drivers: Vec<PlanCostDriver>,
    pub channel_previews: Vec<PlanChannelPreview>,
    pub expanded_lines: Vec<ExpandedLineResult>,
}

/// Resolves edible grams per base unit with honest `is_estimated` flag (packaging = `(0, false)`).
pub fn resolve_weight_grams_per_unit(
    explicit_grams: Option<Decimal>,
    unit_code: &str,
    is_packaging: bool,
) -> (Decimal, bool) {
    if is_packaging {
        return (Decimal::ZERO, false);
    }
    if let Some(g) = explicit_grams {
        if g > Decimal::ZERO {
            return (g, false);
        }
    }
    match unit_code.trim().to_ascii_lowercase().as_str() {
        "kg" | "l" | "liter" => (Decimal::from(1000), false),
        "gr" | "g" | "gram" | "ml" => (Decimal::ONE, false),
        "butir" | "btr" => (Decimal::from(50), true),
        _ => (Decimal::ONE, true),
    }
}

/// Selects cost precedence: override > active selected quote > preferred quote > reference.
pub fn resolve_plan_line_unit_cost(
    override_cost: Option<Decimal>,
    selected_quote_active: Option<Decimal>,
    preferred_quote_active: Option<Decimal>,
    reference_cost: Decimal,
) -> (Decimal, CostSourceKind) {
    if let Some(c) = override_cost {
        return (c, CostSourceKind::Override);
    }
    if let Some(c) = selected_quote_active {
        return (c, CostSourceKind::SelectedQuote);
    }
    if let Some(c) = preferred_quote_active {
        return (c, CostSourceKind::PreferredSupplierQuote);
    }
    (reference_cost, CostSourceKind::Reference)
}

fn build_variant_line(line: &PlanLineInput, cost_override: Option<Decimal>) -> RecipeLineInput {
    let unit_cost = if line.kind == ComponentKind::SubRecipe {
        None
    } else {
        Some(cost_override.unwrap_or(line.active_unit_cost))
    };
    let sub_recipe = line.sub_recipe.as_ref().map(|spec| {
        let loss = line.sub_recipe_bake_loss_pct.unwrap_or(Decimal::ZERO);
        let factor = Decimal::ONE - (loss / Decimal::from(100));
        let eff_yield = if factor > Decimal::ZERO && loss > Decimal::ZERO {
            spec.yield_qty * factor
        } else {
            spec.yield_qty
        };
        SubRecipeSpec {
            code: spec.code.clone(),
            yield_qty: eff_yield,
            lines: spec.lines.clone(),
        }
    });
    RecipeLineInput {
        item_code: line.item_code.clone(),
        item_name: line.item_name.clone(),
        kind: line.kind,
        qty_per_recipe: line.qty_per_recipe,
        unit_cost,
        package_price: None,
        package_size: None,
        weight_grams_per_unit: line.weight_grams_per_unit,
        scale_with_multiplier: line.scale_with_multiplier,
        sub_recipe,
    }
}

fn pick_extreme_cost(line: &PlanLineInput, pick_min: bool) -> (Decimal, Option<&PlanCandidatePrice>) {
    let mut best_cost = line.active_unit_cost;
    let mut best_cand: Option<&PlanCandidatePrice> = None;
    for cand in &line.candidates {
        if cand.unit_cost < Decimal::ZERO {
            continue;
        }
        let better = if pick_min {
            cand.unit_cost < best_cost
        } else {
            cand.unit_cost > best_cost
        };
        if better {
            best_cost = cand.unit_cost;
            best_cand = Some(cand);
        }
    }
    (best_cost, best_cand)
}

fn build_channel_previews(
    channels: &[PlanChannelRuleInput],
    avg_order_qty: i32,
    sell_low: Decimal,
    sell_high: Decimal,
    hpp_low: Decimal,
    hpp_high: Decimal,
) -> Result<Vec<PlanChannelPreview>, CoreError> {
    if sell_low.is_zero() && sell_high.is_zero() {
        return Ok(Vec::new());
    }
    let qty_dec = Decimal::from(avg_order_qty.max(1));
    let order_amount = sell_low * qty_dec;
    let mut out = Vec::with_capacity(channels.len());
    for ch in channels {
        let br = calculate_channel_fee(ChannelFeeInput {
            net_order_amount: order_amount,
            fee_mode: ch.fee_mode,
            flat_fee_amount: ch.flat_fee_amount,
            percent_fee_rate: ch.percent_fee_rate,
            include_ppn: ch.include_ppn,
            tax_rate_percent: ch.tax_rate_percent,
            bearer: ch.bearer,
            split_merchant_pct: ch.split_merchant_pct,
        })?;
        let fee_unit = safe_div(br.merchant_fee_amount, qty_dec, "fee_per_unit")?;
        let prof_lo = (sell_low - hpp_high) - fee_unit;
        let prof_hi = (sell_high - hpp_low) - fee_unit;
        let margin_lo = if sell_low > Decimal::ZERO {
            (prof_lo / sell_low) * Decimal::from(100)
        } else {
            Decimal::ZERO
        };
        out.push(PlanChannelPreview {
            provider: ch.provider.clone(),
            channel_code: ch.channel_code.clone(),
            label: ch.label.clone(),
            bearer: ch.bearer,
            avg_order_qty: avg_order_qty.max(1),
            fee_per_order: round_scale4(br.total_gateway_fee),
            fee_per_unit_merchant: round_scale4(fee_unit),
            net_profit_unit_low_after_fee: round_scale4(prof_lo),
            net_profit_unit_high_after_fee: round_scale4(prof_hi),
            net_margin_pct_low_after_fee: round_scale4(margin_lo),
        });
    }
    Ok(out)
}

/// Runs server-authoritative Active / Best-Case / Worst-Case plan simulation with cost drivers
/// and payment channel previews.
pub fn simulate_product_plan(input: &PlanSimulationInput) -> Result<PlanSimulationOutput, CoreError> {
    let hundred = Decimal::from(100);
    ensure_non_negative(input.bake_loss_pct, "bake_loss_pct")?;
    if input.bake_loss_pct >= hundred {
        return Err(CoreError::InvalidInput(
            "'bake_loss_pct' must be strictly less than 100".to_owned(),
        ));
    }
    ensure_positive(input.default_recipe_multiplier, "default_recipe_multiplier")?;
    ensure_positive(input.default_yield_qty, "default_yield_qty")?;
    ensure_non_negative(input.selling_price_low, "selling_price_low")?;
    ensure_non_negative(input.selling_price_high, "selling_price_high")?;
    if input.selling_price_high < input.selling_price_low {
        return Err(CoreError::InvalidInput(
            "'selling_price_high' must be greater than or equal to 'selling_price_low'".to_owned(),
        ));
    }
    if input.lines.is_empty() {
        return Err(CoreError::InvalidInput(
            "Plan must contain at least one ingredient line".to_owned(),
        ));
    }

    let mut active_lines = Vec::with_capacity(input.lines.len());
    let mut best_lines = Vec::with_capacity(input.lines.len());
    let mut worst_lines = Vec::with_capacity(input.lines.len());
    let mut estimated_weight_items = Vec::new();
    let mut missing_cost_warnings = Vec::new();
    let mut inactive_quote_items = Vec::new();

    for line in &input.lines {
        if line.weight_is_estimated && line.kind != ComponentKind::Packaging {
            estimated_weight_items.push(line.item_code.clone());
        }
        if line.inactive_selected_quote {
            inactive_quote_items.push(line.item_code.clone());
        }
        if let Some(reason) = &line.missing_cost_reason {
            missing_cost_warnings.push(format!("{}: {}", line.item_code, reason));
        } else if line.kind != ComponentKind::SubRecipe && line.active_unit_cost.is_zero() {
            missing_cost_warnings.push(format!(
                "{}: biaya bahan Rp 0 (lengkapi harga referensi atau penawaran supplier)",
                line.item_code
            ));
        }
        let (min_c, _) = pick_extreme_cost(line, true);
        let (max_c, _) = pick_extreme_cost(line, false);
        active_lines.push(build_variant_line(line, None));
        best_lines.push(build_variant_line(line, Some(min_c)));
        worst_lines.push(build_variant_line(line, Some(max_c)));
    }

    let make_req = |lines: Vec<RecipeLineInput>| HppSimulationRequest {
        sku_code: input.sku_code.clone(),
        default_recipe_multiplier: input.default_recipe_multiplier,
        default_yield_qty: input.default_yield_qty,
        recipe_multiplier_override: None,
        selling_price_low: input.selling_price_low,
        selling_price_high: input.selling_price_high,
        selling_price_override: None,
        overheads: input.overheads.clone(),
        lines,
        substitutions: Vec::new(),
    };

    let active = simulate_hpp(&make_req(active_lines))?;
    let best = simulate_hpp(&make_req(best_lines))?;
    let worst = simulate_hpp(&make_req(worst_lines))?;

    let eff_yield = active.effective_yield_qty;
    let raw_weight = active.total_edible_weight_grams;
    let baked_weight = round_scale4(raw_weight * (Decimal::ONE - input.bake_loss_pct / hundred));
    let net_weight_unit = safe_div(baked_weight, eff_yield, "net_weight_grams_per_unit")?;
    let cost_per_100g = if net_weight_unit > Decimal::ZERO {
        round_scale4((active.hpp_murni_unit_low / net_weight_unit) * hundred)
    } else {
        Decimal::ZERO
    };

    let price_not_set = input.selling_price_low.is_zero() && input.selling_price_high.is_zero();
    let profit_unit_lo = input.selling_price_low - active.hpp_murni_unit_high;
    let profit_unit_hi = input.selling_price_high - active.hpp_murni_unit_low;
    let margin_lo = if input.selling_price_low > Decimal::ZERO {
        round_scale4((profit_unit_lo / input.selling_price_low) * hundred)
    } else {
        Decimal::ZERO
    };
    let margin_hi = if input.selling_price_high > Decimal::ZERO {
        round_scale4((profit_unit_hi / input.selling_price_high) * hundred)
    } else {
        Decimal::ZERO
    };
    let is_margin_erosion = input.selling_price_low > Decimal::ZERO
        && round_scale4(input.selling_price_low) < round_scale4(active.hpp_murni_unit_low);

    let mat_total = active.total_material_and_packaging;
    let mut cost_drivers: Vec<PlanCostDriver> = input
        .lines
        .iter()
        .map(|line| {
            let line_mult = if line.scale_with_multiplier {
                active.active_recipe_multiplier
            } else {
                Decimal::ONE
            };
            let total_qty = line.qty_per_recipe * line_mult;
            let batch_cost = line.active_unit_cost * total_qty;
            let (min_c, min_cand) = pick_extreme_cost(line, true);
            let saving = ((line.active_unit_cost - min_c).max(Decimal::ZERO)) * total_qty;
            let share = if mat_total > Decimal::ZERO {
                round_scale4((batch_cost / mat_total) * hundred)
            } else {
                Decimal::ZERO
            };
            PlanCostDriver {
                item_code: line.item_code.clone(),
                item_name: line.item_name.clone(),
                batch_cost: round_scale4(batch_cost),
                share_pct: share,
                cheapest_unit_cost: round_scale4(min_c),
                potential_saving_batch: round_scale4(saving),
                cheapest_label: min_cand.map(|c| c.source_label.clone()),
                cheapest_moq_pack_qty: min_cand.and_then(|c| c.moq_pack_qty),
            }
        })
        .collect();
    cost_drivers.sort_by(|a, b| b.batch_cost.cmp(&a.batch_cost));

    let channel_previews = build_channel_previews(
        &input.channels,
        input.avg_order_qty,
        input.selling_price_low,
        input.selling_price_high,
        active.hpp_murni_unit_low,
        active.hpp_murni_unit_high,
    )?;

    Ok(PlanSimulationOutput {
        sku_code: active.sku_code,
        active_recipe_multiplier: active.active_recipe_multiplier,
        effective_yield_qty: eff_yield,
        ingredients_subtotal: active.ingredients_subtotal,
        packaging_subtotal: active.packaging_subtotal,
        direct_cogs_batch: mat_total,
        labor_low: active.labor_low,
        labor_high: active.labor_high,
        ops_low: active.ops_low,
        ops_high: active.ops_high,
        risk_cost: active.risk_cost,
        active_hpp_batch_low: active.hpp_murni_batch_low,
        active_hpp_batch_high: active.hpp_murni_batch_high,
        active_hpp_unit_low: active.hpp_murni_unit_low,
        active_hpp_unit_high: active.hpp_murni_unit_high,
        active_hpp_unit_low_rounded: active.hpp_murni_unit_low_rounded,
        active_hpp_unit_high_rounded: active.hpp_murni_unit_high_rounded,
        best_case_material_batch: best.total_material_and_packaging,
        worst_case_material_batch: worst.total_material_and_packaging,
        best_case_hpp_unit_low: best.hpp_murni_unit_low,
        worst_case_hpp_unit_high: worst.hpp_murni_unit_high,
        recommended_price_unit_low: active.recommended_price_unit_low,
        recommended_price_unit_high: active.recommended_price_unit_high,
        benchmark_price_unit: active.benchmark_price_unit,
        benchmark_margin_pct: round_scale4(input.overheads.benchmark_margin * hundred),
        selling_price_low: input.selling_price_low,
        selling_price_high: input.selling_price_high,
        price_not_set,
        net_profit_unit_low: round_scale4(profit_unit_lo),
        net_profit_unit_high: round_scale4(profit_unit_hi),
        net_profit_batch_low: round_scale4(profit_unit_lo * eff_yield),
        net_profit_batch_high: round_scale4(profit_unit_hi * eff_yield),
        net_margin_pct_low: margin_lo,
        net_margin_pct_high: margin_hi,
        take_home_batch_low: active.take_home_batch_low,
        take_home_unit_low_rounded: round_idr_unit(active.take_home_unit_low),
        is_margin_erosion,
        raw_weight_batch_grams: raw_weight,
        baked_weight_batch_grams: baked_weight,
        net_weight_grams_per_unit: net_weight_unit,
        cost_per_100g_active: cost_per_100g,
        estimated_weight_items,
        missing_cost_warnings,
        skipped_candidate_warnings: input.skipped_candidate_warnings.clone(),
        inactive_quote_items,
        cost_drivers,
        channel_previews,
        expanded_lines: active.expanded_lines,
    })
}
