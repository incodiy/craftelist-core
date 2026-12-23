use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use craftelist_core::{
    allocate_fefo, build_receipt_bytes, compute_actual_unit_cogs, compute_order_totals, format_idr,
    render_receipt_text, simulate_hpp, validate_order_transition, validate_production_transition,
    ComponentKind, CoreError, HppSimulationRequest, InventoryLotInput, OrderPricingInput,
    OrderStatus, OrderTransitionContext, PaperWidth, ProductionBatchStatus, ReceiptDocument,
    ReceiptLineItem, RecipeLineInput, SubRecipeSpec, SubstitutionRule,
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).expect("valid decimal literal")
}

fn load_vectors() -> Value {
    let raw = include_str!("../fixtures/golden_vectors.json");
    serde_json::from_str(raw).expect("valid golden vectors JSON")
}

#[test]
fn golden_hpp_bcg_reg_default_matches_workbook() {
    let v = load_vectors();
    let req: HppSimulationRequest =
        serde_json::from_value(v["hpp_bcg_reg_default"]["request"].clone()).expect("valid request");
    let exp = &v["hpp_bcg_reg_default"]["expected"];

    let res = simulate_hpp(&req).expect("HPP simulation succeeds");

    assert_eq!(
        res.ingredients_subtotal,
        dec(exp["ingredients_subtotal"].as_str().unwrap())
    );
    assert_eq!(
        res.packaging_subtotal,
        dec(exp["packaging_subtotal"].as_str().unwrap())
    );
    assert_eq!(
        res.total_material_and_packaging,
        dec(exp["total_material_and_packaging"].as_str().unwrap())
    );
    assert_eq!(
        res.total_edible_weight_grams,
        dec(exp["total_edible_weight_grams"].as_str().unwrap())
    );
    assert_eq!(
        res.net_weight_grams_per_unit,
        dec(exp["net_weight_grams_per_unit"].as_str().unwrap())
    );
    assert_eq!(
        res.hpp_murni_batch_low,
        dec(exp["hpp_murni_batch_low"].as_str().unwrap())
    );
    assert_eq!(
        res.hpp_murni_unit_low_rounded,
        dec(exp["hpp_murni_unit_low_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.hpp_murni_unit_high_rounded,
        dec(exp["hpp_murni_unit_high_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.net_profit_batch_low,
        dec(exp["net_profit_batch_low"].as_str().unwrap())
    );
    assert_eq!(
        res.net_profit_unit_low_rounded,
        dec(exp["net_profit_unit_low_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.net_margin_pct_low,
        dec(exp["net_margin_pct_low"].as_str().unwrap())
    );
    assert_eq!(
        res.take_home_batch_low,
        dec(exp["take_home_batch_low"].as_str().unwrap())
    );
    assert_eq!(
        res.take_home_unit_low_rounded,
        dec(exp["take_home_unit_low_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.benchmark_price_unit,
        dec(exp["benchmark_price_unit"].as_str().unwrap())
    );
    assert_eq!(
        res.is_margin_erosion,
        exp["is_margin_erosion"].as_bool().unwrap()
    );
    assert_eq!(format_idr(res.hpp_murni_unit_low_rounded), "Rp 35.027");
}

#[test]
fn golden_hpp_substitution_and_margin_erosion() {
    let v = load_vectors();
    let mut req: HppSimulationRequest =
        serde_json::from_value(v["hpp_bcg_reg_default"]["request"].clone()).expect("valid request");
    let sub: SubstitutionRule =
        serde_json::from_value(v["hpp_bcg_reg_bensdorp_substitution"]["substitution"].clone())
            .expect("valid substitution");
    req.substitutions.push(sub);

    let res = simulate_hpp(&req).expect("substituted simulation succeeds");
    let exp = &v["hpp_bcg_reg_bensdorp_substitution"]["expected"];
    assert_eq!(
        res.ingredients_subtotal,
        dec(exp["ingredients_subtotal"].as_str().unwrap())
    );
    assert_eq!(
        res.total_material_and_packaging,
        dec(exp["total_material_and_packaging"].as_str().unwrap())
    );
    assert_eq!(
        res.hpp_murni_unit_low_rounded,
        dec(exp["hpp_murni_unit_low_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.net_profit_unit_low_rounded,
        dec(exp["net_profit_unit_low_rounded"].as_str().unwrap())
    );
    assert_eq!(
        res.net_margin_pct_low,
        dec(exp["net_margin_pct_low"].as_str().unwrap())
    );
    assert_eq!(
        res.take_home_unit_low_rounded,
        dec(exp["take_home_unit_low_rounded"].as_str().unwrap())
    );
    assert!(!res.is_margin_erosion);

    // Margin erosion sad path (SP-06)
    let mut erosion_req: HppSimulationRequest =
        serde_json::from_value(v["hpp_bcg_reg_default"]["request"].clone()).expect("valid request");
    erosion_req.selling_price_override = Some(dec(v["hpp_margin_erosion_alert"]
        ["selling_price_override"]
        .as_str()
        .unwrap()));
    let erosion_res = simulate_hpp(&erosion_req).expect("erosion simulation succeeds");
    assert!(erosion_res.is_margin_erosion);
    assert_eq!(
        erosion_res.net_profit_unit_low_rounded,
        dec(
            v["hpp_margin_erosion_alert"]["expected"]["net_profit_unit_low_rounded"]
                .as_str()
                .unwrap()
        )
    );
    assert_eq!(
        format_idr(erosion_res.net_profit_unit_low_rounded),
        "-Rp 5.027"
    );
}

#[test]
fn sub_recipe_one_level_ok_and_nested_forbidden() {
    let v = load_vectors();
    let mut req: HppSimulationRequest =
        serde_json::from_value(v["hpp_bcg_reg_default"]["request"].clone()).expect("valid request");

    let ganache = RecipeLineInput {
        item_code: "SUB-GNC".to_owned(),
        item_name: "Ganache Base".to_owned(),
        kind: ComponentKind::SubRecipe,
        qty_per_recipe: dec("100"),
        unit_cost: None,
        package_price: None,
        package_size: None,
        weight_grams_per_unit: dec("1"),
        scale_with_multiplier: true,
        sub_recipe: Some(SubRecipeSpec {
            code: "SUB-GNC".to_owned(),
            yield_qty: dec("200"),
            lines: vec![RecipeLineInput {
                item_code: "BHN-CHOC".to_owned(),
                item_name: "Dark Choco".to_owned(),
                kind: ComponentKind::RawMaterial,
                qty_per_recipe: dec("200"),
                unit_cost: Some(dec("100")),
                package_price: None,
                package_size: None,
                weight_grams_per_unit: dec("1"),
                scale_with_multiplier: true,
                sub_recipe: None,
            }],
        }),
    };
    req.lines.push(ganache);
    let ok_res = simulate_hpp(&req).expect("1-level sub-recipe expands cleanly");
    assert_eq!(ok_res.ingredients_subtotal, dec("159378.1818"));

    // Nested sub-recipe (depth >= 2) must fail loudly
    let mut bad_req = req.clone();
    let nested = bad_req.lines.last_mut().unwrap();
    nested
        .sub_recipe
        .as_mut()
        .unwrap()
        .lines
        .push(RecipeLineInput {
            item_code: "SUB-DEEP".to_owned(),
            item_name: "Forbidden Nested".to_owned(),
            kind: ComponentKind::SubRecipe,
            qty_per_recipe: dec("10"),
            unit_cost: None,
            package_price: None,
            package_size: None,
            weight_grams_per_unit: dec("1"),
            scale_with_multiplier: true,
            sub_recipe: None,
        });
    let err = simulate_hpp(&bad_req).expect_err("nested sub-recipe must be rejected");
    assert!(matches!(err, CoreError::NestedSubRecipeForbidden { .. }));
}

#[test]
fn golden_fefo_residual_absorption_and_expired_filter() {
    let v = load_vectors();
    let fv = &v["fefo_residual_absorption_zero_penny_drift"];
    let ref_date = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let received_at: DateTime<Utc> = "2026-12-01T00:00:00Z".parse().unwrap();

    let mut lot = InventoryLotInput {
        lot_id: Uuid::from_u128(1),
        item_id: fv["item_id"].as_str().unwrap().to_owned(),
        qty_remaining: dec(fv["lot_qty"].as_str().unwrap()),
        remaining_value: dec(fv["lot_value"].as_str().unwrap()),
        expiry_date: NaiveDate::from_ymd_opt(2026, 12, 31),
        received_at,
    };

    let mut sum_cost = Decimal::ZERO;
    for draw_val in fv["draws"].as_array().unwrap() {
        let draw_qty = dec(draw_val.as_str().unwrap());
        let res = allocate_fefo("BHN-01", draw_qty, ref_date, std::slice::from_ref(&lot))
            .expect("allocation succeeds");
        sum_cost += res.total_allocated_cost;
        lot.qty_remaining = res.allocations[0].qty_remaining_after;
        lot.remaining_value = res.allocations[0].remaining_value_after;
    }

    assert_eq!(sum_cost, dec(fv["expected_total_cost"].as_str().unwrap()));
    assert_eq!(
        lot.qty_remaining,
        dec(fv["expected_final_qty"].as_str().unwrap())
    );
    assert_eq!(
        lot.remaining_value,
        dec(fv["expected_final_value"].as_str().unwrap())
    );

    // Expired lot must be excluded -> InsufficientStock
    let expired_lot = InventoryLotInput {
        lot_id: Uuid::from_u128(2),
        item_id: "BHN-01".to_owned(),
        qty_remaining: dec("500"),
        remaining_value: dec("40000"),
        expiry_date: NaiveDate::from_ymd_opt(2026, 12, 18),
        received_at,
    };
    let err = allocate_fefo("BHN-01", dec("100"), ref_date, &[expired_lot])
        .expect_err("expired lot cannot be allocated");
    assert!(matches!(
        err,
        CoreError::InsufficientStock {
            shortage,
            ..
        } if shortage == dec("100")
    ));

    // Actual Yield = 0 single-source waste (ADR-017)
    let wv = &v["batch_actual_yield_zero_waste"];
    let costing = compute_actual_unit_cogs(
        dec(wv["total_consumed_cost"].as_str().unwrap()),
        dec(wv["actual_yield_qty"].as_str().unwrap()),
    )
    .expect("zero-yield costing succeeds");
    assert_eq!(costing.unit_cogs, None);
    assert_eq!(
        costing.waste_spoilage_expense,
        dec(wv["expected_waste_spoilage_expense"].as_str().unwrap())
    );
}

#[test]
fn state_machines_enforce_legal_and_reject_illegal_jumps() {
    assert!(validate_order_transition(
        OrderStatus::Completed,
        OrderStatus::Voided,
        OrderTransitionContext {
            is_same_accounting_period_or_open_shift: true,
            is_input_error_unhandled: true,
            has_damaged_food_return: false,
        }
    )
    .is_ok());
    // Reject Completed -> Voided when reason is not INPUT_ERROR_UNHANDLED
    assert!(matches!(
        validate_order_transition(
            OrderStatus::Completed,
            OrderStatus::Voided,
            OrderTransitionContext {
                is_same_accounting_period_or_open_shift: true,
                is_input_error_unhandled: false,
                has_damaged_food_return: false,
            }
        ),
        Err(CoreError::InvalidStateTransition {
            entity: "order",
            ..
        })
    ));
    // Reject Completed -> Voided when damaged food return is marked (SP-09)
    assert!(matches!(
        validate_order_transition(
            OrderStatus::Completed,
            OrderStatus::Voided,
            OrderTransitionContext {
                is_same_accounting_period_or_open_shift: true,
                is_input_error_unhandled: true,
                has_damaged_food_return: true,
            }
        ),
        Err(CoreError::InvalidStateTransition {
            entity: "order",
            ..
        })
    ));
    assert!(matches!(
        validate_order_transition(
            OrderStatus::Completed,
            OrderStatus::Voided,
            OrderTransitionContext {
                is_same_accounting_period_or_open_shift: false,
                is_input_error_unhandled: true,
                has_damaged_food_return: false,
            }
        ),
        Err(CoreError::InvalidStateTransition {
            entity: "order",
            ..
        })
    ));
    assert!(validate_order_transition(
        OrderStatus::Completed,
        OrderStatus::Refunded,
        OrderTransitionContext {
            is_same_accounting_period_or_open_shift: false,
            is_input_error_unhandled: false,
            has_damaged_food_return: true,
        }
    )
    .is_ok());
    assert!(validate_order_transition(
        OrderStatus::InProduction,
        OrderStatus::Voided,
        OrderTransitionContext::default()
    )
    .is_ok());
    assert!(matches!(
        validate_order_transition(
            OrderStatus::Draft,
            OrderStatus::Refunded,
            OrderTransitionContext::default()
        ),
        Err(CoreError::InvalidStateTransition { .. })
    ));

    assert!(validate_production_transition(
        ProductionBatchStatus::Planned,
        ProductionBatchStatus::InProgress
    )
    .is_ok());
    assert!(matches!(
        validate_production_transition(
            ProductionBatchStatus::Completed,
            ProductionBatchStatus::InProgress
        ),
        Err(CoreError::InvalidStateTransition {
            entity: "production_batch",
            ..
        })
    ));
}

#[test]
fn escpos_receipt_respects_paper_widths_and_markers() {
    let base_doc = ReceiptDocument {
        store_name: "Brownies Citra Artisan Bakery".to_owned(),
        outlet_name: "Outlet Utama Cilangkap".to_owned(),
        receipt_number: "POS-20261219-0001".to_owned(),
        timestamp_label: "19 Des 2026 11:20 WIB".to_owned(),
        cashier_name: "Siti".to_owned(),
        items: vec![ReceiptLineItem {
            name: "Brownies Citra Reguler 20x10".to_owned(),
            qty: dec("2"),
            unit_price: dec("55000"),
            line_total: dec("110000"),
            note: Some("Tanpa kacang".to_owned()),
        }],
        subtotal: dec("110000"),
        tax_amount: Decimal::ZERO,
        total: dec("110000"),
        paid_amount: dec("150000"),
        change_amount: dec("40000"),
        payment_method: "Tunai".to_owned(),
        footer_message: "Terima kasih!".to_owned(),
        paper_width: PaperWidth::Mm58,
    };

    for width in [PaperWidth::Mm58, PaperWidth::Mm80] {
        let mut doc = base_doc.clone();
        doc.paper_width = width;
        let text = render_receipt_text(&doc);
        for line in text.lines() {
            assert!(
                line.chars().count() <= width.columns(),
                "line exceeded {} cols: '{line}'",
                width.columns()
            );
        }
        let bytes = build_receipt_bytes(&doc);
        assert!(bytes.starts_with(&[0x1B, b'@']));
        assert!(bytes.ends_with(&[0x1D, b'V', 66, 0]));
    }
}

#[test]
fn order_pricing_computes_consistent_tax_service_and_delivery() {
    let taxed = compute_order_totals(OrderPricingInput {
        subtotal: dec("100000"),
        delivery_fee: dec("15000"),
        tax_enabled: true,
        tax_rate_pct: dec("10"),
        service_charge_pct: dec("5"),
    });
    assert_eq!(taxed.service_charge_amount, dec("5000.0000"));
    assert_eq!(taxed.tax_amount, dec("10500.0000"));
    assert_eq!(taxed.total_amount, dec("130500.0000"));

    let untaxed = compute_order_totals(OrderPricingInput {
        subtotal: dec("100000"),
        delivery_fee: Decimal::ZERO,
        tax_enabled: false,
        tax_rate_pct: dec("11"),
        service_charge_pct: dec("0"),
    });
    assert_eq!(untaxed.tax_amount, Decimal::ZERO);
    assert_eq!(untaxed.total_amount, dec("100000.0000"));
}
