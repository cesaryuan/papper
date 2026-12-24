//! Bundled and user-overridable discipline baseline profiles for `papper audit`.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Embedded default English civil/structural engineering journal baseline profile.
pub const BUILTIN_CIVIL_EN: &str = include_str!("../../../defaults/audit/civil-en-journal.json");
/// Embedded default Chinese civil/structural engineering PhD thesis baseline profile.
pub const BUILTIN_CIVIL_ZH: &str = include_str!("../../../defaults/audit/civil-zh-phd.json");

/// Bidirectional `[P10, P50, P90]` human reference band for one distributional metric.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BandBound {
    pub p10: f64,
    pub p50: f64,
    pub p90: f64,
    #[serde(default)]
    pub low_diag: Option<String>,
    #[serde(default)]
    pub high_diag: Option<String>,
}

/// Upper-bound threshold rule for localized or excess-density AI writing signals.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpperRule {
    pub tier: String,
    pub p90: f64,
    pub trigger: f64,
    #[serde(default)]
    pub model_bias: Option<String>,
}

/// Provenance metadata documenting how a baseline profile was calibrated.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalibrationMeta {
    #[serde(default)]
    pub human_docs: usize,
    #[serde(default)]
    pub human_units: usize,
    #[serde(default)]
    pub paired_triplets: usize,
    #[serde(default)]
    pub models_tested: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Complete discipline baseline profile loaded from defaults or custom JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditProfile {
    pub profile_id: String,
    pub language: String,
    pub domain: String,
    #[serde(default)]
    pub calibration_corpus: CalibrationMeta,
    #[serde(default)]
    pub bidirectional_bounds: BTreeMap<String, BandBound>,
    #[serde(default)]
    pub upper_bound_rules: BTreeMap<String, UpperRule>,
    #[serde(default)]
    pub x_protected: Vec<String>,
}

/// Record which profile was chosen and why (explicit flag, YAML lang, style.yml, or script detection).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileResolution {
    pub profile_id: String,
    pub language: String,
    pub reason: String,
}

impl AuditProfile {
    /// Load a built-in profile by canonical name or short alias.
    pub fn from_builtin(name: &str) -> Result<Self> {
        let raw = match name.trim().to_ascii_lowercase().as_str() {
            "civil-en-journal" | "civil-en" | "en" => BUILTIN_CIVIL_EN,
            "civil-zh-phd" | "civil-zh" | "zh" | "zh-cn" => BUILTIN_CIVIL_ZH,
            other => bail!(
                "Unknown built-in audit profile: `{other}`. Available: civil-zh-phd, civil-en-journal, or a JSON file path."
            ),
        };
        serde_json::from_str(raw).with_context(|| format!("Failed to parse built-in profile {name}"))
    }

    /// Load a profile from a JSON file path on disk.
    pub fn from_path(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read audit profile {}", path.display()))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse audit profile JSON {}", path.display()))
    }

    /// Resolve a `--profile` argument as either an existing file path or a built-in profile name.
    pub fn load_selector(selector: &str) -> Result<(Self, ProfileResolution)> {
        let candidate = Path::new(selector);
        if candidate.is_file() {
            let profile = Self::from_path(candidate)?;
            let res = ProfileResolution {
                profile_id: profile.profile_id.clone(),
                language: profile.language.clone(),
                reason: format!("explicit --profile file ({})", candidate.display()),
            };
            return Ok((profile, res));
        }
        let profile = Self::from_builtin(selector)?;
        let res = ProfileResolution {
            profile_id: profile.profile_id.clone(),
            language: profile.language.clone(),
            reason: format!("explicit --profile ({selector})"),
        };
        Ok((profile, res))
    }

    /// List available built-in profile identifiers.
    pub fn builtin_names() -> &'static [&'static str] {
        &["civil-zh-phd", "civil-en-journal"]
    }
}
