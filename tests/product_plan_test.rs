use craftelist_core::{
    apply_substitution_ratio, compute_unit_cost_from_pack, resolve_plan_line_unit_cost,
    resolve_weight_grams_per_unit, simulate_product_plan, ChannelPreviewStatus, ComponentKind,
    CostSourceKind, FeeBearer, FeeCalcMode, OverheadPercentages, PlanCandidatePrice,
    PlanChannelRuleInput, PlanLineInput, PlanSimulationInput, RecipeLineInput, SubRecipeSpec,
};
use rust_decimal::Decimal;

fn d(s: &str) -> Decimal {
    Decimal::from_str_exact(s).unwrap()
}

fn default_oh() -> OverheadPercentages {
    OverheadPercentages {
        labor_low: d("0.20"),
        labor_high: d("0.30"),
        ops_low: d("0.10"),
        ops_high: d("0.20"),
        risk: d("0.05"),
        profit_low: d("0.30"),
        profit_high: d("0.50"),
        benchmark_margin: d("0.36"),
    }
}

#[test]
fn weight_resolution_never_flags_packaging_or_explicit() {
    assert_eq!(resolve_weight_grams_per_unit(None, "pcs", true), (d("0"), false));
    assert_eq!(resolve_weight_grams_per_unit(Some(d("25")), "pcs", false), (d("25"), false));
    assert_eq!(resolve_weight_grams_per_unit(None, "kg", false), (d("1000"), false));
    assert_eq!(resolve_weight_grams_per_unit(None, "butir", false), (d("50"), true));
    assert_eq!(resolve_weight_grams_per_unit(None, "sachet", false), (d("1"), true));
}

#[test]
fn cost_precedence_respects_four_layers() {
    assert_eq!(
        resolve_plan_line_unit_cost(Some(d("10")), Some(d("20")), Some(d("30")), d("40")),
        (d("10"), CostSourceKind::Override)
    );
    assert_eq!(
        resolve_plan_line_unit_cost(None, Some(d("20")), Some(d("30")), d("40")),
        (d("20"), CostSourceKind::SelectedQuote)
    );
    assert_eq!(
        resolve_plan_line_unit_cost(None, None, Some(d("30")), d("40")),
        (d("30"), CostSourceKind::PreferredSupplierQuote)
    );
    assert_eq!(
        resolve_plan_line_unit_cost(None, None, None, d("40")),
        (d("40"), CostSourceKind::Reference)
    );
}

#[test]
fn simulate_plan_computes_best_worst_bake_loss_zero_price_and_va_avg_qty() {
    let input = PlanSimulationInput {
        sku_code: "PLAN-BRW".into(),
        default_recipe_multiplier: d("1"),
        default_yield_qty: d("2"),
        bake_loss_pct: d("10"),
        selling_price_low: d("0"),
        selling_price_high: d("0"),
        overheads: default_oh(),
        avg_order_qty: 4,
        skipped_candidate_warnings: vec!["COK-KG: no conversion".into()],
        channels: vec![PlanChannelRuleInput {
            provider: "MIDTRANS".into(),
            channel_code: "BCA_VA".into(),
            label: "BCA VA".into(),
            fee_mode: FeeCalcMode::Flat,
            flat_fee_amount: d("4000"),
            percent_fee_rate: d("0"),
            include_ppn: true,
            tax_rate_percent: d("11"),
            bearer: FeeBearer::Merchant,
            split_merchant_pct: d("100"),
        }],
        lines: vec![
            PlanLineInput {
                item_code: "COK".into(),
                item_name: "Cokelat".into(),
                kind: ComponentKind::RawMaterial,
                qty_per_recipe: d("200"),
                weight_grams_per_unit: d("1"),
                weight_is_estimated: false,
                scale_with_multiplier: true,
                sub_recipe: None,
                sub_recipe_bake_loss_pct: None,
                active_unit_cost: d("100"),
                active_source: CostSourceKind::Reference,
                candidates: vec![
                    PlanCandidatePrice {
                        source_label: "SUP-A".into(),
                        supplier_name: Some("Supplier A".into()),
                        item_code: "COK".into(),
                        item_name: "Cokelat".into(),
                        unit_cost: d("80"),
                        moq_pack_qty: Some(d("5")),
                        pack_size_base_qty: Some(d("1000")),
                        quality_tier: None,
                        is_substitution: false,
                    },
                    PlanCandidatePrice {
                        source_label: "SUP-B".into(),
                        supplier_name: Some("Supplier B".into()),
                        item_code: "COK".into(),
                        item_name: "Cokelat".into(),
                        unit_cost: d("130"),
                        moq_pack_qty: None,
                        pack_size_base_qty: None,
                        quality_tier: None,
                        is_substitution: false,
                    },
                ],
                missing_cost_reason: None,
                inactive_selected_quote: false,
            },
            PlanLineInput {
                item_code: "BOX".into(),
                item_name: "Dus".into(),
                kind: ComponentKind::Packaging,
                qty_per_recipe: d("2"),
                weight_grams_per_unit: d("0"),
                weight_is_estimated: false,
                scale_with_multiplier: false,
                sub_recipe: None,
                sub_recipe_bake_loss_pct: None,
                active_unit_cost: d("2000"),
                active_source: CostSourceKind::Reference,
                candidates: vec![],
                missing_cost_reason: None,
                inactive_selected_quote: false,
            },
        ],
    };
    let out = simulate_product_plan(&input).unwrap();
    assert!(out.price_not_set);
    assert!(!out.is_margin_erosion);
    assert_eq!(out.net_profit_unit_low, d("0"));
    assert_eq!(out.take_home_batch_low, d("0"));
    assert!(!out.all_lines_packaging_warning);
    assert_eq!(out.line_costs.len(), 2);
    assert!(!out.best_case_reasons.is_empty());
    assert!(!out.worst_case_reasons.is_empty());
    assert_eq!(out.channel_preview_status, ChannelPreviewStatus::UsingBenchmark);
    assert_eq!(out.channel_previews.len(), 1);
    assert_eq!(out.active_channel_count, 1);
    assert_eq!(out.raw_weight_batch_grams, d("200"));
    assert_eq!(out.baked_weight_batch_grams, d("180"));
    assert_eq!(out.net_weight_grams_per_unit, d("90"));
    assert!(out.best_case_hpp_unit_low < out.active_hpp_unit_low);
    assert!(out.worst_case_hpp_unit_high > out.active_hpp_unit_high);
    assert_eq!(out.cost_drivers[0].item_code, "COK");
    assert_eq!(out.cost_drivers[0].potential_saving_batch, d("4000"));
    assert_eq!(out.cost_drivers[0].cheapest_moq_pack_qty, Some(d("5")));
    assert!(!out.cost_drivers[0].cheapest_is_substitution);
    assert!(out.cost_drivers[0].cheapest_moq_exceeds_batch);

    // Verify honest NoActiveChannels & all_lines_packaging_warning
    let mut no_ch = input.clone();
    no_ch.channels.clear();
    no_ch.lines.truncate(1);
    no_ch.lines[0].kind = ComponentKind::Packaging;
    let out_nc = simulate_product_plan(&no_ch).unwrap();
    assert_eq!(out_nc.channel_preview_status, ChannelPreviewStatus::NoActiveChannels);
    assert!(out_nc.channel_previews.is_empty());
    assert!(out_nc.all_lines_packaging_warning);

    // Now test priced scenario with margin erosion + VA fee split across avg_order_qty=4 + sub-recipe
    let mut priced = input;
    priced.selling_price_low = d("10000");
    priced.selling_price_high = d("25000");
    priced.lines.push(PlanLineInput {
        item_code: "SUB-G".into(),
        item_name: "Ganache".into(),
        kind: ComponentKind::SubRecipe,
        qty_per_recipe: d("100"),
        weight_grams_per_unit: d("0"),
        weight_is_estimated: false,
        scale_with_multiplier: true,
        sub_recipe: Some(SubRecipeSpec {
            code: "SUB-G".into(),
            yield_qty: d("100"),
            lines: vec![RecipeLineInput {
                item_code: "CRM".into(),
                item_name: "Cream".into(),
                kind: ComponentKind::RawMaterial,
                qty_per_recipe: d("100"),
                unit_cost: Some(d("50")),
                package_price: None,
                package_size: None,
                weight_grams_per_unit: d("1"),
                scale_with_multiplier: true,
                sub_recipe: None,
            }],
        }),
        sub_recipe_bake_loss_pct: Some(d("0")),
        active_unit_cost: d("0"),
        active_source: CostSourceKind::SubRecipeExpanded,
        candidates: vec![],
        missing_cost_reason: None,
        inactive_selected_quote: false,
    });
    let out2 = simulate_product_plan(&priced).unwrap();
    assert!(!out2.price_not_set);
    assert!(out2.is_margin_erosion);
    assert_eq!(out2.channel_preview_status, ChannelPreviewStatus::Ready);
    assert!(out2.net_profit_unit_high > out2.net_profit_unit_low);
    assert_eq!(out2.channel_previews.len(), 1);
    assert_eq!(out2.channel_previews[0].fee_per_unit_merchant, d("1110"));
    assert!(out2.cost_per_100g_active > d("0"));
    // Sub-recipe must appear in cost_drivers & line_costs with real expanded cost even when active_unit_cost=0
    let sub_drv = out2.cost_drivers.iter().find(|x| x.item_code == "SUB-G").unwrap();
    assert_eq!(sub_drv.batch_cost, d("5000"));
    let sub_lc = out2.line_costs.iter().find(|x| x.item_code == "SUB-G").unwrap();
    assert_eq!(sub_lc.batch_cost, d("5000"));
    assert_eq!(sub_lc.active_unit_cost, d("50"));
}

#[test]
fn pack_cost_and_substitution_ratio_math_are_exact() {
    assert_eq!(compute_unit_cost_from_pack(d("200000"), d("1000")).unwrap(), d("200"));
    assert_eq!(compute_unit_cost_from_pack(d("55000"), d("227")).unwrap(), d("242.2907"));
    assert!(compute_unit_cost_from_pack(d("100"), d("0")).is_err());
    // 0.8 g oil (Rp 22.5/g) replaces 1.0 g butter -> Rp 18/g equivalent
    assert_eq!(apply_substitution_ratio(d("22.5"), d("0.8"), d("1")).unwrap(), d("18.0000"));
}
