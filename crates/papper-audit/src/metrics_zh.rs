//! Chinese academic prose metrics and line-located rule hits for `papper audit`.

use crate::clean::{CleanedDocument, HeadingItem, ProseParagraph, SectionKind, is_han};
use crate::metrics_en::{AuditHit, MetricSummary, mean, median, mtld_tokens, round3, stdev, truncate_snippet};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// High-risk empty elevation cliches with 0% prevalence in our pre-2023 HIT PhD + civil baseline.
const ZH_HYPE_STRICT: &[&str] = &[
    "奠定了坚实基础",
    "奠定坚实基础",
    "提供了全新视角",
    "提供了新视角",
    "深入剖析",
    "全面揭示",
    "系统梳理",
    "亟待解决",
    "理论意义与实践",
    "理论意义和工程",
];

/// Bottom-up paired GPT Chinese register cluster.
const ZH_GPT_REGISTER: &[&str] = &["因而", "依据", "选取", "考察"];
/// Bottom-up paired Gemini Chinese register cluster.
const ZH_GEMINI_REGISTER: &[&str] = &["涵盖", "开展", "依托", "具备", "架构"];
/// Plain Chinese academic anchor terms dropped to near-zero by tested models.
const ZH_PLAIN_ANCHORS: &[&str] = &["可以", "为了", "一般"];

/// Count Han characters in a string.
#[inline]
pub fn count_han(s: &str) -> usize {
    s.chars().filter(|&c| is_han(c)).count()
}

/// Split a Chinese academic paragraph into sentences (>= 2 Han chars so short telegraph sentences are kept).
pub fn split_sentences_zh(para: &str) -> Vec<String> {
    para.split(['。', '！', '？'])
        .map(str::trim)
        .filter(|s| count_han(s) >= 2)
        .map(str::to_owned)
        .collect()
}

/// Compute a coarse syntactic signature for a Chinese sentence to track adjacent-sentence isomorphism.
pub fn sentence_sig_zh(sent: &str) -> String {
    static STRIP_RE: OnceLock<Regex> = OnceLock::new();
    let stripped = STRIP_RE
        .get_or_init(|| Regex::new(r"\d+(?:\.\d+)?%?").expect("valid strip regex"))
        .replace_all(sent, "N");
    let parts: Vec<&str> = stripped
        .split(['，', '、', '；', '：'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let kws = ["对于", "在", "当", "若", "以", "将", "通过", "采用", "利用", "按", "对", "与", "由", "其"];
    let mut buckets = Vec::new();
    for p in parts.iter().take(4) {
        let n = count_han(p);
        let b = if n <= 6 { "S" } else if n <= 14 { "M" } else { "L" };
        let head = kws.iter().copied().find(|kw| p.starts_with(kw)).unwrap_or("");
        buckets.push(format!("{head}{b}"));
    }
    format!("{}:{}", parts.len(), buckets.join("-"))
}

/// Detect Chinese prose em-dashes while ignoring GB/T formula legends (`式中 x —— 含义`),
/// book/standard titles (`《GB/T ...——...》`), and dashed figure-legend lines (`---`).
fn find_prose_em_dashes_zh(s: &str) -> Vec<&'static str> {
    static BOOK_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static RAW_DASH_RE: OnceLock<Regex> = OnceLock::new();
    let no_books = BOOK_TITLE_RE
        .get_or_init(|| Regex::new(r"《[^》]*》").expect("valid book title regex"))
        .replace_all(s, " ");
    let raw_dash_re = RAW_DASH_RE.get_or_init(|| Regex::new(r"——|--").expect("valid dash regex"));
    let mut found = Vec::new();
    for m in raw_dash_re.find_iter(&no_books) {
        let token = m.as_str();
        if token == "--" {
            let prev_hyphen = no_books[..m.start()].ends_with('-');
            let next_hyphen = no_books[m.end()..].starts_with('-');
            if prev_hyphen || next_hyphen {
                continue;
            }
        }
        let prefix = no_books[..m.start()].trim_end();
        let suffix = no_books[m.end()..].trim_start();
        if prefix.ends_with("式中") || prefix.ends_with("其中") {
            continue;
        }
        let prev_ok = prefix
            .chars()
            .last()
            .is_some_and(|c| is_han(c) || matches!(c, '”' | '」' | '）'));
        let next_ok = suffix
            .chars()
            .next()
            .is_some_and(|c| is_han(c) || matches!(c, '“' | '「' | '（'));
        if prev_ok && next_ok {
            found.push(if token == "——" { "——" } else { "--" });
        }
    }
    found
}

/// Evaluate Chinese academic metrics and collect line-located A/B/F/X hits.
pub fn evaluate_zh(
    paragraphs: &[ProseParagraph],
    headings: &[HeadingItem],
    collect_hits: bool,
) -> (MetricSummary, Vec<AuditHit>) {
    static FAN_AN_RE: OnceLock<Regex> = OnceLock::new();
    static PROMPT_COLON_RE: OnceLock<Regex> = OnceLock::new();
    static TRANS_DANG_RE: OnceLock<Regex> = OnceLock::new();
    static TRANS_TOPIC_RE: OnceLock<Regex> = OnceLock::new();
    static COLON_RE: OnceLock<Regex> = OnceLock::new();
    static CONN_RE: OnceLock<Regex> = OnceLock::new();
    static COLLOQ_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_STRIP_RE: OnceLock<Regex> = OnceLock::new();
    static Q_HEADING_RE: OnceLock<Regex> = OnceLock::new();

    let fan_an_re = FAN_AN_RE.get_or_init(|| {
        Regex::new(r"(?:不是|并非)[^。！？；]{1,25}而是|与其说[^。！？；]{1,25}不如说|看似[^。！？；]{1,20}实则|表面[上]?[^。！？；]{1,20}实际")
            .expect("valid fan_an regex")
    });
    let prompt_colon_re = PROMPT_COLON_RE.get_or_init(|| {
        Regex::new(r"(?:核心在于|关键在于|核心是|原因如下|结论如下|一句话总结|换句话说|简而言之|具体表现为|主要体现在)[：:]")
            .expect("valid prompt_colon regex")
    });
    let trans_dang_re = TRANS_DANG_RE
        .get_or_init(|| Regex::new(r"当[^。！？，；]{2,20}时").expect("valid dang regex"));
    let trans_topic_re = TRANS_TOPIC_RE.get_or_init(|| {
        Regex::new(r"(?:对于[^，。]{2,14}(?:来说|而言)|就[^，。]{2,12}而言|在[^，。]{2,12}方面)")
            .expect("valid topic shell regex")
    });
    let colon_re = COLON_RE.get_or_init(|| Regex::new(r"[\p{Han}A-Za-z）\)][：:]").expect("valid colon regex"));
    let conn_re = CONN_RE.get_or_init(|| {
        Regex::new(r"然而|因此|因而|此外|同时|相比之下|进一步|换言之|基于此|针对上述|为此|综上|一方面|另一方面|由此可见|值得注意的是|研究表明|结果表明|但是|尽管|虽然|由于|从而|进而")
            .expect("valid connector regex")
    });
    // Avoid false positives on genuine engineering phrases like "开关频率" or "承载力未达到设计要求";
    // restrict `开关` to code/ablation toggling context (`开关...惩罚/校正/分支/模块`).
    let colloq_re = COLLOQ_RE.get_or_init(|| {
        Regex::new(r"手头|去掉|放回|读法|怎样|有多远|在哪里|说白了|说穿了|先说结论|开关[^，。；]{0,6}(?:惩罚|校正|分支|模块)")
            .expect("valid colloq regex")
    });
    let num_strip_re = NUM_STRIP_RE.get_or_init(|| {
        Regex::new(r"(?:图|表|式|第)\s*[\d\.一二三四五六七八九十]+(?:\s*[-—]\s*\d+)?|\((?:19|20)\d{2}\)|\b(?:19|20)\d{2}\s*年")
            .expect("valid num strip regex")
    });
    let q_heading_re = Q_HEADING_RE.get_or_init(|| Regex::new(r"[？?]|怎样|如何|为什么").expect("valid q_heading regex"));

    let mut sents: Vec<(usize, SectionKind, String)> = Vec::new();
    let mut iso2_hits = 0usize;
    let mut iso3_hits = 0usize;
    let mut active_paras = 0usize;
    let mut hits = Vec::new();

    // Always inspect headings even if the document has zero prose sentences.
    let q_headings = headings.iter().filter(|h| q_heading_re.is_match(&h.text)).count();
    if collect_hits {
        for h in headings.iter().filter(|h| q_heading_re.is_match(&h.text)) {
            hits.push(AuditHit {
                tier: "A".into(),
                rule: "question_heading".into(),
                line: h.line,
                section: h.section,
                matched: h.text.clone(),
                snippet: h.text.clone(),
                suggestion: "中文学术论文小标题应采用名词性短语，避免问句或疑问式标题".into(),
            });
        }
    }

    for p in paragraphs {
        let ps = split_sentences_zh(&p.lexical_text);
        if !ps.is_empty() {
            active_paras += 1;
        }
        let sigs: Vec<String> = ps.iter().map(|s| sentence_sig_zh(s)).collect();
        for i in 0..sigs.len().saturating_sub(1) {
            if !sigs[i].is_empty() && sigs[i] == sigs[i + 1] {
                iso2_hits += 1;
            }
        }
        for i in 0..sigs.len().saturating_sub(2) {
            if !sigs[i].is_empty() && sigs[i] == sigs[i + 1] && sigs[i] == sigs[i + 2] {
                iso3_hits += 1;
            }
        }
        for s in ps {
            sents.push((p.line, p.section, s));
        }
    }

    if sents.is_empty() {
        let mut values = BTreeMap::new();
        values.insert("q_headings".into(), q_headings as f64);
        return (
            MetricSummary {
                units: 0,
                sentences: 0,
                paragraphs: 0,
                values,
            },
            hits,
        );
    }

    let mut total_han = 0usize;
    let mut sent_lens = Vec::with_capacity(sents.len());
    let mut total_commas = 0usize;
    let mut conn_cnt = 0usize;
    let mut fan_an_cnt = 0usize;
    let mut prompt_colon_cnt = 0usize;
    let mut dunhao_dense_cnt = 0usize;
    let mut trans_dang_cnt = 0usize;
    let mut trans_topic_cnt = 0usize;
    let mut hype_strict_cnt = 0usize;
    let mut em_dash_cnt = 0usize;
    let mut semicolon_cnt = 0usize;
    let mut colon_cnt = 0usize;
    let mut num_sents = 0usize;
    let mut max_num_run = 0usize;
    let mut cur_num_run = 0usize;
    let mut colloq_cnt = 0usize;
    let mut gpt_register_cnt = 0usize;
    let mut gemini_register_cnt = 0usize;
    let mut plain_anchor_cnt = 0usize;
    let mut han_bigrams: Vec<String> = Vec::new();

    for (line, sec, s) in &sents {
        let hc = count_han(s);
        total_han += hc;
        sent_lens.push(hc as f64);
        total_commas += s.matches('，').count();
        semicolon_cnt += s.matches('；').count();
        colon_cnt += colon_re.find_iter(s).count();
        conn_cnt += conn_re.find_iter(s).count();

        // Collect contiguous Han 2-char bigrams for MTLD lexical-diversity estimation.
        let mut run_chars: Vec<char> = Vec::new();
        for ch in s.chars() {
            if is_han(ch) {
                run_chars.push(ch);
            } else {
                if run_chars.len() >= 2 {
                    for w in run_chars.windows(2) {
                        han_bigrams.push(w.iter().collect());
                    }
                }
                run_chars.clear();
            }
        }
        if run_chars.len() >= 2 {
            for w in run_chars.windows(2) {
                han_bigrams.push(w.iter().collect());
            }
        }

        for kw in ZH_PLAIN_ANCHORS {
            plain_anchor_cnt += s.matches(kw).count();
        }
        for kw in ZH_GPT_REGISTER {
            for _ in s.match_indices(kw) {
                gpt_register_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "F".into(),
                        rule: "gpt_register_lex".into(),
                        line: *line,
                        section: *sec,
                        matched: (*kw).to_owned(),
                        snippet: truncate_snippet(s, 90),
                        suggestion: "高频公文/推演词群（因而/依据/选取/考察）；仅在密度超限时按语境换用「因此/根据/采用/分析」".into(),
                    });
                }
            }
        }
        for kw in ZH_GEMINI_REGISTER {
            for _ in s.match_indices(kw) {
                gemini_register_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "F".into(),
                        rule: "gemini_register_lex".into(),
                        line: *line,
                        section: *sec,
                        matched: (*kw).to_owned(),
                        snippet: truncate_snippet(s, 90),
                        suggestion: "高频拔高词群（涵盖/开展/依托/具备/架构）；仅在密度超限时按语境换用「包括/进行/基于/具有/结构」".into(),
                    });
                }
            }
        }

        let cleaned_num = num_strip_re.replace_all(s, "");
        if cleaned_num.bytes().any(|b| b.is_ascii_digit()) {
            num_sents += 1;
            cur_num_run += 1;
            max_num_run = max_num_run.max(cur_num_run);
        } else {
            cur_num_run = 0;
        }

        for seg in s.split(['，', '；']) {
            if seg.matches('、').count() >= 2 {
                dunhao_dense_cnt += 1;
            }
        }

        for m in fan_an_re.find_iter(s) {
            fan_an_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "B".into(),
                    rule: "fan_an_framing".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "若非必要机理对比，建议去掉「并非/不是……而是……」翻案壳直接正面陈述结论".into(),
                });
            }
        }

        for m in prompt_colon_re.find_iter(s) {
            prompt_colon_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "A".into(),
                    rule: "prompt_colon".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "删去空洞提示语直接陈述结论，或将冒号改为逗号/句号衔接".into(),
                });
            }
        }

        for m in trans_topic_re.find_iter(s) {
            trans_topic_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "B".into(),
                    rule: "topic_shell".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "若后文已以该对象为主语，可删「对于……而言/在……方面」前置话题壳".into(),
                });
            }
        }

        for m in trans_dang_re.find_iter(s) {
            trans_dang_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "X".into(),
                    rule: "dang_shi_clause_protected".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "X级保护：中文工程/力学工况描述常规句法，勿机械删除".into(),
                });
            }
        }

        for kw in ZH_HYPE_STRICT {
            for _ in s.match_indices(kw) {
                hype_strict_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "A".into(),
                        rule: "hype_strict_cliche".into(),
                        line: *line,
                        section: *sec,
                        matched: (*kw).to_owned(),
                        snippet: truncate_snippet(s, 90),
                        suggestion: "空心拔高套话，改为具体定量或机理陈述".into(),
                    });
                }
            }
        }

        for m in colloq_re.find_iter(s) {
            // Exclude standard statistical sampling phrases (`有放回`/`无放回`/`放回抽样`/`放回总体`).
            if m.as_str() == "放回"
                && (s[..m.start()].ends_with('有')
                    || s[..m.start()].ends_with('无')
                    || s[m.end()..].starts_with("抽样")
                    || s[m.end()..].starts_with("总体"))
            {
                continue;
            }
            colloq_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "A".into(),
                    rule: "colloquial_or_debug_register".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "口语或代码调试表述，替换为正式学术书面语".into(),
                });
            }
        }

        for matched in find_prose_em_dashes_zh(s) {
            em_dash_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "F".into(),
                    rule: "em_dash_fingerprint".into(),
                    line: *line,
                    section: *sec,
                    matched: matched.to_owned(),
                    snippet: truncate_snippet(s, 90),
                    suggestion: "中文土木论文破折号极少；非公式/注释必要时改为逗号或括号".into(),
                });
            }
        }
    }

    let n_sents = sents.len() as f64;
    let n_paras = active_paras.max(1) as f64;
    let k = (total_han as f64 / 1000.0).max(1e-6);
    let mean_len = mean(&sent_lens);
    let med_len = median(&sent_lens);
    let cv = if mean_len > 0.0 { stdev(&sent_lens, mean_len) / mean_len } else { 0.0 };

    let mut values = BTreeMap::new();
    values.insert("mean_sent_zh".into(), round3(mean_len));
    values.insert("median_sent_zh".into(), round3(med_len));
    values.insert("sent_len_cv".into(), round3(cv));
    values.insert("short_sent_le20_ratio".into(), round3(sent_lens.iter().filter(|&&x| x <= 20.0).count() as f64 / n_sents));
    values.insert("short_sent_le25_ratio".into(), round3(sent_lens.iter().filter(|&&x| x <= 25.0).count() as f64 / n_sents));
    values.insert("long_sent_ge45_ratio".into(), round3(sent_lens.iter().filter(|&&x| x >= 45.0).count() as f64 / n_sents));
    values.insert("commas_per_sent".into(), round3(total_commas as f64 / n_sents));
    values.insert("connector_per_1k".into(), round3(conn_cnt as f64 / k));
    values.insert("fan_an_per_1k".into(), round3(fan_an_cnt as f64 / k));
    values.insert("prompt_colon_per_1k".into(), round3(prompt_colon_cnt as f64 / k));
    values.insert("dunhao_dense_per_1k".into(), round3(dunhao_dense_cnt as f64 / k));
    values.insert("trans_dang_per_1k".into(), round3(trans_dang_cnt as f64 / k));
    values.insert("trans_topic_per_1k".into(), round3(trans_topic_cnt as f64 / k));
    values.insert("hype_strict_per_1k".into(), round3(hype_strict_cnt as f64 / k));
    values.insert("em_dash_per_1k".into(), round3(em_dash_cnt as f64 / k));
    values.insert("semicolon_per_1k".into(), round3(semicolon_cnt as f64 / k));
    values.insert("colon_per_1k".into(), round3(colon_cnt as f64 / k));
    values.insert("numeric_sent_ratio".into(), round3(num_sents as f64 / n_sents));
    values.insert("max_numeric_run".into(), max_num_run as f64);
    values.insert("iso2_per_100p".into(), round3(iso2_hits as f64 / (n_paras / 100.0)));
    values.insert("iso3_per_100p".into(), round3(iso3_hits as f64 / (n_paras / 100.0)));
    values.insert("colloq_per_1k".into(), round3(colloq_cnt as f64 / k));
    values.insert("q_headings".into(), q_headings as f64);
    values.insert("gpt_register_per_1k".into(), round3(gpt_register_cnt as f64 / k));
    values.insert("gemini_register_per_1k".into(), round3(gemini_register_cnt as f64 / k));
    values.insert("plain_anchor_per_1k".into(), round3(plain_anchor_cnt as f64 / k));
    if let Some(mtld) = mtld_tokens(&han_bigrams, 0.80) {
        values.insert("zh_mtld".into(), round3(mtld));
    }

    (
        MetricSummary {
            units: total_han,
            sentences: sents.len(),
            paragraphs: active_paras,
            values,
        },
        hits,
    )
}

/// Evaluate Chinese metrics grouped by academic section bucket (preserving section headings).
pub fn evaluate_zh_sections(doc: &CleanedDocument) -> BTreeMap<String, MetricSummary> {
    let mut by_sec: BTreeMap<SectionKind, Vec<ProseParagraph>> = BTreeMap::new();
    for p in &doc.paragraphs {
        by_sec.entry(p.section).or_default().push(p.clone());
    }
    let mut h_by_sec: BTreeMap<SectionKind, Vec<HeadingItem>> = BTreeMap::new();
    for h in &doc.headings {
        h_by_sec.entry(h.section).or_default().push(h.clone());
    }
    let mut out = BTreeMap::new();
    for (sec, paras) in by_sec {
        if paras.len() >= 2 {
            let hs = h_by_sec.get(&sec).map(Vec::as_slice).unwrap_or(&[]);
            let (summary, _) = evaluate_zh(&paras, hs, false);
            if summary.sentences >= 4 {
                out.insert(sec.as_str().to_owned(), summary);
            }
        }
    }
    out
}
