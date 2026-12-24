//! Behavioral regression tests for `papper-audit` covering cleaning, metrics, calibration,
//! bottom-up discovery, semantic validation, and before/after reporting.

use papper_audit::calibrate::calibrate_from_markdown_dir;
use papper_audit::candidates::extract_candidates;
use papper_audit::clean::clean_markdown_str;
use papper_audit::discover::discover_from_dirs;
use papper_audit::report::{ReportFormat, render_comparison_report};
use papper_audit::{AuditOptions, audit_markdown};

/// Without explicit `lang:`, prose script ratio must pick the right built-in profile and catch telegraph prose.
#[test]
fn auto_detects_language_and_flags_telegraph_zh_draft() {
    let md = "\
# 引言 {#sec:intro}

一幅桥塔图像显示剥落轮廓。钢箱梁暗线带来困难。缺陷位置已经确定。模型需要独立检验。

## 怎样判断更新效果

手头只有一张图像。我们去掉候选边偏好。然后开关末段惩罚。
";
    let report = audit_markdown("draft.md", md, &AuditOptions::default()).expect("audit must run");
    assert_eq!(report.profile.profile_id, "civil-zh-phd");
    assert!(report.profile.reason.contains("auto-detected `zh`"));

    let len_finding = report
        .band_findings
        .iter()
        .find(|f| f.metric == "mean_sent_zh")
        .expect("mean_sent_zh finding");
    assert_eq!(len_finding.status, "below_p10");
    assert!(len_finding.actionable);
    assert!(report.hits.iter().any(|h| h.rule == "question_heading"));
    assert!(report.hits.iter().any(|h| h.rule == "colloquial_or_debug_register"));
}

/// UTF-8 BOM + YAML `lang: zh-CN` must be honored even when prose contains mostly Latin text.
#[test]
fn handles_utf8_bom_yaml_lang_and_rejects_unknown_lang_flag() {
    let md = "\u{feff}---\nlang: zh-CN\n---\n\n# Introduction\n\nBridge vibration test results.\n";
    let rep = audit_markdown("bom.md", md, &AuditOptions::default()).unwrap();
    assert_eq!(rep.profile.profile_id, "civil-zh-phd");
    assert!(rep.profile.reason.contains("YAML lang"));

    let bad = audit_markdown(
        "bad.md",
        md,
        &AuditOptions {
            lang_override: Some("xx".into()),
            ..Default::default()
        },
    );
    assert!(bad.is_err());
}

/// Standalone `**` must never panic; styled Papper Divs preserve prose; footnotes/comments/fences are skipped.
#[test]
fn cleaner_handles_stars_styled_divs_fences_footnotes_and_citations() {
    let md = "\
# Introduction

**

::: {custom-style=\"Revision Para\"}
The analysis of bridge data followed [@workflow2021].
:::

````markdown
```
pivotal delve workflow
```
````

<!--
pivotal multi-line comment
-->

[^fn1]: This pivotal example occurs only in a footnote.

# Acknowledgements

This pivotal funding note belongs to back-matter.
";
    let rep = audit_markdown("edge.md", md, &AuditOptions::default()).unwrap();
    // Styled Div prose must survive, while citation key [@workflow2021], fenced code, HTML comment,
    // footnote, and Acknowledgements back-matter must NOT trigger `workflow` or `pivotal`.
    assert_eq!(rep.overall.sentences, 1);
    assert!(!rep.hits.iter().any(|h| h.rule == "workflow_jargon"));
    assert!(!rep.hits.iter().any(|h| h.rule == "strict_excess_vocab"));

    // Chinese formula legends (`式中 $Z$ —— ...`), standard titles (`《...——...》`), and
    // statistical `有放回/无放回抽样` must not false-positive, while prose em-dashes still trigger.
    let zh_md = "\
# 方法

依据《GB/T 10125-1997 人造气氛腐蚀试验——盐雾试验》，功能函数可表示为如下形式，式中 $Z$ —— 结构功能函数；$R$ —— 结构抗力。
抽样过程采用有放回抽样与无放回抽样两种策略。
桥梁退化源于一个关键因素——拉索长期腐蚀引起的有效截面损失。
";
    let zh_rep = audit_markdown("zh_edge.md", zh_md, &AuditOptions::default()).unwrap();
    let em_hits: Vec<_> = zh_rep.hits.iter().filter(|h| h.rule == "em_dash_fingerprint").collect();
    assert_eq!(em_hits.len(), 1);
    assert!(!zh_rep.hits.iter().any(|h| h.rule == "colloquial_or_debug_register"));
}

/// Short declarative English sentences and headings-only docs must not be erased.
#[test]
fn retains_short_telegraph_sentences_and_checks_headings_without_prose() {
    let short_md = "# Results\n\nThe beam failed. The column buckled. The model converged.\n";
    let rep = audit_markdown("short.md", short_md, &AuditOptions::default()).unwrap();
    assert_eq!(rep.overall.sentences, 3);
    assert!(rep.overall.units >= 9);
    // Short sample (< 50 tokens) must omit `en_mtld` rather than emitting 0.0.
    assert!(!rep.overall.values.contains_key("en_mtld"));

    let headings_only = "# Why does stiffness drop?\n";
    let h_rep = audit_markdown("h.md", headings_only, &AuditOptions::default()).unwrap();
    assert!(h_rep.hits.iter().any(|h| h.rule == "question_heading"));
}

/// 50 completely unique alphabetic tokens have zero MTLD factors and must omit `en_mtld` instead of returning 5e7.
#[test]
fn mtld_omits_degenerate_all_unique_samples() {
    let unique_words: Vec<String> = (0..55)
        .map(|i| {
            let a = (b'a' + (i / 26) as u8) as char;
            let b = (b'a' + (i % 26) as u8) as char;
            format!("uniqword{a}{b}")
        })
        .collect();
    let md = format!("# Introduction\n\n{}.\n", unique_words.join(" "));
    let rep = audit_markdown("uniq.md", &md, &AuditOptions::default()).unwrap();
    assert!(!rep.overall.values.contains_key("en_mtld"));
}

/// Comparison report must flag exceeded upper-bound rules (never `ok`), validate semantic labels,
/// and avoid full-document delete/insert on identical 2001-line manuscripts.
#[test]
fn report_flags_exceeded_upper_rules_validates_labels_and_handles_long_identical_diffs() {
    let before_md = "# Introduction\n\nFinite element updating reduces frequency error.\n";
    let after_md = "# Introduction\n\nThis pivotal workflow plays a crucial role, thereby paving the way.\n";
    let opts = AuditOptions::default();
    let before = audit_markdown("before.md", before_md, &opts).unwrap();
    let after = audit_markdown("after.md", after_md, &opts).unwrap();

    let md_rep = render_comparison_report(before_md, after_md, &before, &after, None, ReportFormat::Markdown);
    assert!(md_rep.contains("ALERT (B)"));
    assert!(md_rep.contains("ALERT (F)"));

    let html_rep = render_comparison_report(before_md, after_md, &before, &after, None, ReportFormat::Html);
    assert!(html_rep.contains("class=\"warn\">ALERT"));

    // Invalid semantic label must fail validation explicitly.
    let doc = clean_markdown_str(after_md);
    let mut bundle = extract_candidates("after.md", "en", "civil-en-journal", &doc);
    bundle.para_ending[0].label = Some("made_up_label".into());
    assert!(bundle.validate_labels().is_err());

    // Identical 2,050-line manuscript must emit zero <del> or <ins> lines.
    let long_md = (0..2050)
        .map(|i| format!("Line {i} describes bridge modal stiffness identification."))
        .collect::<Vec<_>>()
        .join("\n");
    let same_rep = render_comparison_report(&long_md, &long_md, &before, &before, None, ReportFormat::Markdown);
    let diff_body = same_rep.split("## 4. Text Diff").nth(1).unwrap();
    assert!(!diff_body.contains("\n<del>"));
    assert!(!diff_body.contains("\n<ins>"));
}

/// Multi-file manuscripts (`main.md` including `chapter.md`) must be counted once in calibrate & discover,
/// and `discover --top N` must break ties deterministically.
#[test]
fn calibrate_deduplicates_includes_and_discover_is_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let chapter = "\
# Introduction

Bridge vibration monitoring relies on measured modal frequencies because ambient temperature affects deck stiffness. Due to sensor noise, filtering is required in field tests. In our experiments, modal damping was estimated from free-decay curves. The results show stable frequency tracking under normal traffic loads. Moreover, field verification confirmed stiffness bounds.

# Methodology

The finite element model updates element stiffness using measured eigenvalues. Sensitivity matrices are assembled at each Gauss-Newton iteration. Regularization stabilizes ill-conditioned inverse problems. Validation tests confirm modal assurance above ninety percent. Further sensitivity checks verify boundary conditions.
";
    std::fs::write(dir.path().join("chapter.md"), chapter).unwrap();
    std::fs::write(
        dir.path().join("main.md"),
        "---\ntitle: Main\n---\n\n[]{t=\"include\" path=\"chapter.md\"}\n",
    )
    .unwrap();

    let profile = calibrate_from_markdown_dir(dir.path(), "en", "custom-en", "Test").unwrap();
    assert_eq!(profile.calibration_corpus.human_docs, 1);

    let ai_dir = tempfile::tempdir().unwrap();
    let ai_doc = "\
# Introduction

Alpha beta gamma delta epsilon across workflow. Zeta eta theta iota kappa across workflow. Lambda mu nu xi omicron across workflow. Pi rho sigma tau upsilon across workflow. Phi chi psi omega extra across workflow.
";
    std::fs::write(ai_dir.path().join("a1.md"), ai_doc).unwrap();
    let r1 = discover_from_dirs(dir.path(), ai_dir.path(), "en", 0.5, 3).unwrap();
    let r2 = discover_from_dirs(dir.path(), ai_dir.path(), "en", 0.5, 3).unwrap();
    let t1: Vec<&str> = r1.ai_overused_terms.iter().map(|t| t.term.as_str()).collect();
    let t2: Vec<&str> = r2.ai_overused_terms.iter().map(|t| t.term.as_str()).collect();
    assert_eq!(t1, t2);
    assert_eq!(r1.human_docs, 1);
}

/// Technical-report structure checks must catch Abstract numeric overload, raw case IDs,
/// data-first Results openers, and zero-citation Discussion (without false-alarming when no Discussion exists).
#[test]
fn detects_technical_report_structure_and_extracts_new_semantic_groups() {
    let md = "\
---
title: Test
lang: zh-CN
abstract: |
  在 660 份网格上，520 份和 30 份偏移超过 1 mm，做功扰动由 0.974% 降至 0.472%。在 8 个机位上误差分别为 5.29 和 5.04 mm，残差为 41.65%、123.65% 与 34.37%。在 149 张图像中多 32 张通过检验。
---

# 引言

桥梁视觉检测技术已经得到广泛关注 [@A2020; @B2021]。传统有限元模型修正主要关注等效刚度参数，而局部几何更新仍需进一步检验 [@C2022]。

# 结果

机位 039 的裂缝最深处为 45.0 mm，局部偏移达到 29.77 mm，表明连接变化会改变沟槽截面形态。

在 48 份网格上，有 40 份偏移超过 1 mm，其中机位 079 的误差集中在沟槽沿线。

表 1 显示，按净体积差选择后裂缝和剥落的扰动分别降至 0.472% 和 0.0128%，且钢板 126 与钢板 154 的结果呈现相同规律。

在 149 张图像中，钢板 126 的第三段长 637.1 mm，钢板 154 的四次弯曲残差均超过 76%。

# 讨论

本研究仅基于单座桥梁的合成观测数据，无法直接外推至真实独立成像条件。局部线弹性试件未包含桥塔转角、隔板、裂面接触和裂纹扩展，文中的做功差异仅反映给定位移下的弹性响应，无法据此估计裂尖强度、疲劳寿命或全桥承载能力。此外，偏移上限仅用于展示取舍关系，实际应用中的允许阈值仍需结合具体构件尺寸与目标力学响应指标综合确定，所有结论均应限定在当前合成试验条件范围之内。同时，受控渲染直接来自目标壳面，消除了图像配准偏差，相关通过率同样不能直接推广到复杂现场巡检图像，标签制备方式本身也会改变部分峰值误差排序。
";
    let rep = audit_markdown("report_like.md", md, &AuditOptions::default()).unwrap();
    assert!(
        rep.upper_findings
            .iter()
            .any(|u| u.metric == "abstract_num_per_100" && u.exceeded),
        "expected abstract_num_per_100 alert"
    );
    assert!(
        rep.upper_findings
            .iter()
            .any(|u| u.metric == "results_data_first_ratio" && u.exceeded),
        "expected results_data_first_ratio alert"
    );
    assert!(
        rep.band_findings
            .iter()
            .any(|b| b.metric == "disc_cite_per_1k" && b.actionable && b.status == "below_p10"),
        "expected low disc_cite_per_1k alert"
    );

    let doc = clean_markdown_str(md);
    let mut bundle = extract_candidates("report_like.md", "zh", "civil-zh-phd", &doc);
    assert_eq!(bundle.discussion_dialogue.len(), 1);
    assert_eq!(bundle.claim_vs_log_structure.len(), 1);
    bundle.discussion_dialogue[0].label = Some("defensive_disclaimer_heavy".into());
    bundle.claim_vs_log_structure[0].label = Some("experiment_log_dump".into());
    assert!(bundle.validate_labels().is_ok());

    // Without a Discussion section, `disc_cite_per_1k` must be omitted cleanly.
    let no_disc = "# 引言\n\n桥梁监测研究进展迅速 [@A2020; @B2021]。\n\n# 结论\n\n该方法有效降低了误差。\n";
    let rep2 = audit_markdown("nodisc.md", no_disc, &AuditOptions::default()).unwrap();
    assert!(!rep2.overall.values.contains_key("disc_cite_per_1k"));
}
