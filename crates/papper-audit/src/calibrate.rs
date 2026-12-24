//! Calibrate a custom discipline baseline profile from a directory of clean human Markdown papers.

use crate::clean::load_and_clean_file;
use crate::metrics_en::{evaluate_en, round3};
use crate::metrics_zh::evaluate_zh;
use crate::profile::{AuditProfile, BandBound, CalibrationMeta, UpperRule};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Walk `dir` recursively for `.md` files and calibrate an `AuditProfile` for `lang` (`zh` or `en`).
pub fn calibrate_from_markdown_dir(
    dir: &Path,
    lang: &str,
    profile_id: &str,
    domain: &str,
) -> Result<AuditProfile> {
    let normalized_lang = match lang.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh-hans" => "zh",
        "en" | "en-us" | "en-gb" => "en",
        other => bail!("Unsupported calibration language `{other}`; use `zh` or `en`."),
    };
    let mut files = Vec::new();
    collect_markdown_files(dir, &mut files)?;
    if files.is_empty() {
        bail!("No .md files found under {}", dir.display());
    }

    let mut per_metric: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut used_docs = 0usize;
    let mut total_units = 0usize;

    for path in &files {
        let doc = load_and_clean_file(path)
            .with_context(|| format!("Failed to clean {}", path.display()))?;
        let (summary, _) = if normalized_lang == "zh" {
            evaluate_zh(&doc.paragraphs, &doc.headings, false)
        } else {
            evaluate_en(&doc.paragraphs, &doc.headings, false)
        };
        if summary.sentences < 10 {
            continue;
        }
        used_docs += 1;
        total_units += summary.units;
        for (k, v) in summary.values {
            per_metric.entry(k).or_default().push(v);
        }
    }

    if used_docs == 0 {
        bail!(
            "Found {} .md files under {}, but none had >= 10 prose sentences.",
            files.len(),
            dir.display()
        );
    }

    let band_keys: &[&str] = if normalized_lang == "zh" {
        &[
            "mean_sent_zh",
            "sent_len_cv",
            "short_sent_le25_ratio",
            "long_sent_ge45_ratio",
            "commas_per_sent",
            "connector_per_1k",
            "semicolon_per_1k",
        ]
    } else {
        &[
            "mean_sent_words",
            "sent_len_cv",
            "short_sent_le12_ratio",
            "long_sent_ge30_ratio",
            "commas_per_sent",
            "passive_sent_ratio",
            "connector_per_1k",
            "hedge_per_1k",
        ]
    };

    let upper_keys: &[(&str, &str)] = if normalized_lang == "zh" {
        &[
            ("fan_an_per_1k", "A"),
            ("prompt_colon_per_1k", "A"),
            ("hype_strict_per_1k", "A"),
            ("colloq_per_1k", "A"),
            ("q_headings", "A"),
            ("trans_topic_per_1k", "B"),
            ("em_dash_per_1k", "F"),
            ("iso2_per_100p", "C"),
        ]
    } else {
        &[
            ("strict_excess_per_1k", "B"),
            ("part_tail_per_100s", "B"),
            ("grandiose_per_1k", "A"),
            ("em_dash_per_1k", "F"),
            ("specifically_per_1k", "F"),
            ("rather_than_per_1k", "F"),
            ("q_headings", "A"),
        ]
    };

    let mut bidirectional_bounds = BTreeMap::new();
    for &k in band_keys {
        if let Some(vals) = per_metric.get(k) {
            bidirectional_bounds.insert(
                k.to_owned(),
                BandBound {
                    p10: round3(percentile(vals, 10.0)),
                    p50: round3(percentile(vals, 50.0)),
                    p90: round3(percentile(vals, 90.0)),
                    low_diag: Some("Below human P10 reference band".into()),
                    high_diag: Some("Above human P90 reference band".into()),
                },
            );
        }
    }

    let mut upper_bound_rules = BTreeMap::new();
    for &(k, tier) in upper_keys {
        if let Some(vals) = per_metric.get(k) {
            let p90 = round3(percentile(vals, 90.0));
            let trigger = if p90 <= 0.0 {
                if k == "q_headings" { 1.0 } else { 0.05 }
            } else {
                round3(p90 * 1.1)
            };
            upper_bound_rules.insert(
                k.to_owned(),
                UpperRule {
                    tier: tier.to_owned(),
                    p90,
                    trigger,
                    model_bias: None,
                },
            );
        }
    }

    Ok(AuditProfile {
        profile_id: profile_id.to_owned(),
        language: normalized_lang.to_owned(),
        domain: domain.to_owned(),
        calibration_corpus: CalibrationMeta {
            human_docs: used_docs,
            human_units: total_units,
            paired_triplets: 0,
            models_tested: Vec::new(),
            notes: Some(format!("Calibrated from Markdown corpus at {}", dir.display())),
        },
        bidirectional_bounds,
        upper_bound_rules,
        x_protected: Vec::new(),
    })
}

/// Recursively collect `.md` files in deterministic sorted order.
fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("Could not read directory {}", dir.display()))?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_markdown_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md")) {
            out.push(path);
        }
    }
    Ok(())
}

/// Linear-interpolated percentile matching NumPy's default method.
fn percentile(vals: &[f64], p: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let rank = (p / 100.0) * (sorted.len().saturating_sub(1) as f64);
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = rank - lo as f64;
        sorted[lo] * (1.0 - frac) + sorted[hi] * frac
    }
}
