use craftelist_core::{compute_bep_projection, BepLayerStatus, BepProjectionInput, CoreError};
use rust_decimal::Decimal;

fn d(s: &str) -> Decimal {
    Decimal::from_str_exact(s).unwrap()
}

fn base_input() -> BepProjectionInput {
    BepProjectionInput {
        selling_price_unit: d("13711"),
        hpp_batch_high: d("10075"),
        variable_cost_per_unit: d("6500"),
        active_hpp_unit_high: d("10075"),
        monthly_fixed_cost: d("8500000"),
        expense_share_pct: d("20"),
        capital_amount: d("27700000"),
        capital_share_pct: d("20"),
        daily_target_units: Some(d("30")),
        target_payback_months: Some(d("3")),
        days_per_month: None,
        payback_after_fixed_bep: false,
    }
}

#[test]
fn bep_3_layer_happy_path_exact_math_no_double_counting() {
    let out = compute_bep_projection(&base_input()).unwrap();
    assert_eq!(out.batch_status, BepLayerStatus::Ok);
    assert_eq!(out.bep_batch_units, Some(1));
    assert_eq!(out.contribution_margin_unit, "7211");
    assert_eq!(out.allocated_monthly_fixed_cost, "1700000");
    assert_eq!(out.monthly_ops_status, BepLayerStatus::Ok);
    assert_eq!(out.bep_monthly_units, Some(236));
    assert_eq!(out.bep_monthly_daily_avg.as_deref(), Some("7.87"));
    assert_eq!(out.net_profit_unit_high, "3636");
    assert_eq!(out.effective_capital, "5540000");
    assert_eq!(out.payback_status, BepLayerStatus::Ok);
    assert_eq!(out.payback_units, Some(1524));
    assert_eq!(out.estimated_payback_days, Some(51));
    assert_eq!(out.estimated_payback_months.as_deref(), Some("1.7"));
    assert_eq!(out.required_units_per_day, Some(17));
}

#[test]
fn bep_reports_non_positive_margin_without_panicking() {
    let mut inp = base_input();
    inp.selling_price_unit = d("6000");
    let out = compute_bep_projection(&inp).unwrap();
    assert_eq!(out.batch_status, BepLayerStatus::Ok);
    assert_eq!(out.bep_batch_units, Some(2));
    assert_eq!(out.monthly_ops_status, BepLayerStatus::NonPositiveMargin);
    assert_eq!(out.bep_monthly_units, None);
    assert_eq!(out.payback_status, BepLayerStatus::NonPositiveMargin);
    assert_eq!(out.payback_units, None);
}

#[test]
fn bep_handles_zero_price_zero_capital_and_zero_daily_target() {
    let mut zero_price = base_input();
    zero_price.selling_price_unit = d("0");
    let zp = compute_bep_projection(&zero_price).unwrap();
    assert_eq!(zp.batch_status, BepLayerStatus::InvalidPrice);
    assert_eq!(zp.monthly_ops_status, BepLayerStatus::InvalidPrice);
    assert_eq!(zp.payback_status, BepLayerStatus::InvalidPrice);

    let mut zero_cap = base_input();
    zero_cap.capital_amount = d("0");
    zero_cap.monthly_fixed_cost = d("0");
    let zc = compute_bep_projection(&zero_cap).unwrap();
    assert_eq!(zc.monthly_ops_status, BepLayerStatus::Ok);
    assert_eq!(zc.bep_monthly_units, Some(0));
    assert_eq!(zc.payback_status, BepLayerStatus::ZeroCapital);

    let mut zero_daily = base_input();
    zero_daily.daily_target_units = Some(d("0"));
    let zd = compute_bep_projection(&zero_daily).unwrap();
    assert_eq!(zd.payback_status, BepLayerStatus::ZeroDailyTarget);
    assert_eq!(zd.payback_units, Some(1524));
    assert_eq!(zd.estimated_payback_days, None);
    assert_eq!(zd.required_units_per_day, Some(17));
}

#[test]
fn bep_rejects_negative_and_out_of_range_share() {
    let mut bad_share = base_input();
    bad_share.expense_share_pct = d("101");
    assert!(matches!(
        compute_bep_projection(&bad_share),
        Err(CoreError::InvalidInput(_))
    ));

    let mut neg_cap = base_input();
    neg_cap.capital_amount = d("-100");
    assert!(matches!(
        compute_bep_projection(&neg_cap),
        Err(CoreError::NegativeValueNotAllowed { .. })
    ));

    let mut bad_days = base_input();
    bad_days.days_per_month = Some(32);
    assert!(matches!(
        compute_bep_projection(&bad_days),
        Err(CoreError::InvalidInput(_))
    ));
}

#[test]
fn bep_supports_custom_working_days_and_conservative_after_fixed_bep() {
    let mut inp = base_input();
    inp.days_per_month = Some(26);
    inp.payback_after_fixed_bep = true;
    let out = compute_bep_projection(&inp).unwrap();
    assert_eq!(out.days_per_month_used, 26);
    assert!(out.payback_after_fixed_bep_used);
    assert_eq!(out.bep_monthly_units, Some(236));
    assert_eq!(out.bep_monthly_daily_avg.as_deref(), Some("9.08"));
    // 1524 base payback + 236 monthly BEP buffer = 1760 units
    assert_eq!(out.payback_units, Some(1760));
    assert_eq!(out.estimated_payback_days, Some(59));
    assert_eq!(out.required_units_per_day, Some(23));
}
