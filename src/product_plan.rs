//! Pure server-authoritative Product Studio / R&D planning engine (`PRD-F-05`, `ADR-009`).
//!
//! Strictly reuses `hpp::simulate_hpp` and `gateway_fee::calculate_channel_fee` with
//! `rust_decimal` precision (zero floating-point math, zero duplicated formulas).

use rust_decimal::Decimal;

use crate::error::CoreError;
use crate::gateway_fee::{calculate_channel_fee, ChannelFeeInput};
use crate::hpp::{simulate_hpp, ComponentKind, HppSimulationRequest, RecipeLineInput, SubRecipeSpec};
use crate::money::{ensure_non_negative, ensure_positive, round_idr_unit, round_scale4, safe_div};
use crate::product_plan_math::compute_plan_line_batch_cost;
pub use crate::product_plan_types::{
    ChannelPreviewStatus, CostSourceKind, PlanCandidatePrice, PlanChannelPreview,
    PlanChannelRuleInput, PlanCostDriver, PlanLineCostSummary, PlanLineInput, PlanSimulationInput,
    PlanSimulationOutput,
};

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

fn format_unit_rp(v: Decimal) -> String {
    let n = v.normalize();
    if n.scale() == 0 {
        format!("Rp {n}")
    } else {
        format!("Rp {}", n.round_dp(2))
    }
}

fn collect_extreme_reasons(
    lines: &[PlanLineInput],
    active_mult: Decimal,
    pick_min: bool,
) -> Vec<String> {
    let mut scored: Vec<(Decimal, String)> = Vec::new();
    for line in lines {
        if line.kind == ComponentKind::SubRecipe {
            continue;
        }
        let (ext_c, cand_opt) = pick_extreme_cost(line, pick_min);
        let Some(cand) = cand_opt else { continue };
        let mult = if line.scale_with_multiplier {
            active_mult
        } else {
            Decimal::ONE
        };
        let qty = line.qty_per_recipe * mult;
        let impact = (ext_c - line.active_unit_cost).abs() * qty;
        if impact <= Decimal::ZERO {
            continue;
        }
        let dir = if pick_min { "hemat" } else { "naik" };
        let label = format!(
            "{} -> {} ({}/unit, {} Rp {}/batch)",
            line.item_name,
            cand.source_label,
            format_unit_rp(cand.unit_cost),
            dir,
            round_idr_unit(impact)
        );
        scored.push((impact, label));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(3).map(|(_, s)| s).collect()
}

fn build_channel_previews(
    channels: &[PlanChannelRuleInput],
    avg_order_qty: i32,
    basis_low: Decimal,
    basis_high: Decimal,
    hpp_low: Decimal,
    hpp_high: Decimal,
) -> Result<Vec<PlanChannelPreview>, CoreError> {
    if basis_low.is_zero() && basis_high.is_zero() {
        return Ok(Vec::new());
    }
    let qty_dec = Decimal::from(avg_order_qty.max(1));
    let order_amount = basis_low * qty_dec;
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
        let prof_lo = (basis_low - hpp_high) - fee_unit;
        let prof_hi = (basis_high - hpp_low) - fee_unit;
        let margin_lo = if basis_low > Decimal::ZERO {
            (prof_lo / basis_low) * Decimal::from(100)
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

/// Runs server-authoritative Active / Best-Case / Worst-Case plan simulation with line costs,
/// extreme-case explanations, cost drivers, and honest payment channel previews.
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
                line.item_name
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
    let all_lines_packaging_warning =
        raw_weight.is_zero() && input.lines.iter().all(|l| l.kind == ComponentKind::Packaging);
    if all_lines_packaging_warning {
        missing_cost_warnings.push(
            "Semua baris ditandai Kemasan sehingga berat adonan/kue = 0 g. Hapus centang Kemasan pada bahan pangan."
                .to_owned(),
        );
    }

    let baked_weight = round_scale4(raw_weight * (Decimal::ONE - input.bake_loss_pct / hundred));
    let net_weight_unit = safe_div(baked_weight, eff_yield, "net_weight_grams_per_unit")?;
    let cost_per_100g = if net_weight_unit > Decimal::ZERO {
        round_scale4((active.hpp_murni_unit_low / net_weight_unit) * hundred)
    } else {
        Decimal::ZERO
    };

    let price_not_set = input.selling_price_low.is_zero() && input.selling_price_high.is_zero();
    let (profit_unit_lo, profit_unit_hi, margin_lo, margin_hi, take_home_batch_lo, take_home_unit_lo_rnd) =
        if price_not_set {
            (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO)
        } else {
            let p_lo = input.selling_price_low - active.hpp_murni_unit_high;
            let p_hi = input.selling_price_high - active.hpp_murni_unit_low;
            let m_lo = if input.selling_price_low > Decimal::ZERO {
                round_scale4((p_lo / input.selling_price_low) * hundred)
            } else {
                Decimal::ZERO
            };
            let m_hi = if input.selling_price_high > Decimal::ZERO {
                round_scale4((p_hi / input.selling_price_high) * hundred)
            } else {
                Decimal::ZERO
            };
            (
                round_scale4(p_lo),
                round_scale4(p_hi),
                m_lo,
                m_hi,
                active.take_home_batch_low,
                round_idr_unit(active.take_home_unit_low),
            )
        };
    let is_margin_erosion = !price_not_set
        && input.selling_price_low > Decimal::ZERO
        && round_scale4(input.selling_price_low) < round_scale4(active.hpp_murni_unit_low);

    let mat_total = active.total_material_and_packaging;
    let mut line_costs = Vec::with_capacity(input.lines.len());
    let mut cost_drivers = Vec::with_capacity(input.lines.len());
    for line in &input.lines {
        let line_mult = if line.scale_with_multiplier {
            active.active_recipe_multiplier
        } else {
            Decimal::ONE
        };
        let total_qty = line.qty_per_recipe * line_mult;
        let batch_cost = compute_plan_line_batch_cost(line, active.active_recipe_multiplier);
        let eff_unit = if line.kind == ComponentKind::SubRecipe && total_qty > Decimal::ZERO {
            safe_div(batch_cost, total_qty, "sub_recipe_unit_cost")?
        } else {
            line.active_unit_cost
        };
        let (min_c, min_cand) = pick_extreme_cost(line, true);
        let saving = if line.kind == ComponentKind::SubRecipe {
            Decimal::ZERO
        } else {
            ((line.active_unit_cost - min_c).max(Decimal::ZERO)) * total_qty
        };
        let moq_exceeds = min_cand.is_some_and(|c| {
            c.moq_pack_qty.is_some_and(|mq| {
                mq * c.pack_size_base_qty.unwrap_or(Decimal::ONE) > total_qty
            })
        });
        let share = if mat_total > Decimal::ZERO {
            round_scale4((batch_cost / mat_total) * hundred)
        } else {
            Decimal::ZERO
        };
        line_costs.push(PlanLineCostSummary {
            item_code: line.item_code.clone(),
            item_name: line.item_name.clone(),
            kind: line.kind,
            total_qty: round_scale4(total_qty),
            active_unit_cost: round_scale4(eff_unit),
            active_source: line.active_source,
            batch_cost: round_scale4(batch_cost),
            share_pct: share,
        });
        cost_drivers.push(PlanCostDriver {
            item_code: line.item_code.clone(),
            item_name: line.item_name.clone(),
            batch_cost: round_scale4(batch_cost),
            share_pct: share,
            cheapest_unit_cost: round_scale4(min_c),
            potential_saving_batch: round_scale4(saving),
            cheapest_label: min_cand.map(|c| c.source_label.clone()),
            cheapest_moq_pack_qty: min_cand.and_then(|c| c.moq_pack_qty),
            cheapest_is_substitution: min_cand.is_some_and(|c| c.is_substitution),
            cheapest_moq_exceeds_batch: moq_exceeds,
        });
    }
    cost_drivers.sort_by(|a, b| b.batch_cost.cmp(&a.batch_cost));

    let best_case_reasons = collect_extreme_reasons(&input.lines, active.active_recipe_multiplier, true);
    let worst_case_reasons = collect_extreme_reasons(&input.lines, active.active_recipe_multiplier, false);

    let active_channel_count = input.channels.len();
    let (channel_preview_status, basis_lo, basis_hi) = if active_channel_count == 0 {
        (ChannelPreviewStatus::NoActiveChannels, Decimal::ZERO, Decimal::ZERO)
    } else if !price_not_set {
        (ChannelPreviewStatus::Ready, input.selling_price_low, input.selling_price_high)
    } else if active.benchmark_price_unit > Decimal::ZERO {
        (
            ChannelPreviewStatus::UsingBenchmark,
            active.benchmark_price_unit,
            active.benchmark_price_unit,
        )
    } else {
        (ChannelPreviewStatus::PriceNotSet, Decimal::ZERO, Decimal::ZERO)
    };
    let channel_previews = build_channel_previews(
        &input.channels,
        input.avg_order_qty,
        basis_lo,
        basis_hi,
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
        best_case_reasons,
        worst_case_reasons,
        recommended_price_unit_low: active.recommended_price_unit_low,
        recommended_price_unit_high: active.recommended_price_unit_high,
        benchmark_price_unit: active.benchmark_price_unit,
        benchmark_margin_pct: round_scale4(input.overheads.benchmark_margin * hundred),
        selling_price_low: input.selling_price_low,
        selling_price_high: input.selling_price_high,
        price_not_set,
        net_profit_unit_low: profit_unit_lo,
        net_profit_unit_high: profit_unit_hi,
        net_profit_batch_low: round_scale4(profit_unit_lo * eff_yield),
        net_profit_batch_high: round_scale4(profit_unit_hi * eff_yield),
        net_margin_pct_low: margin_lo,
        net_margin_pct_high: margin_hi,
        take_home_batch_low: take_home_batch_lo,
        take_home_unit_low_rounded: take_home_unit_lo_rnd,
        is_margin_erosion,
        raw_weight_batch_grams: raw_weight,
        baked_weight_batch_grams: baked_weight,
        net_weight_grams_per_unit: net_weight_unit,
        cost_per_100g_active: cost_per_100g,
        all_lines_packaging_warning,
        estimated_weight_items,
        missing_cost_warnings,
        skipped_candidate_warnings: input.skipped_candidate_warnings.clone(),
        inactive_quote_items,
        line_costs,
        cost_drivers,
        active_channel_count,
        channel_preview_status,
        channel_preview_basis_price: round_scale4(basis_lo),
        channel_previews,
        expanded_lines: active.expanded_lines,
    })
}
