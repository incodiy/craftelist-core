//! Exact 6/6 BROCIT_SYSTEM_v2.1.xlsx parity verification in `craftelist-core`
//! covering `BCG-REG`, `BCG-LRG`, `BCG-MIK`, `BCG-EKO`, `BCV-NIS`, and `BCV-PLS`.

use std::str::FromStr;

use craftelist_core::{
    simulate_hpp, ComponentKind, HppSimulationRequest, OverheadPercentages, RecipeLineInput,
};
use rust_decimal::Decimal;

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).expect("valid decimal")
}

fn line(code: &str, qty: &str, unit_cost: &str, is_pkg: bool) -> RecipeLineInput {
    RecipeLineInput {
        item_code: code.to_owned(),
        item_name: code.to_owned(),
        kind: if is_pkg {
            ComponentKind::Packaging
        } else {
            ComponentKind::RawMaterial
        },
        qty_per_recipe: d(qty),
        unit_cost: Some(d(unit_cost)),
        package_price: None,
        package_size: None,
        weight_grams_per_unit: if is_pkg {
            Decimal::ZERO
        } else if code == "BHN-05" {
            d("50")
        } else {
            Decimal::ONE
        },
        scale_with_multiplier: !is_pkg,
        sub_recipe: None,
    }
}

struct BrocitCase<'a> {
    sku: &'a str,
    mult: &'a str,
    yield_qty: &'a str,
    l_lo: &'a str,
    l_hi: &'a str,
    o_lo: &'a str,
    o_hi: &'a str,
    risk: &'a str,
    p_lo: &'a str,
    p_hi: &'a str,
    sell: &'a str,
    exp_hpp_unit_round: &'a str,
    lines: Vec<RecipeLineInput>,
}

#[test]
fn brocit_all_six_scenarios_match_workbook_exact() {
    let raw = |c, q, u| line(c, q, u, false);
    let pkg = |c, q, u| line(c, q, u, true);

    let cases = [
        BrocitCase {
            sku: "BCG-REG",
            mult: "4",
            yield_qty: "5",
            l_lo: "0.20",
            l_hi: "0.30",
            o_lo: "0.10",
            o_hi: "0.20",
            risk: "0.05",
            p_lo: "0.30",
            p_hi: "0.50",
            sell: "55000",
            exp_hpp_unit_round: "35027",
            lines: vec![
                raw("BHN-01", "150", "80"),
                raw("BHN-02", "30", "22.5"),
                raw("BHN-03", "0", "248.8889"),
                raw("BHN-04", "60", "45"),
                raw("BHN-05", "2", "1875"),
                raw("BHN-06", "100", "20"),
                raw("BHN-07", "1", "15"),
                raw("BHN-08", "100", "13"),
                raw("BHN-09", "0", "1100"),
                raw("BHN-10", "20", "272.7273"),
                raw("BHN-12", "5", "220"),
                raw("BHN-13", "5", "60"),
                raw("BHN-15", "0", "70"),
                raw("BHN-16", "5", "110"),
                pkg("KMS-02", "5", "2000"),
                pkg("KMS-04", "5", "70"),
            ],
        },
        BrocitCase {
            sku: "BCG-LRG",
            mult: "4",
            yield_qty: "2.5",
            l_lo: "0.20",
            l_hi: "0.30",
            o_lo: "0.10",
            o_hi: "0.20",
            risk: "0.05",
            p_lo: "0.28",
            p_hi: "0.50",
            sell: "90000",
            exp_hpp_unit_round: "71814",
            lines: vec![
                raw("BHN-01", "150", "80"),
                raw("BHN-02", "30", "22.5"),
                raw("BHN-03", "0", "248.8889"),
                raw("BHN-04", "60", "45"),
                raw("BHN-05", "2", "1875"),
                raw("BHN-06", "100", "20"),
                raw("BHN-07", "1", "15"),
                raw("BHN-08", "100", "13"),
                raw("BHN-09", "0", "1100"),
                raw("BHN-10", "20", "272.7273"),
                raw("BHN-12", "5", "220"),
                raw("BHN-13", "5", "60"),
                raw("BHN-15", "5", "70"),
                raw("BHN-16", "5", "110"),
                pkg("KMS-03", "3", "4000"),
                pkg("KMS-04", "3", "70"),
            ],
        },
        BrocitCase {
            sku: "BCG-MIK",
            mult: "1",
            yield_qty: "12",
            l_lo: "0.20",
            l_hi: "0.30",
            o_lo: "0.10",
            o_hi: "0.20",
            risk: "0.05",
            p_lo: "0.30",
            p_hi: "0.50",
            sell: "7500",
            exp_hpp_unit_round: "4582",
            lines: vec![
                raw("BHN-01", "200", "80"),
                raw("BHN-02", "60", "22.5"),
                raw("BHN-04", "75", "45"),
                raw("BHN-05", "3", "1875"),
                raw("BHN-06", "150", "20"),
                raw("BHN-07", "1", "15"),
                raw("BHN-08", "150", "13"),
                raw("BHN-10", "15", "272.7273"),
                raw("BHN-12", "10", "220"),
                raw("BHN-13", "10", "60"),
                pkg("KMS-01", "12", "140"),
                pkg("KMS-04", "12", "70"),
            ],
        },
        BrocitCase {
            sku: "BCG-EKO",
            mult: "1",
            yield_qty: "1",
            l_lo: "0.20",
            l_hi: "0.30",
            o_lo: "0.10",
            o_hi: "0.20",
            risk: "0.05",
            p_lo: "0.30",
            p_hi: "0.50",
            sell: "45000",
            exp_hpp_unit_round: "31672",
            lines: vec![
                raw("BHN-01", "100", "80"),
                raw("BHN-02", "30", "22.5"),
                raw("BHN-04", "37.5", "45"),
                raw("BHN-05", "2", "1875"),
                raw("BHN-06", "90", "20"),
                raw("BHN-07", "0.5", "15"),
                raw("BHN-08", "75", "13"),
                raw("BHN-10", "7.5", "272.7273"),
                raw("BHN-12", "7", "220"),
                raw("BHN-13", "7", "60"),
                raw("BHN-15", "7", "70"),
                pkg("KMS-02", "1", "2000"),
                pkg("KMS-04", "1", "70"),
            ],
        },
        BrocitCase {
            sku: "BCV-NIS",
            mult: "1.5",
            yield_qty: "2",
            l_lo: "0.20",
            l_hi: "0.30",
            o_lo: "0.10",
            o_hi: "0.20",
            risk: "0.05",
            p_lo: "0.30",
            p_hi: "0.50",
            sell: "85000",
            exp_hpp_unit_round: "31631",
            lines: vec![
                raw("BHN-01", "150", "80"),
                raw("BHN-02", "30", "22.5"),
                raw("BHN-04", "60", "45"),
                raw("BHN-05", "2", "1875"),
                raw("BHN-06", "100", "20"),
                raw("BHN-07", "1", "15"),
                raw("BHN-08", "100", "13"),
                raw("BHN-10", "15", "272.7273"),
                raw("BHN-12", "5", "220"),
                raw("BHN-13", "5", "60"),
                raw("BHN-16", "5", "110"),
                pkg("KMS-02", "2", "2000"),
                pkg("KMS-04", "2", "70"),
            ],
        },
        BrocitCase {
            sku: "BCV-PLS",
            mult: "1",
            yield_qty: "12",
            l_lo: "0.15",
            l_hi: "0.30",
            o_lo: "0.15",
            o_hi: "0.35",
            risk: "0.05",
            p_lo: "0.90",
            p_hi: "1.00",
            sell: "5000",
            exp_hpp_unit_round: "3268",
            lines: vec![
                raw("BHN-01", "150", "80"),
                raw("BHN-02", "30", "22.5"),
                raw("BHN-04", "60", "45"),
                raw("BHN-05", "2", "1875"),
                raw("BHN-06", "100", "20"),
                raw("BHN-07", "1", "15"),
                raw("BHN-08", "100", "13"),
                raw("BHN-10", "15", "272.7273"),
                pkg("KMS-01", "12", "140"),
                pkg("KMS-04", "12", "70"),
            ],
        },
    ];

    for c in cases {
        let req = HppSimulationRequest {
            sku_code: c.sku.to_owned(),
            default_recipe_multiplier: d(c.mult),
            default_yield_qty: d(c.yield_qty),
            recipe_multiplier_override: None,
            selling_price_low: d(c.sell),
            selling_price_high: d(c.sell),
            selling_price_override: None,
            overheads: OverheadPercentages {
                labor_low: d(c.l_lo),
                labor_high: d(c.l_hi),
                ops_low: d(c.o_lo),
                ops_high: d(c.o_hi),
                risk: d(c.risk),
                profit_low: d(c.p_lo),
                profit_high: d(c.p_hi),
                benchmark_margin: d("0.36"),
            },
            lines: c.lines,
            substitutions: Vec::new(),
        };
        let res = simulate_hpp(&req).expect("simulation succeeds");
        assert_eq!(
            res.hpp_murni_unit_low_rounded,
            d(c.exp_hpp_unit_round),
            "SKU {} HPP mismatch",
            c.sku
        );
        assert!(!res.is_margin_erosion, "SKU {} should have positive margin", c.sku);
    }
}

#[test]
fn hpp_substitution_updates_name_and_option_b_target_profit_is_monotonic() {
    let req = HppSimulationRequest {
        sku_code: "TEST-SUB".to_owned(),
        default_recipe_multiplier: d("4"),
        default_yield_qty: d("5"),
        recipe_multiplier_override: None,
        selling_price_low: d("55000"),
        selling_price_high: d("55000"),
        selling_price_override: None,
        overheads: OverheadPercentages {
            labor_low: d("0.20"),
            labor_high: d("0.30"),
            ops_low: d("0.10"),
            ops_high: d("0.20"),
            risk: d("0.05"),
            profit_low: d("0.30"),
            profit_high: d("0.50"),
            benchmark_margin: d("0.36"),
        },
        lines: vec![RecipeLineInput {
            item_code: "BHN-10".to_owned(),
            item_name: "Cokelat Bubuk (Van Houten)".to_owned(),
            kind: ComponentKind::RawMaterial,
            qty_per_recipe: d("20"),
            unit_cost: Some(d("272.7273")),
            package_price: None,
            package_size: None,
            weight_grams_per_unit: Decimal::ONE,
            scale_with_multiplier: true,
            sub_recipe: None,
        }],
        substitutions: vec![craftelist_core::SubstitutionRule {
            source_item_code: "BHN-10".to_owned(),
            replacement_item_code: "BHN-11".to_owned(),
            replacement_item_name: Some("Cokelat Bubuk (Bensdorp)".to_owned()),
            replacement_unit_cost: Some(d("105")),
            replacement_package_price: None,
            replacement_package_size: None,
        }],
    };
    let res = simulate_hpp(&req).expect("sub simulation ok");
    assert_eq!(res.expanded_lines[0].item_code, "BHN-11");
    assert_eq!(res.expanded_lines[0].item_name, "Cokelat Bubuk (Bensdorp)");
    assert_eq!(res.expanded_lines[0].substituted_from.as_deref(), Some("BHN-10"));
    assert_eq!(res.target_profit_batch_high, (res.hpp_murni_batch_high * d("0.50")).round_dp(4));
    assert!(res.recommended_price_unit_high >= res.recommended_price_unit_low);

    // Equal low/high profit & overheads must yield exact equal recommended prices (no inversion).
    let mut eq_req = req.clone();
    eq_req.substitutions.clear();
    eq_req.overheads.labor_high = d("0.20");
    eq_req.overheads.ops_high = d("0.10");
    eq_req.overheads.profit_low = d("0.40");
    eq_req.overheads.profit_high = d("0.40");
    let eq_res = simulate_hpp(&eq_req).expect("equal overhead sim ok");
    assert_eq!(eq_res.recommended_price_unit_low, eq_res.recommended_price_unit_high);
}
