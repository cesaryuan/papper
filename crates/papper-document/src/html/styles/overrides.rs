//! Translate normalized project docxStyle overrides into later CSS rules.

use super::css::*;
use super::model::*;
use super::table::*;
use super::word::*;
use super::{BODY_PARAGRAPH_SELECTOR, FIRST_PARAGRAPH_SELECTOR};
use anyhow::Result;
use serde_json::{Map, Value};

/// Share configured caption typography while keeping spacing on its outer element.
pub(super) fn caption_override_css(selector: &str, style: &StyleSpec, label: &str) -> String {
    let paragraph_selector = selector
        .split(',')
        .map(|part| format!("{} p", part.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut writer = CssWriter::default();
    let source = CssSource::configured(label);
    for (selector, mode) in [
        (selector.to_owned(), CssStyleMode::Paragraph),
        (paragraph_selector.clone(), CssStyleMode::CaptionParagraph),
    ] {
        let target = StyleTarget {
            id: String::new(),
            selector,
            mode,
        };
        writer.style(&source, &target, style);
    }
    // Pandoc may wrap a subfigure caption in p; outer spacing must not be doubled.
    let target = StyleTarget {
        id: String::new(),
        selector: paragraph_selector,
        mode: CssStyleMode::ParagraphReset,
    };
    writer.style(&source, &target, &StyleSpec::zero_paragraph_spacing());
    writer.finish()
}
/// Build nested list selectors for TOC levels 1..9 across Pandoc #TOC and .manual-toc.
fn toc_level_selector(level: u8) -> String {
    let mut chain = String::from(" > ul > li");
    for _ in 1..level {
        chain.push_str(" > ul > li");
    }
    format!("#TOC{chain}, .manual-toc{chain}, .manual-toc{chain} > p")
}

/// Map configured built-in styles to their semantic HTML selectors.
pub(super) fn override_selector(name: &str) -> Option<String> {
    let key = style_key(name);
    // The existing override map supports only these localized names. Broader
    // reference-style aliases must not silently activate previously ignored CSS.
    let key = if matches!(
        key.as_str(),
        "正文" | "正文文本" | "首段" | "题注" | "标题" | "副标题"
    ) || key
        .strip_prefix("标题")
        .is_some_and(|level| matches!(level, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
    {
        alias(&key)
    } else if let Some(level) = key
        .strip_prefix("目录")
        .filter(|level| matches!(*level, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
    {
        format!("toc{level}")
    } else {
        key
    };
    match key.as_str() {
        "normal" | "bodytext" => Some(BODY_PARAGRAPH_SELECTOR.into()),
        "firstparagraph" => Some(FIRST_PARAGRAPH_SELECTOR.into()),
        "caption" => Some("figure figcaption, table caption".into()),
        "tablecaption" => Some("table caption".into()),
        "imagecaption" => Some("figure figcaption".into()),
        "tabletext" => Some("table td, table th, table td > p, table th > p".into()),
        "table" => Some("table, table td, table th".into()),
        "title" => Some("h1.title".into()),
        "subtitle" => Some("p.subtitle".into()),
        "bibliography" => Some("#refs, #refs .csl-entry".into()),
        "figure" => Some("figure".into()),
        "paraequation" => Some(".display.math".into()),
        _ => key
            .strip_prefix("heading")
            .filter(|level| matches!(*level, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
            .map(|level| format!("h{level}"))
            .or_else(|| {
                key.strip_prefix("toc")
                    .and_then(|level| level.parse::<u8>().ok())
                    .filter(|level| (1..=9).contains(level))
                    .map(toc_level_selector)
            }),
    }
}

/// Convert normalized, shared paragraph records into higher-priority CSS rules.
pub fn normalized_override_css(
    records: &[Map<String, Value>],
    reference_xml: &str,
) -> Result<Vec<String>> {
    let styles = read_reference_styles(reference_xml)?;
    override_css(records, find_style(&styles, "Table"))
}

/// Render shared normalized style values, retaining quantized Word lengths.
pub(super) fn override_css(
    records: &[Map<String, Value>],
    table: Option<&StyleSpec>,
) -> Result<Vec<String>> {
    let mut rules = Vec::new();
    for record in records {
        let Some(name) = record.get("style_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(selector) = override_selector(name) else {
            continue;
        };
        let style = normalized_style_spec(record);
        let label = format!("docxStyle.{name} override");
        if style_key(name) == "tabletext" {
            rules.push(CssWriter::configured_style(
                "table td, table th",
                &style,
                name,
                false,
            ));
            rules.push(CssWriter::configured_style(
                "table td > p, table th > p",
                &style,
                name,
                true,
            ));
            rules.push(table_padding_css(table, &style, &label));
        } else {
            if selector.contains("caption") {
                rules.push(caption_override_css(&selector, &style, name));
            } else {
                rules.push(CssWriter::configured_style(&selector, &style, name, true));
            }
        }
    }
    Ok(rules)
}
/// Delegate metadata validation to the shared Rust configuration implementation.
pub(in crate::html) fn normalize_docx_styles(raw: &Value) -> Result<Vec<Map<String, Value>>> {
    let mapping = Map::from_iter([("docxStyle".into(), raw.clone())]);
    let settings = papper_core::metadata::PmtSettings::from_mapping(&mapping)?;
    Ok(papper_core::style_values::normalize_docx_style_settings(&settings)?.unwrap_or_default())
}

/// Convert validated override records once for semantic CSS and Word-style inheritance.
pub(super) fn normalized_style_spec(record: &Map<String, Value>) -> StyleSpec {
    let number = |name: &str| record.get(name).and_then(Value::as_f64);
    let length = |name: &str| number(name).map(|amount| amount / 12700.0);
    let family = record.get("font_family").and_then(Value::as_object);
    let color = record
        .get("font_color_rgb")
        .and_then(Value::as_array)
        .filter(|channels| channels.len() == 3)
        .map(|channels| {
            [
                channels[0].as_u64().unwrap_or(0) as u8,
                channels[1].as_u64().unwrap_or(0) as u8,
                channels[2].as_u64().unwrap_or(0) as u8,
            ]
        });
    StyleSpec {
        font_size: number("font_size_pt"),
        western_font: family
            .and_then(|item| item.get("western"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        chinese_font: family
            .and_then(|item| item.get("chinese"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        bold: record.get("bold").and_then(Value::as_bool),
        color,
        // Fixed lengths use integer EMUs. Only proportional spacing is unitless.
        line_height: record
            .get("line_spacing")
            .and_then(Value::as_f64)
            .map(|value| {
                if record
                    .get("line_spacing")
                    .is_some_and(|value| value.is_i64() || value.is_u64())
                {
                    format!("{}pt", general(value / 12700.0))
                } else {
                    general(value)
                }
            }),
        before: number("space_before_lines")
            .map(CssDimension::Lines)
            .or_else(|| number("space_before_pt").map(CssDimension::Points)),
        after: number("space_after_lines")
            .map(CssDimension::Lines)
            .or_else(|| number("space_after_pt").map(CssDimension::Points)),
        alignment: record
            .get("alignment")
            .and_then(Value::as_str)
            .map(str::to_owned),
        first_line: number("first_line_indent_chars")
            .map(|value| format!("{}em", general(value)))
            // A hanging indent is stored as a negative first-line length in EMUs too.
            .or_else(|| length("first_line_indent").map(|points| format!("{}pt", general(points)))),
        left: number("left_indent_chars")
            .map(CssDimension::Chars)
            .or_else(|| length("left_indent").map(CssDimension::Points)),
        right: number("right_indent_chars")
            .map(CssDimension::Chars)
            .or_else(|| length("right_indent").map(CssDimension::Points)),
        paragraph_borders: record
            .get("paragraph_borders")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .expect("validated paragraph border record")
            .unwrap_or_default(),
        ..StyleSpec::default()
    }
}
