//! Before/after Markdown and HTML comparison report generator for `papper audit report`.

use crate::AuditReport;
use crate::candidates::CandidateBundle;
use html_escape::encode_text;
use std::collections::{BTreeMap, BTreeSet};

/// Output format for before/after comparison reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Markdown,
    Html,
}

/// Unified comparison row shared between Markdown and HTML renderers.
struct ComparisonRow {
    metric: String,
    before: Option<f64>,
    after: Option<f64>,
    delta: Option<f64>,
    reference: String,
    status: String,
    is_alert: bool,
}

/// Generate a before/after audit report comparing two JSON snapshots, optional semantic labels, and texts.
pub fn render_comparison_report(
    before_text: &str,
    after_text: &str,
    before: &AuditReport,
    after: &AuditReport,
    semantic: Option<&CandidateBundle>,
    format: ReportFormat,
) -> String {
    let rows = build_comparison_rows(before, after);
    match format {
        ReportFormat::Markdown => render_markdown(before_text, after_text, before, after, &rows, semantic),
        ReportFormat::Html => render_html(before_text, after_text, before, after, &rows, semantic),
    }
}

/// Build the union of all metrics across before/after snapshots, surfacing BOTH bidirectional bands
/// and upper-bound rule alerts (and never substituting 0.0 for missing metrics).
fn build_comparison_rows(before: &AuditReport, after: &AuditReport) -> Vec<ComparisonRow> {
    let mut keys = BTreeSet::new();
    for k in before.overall.values.keys() {
        keys.insert(k.clone());
    }
    for k in after.overall.values.keys() {
        keys.insert(k.clone());
    }
    for f in &after.band_findings {
        keys.insert(f.metric.clone());
    }
    for u in &after.upper_findings {
        keys.insert(u.metric.clone());
    }

    let band_map: BTreeMap<&str, &crate::BandFinding> = after
        .band_findings
        .iter()
        .map(|f| (f.metric.as_str(), f))
        .collect();
    let upper_map: BTreeMap<&str, &crate::UpperFinding> = after
        .upper_findings
        .iter()
        .map(|u| (u.metric.as_str(), u))
        .collect();

    let mut rows = Vec::with_capacity(keys.len());
    for key in keys {
        let b_val = before.overall.values.get(&key).copied();
        let a_val = after.overall.values.get(&key).copied();
        let delta = match (b_val, a_val) {
            (Some(b), Some(a)) => Some(a - b),
            _ => None,
        };

        let (reference, status, is_alert) = if let Some(u) = upper_map.get(key.as_str()) {
            let ref_s = format!("[{}] P90={:.2}, trigger>={:.2}", u.tier, u.p90, u.trigger);
            if u.exceeded {
                (ref_s, format!("ALERT ({})", u.tier), true)
            } else {
                (ref_s, "ok".into(), false)
            }
        } else if let Some(f) = band_map.get(key.as_str()) {
            let ref_s = format!("{:.2} / {:.2} / {:.2}", f.p10, f.p50, f.p90);
            let status_s = if f.actionable {
                format!("{} (actionable)", f.status)
            } else {
                f.status.clone()
            };
            (ref_s, status_s, f.actionable)
        } else if a_val.is_none() {
            ("—".into(), "missing_after".into(), false)
        } else {
            ("—".into(), "unclassified".into(), false)
        };

        rows.push(ComparisonRow {
            metric: key,
            before: b_val,
            after: a_val,
            delta,
            reference,
            status,
            is_alert,
        });
    }
    rows
}

/// Summarize labeled semantic candidates by category and label count.
fn summarize_semantic(bundle: &CandidateBundle) -> Vec<(String, BTreeMap<String, usize>)> {
    let mut rows = Vec::new();
    let mut collect = |name: &str, labels: Vec<&Option<String>>| {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for lbl in labels {
            let key = lbl.as_deref().unwrap_or("unlabeled").to_owned();
            *counts.entry(key).or_insert(0) += 1;
        }
        if !counts.is_empty() {
            rows.push((name.to_owned(), counts));
        }
    };
    collect("term_drift", bundle.term_drift.iter().map(|c| &c.label).collect());
    collect("intro_funnel", bundle.intro_funnel.iter().map(|c| &c.label).collect());
    collect("lit_synthesis", bundle.lit_synthesis.iter().map(|c| &c.label).collect());
    collect("result_mechanism", bundle.result_mechanism.iter().map(|c| &c.label).collect());
    collect("process_leak", bundle.process_leak.iter().map(|c| &c.label).collect());
    collect("para_ending", bundle.para_ending.iter().map(|c| &c.label).collect());
    collect("discussion_dialogue", bundle.discussion_dialogue.iter().map(|c| &c.label).collect());
    collect("claim_vs_log_structure", bundle.claim_vs_log_structure.iter().map(|c| &c.label).collect());
    rows
}

fn fmt_opt(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |x| format!("{x:.3}"))
}

fn fmt_delta(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |x| format!("{x:+.3}"))
}

/// Render a Markdown comparison report with `<del>/<ins>` line-level diff blocks.
fn render_markdown(
    before_text: &str,
    after_text: &str,
    before: &AuditReport,
    after: &AuditReport,
    rows: &[ComparisonRow],
    semantic: Option<&CandidateBundle>,
) -> String {
    let mut out = String::new();
    out.push_str("# Papper Audit Comparison Report\n\n");
    if before.profile.language != after.profile.language || before.profile.profile_id != after.profile.profile_id {
        out.push_str(&format!(
            "> [!WARNING]\n> Profile mismatch: before=`{}` ({}) vs after=`{}` ({}).\n\n",
            before.profile.profile_id,
            before.profile.language,
            after.profile.profile_id,
            after.profile.language,
        ));
    }
    out.push_str(&format!(
        "- **Profile**: `{}` (`{}`)\n- **Before**: {} units, {} sentences, {} paragraphs\n- **After**: {} units, {} sentences, {} paragraphs\n\n",
        after.profile.profile_id,
        after.profile.language,
        before.overall.units,
        before.overall.sentences,
        before.overall.paragraphs,
        after.overall.units,
        after.overall.sentences,
        after.overall.paragraphs,
    ));

    out.push_str("## 1. Metric Comparison Against Human Baseline\n\n");
    out.push_str("| Metric | Before | After | Delta | Human Reference | Status |\n");
    out.push_str("| :--- | :---: | :---: | :---: | :---: | :--- |\n");
    for r in rows {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | `{}` | {} |\n",
            r.metric,
            fmt_opt(r.before),
            fmt_opt(r.after),
            fmt_delta(r.delta),
            r.reference,
            r.status,
        ));
    }

    out.push_str("\n## 2. Localized Hits Summary\n\n");
    out.push_str(&format!(
        "- Before hits (A/B): {} | (F raw): {} | After hits (A/B): {} | (F raw): {}\n",
        count_by_tiers(&before.hits, &["A", "B"]),
        count_by_tiers(&before.hits, &["F"]),
        count_by_tiers(&after.hits, &["A", "B"]),
        count_by_tiers(&after.hits, &["F"]),
    ));

    if let Some(bundle) = semantic {
        out.push_str("\n## 3. Semantic-Layer Summary\n\n");
        for (cat, counts) in summarize_semantic(bundle) {
            let parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            out.push_str(&format!("- `{cat}`: {}\n", parts.join(", ")));
        }
    }

    out.push_str("\n## 4. Text Diff (`<del>` = removed, `<ins>` = added)\n\n");
    for op in diff_lines(before_text, after_text) {
        match op {
            DiffOp::Same(line) => {
                out.push_str(&line);
                out.push('\n');
            }
            DiffOp::Delete(line) => {
                out.push_str("<del>");
                out.push_str(&line);
                out.push_str("</del>\n");
            }
            DiffOp::Insert(line) => {
                out.push_str("<ins>");
                out.push_str(&line);
                out.push_str("</ins>\n");
            }
        }
    }
    out
}

/// Render a standalone HTML comparison report with red/green inline diff styling.
fn render_html(
    before_text: &str,
    after_text: &str,
    before: &AuditReport,
    after: &AuditReport,
    rows: &[ComparisonRow],
    semantic: Option<&CandidateBundle>,
) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Papper Audit Report</title><style>");
    out.push_str("body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;max-width:920px;margin:32px auto;padding:0 20px;line-height:1.75;color:#222}");
    out.push_str("table{border-collapse:collapse;width:100%;font-size:14px;margin:16px 0}th,td{border:1px solid #ddd;padding:6px 10px;text-align:left}th{background:#f5f5f5}");
    out.push_str(".del{background:#ffebee;color:#b71c1c;text-decoration:line-through;padding:1px 3px}.ins{background:#e8f5e9;color:#1b5e20;padding:1px 3px}");
    out.push_str(".warn{color:#c62828;font-weight:600}.ok{color:#2e7d32}.muted{color:#666}");
    out.push_str("</style></head><body><h1>Papper Audit Comparison Report</h1>");
    if before.profile.language != after.profile.language || before.profile.profile_id != after.profile.profile_id {
        out.push_str(&format!(
            "<p class=\"warn\">Profile mismatch: before={} ({}) vs after={} ({})</p>",
            encode_text(&before.profile.profile_id),
            encode_text(&before.profile.language),
            encode_text(&after.profile.profile_id),
            encode_text(&after.profile.language),
        ));
    }
    out.push_str(&format!(
        "<p><strong>Profile:</strong> <code>{}</code> ({}) | <strong>Before:</strong> {} units / {} sents | <strong>After:</strong> {} units / {} sents</p>",
        encode_text(&after.profile.profile_id),
        encode_text(&after.profile.language),
        before.overall.units,
        before.overall.sentences,
        after.overall.units,
        after.overall.sentences,
    ));

    out.push_str("<h2>1. Metrics</h2><table><tr><th>Metric</th><th>Before</th><th>After</th><th>Delta</th><th>Reference</th><th>Status</th></tr>");
    for r in rows {
        let cls = if r.is_alert {
            "warn"
        } else if r.status == "ok" || r.status == "within" {
            "ok"
        } else {
            "muted"
        };
        out.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td><td class=\"{}\">{}</td></tr>",
            encode_text(&r.metric),
            fmt_opt(r.before),
            fmt_opt(r.after),
            fmt_delta(r.delta),
            encode_text(&r.reference),
            cls,
            encode_text(&r.status),
        ));
    }
    out.push_str("</table>");

    if let Some(bundle) = semantic {
        out.push_str("<h2>2. Semantic Summary</h2><ul>");
        for (cat, counts) in summarize_semantic(bundle) {
            let parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            out.push_str(&format!(
                "<li><code>{}</code>: {}</li>",
                encode_text(&cat),
                encode_text(&parts.join(", "))
            ));
        }
        out.push_str("</ul>");
    }

    out.push_str("<h2>3. Text Diff</h2><div>");
    for op in diff_lines(before_text, after_text) {
        match op {
            DiffOp::Same(line) => {
                if !line.trim().is_empty() {
                    out.push_str(&format!("<p>{}</p>", encode_text(&line)));
                }
            }
            DiffOp::Delete(line) => {
                out.push_str(&format!("<p><span class=\"del\">{}</span></p>", encode_text(&line)));
            }
            DiffOp::Insert(line) => {
                out.push_str(&format!("<p><span class=\"ins\">{}</span></p>", encode_text(&line)));
            }
        }
    }
    out.push_str("</div></body></html>");
    out
}

fn count_by_tiers(hits: &[crate::metrics_en::AuditHit], tiers: &[&str]) -> usize {
    hits.iter().filter(|h| tiers.contains(&h.tier.as_str())).count()
}

enum DiffOp {
    Same(String),
    Delete(String),
    Insert(String),
}

/// Compute a minimal LCS line diff after trimming identical prefix and suffix lines so long PhD
/// manuscripts with localized edits never fall back to full-document delete/insert.
fn diff_lines(before: &str, after: &str) -> Vec<DiffOp> {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();

    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (a.len() - prefix)
        && suffix < (b.len() - prefix)
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(a.len().max(b.len()));
    for &line in &a[..prefix] {
        ops.push(DiffOp::Same(line.to_owned()));
    }

    let mid_a = &a[prefix..a.len() - suffix];
    let mid_b = &b[prefix..b.len() - suffix];
    let (n, m) = (mid_a.len(), mid_b.len());

    if n == 0 {
        for &line in mid_b {
            ops.push(DiffOp::Insert(line.to_owned()));
        }
    } else if m == 0 {
        for &line in mid_a {
            ops.push(DiffOp::Delete(line.to_owned()));
        }
    } else if n.saturating_mul(m) > 4_000_000 {
        for &line in mid_a {
            ops.push(DiffOp::Delete(line.to_owned()));
        }
        for &line in mid_b {
            ops.push(DiffOp::Insert(line.to_owned()));
        }
    } else {
        let mut dp = vec![vec![0u32; m + 1]; n + 1];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i][j] = if mid_a[i] == mid_b[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if mid_a[i] == mid_b[j] {
                ops.push(DiffOp::Same(mid_a[i].to_owned()));
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                ops.push(DiffOp::Delete(mid_a[i].to_owned()));
                i += 1;
            } else {
                ops.push(DiffOp::Insert(mid_b[j].to_owned()));
                j += 1;
            }
        }
        while i < n {
            ops.push(DiffOp::Delete(mid_a[i].to_owned()));
            i += 1;
        }
        while j < m {
            ops.push(DiffOp::Insert(mid_b[j].to_owned()));
            j += 1;
        }
    }

    for &line in &a[a.len() - suffix..] {
        ops.push(DiffOp::Same(line.to_owned()));
    }
    ops
}
