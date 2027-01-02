//! Pure Rust domain engine for Craftelist.
//!
//! Guarantees zero floating-point arithmetic for monetary/inventory values,
//! zero database/network I/O, and deterministic outputs verified by Golden JSON
//! Test Vectors shared with Flutter mobile clients (`ADR-002`, `ADR-006`).

pub mod capex;
pub mod cash_ledger;
pub mod entitlements;
pub mod error;
pub mod escpos;
pub mod fefo;
pub mod finance_gl;
pub mod gateway_fee;
pub mod hpp;
pub mod hr_attendance;
pub mod hr_payroll;
pub mod pdf_payslip;
pub mod pnl;
pub mod report_export;
pub mod money;
pub mod order_pricing;
pub mod payables;
pub mod product_plan;
pub mod product_plan_bep;
pub mod product_plan_math;
pub mod product_plan_types;
pub mod state_machine;

pub use capex::{
    compute_portfolio_and_allocated_roi, compute_straight_line_period_depreciation,
    generate_depreciation_schedule, validate_capex_financials, validate_capex_transition,
    AssetRoiAllocation, CapexStatus, DepreciationPeriodInput, DepreciationPeriodResult,
    DepreciationScheduleRow, DepreciationStatus, PortfolioRoiResult,
};
pub use cash_ledger::{
    invert_cash_direction, lookup_cash_entry_rule, validate_manual_cash_entry, CashEntryRule,
    ALL_CASH_ENTRY_KINDS, MANUAL_CASH_ENTRY_KINDS,
};
pub use entitlements::{
    check_entitlement_access, compute_cache_ttl_seconds, evaluate_dependency_guards,
    resolve_entitlement, shallow_merge_json, validate_allowed_tier, validate_module_config,
    AccessDecision, DependencyEvaluation, FinanceEntitlementConfig, HrEntitlementConfig,
    ModuleTier, MultiLevelBomEntitlementConfig, ReportingEntitlementConfig, ResolvedEntitlement,
    WhiteLabelEntitlementConfig,
};
pub use error::CoreError;
pub use escpos::{
    build_receipt_bytes, render_receipt_text, PaperWidth, ReceiptDocument, ReceiptLineItem,
};
pub use fefo::{
    allocate_fefo, compute_actual_unit_cogs, ActualBatchCosting, FefoAllocationLine,
    FefoAllocationResult, InventoryLotInput,
};
pub use gateway_fee::{
    calculate_channel_fee, default_channel_rules, fee_to_i64, provider_endpoints,
    validate_provider_key_prefix, ChannelFeeBreakdown, ChannelFeeInput, ChannelFeeRule, FeeBearer,
    FeeCalcMode, ProviderEndpointInfo,
};
pub use hpp::{
    simulate_hpp, ComponentKind, ExpandedLineResult, HppSimulationRequest, HppSimulationResult,
    OverheadPercentages, RecipeLineInput, SubRecipeSpec, SubstitutionRule,
};
pub use hr_attendance::{
    compute_attendance_timing, is_december, mask_pii_hint, next_pin_lockout_state,
    validate_kiosk_pin, AttendanceCalcResult, ShiftTiming,
};
pub use hr_payroll::{
    compute_component_amount, compute_employee_payroll_item, compute_overtime_pay,
    compute_pasal17_annual_tax, lookup_ter_rate, ptkp_annual_amount, ptkp_to_ter_category,
    resolve_payroll_posting_mode, ComponentBreakdownItem, ComponentKind as PayrollComponentKind,
    EmployeePayrollCalc, EmployeePayrollInput, PayrollComponentInput, PostingMode, TerBracketInput,
    TerCategory,
};
pub use finance_gl::{
    build_gateway_settlement_journal_lines, compute_gateway_settlement_totals,
    compute_net_unsettled_amount, compute_straight_line_depreciation, compute_year_end_net_income,
    invert_journal_lines, is_allocation_allowed_in_gl, is_online_gateway_channel,
    validate_journal_lines, validate_settlement_item, BuiltJournalLine, ClosingAccountBalance,
    CoaTemplateRow, JournalLineCheck, MappingTemplateRow, SettlementLineInput, SettlementTotals,
    STANDARD_BAKERY_COA, STANDARD_MAPPING_EVENTS,
};
pub use pdf_payslip::{render_payslip_pdf, PayslipPdfData};
pub use pnl::{
    compute_margin_pct, compute_period_delta, compute_pnl_totals, PnlAmountsInput,
    PnlComputedTotals, PnlPeriodDelta,
};
pub use money::{format_idr, round_idr_unit, round_scale4};
pub use order_pricing::{
    compute_order_totals, compute_order_totals_with_discount, compute_promo_discount,
    OrderPricingInput, OrderPricingResult, PromoKind, PromoRuleInput,
};
pub use payables::{
    classify_aging_bucket, compute_days_overdue, compute_installment_snapshots,
    derive_receivable_effective_status, validate_reversal_reason, validate_settlement_amount,
    AgingBucket, InstallmentLedgerPoint, InstallmentSnapshot,
};
pub use product_plan::{
    resolve_plan_line_unit_cost, resolve_weight_grams_per_unit, simulate_product_plan,
    ChannelPreviewStatus, CostSourceKind, PlanCandidatePrice, PlanChannelPreview,
    PlanChannelRuleInput, PlanCostDriver, PlanLineCostSummary, PlanLineInput, PlanSimulationInput,
    PlanSimulationOutput,
};
pub use product_plan_bep::{
    compute_bep_projection, BepLayerStatus, BepProjectionInput, BepProjectionOutput,
};
pub use product_plan_math::{
    apply_substitution_ratio, compute_plan_line_batch_cost, compute_unit_cost_from_pack,
};
pub use state_machine::{
    validate_order_transition, validate_production_transition, OrderStatus, OrderTransitionContext,
    ProductionBatchStatus,
};
