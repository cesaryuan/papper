//! Apply table metadata, paragraph styles, and display-equation layout rules.

use super::formatting::{paragraph_style, style_index};
use super::xml::{Element, Node};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Identify structural equation tables using both math and their surrounding label text.
pub(crate) fn is_equation(table: &Element) -> bool {
    if !(table.contains("m:oMath") || table.contains("m:oMathPara")) {
        return false;
    }
    if table.elements().filter(|row| row.name == "w:tr").count() != 1
        || table
            .child("w:tblGrid")
            .map(|grid| {
                grid.elements()
                    .filter(|column| column.name == "w:gridCol")
                    .count()
            })
            .unwrap_or(0)
            < 3
    {
        return false;
    }
    let text = table.text();
    let filtered: String = text
        .lines()
        .filter(|line| !line.starts_with("MTLATEX:"))
        .collect();
    regex::Regex::new(r"^[\s\t\r\n()（）\[\]【】0-9ivxlcdmIVXLCDM.\-–—]*$")
        .expect("valid equation label grammar")
        .is_match(&filtered)
}

#[cfg(test)]
mod tests {
    use super::convert_table_text_styles;
    use crate::docx::xml::parse;

    /// Preserve an explicit table text style while normalizing an adjacent default table.
    #[test]
    fn convert_table_text_styles_skips_tables_with_custom_text_style() {
        let mut document = parse(
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
                <w:p><w:r><w:t>PMT_TABLE_METADATA:{"attributes":{"custom_text_style":"Body Text"}}</w:t></w:r></w:p>
                <w:tbl><w:tr><w:tc><w:p><w:pPr><w:pStyle w:val="BodyText"/></w:pPr></w:p></w:tc></w:tr></w:tbl>
                <w:tbl><w:tr><w:tc><w:p><w:pPr><w:pStyle w:val="BodyText"/></w:pPr></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#,
        )
        .unwrap();
        let styles = parse(
            br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                <w:style w:styleId="BodyText"><w:name w:val="Body Text"/></w:style>
                <w:style w:styleId="TableText"><w:name w:val="Table Text"/></w:style>
            </w:styles>"#,
        )
        .unwrap();

        convert_table_text_styles(&mut document, &styles);

        let paragraph_styles: Vec<_> = document
            .child("w:body")
            .unwrap()
            .elements()
            .filter(|element| element.name == "w:tbl")
            .map(|table| {
                table
                    .child("w:tr")
                    .and_then(|row| row.child("w:tc"))
                    .and_then(|cell| cell.child("w:p"))
                    .and_then(crate::docx::formatting::paragraph_style)
            })
            .collect();
        assert_eq!(paragraph_styles, vec![Some("BodyText"), Some("TableText")]);
    }
}

/// Replace table-level margins in the original side order.
fn margins(table: &mut Element, sides: &[(&str, i64)]) {
    let properties = table.word("w:tblPr");
    let margins = properties.word("w:tblCellMar");
    for (side, amount) in sides {
        let name = format!("w:{side}");
        margins.remove(&name);
        margins.push(Element::with_attrs(
            &name,
            &[("w:w", &amount.to_string()), ("w:type", "dxa")],
        ));
    }
}

/// Normalize default table paragraph styles, preserving explicit text styles and equation tables.
pub(crate) fn convert_table_text_styles(document: &mut Element, styles: &Element) {
    let style_id = |name: &str| {
        style_index(styles, name)
            .and_then(|index| {
                if let Node::Element(style) = &styles.children[index] {
                    style.attr("w:styleId")
                } else {
                    None
                }
            })
            .map(str::to_owned)
    };
    // Multi-paragraph grid tables use First Paragraph/Body Text even in single-paragraph cells.
    let source_styles = ["Compact", "First Paragraph", "Body Text"]
        .map(|name| style_id(name).unwrap_or_else(|| name.split_whitespace().collect()));
    let Some(table_text) = style_id("Table Text") else {
        // Custom references may omit this style; preserve source styles rather than emit a dangling ID.
        return;
    };
    let Some(body) = document.child_mut("w:body") else {
        return;
    };
    let mut pending_custom_text_style = false;
    for node in &mut body.children {
        let Node::Element(child) = node else {
            continue;
        };
        if child.name == "w:p"
            && let Some(record) = child
                .text()
                .strip_prefix("PMT_TABLE_METADATA:")
                .and_then(|record| serde_json::from_str::<Value>(record).ok())
        {
            pending_custom_text_style = record
                .get("attributes")
                .and_then(Value::as_object)
                .and_then(|attributes| {
                    attributes
                        .get("custom_text_style")
                        .or_else(|| attributes.get("custom-text-style"))
                })
                .and_then(Value::as_str)
                .is_some_and(|style| !style.trim().is_empty());
        }
        if child.name == "w:tbl" {
            // Explicit Body Text/Compact styles overlap Pandoc defaults and must not be replaced.
            let explicit_style_table = pending_custom_text_style;
            pending_custom_text_style = false;
            if !explicit_style_table && !is_equation(child) {
                for row in child.elements_mut().filter(|row| row.name == "w:tr") {
                    for cell in row.elements_mut().filter(|cell| cell.name == "w:tc") {
                        for paragraph in cell
                            .elements_mut()
                            .filter(|paragraph| paragraph.name == "w:p")
                        {
                            if paragraph_style(paragraph).is_some_and(|style| {
                                source_styles.iter().any(|source| source == style)
                            }) {
                                paragraph
                                    .word("w:pPr")
                                    .word("w:pStyle")
                                    .set("w:val", &table_text);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Consume revision markers recursively so math nested in layout cells is also colored.
pub(crate) fn equation_metadata(document: &mut Element) {
    let mut pending = None;
    consume_equation_markers(document, &mut pending);
}

/// Pair each hidden marker with the following paragraph and then remove it.
fn consume_equation_markers(element: &mut Element, pending: &mut Option<Value>) {
    let mut index = 0;
    while index < element.children.len() {
        let mut remove = false;
        if let Node::Element(child) = &mut element.children[index] {
            if child.name == "w:p" {
                let text = child.text();
                if let Some(record) = text.strip_prefix("PMT_EQUATION_METADATA:") {
                    *pending = serde_json::from_str(record).ok();
                    remove = true;
                } else if let Some(record) = pending.take()
                    && record.get("revision").is_some_and(|value| {
                        value.as_bool() == Some(true) || value.as_str() == Some("true")
                    })
                    && (child.contains("m:oMath") || child.contains("m:oMathPara"))
                {
                    child.visit_mut(&mut |run| {
                        if run.name == "m:r" {
                            // Word color belongs to the math run's sibling
                            // w:rPr, not inside m:rPr where Word can ignore it.
                            super::formatting::set_color(run.word("w:rPr"), "FF0000");
                        }
                    });
                }
            }
            if !remove {
                consume_equation_markers(child, pending);
            }
        }
        if remove {
            element.children.remove(index);
        } else {
            index += 1;
        }
    }
}

/// Apply Word's layout mode and preferred width without replacing authored cell widths.
fn autofit(table: &mut Element, mode: &str) -> Result<()> {
    let (layout, width) = match mode.trim().to_lowercase().as_str() {
        "window" => ("autofit", Some(("pct", "5000"))),
        "content" => ("autofit", Some(("auto", "0"))),
        "fixed" => ("fixed", None),
        _ => anyhow::bail!(
            "Unsupported table autofit mode: {mode}; expected fixed, content, or window"
        ),
    };
    let properties = table.word("w:tblPr");
    properties.word("w:tblLayout").set("w:type", layout);
    if let Some((kind, amount)) = width {
        let width = properties.word("w:tblW");
        width.set("w:type", kind);
        width.set("w:w", amount);
    }
    Ok(())
}

const EQUATION_TERMS_RIGHT_MARGIN_DXA: i64 = 100;
const EQUATION_TERMS_LABEL_BUFFER_DXA: i64 = 80;
const EQUATION_TERMS_SYMBOL_BUFFER_DXA: i64 = 120;

/// Resolve the active text width (in twips) for a section, falling back to A4 margins.
fn sect_text_width_dxa(sect_pr: &Element) -> Option<i64> {
    let size = sect_pr.child("w:pgSz");
    let margins = sect_pr.child("w:pgMar");
    let page_w = size
        .and_then(|value| value.attr("w:w"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(11906);
    let left = margins
        .and_then(|value| value.attr("w:left"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1440);
    let right = margins
        .and_then(|value| value.attr("w:right"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1440);
    let width = page_w - left - right;
    (width > 0).then_some(width)
}

/// Find the effective body text width (in twips) for a document.
fn document_text_width_dxa(document: &Element) -> i64 {
    if let Some(body) = document.child("w:body")
        && let Some(sect_pr) = body.child("w:sectPr")
        && let Some(width) = sect_text_width_dxa(sect_pr)
    {
        return width;
    }
    let mut found = None;
    document.visit(&mut |element| {
        if element.name == "w:sectPr" && found.is_none() {
            found = sect_text_width_dxa(element);
        }
    });
    found.unwrap_or(9026)
}

/// Resolve the `式中` paragraph style font size in points by walking `basedOn` and `docDefaults`.
fn equation_terms_font_pt(styles: &Element) -> f64 {
    let mut by_id: BTreeMap<&str, &Element> = BTreeMap::new();
    let mut terms_id: Option<&str> = None;
    for style in styles.elements().filter(|el| el.name == "w:style") {
        if let Some(id) = style.attr("w:styleId") {
            by_id.insert(id, style);
            if style
                .child("w:name")
                .and_then(|name| name.attr("w:val"))
                .is_some_and(|name| name == "式中")
            {
                terms_id = Some(id);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut current = terms_id;
    while let Some(id) = current {
        if !seen.insert(id) {
            break;
        }
        let Some(style) = by_id.get(id) else {
            break;
        };
        if let Some(half_pts) = style
            .child("w:rPr")
            .and_then(|rpr| rpr.child("w:sz"))
            .and_then(|sz| sz.attr("w:val"))
            .and_then(|val| val.parse::<f64>().ok())
            .filter(|&val| val > 0.0)
        {
            return half_pts / 2.0;
        }
        current = style
            .child("w:basedOn")
            .and_then(|base| base.attr("w:val"));
    }
    if let Some(half_pts) = styles
        .child("w:docDefaults")
        .and_then(|defaults| defaults.child("w:rPrDefault"))
        .and_then(|defaults| defaults.child("w:rPr"))
        .and_then(|rpr| rpr.child("w:sz"))
        .and_then(|sz| sz.attr("w:val"))
        .and_then(|val| val.parse::<f64>().ok())
        .filter(|&val| val > 0.0)
    {
        return half_pts / 2.0;
    }
    12.0
}

/// Parse a CSS length such as `width:42.5pt` from a VML shape's `style` attribute into points.
fn vml_shape_width_pt(style: &str) -> Option<f64> {
    for decl in style.split(';') {
        let Some((key, raw_val)) = decl.split_once(':') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("width") {
            continue;
        }
        let val = raw_val.trim();
        let split = val
            .find(|ch: char| !(ch.is_ascii_digit() || ch == '.' || ch == '-'))
            .unwrap_or(val.len());
        let number: f64 = val[..split].parse().ok()?;
        let factor = match val[split..].trim().to_ascii_lowercase().as_str() {
            "pt" | "" => 1.0,
            "in" => 72.0,
            "cm" => 72.0 / 2.54,
            "mm" => 72.0 / 25.4,
            "px" => 0.75,
            _ => return None,
        };
        if number > 0.0 {
            return Some(number * factor);
        }
    }
    None
}

/// Estimate the rendered width of plain or math text characters at a given font size in points.
fn text_width_pt(text: &str, font_pt: f64, math: bool) -> f64 {
    let mut width = 0.0;
    for ch in text.chars() {
        let factor = if ch.is_whitespace() {
            if math { 0.25 } else { 0.30 }
        } else if ('\u{2e80}'..='\u{9fff}').contains(&ch)
            || ('\u{f900}'..='\u{faff}').contains(&ch)
            || ('\u{ff00}'..='\u{ffef}').contains(&ch)
            || ('\u{3000}'..='\u{303f}').contains(&ch)
        {
            1.0
        } else if matches!(
            ch,
            '+' | '-' | '=' | '<' | '>' | '×' | '·' | '⋅' | '∈' | '≤' | '≥' | '≠' | '≈' | '∼' | '±'
        ) {
            0.85
        } else if matches!(ch, '.' | ',' | ':' | ';' | '\'' | '!' | '|' | '(' | ')' | '[' | ']') {
            0.35
        } else if ch.is_ascii_uppercase() || ('\u{0391}'..='\u{03a9}').contains(&ch) {
            if math { 0.74 } else { 0.70 }
        } else if math {
            0.60
        } else {
            0.55
        };
        width += factor * font_pt;
    }
    width
}

/// Recursively estimate the rendered width of an OMML expression in points.
fn measure_omml_pt(element: &Element, font_pt: f64) -> f64 {
    match element.name.as_str() {
        "m:r" => {
            let sz = element
                .child("w:rPr")
                .and_then(|rpr| rpr.child("w:sz"))
                .and_then(|sz| sz.attr("w:val"))
                .and_then(|v| v.parse::<f64>().ok())
                .map(|hp| hp / 2.0)
                .unwrap_or(font_pt);
            element
                .elements()
                .filter(|child| child.name == "m:t")
                .map(|t| text_width_pt(&t.direct_text(), sz, true))
                .sum()
        }
        "m:sSub" | "m:sSup" => {
            let base = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            let script = element
                .child("m:sub")
                .or_else(|| element.child("m:sup"))
                .map(|s| measure_omml_pt(s, font_pt * 0.72))
                .unwrap_or(0.0);
            base + script
        }
        "m:sSubSup" | "m:sPre" => {
            let base = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            let sub = element
                .child("m:sub")
                .map(|s| measure_omml_pt(s, font_pt * 0.72))
                .unwrap_or(0.0);
            let sup = element
                .child("m:sup")
                .map(|s| measure_omml_pt(s, font_pt * 0.72))
                .unwrap_or(0.0);
            base + sub.max(sup)
        }
        "m:f" => {
            let num = element
                .child("m:num")
                .map(|n| measure_omml_pt(n, font_pt * 0.9))
                .unwrap_or(0.0);
            let den = element
                .child("m:den")
                .map(|d| measure_omml_pt(d, font_pt * 0.9))
                .unwrap_or(0.0);
            num.max(den) + 0.30 * font_pt
        }
        "m:d" => {
            let items: Vec<_> = element.elements().filter(|child| child.name == "m:e").collect();
            let inner: f64 = items.iter().map(|e| measure_omml_pt(e, font_pt)).sum();
            let separators = (items.len() + 1) as f64 * 0.42 * font_pt;
            inner + separators
        }
        "m:rad" => {
            let deg = element
                .child("m:deg")
                .map(|d| measure_omml_pt(d, font_pt * 0.55))
                .unwrap_or(0.0);
            let base = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            deg + 0.75 * font_pt + base
        }
        "m:nary" => {
            let sub = element
                .child("m:sub")
                .map(|s| measure_omml_pt(s, font_pt * 0.72))
                .unwrap_or(0.0);
            let sup = element
                .child("m:sup")
                .map(|s| measure_omml_pt(s, font_pt * 0.72))
                .unwrap_or(0.0);
            let body = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            1.15 * font_pt + sub.max(sup) + body
        }
        "m:func" => {
            let name = element
                .child("m:fName")
                .map(|n| measure_omml_pt(n, font_pt))
                .unwrap_or(0.0);
            let body = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            name + 0.20 * font_pt + body
        }
        "m:acc" | "m:bar" | "m:box" | "m:borderBox" | "m:groupChr" => element
            .child("m:e")
            .map(|e| measure_omml_pt(e, font_pt))
            .unwrap_or(0.0)
            .max(0.65 * font_pt),
        "m:limLow" | "m:limUpp" => {
            let base = element
                .child("m:e")
                .map(|e| measure_omml_pt(e, font_pt))
                .unwrap_or(0.0);
            let lim = element
                .child("m:lim")
                .map(|l| measure_omml_pt(l, font_pt * 0.75))
                .unwrap_or(0.0);
            base.max(lim)
        }
        "m:m" => {
            let mut col_widths: Vec<f64> = Vec::new();
            for row in element.elements().filter(|child| child.name == "m:mr") {
                for (index, cell) in row
                    .elements()
                    .filter(|child| child.name == "m:e")
                    .enumerate()
                {
                    let w = measure_omml_pt(cell, font_pt);
                    if index < col_widths.len() {
                        col_widths[index] = col_widths[index].max(w);
                    } else {
                        col_widths.push(w);
                    }
                }
            }
            let gaps = col_widths.len().saturating_sub(1) as f64 * 0.8 * font_pt;
            col_widths.into_iter().sum::<f64>() + gaps
        }
        name if name.ends_with("Pr") => 0.0,
        _ => element
            .elements()
            .map(|child| measure_omml_pt(child, font_pt))
            .sum(),
    }
}

/// Measure one inline element inside a symbol cell in points, preferring exact WMF/Drawing sizes.
fn measure_inline_pt(element: &Element, font_pt: f64) -> f64 {
    match element.name.as_str() {
        "w:pPr" | "w:rPr" | "w:bookmarkStart" | "w:bookmarkEnd" | "w:fldChar" | "w:instrText" => {
            0.0
        }
        "w:r" => {
            let mut exact = None;
            element.visit(&mut |child| {
                if exact.is_some() {
                    return;
                }
                if child.name == "v:shape"
                    && let Some(style) = child.attr("style")
                {
                    exact = vml_shape_width_pt(style);
                } else if child.name == "wp:extent"
                    && let Some(cx) = child
                        .attr("cx")
                        .and_then(|val| val.parse::<f64>().ok())
                        .filter(|&val| val > 0.0)
                {
                    exact = Some(cx / 12700.0);
                }
            });
            if let Some(width) = exact {
                return width;
            }
            let sz = element
                .child("w:rPr")
                .and_then(|rpr| rpr.child("w:sz"))
                .and_then(|sz| sz.attr("w:val"))
                .and_then(|v| v.parse::<f64>().ok())
                .map(|hp| hp / 2.0)
                .unwrap_or(font_pt);
            element
                .elements()
                .filter(|child| child.name == "w:t")
                .map(|t| text_width_pt(&t.direct_text(), sz, false))
                .sum()
        }
        "m:oMath" | "m:oMathPara" => measure_omml_pt(element, font_pt),
        _ => element
            .elements()
            .map(|child| measure_inline_pt(child, font_pt))
            .sum(),
    }
}

/// Measure the widest paragraph inside a table cell in points.
fn measure_cell_width_pt(cell: &Element, font_pt: f64) -> f64 {
    cell.elements()
        .filter(|child| child.name == "w:p")
        .map(|paragraph| {
            paragraph
                .elements()
                .map(|child| measure_inline_pt(child, font_pt))
                .sum::<f64>()
        })
        .fold(0.0_f64, f64::max)
}

/// Write explicit fixed widths for an equation-terms table so Word and DOCXIDE align identically.
fn equation_terms_layout(table: &mut Element, text_width_dxa: i64, font_pt: f64) {
    // Keep "式中" and "——" at a uniform fixed width across every block in the document.
    let fixed_label_dxa = (2.0 * font_pt * 20.0).round() as i64
        + EQUATION_TERMS_RIGHT_MARGIN_DXA
        + EQUATION_TERMS_LABEL_BUFFER_DXA;
    let min_symbol_dxa = (4.0 * font_pt * 20.0).round() as i64;
    let max_symbol_dxa = ((text_width_dxa * 45) / 100).max(min_symbol_dxa);

    let max_symbol_pt = table
        .elements()
        .filter(|row| row.name == "w:tr")
        .filter_map(|row| row.elements().filter(|cell| cell.name == "w:tc").nth(1))
        .map(|cell| measure_cell_width_pt(cell, font_pt))
        .fold(0.0_f64, f64::max);
    let measured_symbol_dxa = (max_symbol_pt * 20.0).ceil() as i64
        + EQUATION_TERMS_RIGHT_MARGIN_DXA
        + EQUATION_TERMS_SYMBOL_BUFFER_DXA;
    let symbol_dxa = measured_symbol_dxa.clamp(min_symbol_dxa, max_symbol_dxa);
    let description_dxa = (text_width_dxa - fixed_label_dxa * 2 - symbol_dxa).max(1200);
    let widths = [
        fixed_label_dxa,
        symbol_dxa,
        fixed_label_dxa,
        description_dxa,
    ];
    let total_dxa: i64 = widths.iter().sum();

    let properties = table.word("w:tblPr");
    properties.word("w:tblLayout").set("w:type", "fixed");
    let width = properties.word("w:tblW");
    width.set("w:type", "dxa");
    width.set("w:w", total_dxa.to_string());

    let grid = table.word("w:tblGrid");
    grid.children.clear();
    for col_width in widths {
        grid.push(Element::with_attrs(
            "w:gridCol",
            &[("w:w", &col_width.to_string())],
        ));
    }

    for row in table.elements_mut().filter(|row| row.name == "w:tr") {
        for (index, cell) in row
            .elements_mut()
            .filter(|cell| cell.name == "w:tc")
            .enumerate()
        {
            let Some(&col_width) = widths.get(index) else {
                continue;
            };
            let properties = cell.word("w:tcPr");
            let width = properties.word("w:tcW");
            width.set("w:type", "dxa");
            width.set("w:w", col_width.to_string());
            if index == 0 || index == 2 {
                // Never break the fixed-width "式中" or "——" tokens across lines.
                properties.word("w:noWrap");
            }
            if index < 3 {
                let margin = properties.word("w:tcMar").word("w:right");
                margin.set("w:type", "dxa");
                margin.set("w:w", EQUATION_TERMS_RIGHT_MARGIN_DXA.to_string());
            }
        }
    }
}

/// Color direct cell/caption runs for a table revision without recoloring math or hyperlinks.
fn revision_runs(element: &mut Element) {
    for paragraph in element
        .elements_mut()
        .filter(|element| element.name == "w:p")
    {
        for run in paragraph.elements_mut().filter(|run| run.name == "w:r") {
            super::formatting::set_color(run.word("w:rPr"), "FF0000");
        }
    }
}

/// Parse positive one-based row or column selection indices.
fn indices(text: &str) -> Result<Vec<usize>> {
    let separator = regex::Regex::new(r"[,，;；\s]+")?;
    let mut values = Vec::new();
    for value in separator
        .split(text.trim())
        .filter(|value| !value.is_empty())
    {
        let number: usize = value.parse()?;
        anyhow::ensure!(
            number > 0,
            "Revision indices are one-based and must be positive"
        );
        values.push(number);
    }
    Ok(values)
}

/// Check whether a table has the given `w:tblStyle` value.
pub(super) fn table_style_is(table: &Element, style_name: &str) -> bool {
    table
        .child("w:tblPr")
        .and_then(|pr| pr.child("w:tblStyle"))
        .and_then(|style| style.attr("w:val"))
        == Some(style_name)
}

/// Return true when a paragraph contains no visible runs, drawings, math, links, or bookmarks.
fn is_empty_wrapper_paragraph(element: &Element) -> bool {
    element.name == "w:p"
        && element.elements().all(|child| child.name == "w:pPr")
        && element.direct_text().trim().is_empty()
}

/// Extract an inner `TableSubfigure` when Pandoc wrapped it in a single-cell `FigureTable`.
fn unwrap_figure_table(table: &mut Element) -> Option<Element> {
    if !table_style_is(table, "FigureTable") {
        return None;
    }
    let mut rows = table.elements_mut().filter(|child| child.name == "w:tr");
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let mut cells = row.elements_mut().filter(|child| child.name == "w:tc");
    let cell = cells.next()?;
    if cells.next().is_some() {
        return None;
    }
    let mut subfigure_index = None;
    for (index, node) in cell.children.iter().enumerate() {
        let Node::Element(child) = node else {
            continue;
        };
        if child.name == "w:tcPr" || is_empty_wrapper_paragraph(child) {
            continue;
        }
        if child.name == "w:tbl"
            && table_style_is(child, "TableSubfigure")
            && subfigure_index.is_none()
        {
            subfigure_index = Some(index);
        } else {
            return None;
        }
    }
    let index = subfigure_index?;
    match cell.children.remove(index) {
        Node::Element(inner) => Some(inner),
        _ => None,
    }
}

/// Rescale a `TableSubfigure` grid and cell widths to the document's real text width.
/// Pandoc computes image extents from the actual page width (`envPrintWidth`) while
/// hardcoding `7920 dxa` (`5.5 in`) for table grids, which clips full-width subfigures.
fn resize_subfigure_table(table: &mut Element, text_width_dxa: i64) {
    let target_total_dxa = match table
        .child("w:tblPr")
        .and_then(|pr| pr.child("w:tblW"))
        .and_then(|w| Some((w.attr("w:type")?, w.attr("w:w")?.parse::<i64>().ok()?)))
    {
        Some(("pct", pct)) if (1..=5000).contains(&pct) => (text_width_dxa * pct + 2500) / 5000,
        _ => text_width_dxa,
    };
    let existing: Vec<i64> = table
        .child("w:tblGrid")
        .map(|grid| {
            grid.elements()
                .filter(|col| col.name == "w:gridCol")
                .map(|col| {
                    col.attr("w:w")
                        .and_then(|val| val.parse::<i64>().ok())
                        .unwrap_or(0)
                })
                .collect()
        })
        .unwrap_or_default();
    let col_count = if !existing.is_empty() {
        existing.len()
    } else {
        table
            .elements()
            .find(|child| child.name == "w:tr")
            .map(|row| row.elements().filter(|c| c.name == "w:tc").count())
            .unwrap_or(0)
    };
    if col_count == 0 {
        return;
    }
    let existing_sum: i64 = existing.iter().sum();
    let mut widths = Vec::with_capacity(col_count);
    let mut assigned = 0_i64;
    for index in 0..col_count {
        let col_width = if index + 1 == col_count {
            (target_total_dxa - assigned).max(1)
        } else if existing_sum > 0 && existing.get(index).copied().unwrap_or(0) > 0 {
            ((target_total_dxa * existing[index] + existing_sum / 2) / existing_sum).max(1)
        } else {
            (target_total_dxa / col_count as i64).max(1)
        };
        assigned += col_width;
        widths.push(col_width);
    }
    set_grid_widths(table, &widths);
}

/// Keep the Word grid and each preferred cell width consistent across merged columns.
fn set_grid_widths(table: &mut Element, widths: &[i64]) {
    let grid = table.word("w:tblGrid");
    grid.children.clear();
    for &col_width in widths {
        grid.push(Element::with_attrs(
            "w:gridCol",
            &[("w:w", &col_width.to_string())],
        ));
    }

    for row in table.elements_mut().filter(|row| row.name == "w:tr") {
        let mut column = 0usize;
        for cell in row.elements_mut().filter(|cell| cell.name == "w:tc") {
            let span = cell
                .child("w:tcPr")
                .and_then(|pr| pr.child("w:gridSpan"))
                .and_then(|s| s.attr("w:val"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1);
            let end = (column + span).min(widths.len());
            if column < end {
                let cell_width: i64 = widths[column..end].iter().sum();
                let tc_w = cell.word("w:tcPr").word("w:tcW");
                tc_w.set("w:type", "dxa");
                tc_w.set("w:w", cell_width.to_string());
            }
            column += span;
        }
    }
}

/// Set a Word preferred width independently of whether columns may reflow.
fn preferred_width(table: &mut Element, value: &str) -> Result<()> {
    let value = value.trim();
    let (kind, amount) = if value == "auto" {
        ("auto", 0)
    } else if let Some(percent) = value.strip_suffix('%') {
        // Word measures percentages in fiftieths of a percent.
        let percent = percent.trim().parse::<f64>()?;
        anyhow::ensure!((0.02..=100.0).contains(&percent), "expected 0.02% to 100%");
        ("pct", (percent * 50.0).round() as i64)
    } else {
        let amount = super::formatting::length_twips(&Value::String(value.into()))?;
        anyhow::ensure!(
            (1..=31680).contains(&amount),
            "expected a positive width up to 22 inches"
        );
        ("dxa", amount)
    };
    let width = table.word("w:tblPr").word("w:tblW");
    width.set("w:type", kind);
    width.set("w:w", amount);
    Ok(())
}

/// Apply physical column widths to a fixed grid, independent of Markdown source line lengths.
fn column_widths(table: &mut Element, value: &str) -> Result<()> {
    let widths = value
        .split(',')
        .map(|part| super::formatting::length_twips(&Value::String(part.trim().into())))
        .collect::<Result<Vec<_>>>()?;
    let count = table.child("w:tblGrid").map_or(0, |grid| {
        grid.elements()
            .filter(|col| col.name == "w:gridCol")
            .count()
    });
    anyhow::ensure!(
        count == widths.len() && widths.iter().all(|&w| w > 0 && w <= 31680),
        "column_widths expects {count} positive lengths of at most 22 inches"
    );
    autofit(table, "fixed")?;
    let total = table.word("w:tblPr").word("w:tblW");
    total.set("w:type", "dxa");
    total.set("w:w", widths.iter().sum::<i64>());
    set_grid_widths(table, &widths);
    Ok(())
}

/// Unwrap redundant single-cell `FigureTable` wrappers around `TableSubfigure` tables
/// and rescale subfigure grids to the actual section text width.
pub(crate) fn normalize_subfigure_tables(document: &mut Element) {
    let text_width_dxa = document_text_width_dxa(document);
    let Some(body) = document.child_mut("w:body") else {
        return;
    };
    normalize_subfigure_tables_in(body, text_width_dxa);
}

/// Recursively unwrap `FigureTable` wrappers and rescale `TableSubfigure` tables in place.
fn normalize_subfigure_tables_in(container: &mut Element, text_width_dxa: i64) {
    for node in &mut container.children {
        let Node::Element(element) = node else {
            continue;
        };
        if element.name == "w:tbl" {
            if let Some(mut inner) = unwrap_figure_table(element) {
                resize_subfigure_table(&mut inner, text_width_dxa);
                *element = inner;
                continue;
            }
            if table_style_is(element, "TableSubfigure") {
                resize_subfigure_table(element, text_width_dxa);
                continue;
            }
        }
        normalize_subfigure_tables_in(element, text_width_dxa);
    }
}

/// Apply explicit table attributes, including markers inside nested layout tables.
/// Returns the 0-based pre-order indices of `equation_terms` tables for optional post-MathType sizing.
pub(crate) fn table_metadata(document: &mut Element, styles: &Element) -> Result<BTreeSet<usize>> {
    let text_width_dxa = document_text_width_dxa(document);
    let font_pt = equation_terms_font_pt(styles);
    let Some(body) = document.child_mut("w:body") else {
        return Ok(BTreeSet::new());
    };
    let mut table_counter = 0usize;
    let mut equation_terms_tables = BTreeSet::new();
    table_metadata_in(
        body,
        text_width_dxa,
        font_pt,
        &mut table_counter,
        &mut equation_terms_tables,
    )?;
    Ok(equation_terms_tables)
}

/// Recompute explicit widths for recorded `equation_terms` tables after MathType replaces OMML with WMF shapes.
pub(crate) fn resize_equation_terms(
    document: &mut Element,
    styles: &Element,
    target_indices: &BTreeSet<usize>,
) {
    if target_indices.is_empty() {
        return;
    }
    let text_width_dxa = document_text_width_dxa(document);
    let font_pt = equation_terms_font_pt(styles);
    let Some(body) = document.child_mut("w:body") else {
        return;
    };
    let mut table_counter = 0usize;
    resize_equation_terms_in(
        body,
        text_width_dxa,
        font_pt,
        &mut table_counter,
        target_indices,
    );
}

/// Walk containers in the same pre-order as `table_metadata_in` to resize recorded equation-terms tables.
fn resize_equation_terms_in(
    container: &mut Element,
    text_width_dxa: i64,
    font_pt: f64,
    table_counter: &mut usize,
    target_indices: &BTreeSet<usize>,
) {
    for child in container.elements_mut() {
        if child.name == "w:tbl" {
            let current = *table_counter;
            *table_counter += 1;
            if target_indices.contains(&current) {
                equation_terms_layout(child, text_width_dxa, font_pt);
            }
        }
        resize_equation_terms_in(
            child,
            text_width_dxa,
            font_pt,
            table_counter,
            target_indices,
        );
    }
}

/// Pair sibling markers with their tables before recursively processing nested containers.
fn table_metadata_in(
    body: &mut Element,
    text_width_dxa: i64,
    font_pt: f64,
    table_counter: &mut usize,
    equation_terms_tables: &mut BTreeSet<usize>,
) -> Result<()> {
    let mut pending = None;
    let mut captions = Vec::new();
    let mut pairs = Vec::new();
    let mut markers = Vec::new();
    let mut marked_children = BTreeSet::new();
    for (index, node) in body.children.iter().enumerate() {
        let Node::Element(element) = node else {
            continue;
        };
        if element.name == "w:p" {
            if let Some(record) = element.text().strip_prefix("PMT_TABLE_METADATA:") {
                markers.push(index);
                if let Ok(record) = serde_json::from_str::<Value>(record) {
                    pending = Some(record);
                    captions.clear();
                }
            } else if pending.is_some()
                && paragraph_style(element).is_some_and(|style| {
                    style.contains("Caption") || style.contains("Table") || style.contains("题注")
                })
            {
                captions.push(index);
            }
        } else if element.name == "w:tbl"
            && let Some(record) = pending.take()
        {
            pairs.push((index, std::mem::take(&mut captions), record));
        }
    }
    for (index, captions, record) in pairs {
        let Some(attributes) = record.get("attributes").and_then(Value::as_object) else {
            continue;
        };
        let mut whole_revision = false;
        let Node::Element(table) = &mut body.children[index] else {
            continue;
        };
        for (key, value) in attributes {
            let key = key.trim().to_lowercase().replace('-', "_");
            let value = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            let apply = (|| -> Result<()> {
                match key.as_str() {
                    "cell_margin" | "cell_margin_top" | "cell_margin_bottom"
                    | "cell_margin_left" | "cell_margin_right" => {
                        let amount = super::formatting::length_twips_truncated(&Value::String(
                            value.clone(),
                        ))?;
                        if key == "cell_margin" {
                            margins(
                                table,
                                &[
                                    ("top", amount),
                                    ("bottom", amount),
                                    ("left", amount),
                                    ("right", amount),
                                ],
                            );
                        } else {
                            margins(
                                table,
                                &[(key.strip_prefix("cell_margin_").unwrap(), amount)],
                            );
                        }
                    }
                    "row_height" => {
                        let amount =
                            super::formatting::length_twips(&Value::String(value.clone()))?;
                        for row in table.elements_mut().filter(|row| row.name == "w:tr") {
                            row.word("w:trPr").word("w:trHeight").set("w:val", amount);
                        }
                    }
                    "alignment" => {
                        let alignment = if matches!(value.to_lowercase().as_str(), "left" | "right")
                        {
                            value.to_lowercase()
                        } else {
                            "center".into()
                        };
                        table.word("w:tblPr").word("w:jc").set("w:val", alignment);
                    }
                    "column_widths" => column_widths(table, &value)?,
                    "revision_rows" | "revision_columns" => {
                        let all = value.trim() == "*";
                        let selected = if all { Vec::new() } else { indices(&value)? };
                        whole_revision |= all;
                        for (row_index, row) in table
                            .elements_mut()
                            .filter(|row| row.name == "w:tr")
                            .enumerate()
                        {
                            let mut column = 1;
                            for cell in row.elements_mut().filter(|cell| cell.name == "w:tc") {
                                let span = cell
                                    .child("w:tcPr")
                                    .and_then(|properties| properties.child("w:gridSpan"))
                                    .and_then(|span| span.attr("w:val"))
                                    .and_then(|value| value.parse::<usize>().ok())
                                    .unwrap_or(1);
                                if all
                                    || key == "revision_rows" && selected.contains(&(row_index + 1))
                                    || key == "revision_columns"
                                        && selected.iter().any(|selected| {
                                            *selected >= column && *selected < column + span
                                        })
                                {
                                    revision_runs(cell);
                                }
                                column += span;
                            }
                        }
                    }
                    _ => {}
                }
                Ok(())
            })();
            if let Err(error) = apply {
                eprintln!("[DOCX] Failed to apply table setting {key}={value}: {error}");
            }
        }
        // With no explicit total, column_widths retains its original fixed-grid contract.
        // With a total, the grid supplies initial widths and AutoFit is independent.
        let width = attributes.get("width").and_then(Value::as_str);
        if (width.is_some() || !attributes.contains_key("column_widths"))
            && let Some(mode) = attributes.get("autofit").and_then(Value::as_str)
            && let Err(error) = autofit(table, mode)
        {
            eprintln!("[DOCX] Failed to apply table setting autofit={mode}: {error}");
        }
        if let Some(value) = width
            && let Err(error) = preferred_width(table, value)
        {
            eprintln!("[DOCX] Failed to apply table setting width={value}: {error}");
        }
        if attributes.get("equation_terms").and_then(Value::as_str) == Some("true") {
            equation_terms_layout(table, text_width_dxa, font_pt);
            marked_children.insert(index);
        }
        if whole_revision {
            // A bilingual table has two caption paragraphs sharing the same revision.
            for caption in captions {
                if let Node::Element(paragraph) = &mut body.children[caption] {
                    for run in paragraph.elements_mut().filter(|run| run.name == "w:r") {
                        super::formatting::set_color(run.word("w:rPr"), "FF0000");
                    }
                }
            }
        }
    }
    for index in markers.into_iter().rev() {
        body.children.remove(index);
        // Shift recorded table child indices after removing earlier marker paragraphs.
        marked_children = marked_children
            .into_iter()
            .map(|child| if child > index { child - 1 } else { child })
            .collect();
    }
    for (child_index, child) in body.children.iter_mut().enumerate() {
        let Node::Element(element) = child else {
            continue;
        };
        if element.name == "w:tbl" {
            let current = *table_counter;
            *table_counter += 1;
            if marked_children.contains(&child_index) {
                equation_terms_tables.insert(current);
            }
        }
        table_metadata_in(
            element,
            text_width_dxa,
            font_pt,
            table_counter,
            equation_terms_tables,
        )?;
    }
    Ok(())
}

/// Hide table and cell borders with complete explicit Word border attributes.
fn hidden_borders(properties: &mut Element, tag: &str, sides: &[&str]) {
    // Append-only insertion can place borders after layout/margins, violating
    // the property order expected by Word when it reads equation tables.
    let borders = properties.word(tag);
    for side in sides {
        let border = borders.ensure(&format!("w:{side}"));
        border.set("w:val", "nil");
        border.set("w:sz", "0");
        border.set("w:space", "0");
        border.set("w:color", "auto");
    }
}

/// Format structural equation grids while preserving the equation's visible contents.
pub(crate) fn format_equations(document: &mut Element) {
    let Some(body) = document.child_mut("w:body") else {
        return;
    };
    for table in body.elements_mut().filter(|table| table.name == "w:tbl") {
        if !is_equation(table) {
            continue;
        }
        format_equation(table);
    }
}

/// Apply the existing width distribution, border removal, and compact paragraph spacing.
fn format_equation(table: &mut Element) {
    let number = table
        .elements()
        .find(|row| row.name == "w:tr")
        .and_then(|row| row.elements().filter(|cell| cell.name == "w:tc").last())
        .map(Element::text)
        .unwrap_or_default();
    let number = regex::Regex::new(r"\d+")
        .expect("valid number grammar")
        .find(&number)
        .and_then(|value| value.as_str().parse::<usize>().ok());
    let edge = if number.is_some_and(|number| number < 10) {
        340
    } else {
        454
    };
    let widths: Vec<i64> = table
        .child("w:tblGrid")
        .map(|grid| {
            grid.elements()
                .filter(|column| column.name == "w:gridCol")
                .map(|column| {
                    column
                        .attr("w:w")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0)
                })
                .collect()
        })
        .unwrap_or_default();
    let count = widths.len();
    if count < 3 {
        return;
    }
    let total = widths.iter().sum::<i64>();
    let total = if total > 0 { total } else { 9360 };
    let remaining = (total - edge * 2).max((count - 2) as i64 * 1440);
    let middle_total = widths[1..count - 1]
        .iter()
        .filter(|width| **width > 0)
        .sum::<i64>();
    let mut middle: Vec<i64> = if middle_total > 0 {
        widths[1..count - 1]
            .iter()
            .map(|width| {
                ((remaining as f64 * *width as f64 / middle_total as f64).round_ties_even() as i64)
                    .max(1440)
            })
            .collect()
    } else {
        vec![remaining / (count - 2) as i64; count - 2]
    };
    if middle.iter().sum::<i64>() > remaining {
        middle = vec![remaining / (count - 2) as i64; count - 2];
    }
    let used = middle.iter().sum::<i64>();
    *middle.last_mut().unwrap() += remaining - used;
    let mut new_widths = vec![edge];
    new_widths.extend(middle);
    new_widths.push(edge);
    let properties = table.word("w:tblPr");
    properties.remove("w:tblStyle");
    properties.remove("w:tblLook");
    margins(
        table,
        &[("top", 0), ("left", 0), ("bottom", 0), ("right", 0)],
    );
    hidden_borders(
        table.word("w:tblPr"),
        "w:tblBorders",
        &["top", "left", "bottom", "right", "insideH", "insideV"],
    );
    for row in table.elements_mut().filter(|row| row.name == "w:tr") {
        for cell in row.elements_mut().filter(|cell| cell.name == "w:tc") {
            hidden_borders(
                cell.word("w:tcPr"),
                "w:tcBorders",
                &["top", "left", "bottom", "right"],
            );
        }
    }
    if let Some(number) = table
        .elements_mut()
        .find(|row| row.name == "w:tr")
        .and_then(|row| row.elements_mut().filter(|cell| cell.name == "w:tc").last())
    {
        let right = number.word("w:tcPr").word("w:tcMar").ensure("w:right");
        right.set("w:w", "0");
        right.set("w:type", "dxa");
    }
    table
        .word("w:tblPr")
        .word("w:tblLayout")
        .set("w:type", "fixed");
    let grid = table.word("w:tblGrid");
    grid.children.clear();
    for width in &new_widths {
        grid.push(Element::with_attrs(
            "w:gridCol",
            &[("w:w", &width.to_string())],
        ));
    }
    for row in table.elements_mut().filter(|row| row.name == "w:tr") {
        for (index, cell) in row
            .elements_mut()
            .filter(|cell| cell.name == "w:tc")
            .enumerate()
        {
            if let Some(width) = new_widths.get(index) {
                let cell_width = cell.word("w:tcPr").word("w:tcW");
                cell_width.set("w:w", width);
                cell_width.set("w:type", "dxa");
            }
            for paragraph in cell
                .elements_mut()
                .filter(|paragraph| paragraph.name == "w:p")
            {
                let properties = paragraph.word("w:pPr");
                properties.remove("w:pStyle");
                let spacing = properties.word("w:spacing");
                spacing.set("w:before", "40");
                spacing.set("w:after", "40");
                spacing.set("w:line", "240");
                spacing.set("w:lineRule", "auto");
                if let Some(indentation) = properties.child_mut("w:ind") {
                    for attr in [
                        "w:firstLine",
                        "w:firstLineChars",
                        "w:hanging",
                        "w:hangingChars",
                    ] {
                        indentation.attrs.remove(attr);
                    }
                    if indentation.attrs.is_empty() {
                        properties.remove("w:ind");
                    }
                }
            }
        }
    }
    if let Some(number) = table
        .elements_mut()
        .find(|row| row.name == "w:tr")
        .and_then(|row| row.elements_mut().filter(|cell| cell.name == "w:tc").last())
    {
        number
            .word("w:tcPr")
            .word("w:vAlign")
            .set("w:val", "center");
        for paragraph in number
            .elements_mut()
            .filter(|paragraph| paragraph.name == "w:p")
        {
            paragraph.word("w:pPr").word("w:jc").set("w:val", "right");
        }
    }
}
