//! Before/after Markdown and HTML comparison report generator for `papper audit report`.

use crate::AuditReport;
use crate::candidates::CandidateBundle;
use html_escape::encode_text;
use std::collections::BTreeMap;

/// Output format for before/after comparison reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Markdown,
    Html,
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
    match format {
        ReportFormat::Markdown => render_markdown(before_text, after_text, before, after, semantic),
        ReportFormat::Html => render_html(before_text, after_text, before, after, semantic),
    }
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
    rows
}

/// Render a Markdown comparison report with `<del>/<ins>` line-level diff blocks.
fn render_markdown(
    before_text: &str,
    after_text: &str,
    before: &AuditReport,
    after: &AuditReport,
    semantic: Option<&CandidateBundle>,
) -> String {
    let mut out = String::new();
    out.push_str("# Papper Audit Comparison Report\n\n");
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
    out.push_str("| Metric | Before | After | Delta | Human `[P10, P50, P90]` | Status |\n");
    out.push_str("| :--- | :---: | :---: | :---: | :---: | :--- |\n");

    let after_status: BTreeMap<&str, &str> = after
        .band_findings
        .iter()
        .map(|f| (f.metric.as_str(), f.status.as_str()))
        .collect();
    let bands: BTreeMap<&str, (f64, f64, f64)> = after
        .band_findings
        .iter()
        .map(|f| (f.metric.as_str(), (f.p10, f.p50, f.p90)))
        .collect();

    for (key, b_val) in &before.overall.values {
        let a_val = after.overall.values.get(key).copied().unwrap_or(0.0);
        let delta = a_val - b_val;
        let band_str = bands
            .get(key.as_str())
            .map(|(p10, p50, p90)| format!("`{p10:.2} / {p50:.2} / {p90:.2}`"))
            .unwrap_or_else(|| "—".into());
        let status = after_status.get(key.as_str()).copied().unwrap_or("ok");
        out.push_str(&format!(
            "| `{key}` | {b_val:.3} | {a_val:.3} | {delta:+.3} | {band_str} | {status} |\n"
        ));
    }

    out.push_str("\n## 2. Localized Hits Summary\n\n");
    out.push_str(&format!(
        "- Before hits (A/B/F): {} | After hits (A/B/F): {}\n",
        count_actionable(&before.hits),
        count_actionable(&after.hits),
    ));

    if let Some(bundle) = semantic {
        out.push_str("\n## 3. Semantic-Layer Summary\n\n");
        for (cat, counts) in summarize_semantic(bundle) {
            let parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            out.push_str(&format!("- `{cat}`: {}\n", parts.join(", ")));
        }
    }

    out.push_str("\n## 4. Text Diff (`<del>` = removed, `<ins>` = added)\n\n");
    let ops = diff_lines(before_text, after_text);
    for op in ops {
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
    semantic: Option<&CandidateBundle>,
) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Papper Audit Report</title><style>");
    out.push_str("body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;max-width:900px;margin:32px auto;padding:0 20px;line-height:1.75;color:#222}");
    out.push_str("table{border-collapse:collapse;width:100%;font-size:14px;margin:16px 0}th,td{border:1px solid #ddd;padding:6px 10px;text-align:left}th{background:#f5f5f5}");
    out.push_str(".del{background:#ffebee;color:#b71c1c;text-decoration:line-through;padding:1px 3px}.ins{background:#e8f5e9;color:#1b5e20;padding:1px 3px}");
    out.push_str(".warn{color:#c62828;font-weight:600}.ok{color:#2e7d32}");
    out.push_str("</style></head><body><h1>Papper Audit Comparison Report</h1>");
    out.push_str(&format!(
        "<p><strong>Profile:</strong> <code>{}</code> ({}) | <strong>Before:</strong> {} units / {} sents | <strong>After:</strong> {} units / {} sents</p>",
        encode_text(&after.profile.profile_id),
        encode_text(&after.profile.language),
        before.overall.units,
        before.overall.sentences,
        after.overall.units,
        after.overall.sentences,
    ));

    out.push_str("<h2>1. Metrics</h2><table><tr><th>Metric</th><th>Before</th><th>After</th><th>Delta</th><th>Status</th></tr>");
    let after_status: BTreeMap<&str, &str> = after
        .band_findings
        .iter()
        .map(|f| (f.metric.as_str(), f.status.as_str()))
        .collect();
    for (key, b_val) in &before.overall.values {
        let a_val = after.overall.values.get(key).copied().unwrap_or(0.0);
        let delta = a_val - b_val;
        let status = after_status.get(key.as_str()).copied().unwrap_or("ok");
        let cls = if status == "ok" { "ok" } else { "warn" };
        out.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{:.3}</td><td>{:.3}</td><td>{:+.3}</td><td class=\"{}\">{}</td></tr>",
            encode_text(key),
            b_val,
            a_val,
            delta,
            cls,
            encode_text(status)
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

/// Count actionable (non-X) localized hits.
fn count_actionable(hits: &[crate::metrics_en::AuditHit]) -> usize {
    hits.iter().filter(|h| h.tier != "X").count()
}

enum DiffOp {
    Same(String),
    Delete(String),
    Insert(String),
}

/// Compute a minimal LCS line diff without external dependencies.
fn diff_lines(before: &str, after: &str) -> Vec<DiffOp> {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let (n, m) = (a.len(), b.len());
    // Fall back to simple block replacement on huge inputs (>2500 lines) to avoid quadratic RAM.
    if n.saturating_mul(m) > 4_000_000 {
        let mut ops = Vec::with_capacity(n + m);
        for line in a {
            ops.push(DiffOp::Delete(line.to_owned()));
        }
        for line in b {
            ops.push(DiffOp::Insert(line.to_owned()));
        }
        return ops;
    }

    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut ops = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(DiffOp::Same(a[i].to_owned()));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            ops.push(DiffOp::Delete(a[i].to_owned()));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(b[j].to_owned()));
            j += 1;
        }
    }
    while i < n {
        ops.push(DiffOp::Delete(a[i].to_owned()));
        i += 1;
    }
    while j < m {
        ops.push(DiffOp::Insert(b[j].to_owned()));
        j += 1;
    }
    ops
}
