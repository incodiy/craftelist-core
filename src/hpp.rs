use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::{ensure_non_negative, ensure_positive, round_idr_unit, round_scale4, safe_div};
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ComponentKind {
    RawMaterial,
    Packaging,
    SubRecipe,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubRecipeSpec {
    pub code: String,
    pub yield_qty: Decimal,
    pub lines: Vec<RecipeLineInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeLineInput {
    pub item_code: String,
    pub item_name: String,
    pub kind: ComponentKind,
    /// Quantity required per 1x recipe (or fixed per batch if `scale_with_multiplier == false`).
    pub qty_per_recipe: Decimal,
    /// Exact unit cost (optional when `package_price` + `package_size` are supplied).
    pub unit_cost: Option<Decimal>,
    pub package_price: Option<Decimal>,
    pub package_size: Option<Decimal>,
    /// Edible weight in grams per 1 unit of this line (e.g. `50` for egg, `1` for flour, `0` for packaging).
    pub weight_grams_per_unit: Decimal,
    /// Whether this line scales with `recipe_multiplier`.
    pub scale_with_multiplier: bool,
    pub sub_recipe: Option<SubRecipeSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubstitutionRule {
    pub source_item_code: String,
    pub replacement_item_code: String,
    #[serde(default)]
    pub replacement_item_name: Option<String>,
    pub replacement_unit_cost: Option<Decimal>,
    pub replacement_package_price: Option<Decimal>,
    pub replacement_package_size: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverheadPercentages {
    pub labor_low: Decimal,
    pub labor_high: Decimal,
    pub ops_low: Decimal,
    pub ops_high: Decimal,
    pub risk: Decimal,
    pub profit_low: Decimal,
    pub profit_high: Decimal,
    pub benchmark_margin: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HppSimulationRequest {
    pub sku_code: String,
    pub default_recipe_multiplier: Decimal,
    pub default_yield_qty: Decimal,
    pub recipe_multiplier_override: Option<Decimal>,
    pub selling_price_low: Decimal,
    pub selling_price_high: Decimal,
    pub selling_price_override: Option<Decimal>,
    pub overheads: OverheadPercentages,
    pub lines: Vec<RecipeLineInput>,
    pub substitutions: Vec<SubstitutionRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandedLineResult {
    pub item_code: String,
    pub item_name: String,
    pub kind: ComponentKind,
    pub total_qty: Decimal,
    pub effective_unit_cost: Decimal,
    pub batch_cost: Decimal,
    pub weight_grams: Decimal,
    pub substituted_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HppSimulationResult {
    pub sku_code: String,
    pub active_recipe_multiplier: Decimal,
    pub effective_yield_qty: Decimal,
    pub ingredients_subtotal: Decimal,
    pub packaging_subtotal: Decimal,
    pub total_material_and_packaging: Decimal,
    pub total_edible_weight_grams: Decimal,
    pub net_weight_grams_per_unit: Decimal,
    pub labor_low: Decimal,
    pub labor_high: Decimal,
    pub ops_low: Decimal,
    pub ops_high: Decimal,
    pub risk_cost: Decimal,
    pub hpp_murni_batch_low: Decimal,
    pub hpp_murni_batch_high: Decimal,
    pub hpp_murni_unit_low: Decimal,
    pub hpp_murni_unit_high: Decimal,
    pub hpp_murni_unit_low_rounded: Decimal,
    pub hpp_murni_unit_high_rounded: Decimal,
    pub target_profit_batch_low: Decimal,
    pub target_profit_batch_high: Decimal,
    pub recommended_price_unit_low: Decimal,
    pub recommended_price_unit_high: Decimal,
    pub benchmark_price_unit: Decimal,
    pub active_selling_price_low: Decimal,
    pub active_selling_price_high: Decimal,
    pub total_revenue_low: Decimal,
    pub total_revenue_high: Decimal,
    pub net_profit_batch_low: Decimal,
    pub net_profit_batch_high: Decimal,
    pub net_profit_unit_low: Decimal,
    pub net_profit_unit_low_rounded: Decimal,
    pub net_margin_pct_low: Decimal,
    pub take_home_batch_low: Decimal,
    pub take_home_unit_low: Decimal,
    pub take_home_unit_low_rounded: Decimal,
    pub is_margin_erosion: bool,
    pub expanded_lines: Vec<ExpandedLineResult>,
}

fn resolve_cost(
    unit_cost: Option<Decimal>,
    pkg_price: Option<Decimal>,
    pkg_size: Option<Decimal>,
    item_code: &str,
) -> Result<Decimal, CoreError> {
    if let (Some(price), Some(size)) = (pkg_price, pkg_size) {
        ensure_non_negative(price, "package_price")?;
        ensure_positive(size, "package_size")?;
        return safe_div(price, size, item_code);
    }
    if let Some(cost) = unit_cost {
        return ensure_non_negative(cost, "unit_cost");
    }
    Err(CoreError::InvalidInput(format!(
        "Missing cost information for item '{item_code}'"
    )))
}

fn resolve_line_with_sub(
    line: &RecipeLineInput,
    subs: &[SubstitutionRule],
) -> Result<(String, String, Decimal, Option<String>), CoreError> {
    if let Some(rule) = subs.iter().find(|s| s.source_item_code == line.item_code) {
        let cost = resolve_cost(
            rule.replacement_unit_cost,
            rule.replacement_package_price,
            rule.replacement_package_size,
            &rule.replacement_item_code,
        )?;
        let repl_name = rule
            .replacement_item_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&line.item_name)
            .to_owned();
        return Ok((
            rule.replacement_item_code.clone(),
            repl_name,
            cost,
            Some(line.item_code.clone()),
        ));
    }
    let cost = resolve_cost(
        line.unit_cost,
        line.package_price,
        line.package_size,
        &line.item_code,
    )?;
    Ok((line.item_code.clone(), line.item_name.clone(), cost, None))
}

fn expand_lines(
    parent_code: &str,
    lines: &[RecipeLineInput],
    multiplier: Decimal,
    subs: &[SubstitutionRule],
    depth: u8,
) -> Result<Vec<ExpandedLineResult>, CoreError> {
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        ensure_non_negative(line.qty_per_recipe, "qty_per_recipe")?;
        ensure_non_negative(line.weight_grams_per_unit, "weight_grams_per_unit")?;
        let line_mult = if line.scale_with_multiplier {
            multiplier
        } else {
            Decimal::ONE
        };
        let total_qty = line.qty_per_recipe * line_mult;
        if line.kind == ComponentKind::SubRecipe {
            if depth >= 1 {
                return Err(CoreError::NestedSubRecipeForbidden {
                    parent_recipe: parent_code.to_owned(),
                    sub_recipe: line.item_code.clone(),
                });
            }
            let spec = line.sub_recipe.as_ref().ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "Sub-recipe '{}' is missing its component specification",
                    line.item_code
                ))
            })?;
            ensure_positive(spec.yield_qty, "sub_recipe.yield_qty")?;
            let sub_factor = safe_div(total_qty, spec.yield_qty, "sub_recipe_factor")?;
            let nested = expand_lines(&spec.code, &spec.lines, sub_factor, subs, depth + 1)?;
            out.extend(nested);
            continue;
        }
        let (code, resolved_name, unit_cost, substituted_from) =
            resolve_line_with_sub(line, subs)?;
        let batch_cost = total_qty * unit_cost;
        let weight_grams = if line.kind == ComponentKind::Packaging {
            Decimal::ZERO
        } else {
            total_qty * line.weight_grams_per_unit
        };
        out.push(ExpandedLineResult {
            item_code: code,
            item_name: resolved_name,
            kind: line.kind,
            total_qty: round_scale4(total_qty),
            effective_unit_cost: round_scale4(unit_cost),
            batch_cost,
            weight_grams: round_scale4(weight_grams),
            substituted_from,
        });
    }
    Ok(out)
}

fn validate_overheads(oh: &OverheadPercentages) -> Result<(), CoreError> {
    ensure_non_negative(oh.labor_low, "labor_low")?;
    ensure_non_negative(oh.labor_high, "labor_high")?;
    ensure_non_negative(oh.ops_low, "ops_low")?;
    ensure_non_negative(oh.ops_high, "ops_high")?;
    ensure_non_negative(oh.risk, "risk")?;
    ensure_non_negative(oh.profit_low, "profit_low")?;
    ensure_non_negative(oh.profit_high, "profit_high")?;
    ensure_non_negative(oh.benchmark_margin, "benchmark_margin")?;
    if oh.benchmark_margin >= Decimal::ONE {
        return Err(CoreError::InvalidInput(
            "'benchmark_margin' must be strictly less than 1.0".to_owned(),
        ));
    }
    Ok(())
}

/// Execute full-costing HPP simulation aligned 1:1 with `BROCIT_SYSTEM_v2.1.xlsx`.
pub fn simulate_hpp(req: &HppSimulationRequest) -> Result<HppSimulationResult, CoreError> {
    ensure_positive(req.default_recipe_multiplier, "default_recipe_multiplier")?;
    ensure_positive(req.default_yield_qty, "default_yield_qty")?;
    validate_overheads(&req.overheads)?;

    let active_mult = req
        .recipe_multiplier_override
        .unwrap_or(req.default_recipe_multiplier);
    ensure_positive(active_mult, "recipe_multiplier_override")?;
    let active_sell_lo = req.selling_price_override.unwrap_or(req.selling_price_low);
    let active_sell_hi = req.selling_price_override.unwrap_or(req.selling_price_high);
    ensure_non_negative(active_sell_lo, "selling_price_low")?;
    ensure_non_negative(active_sell_hi, "selling_price_high")?;

    let eff_yield = req.default_yield_qty * (active_mult / req.default_recipe_multiplier);
    ensure_positive(eff_yield, "effective_yield_qty")?;

    let mut expanded = expand_lines(
        &req.sku_code,
        &req.lines,
        active_mult,
        &req.substitutions,
        0,
    )?;
    let mut ing_sub = Decimal::ZERO;
    let mut pack_sub = Decimal::ZERO;
    let mut total_weight = Decimal::ZERO;

    for line in &mut expanded {
        if line.kind == ComponentKind::Packaging {
            pack_sub += line.batch_cost;
        } else {
            ing_sub += line.batch_cost;
            total_weight += line.weight_grams;
        }
        line.batch_cost = round_scale4(line.batch_cost);
    }

    let base = ing_sub + pack_sub;
    let oh = &req.overheads;
    let labor_lo = base * oh.labor_low;
    let labor_hi = base * oh.labor_high;
    let ops_lo = base * oh.ops_low;
    let ops_hi = base * oh.ops_high;
    let risk = base * oh.risk;
    let hpp_batch_lo = base + labor_lo + ops_lo + risk;
    let hpp_batch_hi = base + labor_hi + ops_hi + risk;
    let hpp_unit_lo = safe_div(hpp_batch_lo, eff_yield, "hpp_unit_low")?;
    let hpp_unit_hi = safe_div(hpp_batch_hi, eff_yield, "hpp_unit_high")?;

    // Option B (Enh-23): consistent markup basis against full HPP batch on both bounds
    // (`profit_low * hpp_batch_low`, `profit_high * hpp_batch_high`), guaranteeing `rec_hi >= rec_lo`.
    let target_profit_lo = oh.profit_low * hpp_batch_lo;
    let target_profit_hi = oh.profit_high * hpp_batch_hi;
    let rec_lo = safe_div(hpp_batch_lo + target_profit_lo, eff_yield, "rec_lo")?;
    let rec_hi = safe_div(hpp_batch_hi + target_profit_hi, eff_yield, "rec_hi")?;
    let bench = safe_div(hpp_unit_lo, Decimal::ONE - oh.benchmark_margin, "benchmark")?;

    let rev_lo = active_sell_lo * eff_yield;
    let rev_hi = active_sell_hi * eff_yield;
    let net_batch_lo = rev_lo - hpp_batch_lo;
    let net_batch_hi = rev_hi - hpp_batch_hi;
    let net_unit_lo = safe_div(net_batch_lo, eff_yield, "net_unit_low")?;
    let net_margin_lo = if rev_lo > Decimal::ZERO {
        net_batch_lo / rev_lo
    } else {
        Decimal::ZERO
    };
    let take_home_batch_lo = net_batch_lo + labor_lo;
    let take_home_unit_lo = safe_div(take_home_batch_lo, eff_yield, "take_home_unit_low")?;
    let is_margin_erosion = round_scale4(active_sell_lo) < round_scale4(hpp_unit_lo);

    Ok(HppSimulationResult {
        sku_code: req.sku_code.clone(),
        active_recipe_multiplier: round_scale4(active_mult),
        effective_yield_qty: round_scale4(eff_yield),
        ingredients_subtotal: round_scale4(ing_sub),
        packaging_subtotal: round_scale4(pack_sub),
        total_material_and_packaging: round_scale4(base),
        total_edible_weight_grams: round_scale4(total_weight),
        net_weight_grams_per_unit: round_scale4(total_weight / eff_yield),
        labor_low: round_scale4(labor_lo),
        labor_high: round_scale4(labor_hi),
        ops_low: round_scale4(ops_lo),
        ops_high: round_scale4(ops_hi),
        risk_cost: round_scale4(risk),
        hpp_murni_batch_low: round_scale4(hpp_batch_lo),
        hpp_murni_batch_high: round_scale4(hpp_batch_hi),
        hpp_murni_unit_low: round_scale4(hpp_unit_lo),
        hpp_murni_unit_high: round_scale4(hpp_unit_hi),
        hpp_murni_unit_low_rounded: round_idr_unit(hpp_unit_lo),
        hpp_murni_unit_high_rounded: round_idr_unit(hpp_unit_hi),
        target_profit_batch_low: round_scale4(target_profit_lo),
        target_profit_batch_high: round_scale4(target_profit_hi),
        recommended_price_unit_low: round_scale4(rec_lo),
        recommended_price_unit_high: round_scale4(rec_hi),
        benchmark_price_unit: round_scale4(bench),
        active_selling_price_low: round_scale4(active_sell_lo),
        active_selling_price_high: round_scale4(active_sell_hi),
        total_revenue_low: round_scale4(rev_lo),
        total_revenue_high: round_scale4(rev_hi),
        net_profit_batch_low: round_scale4(net_batch_lo),
        net_profit_batch_high: round_scale4(net_batch_hi),
        net_profit_unit_low: round_scale4(net_unit_lo),
        net_profit_unit_low_rounded: round_idr_unit(net_unit_lo),
        net_margin_pct_low: round_scale4(net_margin_lo),
        take_home_batch_low: round_scale4(take_home_batch_lo),
        take_home_unit_low: round_scale4(take_home_unit_lo),
        take_home_unit_low_rounded: round_idr_unit(take_home_unit_lo),
        is_margin_erosion,
        expanded_lines: expanded,
    })
}
