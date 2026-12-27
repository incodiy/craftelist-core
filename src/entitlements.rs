//! Pure domain rules for Dynamic Feature Entitlements (`ADR-022`, `PRD-F-34`).
//!
//! Zero I/O, zero hardcode tier policy: callers pass plan/override records from PostgreSQL.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ModuleTier {
    Off,
    Lite,
    Full,
}

impl ModuleTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Lite => "LITE",
            Self::Full => "FULL",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "OFF" => Ok(Self::Off),
            "LITE" => Ok(Self::Lite),
            "FULL" => Ok(Self::Full),
            other => Err(CoreError::InvalidInput(format!(
                "Tier modul tidak dikenal: {other}"
            ))),
        }
    }

    pub fn is_enabled(self) -> bool {
        self > Self::Off
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HrEntitlementConfig {
    #[serde(default)]
    pub kiosk_mode_enabled: bool,
    #[serde(default)]
    pub dual_approval_payroll: bool,
    #[serde(default)]
    pub max_employees: Option<u32>,
    #[serde(default)]
    pub allow_ter_payroll: bool,
    #[serde(default)]
    pub allow_leave_overtime: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinanceEntitlementConfig {
    #[serde(default)]
    pub allow_gl: bool,
    #[serde(default)]
    pub allow_b2b_ar: bool,
    #[serde(default)]
    pub allow_gateway_reconciliation: bool,
    #[serde(default)]
    pub allow_capex_depreciation: bool,
    #[serde(default)]
    pub allow_year_end_closing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportingEntitlementConfig {
    #[serde(default)]
    pub max_range_days: Option<u32>,
    #[serde(default)]
    pub allow_multi_outlet_compare: bool,
    #[serde(default)]
    pub allow_pdf_async: bool,
    #[serde(default)]
    pub allow_schedules: bool,
    #[serde(default)]
    pub allow_enterprise_reports: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhiteLabelEntitlementConfig {
    #[serde(default)]
    pub custom_domain_enabled: bool,
    #[serde(default)]
    pub hide_powered_by: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultiLevelBomEntitlementConfig {
    #[serde(default = "default_bom_depth")]
    pub max_nesting_depth: u32,
}

fn default_bom_depth() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedEntitlement {
    pub active_tier: ModuleTier,
    pub archived_tiers: Vec<ModuleTier>,
    pub config: Value,
    pub override_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyEvaluation {
    pub blocks: Vec<String>,
    pub warnings: Vec<String>,
}

/// Validates that `tier` belongs to the module's configured `allowed_tiers`.
pub fn validate_allowed_tier(
    tier: ModuleTier,
    allowed_tiers: &[ModuleTier],
) -> Result<(), CoreError> {
    if allowed_tiers.contains(&tier) {
        Ok(())
    } else {
        let allowed = allowed_tiers
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        Err(CoreError::InvalidInput(format!(
            "Tier {} tidak diizinkan untuk modul ini (pilihan valid: {allowed})",
            tier.as_str()
        )))
    }
}

/// Validates a JSON object against the strongly typed config struct for `module_code`.
pub fn validate_module_config(module_code: &str, config: &Value) -> Result<(), CoreError> {
    if !config.is_object() {
        return Err(CoreError::InvalidInput(
            "config_json harus berupa objek JSON".to_owned(),
        ));
    }
    let result = match module_code {
        "hr" => serde_json::from_value::<HrEntitlementConfig>(config.clone()).map(|_| ()),
        "finance" => serde_json::from_value::<FinanceEntitlementConfig>(config.clone()).map(|_| ()),
        "reporting" => {
            serde_json::from_value::<ReportingEntitlementConfig>(config.clone()).map(|_| ())
        }
        "white_label" => {
            serde_json::from_value::<WhiteLabelEntitlementConfig>(config.clone()).map(|_| ())
        }
        "multi_level_bom" => {
            let parsed = serde_json::from_value::<MultiLevelBomEntitlementConfig>(config.clone());
            if let Ok(ref cfg) = parsed {
                if cfg.max_nesting_depth == 0 || cfg.max_nesting_depth > 10 {
                    return Err(CoreError::InvalidInput(
                        "max_nesting_depth harus antara 1 dan 10".to_owned(),
                    ));
                }
            }
            parsed.map(|_| ())
        }
        _ => Ok(()),
    };
    result.map_err(|e| {
        CoreError::InvalidInput(format!(
            "Konfigurasi modul '{module_code}' tidak valid: {e}"
        ))
    })
}

/// Performs top-level key shallow merge so tenant overrides patch individual keys
/// instead of discarding unrelated plan defaults (`ADR-022`).
pub fn shallow_merge_json(base: &Value, override_val: &Value) -> Value {
    let mut out = match base.as_object() {
        Some(map) => map.clone(),
        None => Map::new(),
    };
    if let Some(ov) = override_val.as_object() {
        for (k, v) in ov {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// Computes non-scalar entitlement resolution (`active_tier` + `archived_tiers`).
/// Historical tiers strictly greater than `active_tier` remain readable & exportable (`ARCHIVE_READ_ONLY`).
pub fn resolve_entitlement(
    plan_tier: ModuleTier,
    plan_config: &Value,
    override_tier: Option<ModuleTier>,
    override_config: Option<&Value>,
    override_active: bool,
    historical_tiers: &[ModuleTier],
) -> ResolvedEntitlement {
    let (active_tier, config) = if override_active {
        let tier = override_tier.unwrap_or(plan_tier);
        let merged = match override_config {
            Some(ov) if ov.is_object() => shallow_merge_json(plan_config, ov),
            _ => plan_config.clone(),
        };
        (tier, merged)
    } else {
        (plan_tier, plan_config.clone())
    };

    let mut archived: Vec<ModuleTier> = historical_tiers
        .iter()
        .copied()
        .filter(|t| *t > active_tier && *t > ModuleTier::Off)
        .collect();
    archived.sort();
    archived.dedup();

    ResolvedEntitlement {
        active_tier,
        archived_tiers: archived,
        config,
        override_active,
    }
}

/// Caps Redis cache TTL to the remaining lifetime of the earliest expiring override.
/// Returns `0` when already expired so callers skip writing stale cache entries.
pub fn compute_cache_ttl_seconds(default_ttl: u64, seconds_to_override_expiry: Option<i64>) -> u64 {
    match seconds_to_override_expiry {
        None => default_ttl,
        Some(secs) if secs <= 0 => 0,
        Some(secs) => default_ttl.min(secs as u64),
    }
}

/// Evaluates cross-module dependency guards prior to lowering/disabling a module (`ADR-022`, `SP-13`).
pub fn evaluate_dependency_guards(
    module_code: &str,
    target_tier: ModuleTier,
    active_tempo_po_count: i64,
    has_supplier_payment_history: bool,
    effective_finance_tier: ModuleTier,
) -> DependencyEvaluation {
    let mut blocks = Vec::new();
    let mut warnings = Vec::new();

    if module_code == "finance"
        && target_tier == ModuleTier::Off
        && (active_tempo_po_count > 0 || has_supplier_payment_history)
    {
        blocks.push(format!(
            "Tidak dapat menonaktifkan modul Keuangan: masih terdapat {active_tempo_po_count} PO TEMPO aktif atau riwayat pembayaran supplier. Gunakan minimal tier LITE agar pelunasan tetap berjalan."
        ));
    }

    if module_code == "reporting"
        && target_tier == ModuleTier::Off
        && effective_finance_tier >= ModuleTier::Lite
    {
        warnings.push(
            "Modul Keuangan masih aktif; ringkasan Laba Rugi dasar tetap dapat dilihat read-only dari Buku Kas agar tidak memutus alur eksisting."
                .to_owned(),
        );
    }

    if module_code == "hr"
        && target_tier == ModuleTier::Full
        && effective_finance_tier == ModuleTier::Off
    {
        warnings.push(
            "Modul Keuangan nonaktif; Payroll tetap berjalan dengan posting_mode_snapshot = 'NONE' tanpa posting otomatis ke Buku Kas atau GL."
                .to_owned(),
        );
    }

    DependencyEvaluation { blocks, warnings }
}

/// Checks whether a tenant may read or mutate a feature gated by `required_tier`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision {
    Allow,
    ArchiveReadOnly,
    NotEntitled,
}

pub fn check_entitlement_access(
    resolved: &ResolvedEntitlement,
    required_tier: ModuleTier,
    is_mutation: bool,
) -> AccessDecision {
    if resolved.active_tier >= required_tier {
        return AccessDecision::Allow;
    }
    let is_archived = resolved.archived_tiers.iter().any(|t| *t >= required_tier);
    if is_archived && !is_mutation {
        return AccessDecision::Allow;
    }
    if is_archived && is_mutation {
        return AccessDecision::ArchiveReadOnly;
    }
    AccessDecision::NotEntitled
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn downgrade_preserves_archived_tiers_and_upgrade_clears_them() {
        let base = json!({"allow_gl": true, "allow_b2b_ar": true});
        let ov = json!({"allow_gl": false});
        let downgraded = resolve_entitlement(
            ModuleTier::Full,
            &base,
            Some(ModuleTier::Lite),
            Some(&ov),
            true,
            &[ModuleTier::Lite, ModuleTier::Full],
        );
        assert_eq!(downgraded.active_tier, ModuleTier::Lite);
        assert_eq!(downgraded.archived_tiers, vec![ModuleTier::Full]);
        assert_eq!(
            downgraded.config,
            json!({"allow_gl": false, "allow_b2b_ar": true})
        );
        assert_eq!(
            check_entitlement_access(&downgraded, ModuleTier::Full, false),
            AccessDecision::Allow
        );
        assert_eq!(
            check_entitlement_access(&downgraded, ModuleTier::Full, true),
            AccessDecision::ArchiveReadOnly
        );

        let upgraded = resolve_entitlement(
            ModuleTier::Full,
            &base,
            None,
            None,
            false,
            &[ModuleTier::Lite, ModuleTier::Full],
        );
        assert_eq!(upgraded.active_tier, ModuleTier::Full);
        assert!(upgraded.archived_tiers.is_empty());
    }

    #[test]
    fn off_without_history_denies_access_and_ttl_caps_expiry() {
        let r = resolve_entitlement(ModuleTier::Off, &json!({}), None, None, false, &[]);
        assert_eq!(
            check_entitlement_access(&r, ModuleTier::Lite, false),
            AccessDecision::NotEntitled
        );
        assert_eq!(compute_cache_ttl_seconds(60, None), 60);
        assert_eq!(compute_cache_ttl_seconds(60, Some(12)), 12);
        assert_eq!(compute_cache_ttl_seconds(60, Some(300)), 60);
        assert_eq!(compute_cache_ttl_seconds(60, Some(0)), 0);
        assert_eq!(compute_cache_ttl_seconds(60, Some(-5)), 0);
    }

    #[test]
    fn validates_allowed_tiers_and_typed_configs() {
        assert!(
            validate_allowed_tier(ModuleTier::Lite, &[ModuleTier::Off, ModuleTier::Full]).is_err()
        );
        assert!(
            validate_allowed_tier(ModuleTier::Full, &[ModuleTier::Off, ModuleTier::Full]).is_ok()
        );
        assert!(validate_module_config("hr", &json!({"kiosk_mode_enabled": true})).is_ok());
        assert!(validate_module_config("hr", &json!({"unknown_key": true})).is_err());
        assert!(
            validate_module_config("multi_level_bom", &json!({"max_nesting_depth": 0})).is_err()
        );
        assert!(
            validate_module_config("multi_level_bom", &json!({"max_nesting_depth": 4})).is_ok()
        );
    }

    #[test]
    fn evaluates_tempo_and_cross_module_dependency_guards() {
        let blocked =
            evaluate_dependency_guards("finance", ModuleTier::Off, 2, false, ModuleTier::Lite);
        assert_eq!(blocked.blocks.len(), 1);
        let blocked_hist =
            evaluate_dependency_guards("finance", ModuleTier::Off, 0, true, ModuleTier::Lite);
        assert_eq!(blocked_hist.blocks.len(), 1);
        let warn_rep =
            evaluate_dependency_guards("reporting", ModuleTier::Off, 0, false, ModuleTier::Lite);
        assert!(warn_rep.blocks.is_empty());
        assert_eq!(warn_rep.warnings.len(), 1);
        let warn_hr = evaluate_dependency_guards("hr", ModuleTier::Full, 0, false, ModuleTier::Off);
        assert!(warn_hr.blocks.is_empty());
        assert_eq!(warn_hr.warnings.len(), 1);
    }
}
