//! Clean Papper/Pandoc Markdown manuscripts into line-tracked sections and prose paragraphs.

use anyhow::{Context, Result};
use papper_core::includes::expand_markdown_includes;
use papper_core::metadata::markdown_without_yaml_header;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;

/// Canonical academic section bucket used for section-level metric aggregation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    Intro,
    Method,
    Results,
    Discussion,
    Conclusion,
    Other,
}

impl SectionKind {
    /// Return a stable lowercase label for reports and JSON keys.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Intro => "intro",
            Self::Method => "method",
            Self::Results => "results",
            Self::Discussion => "discussion",
            Self::Conclusion => "conclusion",
            Self::Other => "other",
        }
    }
}

/// One cleaned prose paragraph with its 1-based line number and section classification.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProseParagraph {
    pub line: usize,
    pub section: SectionKind,
    pub text: String,
    pub raw: String,
}

/// One parsed Markdown heading with its 1-based line number and depth.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeadingItem {
    pub line: usize,
    pub level: usize,
    pub text: String,
    pub section: SectionKind,
}

/// Cleaned manuscript structure ready for Chinese or English academic auditing.
#[derive(Clone, Debug)]
pub struct CleanedDocument {
    pub yaml_lang: Option<String>,
    pub paragraphs: Vec<ProseParagraph>,
    pub headings: Vec<HeadingItem>,
    pub included_files: Vec<std::path::PathBuf>,
}

/// Read a manuscript file, expand Papper `t="include"` directives, and extract clean prose blocks.
pub fn load_and_clean_file(path: &Path) -> Result<CleanedDocument> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read manuscript {}", path.display()))?;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let yaml_lang = extract_yaml_lang(&normalized);
    let body = markdown_without_yaml_header(&normalized);
    // Count lines stripped by YAML frontmatter so reported line numbers match the original file
    // when no includes are expanded.
    let yaml_line_offset = normalized.len().saturating_sub(body.len());
    let base_line = normalized[..yaml_line_offset]
        .bytes()
        .filter(|&b| b == b'\n')
        .count();
    let expanded = expand_markdown_includes(body, path)?;
    let mut doc = clean_markdown_body(&expanded.text, if expanded.included_files.is_empty() { base_line } else { 0 });
    doc.yaml_lang = yaml_lang;
    doc.included_files = expanded.included_files;
    Ok(doc)
}

/// Clean an in-memory Markdown string (useful for tests and calibration).
pub fn clean_markdown_str(raw: &str) -> CleanedDocument {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let yaml_lang = extract_yaml_lang(&normalized);
    let body = markdown_without_yaml_header(&normalized);
    let yaml_line_offset = normalized.len().saturating_sub(body.len());
    let base_line = normalized[..yaml_line_offset]
        .bytes()
        .filter(|&b| b == b'\n')
        .count();
    let mut doc = clean_markdown_body(body, base_line);
    doc.yaml_lang = yaml_lang;
    doc
}

/// Extract an explicit `lang` field from a leading YAML frontmatter block if present.
pub fn extract_yaml_lang(text: &str) -> Option<String> {
    let rest = text.strip_prefix("---\n")?;
    let end = rest.find("\n---")?;
    let yaml_block = &rest[..end];
    let mapping: serde_yaml::Value = serde_yaml::from_str(yaml_block).ok()?;
    mapping
        .get("lang")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Detect whether prose is predominantly Chinese (`zh`) or English (`en`) via Han vs Latin ratio.
///
/// Threshold: CJK share >= 15% of (CJK + ASCII letters) selects Chinese, because Chinese papers in
/// engineering often embed English acronyms, variables, and citations whose ASCII letter count is
/// 3-5x per concept compared to single Han characters.
pub fn detect_language_from_prose(doc: &CleanedDocument) -> (&'static str, f64) {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for p in &doc.paragraphs {
        for ch in p.text.chars() {
            if is_han(ch) {
                cjk += 1;
            } else if ch.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    let total = cjk + latin;
    if total == 0 {
        return ("en", 0.0);
    }
    let ratio = cjk as f64 / total as f64;
    if ratio >= 0.15 {
        ("zh", ratio)
    } else {
        ("en", ratio)
    }
}

/// Return true if a character is a CJK Unified Ideograph.
#[inline]
pub fn is_han(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

/// Parse cleaned Markdown body into headings and prose paragraphs while stripping non-prose syntax.
fn clean_markdown_body(body: &str, base_line_offset: usize) -> CleanedDocument {
    let mut headings = Vec::new();
    let mut paragraphs = Vec::new();
    let mut cur_sec = SectionKind::Intro;
    let mut major_heading_level: Option<usize> = None;

    let mut in_fence = false;
    let mut fence_char = '`';
    let mut in_math = false;
    let mut in_div_skip = false;
    let mut in_html_block = false;

    let mut para_lines: Vec<String> = Vec::new();
    let mut para_start_line = 0usize;

    let flush_para = |para_lines: &mut Vec<String>,
                      para_start: &mut usize,
                      sec: SectionKind,
                      out: &mut Vec<ProseParagraph>| {
        if para_lines.is_empty() {
            return;
        }
        let raw = para_lines.join(" ");
        let cleaned = strip_inline_markup(&raw);
        let non_ws = cleaned.chars().filter(|c| !c.is_whitespace()).count();
        if non_ws >= 12 {
            out.push(ProseParagraph {
                line: *para_start,
                section: sec,
                text: cleaned,
                raw,
            });
        }
        para_lines.clear();
        *para_start = 0;
    };

    for (idx, raw_line) in body.lines().enumerate() {
        let line_no = base_line_offset + idx + 1;
        let trimmed = raw_line.trim();

        // Handle fenced code blocks (``` or ~~~)
        if in_fence {
            if trimmed.starts_with(fence_char) && trimmed.chars().take_while(|&c| c == fence_char).count() >= 3 {
                in_fence = false;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            in_fence = true;
            fence_char = trimmed.chars().next().unwrap_or('`');
            continue;
        }

        // Handle display math blocks ($$ ... $$)
        if in_math {
            if trimmed.contains("$$") {
                in_math = false;
            }
            continue;
        }
        if trimmed.starts_with("$$") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            // Single-line display math has opening and closing $$ on the same line.
            if trimmed.matches("$$").count() < 2 {
                in_math = true;
            }
            continue;
        }

        // Handle Papper fenced Divs (`::: {t="toc" ...}` etc.) and HTML wrapper blocks (<div id="fig:...">)
        if in_div_skip {
            if trimmed.starts_with(":::") {
                in_div_skip = false;
            }
            continue;
        }
        if trimmed.starts_with(":::") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            if trimmed.len() > 3 {
                in_div_skip = true;
            }
            continue;
        }
        if in_html_block {
            if trimmed.starts_with("</div>") || trimmed.contains("</div>") {
                in_html_block = false;
            }
            continue;
        }
        if trimmed.starts_with("<div") && !trimmed.contains("</div>") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            in_html_block = true;
            continue;
        }

        // Blank line terminates paragraph
        if trimmed.is_empty() {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            continue;
        }

        // ATX Headings: major-level headings switch section buckets; deeper subsections inherit
        // their parent section so terms like "更新" inside `# 讨论` do not misclassify it as Method.
        if let Some((level, title)) = parse_atx_heading(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            let major = *major_heading_level.get_or_insert(level);
            if level <= major {
                let mapped = classify_heading(&title);
                if mapped != SectionKind::Other {
                    cur_sec = mapped;
                }
            }
            headings.push(HeadingItem {
                line: line_no,
                level,
                text: title,
                section: cur_sec,
            });
            continue;
        }

        // Skip non-prose structural lines: tables, captions, standalone images, lists, blockquotes,
        // horizontal rules, standalone Papper t-snippets, and HTML comments.
        if is_non_prose_line(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);
            continue;
        }

        if para_lines.is_empty() {
            para_start_line = line_no;
        }
        para_lines.push(trimmed.to_owned());
    }
    flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs);

    CleanedDocument {
        yaml_lang: None,
        paragraphs,
        headings,
        included_files: Vec::new(),
    }
}

/// Parse an ATX heading line and strip Pandoc `{#sec:... .unnumbered}` attribute blocks.
fn parse_atx_heading(trimmed: &str) -> Option<(usize, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    static ATTR_RE: OnceLock<Regex> = OnceLock::new();
    let re = ATTR_RE.get_or_init(|| Regex::new(r"\s*\{[^}]*\}\s*$").expect("valid attr regex"));
    let clean = re.replace(rest.trim(), "").trim().to_owned();
    if clean.is_empty() {
        None
    } else {
        Some((hashes, clean))
    }
}

/// Map Chinese or English heading titles to a standard academic section bucket.
pub fn classify_heading(title: &str) -> SectionKind {
    let low = title.to_lowercase();
    if low.contains("introduc")
        || low.contains("background")
        || low.contains("literature")
        || low.contains("related work")
        || title.contains("引言")
        || title.contains("绪论")
        || title.contains("综述")
        || title.contains("研究现状")
        || title.contains("研究背景")
    {
        return SectionKind::Intro;
    }
    if low.contains("conclus")
        || low.contains("summary")
        || low.contains("future work")
        || title.contains("结论")
        || title.contains("总结")
        || title.contains("展望")
    {
        return SectionKind::Conclusion;
    }
    if low.contains("discuss") || low.contains("limitation") || title.contains("讨论") || title.contains("局限") {
        return SectionKind::Discussion;
    }
    if low.contains("result")
        || low.contains("experiment")
        || low.contains("case stud")
        || low.contains("validation")
        || low.contains("verific")
        || low.contains("application")
        || low.contains("evaluat")
        || low.contains("numerical")
        || low.contains("field test")
        || title.contains("结果")
        || title.contains("试验")
        || title.contains("实验")
        || title.contains("算例")
        || title.contains("工程应用")
        || title.contains("验证")
        || title.contains("对比")
        || title.contains("检验")
    {
        return SectionKind::Results;
    }
    if low.contains("method")
        || low.contains("framework")
        || low.contains("approach")
        || low.contains("model")
        || low.contains("formulat")
        || low.contains("algorithm")
        || low.contains("proposed")
        || low.contains("theory")
        || low.contains("material")
        || title.contains("方法")
        || title.contains("模型")
        || title.contains("理论")
        || title.contains("算法")
        || title.contains("框架")
        || title.contains("原理")
        || title.contains("更新")
    {
        return SectionKind::Method;
    }
    SectionKind::Other
}

/// Identify Markdown structural lines that should not be counted as prose sentences.
fn is_non_prose_line(trimmed: &str) -> bool {
    if trimmed.starts_with('|')
        || trimmed.starts_with("![")
        || trimmed.starts_with(": ")
        || trimmed.starts_with('>')
        || trimmed.starts_with("<!--")
        || trimmed.starts_with("[]")
        || trimmed.starts_with("---")
        || trimmed.starts_with("***")
        || trimmed.starts_with("___")
    {
        return true;
    }
    // Bullet or ordered list items
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    static ORDERED_LIST: OnceLock<Regex> = OnceLock::new();
    let ol = ORDERED_LIST.get_or_init(|| Regex::new(r"^\d+[.)、]\s+").expect("valid list regex"));
    if ol.is_match(trimmed) {
        return true;
    }
    // Standalone bold pseudo-heading line (e.g. `**Data availability**`)
    if trimmed.starts_with("**") && trimmed.ends_with("**") && trimmed.chars().count() <= 40 && !trimmed[2..trimmed.len() - 2].contains("**") {
        return true;
    }
    false
}

/// Remove inline Pandoc/Papper syntax (inline math, t-snippets, links, emphasis) while keeping prose words.
pub fn strip_inline_markup(raw: &str) -> String {
    static T_SNIPPET: OnceLock<Regex> = OnceLock::new();
    static INLINE_MATH: OnceLock<Regex> = OnceLock::new();
    static MD_LINK: OnceLock<Regex> = OnceLock::new();
    static INLINE_CODE: OnceLock<Regex> = OnceLock::new();
    static EMPHASIS: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE: OnceLock<Regex> = OnceLock::new();

    // Remove Papper t-snippets: `[text]{t="..."}` or `[]{t="..."}`
    let s = T_SNIPPET
        .get_or_init(|| Regex::new(r"\[[^\]]*\]\{[^}]*\bt\s*=\s*[^}]*\}").expect("valid t-snippet regex"))
        .replace_all(raw, "");
    // Replace inline math `$...$` with a neutral placeholder token so sentence rhythm stays intact.
    let s = INLINE_MATH
        .get_or_init(|| Regex::new(r"\$[^$\n]+\$").expect("valid inline math regex"))
        .replace_all(&s, " MATH ");
    // Replace Markdown links `[label](url)` with `label`.
    let s = MD_LINK
        .get_or_init(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").expect("valid link regex"))
        .replace_all(&s, "$1");
    // Strip inline code backticks.
    let s = INLINE_CODE
        .get_or_init(|| Regex::new(r"`([^`]+)`").expect("valid code regex"))
        .replace_all(&s, "$1");
    // Strip bold/italic markers.
    let s = EMPHASIS
        .get_or_init(|| Regex::new(r"\*\*|\*|__").expect("valid emphasis regex"))
        .replace_all(&s, "");
    let s = MULTI_SPACE
        .get_or_init(|| Regex::new(r"\s{2,}").expect("valid whitespace regex"))
        .replace_all(&s, " ");
    s.trim().to_owned()
}
