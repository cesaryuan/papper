//! End-to-end behavioral tests for language auto-detection, bidirectional auditing, reports, and calibration.

use papper_audit::calibrate::calibrate_from_markdown_dir;
use papper_audit::report::{ReportFormat, render_comparison_report};
use papper_audit::{AuditOptions, audit_markdown};

/// Without explicit `lang:` in YAML or CLI flags, prose script ratio must pick the right built-in profile.
#[test]
fn auto_detects_language_and_flags_telegraph_zh_draft() {
    let md = "\
# 引言 {#sec:intro}

一幅桥塔图像显示剥落轮廓。钢箱梁暗线带来困难。缺陷位置已经确定。模型需要独立检验。

## 怎样判断更新效果

手头只有一张图像。我们去掉候选边偏好。然后开关末段惩罚。结果未达到门槛。该组只用于受控比较。
";
    let report = audit_markdown("draft.md", md, &AuditOptions::default()).expect("audit must run");
    assert_eq!(report.profile.profile_id, "civil-zh-phd");
    assert!(
        report.profile.reason.contains("auto-detected `zh`"),
        "unexpected reason: {}",
        report.profile.reason
    );

    // Choppy short sentences must trigger below_p10 on mean_sent_zh.
    let len_finding = report
        .band_findings
        .iter()
        .find(|f| f.metric == "mean_sent_zh")
        .expect("mean_sent_zh finding");
    assert_eq!(len_finding.status, "below_p10");

    // Interrogative heading and colloquial debugging words must be localized.
    assert!(report.hits.iter().any(|h| h.rule == "question_heading"));
    assert!(report.hits.iter().any(|h| h.rule == "colloquial_or_debug_register"));
}

/// English drafts without YAML `lang:` must auto-select `civil-en-journal` and catch Gemini-style excess markers.
#[test]
fn auto_detects_english_and_catches_excess_vocab_and_em_dash() {
    let md = "\
# Introduction

Specifically, structural health monitoring plays a pivotal role in modern bridge management — underscoring the intricate interplay between sensor noise and finite element updating, thereby paving the way for seamless digital twins. Moreover, this comprehensive framework leverages robust features — notably improving accuracy, thereby demonstrating remarkable performance across benchmarks.
";
    let report = audit_markdown("paper.md", md, &AuditOptions::default()).expect("audit must run");
    assert_eq!(report.profile.profile_id, "civil-en-journal");
    assert!(report.profile.reason.contains("auto-detected `en`"));
    assert!(report.hits.iter().any(|h| h.rule == "strict_excess_vocab"));
    assert!(report.hits.iter().any(|h| h.rule == "em_dash_fingerprint"));
    assert!(report.hits.iter().any(|h| h.rule == "participial_tail"));
    assert!(report.hits.iter().any(|h| h.rule == "grandiose_cliche"));
}

/// Before/after comparison report must reflect metric reduction and inline diff markers.
#[test]
fn comparison_report_renders_markdown_and_html_diffs() {
    let before_md = "# Introduction\n\nThis pivotal framework — notably robust — plays a crucial role, thereby paving the way for future work.\n";
    let after_md = "# Introduction\n\nThis finite element updating method reduces modal frequency error by 4.2% under 5% sensor noise.\n";
    let opts = AuditOptions::default();
    let before = audit_markdown("before.md", before_md, &opts).unwrap();
    let after = audit_markdown("after.md", after_md, &opts).unwrap();

    let md_rep = render_comparison_report(before_md, after_md, &before, &after, None, ReportFormat::Markdown);
    assert!(md_rep.contains("<del>"));
    assert!(md_rep.contains("<ins>"));
    assert!(md_rep.contains("strict_excess_per_1k"));

    let html_rep = render_comparison_report(before_md, after_md, &before, &after, None, ReportFormat::Html);
    assert!(html_rep.contains("<!DOCTYPE html>"));
    assert!(html_rep.contains("class=\"del\""));
    assert!(html_rep.contains("class=\"ins\""));
}

/// Calibrating from a directory of clean human Markdown files produces valid P10 <= P50 <= P90 bounds.
#[test]
fn calibrate_from_markdown_dir_computes_ordered_quantiles() {
    let dir = tempfile::tempdir().unwrap();
    let sample = "\
# Introduction

Bridge finite element model updating relies on measured modal frequencies and mode shapes to identify structural stiffness degradation under operational loads. When ambient vibration data are corrupted by temperature variations, modal parameters exhibit non-negligible drift that complicates damage localization. Consequently, probabilistic updating formulations are widely adopted in civil engineering to quantify parameter uncertainty. Furthermore, sensitivity-based optimization requires accurate baseline meshes to avoid modeling bias.

# Methodology

The proposed procedure constructs a parameterized shell-and-beam finite element mesh and updates local Young's modulus values using a regularized Gauss-Newton solver. Measured frequencies are weighted inversely by their identification variance across twenty ambient datasets. Boundary stiffness springs are retained at the abutments because longitudinal restraint strongly governs the first bending mode. In addition, cross-validation is performed on held-out load cases to verify predictive stiffness bounds.

# Results

Updating reduces the root-mean-square frequency discrepancy from 6.4% to 1.1% across the first six vibration modes. The identified deck stiffness reduction aligns within 8% of core-drilling test measurements reported during the 2019 inspection. However, higher torsional modes remain sensitive to diaphragm modeling assumptions. These results indicate that combining modal residuals with static deflection measurements improves identifiability for multi-girder bridges.
";
    for idx in 0..3 {
        std::fs::write(dir.path().join(format!("paper_{idx}.md")), sample).unwrap();
    }
    let profile = calibrate_from_markdown_dir(dir.path(), "en", "custom-en", "Test Civil").unwrap();
    assert_eq!(profile.calibration_corpus.human_docs, 3);
    let len = &profile.bidirectional_bounds["mean_sent_words"];
    assert!(len.p10 <= len.p50 && len.p50 <= len.p90 && len.p50 > 10.0);
}
