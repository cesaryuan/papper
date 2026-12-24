//! Unsupervised bottom-up n-gram and metric discovery between human and AI Markdown corpora.

use crate::calibrate::load_root_markdown_docs;
use crate::clean::is_han;
use crate::metrics_en::{evaluate_en, median, round3};
use crate::metrics_zh::evaluate_zh;
use crate::profile::parse_language_tag;
use anyhow::{Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

/// One discovered lexical n-gram whose rate diverges strongly between human and AI corpora.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoveredTerm {
    pub term: String,
    pub direction: String,
    pub ai_doc_freq: f64,
    pub human_doc_freq: f64,
    pub ai_count: usize,
    pub human_count: usize,
    pub ratio: f64,
}

/// One metric-level Cliff's delta comparison across the two directories.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetricDelta {
    pub metric: String,
    pub human_p50: f64,
    pub ai_p50: f64,
    pub cliffs_delta: f64,
}

/// Output payload of `papper audit discover`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoverReport {
    pub language: String,
    pub design: String,
    pub human_docs: usize,
    pub ai_docs: usize,
    pub ai_overused_terms: Vec<DiscoveredTerm>,
    pub ai_dropped_terms: Vec<DiscoveredTerm>,
    pub metric_deltas: Vec<MetricDelta>,
}

/// Compare clean Markdown folders of human vs AI drafts (unpaired exploratory comparison) to
/// surface unmodeled lexical and structural shifts.
pub fn discover_from_dirs(
    human_dir: &Path,
    ai_dir: &Path,
    lang: &str,
    min_df: f64,
    top_n: usize,
) -> Result<DiscoverReport> {
    let norm_lang = parse_language_tag(lang)?;
    ensure!(
        min_df.is_finite() && (0.0..=1.0).contains(&min_df),
        "--min-df must be a finite number in [0.0, 1.0] (got {min_df})."
    );

    let (h_docs, h_metrics) = load_side(human_dir, norm_lang)?;
    let (a_docs, a_metrics) = load_side(ai_dir, norm_lang)?;
    if h_docs.is_empty() {
        bail!("No valid root .md files (>= 5 prose sentences) found in {}", human_dir.display());
    }
    if a_docs.is_empty() {
        bail!("No valid root .md files (>= 5 prose sentences) found in {}", ai_dir.display());
    }

    let mut h_tf: HashMap<String, usize> = HashMap::new();
    let mut h_df: HashMap<String, usize> = HashMap::new();
    let mut a_tf: HashMap<String, usize> = HashMap::new();
    let mut a_df: HashMap<String, usize> = HashMap::new();

    for text in &h_docs {
        let grams = extract_terms(text, norm_lang);
        let uniq: HashSet<&String> = grams.iter().collect();
        for g in &grams {
            *h_tf.entry(g.clone()).or_insert(0) += 1;
        }
        for g in uniq {
            *h_df.entry(g.clone()).or_insert(0) += 1;
        }
    }
    for text in &a_docs {
        let grams = extract_terms(text, norm_lang);
        let uniq: HashSet<&String> = grams.iter().collect();
        for g in &grams {
            *a_tf.entry(g.clone()).or_insert(0) += 1;
        }
        for g in uniq {
            *a_df.entry(g.clone()).or_insert(0) += 1;
        }
    }

    let h_total = h_tf.values().sum::<usize>() as f64 + 1.0;
    let a_total = a_tf.values().sum::<usize>() as f64 + 1.0;
    let n_h = h_docs.len() as f64;
    let n_a = a_docs.len() as f64;

    let mut overused_raw: Vec<(f64, usize, f64, DiscoveredTerm)> = Vec::new();
    for (term, &adf) in &a_df {
        let adf_ratio = adf as f64 / n_a;
        if adf_ratio < min_df {
            continue;
        }
        let ac = a_tf.get(term).copied().unwrap_or(0);
        let hc = h_tf.get(term).copied().unwrap_or(0);
        let hdf = h_df.get(term).copied().unwrap_or(0);
        let ratio = ((ac as f64 + 0.5) / a_total) / ((hc as f64 + 0.5) / h_total);
        if ratio >= 2.0 {
            overused_raw.push((
                ratio,
                ac,
                adf_ratio,
                DiscoveredTerm {
                    term: term.clone(),
                    direction: "ai_overused".into(),
                    ai_doc_freq: round3(adf_ratio),
                    human_doc_freq: round3(hdf as f64 / n_h),
                    ai_count: ac,
                    human_count: hc,
                    ratio: round3(ratio),
                },
            ));
        }
    }
    // Deterministic sorting: unrounded ratio desc -> count desc -> df desc -> term asc.
    overused_raw.sort_by(|x, y| {
        y.0.total_cmp(&x.0)
            .then_with(|| y.1.cmp(&x.1))
            .then_with(|| y.2.total_cmp(&x.2))
            .then_with(|| x.3.term.cmp(&y.3.term))
    });
    let overused: Vec<DiscoveredTerm> = overused_raw.into_iter().take(top_n).map(|x| x.3).collect();

    let mut dropped_raw: Vec<(f64, usize, f64, DiscoveredTerm)> = Vec::new();
    for (term, &hdf) in &h_df {
        let hdf_ratio = hdf as f64 / n_h;
        if hdf_ratio < min_df {
            continue;
        }
        let hc = h_tf.get(term).copied().unwrap_or(0);
        let ac = a_tf.get(term).copied().unwrap_or(0);
        let adf = a_df.get(term).copied().unwrap_or(0);
        let ratio = ((hc as f64 + 0.5) / h_total) / ((ac as f64 + 0.5) / a_total);
        if ratio >= 2.0 {
            dropped_raw.push((
                ratio,
                hc,
                hdf_ratio,
                DiscoveredTerm {
                    term: term.clone(),
                    direction: "ai_dropped".into(),
                    ai_doc_freq: round3(adf as f64 / n_a),
                    human_doc_freq: round3(hdf_ratio),
                    ai_count: ac,
                    human_count: hc,
                    ratio: round3(ratio),
                },
            ));
        }
    }
    dropped_raw.sort_by(|x, y| {
        y.0.total_cmp(&x.0)
            .then_with(|| y.1.cmp(&x.1))
            .then_with(|| y.2.total_cmp(&x.2))
            .then_with(|| x.3.term.cmp(&y.3.term))
    });
    let dropped: Vec<DiscoveredTerm> = dropped_raw.into_iter().take(top_n).map(|x| x.3).collect();

    let mut metric_deltas = Vec::new();
    if let (Some(h0), Some(_)) = (h_metrics.first(), a_metrics.first()) {
        for key in h0.keys() {
            let hv: Vec<f64> = h_metrics.iter().filter_map(|m| m.get(key).copied()).collect();
            let av: Vec<f64> = a_metrics.iter().filter_map(|m| m.get(key).copied()).collect();
            if hv.is_empty() || av.is_empty() {
                continue;
            }
            metric_deltas.push(MetricDelta {
                metric: key.clone(),
                human_p50: round3(median(&hv)),
                ai_p50: round3(median(&av)),
                cliffs_delta: round3(cliffs_delta(&av, &hv)),
            });
        }
    }
    metric_deltas.sort_by(|x, y| {
        y.cliffs_delta
            .abs()
            .total_cmp(&x.cliffs_delta.abs())
            .then_with(|| x.metric.cmp(&y.metric))
    });

    Ok(DiscoverReport {
        language: norm_lang.to_owned(),
        design: "unpaired_exploratory_directory_comparison".into(),
        human_docs: h_docs.len(),
        ai_docs: a_docs.len(),
        ai_overused_terms: overused,
        ai_dropped_terms: dropped,
        metric_deltas,
    })
}

/// Format a readable terminal table for `papper audit discover`.
pub fn format_discover_report(rep: &DiscoverReport) -> String {
    let mut out = format!(
        "Papper Audit Bottom-Up Feature Discovery ({}, {})\nCorpus: {} human root docs vs {} AI root docs\n\n",
        rep.language, rep.design, rep.human_docs, rep.ai_docs
    );
    out.push_str("[1] Top Metric Shifts (unpaired Cliff's delta, sorted by |delta|)\n");
    for m in rep.metric_deltas.iter().take(15) {
        out.push_str(&format!(
            "  {:24} | human P50={:7.2} | AI P50={:7.2} | delta={:+.3}\n",
            m.metric, m.human_p50, m.ai_p50, m.cliffs_delta
        ));
    }
    out.push_str("\n[2] Exploratory Terms Overused by AI (verify on held-out corpus before promoting)\n");
    for t in &rep.ai_overused_terms {
        out.push_str(&format!(
            "  {:20} | AI df={:5.1}% (n={:3}) | Human df={:5.1}% (n={:3}) | {:5.1}x\n",
            t.term,
            t.ai_doc_freq * 100.0,
            t.ai_count,
            t.human_doc_freq * 100.0,
            t.human_count,
            t.ratio
        ));
    }
    out.push_str("\n[3] Plain Human Terms Dropped by AI (register anchor candidates)\n");
    for t in &rep.ai_dropped_terms {
        out.push_str(&format!(
            "  {:20} | Human df={:5.1}% (n={:3}) | AI df={:5.1}% (n={:3}) | H={:4.1}x\n",
            t.term,
            t.human_doc_freq * 100.0,
            t.human_count,
            t.ai_doc_freq * 100.0,
            t.ai_count,
            t.ratio
        ));
    }
    out
}

/// Extract clean citation-stripped prose text and metric maps for root documents in `dir`.
fn load_side(dir: &Path, lang: &str) -> Result<(Vec<String>, Vec<BTreeMap<String, f64>>)> {
    let docs = load_root_markdown_docs(dir)?;
    let mut texts = Vec::new();
    let mut metrics = Vec::new();
    for (_path, doc) in docs {
        let (summary, _) = if lang == "zh" {
            evaluate_zh(&doc.paragraphs, &doc.headings, false)
        } else {
            evaluate_en(&doc.paragraphs, &doc.headings, false)
        };
        if summary.sentences < 5 {
            continue;
        }
        let joined = doc
            .paragraphs
            .iter()
            .map(|p| p.lexical_text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        texts.push(joined);
        metrics.push(summary.values);
    }
    Ok((texts, metrics))
}

/// Extract candidate unigrams (EN >=4 letters) or contiguous 2-char Han bigrams (ZH).
fn extract_terms(text: &str, lang: &str) -> Vec<String> {
    if lang == "en" {
        static WORD_RE: OnceLock<Regex> = OnceLock::new();
        let re = WORD_RE.get_or_init(|| Regex::new(r"[A-Za-z]{4,}").expect("valid en word regex"));
        return re
            .find_iter(text)
            .map(|m| m.as_str().to_ascii_lowercase())
            .collect();
    }
    let mut out = Vec::new();
    let mut run = Vec::new();
    for ch in text.chars() {
        if is_han(ch) {
            run.push(ch);
        } else {
            if run.len() >= 2 {
                for w in run.windows(2) {
                    out.push(w.iter().collect());
                }
            }
            run.clear();
        }
    }
    if run.len() >= 2 {
        for w in run.windows(2) {
            out.push(w.iter().collect());
        }
    }
    out
}

fn cliffs_delta(x: &[f64], y: &[f64]) -> f64 {
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let mut gt = 0isize;
    let mut lt = 0isize;
    for a in x {
        for b in y {
            if a > b {
                gt += 1;
            } else if a < b {
                lt += 1;
            }
        }
    }
    (gt - lt) as f64 / (x.len() * y.len()) as f64
}
