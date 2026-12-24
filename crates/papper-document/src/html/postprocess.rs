//! Apply custom styles and table margins while retaining manuscript whitespace.

use anyhow::{Result, bail};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

use super::styles::{StyleKind, custom_style_css_text};

mod borders;
use borders::apply_paragraph_borders;

/// Ordered HTML node representation, retaining source text between elements.
#[derive(Clone)]
enum HtmlNode {
    Element {
        name: String,
        attributes: Vec<(String, String)>,
        children: Vec<HtmlNode>,
    },
    Text(String),
    Comment(String),
}

impl HtmlNode {
    /// Create an HTML element with ordered attributes and children.
    fn element(name: &str, attributes: &[(&str, &str)], children: Vec<Self>) -> Self {
        Self::Element {
            name: name.into(),
            attributes: attributes
                .iter()
                .map(|(key, value)| ((*key).into(), (*value).into()))
                .collect(),
            children,
        }
    }

    /// Return an attribute from an element without inventing a default value.
    fn attribute(&self, key: &str) -> Option<&str> {
        match self {
            Self::Element { attributes, .. } => attributes
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str()),
            _ => None,
        }
    }

    /// Match a whitespace-delimited CSS class token.
    fn has_class(&self, class: &str) -> bool {
        self.attribute("class")
            .is_some_and(|classes| classes.split_whitespace().any(|value| value == class))
    }

    /// Find the first descendant element with the supplied HTML tag name.
    fn find_mut(&mut self, tag: &str) -> Option<&mut Self> {
        if let Self::Element { name, .. } = self
            && name == tag
        {
            return Some(self);
        }
        if let Self::Element { children, .. } = self {
            for child in children {
                if let Some(found) = child.find_mut(tag) {
                    return Some(found);
                }
            }
        }
        None
    }
}

/// Recognize HTML void elements whose closing tags are omitted by libxml2.
fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Recognize raw text elements so JavaScript and CSS remain byte-for-byte text.
fn is_raw(name: &str) -> bool {
    matches!(name, "script" | "style")
}

/// Find a tag's closing angle bracket while tolerating angle brackets in quoted attributes.
fn tag_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut quote = None;
    let mut expect_value = false;
    for (offset, &byte) in bytes[start..].iter().enumerate() {
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
        } else if expect_value {
            if matches!(byte, b'\'' | b'"') {
                quote = Some(byte);
                expect_value = false;
            } else if byte == b'>' {
                return Some(start + offset);
            } else if !byte.is_ascii_whitespace() {
                expect_value = false;
            }
        } else if byte == b'=' {
            expect_value = true;
        } else if byte == b'>' {
            return Some(start + offset);
        }
    }
    None
}

/// Parse ordered, quoted or unquoted HTML attributes and detect self-closing tags.
fn parse_open_tag(tag: &str) -> (String, Vec<(String, String)>, bool) {
    let trimmed = tag.trim_end_matches(|ch: char| ch.is_ascii_whitespace());
    let (tag, self_closing) = match trimmed.strip_suffix('/') {
        Some(stripped) => (stripped, true),
        None => (tag, false),
    };
    let bytes = tag.as_bytes();
    let mut position = 0;
    while position < bytes.len()
        && !bytes[position].is_ascii_whitespace()
        && bytes[position] != b'/'
    {
        position += 1;
    }
    let name = tag[..position].to_lowercase();
    let mut attributes = Vec::new();
    while position < bytes.len() {
        while position < bytes.len()
            && (bytes[position].is_ascii_whitespace() || bytes[position] == b'/')
        {
            position += 1;
        }
        let start = position;
        while position < bytes.len()
            && !bytes[position].is_ascii_whitespace()
            && !matches!(bytes[position], b'=' | b'/')
        {
            position += 1;
        }
        if position == start {
            break;
        }
        let key = tag[start..position].to_lowercase();
        while position < bytes.len() && bytes[position].is_ascii_whitespace() {
            position += 1;
        }
        let mut value = String::new();
        if position < bytes.len() && bytes[position] == b'=' {
            position += 1;
            while position < bytes.len() && bytes[position].is_ascii_whitespace() {
                position += 1;
            }
            if position < bytes.len() && matches!(bytes[position], b'\'' | b'"') {
                let quote = bytes[position];
                position += 1;
                let start = position;
                while position < bytes.len() && bytes[position] != quote {
                    position += 1;
                }
                value = tag[start..position].to_owned();
                if position < bytes.len() {
                    position += 1;
                }
            } else {
                let start = position;
                while position < bytes.len() && !bytes[position].is_ascii_whitespace() {
                    position += 1;
                }
                value = tag[start..position].to_owned();
            }
        }
        value = html_escape::decode_html_entities(&value).into_owned();
        if !attributes.iter().any(|(existing, _)| existing == &key) {
            attributes.push((key, value));
        }
    }
    (name, attributes, self_closing)
}

/// Find the byte offset of a real closing tag for a raw-text element (`<script>` / `<style>`).
fn find_raw_end_tag(remaining: &str, parent: &str) -> Option<usize> {
    let marker = format!("</{parent}");
    let lower = remaining.to_ascii_lowercase();
    let mut search = 0;
    while let Some(rel) = lower[search..].find(&marker) {
        let pos = search + rel;
        let after = pos + marker.len();
        if lower
            .as_bytes()
            .get(after)
            .is_some_and(|b| matches!(*b, b'>' | b'/') || b.is_ascii_whitespace())
        {
            return Some(pos);
        }
        search = after;
    }
    None
}

/// Parse children until their closing tag while keeping all Pandoc whitespace.
fn parse_children(
    text: &str,
    position: &mut usize,
    parent: &str,
    ancestors: &[&str],
    foreign: bool,
) -> Vec<HtmlNode> {
    let mut children = Vec::new();
    while *position < text.len() {
        let remaining = &text[*position..];
        if is_raw(parent) {
            let count = find_raw_end_tag(remaining, parent).unwrap_or(remaining.len());
            if count > 0 {
                children.push(HtmlNode::Text(remaining[..count].to_owned()));
                *position += count;
            }
            if count == remaining.len() {
                break;
            }
        }
        let remaining = &text[*position..];
        if remaining.starts_with("<!--") {
            let count = remaining
                .find("-->")
                .map(|end| end + 3)
                .unwrap_or(remaining.len());
            children.push(HtmlNode::Comment(remaining[..count].to_owned()));
            *position += count;
        } else if remaining.starts_with("</") {
            let Some(end) = tag_end(text, *position + 2) else {
                *position = text.len();
                break;
            };
            let name = text[*position + 2..end].trim().to_lowercase();
            if name == parent {
                *position = end + 1;
                break;
            }
            // Only unwind when the closing tag actually matches an open ancestor;
            // stray/void closing tags (e.g. `</br>`) must not truncate the document.
            if !parent.is_empty() && ancestors.contains(&name.as_str()) {
                break;
            }
            *position = end + 1;
        } else if remaining.starts_with("<!") || remaining.starts_with("<?") {
            *position = tag_end(text, *position + 2)
                .map(|end| end + 1)
                .unwrap_or(text.len());
        } else if remaining.starts_with('<')
            && remaining
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_alphabetic)
        {
            let Some(end) = tag_end(text, *position + 1) else {
                children.push(HtmlNode::Text(
                    html_escape::decode_html_entities(remaining).into_owned(),
                ));
                *position = text.len();
                break;
            };
            let (name, attributes, self_closing) = parse_open_tag(&text[*position + 1..end]);
            if matches!(parent, "p" | "li" | "tr" | "td" | "th")
                && (name == parent
                    || (matches!(parent, "td" | "th") && matches!(name.as_str(), "td" | "th")))
            {
                break;
            }
            *position = end + 1;
            let child_foreign = foreign || matches!(name.as_str(), "svg" | "math");
            let nested = if is_void(&name) || (self_closing && child_foreign) {
                Vec::new()
            } else {
                let mut next_ancestors = ancestors.to_vec();
                if !parent.is_empty() {
                    next_ancestors.push(parent);
                }
                parse_children(text, position, &name, &next_ancestors, child_foreign)
            };
            children.push(HtmlNode::Element {
                name,
                attributes,
                children: nested,
            });
        } else {
            let count = if remaining.starts_with('<') {
                1
            } else {
                remaining.find('<').unwrap_or(remaining.len())
            };
            let raw = &remaining[..count];
            children.push(HtmlNode::Text(
                html_escape::decode_html_entities(raw).into_owned(),
            ));
            *position += count;
        }
    }
    children
}

/// Parse a complete document or wrap a fragment in the same HTML/body structure.
fn parse_document(text: &str) -> Result<HtmlNode> {
    if text.is_empty() {
        bail!("Cannot post-process an empty HTML document")
    }
    let mut position = 0;
    let mut children = parse_children(text, &mut position, "", &[], false);
    if let Some(index) = children
        .iter()
        .position(|node| matches!(node, HtmlNode::Element {name, ..} if name == "html"))
    {
        return Ok(children.remove(index));
    }
    children.retain(|node| !matches!(node, HtmlNode::Text(text) if text.trim().is_empty()));
    Ok(HtmlNode::element(
        "html",
        &[],
        vec![HtmlNode::element("body", &[], children)],
    ))
}

/// Escape HTML text while retaining Unicode characters decoded by the parser.
fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Serialize an HTML attribute using libxml2's quote choice and entity escaping.
fn render_attribute(name: &str, value: &str) -> String {
    if matches!(
        name,
        "checked"
            | "compact"
            | "declare"
            | "defer"
            | "disabled"
            | "ismap"
            | "multiple"
            | "nohref"
            | "noresize"
            | "noshade"
            | "nowrap"
            | "readonly"
            | "selected"
    ) {
        return format!(" {name}");
    }
    let quote = if value.contains('"') && !value.contains('\'') {
        '\''
    } else {
        '"'
    };
    let value = escape_text(value).replace(quote, if quote == '"' { "&quot;" } else { "&#39;" });
    format!(" {name}={quote}{value}{quote}")
}

/// Serialize the existing whitespace; generated author blocks supply explicit breaks.
fn render_node(node: &HtmlNode, raw: bool, output: &mut String) {
    match node {
        HtmlNode::Text(text) => {
            output.push_str(&if raw { text.clone() } else { escape_text(text) })
        }
        HtmlNode::Comment(text) => output.push_str(text),
        HtmlNode::Element {
            name,
            attributes,
            children,
        } => {
            output.push('<');
            output.push_str(name);
            for (key, value) in attributes {
                output.push_str(&render_attribute(key, value));
            }
            output.push('>');
            let mixed_children = children.len() > 1;
            let block_parent = matches!(
                name.as_str(),
                "html"
                    | "head"
                    | "body"
                    | "div"
                    | "blockquote"
                    | "table"
                    | "thead"
                    | "tbody"
                    | "tfoot"
                    | "tr"
                    | "td"
                    | "th"
                    | "ul"
                    | "ol"
                    | "dl"
                    | "li"
                    | "dt"
                    | "dd"
                    | "form"
                    | "fieldset"
            );
            if block_parent
                && mixed_children
                && matches!(children.first(), Some(HtmlNode::Element { .. }))
            {
                output.push('\n');
            }
            for (index, child) in children.iter().enumerate() {
                render_node(child, is_raw(name), output);
                if let HtmlNode::Element {
                    name: child_name, ..
                } = child
                {
                    let block_child = matches!(
                        child_name.as_str(),
                        "html"
                            | "head"
                            | "body"
                            | "div"
                            | "p"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "blockquote"
                            | "table"
                            | "thead"
                            | "tbody"
                            | "tfoot"
                            | "tr"
                            | "ul"
                            | "ol"
                            | "dl"
                            | "li"
                            | "dt"
                            | "dd"
                            | "form"
                            | "fieldset"
                    );
                    let next_element =
                        matches!(children.get(index + 1), Some(HtmlNode::Element { .. }));
                    let last = index + 1 == children.len();
                    // libxml2 also breaks after an inline child at the end of
                    // a mixed table cell or div, even when prose preceded it.
                    if (block_child && next_element) || (last && block_parent && mixed_children) {
                        output.push('\n');
                    }
                }
            }
            if !is_void(name) {
                output.push_str("</");
                output.push_str(name);
                output.push('>');
            }
        }
    }
}

/// Read underscore/hyphen and data-prefixed spellings of a table attribute.
fn table_attribute<'a>(table: &'a HtmlNode, name: &str) -> Option<&'a str> {
    let hyphen = name.replace('_', "-");
    [
        format!("data-{name}"),
        format!("data-{hyphen}"),
        name.into(),
        hyphen,
    ]
    .iter()
    .find_map(|key| table.attribute(key))
}

/// Convert supported non-negative table dimensions to CSS points.
fn css_points(raw: &str) -> Result<f64> {
    static DIMENSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(\d+(?:\.\d+)?)\s*(cm|mm|in|pt)?\s*$").expect("dimension regex")
    });
    let Some(captures) = DIMENSION.captures(raw) else {
        bail!("expected a non-negative value with cm, mm, in, or pt")
    };
    let number = captures[1].parse::<f64>()?;
    let unit = captures
        .get(2)
        .map(|item| item.as_str().to_lowercase())
        .unwrap_or_else(|| "pt".into());
    Ok(number
        * match unit.as_str() {
            "cm" => 72.0 / 2.54,
            "mm" => 72.0 / 25.4,
            "in" => 72.0,
            _ => 1.0,
        })
}

/// Format a point value to four decimal places without redundant trailing zeroes.
fn format_css_points(value: f64) -> String {
    format!(
        "{}pt",
        format!("{value:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
    )
}

/// Resolve all and directional margins before mutating a table's style.
fn table_margin_values(table: &HtmlNode) -> Result<Vec<(&'static str, f64)>> {
    let all = table_attribute(table, "cell_margin")
        .map(css_points)
        .transpose()?;
    let mut values = Vec::new();
    for side in ["top", "right", "bottom", "left"] {
        let configured = table_attribute(table, &format!("cell_margin_{side}"))
            .map(css_points)
            .transpose()?;
        if let Some(value) = configured.or(all) {
            values.push((side, value));
        }
    }
    Ok(values)
}

/// Update inline CSS declarations on an element idempotently while keeping unrelated rules.
fn set_inline_declarations(node: &mut HtmlNode, updates: &[(&str, String)]) {
    if updates.is_empty() {
        return;
    }
    let existing = node
        .attribute("style")
        .unwrap_or("")
        .trim()
        .trim_end_matches(';');
    let mut declarations: Vec<String> = existing
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .filter(|entry| {
            let property = entry.split(':').next().unwrap_or_default().trim();
            !updates
                .iter()
                .any(|(key, _)| property.eq_ignore_ascii_case(key))
        })
        .map(str::to_owned)
        .collect();
    for (key, value) in updates {
        declarations.push(format!("{key}: {value}"));
    }
    let style = format!("{};", declarations.join("; "));
    if let HtmlNode::Element { attributes, .. } = node {
        if let Some((_, value)) = attributes.iter_mut().find(|(key, _)| key == "style") {
            *value = style;
        } else {
            attributes.push(("style".into(), style));
        }
    }
}

/// Parse a table's explicit preferred width (`auto`, percentage, or physical length).
fn parse_table_width(raw: &str) -> Result<(String, bool)> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return Ok(("auto".into(), false));
    }
    if let Some(percent) = trimmed.strip_suffix('%') {
        let value = percent.trim().parse::<f64>()?;
        if !(0.02..=100.0).contains(&value) {
            bail!("expected a percentage between 0.02% and 100%");
        }
        return Ok((
            format!(
                "{}%",
                format!("{value:.4}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
            ),
            true,
        ));
    }
    let points = css_points(trimmed)?;
    if points <= 0.0 {
        bail!("expected a positive table width");
    }
    Ok((format_css_points(points), false))
}

/// Apply DOCX-compatible table width, column widths, alignment, and row heights in HTML.
fn apply_table_layout(node: &mut HtmlNode) {
    if matches!(node, HtmlNode::Element { name, .. } if name == "table") {
        let table_id = node
            .attribute("id")
            .unwrap_or("unnamed table")
            .to_owned();
        let mut updates: Vec<(&str, String)> = Vec::new();
        if let Some(raw_alignment) = table_attribute(node, "alignment") {
            match raw_alignment.trim().to_ascii_lowercase().as_str() {
                "left" => {
                    updates.push(("margin-left", "0".into()));
                    updates.push(("margin-right", "auto".into()));
                }
                "right" => {
                    updates.push(("margin-left", "auto".into()));
                    updates.push(("margin-right", "0".into()));
                }
                "center" => {
                    updates.push(("margin-left", "auto".into()));
                    updates.push(("margin-right", "auto".into()));
                }
                _ => eprintln!(
                    "[WARN] Ignoring invalid table alignment on {table_id}: {raw_alignment}"
                ),
            }
        }
        let explicit_width = table_attribute(node, "width").and_then(|raw| {
            match parse_table_width(raw) {
                Ok(parsed) => Some(parsed),
                Err(error) => {
                    eprintln!("[WARN] Ignoring invalid table width on {table_id}: {error}");
                    None
                }
            }
        });
        if let Some((width_css, _)) = &explicit_width {
            updates.push(("width", width_css.clone()));
        }
        let col_widths = table_attribute(node, "column_widths").and_then(|raw| {
            let parsed: Result<Vec<f64>> = raw
                .split(',')
                .map(|part| {
                    let points = css_points(part)?;
                    if points <= 0.0 {
                        bail!("column width must be positive");
                    }
                    Ok(points)
                })
                .collect();
            match parsed {
                Ok(widths) if !widths.is_empty() => Some(widths),
                Ok(_) => None,
                Err(error) => {
                    eprintln!("[WARN] Ignoring invalid column_widths on {table_id}: {error}");
                    None
                }
            }
        });
        let row_height = table_attribute(node, "row_height").and_then(|raw| {
            match css_points(raw) {
                Ok(points) if points > 0.0 => Some(format_css_points(points)),
                Ok(_) => {
                    eprintln!("[WARN] Ignoring non-positive row_height on {table_id}: {raw}");
                    None
                }
                Err(error) => {
                    eprintln!("[WARN] Ignoring invalid row_height on {table_id}: {error}");
                    None
                }
            }
        });
        if let Some(widths) = col_widths {
            let col_count = if let HtmlNode::Element { children, .. } = node {
                children
                    .iter()
                    .find(|child| matches!(child, HtmlNode::Element { name, .. } if name == "colgroup"))
                    .map(|colgroup| match colgroup {
                        HtmlNode::Element { children, .. } => children
                            .iter()
                            .filter(|child| matches!(child, HtmlNode::Element { name, .. } if name == "col"))
                            .count(),
                        _ => 0,
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            if col_count == widths.len() {
                let total: f64 = widths.iter().sum();
                let is_percent_width = explicit_width
                    .as_ref()
                    .is_some_and(|(_, is_percent)| *is_percent);
                if explicit_width.is_none() {
                    updates.push(("table-layout", "fixed".into()));
                    updates.push(("width", format_css_points(total)));
                }
                if let HtmlNode::Element { children, .. } = node
                    && let Some(HtmlNode::Element {
                        children: col_children,
                        ..
                    }) = children.iter_mut().find(
                        |child| matches!(child, HtmlNode::Element { name, .. } if name == "colgroup"),
                    )
                {
                    let mut width_iter = widths.iter();
                    for col in col_children {
                        if matches!(col, HtmlNode::Element { name, .. } if name == "col")
                            && let Some(&points) = width_iter.next()
                        {
                            let css_width = if is_percent_width && total > 0.0 {
                                format!(
                                    "{}%",
                                    format!("{:.4}", (points / total) * 100.0)
                                        .trim_end_matches('0')
                                        .trim_end_matches('.')
                                )
                            } else {
                                format_css_points(points)
                            };
                            set_inline_declarations(col, &[("width", css_width)]);
                        }
                    }
                }
            }
        }
        set_inline_declarations(node, &updates);
        if let Some(height) = row_height
            && let HtmlNode::Element { children, .. } = node
        {
            for section in children.iter_mut() {
                if let HtmlNode::Element {
                    name,
                    children: rows,
                    ..
                } = section
                {
                    if name == "tr" {
                        set_inline_declarations(section, &[("height", height.clone())]);
                    } else if matches!(name.as_str(), "thead" | "tbody" | "tfoot") {
                        for row in rows.iter_mut() {
                            if matches!(row, HtmlNode::Element { name, .. } if name == "tr") {
                                set_inline_declarations(row, &[("height", height.clone())]);
                            }
                        }
                    }
                }
            }
        }
    }
    if let HtmlNode::Element { children, .. } = node {
        for child in children {
            apply_table_layout(child);
        }
    }
}

/// Add margin variables while retaining unrelated inline styles on each table.
fn apply_table_cell_margins(node: &mut HtmlNode) {
    if matches!(node, HtmlNode::Element {name, ..} if name == "table") {
        match table_margin_values(node) {
            Ok(values) if !values.is_empty() => {
                let existing = node
                    .attribute("style")
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches(';');
                // Reprocessing must replace generated variables rather than
                // append duplicates; this keeps the postprocessor idempotent.
                let mut declarations = vec![existing.to_owned()];
                for (side, _) in &values {
                    let variable = format!("--pmt-table-cell-margin-{side}");
                    let pattern = Regex::new(&format!(
                        r"(?m)(^|;)\s*{}\s*:[^;]*(?:;|$)",
                        regex::escape(&variable)
                    ))
                    .expect("Generated table margin pattern is valid");
                    declarations[0] = pattern.replace_all(&declarations[0], "$1").into_owned();
                }
                declarations[0] = declarations[0].trim().trim_end_matches(';').to_owned();
                declarations.retain(|value| !value.is_empty());
                declarations.extend(values.into_iter().map(|(side, value)| {
                    format!(
                        "--pmt-table-cell-margin-{side}: {}",
                        format_css_points(value)
                    )
                }));
                let style = format!("{};", declarations.join("; "));
                if let HtmlNode::Element { attributes, .. } = node {
                    if let Some((_, value)) = attributes.iter_mut().find(|(key, _)| key == "style")
                    {
                        *value = style;
                    } else {
                        attributes.push(("style".into(), style));
                    }
                }
            }
            Err(error) => eprintln!(
                "[WARN] Ignoring invalid cell margin on {}: {error}",
                node.attribute("id").unwrap_or("unnamed table")
            ),
            _ => {}
        }
    }
    if let HtmlNode::Element { children, .. } = node {
        for child in children {
            apply_table_cell_margins(child);
        }
    }
}

/// Apply table margins to standalone HTML in memory.
pub fn postprocess_html_text(html: &str, metadata: &Value) -> Result<String> {
    postprocess_html(html, metadata, None, None, false)
}

/// Apply used custom Word styles alongside the shared HTML postprocessing steps.
pub fn postprocess_html_text_with_styles(
    html: &str,
    metadata: &Value,
    reference_xml: &str,
) -> Result<String> {
    postprocess_html(html, metadata, Some(reference_xml), None, false)
}

/// Resolve custom-style ancestry using the effective settings applied to named Word styles.
pub fn postprocess_html_text_with_style_settings(
    html: &str,
    metadata: &Value,
    reference_xml: &str,
    settings: &papper_core::metadata::PmtSettings,
) -> Result<String> {
    postprocess_html(html, metadata, Some(reference_xml), Some(settings), false)
}

/// Match Word reply caption, table and equation-explanation formatting in HTML.
pub fn postprocess_reply_html_text_with_style_settings(
    html: &str,
    metadata: &Value,
    reference_xml: &str,
    settings: &papper_core::metadata::PmtSettings,
) -> Result<String> {
    postprocess_html(html, metadata, Some(reference_xml), Some(settings), true)
}

/// Apply reply colors to text-bearing elements without altering formulas or image contents.
fn apply_reply_styles(node: &mut HtmlNode, table: bool, caption: bool, explanation: bool) {
    let style = node.attribute("data-custom-style").unwrap_or_default();
    let caption =
        caption || style == "caption" || style.contains("Caption") || style.contains("题注");
    let explanation = if style.is_empty() {
        explanation
    } else {
        style == "Para Where"
    };
    // Formula renderers own their nested text and SVG; styling these as table
    // prose would recolor equation glyphs and formula-number layout helpers.
    if node.has_class("math") || node.has_class("katex") {
        return;
    }
    if let HtmlNode::Element {
        name,
        attributes,
        children,
    } = node
    {
        if is_raw(name) || matches!(name.as_str(), "svg" | "math") {
            return;
        }
        let table = table || name == "table";
        let caption = caption || matches!(name.as_str(), "caption" | "figcaption");
        if (table || caption || explanation)
            && (matches!(name.as_str(), "p" | "th" | "td" | "caption" | "figcaption")
                || children
                    .iter()
                    .any(|child| matches!(child, HtmlNode::Text(text) if !text.trim().is_empty())))
        {
            // Word's reply postprocessor overrides direct run colors too, so
            // named character styles and revision colors must yield here.
            let position = attributes.iter().position(|(key, _)| key == "style");
            let original = position
                .map(|index| attributes[index].1.as_str())
                .unwrap_or_default();
            let mut declarations: Vec<_> = original
                .split(';')
                .filter(|rule| {
                    let property = rule.split(':').next().unwrap_or_default().trim();
                    !property.eq_ignore_ascii_case("color")
                        && (!(table || caption) || !property.eq_ignore_ascii_case("font-style"))
                        && !rule.trim().is_empty()
                })
                .map(str::trim)
                .collect();
            declarations.push("color: #0000FF");
            if table || caption {
                declarations.push("font-style: italic");
            }
            let rendered = format!("{};", declarations.join("; "));
            if let Some(index) = position {
                attributes[index].1 = rendered;
            } else {
                attributes.push(("style".into(), rendered));
            }
        }
        for child in children {
            apply_reply_styles(child, table, caption, explanation);
        }
    }
}

/// Collect actual body attributes, ignoring style/script text and HTML comments.
fn collect_custom_styles(
    node: &mut HtmlNode,
    used: &mut BTreeSet<(StyleKind, String)>,
    paragraph_scope: Option<&str>,
    direct_wrapper: bool,
) {
    // A local-only Div interrupts the ordinary body selector. Preserve its
    // semantic paragraph defaults before applying just the supplied overrides.
    if paragraph_scope.is_none()
        && node.attribute("data-custom-style").is_none()
        && let HtmlNode::Element {
            name,
            attributes,
            children,
        } = node
        && name == "p"
        && let Some(base) = children
            .iter()
            .find_map(|child| child.attribute("data-papper-paragraph-base"))
    {
        attributes.push(("data-custom-style".into(), base.to_owned()));
    }
    // Pandoc's styled Div can contain lists/quotes or another styled Div.
    // Materialize the nearest scope on nested paragraphs so CSS rule ordering
    // cannot make an outer paragraph style override a nested custom style.
    if matches!(node, HtmlNode::Element { name, .. } if name == "p")
        && node.attribute("data-custom-style").is_none()
        && !direct_wrapper
        && let Some(scope) = paragraph_scope
        && let HtmlNode::Element { attributes, .. } = node
    {
        attributes.push(("data-custom-style".into(), scope.to_owned()));
    }
    let own_style = node.attribute("data-custom-style").map(str::to_owned);
    if let HtmlNode::Element { name, children, .. } = node {
        if is_raw(name) {
            return;
        }
        if let Some(style) = &own_style {
            let kind = match name.as_str() {
                "table" => StyleKind::Table,
                "div" | "p" => StyleKind::Paragraph,
                _ => StyleKind::Character,
            };
            used.insert((kind, style.clone()));
        }
        let direct_wrapper = name == "div" && own_style.is_some();
        let scope = if matches!(name.as_str(), "figcaption" | "caption") {
            // A styled body wrapper must not replace the dedicated caption
            // paragraph style inferred for nested figures and tables.
            None
        } else if direct_wrapper {
            own_style.as_deref()
        } else {
            paragraph_scope
        };
        for child in children {
            collect_custom_styles(child, used, scope, direct_wrapper);
        }
    }
}

/// Replace generated custom CSS after defaults but before authored header includes.
fn apply_custom_styles(
    document: &mut HtmlNode,
    xml: &str,
    metadata: &Value,
    settings: Option<&papper_core::metadata::PmtSettings>,
) -> Result<()> {
    let mut used = BTreeSet::new();
    if let Some(body) = document.find_mut("body") {
        collect_custom_styles(body, &mut used, None, false);
    }
    let css = if used.is_empty() {
        String::new()
    } else {
        let records = if let Some(settings) = settings {
            papper_core::style_values::normalize_docx_style_settings(settings)?.unwrap_or_default()
        } else {
            Vec::new()
        };
        custom_style_css_text(xml, &used, &records)?
    };
    // Preview mode may return a body fragment without Pandoc's head. Create a
    // head only when a used custom style needs generated CSS.
    if document.find_mut("head").is_none()
        && !css.is_empty()
        && let HtmlNode::Element { name, children, .. } = document
        && name == "html"
    {
        // The prepared reference include carries effective Table Text overrides
        // even when the worker omits standalone headers in preview mode.
        let mut styles = Vec::new();
        if let Some(includes) = metadata.get("header-includes").and_then(Value::as_array) {
            for include in includes.iter().filter_map(Value::as_str) {
                let mut position = 0;
                styles.extend(
                    parse_children(include, &mut position, "", &[], false)
                        .into_iter()
                        .filter(|node| node.attribute("id") == Some("pmt-reference-styles")),
                );
            }
        }
        children.insert(0, HtmlNode::element("head", &[], styles));
    }
    if let Some(HtmlNode::Element { children, .. }) = document.find_mut("head") {
        children.retain(|node| node.attribute("id") != Some("pmt-custom-styles"));
        if !css.is_empty() {
            let position = children.iter().position(|node| node.attribute("id") == Some("pmt-reference-styles"))
                .map(|index| index + 1)
                // Older/custom templates may lack the generated reference block.
                // Inserting after their first stylesheet keeps later user CSS effective.
                .or_else(|| children.iter().position(|node| matches!(node, HtmlNode::Element { name, .. } if name == "style")).map(|index| index + 1))
                .unwrap_or(0);
            children.insert(
                position,
                HtmlNode::element(
                    "style",
                    &[("id", "pmt-custom-styles")],
                    vec![HtmlNode::Text(format!("\n{css}\n"))],
                ),
            );
        }
    }
    Ok(())
}

/// Consume local-format markers after named styles, applying layout to each paragraph.
fn apply_paragraph_formats(
    node: &mut HtmlNode,
    styles: Option<&super::styles::ParagraphBorderStyles>,
    scope: Option<&str>,
) -> Result<()> {
    let own_style = node.attribute("data-custom-style").map(str::to_owned);
    if let HtmlNode::Element {
        name,
        attributes,
        children,
    } = node
    {
        if is_raw(name) {
            return Ok(());
        }
        if name == "p" {
            let marker = children.iter().enumerate().find_map(|(index, child)| {
                child
                    .attribute("data-papper-paragraph-format")
                    .map(|payload| {
                        (
                            index,
                            payload.to_owned(),
                            child
                                .attribute("data-papper-paragraph-base")
                                .map(str::to_owned),
                        )
                    })
            });
            if let Some((index, payload, marker_base)) = marker {
                let format = papper_core::paragraph_format::resolve_scopes(&payload)?;
                let base_name = own_style
                    .as_deref()
                    .or(scope)
                    .or(marker_base.as_deref())
                    .unwrap_or("Body Text");
                let base_fonts = styles.map(|styles| styles.font_slots(base_name));
                let css = super::styles::paragraph_format_css(&format, base_fonts);
                if let Some(borders) = format.normalized.get("paragraph_borders") {
                    attributes.push(("data-papper-local-borders".into(), borders.to_string()));
                }
                children.remove(index);
                // Append local declarations so they override earlier paragraph formatting only.
                if let Some((_, existing)) = attributes.iter_mut().find(|(key, _)| key == "style") {
                    existing.push_str(&format!("; {css}"));
                } else {
                    attributes.push(("style".into(), css));
                }
            }
        }
        let next_scope = if name == "div" && own_style.is_some() {
            own_style.as_deref()
        } else {
            scope
        };
        for child in children {
            apply_paragraph_formats(child, styles, next_scope)?;
        }
    }
    Ok(())
}

/// Parse once, apply optional reference styling, and retain manuscript whitespace.
fn postprocess_html(
    html: &str,
    metadata: &Value,
    reference_xml: Option<&str>,
    settings: Option<&papper_core::metadata::PmtSettings>,
    reply: bool,
) -> Result<String> {
    let normalized = html.replace("\r\n", "\n").replace('\r', "\n");
    let mut document = parse_document(&normalized)?;
    apply_table_layout(&mut document);
    apply_table_cell_margins(&mut document);
    if let Some(xml) = reference_xml {
        apply_custom_styles(&mut document, xml, metadata, settings)?;
    }
    if reply {
        if let Some(body) = document.find_mut("body") {
            apply_reply_styles(body, false, false, false);
        }
    }
    let records = if let Some(settings) = settings {
        papper_core::style_values::normalize_docx_style_settings(settings)?.unwrap_or_default()
    } else if let Some(configured) = metadata.get("docxStyle").filter(|value| !value.is_null()) {
        super::styles::normalize_docx_styles(configured)?
    } else {
        Vec::new()
    };
    let border_styles = reference_xml
        .map(|xml| super::styles::ParagraphBorderStyles::new(xml, &records))
        .transpose()?;
    apply_paragraph_formats(&mut document, border_styles.as_ref(), None)?;
    apply_paragraph_borders(&mut document, border_styles.as_ref())?;
    let mut output = "<!DOCTYPE html>\n".to_owned();
    render_node(&document, false, &mut output);
    output.push('\n');
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Configured body indentation must reach descendants while explicit child zero wins.
    #[test]
    fn custom_paragraphs_inherit_configured_parent_spacing() -> Result<()> {
        let xml = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/></w:style>
          <w:style w:type="paragraph" w:styleId="After"><w:name w:val="Para After Table"/><w:basedOn w:val="Body"/><w:pPr><w:spacing w:before="120"/></w:pPr></w:style>
          <w:style w:type="paragraph" w:styleId="Where"><w:name w:val="Para Where"/><w:basedOn w:val="Body"/><w:pPr><w:ind w:firstLineChars="0"/></w:pPr></w:style>
        </w:styles>"#;
        let source = r#"<html><head></head><body><main class="pmt-page"><div data-custom-style="Para After Table"><p>After</p></div><div data-custom-style="Para Where"><p>Where</p></div></main></body></html>"#;
        let settings = papper_core::metadata::PmtSettings::from_mapping(
            json!({"docxStyle": {"正文文本": {"firstLineIndentChars": 2, "paragraphSpacing": {"before": "0pt", "after": "0pt"}}}}).as_object().unwrap()
        )?;
        let output = postprocess_html_text_with_style_settings(source, &json!({}), xml, &settings)?;
        let formatting = regex::Regex::new(r"(?m)^  /\*[\s\S]*?\*/\n")?.replace_all(&output, "");
        assert!(formatting.contains(":is(.pmt-page, body) div[data-custom-style=\"Para After Table\"] > p,\n:is(.pmt-page, body) p[data-custom-style=\"Para After Table\"],\n:is(.pmt-page, body) div[data-custom-style=\"Para Where\"] > p,\n:is(.pmt-page, body) p[data-custom-style=\"Para Where\"] {\n  margin-top: 0pt;\n  margin-bottom: 0pt;\n  text-indent: 2em;\n}"));
        assert!(formatting.contains(":is(.pmt-page, body) p[data-custom-style=\"Para After Table\"] {\n  margin-top: 6pt;\n}"));
        assert!(formatting.contains(
            ":is(.pmt-page, body) p[data-custom-style=\"Para Where\"] {\n  text-indent: 0em;\n}"
        ));
        assert_eq!(
            postprocess_html_text_with_style_settings(&output, &json!({}), xml, &settings)?,
            output
        );
        Ok(())
    }

    /// Verify used styles, inheritance, scoping, border resets, and editable output together.
    #[test]
    fn custom_word_styles_follow_document_usage_and_reference_edits() -> Result<()> {
        let xml = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/><w:pPr><w:spacing w:before="100" w:after="120" w:line="360"/><w:ind w:firstLineChars="200"/></w:pPr><w:rPr><w:rFonts w:ascii="Times New Roman"/><w:sz w:val="24"/></w:rPr></w:style>
          <w:style w:type="paragraph" w:styleId="Note"><w:name w:val="Note &amp; Details"/><w:basedOn w:val="Body"/><w:pPr><w:spacing w:after="0"/></w:pPr><w:rPr><w:color w:val="123456"/></w:rPr></w:style>
          <w:style w:type="character" w:styleId="NoteChar"><w:name w:val="Note &amp; Details"/><w:rPr><w:rFonts w:ascii="Arial"/><w:sz w:val="18"/><w:color w:val="ABCDEF"/></w:rPr></w:style>
          <w:style w:type="paragraph" w:styleId="Unused"><w:name w:val="Unused style"/><w:rPr><w:color w:val="654321"/></w:rPr></w:style>
          <w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="16"/><w:insideH w:val="dashed" w:sz="4"/></w:tblBorders><w:tblCellMar><w:left w:w="100"/><w:top w:w="80"/></w:tblCellMar></w:tblPr><w:tblStylePr w:type="firstRow"><w:tcPr><w:tcBorders><w:top w:val="double" w:sz="24" w:color="123456"/><w:bottom w:val="single" w:sz="8"/></w:tcBorders></w:tcPr></w:tblStylePr></w:style>
          <w:style w:type="table" w:styleId="Child"><w:name w:val="Child Grid"/><w:basedOn w:val="Grid"/><w:tblPr><w:tblBorders><w:top w:val="nil"/></w:tblBorders><w:tblCellMar><w:left w:type="nil"/></w:tblCellMar></w:tblPr><w:tblStylePr w:type="firstRow"><w:tcPr><w:tcBorders><w:bottom w:val="nil"/></w:tcBorders></w:tcPr></w:tblStylePr></w:style>
          <w:style w:type="table" w:styleId="NoBorder"><w:name w:val="No Border"/></w:style>
          <w:style w:type="table" w:styleId="Hairline"><w:name w:val="Hairline"/><w:basedOn w:val="Grid"/><w:tblStylePr w:type="firstRow"><w:tcPr><w:tcBorders><w:bottom w:val="single" w:sz="0"/></w:tcBorders></w:tcPr></w:tblStylePr></w:style>
        </w:styles>"#;
        let source = r#"<html><head><style id="pmt-reference-styles">table { --pmt-table-text-before: 7pt; }</style><style id="user">p { color: green; }</style></head><body><main class="pmt-page">
          <!-- <div data-custom-style="Unused style">not an element</div> -->
          <div data-custom-style="Note &amp; Details"><p>A <span data-custom-style="Note &amp; Details">note</span></p><blockquote><p>Nested note</p></blockquote><figure><figcaption><p>Caption stays independent</p></figcaption></figure></div>
          <table data-custom-style="Child Grid" data-cell_margin_left="9pt"><thead><tr><th>Head</th></tr></thead><tbody><tr><td>One</td></tr><tr><td>Two</td></tr></tbody></table>
          <table data-custom-style="No Border"><tbody><tr><td>Three</td></tr></tbody></table>
          <table data-custom-style="Hairline"><thead><tr><th>Head</th></tr></thead><tbody><tr><td>Four</td></tr></tbody></table>
        </main></body></html>"#;
        let output = postprocess_html_text_with_styles(source, &json!({}), xml)?;
        let document = parse_document(&output)?;
        let mut document = document;
        let head = document.find_mut("head").unwrap();
        let HtmlNode::Element { children, .. } = head else {
            unreachable!()
        };
        let generated = children
            .iter()
            .position(|node| node.attribute("id") == Some("pmt-custom-styles"))
            .unwrap();
        let user = children
            .iter()
            .position(|node| node.attribute("id") == Some("user"))
            .unwrap();
        assert!(generated < user);
        assert!(!output.contains("Word style: \"Unused style\""));
        assert!(output.contains("font-family: \"Times New Roman\", serif;"));
        assert!(output.contains("line-height: 1.5;"));
        assert!(output.contains("margin-top: 5pt;\n  margin-bottom: 6pt;"));
        // Assert actual declarations without coupling formatting to source comments.
        let formatting = regex::Regex::new(r"(?m)^  /\*[\s\S]*?\*/\n")?.replace_all(&output, "");
        assert!(formatting.contains(":is(.pmt-page, body) div[data-custom-style=\"Note & Details\"] > p,\n:is(.pmt-page, body) p[data-custom-style=\"Note & Details\"] {\n  margin-bottom: 0pt;\n}"));
        assert!(output.contains("text-indent: 2em;"));
        assert!(
            output.contains("font-size: 9pt;\n  font-family: \"Arial\", serif;\n  color: #ABCDEF;")
        );
        assert!(output.contains("<p data-custom-style=\"Note &amp; Details\">Nested note</p>"));
        assert!(output.contains("<figcaption><p>Caption stays independent</p></figcaption>"));
        assert!(output.contains("--pmt-table-cell-margin-top: 4pt;"));
        assert!(output.contains("--pmt-table-cell-margin-left: 0pt;"));
        assert!(
            output.contains("border-top: 0.5pt dashed var(--pmt-table-border-color, #1a1a1a);")
        );
        assert_eq!(
            output.matches("  border-top: 3pt double #123456;").count(),
            2
        );
        assert!(formatting.contains("table[data-custom-style=\"Child Grid\"] > thead > tr:first-child > :is(td, th) {\n  border-bottom: none;\n}"));
        assert!(formatting.contains("table[data-custom-style=\"Hairline\"] > thead > tr:first-child > :is(td, th) {\n  border-bottom: 0.5pt solid var(--pmt-table-border-color, #1a1a1a);\n}"));
        assert!(output.contains("table[data-custom-style=\"No Border\"]"));
        assert!(output.contains("style=\"--pmt-table-cell-margin-left: 9pt;\""));
        // Custom tables inherit effective Table Text spacing from the defaults
        // block; regenerating it here would erase configured spacing overrides.
        assert_eq!(output.matches("--pmt-table-text-before:").count(), 1);
        assert_eq!(
            postprocess_html_text_with_styles(&output, &json!({}), xml)?,
            output
        );
        let edited = xml.replace("ABCDEF", "FEDCBA");
        let regenerated = postprocess_html_text_with_styles(&output, &json!({}), &edited)?;
        assert_eq!(regenerated.matches("id=\"pmt-custom-styles\"").count(), 1);
        assert!(regenerated.contains("color: #FEDCBA;"));
        assert!(!regenerated.contains("color: #ABCDEF;"));
        Ok(())
    }

    /// Preserve commas, quotes, and comment markers without splitting names or injecting HTML.
    #[test]
    fn custom_style_names_are_escaped_in_generated_css() -> Result<()> {
        let xml = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="character" w:styleId="Char"><w:name w:val="A, (B) &quot;quote&quot; &lt;/style&gt; */"/><w:rPr><w:color w:val="123456"/></w:rPr></w:style></w:styles>"#;
        let source = r#"<html><head></head><body><span data-custom-style='A, (B) "quote" &lt;/style&gt; */'>Text</span></body></html>"#;
        let output = postprocess_html_text_with_styles(source, &json!({}), xml)?;
        assert!(output.contains(r#"[data-custom-style="A, (B) \"quote\" \3c /style> */"]"#));
        assert!(output.contains("color: #123456;"));
        assert_eq!(output.matches("</style>").count(), 1);
        Ok(())
    }

    /// Preserve unrelated inline CSS and discard the entire invalid margin update.
    #[test]
    fn directional_table_margins_preserve_css_and_invalid_values_do_not_partially_apply()
    -> Result<()> {
        let source = "<html>\n<body>\n<table data-cell_margin=\"1mm\" data-cell-margin-right=\"2pt\" style=\"color: red;\"><tr><td>x</td></tr></table>\n<table data-cell_margin=\"3pt\" data-cell_margin_bottom=\"-1pt\" style=\"color: blue;\"><tr><td>y</td></tr></table>\n</body>\n</html>";
        let output = postprocess_html_text(source, &json!({}))?;
        assert!(output.contains("style=\"color: red; --pmt-table-cell-margin-top: 2.8346pt; --pmt-table-cell-margin-right: 2pt; --pmt-table-cell-margin-bottom: 2.8346pt; --pmt-table-cell-margin-left: 2.8346pt;\""));
        assert!(output.contains("data-cell_margin_bottom=\"-1pt\" style=\"color: blue;\""));
        assert_eq!(output.matches("--pmt-table-cell-margin-top").count(), 1);
        Ok(())
    }

    /// Apply table column widths, preferred width, alignment, and row heights idempotently.
    #[test]
    fn table_layout_attributes_apply_geometry_and_row_heights_idempotently() -> Result<()> {
        let source = r#"<html><body>
<table data-alignment="left" data-column_widths="90pt,110pt" data-row_height="27pt"><colgroup><col style="width: 50%"><col style="width: 50%"></colgroup><tbody><tr><td>A</td><td>B</td></tr></tbody></table>
<table width="100%" data-column_widths="100pt,300pt" data-autofit="content"><colgroup><col style="width: 50%"><col style="width: 50%"></colgroup><tbody><tr><td>C</td><td>D</td></tr></tbody></table>
</body></html>"#;
        let output = postprocess_html_text(source, &json!({}))?;
        assert!(output.contains("margin-left: 0; margin-right: auto; table-layout: fixed; width: 200pt;"));
        assert!(output.contains("<col style=\"width: 90pt;\">"));
        assert!(output.contains("<col style=\"width: 110pt;\">"));
        assert!(output.contains("<tr style=\"height: 27pt;\">"));
        assert!(output.contains("style=\"width: 100%;\""));
        assert!(output.contains("<col style=\"width: 25%;\">"));
        assert!(output.contains("<col style=\"width: 75%;\">"));
        assert_eq!(postprocess_html_text(&output, &json!({}))?, output);
        Ok(())
    }

    /// Preserve inherited Western/Chinese font slot when a local Div overrides only one slot.
    #[test]
    fn local_single_slot_font_inherits_other_font_slot_from_base_style() -> Result<()> {
        let xml = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体"/></w:rPr></w:style>
        </w:styles>"#;
        let source = r#"<html><head></head><body><main class="pmt-page"><div><p><span data-papper-paragraph-format='[{"fontFamily.chinese":"楷体_GB2312"}]' data-papper-paragraph-base="Body Text"></span>哈尔滨工业大学</p></div></main></body></html>"#;
        let output = postprocess_html_text_with_styles(source, &json!({}), xml)?;
        assert!(output.contains(r#"font-family: "Times New Roman", "楷体_GB2312", SimSun, serif;"#));
        Ok(())
    }
}
