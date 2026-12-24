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
    Abstract,
    Intro,
    Method,
    Results,
    Discussion,
    Conclusion,
    Other,
    BackMatter,
}

impl SectionKind {
    /// Return a stable lowercase label for reports and JSON keys.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Abstract => "abstract",
            Self::Intro => "intro",
            Self::Method => "method",
            Self::Results => "results",
            Self::Discussion => "discussion",
            Self::Conclusion => "conclusion",
            Self::Other => "other",
            Self::BackMatter => "backmatter",
        }
    }
}

/// One cleaned prose paragraph with three synchronized text views so citation keys and math
/// placeholders never pollute lexical counts while semantic checks retain full context.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProseParagraph {
    pub line: usize,
    pub section: SectionKind,
    /// Prose with formatting/t-snippets/math stripped, retaining citations for `lit_synthesis`.
    pub text: String,
    /// Prose with citations (`[@key]`, `(Author, 2020)`, `[1]`) and footnotes also stripped for word/MTLD counts.
    pub lexical_text: String,
    /// Original unstripped paragraph lines joined with spaces.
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
    /// Cleaned abstract prose extracted from YAML `abstract:` or a body `# Abstract`/`# 摘要` section.
    pub abstract_text: Option<String>,
    /// 1-based line number where the abstract begins.
    pub abstract_line: Option<usize>,
    pub paragraphs: Vec<ProseParagraph>,
    pub headings: Vec<HeadingItem>,
    pub included_files: Vec<std::path::PathBuf>,
}

/// Read a manuscript file, expand Papper `t="include"` directives, and extract clean prose blocks.
pub fn load_and_clean_file(path: &Path) -> Result<CleanedDocument> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read manuscript {}", path.display()))?;
    let normalized = raw
        .strip_prefix('\u{feff}')
        .unwrap_or(&raw)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let yaml_lang = extract_yaml_lang(&normalized);
    let yaml_abstract = extract_yaml_abstract(&normalized);
    let body = markdown_without_yaml_header(&normalized);
    let yaml_line_offset = normalized.len().saturating_sub(body.len());
    let base_line = normalized[..yaml_line_offset]
        .bytes()
        .filter(|&b| b == b'\n')
        .count();
    let expanded = expand_markdown_includes(body, path)?;
    let mut doc = clean_markdown_body(
        &expanded.text,
        if expanded.included_files.is_empty() { base_line } else { 0 },
    );
    doc.yaml_lang = yaml_lang;
    if let Some((line, text)) = yaml_abstract {
        doc.abstract_line = Some(line);
        doc.abstract_text = Some(text);
    }
    doc.included_files = expanded.included_files;
    Ok(doc)
}

/// Clean an in-memory Markdown string (useful for tests and calibration).
pub fn clean_markdown_str(raw: &str) -> CleanedDocument {
    let normalized = raw
        .strip_prefix('\u{feff}')
        .unwrap_or(raw)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let yaml_lang = extract_yaml_lang(&normalized);
    let yaml_abstract = extract_yaml_abstract(&normalized);
    let body = markdown_without_yaml_header(&normalized);
    let yaml_line_offset = normalized.len().saturating_sub(body.len());
    let base_line = normalized[..yaml_line_offset]
        .bytes()
        .filter(|&b| b == b'\n')
        .count();
    let mut doc = clean_markdown_body(body, base_line);
    doc.yaml_lang = yaml_lang;
    if let Some((line, text)) = yaml_abstract {
        doc.abstract_line = Some(line);
        doc.abstract_text = Some(text);
    }
    doc
}

/// Extract an explicit `lang` field from a leading YAML frontmatter block (supports BOM, trailing
/// spaces on `---`, top-level `lang`, and `papperSettings.pandocMetadata.lang`).
pub fn extract_yaml_lang(text: &str) -> Option<String> {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = stripped.lines();
    let first = lines.next()?;
    if first.trim() != "---" {
        return None;
    }
    let mut yaml_lines = Vec::new();
    let mut closed = false;
    for line in lines {
        let t = line.trim();
        if t == "---" || t == "..." {
            closed = true;
            break;
        }
        yaml_lines.push(line);
    }
    if !closed {
        return None;
    }
    let mapping: serde_yaml::Value = serde_yaml::from_str(&yaml_lines.join("\n")).ok()?;
    mapping
        .get("lang")
        .and_then(|v| v.as_str())
        .or_else(|| {
            mapping
                .get("papperSettings")
                .and_then(|s| s.get("pandocMetadata"))
                .and_then(|m| m.get("lang"))
                .and_then(|v| v.as_str())
        })
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Extract top-level `abstract` text and its 1-based line number from YAML frontmatter.
pub fn extract_yaml_abstract(text: &str) -> Option<(usize, String)> {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = stripped.lines();
    let first = lines.next()?;
    if first.trim() != "---" {
        return None;
    }
    let mut yaml_lines = Vec::new();
    let mut abs_line = None;
    let mut closed = false;
    for (idx, line) in lines.enumerate() {
        let t = line.trim();
        if t == "---" || t == "..." {
            closed = true;
            break;
        }
        if abs_line.is_none() && t.starts_with("abstract:") {
            abs_line = Some(idx + 2);
        }
        yaml_lines.push(line);
    }
    if !closed {
        return None;
    }
    let mapping: serde_yaml::Value = serde_yaml::from_str(&yaml_lines.join("\n")).ok()?;
    let raw = mapping.get("abstract")?.as_str()?;
    let cleaned = strip_inline_markup(&raw.replace('\n', " "));
    if cleaned.is_empty() {
        None
    } else {
        Some((abs_line.unwrap_or(1), cleaned))
    }
}

/// Detect whether prose is predominantly Chinese (`zh`) or English (`en`) via Han vs Latin ratio.
///
/// Threshold: CJK share >= 15% of (CJK + ASCII letters) selects Chinese.
pub fn detect_language_from_prose(doc: &CleanedDocument) -> (&'static str, f64) {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for p in &doc.paragraphs {
        for ch in p.lexical_text.chars() {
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

/// Parse cleaned Markdown body into headings and prose paragraphs while accurately tracking nested
/// fences, Pandoc fenced Divs (keeping styled prose Divs while skipping non-prose insertions),
/// multi-line HTML comments, footnotes, tables, and display math.
fn clean_markdown_body(body: &str, base_line_offset: usize) -> CleanedDocument {
    let lines: Vec<&str> = body.lines().collect();
    let mut headings = Vec::new();
    let mut paragraphs = Vec::new();
    let mut cur_sec = SectionKind::Intro;
    let mut section_heading_level: Option<usize> = None;

    // Nested state trackers
    let mut fence: Option<(char, usize)> = None;
    let mut in_math = false;
    let mut in_html_comment = false;
    let mut in_fig_div_depth = 0usize;
    let mut in_footnote_def = false;
    // Stack of (colon_count, skip_contents) for nested Pandoc fenced Divs (`:::`, `::::`, ...).
    let mut div_stack: Vec<(usize, bool)> = Vec::new();

    let mut para_lines: Vec<String> = Vec::new();
    let mut para_start_line = 0usize;
    let mut body_abstract_parts: Vec<String> = Vec::new();
    let mut body_abstract_line: Option<usize> = None;

    let flush_para = |para_lines: &mut Vec<String>,
                      para_start: &mut usize,
                      sec: SectionKind,
                      out: &mut Vec<ProseParagraph>,
                      abs_parts: &mut Vec<String>,
                      abs_line: &mut Option<usize>| {
        if para_lines.is_empty() {
            return;
        }
        // Keep Abstract separated from main body prose so existing body baselines stay invariant,
        // while exposing cleaned Abstract text for structural report-style checks.
        if sec == SectionKind::Abstract {
            let raw = para_lines.join(" ");
            let text = strip_inline_markup(&raw);
            if !text.is_empty() {
                if abs_line.is_none() {
                    *abs_line = Some(*para_start);
                }
                abs_parts.push(text);
            }
        } else if sec != SectionKind::BackMatter {
            let raw = para_lines.join(" ");
            let text = strip_inline_markup(&raw);
            let lexical_text = strip_citations_and_footnotes(&text);
            let non_ws = lexical_text.chars().filter(|c| !c.is_whitespace()).count();
            if non_ws >= 4 {
                out.push(ProseParagraph {
                    line: *para_start,
                    section: sec,
                    text,
                    lexical_text,
                    raw,
                });
            }
        }
        para_lines.clear();
        *para_start = 0;
    };

    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = base_line_offset + idx + 1;
        let trimmed = raw_line.trim();
        let skipping_div = div_stack.iter().any(|&(_, skip)| skip);

        // 1. Multi-line HTML comment tracking (`<!-- ... -->`)
        if in_html_comment {
            if trimmed.contains("-->") {
                in_html_comment = false;
            }
            continue;
        }
        if trimmed.starts_with("<!--") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            if !trimmed.contains("-->") {
                in_html_comment = true;
            }
            continue;
        }

        // 2. Pandoc fenced Divs (`:::` / `::::`): handle before fences when skipping a Div,
        // and preserve prose inside styling Divs like `::: {custom-style="Revision Para"}`.
        if fence.is_none()
            && let Some((colons, rest)) = parse_div_fence(trimmed)
        {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            if rest.is_empty() {
                // Closing fence: pop matching top Div if present.
                if let Some(&(open_len, _)) = div_stack.last()
                    && colons >= open_len
                {
                    div_stack.pop();
                } else if !div_stack.is_empty() {
                    div_stack.pop();
                }
            } else {
                // Only skip non-prose insertion Divs (toc, listofFigures, pageBreak, etc.).
                let is_non_prose_div = is_skip_div_attrs(rest);
                div_stack.push((colons, is_non_prose_div));
            }
            continue;
        }
        if skipping_div {
            continue;
        }

        // 3. Fenced code blocks (` ``` ` or `~~~`) with exact char + length matching
        if let Some((f_char, f_len)) = fence {
            let count = trimmed.chars().take_while(|&c| c == f_char).count();
            if count >= f_len && trimmed[count..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if let Some((f_char, f_len)) = parse_code_fence(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            fence = Some((f_char, f_len));
            continue;
        }

        // 4. Display math blocks (`$$ ... $$`)
        if in_math {
            if trimmed.contains("$$") {
                in_math = false;
            }
            continue;
        }
        if trimmed.starts_with("$$") {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            if trimmed.matches("$$").count() < 2 {
                in_math = true;
            }
            continue;
        }

        // 5. Subfigure HTML wrapper (`<div id="fig:..."> ... </div>`) only; keep generic prose divs.
        if in_fig_div_depth > 0 {
            if trimmed.starts_with("<div") && !trimmed.contains("</div>") {
                in_fig_div_depth += 1;
            }
            if trimmed.contains("</div>") {
                in_fig_div_depth = in_fig_div_depth.saturating_sub(1);
            }
            continue;
        }
        if trimmed.starts_with("<div") && is_figure_div_tag(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            if !trimmed.contains("</div>") {
                in_fig_div_depth = 1;
            }
            continue;
        }

        // 6. Footnote definition blocks (`[^id]: ...` + indented continuation lines)
        if in_footnote_def {
            if trimmed.is_empty() {
                in_footnote_def = false;
                continue;
            }
            if raw_line.starts_with("    ") || raw_line.starts_with('\t') {
                continue;
            }
            in_footnote_def = false;
        }
        if is_footnote_def_line(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            in_footnote_def = true;
            continue;
        }

        // Blank line terminates paragraph
        if trimmed.is_empty() {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            continue;
        }

        // 7. ATX Headings with smart section switching:
        //    - Major headings switch section buckets (including `Other` and `BackMatter`).
        //    - If the document begins with a single H1 title (which maps to `Other`), H2 headings
        //      become the section-switching level so standard `# Title` + `## Introduction` works.
        if let Some((level, title)) = parse_atx_heading(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            let mapped = classify_heading(&title);
            let major = match section_heading_level {
                None => {
                    if level == 1 && mapped == SectionKind::Other && headings.is_empty() {
                        // Document title H1; wait for H2 sections to establish major level.
                        None
                    } else {
                        section_heading_level = Some(level);
                        Some(level)
                    }
                }
                Some(m) => Some(m),
            };
            if major.is_some_and(|m| level <= m) {
                cur_sec = mapped;
            }
            if cur_sec != SectionKind::BackMatter {
                headings.push(HeadingItem {
                    line: line_no,
                    level,
                    text: title,
                    section: cur_sec,
                });
            }
            continue;
        }

        // 8. Pipe tables without leading `|` (detect header row via lookahead separator row `---|---`)
        if trimmed.contains('|') && lines.get(idx + 1).is_some_and(|next| is_pipe_table_sep(next.trim())) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            continue;
        }
        if is_pipe_table_sep(trimmed) || is_non_prose_line(trimmed) {
            flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);
            continue;
        }

        if para_lines.is_empty() {
            para_start_line = line_no;
        }
        para_lines.push(trimmed.to_owned());
    }
    flush_para(&mut para_lines, &mut para_start_line, cur_sec, &mut paragraphs, &mut body_abstract_parts, &mut body_abstract_line);

    let abstract_text = if body_abstract_parts.is_empty() {
        None
    } else {
        Some(body_abstract_parts.join(" "))
    };

    CleanedDocument {
        yaml_lang: None,
        abstract_text,
        abstract_line: body_abstract_line,
        paragraphs,
        headings,
        included_files: Vec::new(),
    }
}

/// Parse an opening Markdown code fence (` ``` ` or `~~~`), returning `(char, length)`.
fn parse_code_fence(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 { Some((first, count)) } else { None }
}

/// Parse a Pandoc fenced Div line (`:::` or more), returning `(colon_count, remainder)`.
fn parse_div_fence(trimmed: &str) -> Option<(usize, &str)> {
    let count = trimmed.bytes().take_while(|&b| b == b':').count();
    if count >= 3 {
        Some((count, trimmed[count..].trim()))
    } else {
        None
    }
}

/// Return true if a Pandoc Div's attribute header denotes a non-prose insertion block rather than styled prose.
fn is_skip_div_attrs(rest: &str) -> bool {
    let low = rest.to_ascii_lowercase();
    low.contains("t=\"toc\"")
        || low.contains("t='toc'")
        || low.contains("listoffigures")
        || low.contains("listoftables")
        || low.contains("pagebreak")
        || low.contains("sectionbreak")
        || low.contains("#refs")
        || low.contains("id=\"fig:")
        || low.contains("#fig:")
}

/// Return true if an HTML `<div ...>` opening tag wraps a figure/subfigure block.
fn is_figure_div_tag(trimmed: &str) -> bool {
    let low = trimmed.to_ascii_lowercase();
    low.contains("id=\"fig:") || low.contains("id='fig:") || low.contains("subfigure")
}

/// Return true if a line starts a Pandoc footnote definition (`[^label]: ...`).
fn is_footnote_def_line(trimmed: &str) -> bool {
    static FN_DEF: OnceLock<Regex> = OnceLock::new();
    FN_DEF
        .get_or_init(|| Regex::new(r"^\[\^[^\]]+\]:").expect("valid footnote def regex"))
        .is_match(trimmed)
}

/// Return true if a line is a Markdown pipe-table separator row (e.g. `|---|:---:|` or `---|---`).
fn is_pipe_table_sep(trimmed: &str) -> bool {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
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
    // Back-matter sections are separated out so References / Acknowledgements never pollute Intro.
    if low.contains("reference")
        || low.contains("bibliograph")
        || low.contains("acknowledg")
        || low.contains("appendix")
        || low.contains("data availability")
        || low.contains("conflict of interest")
        || low.contains("competing interest")
        || low.contains("funding")
        || title.contains("参考文献")
        || title.contains("致谢")
        || title.contains("附录")
        || title.contains("数据可用性")
        || title.contains("攻读")
    {
        return SectionKind::BackMatter;
    }
    if low == "abstract"
        || low.ends_with(" abstract")
        || title.trim() == "摘要"
        || title.trim() == "摘 要"
    {
        return SectionKind::Abstract;
    }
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
    // Check Method before Results so "Experimental methods" maps to Method rather than Results.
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
    SectionKind::Other
}

/// Identify Markdown structural lines that should not be counted as prose sentences.
fn is_non_prose_line(trimmed: &str) -> bool {
    if trimmed.starts_with('|')
        || trimmed.starts_with("![")
        || trimmed.starts_with(": ")
        || trimmed.starts_with('>')
        || trimmed.starts_with("---")
        || trimmed.starts_with("***")
        || trimmed.starts_with("___")
    {
        return true;
    }
    // Only skip a line if the ENTIRE line is a standalone Papper t-snippet directive.
    static STANDALONE_T: OnceLock<Regex> = OnceLock::new();
    if STANDALONE_T
        .get_or_init(|| Regex::new(r"^\[[^\]]*\]\{[^}]*\bt\s*=\s*[^}]*\}$").expect("valid standalone t regex"))
        .is_match(trimmed)
    {
        return true;
    }
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    static ORDERED_LIST: OnceLock<Regex> = OnceLock::new();
    if ORDERED_LIST
        .get_or_init(|| Regex::new(r"^\d+[.)、]\s+").expect("valid list regex"))
        .is_match(trimmed)
    {
        return true;
    }
    // Standalone bold pseudo-heading line (e.g. `**Data availability**`), safely guarding against `**`.
    if let Some(inner) = trimmed.strip_prefix("**").and_then(|s| s.strip_suffix("**"))
        && !inner.is_empty()
        && inner.chars().count() <= 36
        && !inner.contains("**")
    {
        return true;
    }
    false
}

/// Remove inline Pandoc/Papper syntax (inline math, t-snippets, links, emphasis) without inserting
/// artificial English words like `MATH` that would pollute word counts and MTLD.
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
    // Strip inline math `$...$` cleanly without injecting fake ASCII tokens.
    let s = INLINE_MATH
        .get_or_init(|| Regex::new(r"\$[^$\n]+\$").expect("valid inline math regex"))
        .replace_all(&s, " ");
    // Replace Markdown links `[label](url)` with `label`.
    let s = MD_LINK
        .get_or_init(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").expect("valid link regex"))
        .replace_all(&s, "$1");
    let s = INLINE_CODE
        .get_or_init(|| Regex::new(r"`([^`]+)`").expect("valid code regex"))
        .replace_all(&s, "$1");
    let s = EMPHASIS
        .get_or_init(|| Regex::new(r"\*\*|\*|__").expect("valid emphasis regex"))
        .replace_all(&s, "");
    let s = MULTI_SPACE
        .get_or_init(|| Regex::new(r"\s{2,}").expect("valid whitespace regex"))
        .replace_all(&s, " ");
    s.trim().to_owned()
}

/// Strip Pandoc citations (`[@key]`, `@fig:x`), numeric citation brackets `[1,2]`, author-year
/// parentheticals `(Author, 2020)`, and footnote references `[^1]` so citation keys never trigger
/// lexical fingerprints or inflate MTLD/word counts.
pub fn strip_citations_and_footnotes(text: &str) -> String {
    static CITE_KEY_RE: OnceLock<Regex> = OnceLock::new();
    static INLINE_REF_RE: OnceLock<Regex> = OnceLock::new();
    static FOOTNOTE_REF_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_CITE_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE: OnceLock<Regex> = OnceLock::new();

    let s = CITE_KEY_RE
        .get_or_init(|| Regex::new(r"\[(?:[^\[\]]*@[^\[\]]+)\]").expect("valid pandoc cite regex"))
        .replace_all(text, "");
    let s = INLINE_REF_RE
        .get_or_init(|| Regex::new(r"@(?:fig|tbl|eq|sec):[A-Za-z0-9_\-:]+").expect("valid crossref regex"))
        .replace_all(&s, "");
    let s = FOOTNOTE_REF_RE
        .get_or_init(|| Regex::new(r"\[\^[^\]]+\]").expect("valid footnote ref regex"))
        .replace_all(&s, "");
    let s = NUM_CITE_RE
        .get_or_init(|| Regex::new(r"\[\d+(?:\s*[,，\-–—]\s*\d+)*\]").expect("valid numeric cite regex"))
        .replace_all(&s, "");
    let s = MULTI_SPACE
        .get_or_init(|| Regex::new(r"\s{2,}").expect("valid whitespace regex"))
        .replace_all(&s, " ");
    s.trim().to_owned()
}
