//! Shared DTO types for Product Studio / R&D planning engine (`PRD-F-05`, `ADR-009`).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::gateway_fee::{FeeBearer, FeeCalcMode};
use crate::hpp::{ComponentKind, ExpandedLineResult, OverheadPercentages, SubRecipeSpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CostSourceKind {
    Override,
    SelectedQuote,
    PreferredSupplierQuote,
    Reference,
    SubRecipeExpanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ChannelPreviewStatus {
    Ready,
    UsingBenchmark,
    PriceNotSet,
    NoActiveChannels,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanCandidatePrice {
    pub source_label: String,
    pub supplier_name: Option<String>,
    pub item_code: String,
    pub item_name: String,
    pub unit_cost: Decimal,
    pub moq_pack_qty: Option<Decimal>,
    #[serde(default)]
    pub pack_size_base_qty: Option<Decimal>,
    #[serde(default)]
    pub quality_tier: Option<String>,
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
pub struct PlanLineCostSummary {
    pub item_code: String,
    pub item_name: String,
    pub kind: ComponentKind,
    pub total_qty: Decimal,
    pub active_unit_cost: Decimal,
    pub active_source: CostSourceKind,
    pub batch_cost: Decimal,
    pub share_pct: Decimal,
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
    pub cheapest_is_substitution: bool,
    pub cheapest_moq_exceeds_batch: bool,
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
    pub best_case_reasons: Vec<String>,
    pub worst_case_reasons: Vec<String>,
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
    pub all_lines_packaging_warning: bool,
    pub estimated_weight_items: Vec<String>,
    pub missing_cost_warnings: Vec<String>,
    pub skipped_candidate_warnings: Vec<String>,
    pub inactive_quote_items: Vec<String>,
    pub line_costs: Vec<PlanLineCostSummary>,
    pub cost_drivers: Vec<PlanCostDriver>,
    pub active_channel_count: usize,
    pub channel_preview_status: ChannelPreviewStatus,
    pub channel_preview_basis_price: Decimal,
    pub channel_previews: Vec<PlanChannelPreview>,
    pub expanded_lines: Vec<ExpandedLineResult>,
}
