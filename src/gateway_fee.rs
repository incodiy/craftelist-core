//! Pure server-authoritative payment gateway fee gross-up engine (`PRD-F-12`, `PRD-F-13`).
//!
//! Zero floating-point arithmetic (`rust_decimal` only), deterministic ceiling rounding
//! to whole Rupiah so tenants never absorb unintended fractional MDR shortages.

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FeeCalcMode {
    Flat,
    Percent,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FeeBearer {
    Customer,
    Merchant,
    Split,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelFeeRule {
    pub channel_code: String,
    pub label: String,
    pub category: String,
    pub default_enabled: bool,
    pub fee_mode: FeeCalcMode,
    pub flat_fee_amount: Decimal,
    /// Decimal percentage, e.g. `0.7` means 0.7%, `2.9` means 2.9%.
    pub percent_fee_rate: Decimal,
    pub include_ppn: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelFeeBreakdown {
    pub net_order_amount: Decimal,
    pub raw_fee_before_rounding: Decimal,
    pub total_gateway_fee: Decimal,
    pub customer_fee_amount: Decimal,
    pub merchant_fee_amount: Decimal,
    pub customer_total_charge: Decimal,
    pub merchant_net_received: Decimal,
    pub effective_tax_rate_percent: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderEndpointInfo {
    pub label: &'static str,
    pub url: &'static str,
}

/// Official allowlisted outbound API & SDK endpoints per provider × environment (anti-SSRF).
pub fn provider_endpoints(provider: &str, environment: &str) -> Vec<ProviderEndpointInfo> {
    let prov = provider.trim().to_ascii_uppercase();
    let is_prod = environment.trim().eq_ignore_ascii_case("PRODUCTION");
    match (prov.as_str(), is_prod) {
        ("MIDTRANS", false) => vec![
            ProviderEndpointInfo { label: "Core API Base URL (/v2)", url: "https://api.sandbox.midtrans.com/v2" },
            ProviderEndpointInfo { label: "Snap API Endpoint", url: "https://app.sandbox.midtrans.com/snap/v1/transactions" },
            ProviderEndpointInfo { label: "Snap.js Script URL", url: "https://app.sandbox.midtrans.com/snap/snap.js" },
        ],
        ("MIDTRANS", true) => vec![
            ProviderEndpointInfo { label: "Core API Base URL (/v2)", url: "https://api.midtrans.com/v2" },
            ProviderEndpointInfo { label: "Snap API Endpoint", url: "https://app.midtrans.com/snap/v1/transactions" },
            ProviderEndpointInfo { label: "Snap.js Script URL", url: "https://app.midtrans.com/snap/snap.js" },
        ],
        ("XENDIT", _) => vec![
            ProviderEndpointInfo { label: "API Base URL", url: "https://api.xendit.co" },
            ProviderEndpointInfo { label: "Hosted Invoice Endpoint", url: "https://api.xendit.co/v2/invoices" },
        ],
        ("ESPAY", false) => vec![
            ProviderEndpointInfo { label: "API Base URL", url: "https://sandbox-api.espay.id/rest" },
            ProviderEndpointInfo { label: "Hosted Invoice Endpoint", url: "https://sandbox-kit.espay.id/public/order/index" },
            ProviderEndpointInfo { label: "Embed Kit Script URL", url: "https://sandbox-kit.espay.id/public/signature/js" },
        ],
        ("ESPAY", true) => vec![
            ProviderEndpointInfo { label: "API Base URL", url: "https://api.espay.id/rest" },
            ProviderEndpointInfo { label: "Hosted Invoice Endpoint", url: "https://kit.espay.id/public/order/index" },
            ProviderEndpointInfo { label: "Embed Kit Script URL", url: "https://kit.espay.id/public/signature/js" },
        ],
        _ => Vec::new(),
    }
}

/// Validates key prefix strictly against selected provider & environment to prevent prod/sandbox mixups.
pub fn validate_provider_key_prefix(
    provider: &str,
    environment: &str,
    field: &str,
    value: &str,
) -> Result<(), String> {
    let prov = provider.trim().to_ascii_uppercase();
    let is_prod = environment.trim().eq_ignore_ascii_case("PRODUCTION");
    let v = value.trim();
    if v.is_empty() {
        return Ok(());
    }
    match (prov.as_str(), is_prod, field) {
        ("MIDTRANS", false, "client_key") => {
            if !v.starts_with("SB-Mid-client-") {
                return Err("Client Key Midtrans Sandbox wajib diawali 'SB-Mid-client-'".to_owned());
            }
        }
        ("MIDTRANS", true, "client_key") => {
            if !v.starts_with("Mid-client-") || v.starts_with("SB-") {
                return Err("Client Key Midtrans Production wajib diawali 'Mid-client-' (bukan SB-)".to_owned());
            }
        }
        ("MIDTRANS", false, "api_key") => {
            if !v.starts_with("SB-Mid-server-") {
                return Err("Server Key Midtrans Sandbox wajib diawali 'SB-Mid-server-'".to_owned());
            }
        }
        ("MIDTRANS", true, "api_key") => {
            if !v.starts_with("Mid-server-") || v.starts_with("SB-") {
                return Err("Server Key Midtrans Production wajib diawali 'Mid-server-' (bukan SB-)".to_owned());
            }
        }
        ("XENDIT", false, "client_key") => {
            if !v.starts_with("xnd_public_development_") {
                return Err("Public API Key Xendit Sandbox wajib diawali 'xnd_public_development_'".to_owned());
            }
        }
        ("XENDIT", true, "client_key") => {
            if !v.starts_with("xnd_public_production_") {
                return Err("Public API Key Xendit Production wajib diawali 'xnd_public_production_'".to_owned());
            }
        }
        ("XENDIT", false, "api_key") => {
            if !v.starts_with("xnd_development_") {
                return Err("Secret API Key Xendit Sandbox wajib diawali 'xnd_development_'".to_owned());
            }
        }
        ("XENDIT", true, "api_key") => {
            if !v.starts_with("xnd_production_") {
                return Err("Secret API Key Xendit Production wajib diawali 'xnd_production_'".to_owned());
            }
        }
        _ => {}
    }
    Ok(())
}

/// Default provider-specific payment channels & realistic Indonesian MDR schedules.
pub fn default_channel_rules(provider: &str) -> Vec<ChannelFeeRule> {
    let prov = provider.trim().to_ascii_uppercase();
    let d = |s: &str| Decimal::from_str_exact(s).unwrap_or(Decimal::ZERO);
    match prov.as_str() {
        "MIDTRANS" => vec![
            ChannelFeeRule { channel_code: "QRIS".into(), label: "QRIS Instant".into(), category: "QRIS".into(), default_enabled: true, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("0.7"), include_ppn: false, sort_order: 1 },
            ChannelFeeRule { channel_code: "GOPAY".into(), label: "GoPay".into(), category: "EWALLET".into(), default_enabled: false, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("2.0"), include_ppn: true, sort_order: 2 },
            ChannelFeeRule { channel_code: "SHOPEEPAY".into(), label: "ShopeePay".into(), category: "EWALLET".into(), default_enabled: false, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("2.0"), include_ppn: true, sort_order: 3 },
            ChannelFeeRule { channel_code: "BCA_VA".into(), label: "BCA Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 4 },
            ChannelFeeRule { channel_code: "MANDIRI_VA".into(), label: "Mandiri Bill / Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 5 },
            ChannelFeeRule { channel_code: "BNI_VA".into(), label: "BNI Virtual Account".into(), category: "VA".into(), default_enabled: false, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 6 },
            ChannelFeeRule { channel_code: "BRI_VA".into(), label: "BRI Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 7 },
            ChannelFeeRule { channel_code: "PERMATA_VA".into(), label: "Permata Virtual Account".into(), category: "VA".into(), default_enabled: false, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 8 },
            ChannelFeeRule { channel_code: "CREDIT_CARD".into(), label: "Credit / Debit Card".into(), category: "CARD".into(), default_enabled: false, fee_mode: FeeCalcMode::Mixed, flat_fee_amount: d("2000"), percent_fee_rate: d("2.9"), include_ppn: true, sort_order: 9 },
            ChannelFeeRule { channel_code: "HOSTED_CHECKOUT".into(), label: "Midtrans Snap Checkout (Hosted)".into(), category: "HOSTED".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 10 },
        ],
        "XENDIT" => vec![
            ChannelFeeRule { channel_code: "QRIS".into(), label: "QRIS Instant".into(), category: "QRIS".into(), default_enabled: true, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("0.7"), include_ppn: true, sort_order: 1 },
            ChannelFeeRule { channel_code: "EWALLET".into(), label: "E-Wallet (OVO, DANA, LinkAja, ShopeePay)".into(), category: "EWALLET".into(), default_enabled: false, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("1.5"), include_ppn: true, sort_order: 2 },
            ChannelFeeRule { channel_code: "BCA_VA".into(), label: "BCA Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 3 },
            ChannelFeeRule { channel_code: "MANDIRI_VA".into(), label: "Mandiri Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 4 },
            ChannelFeeRule { channel_code: "BNI_VA".into(), label: "BNI Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 5 },
            ChannelFeeRule { channel_code: "BRI_VA".into(), label: "BRI Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 6 },
            ChannelFeeRule { channel_code: "PERMATA_VA".into(), label: "Permata Virtual Account".into(), category: "VA".into(), default_enabled: false, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 7 },
            ChannelFeeRule { channel_code: "CREDIT_CARD".into(), label: "Credit / Debit Card".into(), category: "CARD".into(), default_enabled: false, fee_mode: FeeCalcMode::Mixed, flat_fee_amount: d("2000"), percent_fee_rate: d("2.9"), include_ppn: true, sort_order: 8 },
            ChannelFeeRule { channel_code: "HOSTED_CHECKOUT".into(), label: "Xendit Hosted Invoice (Redirect)".into(), category: "HOSTED".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 9 },
        ],
        "ESPAY" => vec![
            ChannelFeeRule { channel_code: "QRIS".into(), label: "QRIS Instant".into(), category: "QRIS".into(), default_enabled: true, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("0.7"), include_ppn: true, sort_order: 1 },
            ChannelFeeRule { channel_code: "EWALLET".into(), label: "E-Wallet (DANA, OVO, LinkAja)".into(), category: "EWALLET".into(), default_enabled: false, fee_mode: FeeCalcMode::Percent, flat_fee_amount: d("0"), percent_fee_rate: d("1.5"), include_ppn: true, sort_order: 2 },
            ChannelFeeRule { channel_code: "BCA_VA".into(), label: "BCA Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 3 },
            ChannelFeeRule { channel_code: "MANDIRI_VA".into(), label: "Mandiri Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 4 },
            ChannelFeeRule { channel_code: "BNI_VA".into(), label: "BNI Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 5 },
            ChannelFeeRule { channel_code: "BRI_VA".into(), label: "BRI Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 6 },
            ChannelFeeRule { channel_code: "PERMATA_VA".into(), label: "Permata Virtual Account".into(), category: "VA".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 7 },
            ChannelFeeRule { channel_code: "CREDIT_CARD".into(), label: "Credit / Debit Card".into(), category: "CARD".into(), default_enabled: false, fee_mode: FeeCalcMode::Mixed, flat_fee_amount: d("2000"), percent_fee_rate: d("2.9"), include_ppn: true, sort_order: 8 },
            ChannelFeeRule { channel_code: "HOSTED_CHECKOUT".into(), label: "Espay Hosted Checkout (SendInvoice)".into(), category: "HOSTED".into(), default_enabled: true, fee_mode: FeeCalcMode::Flat, flat_fee_amount: d("4000"), percent_fee_rate: d("0"), include_ppn: true, sort_order: 9 },
        ],
        _ => Vec::new(),
    }
}

/// Parameter struct for exact gateway fee gross-up & bearer split calculation.
#[derive(Debug, Clone, Copy)]
pub struct ChannelFeeInput {
    pub net_order_amount: Decimal,
    pub fee_mode: FeeCalcMode,
    pub flat_fee_amount: Decimal,
    pub percent_fee_rate: Decimal,
    pub include_ppn: bool,
    pub tax_rate_percent: Decimal,
    pub bearer: FeeBearer,
    pub split_merchant_pct: Decimal,
}

/// Calculates exact gross-up fee & bearer split using `rust_decimal` (zero floating-point).
pub fn calculate_channel_fee(input: ChannelFeeInput) -> Result<ChannelFeeBreakdown, CoreError> {
    let ChannelFeeInput {
        net_order_amount,
        fee_mode,
        flat_fee_amount,
        percent_fee_rate,
        include_ppn,
        tax_rate_percent,
        bearer,
        split_merchant_pct,
    } = input;
    if net_order_amount < Decimal::ZERO {
        return Err(CoreError::InvalidInput("Nominal order tidak boleh negatif".into()));
    }
    if flat_fee_amount < Decimal::ZERO || percent_fee_rate < Decimal::ZERO {
        return Err(CoreError::InvalidInput("Tarif biaya gateway tidak boleh negatif".into()));
    }
    if tax_rate_percent < Decimal::ZERO || tax_rate_percent > Decimal::from(50) {
        return Err(CoreError::InvalidInput("Tarif pajak fee harus antara 0% dan 50%".into()));
    }
    if split_merchant_pct < Decimal::ZERO || split_merchant_pct > Decimal::from(100) {
        return Err(CoreError::InvalidInput("Persentase split merchant harus 0%-100%".into()));
    }

    let hundred = Decimal::from(100);
    let tax_mult = if include_ppn {
        Decimal::ONE + (tax_rate_percent / hundred)
    } else {
        Decimal::ONE
    };

    let f_raw = match fee_mode {
        FeeCalcMode::Flat | FeeCalcMode::Mixed => flat_fee_amount,
        FeeCalcMode::Percent => Decimal::ZERO,
    };
    let p_raw = match fee_mode {
        FeeCalcMode::Percent | FeeCalcMode::Mixed => percent_fee_rate / hundred,
        FeeCalcMode::Flat => Decimal::ZERO,
    };

    let f_eff = f_raw * tax_mult;
    let r_eff = p_raw * tax_mult;
    if r_eff >= Decimal::from_str_exact("0.50").unwrap_or(Decimal::ONE) {
        return Err(CoreError::InvalidInput("Persentase biaya efektif melebihi batas aman 50%".into()));
    }

    let raw_fee = if net_order_amount.is_zero() {
        Decimal::ZERO
    } else {
        let total = (net_order_amount + f_eff) / (Decimal::ONE - r_eff);
        (total - net_order_amount).max(Decimal::ZERO)
    };

    // Round up to nearest integer Rupiah so merchant never loses fractional MDR.
    let total_gateway_fee = raw_fee.round_dp_with_strategy(0, RoundingStrategy::ToPositiveInfinity);

    let (customer_fee, merchant_fee) = match bearer {
        FeeBearer::Customer => (total_gateway_fee, Decimal::ZERO),
        FeeBearer::Merchant => (Decimal::ZERO, total_gateway_fee),
        FeeBearer::Split => {
            let m_share = (total_gateway_fee * (split_merchant_pct / hundred))
                .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero);
            let c_share = (total_gateway_fee - m_share).max(Decimal::ZERO);
            (c_share, m_share)
        }
    };

    Ok(ChannelFeeBreakdown {
        net_order_amount,
        raw_fee_before_rounding: raw_fee.round_dp(4),
        total_gateway_fee,
        customer_fee_amount: customer_fee,
        merchant_fee_amount: merchant_fee,
        customer_total_charge: net_order_amount + customer_fee,
        merchant_net_received: (net_order_amount - merchant_fee).max(Decimal::ZERO),
        effective_tax_rate_percent: if include_ppn { tax_rate_percent } else { Decimal::ZERO },
    })
}

/// Safe conversion helper for UI latency hints / diagnostics.
pub fn fee_to_i64(val: Decimal) -> i64 {
    val.round_dp(0).to_i64().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Decimal {
        Decimal::from_str_exact(s).unwrap()
    }

    #[test]
    fn matches_reference_gross_up_vectors_exactly() {
        let n = dec("500000");
        let ppn = dec("11");

        // Midtrans QRIS 0.7%, no PPN -> Rp 3.525
        let qris_m = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Percent, flat_fee_amount: dec("0"), percent_fee_rate: dec("0.7"), include_ppn: false, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(qris_m.total_gateway_fee, dec("3525"));

        // Midtrans GoPay 2.0% + PPN 11% -> Rp 11.353
        let gopay = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Percent, flat_fee_amount: dec("0"), percent_fee_rate: dec("2.0"), include_ppn: true, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(gopay.total_gateway_fee, dec("11353"));

        // VA Flat Rp 4.000 + PPN 11% -> Rp 4.440
        let va = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Flat, flat_fee_amount: dec("4000"), percent_fee_rate: dec("0"), include_ppn: true, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(va.total_gateway_fee, dec("4440"));

        // Card Mixed Rp 2.000 + 2.9% + PPN 11% -> Rp 18.925
        let card = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Mixed, flat_fee_amount: dec("2000"), percent_fee_rate: dec("2.9"), include_ppn: true, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(card.total_gateway_fee, dec("18925"));

        // Xendit QRIS 0.7% + PPN 11% -> Rp 3.916
        let qris_x = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Percent, flat_fee_amount: dec("0"), percent_fee_rate: dec("0.7"), include_ppn: true, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(qris_x.total_gateway_fee, dec("3916"));

        // Xendit E-Wallet 1.5% + PPN 11% -> Rp 8.466
        let ew = calculate_channel_fee(ChannelFeeInput { net_order_amount: n, fee_mode: FeeCalcMode::Percent, flat_fee_amount: dec("0"), percent_fee_rate: dec("1.5"), include_ppn: true, tax_rate_percent: ppn, bearer: FeeBearer::Customer, split_merchant_pct: dec("50") }).unwrap();
        assert_eq!(ew.total_gateway_fee, dec("8466"));
    }

    #[test]
    fn supports_merchant_and_split_bearers_and_configurable_tax() {
        let b = calculate_channel_fee(ChannelFeeInput { net_order_amount: dec("100000"), fee_mode: FeeCalcMode::Flat, flat_fee_amount: dec("4000"), percent_fee_rate: dec("0"), include_ppn: true, tax_rate_percent: dec("12"), bearer: FeeBearer::Split, split_merchant_pct: dec("40") }).unwrap();
        // 4000 * 1.12 = 4480 -> merchant 40% = 1792, customer = 2688
        assert_eq!(b.total_gateway_fee, dec("4480"));
        assert_eq!(b.merchant_fee_amount, dec("1792"));
        assert_eq!(b.customer_fee_amount, dec("2688"));
        assert_eq!(b.customer_total_charge, dec("102688"));
        assert_eq!(b.merchant_net_received, dec("98208"));
    }

    #[test]
    fn validates_provider_key_prefixes_strictly() {
        assert!(validate_provider_key_prefix("MIDTRANS", "SANDBOX", "client_key", "Mid-client-abc").is_err());
        assert!(validate_provider_key_prefix("MIDTRANS", "SANDBOX", "client_key", "SB-Mid-client-abc").is_ok());
        assert!(validate_provider_key_prefix("MIDTRANS", "PRODUCTION", "api_key", "SB-Mid-server-abc").is_err());
        assert!(validate_provider_key_prefix("XENDIT", "PRODUCTION", "api_key", "xnd_development_abc").is_err());
        assert!(validate_provider_key_prefix("XENDIT", "PRODUCTION", "api_key", "xnd_production_abc").is_ok());
    }

    #[test]
    fn espay_defaults_have_no_xendit_label_leak() {
        let espay = default_channel_rules("ESPAY");
        assert!(espay.iter().all(|c| !c.label.to_ascii_lowercase().contains("xendit")));
        assert!(espay.iter().any(|c| c.channel_code == "HOSTED_CHECKOUT"));
    }
}
