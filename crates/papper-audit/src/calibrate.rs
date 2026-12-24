//! Calibrate a custom discipline baseline profile from a directory of clean human Markdown papers.

use crate::clean::load_and_clean_file;
use crate::metrics_en::{evaluate_en, round3};
use crate::metrics_zh::evaluate_zh;
use crate::profile::{AuditProfile, BandBound, CalibrationMeta, UpperRule, parse_language_tag};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Walk `dir` recursively for root `.md` files (excluding child files already included via
/// `t="include"` so multi-chapter manuscripts are never double-counted) and calibrate an `AuditProfile`.
pub fn calibrate_from_markdown_dir(
    dir: &Path,
    lang: &str,
    profile_id: &str,
    domain: &str,
) -> Result<AuditProfile> {
    let normalized_lang = parse_language_tag(lang)?;
    let root_docs = load_root_markdown_docs(dir)?;
    if root_docs.is_empty() {
        bail!("No .md files found under {}", dir.display());
    }

    let mut per_metric: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut used_docs = 0usize;
    let mut total_units = 0usize;

    for (_path, doc) in &root_docs {
        let (mut summary, mut hits) = if normalized_lang == "zh" {
            evaluate_zh(&doc.paragraphs, &doc.headings, false)
        } else {
            evaluate_en(&doc.paragraphs, &doc.headings, false)
        };
        crate::structure::evaluate_report_structure(doc, normalized_lang, &mut summary, &mut hits, false);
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
            "Found {} root .md file(s) under {}, but none had >= 10 prose sentences.",
            root_docs.len(),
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
            "plain_anchor_per_1k",
            "zh_mtld",
            "disc_cite_per_1k",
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
            "first_person_per_1k",
            "en_mtld",
            "disc_cite_per_1k",
        ]
    };

    let upper_keys: &[(&str, &str)] = if normalized_lang == "zh" {
        &[
            ("fan_an_per_1k", "B"),
            ("prompt_colon_per_1k", "A"),
            ("hype_strict_per_1k", "A"),
            ("colloq_per_1k", "A"),
            ("q_headings", "A"),
            ("trans_topic_per_1k", "B"),
            ("em_dash_per_1k", "F"),
            ("gpt_register_per_1k", "F"),
            ("gemini_register_per_1k", "F"),
            ("iso2_per_100p", "C"),
            ("abstract_num_per_100", "C"),
            ("case_id_per_1k", "C"),
            ("results_data_first_ratio", "C"),
        ]
    } else {
        &[
            ("strict_excess_per_1k", "B"),
            ("part_tail_per_100s", "B"),
            ("grandiose_per_1k", "A"),
            ("em_dash_per_1k", "F"),
            ("specifically_per_1k", "F"),
            ("rather_than_per_1k", "F"),
            ("ai_prep_per_1k", "F"),
            ("workflow_per_1k", "F"),
            ("q_headings", "A"),
            ("abstract_num_per_100", "C"),
            ("case_id_per_1k", "C"),
            ("results_data_first_ratio", "C"),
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
            notes: Some(format!("Calibrated from root Markdown corpus at {}", dir.display())),
        },
        bidirectional_bounds,
        upper_bound_rules,
        x_protected: Vec::new(),
    })
}

/// Load every `.md` file under `dir`, then exclude files that are already included by a root
/// manuscript in the same corpus so multi-file papers are counted exactly once.
pub(crate) fn load_root_markdown_docs(dir: &Path) -> Result<Vec<(PathBuf, crate::clean::CleanedDocument)>> {
    let mut files = Vec::new();
    collect_markdown_files(dir, &mut files)?;
    let mut loaded = Vec::with_capacity(files.len());
    let mut included_identities: HashSet<PathBuf> = HashSet::new();

    for path in files {
        let doc = load_and_clean_file(&path)
            .with_context(|| format!("Failed to clean {}", path.display()))?;
        for inc in &doc.included_files {
            included_identities.insert(canonical_identity(inc));
        }
        loaded.push((path, doc));
    }

    Ok(loaded
        .into_iter()
        .filter(|(p, _)| !included_identities.contains(&canonical_identity(p)))
        .collect())
}

/// Canonicalize a path for identity deduplication (case-folded on Windows).
pub(crate) fn canonical_identity(path: &Path) -> PathBuf {
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if cfg!(windows) {
        PathBuf::from(canon.to_string_lossy().to_ascii_lowercase())
    } else {
        canon
    }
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
