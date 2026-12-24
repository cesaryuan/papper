//! Extract structured candidates for the 6 closed-label academic semantic criteria.

use crate::clean::{CleanedDocument, SectionKind};
use crate::metrics_en::split_sentences_en;
use crate::metrics_zh::split_sentences_zh;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Candidate bundle written by `papper audit --candidates` for an LLM/agent to label independently.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateBundle {
    pub source: String,
    pub language: String,
    pub profile_id: String,
    pub instructions: String,
    pub term_drift: Vec<ParagraphCandidate>,
    pub intro_funnel: Vec<SectionCandidate>,
    pub lit_synthesis: Vec<CitationGroupCandidate>,
    pub result_mechanism: Vec<ParagraphCandidate>,
    pub process_leak: Vec<ParagraphCandidate>,
    pub para_ending: Vec<EndingCandidate>,
}

/// One paragraph-level candidate (term drift, result mechanism, or process leak).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParagraphCandidate {
    pub id: String,
    pub line: usize,
    pub section: SectionKind,
    pub text: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub confidence: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Whole-section candidate (used for Introduction funnel & contribution check).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectionCandidate {
    pub id: String,
    pub section: SectionKind,
    pub start_line: usize,
    pub paragraphs: Vec<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub confidence: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Consecutive citation-bearing sentences in Intro/Related Work for synthesis vs enumeration check.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CitationGroupCandidate {
    pub id: String,
    pub line: usize,
    pub sentences: Vec<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub confidence: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Paragraph/section ending sentence candidate for two-sided distortion (grandiosity vs self-sabotage).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EndingCandidate {
    pub id: String,
    pub line: usize,
    pub section: SectionKind,
    pub ending_sentence: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub confidence: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Extract all 6 semantic-layer candidate sets from a cleaned document.
pub fn extract_candidates(
    source: &str,
    language: &str,
    profile_id: &str,
    doc: &CleanedDocument,
) -> CandidateBundle {
    static CITE_RE: OnceLock<Regex> = OnceLock::new();
    static PROCESS_HINT_RE: OnceLock<Regex> = OnceLock::new();

    let cite_re = CITE_RE.get_or_init(|| {
        Regex::new(r"\[@[^\]]+\]|\[\d+(?:[,\-–]\s*\d+)*\]|\([A-Z][A-Za-z\s,&.\-]+?\d{4}[a-z]?\)")
            .expect("valid cite regex")
    });
    let process_hint_re = PROCESS_HINT_RE.get_or_init(|| {
        Regex::new(r"(?i)早期开发|验证名单|未达到这一条件|未进入.*测试|仅用于受控|接收壁面冲突|初态|开发组|原定测试|early development|debug|sanity check|pilot split|failed to pass|excluded from test")
            .expect("valid process hint regex")
    });

    let mut term_drift = Vec::new();
    let mut intro_paras = Vec::new();
    let mut intro_start = 0usize;
    let mut lit_synthesis = Vec::new();
    let mut result_mechanism = Vec::new();
    let mut process_leak = Vec::new();
    let mut para_ending = Vec::new();

    for (idx, p) in doc.paragraphs.iter().enumerate() {
        let sents = if language == "zh" {
            split_sentences_zh(&p.text)
        } else {
            split_sentences_en(&p.text)
        };
        if sents.is_empty() {
            continue;
        }

        // 1. Term drift: every substantive paragraph (>= 2 sentences)
        if sents.len() >= 2 {
            term_drift.push(ParagraphCandidate {
                id: format!("td_{:03}", idx + 1),
                line: p.line,
                section: p.section,
                text: p.text.clone(),
                label: None,
                confidence: None,
                reason: None,
            });
        }

        // 2. Intro funnel collection
        if p.section == SectionKind::Intro {
            if intro_start == 0 {
                intro_start = p.line;
            }
            intro_paras.push(p.text.clone());

            // 3. Literature synthesis: paragraphs with >= 2 citation-bearing sentences
            let cited: Vec<String> = sents
                .iter()
                .filter(|s| cite_re.is_match(s))
                .cloned()
                .collect();
            if cited.len() >= 2 {
                lit_synthesis.push(CitationGroupCandidate {
                    id: format!("lit_{:03}", lit_synthesis.len() + 1),
                    line: p.line,
                    sentences: cited,
                    label: None,
                    confidence: None,
                    reason: None,
                });
            }
        }

        // 4. Results mechanism jump: results/discussion paragraphs carrying quantitative digits
        if matches!(p.section, SectionKind::Results | SectionKind::Discussion)
            && p.text.bytes().any(|b| b.is_ascii_digit())
            && sents.len() >= 2
        {
            result_mechanism.push(ParagraphCandidate {
                id: format!("mech_{:03}", result_mechanism.len() + 1),
                line: p.line,
                section: p.section,
                text: p.text.clone(),
                label: None,
                confidence: None,
                reason: None,
            });
        }

        // 5. Internal engineering / QA process log leakage
        if matches!(p.section, SectionKind::Method | SectionKind::Results | SectionKind::Discussion)
            && process_hint_re.is_match(&p.text)
        {
            process_leak.push(ParagraphCandidate {
                id: format!("leak_{:03}", process_leak.len() + 1),
                line: p.line,
                section: p.section,
                text: p.text.clone(),
                label: None,
                confidence: None,
                reason: None,
            });
        }

        // 6. Paragraph ending distortion (empty elevation vs excessive defensive self-sabotage)
        if let Some(last) = sents.last() {
            para_ending.push(EndingCandidate {
                id: format!("end_{:03}", para_ending.len() + 1),
                line: p.line,
                section: p.section,
                ending_sentence: last.clone(),
                label: None,
                confidence: None,
                reason: None,
            });
        }
    }

    let intro_funnel = if intro_paras.is_empty() {
        Vec::new()
    } else {
        vec![SectionCandidate {
            id: "intro_001".into(),
            section: SectionKind::Intro,
            start_line: intro_start,
            paragraphs: intro_paras,
            label: None,
            confidence: None,
            reason: None,
        }]
    };

    CandidateBundle {
        source: source.to_owned(),
        language: language.to_owned(),
        profile_id: profile_id.to_owned(),
        instructions: "Judge each item independently using the closed label sets documented in `papper guide audit semantic-layer`. Do not invent custom labels; fill `label`, `confidence` (high/medium/low), and a brief `reason`.".into(),
        term_drift,
        intro_funnel,
        lit_synthesis,
        result_mechanism,
        process_leak,
        para_ending,
    }
}
