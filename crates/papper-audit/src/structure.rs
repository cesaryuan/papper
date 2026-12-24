//! Document-level structural diagnostics that detect "technical report / experiment log"
//! patterns across Abstract, Results, and Discussion without penalizing normal engineering prose.

use crate::clean::{CleanedDocument, SectionKind};
use crate::metrics_en::{AuditHit, MetricSummary, round3, truncate_snippet};
use crate::metrics_zh::count_han;
use regex::Regex;
use std::sync::OnceLock;

/// Evaluate empirically calibrated technical-report structure metrics and attach them to
/// `summary.values` (with optional localized `C`-tier hits).
///
/// Conditional metrics (`abstract_num_per_100`, `disc_cite_per_1k`, `results_data_first_ratio`,
/// `case_id_per_1k`) are omitted whenever the corresponding section is absent or below the
/// minimum size gate so short drafts or manuscripts without a Discussion never false-alarm.
pub fn evaluate_report_structure(
    doc: &CleanedDocument,
    language: &str,
    summary: &mut MetricSummary,
    hits: &mut Vec<AuditHit>,
    collect_hits: bool,
) {
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static CITE_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_STRIP_ZH: OnceLock<Regex> = OnceLock::new();
    static NUM_STRIP_EN: OnceLock<Regex> = OnceLock::new();
    static NUM_TOKEN: OnceLock<Regex> = OnceLock::new();
    static CASE_ID_ZH: OnceLock<Regex> = OnceLock::new();
    static CASE_ID_EN: OnceLock<Regex> = OnceLock::new();
    static DATA_FIRST_ZH: OnceLock<Regex> = OnceLock::new();
    static DATA_FIRST_EN: OnceLock<Regex> = OnceLock::new();

    let word_re = WORD_RE.get_or_init(|| Regex::new(r"[A-Za-z]+").expect("valid word regex"));
    let cite_re = CITE_RE.get_or_init(|| {
        Regex::new(
            r"\[(?:[^\[\]]*@[^\[\]]+)\]|\[\d+(?:\s*[,，\-–—]\s*\d+)*\]|\([A-Z][A-Za-z\-]+(?:\s+(?:et\s+al\.|and\s+[A-Z][A-Za-z\-]+))?,\s*(?:19|20)\d{2}[a-z]?(?:;\s*[A-Z][^)]*(?:19|20)\d{2}[a-z]?)*\)",
        )
        .expect("valid cite regex")
    });
    let num_strip_zh = NUM_STRIP_ZH.get_or_init(|| {
        Regex::new(r"(?:图|表|式|第)\s*[\d\.一二三四五六七八九十]+(?:\s*[-—]\s*\d+)?|\b(?:19|20)\d{2}\s*年|\[\d+(?:\s*[,，\-–—]\s*\d+)*\]|\[[^\]]*@[^\]]+\]|@(?:fig|tbl|eq|sec):[\w\-]+")
            .expect("valid zh num strip regex")
    });
    let num_strip_en = NUM_STRIP_EN.get_or_init(|| {
        Regex::new(r"(?i)\b(?:fig(?:ure|\.)?|table|eq\.?|section|ref\.?|step|stage)\s*\d+(?:\.\d+)?|\b(?:19|20)\d{2}\b|\[\d+(?:\s*[,–\-]\s*\d+)*\]|\[[^\]]*@[^\]]+\]|@(?:fig|tbl|eq|sec):[\w\-]+")
            .expect("valid en num strip regex")
    });
    let num_token = NUM_TOKEN.get_or_init(|| Regex::new(r"\d[\d,]*(?:\.\d+)?%?").expect("valid num token regex"));
    let case_id_zh = CASE_ID_ZH.get_or_init(|| {
        Regex::new(r"(?:机位|钢板|试件|样本|构件|测点|工况|编号|裂缝|剥落)\s*[A-Za-z]?\d{2,4}")
            .expect("valid zh case id regex")
    });
    let case_id_en = CASE_ID_EN.get_or_init(|| {
        Regex::new(r"(?i)\b(?:specimen|sample|case|bridge|plate|view|camera|sensor|run|id|beam|column|girder)\s*#?[A-Za-z]?\d{2,4}\b")
            .expect("valid en case id regex")
    });
    let data_first_zh = DATA_FIRST_ZH.get_or_init(|| {
        Regex::new(r"^(?:如\s*|由\s*)?(?:@?(?:fig|tbl):[\w\-]+|图\s*[S\d]|表\s*[S\d]|(?:在|对|以)(?:原|全部|另|最初|上述|这|扩展|小样本|全量|同一|同)?\s*\d+|(?:在|对|以)?(?:机位|钢板|试件|样本|工况|模型|裂缝|剥落)\s*[A-Za-z]?\d+)")
            .expect("valid zh data-first regex")
    });
    let data_first_en = DATA_FIRST_EN.get_or_init(|| {
        Regex::new(r"(?i)^(?:as\s+shown\s+in\s+|in\s+|from\s+)?(?:fig(?:ure|\.)?\s*\d|table\s*\d|@?(?:fig|tbl):|(?:for|in)\s+(?:case|specimen|bridge|test|sample|model|scenario)\s*[a-z]?\d|case\s*\d|specimen\s*\d)")
            .expect("valid en data-first regex")
    });

    let is_zh = language == "zh";
    let count_units = |s: &str| -> usize {
        if is_zh { count_han(s) } else { word_re.find_iter(s).count() }
    };

    // 1. Abstract numeric density (per 100 units), gated on >= 40 units.
    if let Some(abs_text) = doc.abstract_text.as_deref() {
        let abs_u = count_units(abs_text);
        if abs_u >= 40 {
            let cleaned = if is_zh {
                num_strip_zh.replace_all(abs_text, "")
            } else {
                num_strip_en.replace_all(abs_text, "")
            };
            let n_nums = num_token.find_iter(&cleaned).count();
            let rate = round3(n_nums as f64 / (abs_u as f64 / 100.0));
            summary.values.insert("abstract_num_per_100".into(), rate);
            if collect_hits && n_nums > 0 {
                hits.push(AuditHit {
                    tier: "C".into(),
                    rule: "abstract_numeric_overload".into(),
                    line: doc.abstract_line.unwrap_or(1),
                    section: SectionKind::Abstract,
                    matched: format!("{n_nums} numbers / {abs_u} {}", if is_zh { "chars" } else { "words" }),
                    snippet: truncate_snippet(abs_text, 90),
                    suggestion: if is_zh {
                        "摘要数值偏密集（易读如测试验收报告）；建议保留 2-3 组支撑核心论断的代表性定量结果，其余移入正文结果节".into()
                    } else {
                        "Abstract is overloaded with test numbers (reads like a test summary); keep 2-3 representative quantitative findings and move detailed numbers to Results".into()
                    },
                });
            }
        }
    }

    // 2. Specific 2-4 digit sample/specimen/view IDs in body prose (per 1k units), gated on >= 500 units.
    if summary.units >= 500 {
        let cid_re = if is_zh { case_id_zh } else { case_id_en };
        let mut cid_cnt = 0usize;
        for p in &doc.paragraphs {
            for m in cid_re.find_iter(&p.lexical_text) {
                // In Chinese prose, exclude count phrases like "裂缝 100 张" / "试件 48 份" or physical
                // quantities ("裂缝 45 mm") so only genuine specimen/view IDs ("机位 039", "钢板 154") count.
                if is_zh {
                    let tail = p.lexical_text[m.end()..].trim_start();
                    if tail.chars().next().is_some_and(|c| {
                        matches!(
                            c,
                            '张' | '份' | '个' | '组' | '例' | '次' | '步' | '条' | '项' | '种'
                                | '类' | '块' | '片' | '根' | '层' | '段' | '对' | '套' | '幅'
                                | 'm' | 'c' | 'k' | 'M' | 'G' | '%'
                        )
                    }) {
                        continue;
                    }
                }
                cid_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "C".into(),
                        rule: "case_id_inventory".into(),
                        line: p.line,
                        section: p.section,
                        matched: m.as_str().to_owned(),
                        snippet: truncate_snippet(&p.text, 90),
                        suggestion: if is_zh {
                            "正文高频出现原始样本/机位编号（偏工程实验台账）；建议仅在典型代表案例中保留编号，其余归纳为共性规律或移入补充材料".into()
                        } else {
                            "Frequent raw specimen/view IDs in main prose (reads like an experiment log); reserve IDs for key representative cases and generalize recurring patterns".into()
                        },
                    });
                }
            }
        }
        let cid_rate = round3(cid_cnt as f64 / (summary.units as f64 / 1000.0));
        summary.values.insert("case_id_per_1k".into(), cid_rate);
    }

    // 3. Results "data/object-first" paragraph opener ratio, gated on >= 4 substantive Results paragraphs.
    let df_re = if is_zh { data_first_zh } else { data_first_en };
    let res_paras: Vec<_> = doc
        .paragraphs
        .iter()
        .filter(|p| p.section == SectionKind::Results && count_units(&p.lexical_text) >= 20)
        .collect();
    if res_paras.len() >= 4 {
        let mut df_cnt = 0usize;
        for p in &res_paras {
            if let Some(m) = df_re.find(p.text.trim()) {
                df_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "C".into(),
                        rule: "data_first_results_opener".into(),
                        line: p.line,
                        section: p.section,
                        matched: m.as_str().to_owned(),
                        snippet: truncate_snippet(&p.text, 90),
                        suggestion: if is_zh {
                            "结果段以图表/样本数/编号开头（偏技术报告报账体）；建议段首改为先陈述科学发现或力学规律，再用图表和样本数据佐证".into()
                        } else {
                            "Results paragraph opens with a figure/table/case ID (report-style listing); lead with the scientific finding and follow with supporting data".into()
                        },
                    });
                }
            }
        }
        summary.values.insert(
            "results_data_first_ratio".into(),
            round3(df_cnt as f64 / res_paras.len() as f64),
        );
    }

    // 4. Discussion citation dialogue rate (per 1k units), gated ONLY when Discussion >= 200 units
    //    AND Intro has >= 2 citations so papers without a dedicated Discussion never false-alarm.
    let intro_cites: usize = doc
        .paragraphs
        .iter()
        .filter(|p| p.section == SectionKind::Intro)
        .map(|p| cite_re.find_iter(&p.text).count())
        .sum();
    let disc_paras: Vec<_> = doc
        .paragraphs
        .iter()
        .filter(|p| p.section == SectionKind::Discussion)
        .collect();
    let disc_units: usize = disc_paras.iter().map(|p| count_units(&p.lexical_text)).sum();
    if disc_units >= 200 && intro_cites >= 2 {
        let disc_cites: usize = disc_paras
            .iter()
            .map(|p| cite_re.find_iter(&p.text).count())
            .sum();
        let disc_rate = round3(disc_cites as f64 / (disc_units as f64 / 1000.0));
        summary.values.insert("disc_cite_per_1k".into(), disc_rate);
    }
}
