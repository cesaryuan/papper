//! Native academic prose and AI-tone auditing engine for Papper manuscripts.

pub mod calibrate;
pub mod candidates;
pub mod clean;
pub mod discover;
pub mod metrics_en;
pub mod metrics_zh;
pub mod profile;
pub mod report;
pub mod structure;

use crate::candidates::{CandidateBundle, extract_candidates};
use crate::clean::{CleanedDocument, detect_language_from_prose, load_and_clean_file};
use crate::metrics_en::{AuditHit, MetricSummary, evaluate_en, evaluate_en_sections};
use crate::metrics_zh::{evaluate_zh, evaluate_zh_sections};
use crate::profile::{AuditProfile, ProfileResolution, parse_language_tag};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Diagnostic status of one distributional metric against its `[P10, P50, P90]` reference band.
///
/// `status` always reports the objective statistical position (`below_p10`, `within`, `above_p90`),
/// while `actionable` symmetrically indicates whether the active profile marks that tail for action.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BandFinding {
    pub metric: String,
    pub value: f64,
    pub p10: f64,
    pub p50: f64,
    pub p90: f64,
    pub status: String,
    #[serde(default)]
    pub actionable: bool,
    pub diagnosis: Option<String>,
}

/// Diagnostic status of one upper-bound rule metric.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpperFinding {
    pub metric: String,
    pub tier: String,
    pub value: f64,
    pub p90: f64,
    pub trigger: f64,
    pub exceeded: bool,
    pub model_bias: Option<String>,
}

/// Complete machine-readable audit report emitted by `papper audit --json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditReport {
    pub source: String,
    pub profile: ProfileResolution,
    pub domain: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub included_files: Vec<PathBuf>,
    pub overall: MetricSummary,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: BTreeMap<String, MetricSummary>,
    pub band_findings: Vec<BandFinding>,
    pub upper_findings: Vec<UpperFinding>,
    pub hits: Vec<AuditHit>,
    pub x_protected: Vec<String>,
}

/// Options controlling profile resolution and report detail.
#[derive(Clone, Debug, Default)]
pub struct AuditOptions {
    pub profile: Option<String>,
    pub lang_override: Option<String>,
    pub style_lang: Option<String>,
    pub section_breakdown: bool,
    pub max_hits_per_rule: usize,
}

/// Resolve the active `AuditProfile` via a deterministic 5-level priority chain:
/// 1. Explicit `--profile` (file path or built-in name)
/// 2. Explicit `--lang` CLI flag (validated; rejects unknown language tags)
/// 3. Project-local `audit-profile.json` next to the manuscript or in `project_root`
/// 4. Explicit YAML `lang:` header, falling back to `style.yml` `pandocMetadata.lang`
/// 5. Automatic CJK-vs-Latin script-ratio detection on cleaned prose
pub fn resolve_profile(
    doc: &CleanedDocument,
    manuscript_path: Option<&Path>,
    project_root: Option<&Path>,
    options: &AuditOptions,
) -> Result<(AuditProfile, ProfileResolution)> {
    if let Some(sel) = options.profile.as_deref() {
        return AuditProfile::load_selector(sel);
    }

    if let Some(lang_flag) = options.lang_override.as_deref() {
        let lang = parse_language_tag(lang_flag)?;
        let name = if lang == "zh" { "civil-zh-phd" } else { "civil-en-journal" };
        let profile = AuditProfile::from_builtin(name)?;
        return Ok((
            profile,
            ProfileResolution {
                profile_id: name.into(),
                language: lang.into(),
                reason: format!("explicit --lang ({lang_flag})"),
            },
        ));
    }

    let mut local_candidates = Vec::new();
    if let Some(mp) = manuscript_path
        && let Some(parent) = mp.parent()
    {
        local_candidates.push(parent.join("audit-profile.json"));
    }
    if let Some(root) = project_root {
        let p = root.join("audit-profile.json");
        if !local_candidates.contains(&p) {
            local_candidates.push(p);
        }
    }
    for cand in local_candidates {
        if cand.is_file() {
            let profile = AuditProfile::from_path(&cand)?;
            let res = ProfileResolution {
                profile_id: profile.profile_id.clone(),
                language: profile.language.clone(),
                reason: format!("project-local {}", cand.display()),
            };
            return Ok((profile, res));
        }
    }

    if let Some(yaml_lang) = doc.yaml_lang.as_deref()
        && let Ok(lang) = parse_language_tag(yaml_lang)
    {
        let name = if lang == "zh" { "civil-zh-phd" } else { "civil-en-journal" };
        let profile = AuditProfile::from_builtin(name)?;
        return Ok((
            profile,
            ProfileResolution {
                profile_id: name.into(),
                language: lang.into(),
                reason: format!("manuscript YAML lang ({yaml_lang})"),
            },
        ));
    }

    if let Some(style_lang) = options.style_lang.as_deref()
        && let Ok(lang) = parse_language_tag(style_lang)
    {
        let name = if lang == "zh" { "civil-zh-phd" } else { "civil-en-journal" };
        let profile = AuditProfile::from_builtin(name)?;
        return Ok((
            profile,
            ProfileResolution {
                profile_id: name.into(),
                language: lang.into(),
                reason: format!("style.yml lang ({style_lang})"),
            },
        ));
    }

    let (lang, cjk_ratio) = detect_language_from_prose(doc);
    let name = if lang == "zh" {
        "civil-zh-phd"
    } else {
        "civil-en-journal"
    };
    let profile = AuditProfile::from_builtin(name)?;
    Ok((
        profile,
        ProfileResolution {
            profile_id: name.into(),
            language: lang.into(),
            reason: format!(
                "auto-detected `{lang}` from prose (CJK share {:.1}%)",
                cjk_ratio * 100.0
            ),
        },
    ))
}

/// Audit a manuscript file on disk, returning the full `AuditReport` and optional semantic candidates.
pub fn audit_file(
    path: &Path,
    project_root: Option<&Path>,
    options: &AuditOptions,
    with_candidates: bool,
) -> Result<(AuditReport, Option<CandidateBundle>)> {
    let doc = load_and_clean_file(path)?;
    let (profile, resolution) = resolve_profile(&doc, Some(path), project_root, options)?;
    let source = path.display().to_string();
    let report = run_audit_on_doc(&source, &doc, &profile, resolution, options);
    let candidates = if with_candidates {
        Some(extract_candidates(
            &source,
            &profile.language,
            &profile.profile_id,
            &doc,
        ))
    } else {
        None
    };
    Ok((report, candidates))
}

/// Audit an in-memory Markdown string (used in unit tests and integrations).
pub fn audit_markdown(
    source: &str,
    raw: &str,
    options: &AuditOptions,
) -> Result<AuditReport> {
    let doc = clean::clean_markdown_str(raw);
    let (profile, resolution) = resolve_profile(&doc, None, None, options)?;
    Ok(run_audit_on_doc(source, &doc, &profile, resolution, options))
}

/// Run metric extraction and baseline evaluation on a cleaned document.
fn run_audit_on_doc(
    source: &str,
    doc: &CleanedDocument,
    profile: &AuditProfile,
    resolution: ProfileResolution,
    options: &AuditOptions,
) -> AuditReport {
    let (mut overall, mut hits) = if profile.language == "zh" {
        evaluate_zh(&doc.paragraphs, &doc.headings, true)
    } else {
        evaluate_en(&doc.paragraphs, &doc.headings, true)
    };
    structure::evaluate_report_structure(doc, &profile.language, &mut overall, &mut hits, true);
    let sections = if options.section_breakdown {
        if profile.language == "zh" {
            evaluate_zh_sections(doc)
        } else {
            evaluate_en_sections(doc)
        }
    } else {
        BTreeMap::new()
    };

    let mut band_findings = Vec::new();
    for (metric, bound) in &profile.bidirectional_bounds {
        let Some(&val) = overall.values.get(metric) else {
            continue;
        };
        // Symmetrically separate objective statistical position from profile actionability.
        let (status, actionable, diagnosis) = if val < bound.p10 {
            ("below_p10".to_owned(), bound.low_diag.is_some(), bound.low_diag.clone())
        } else if val > bound.p90 {
            ("above_p90".to_owned(), bound.high_diag.is_some(), bound.high_diag.clone())
        } else {
            ("within".to_owned(), false, None)
        };
        band_findings.push(BandFinding {
            metric: metric.clone(),
            value: val,
            p10: bound.p10,
            p50: bound.p50,
            p90: bound.p90,
            status,
            actionable,
            diagnosis,
        });
    }

    let mut upper_findings = Vec::new();
    for (metric, rule) in &profile.upper_bound_rules {
        let Some(&val) = overall.values.get(metric) else {
            continue;
        };
        upper_findings.push(UpperFinding {
            metric: metric.clone(),
            tier: rule.tier.clone(),
            value: val,
            p90: rule.p90,
            trigger: rule.trigger,
            exceeded: val >= rule.trigger,
            model_bias: rule.model_bias.clone(),
        });
    }

    AuditReport {
        source: source.to_owned(),
        profile: resolution,
        domain: profile.domain.clone(),
        included_files: doc.included_files.clone(),
        overall,
        sections,
        band_findings,
        upper_findings,
        hits,
        x_protected: profile.x_protected.clone(),
    }
}

/// Format a human-readable terminal report with bidirectional diagnostics and bounded hit examples.
pub fn format_text_report(report: &AuditReport, max_hits_per_rule: usize) -> String {
    let mut out = String::new();
    let unit_label = if report.profile.language == "zh" { "chars" } else { "words" };
    out.push_str(&format!(
        "Papper Audit Report (detect-only)\nSource:  {}\nProfile: {} [{}]\nDomain:  {}\nCorpus:  {} {}, {} sentences, {} paragraphs\n",
        report.source,
        report.profile.profile_id,
        report.profile.reason,
        report.domain,
        report.overall.units,
        unit_label,
        report.overall.sentences,
        report.overall.paragraphs,
    ));
    if !report.included_files.is_empty() {
        out.push_str(&format!(
            "Includes: {} file(s) expanded (line numbers refer to expanded prose blocks)\n",
            report.included_files.len()
        ));
    }
    out.push('\n');

    out.push_str("[1] Bidirectional Academic Register & Rhythm ([P10, P50, P90])\n");
    for f in &report.band_findings {
        let mark = match (f.status.as_str(), f.actionable) {
            ("below_p10", true) => "LOW ",
            ("above_p90", true) => "HIGH",
            ("below_p10", false) => "info",
            ("above_p90", false) => "info",
            _ => "OK  ",
        };
        out.push_str(&format!(
            "  [{mark}] {:24} = {:6.2}  (human: {:.2} / {:.2} / {:.2})",
            f.metric, f.value, f.p10, f.p50, f.p90
        ));
        if let Some(diag) = &f.diagnosis {
            out.push_str(&format!(" -> {diag}"));
        }
        out.push('\n');
    }

    out.push_str("\n[2] Upper-Bound & Model-Fingerprint Signals\n");
    let mut exceeded_rules = HashSet::new();
    for u in &report.upper_findings {
        let mark = if u.exceeded {
            exceeded_rules.insert(u.metric.as_str());
            "ALERT"
        } else {
            "OK   "
        };
        out.push_str(&format!(
            "  [{}:{}] {:22} = {:6.2}  (human P90={:.2}, trigger>={:.2})",
            u.tier, mark, u.metric, u.value, u.p90, u.trigger
        ));
        if u.exceeded
            && let Some(bias) = &u.model_bias
        {
            out.push_str(&format!(" -> {bias}"));
        }
        out.push('\n');
    }

    if !report.sections.is_empty() {
        out.push_str("\n[3] Section Breakdown\n");
        let len_key = if report.profile.language == "zh" {
            "mean_sent_zh"
        } else {
            "mean_sent_words"
        };
        for (sec, m) in &report.sections {
            let l = m.values.get(len_key).copied().unwrap_or(0.0);
            let cv = m.values.get("sent_len_cv").copied().unwrap_or(0.0);
            let cm = m.values.get("commas_per_sent").copied().unwrap_or(0.0);
            let cn = m.values.get("connector_per_1k").copied().unwrap_or(0.0);
            out.push_str(&format!(
                "  {sec:12} ({:4} {unit_label}, {:3} sents): len={l:5.1}, cv={cv:.2}, commas={cm:.2}, conn={cn:.2}/1k\n",
                m.units, m.sentences
            ));
        }
    }

    let mut grouped: BTreeMap<(String, String), Vec<&AuditHit>> = BTreeMap::new();
    for h in &report.hits {
        grouped
            .entry((h.tier.clone(), h.rule.clone()))
            .or_default()
            .push(h);
    }
    if !grouped.is_empty() {
        out.push_str("\n[4] Localized Hits (line = paragraph start line)\n");
        let limit = if max_hits_per_rule == 0 { usize::MAX } else { max_hits_per_rule };
        for ((tier, rule), items) in grouped {
            let first = items[0];
            // Clearly annotate F/C density hits whose document metric is still below trigger so
            // agents do not touch isolated normal occurrences (e.g. a single `within` or one case ID).
            let trigger_note = if matches!(tier.as_str(), "F" | "C")
                && !density_rule_exceeded(&rule, &exceeded_rules)
            {
                " [below trigger; keep unless redundant]"
            } else {
                ""
            };
            out.push_str(&format!(
                "  [{tier}] {rule}: {} hit(s){trigger_note} — {}\n",
                items.len(),
                first.suggestion
            ));
            for item in items.iter().take(limit) {
                out.push_str(&format!(
                    "      L{:<4} [{}] `{}` | {}\n",
                    item.line,
                    item.section.as_str(),
                    item.matched,
                    item.snippet
                ));
            }
            if items.len() > limit {
                out.push_str(&format!(
                    "      ... and {} more (use --max-hits 0 or --json to view all)\n",
                    items.len() - limit
                ));
            }
        }
    }

    if !report.x_protected.is_empty() {
        out.push_str("\n[X] Protected Academic Conventions (Do Not Remove)\n");
        for item in &report.x_protected {
            out.push_str(&format!("  - {item}\n"));
        }
    }
    out
}

/// Map localized F/C density rule names to their corresponding profile upper-bound metric key.
fn density_rule_exceeded(rule: &str, exceeded_metrics: &HashSet<&str>) -> bool {
    let metric = match rule {
        "em_dash_fingerprint" => "em_dash_per_1k",
        "specifically_fingerprint" => "specifically_per_1k",
        "rather_than_fingerprint" => "rather_than_per_1k",
        "ai_preposition_overuse" => "ai_prep_per_1k",
        "workflow_jargon" => "workflow_per_1k",
        "gpt_register_lex" => "gpt_register_per_1k",
        "gemini_register_lex" => "gemini_register_per_1k",
        "abstract_numeric_overload" => "abstract_num_per_100",
        "case_id_inventory" => "case_id_per_1k",
        "data_first_results_opener" => "results_data_first_ratio",
        _ => return true,
    };
    exceeded_metrics.contains(metric)
}
