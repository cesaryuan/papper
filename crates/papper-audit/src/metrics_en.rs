//! English academic prose metrics and line-located rule hits for `papper audit`.

use crate::clean::{CleanedDocument, HeadingItem, ProseParagraph, SectionKind};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

/// One line-located rule hit in a manuscript.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditHit {
    pub tier: String,
    pub rule: String,
    pub line: usize,
    pub section: SectionKind,
    pub matched: String,
    pub snippet: String,
    pub suggestion: String,
}

/// Numeric summary of one section or full document.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetricSummary {
    pub units: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub values: BTreeMap<String, f64>,
}

/// Strict excess-vocabulary set empirically near-zero in pre-2023 civil/mechanics journals.
const EN_STRICT_EXCESS: &[&str] = &[
    "delve", "delves", "delving", "delved", "intricate", "intricacies", "tapestry",
    "underscore", "underscores", "underscoring", "underscored", "pivotal",
    "foster", "fosters", "fostering", "realm", "realms", "meticulous", "meticulously",
    "showcase", "showcases", "showcasing", "showcased", "nuanced", "paramount",
    "multifaceted", "transformative", "commendable", "groundbreaking", "bolster",
    "bolstering", "harness", "harnessing", "streamline", "streamlining",
    "seamless", "seamlessly", "interplay", "synergy", "holistic", "notably", "crucially",
];

/// Broader AI-drifting vocabulary set (tracked as density alongside strict excess words).
const EN_BROAD_EXTRA: &[&str] = &[
    "moreover", "furthermore", "comprehensive", "leverage", "leveraging", "leveraged",
    "robust", "paradigm", "landscape", "utilize", "utilizing",
];

/// High-frequency AI preposition cluster discovered via bottom-up paired scanning.
const EN_AI_PREPS: &[&str] = &["across", "alongside", "within"];

/// Engineering-jargon AI habit rare in pre-2023 civil papers.
const EN_WORKFLOW_WORDS: &[&str] = &["workflow", "workflows"];

/// Split an English academic paragraph into sentences while protecting abbreviations/decimals
/// and retaining short declarative sentences (>= 2 words) so telegraph prose is never erased.
pub fn split_sentences_en(para: &str) -> Vec<String> {
    static ABBR_RE: OnceLock<Regex> = OnceLock::new();
    static DEC_RE: OnceLock<Regex> = OnceLock::new();
    static SPLIT_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_RE: OnceLock<Regex> = OnceLock::new();

    let abbr = ABBR_RE.get_or_init(|| {
        Regex::new(r"\b(Fig|Figs|Eq|Eqs|Tab|Sec|Ref|Refs|No|Vol|pp|al|e\.g|i\.e|vs|Dr|Prof|St)\.")
            .expect("valid abbr regex")
    });
    let dec = DEC_RE.get_or_init(|| Regex::new(r"(\d)\.(\d)").expect("valid decimal regex"));
    let splitter = SPLIT_RE.get_or_init(|| Regex::new(r#"[.!?]+["'\)\]]*\s+"#).expect("valid splitter"));
    let word_re = WORD_RE.get_or_init(|| Regex::new(r"[A-Za-z]+(?:-[A-Za-z]+)?").expect("valid word regex"));

    let protected = abbr.replace_all(para, "${1}<DOT>");
    let protected = dec.replace_all(&protected, "${1}<DEC>${2}");

    let mut out = Vec::new();
    let mut start = 0usize;
    for m in splitter.find_iter(&protected) {
        let rest = &protected[m.end()..];
        let starts_sentence = rest.chars().next().is_some_and(|c| {
            c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '(' | '[' | '"' | '\'' | '“')
        });
        if starts_sentence {
            let seg = protected[start..m.end()]
                .replace("<DOT>", ".")
                .replace("<DEC>", ".")
                .trim()
                .to_owned();
            if word_re.find_iter(&seg).count() >= 2 {
                out.push(seg);
            }
            start = m.end();
        }
    }
    let tail = protected[start..]
        .replace("<DOT>", ".")
        .replace("<DEC>", ".")
        .trim()
        .to_owned();
    if word_re.find_iter(&tail).count() >= 2 {
        out.push(tail);
    }
    out
}

/// Compute a coarse syntactic signature for an English sentence to detect mechanical template runs.
pub fn sentence_sig_en(sent: &str) -> String {
    static TOK_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_RE: OnceLock<Regex> = OnceLock::new();

    let tokens: Vec<&str> = TOK_RE
        .get_or_init(|| Regex::new(r"[A-Za-z]+|[,;:]").expect("valid token regex"))
        .find_iter(sent)
        .map(|m| m.as_str())
        .collect();
    if tokens.is_empty() {
        return String::new();
    }
    let first = tokens[0].to_ascii_lowercase();
    let slot0 = match first.as_str() {
        "the" | "this" | "these" | "in" | "for" | "to" | "however" | "moreover"
        | "furthermore" | "additionally" | "similarly" | "finally" | "although" | "while"
        | "when" | "if" | "as" | "fig" | "table" => first.as_str(),
        _ => "SUBJ",
    };
    let commas = sent.bytes().filter(|&b| b == b',').count().min(3);
    let wc = WORD_RE
        .get_or_init(|| Regex::new(r"[A-Za-z]+(?:-[A-Za-z]+)?").expect("valid word regex"))
        .find_iter(sent)
        .count();
    let lbin = if wc <= 14 { "S" } else if wc <= 26 { "M" } else { "L" };
    format!("{slot0}|c{commas}|{lbin}")
}

/// Evaluate English metrics and collect line-located hits across the given paragraphs and headings.
pub fn evaluate_en(
    paragraphs: &[ProseParagraph],
    headings: &[HeadingItem],
    collect_hits: bool,
) -> (MetricSummary, Vec<AuditHit>) {
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static PART_TAIL_RE: OnceLock<Regex> = OnceLock::new();
    static NOT_ONLY_RE: OnceLock<Regex> = OnceLock::new();
    static RATHER_THAN_RE: OnceLock<Regex> = OnceLock::new();
    static SIGNPOST_RE: OnceLock<Regex> = OnceLock::new();
    static CONN_RE: OnceLock<Regex> = OnceLock::new();
    static HEDGE_RE: OnceLock<Regex> = OnceLock::new();
    static PASSIVE_RE: OnceLock<Regex> = OnceLock::new();
    static GRAND_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_STRIP_RE: OnceLock<Regex> = OnceLock::new();
    static EM_DASH_RE: OnceLock<Regex> = OnceLock::new();
    static COLON_RE: OnceLock<Regex> = OnceLock::new();
    static SPEC_OPENER_RE: OnceLock<Regex> = OnceLock::new();
    static FIRST_PERSON_RE: OnceLock<Regex> = OnceLock::new();

    let word_re = WORD_RE.get_or_init(|| Regex::new(r"[A-Za-z]+(?:-[A-Za-z]+)?").expect("valid word regex"));
    let part_tail_re = PART_TAIL_RE.get_or_init(|| {
        Regex::new(
            r"(?i),\s+(?:(?:thereby|thus|ultimately|effectively|consequently|further|simultaneously)\s+)?(?:highlighting|underscoring|demonstrating|enabling|ensuring|allowing|facilitating|providing|indicating|suggesting|revealing|reflecting|confirming|leading|resulting|paving|fostering|enhancing|improving|achieving|yielding|capturing|making|showing)\b",
        )
        .expect("valid part_tail regex")
    });
    let not_only_re = NOT_ONLY_RE.get_or_init(|| {
        Regex::new(r"(?i)\bnot\s+(?:only|merely|just)\b.{1,80}?\bbut(?:\s+also)?\b")
            .expect("valid not_only regex")
    });
    let rather_than_re = RATHER_THAN_RE
        .get_or_init(|| Regex::new(r"(?i)\brather\s+than\b").expect("valid rather_than regex"));
    let signpost_re = SIGNPOST_RE.get_or_init(|| {
        Regex::new(r"^(?:Moreover|Furthermore|Additionally|Notably|Crucially|Importantly|In addition|Besides|Consequently|Therefore|However|Nevertheless|Meanwhile|Specifically),")
            .expect("valid signpost regex")
    });
    let conn_re = CONN_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:however|therefore|thus|consequently|hence|accordingly|whereas|although|though|nevertheless|nonetheless|moreover|furthermore|in contrast|on the other hand|compared (?:with|to)|due to|because|since|as a result|specifically|in particular)\b")
            .expect("valid connector regex")
    });
    let hedge_re = HEDGE_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:may|might|could|suggests?|indicates?|appears?|approximately|generally|typically|assuming|assumption|presumably|relatively|roughly|tend(?:s|ed)? to)\b")
            .expect("valid hedge regex")
    });
    // Match `be + [adverb] + past participle`, including short irregulars (used, made, done, shown,
    // known, given, taken, found, built, held, kept, sent, left, seen, drawn, bound) while avoiding
    // `-nt` adjectives like `different`, `important`, `significant`, `consistent`.
    let passive_re = PASSIVE_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:is|are|was|were|be|been|being)\s+(?:\w+ly\s+)?(?:[a-z]{2,}ed|[a-z]{3,}en|made|done|shown|known|given|taken|found|built|held|kept|sent|left|seen|drawn|bound|chosen|written|driven|broken|spoken|tested)\b")
            .expect("valid passive regex")
    });
    let grand_re = GRAND_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:pave[sd]?|paving)\s+the\s+way|\bopen(?:s|ed|ing)?\s+new\s+avenues|\bbridg(?:e[sd]?|ing)\s+the\s+gap|\blay(?:s|ing)?\s+(?:a|the)\s+(?:solid\s+)?foundation|\bholds?\s+great\s+promise|\bvaluable\s+insights?\b")
            .expect("valid grandiose regex")
    });
    let num_strip_re = NUM_STRIP_RE.get_or_init(|| {
        Regex::new(r"(?i)\([^)]*\b(?:19|20)\d{2}\b[^)]*\)|\b(?:Fig\.|Figure|Table|Eq\.|Section)\s*\d+(?:\.\d+)*")
            .expect("valid num strip regex")
    });
    // Match genuine prose em-dashes (`—`, word-surrounded ` – `, or `--`), avoiding numeric ranges
    // like `250 – 300` and table placeholder dashes `– –`.
    let em_dash_re = EM_DASH_RE.get_or_init(|| {
        Regex::new(r"—|[A-Za-z]\s+–\s+[A-Za-z]|[A-Za-z]\s*--\s*[A-Za-z]").expect("valid em dash regex")
    });
    let colon_re = COLON_RE.get_or_init(|| Regex::new(r"[A-Za-z\)\]]\s*:").expect("valid colon regex"));
    // Match sentence- or clause-initial `Specifically,` rather than mid-clause `specifically designed`.
    let spec_opener_re = SPEC_OPENER_RE
        .get_or_init(|| Regex::new(r"(?i)(?:^|[;,—]\s*)specifically,").expect("valid specifically opener regex"));
    let first_person_re = FIRST_PERSON_RE
        .get_or_init(|| Regex::new(r"(?i)\b(?:we|our|us|this study|this paper)\b").expect("valid first person regex"));

    let mut sents: Vec<(usize, SectionKind, String)> = Vec::new();
    let mut iso2_hits = 0usize;
    let mut iso3_hits = 0usize;
    let mut active_paras = 0usize;
    let mut hits = Vec::new();

    // Always inspect headings even if the document has zero prose sentences.
    let q_headings = headings.iter().filter(|h| h.text.contains('?')).count();
    if collect_hits {
        for h in headings.iter().filter(|h| h.text.contains('?')) {
            hits.push(AuditHit {
                tier: "A".into(),
                rule: "question_heading".into(),
                line: h.line,
                section: h.section,
                matched: h.text.clone(),
                snippet: h.text.clone(),
                suggestion: "Convert interrogative heading into a concise noun-phrase section title".into(),
            });
        }
    }

    for p in paragraphs {
        // Use `lexical_text` so citation keys like `[@workflow2021]` never contaminate lexical counts.
        let ps = split_sentences_en(&p.lexical_text);
        if !ps.is_empty() {
            active_paras += 1;
        }
        let sigs: Vec<String> = ps.iter().map(|s| sentence_sig_en(s)).collect();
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

    let mut total_words = 0usize;
    let mut sent_lens = Vec::with_capacity(sents.len());
    let mut total_commas = 0usize;
    let mut strict_excess_cnt = 0usize;
    let mut broad_excess_cnt = 0usize;
    let mut part_tail_cnt = 0usize;
    let mut not_only_cnt = 0usize;
    let mut rather_than_cnt = 0usize;
    let mut signpost_cnt = 0usize;
    let mut conn_cnt = 0usize;
    let mut hedge_cnt = 0usize;
    let mut passive_sents = 0usize;
    let mut grand_cnt = 0usize;
    let mut num_sents = 0usize;
    let mut em_dash_cnt = 0usize;
    let mut semicolon_cnt = 0usize;
    let mut colon_cnt = 0usize;
    let mut specifically_cnt = 0usize;
    let mut ai_prep_cnt = 0usize;
    let mut workflow_cnt = 0usize;
    let mut first_person_cnt = 0usize;
    let mut all_lower_words: Vec<String> = Vec::new();

    for (line, sec, s) in &sents {
        let words: Vec<&str> = word_re.find_iter(s).map(|m| m.as_str()).collect();
        let wc = words.len();
        total_words += wc;
        sent_lens.push(wc as f64);
        total_commas += s.bytes().filter(|&b| b == b',').count();
        semicolon_cnt += s.bytes().filter(|&b| b == b';').count();
        colon_cnt += colon_re.find_iter(s).count();
        conn_cnt += conn_re.find_iter(s).count();
        hedge_cnt += hedge_re.find_iter(s).count();
        first_person_cnt += first_person_re.find_iter(s).count();
        if passive_re.is_match(s) {
            passive_sents += 1;
        }
        if signpost_re.is_match(s) {
            signpost_cnt += 1;
        }
        let cleaned_num = num_strip_re.replace_all(s, "");
        if cleaned_num.bytes().any(|b| b.is_ascii_digit()) {
            num_sents += 1;
        }

        for w in &words {
            let low = w.to_ascii_lowercase();
            all_lower_words.push(low.clone());
            if EN_STRICT_EXCESS.contains(&low.as_str()) {
                strict_excess_cnt += 1;
                broad_excess_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "B".into(),
                        rule: "strict_excess_vocab".into(),
                        line: *line,
                        section: *sec,
                        matched: (*w).to_owned(),
                        snippet: truncate_snippet(s, 140),
                        suggestion: "Replace inflated vocabulary with plain engineering terminology".into(),
                    });
                }
            } else if EN_BROAD_EXTRA.contains(&low.as_str()) {
                broad_excess_cnt += 1;
            }
            if EN_AI_PREPS.contains(&low.as_str()) {
                ai_prep_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "F".into(),
                        rule: "ai_preposition_overuse".into(),
                        line: *line,
                        section: *sec,
                        matched: (*w).to_owned(),
                        snippet: truncate_snippet(s, 140),
                        suggestion: "Preposition fingerprint (across/alongside/within); trim only when density exceeds profile trigger".into(),
                    });
                }
            }
            if EN_WORKFLOW_WORDS.contains(&low.as_str()) {
                workflow_cnt += 1;
                if collect_hits {
                    hits.push(AuditHit {
                        tier: "F".into(),
                        rule: "workflow_jargon".into(),
                        line: *line,
                        section: *sec,
                        matched: (*w).to_owned(),
                        snippet: truncate_snippet(s, 140),
                        suggestion: "Engineering jargon fingerprint; prefer 'procedure', 'method', or 'algorithm' when density exceeds trigger".into(),
                    });
                }
            }
        }

        if let Some(m) = part_tail_re.find(s) {
            part_tail_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "B".into(),
                    rule: "participial_tail".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "Convert trailing participial modifier into a direct clause or remove empty wrap-up".into(),
                });
            }
        }

        for m in grand_re.find_iter(s) {
            grand_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "A".into(),
                    rule: "grandiose_cliche".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "Replace empty elevation with concrete engineering scope or quantitative finding".into(),
                });
            }
        }

        for m in not_only_re.find_iter(s) {
            not_only_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "B".into(),
                    rule: "not_only_but_framing".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "State both engineering effects directly unless an explicit contrast is essential".into(),
                });
            }
        }

        for m in rather_than_re.find_iter(s) {
            rather_than_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "F".into(),
                    rule: "rather_than_fingerprint".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "Contrastive framing fingerprint; keep only when contrasting concrete baseline alternatives".into(),
                });
            }
        }

        for m in em_dash_re.find_iter(s) {
            em_dash_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "F".into(),
                    rule: "em_dash_fingerprint".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "Em-dash fingerprint; replace decorative em-dash with comma, parentheses, or full clause".into(),
                });
            }
        }

        for m in spec_opener_re.find_iter(s) {
            specifically_cnt += 1;
            if collect_hits {
                hits.push(AuditHit {
                    tier: "F".into(),
                    rule: "specifically_fingerprint".into(),
                    line: *line,
                    section: *sec,
                    matched: m.as_str().trim().to_owned(),
                    snippet: truncate_snippet(s, 140),
                    suggestion: "Trim redundant sentence/clause-initial 'Specifically,' opener when details follow naturally".into(),
                });
            }
        }
    }

    let n_sents = sents.len() as f64;
    let n_paras = active_paras.max(1) as f64;
    let k = (total_words as f64 / 1000.0).max(1e-6);
    let mean_len = mean(&sent_lens);
    let med_len = median(&sent_lens);
    let cv = if mean_len > 0.0 { stdev(&sent_lens, mean_len) / mean_len } else { 0.0 };

    let mut values = BTreeMap::new();
    values.insert("mean_sent_words".into(), round3(mean_len));
    values.insert("median_sent_words".into(), round3(med_len));
    values.insert("sent_len_cv".into(), round3(cv));
    values.insert("short_sent_le12_ratio".into(), round3(sent_lens.iter().filter(|&&x| x <= 12.0).count() as f64 / n_sents));
    values.insert("long_sent_ge30_ratio".into(), round3(sent_lens.iter().filter(|&&x| x >= 30.0).count() as f64 / n_sents));
    values.insert("commas_per_sent".into(), round3(total_commas as f64 / n_sents));
    values.insert("strict_excess_per_1k".into(), round3(strict_excess_cnt as f64 / k));
    values.insert("broad_excess_per_1k".into(), round3(broad_excess_cnt as f64 / k));
    values.insert("part_tail_per_100s".into(), round3(part_tail_cnt as f64 / (n_sents / 100.0)));
    values.insert("not_only_per_1k".into(), round3(not_only_cnt as f64 / k));
    values.insert("rather_than_per_1k".into(), round3(rather_than_cnt as f64 / k));
    values.insert("specifically_per_1k".into(), round3(specifically_cnt as f64 / k));
    values.insert("ai_prep_per_1k".into(), round3(ai_prep_cnt as f64 / k));
    values.insert("workflow_per_1k".into(), round3(workflow_cnt as f64 / k));
    values.insert("first_person_per_1k".into(), round3(first_person_cnt as f64 / k));
    if let Some(mtld) = mtld_tokens(&all_lower_words, 0.72) {
        values.insert("en_mtld".into(), round3(mtld));
    }
    values.insert("signpost_per_100s".into(), round3(signpost_cnt as f64 / (n_sents / 100.0)));
    values.insert("connector_per_1k".into(), round3(conn_cnt as f64 / k));
    values.insert("hedge_per_1k".into(), round3(hedge_cnt as f64 / k));
    values.insert("passive_sent_ratio".into(), round3(passive_sents as f64 / n_sents));
    values.insert("grandiose_per_1k".into(), round3(grand_cnt as f64 / k));
    values.insert("numeric_sent_ratio".into(), round3(num_sents as f64 / n_sents));
    values.insert("em_dash_per_1k".into(), round3(em_dash_cnt as f64 / k));
    values.insert("semicolon_per_1k".into(), round3(semicolon_cnt as f64 / k));
    values.insert("colon_per_1k".into(), round3(colon_cnt as f64 / k));
    values.insert("iso2_per_100p".into(), round3(iso2_hits as f64 / (n_paras / 100.0)));
    values.insert("iso3_per_100p".into(), round3(iso3_hits as f64 / (n_paras / 100.0)));
    values.insert("q_headings".into(), q_headings as f64);

    (
        MetricSummary {
            units: total_words,
            sentences: sents.len(),
            paragraphs: active_paras,
            values,
        },
        hits,
    )
}

/// Evaluate English metrics grouped by academic section bucket (preserving section headings).
pub fn evaluate_en_sections(doc: &CleanedDocument) -> BTreeMap<String, MetricSummary> {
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
            let (summary, _) = evaluate_en(&paras, hs, false);
            if summary.sentences >= 4 {
                out.insert(sec.as_str().to_owned(), summary);
            }
        }
    }
    out
}

/// Compute arithmetic mean of a non-empty slice.
pub(crate) fn mean(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.iter().sum::<f64>() / vals.len() as f64
}

/// Compute median of a slice.
pub(crate) fn median(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// Compute sample standard deviation (ddof=1).
pub(crate) fn stdev(vals: &[f64], avg: f64) -> f64 {
    if vals.len() < 2 {
        return 0.0;
    }
    let var = vals.iter().map(|v| (v - avg).powi(2)).sum::<f64>() / (vals.len() - 1) as f64;
    var.sqrt()
}

/// Round floating-point metrics to 3 decimal places for stable JSON/report display.
#[inline]
pub(crate) fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Bidirectional MTLD (Measure of Textual Lexical Diversity).
///
/// Returns `None` on short (< 50 tokens) or degenerate all-unique samples (`factors < 0.25`) so
/// callers omit the metric instead of emitting bogus `0.0` or `5e7` outliers.
pub(crate) fn mtld_tokens(tokens: &[String], threshold: f64) -> Option<f64> {
    if tokens.len() < 50 {
        return None;
    }
    let run = |iter: Box<dyn Iterator<Item = &String> + '_>| -> Option<f64> {
        let mut factors = 0.0_f64;
        let mut seen = HashSet::<&str>::new();
        let mut count = 0usize;
        for tok in iter {
            count += 1;
            seen.insert(tok.as_str());
            if (seen.len() as f64 / count as f64) <= threshold {
                factors += 1.0;
                seen.clear();
                count = 0;
            }
        }
        if count > 0 {
            let ttr = seen.len() as f64 / count as f64;
            factors += (1.0 - ttr) / (1.0 - threshold).max(1e-6);
        }
        if factors < 0.25 {
            None
        } else {
            Some(tokens.len() as f64 / factors)
        }
    };
    let fwd = run(Box::new(tokens.iter()))?;
    let bwd = run(Box::new(tokens.iter().rev()))?;
    Some(0.5 * (fwd + bwd))
}

/// Truncate a UTF-8 snippet safely on character boundaries.
pub(crate) fn truncate_snippet(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
