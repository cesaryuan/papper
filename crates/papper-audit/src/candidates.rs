//! Extract structured candidates and closed label schemas for the 6 academic semantic criteria.

use crate::clean::{CleanedDocument, SectionKind};
use crate::metrics_en::split_sentences_en;
use crate::metrics_zh::split_sentences_zh;
use anyhow::{Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Candidate bundle written by `papper audit --candidates` for an LLM/agent to label independently.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateBundle {
    pub source: String,
    pub language: String,
    pub profile_id: String,
    pub instructions: String,
    /// Closed allowed labels per candidate group, embedded directly so agents never have to guess.
    #[serde(default = "default_allowed_labels")]
    pub allowed_labels: BTreeMap<String, Vec<String>>,
    #[serde(default = "default_allowed_confidences")]
    pub allowed_confidences: Vec<String>,
    pub term_drift: Vec<ParagraphCandidate>,
    pub intro_funnel: Vec<SectionCandidate>,
    pub lit_synthesis: Vec<CitationGroupCandidate>,
    pub result_mechanism: Vec<ParagraphCandidate>,
    pub process_leak: Vec<ParagraphCandidate>,
    pub para_ending: Vec<EndingCandidate>,
    /// Whole-Discussion candidate judging literature dialogue vs internal disclaimer checklist.
    #[serde(default)]
    pub discussion_dialogue: Vec<SectionCandidate>,
    /// Whole-Results/Method candidate judging claim-driven academic narrative vs experiment log dump.
    #[serde(default)]
    pub claim_vs_log_structure: Vec<SectionCandidate>,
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

/// Literature synthesis candidate retaining full paragraph context plus cited sentence list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CitationGroupCandidate {
    pub id: String,
    pub line: usize,
    /// Full paragraph context so intervening analytical sentences are preserved for review.
    #[serde(default)]
    pub paragraph_text: String,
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

/// Return the canonical closed label schema for all 6 semantic-layer categories.
pub fn default_allowed_labels() -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    map.insert(
        "term_drift".into(),
        vec![
            "consistent".into(),
            "minor_drift_1".into(),
            "severe_drift_2plus".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "intro_funnel".into(),
        vec![
            "complete_funnel".into(),
            "weak_gap_or_critique".into(),
            "missing_contributions".into(),
            "log_style_opening".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "lit_synthesis".into(),
        vec![
            "analytical_synthesis".into(),
            "mixed".into(),
            "enumerative_list".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "result_mechanism".into(),
        vec![
            "has_mechanism".into(),
            "numbers_only".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "process_leak".into(),
        vec![
            "publication_prose".into(),
            "minor_process_detail".into(),
            "dev_log_leak".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "para_ending".into(),
        vec![
            "balanced_scientific".into(),
            "empty_grandiosity".into(),
            "excessive_self_sabotage".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "discussion_dialogue".into(),
        vec![
            "literature_dialogue".into(),
            "internal_only".into(),
            "defensive_disclaimer_heavy".into(),
            "uncertain".into(),
        ],
    );
    map.insert(
        "claim_vs_log_structure".into(),
        vec![
            "claim_driven".into(),
            "mixed_claim_and_log".into(),
            "experiment_log_dump".into(),
            "uncertain".into(),
        ],
    );
    map
}

/// Return the canonical allowed confidence levels.
pub fn default_allowed_confidences() -> Vec<String> {
    vec!["high".into(), "medium".into(), "low".into()]
}

impl CandidateBundle {
    /// Validate that every populated `label` and `confidence` belongs to the closed schema.
    pub fn validate_labels(&self) -> Result<()> {
        let allowed = default_allowed_labels();
        let confs = default_allowed_confidences();

        let check = |cat: &str, id: &str, label: &Option<String>, conf: &Option<String>| -> Result<()> {
            if let Some(lbl) = label {
                let valid = allowed.get(cat).map(Vec::as_slice).unwrap_or(&[]);
                if !valid.iter().any(|v| v == lbl) {
                    bail!(
                        "Invalid semantic label `{lbl}` on candidate `{id}` ({cat}). Allowed: {}",
                        valid.join(", ")
                    );
                }
            }
            if let Some(c) = conf
                && !confs.iter().any(|v| v == c)
            {
                bail!(
                    "Invalid confidence `{c}` on candidate `{id}` ({cat}). Allowed: {}",
                    confs.join(", ")
                );
            }
            Ok(())
        };

        for c in &self.term_drift {
            check("term_drift", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.intro_funnel {
            check("intro_funnel", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.lit_synthesis {
            check("lit_synthesis", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.result_mechanism {
            check("result_mechanism", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.process_leak {
            check("process_leak", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.para_ending {
            check("para_ending", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.discussion_dialogue {
            check("discussion_dialogue", &c.id, &c.label, &c.confidence)?;
        }
        for c in &self.claim_vs_log_structure {
            check("claim_vs_log_structure", &c.id, &c.label, &c.confidence)?;
        }
        Ok(())
    }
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
    static FIG_TBL_NUM_STRIP: OnceLock<Regex> = OnceLock::new();

    let cite_re = CITE_RE.get_or_init(|| {
        Regex::new(r"\[(?:[^\[\]]*@[^\[\]]+)\]|\[\d+(?:[,\-–]\s*\d+)*\]|\([A-Z][A-Za-z\s,&.\-]+?\d{4}[a-z]?\)")
            .expect("valid cite regex")
    });
    let process_hint_re = PROCESS_HINT_RE.get_or_init(|| {
        Regex::new(r"(?i)早期开发|验证名单|未达到这一条件|未进入.*测试|仅用于受控|接收壁面冲突|开发组|原定测试|early development|debug|sanity check|pilot split|failed to pass|excluded from test")
            .expect("valid process hint regex")
    });
    let fig_tbl_strip = FIG_TBL_NUM_STRIP.get_or_init(|| {
        Regex::new(r"(?i)(?:Fig\.|Figure|Table|Eq\.|Section|图|表|式|第)\s*[\d\.]+|\b(?:19|20)\d{2}\b")
            .expect("valid fig/tbl strip regex")
    });

    let mut term_drift = Vec::new();
    let mut intro_paras = Vec::new();
    let mut intro_start = 0usize;
    let mut disc_paras = Vec::new();
    let mut disc_start = 0usize;
    let mut results_paras = Vec::new();
    let mut results_start = 0usize;
    let mut method_paras = Vec::new();
    let mut method_start = 0usize;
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

            // 3. Literature synthesis: preserve full paragraph context alongside cited sentences
            //    so intervening analytical sentences are never stripped before review.
            let cited: Vec<String> = sents
                .iter()
                .filter(|s| cite_re.is_match(s))
                .cloned()
                .collect();
            if cited.len() >= 2 {
                lit_synthesis.push(CitationGroupCandidate {
                    id: format!("lit_{:03}", lit_synthesis.len() + 1),
                    line: p.line,
                    paragraph_text: p.text.clone(),
                    sentences: cited,
                    label: None,
                    confidence: None,
                    reason: None,
                });
            }
        }

        // 4. Results mechanism jump: strip citations, years, and fig/table IDs before checking digits.
        if matches!(p.section, SectionKind::Results | SectionKind::Discussion) && sents.len() >= 2 {
            let quant_text = fig_tbl_strip.replace_all(&p.lexical_text, "");
            if quant_text.bytes().any(|b| b.is_ascii_digit()) {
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

        // 6. Paragraph ending distortion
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

        // 7 & 8. Section-level collections for Discussion dialogue and Claim-vs-Log structure
        match p.section {
            SectionKind::Discussion => {
                if disc_start == 0 {
                    disc_start = p.line;
                }
                disc_paras.push(p.text.clone());
            }
            SectionKind::Results => {
                if results_start == 0 {
                    results_start = p.line;
                }
                results_paras.push(p.text.clone());
            }
            SectionKind::Method => {
                if method_start == 0 {
                    method_start = p.line;
                }
                method_paras.push(p.text.clone());
            }
            _ => {}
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

    let discussion_dialogue = if disc_paras.is_empty() {
        Vec::new()
    } else {
        vec![SectionCandidate {
            id: "disc_001".into(),
            section: SectionKind::Discussion,
            start_line: disc_start,
            paragraphs: disc_paras,
            label: None,
            confidence: None,
            reason: None,
        }]
    };

    let mut claim_vs_log_structure = Vec::new();
    if results_paras.len() >= 3 {
        claim_vs_log_structure.push(SectionCandidate {
            id: "struct_results".into(),
            section: SectionKind::Results,
            start_line: results_start,
            paragraphs: results_paras,
            label: None,
            confidence: None,
            reason: None,
        });
    }
    if method_paras.len() >= 4 {
        claim_vs_log_structure.push(SectionCandidate {
            id: "struct_method".into(),
            section: SectionKind::Method,
            start_line: method_start,
            paragraphs: method_paras,
            label: None,
            confidence: None,
            reason: None,
        });
    }

    CandidateBundle {
        source: source.to_owned(),
        language: language.to_owned(),
        profile_id: profile_id.to_owned(),
        instructions: "Judge each item independently using ONLY the closed labels listed in `allowed_labels` and `allowed_confidences` (see `papper guide audit --full` for full definitions).".into(),
        allowed_labels: default_allowed_labels(),
        allowed_confidences: default_allowed_confidences(),
        term_drift,
        intro_funnel,
        lit_synthesis,
        result_mechanism,
        process_leak,
        para_ending,
        discussion_dialogue,
        claim_vs_log_structure,
    }
}
