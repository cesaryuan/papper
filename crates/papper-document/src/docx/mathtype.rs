//! Bind hidden TeX to Word equations, generate cached MathType parts, and publish
//! complete OPC packages atomically. The directly linked Rust core and C# SDK
//! helper own equation conversion; this module never automates the user's Word.

mod backend;
mod fonts;

use super::ole::{self, content_type_override, relationship};
use super::package::Package;
use super::xml::{Element, Node};
use anyhow::{Context, Result, bail, ensure};
use papper_core::metadata::EffectiveMetadata;
use papper_core::resources::ResourcePaths;
use std::collections::BTreeMap;
use std::path::Path;

const MARKER: &str = "MTLATEX:";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const V: &str = "urn:schemas-microsoft-com:vml";
const O: &str = "urn:schemas-microsoft-com:office:office";
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
// Word adds ~0.25em CJK-Latin auto-spacing around plain text but skips inline
// OLE objects. Match Word's auto-spacing on CJK-adjacent sides while keeping a
// tight glyph-like sidebearing next to English, spaces, and punctuation.
const INLINE_CJK_SIDE_PADDING_EM: f64 = 0.25;
const INLINE_DEFAULT_SIDE_PADDING_EM: f64 = 0.0625;
// Match MathType's built-in top/bottom canvas margin on display equations so
// formulas do not crowd adjacent paragraphs; symmetric padding keeps the
// formula vertically centered with right-aligned equation numbers.
const DISPLAY_VERTICAL_PADDING_EM: f64 = 0.25;

/// Report partial conversion explicitly while retaining every unsuccessful OMML equation.
#[derive(Debug, Default)]
pub struct MathTypeConversionResult {
    pub total: usize,
    pub converted: usize,
    pub failures: usize,
    pub cache_hits: usize,
}

/// Hold stable original-tree paths so nested formulas cannot shift later replacements.
pub(super) struct Binding {
    pub latex: String,
    pub style: String,
    pub marker: Vec<usize>,
    pub math: Vec<usize>,
    pub size: Option<f64>,
}

/// Hold all validated artifacts together; failures never inject a partial object.
pub(super) struct Equation {
    pub ole: Vec<u8>,
    pub wmf: Vec<u8>,
    pub metadata: serde_json::Value,
    pub cache_hit: bool,
}

/// Check the selected native/SDK dependencies before choosing the Pandoc layout.
pub fn check_mathtype_available(
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
) -> Result<()> {
    backend::check(resources, effective)
}

/// Replace marker-bound equations safely, preserving failed formulas and unrelated parts.
pub fn convert_marked_docx(
    input: &Path,
    output: &Path,
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    project_dir: &Path,
) -> Result<MathTypeConversionResult> {
    convert_marked_docx_with_work_dir(input, output, resources, effective, project_dir, None)
}

/// Retain debug sidecars in an explicitly configured work directory without global state changes.
pub fn convert_marked_docx_with_work_dir(
    input: &Path,
    output: &Path,
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    project_dir: &Path,
    work_dir: Option<&Path>,
) -> Result<MathTypeConversionResult> {
    let mut package = Package::open(input)?;
    let custom_properties_changed = package.normalize_custom_properties()?;
    let report = convert_package(&mut package, resources, effective, project_dir, work_dir)?;
    if report.total == 0 {
        // Equation-free inputs need no converter, but invalid custom names still
        // need repair before this early return bypasses normal package publication.
        if custom_properties_changed {
            package.save_preserving(output)?;
        } else if input != output {
            papper_core::paths::atomic_write(output, &std::fs::read(input)?)?;
        }
    } else {
        package.save_preserving(output)?;
        log_conversion(&report);
    }
    Ok(report)
}

/// Inject cached or generated equations into the caller's already formatted package.
pub(super) fn convert_package(
    package: &mut Package,
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    project_dir: &Path,
    work_dir: Option<&Path>,
) -> Result<MathTypeConversionResult> {
    let mut document = package.xml("word/document.xml")?;
    let styles = package.xml("word/styles.xml")?;
    let mut bindings = bindings(&document)?;
    resolve_display_context(&document, &styles, &mut bindings);
    fonts::resolve_sizes(&document, &styles, &mut bindings);
    let mut report = MathTypeConversionResult {
        total: bindings.len(),
        ..Default::default()
    };
    if bindings.is_empty() {
        // An equation-free document needs no converter or new equation parts.
        return Ok(report);
    }
    let mut generator = backend::Generator::new(resources, effective, project_dir, work_dir)?;
    let mut rels = package.xml("word/_rels/document.xml.rels")?;
    let mut content_types = package.xml("[Content_Types].xml")?;
    let mut rid = rels
        .elements()
        .filter_map(|rel| rel.attr("Id"))
        .filter_map(|id| {
            id.strip_prefix("rId")
                .and_then(|suffix| suffix.parse::<u64>().ok())
        })
        .max()
        .unwrap_or(0)
        + 1;
    let mut replacements = BTreeMap::new();
    let mut ole_parts = Vec::new();
    for (offset, binding) in bindings.iter().enumerate() {
        let index = offset + 1;
        replacements.insert(binding.marker.clone(), None);
        match generator.generate(binding, index) {
            Ok(mut equation) => {
                adjust_equation_padding(&document, binding, &mut equation)?;
                let image_name = format!("word/media/mathtype_formula_{index}.wmf");
                let ole_name = format!("word/embeddings/mathtype_formula_{index}.bin");
                ensure!(
                    !package.entries.contains_key(&image_name)
                        && !package.entries.contains_key(&ole_name),
                    "Generated MathType part already exists for equation {index}"
                );
                let image_rid = format!("rId{rid}");
                let ole_rid = format!("rId{}", rid + 1);
                rid += 2;
                let (width_pt, _) = wmf_size(&equation.wmf)?;
                warn_if_display_equation_overflows(&document, &styles, binding, index, width_pt);
                let object = object_run(
                    &equation,
                    &image_rid,
                    &ole_rid,
                    index,
                    binding.style == "inline",
                )?;
                replacements.insert(binding.math.clone(), Some(object));
                relationship(
                    &mut rels,
                    &image_rid,
                    "image",
                    image_name.trim_start_matches("word/"),
                );
                relationship(
                    &mut rels,
                    &ole_rid,
                    "oleObject",
                    ole_name.trim_start_matches("word/"),
                );
                package.entries.insert(image_name, equation.wmf);
                ole_parts.push(ole_name.clone());
                package.entries.insert(ole_name, equation.ole);
                report.converted += 1;
                report.cache_hits += usize::from(equation.cache_hit);
            }
            Err(error) if error.is::<backend::PreviewFailure>() => return Err(error),
            Err(error) => {
                // Keep aligned binding slots: a later success must never replace this formula.
                report.failures += 1;
                eprintln!(
                    "[WARN] MathType equation {index} failed; retaining the Word equation: {error:#}"
                );
            }
        }
    }
    edit(&mut document, &mut Vec::new(), &replacements);
    for (prefix, uri) in [("w", W), ("r", R), ("v", V), ("o", O), ("w14", W14)] {
        document.set(&format!("xmlns:{prefix}"), uri);
    }
    let bin_default_conflicts = content_types.elements().any(|element| {
        element.name.ends_with("Default")
            && element
                .attr("Extension")
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
            && element.attr("ContentType")
                != Some("application/vnd.openxmlformats-officedocument.oleObject")
    });
    if bin_default_conflicts {
        for part in &ole_parts {
            content_type_override(
                &mut content_types,
                &format!("/{part}"),
                "application/vnd.openxmlformats-officedocument.oleObject",
            );
        }
    } else {
        content_type(
            &mut content_types,
            "bin",
            "application/vnd.openxmlformats-officedocument.oleObject",
        );
    }
    content_type(&mut content_types, "wmf", "image/x-wmf");
    package.set_xml("word/document.xml", &document);
    package.set_xml("word/_rels/document.xml.rels", &rels);
    package.set_xml("[Content_Types].xml", &content_types);
    strip_note_markers(package)?;
    Ok(report)
}

/// Report equation results only after the complete output has been published successfully.
pub(super) fn log_conversion(report: &MathTypeConversionResult) {
    if report.total == 0 {
        return;
    }
    eprintln!(
        "[mathtype] converted={}, retained={}, cache hits={}",
        report.converted, report.failures, report.cache_hits
    );
}

/// Warn when a centered display equation is wide enough to push its equation number onto a new line.
fn warn_if_display_equation_overflows(
    document: &Element,
    styles: &Element,
    binding: &Binding,
    index: usize,
    width_pt: f64,
) {
    if binding.style != "display" {
        return;
    }
    let Some((center_pt, right_pt, label)) = display_equation_context(document, styles, &binding.math)
    else {
        return;
    };
    if !label.is_empty() {
        let font_pt = binding.size.unwrap_or(11.0);
        let label_pt = estimate_label_width_pt(&label, font_pt);
        // Reserve a small minimum tab gap so near-collision formulas also surface a warning.
        let gap_pt = 4.0;
        let eq_right_pt = (center_pt + width_pt / 2.0).max(width_pt);
        if right_pt - eq_right_pt < label_pt + gap_pt {
            let safe_limit_pt = (2.0 * (right_pt - center_pt - label_pt - gap_pt)).max(0.0);
            eprintln!(
                "[WARN] Display equation {} (#{index}) is {:.1}pt wide (safe centered limit {:.1}pt in {:.1}pt text width); its equation number may wrap to a new line - consider splitting or shortening the equation",
                label, width_pt, safe_limit_pt, right_pt
            );
        }
    } else if width_pt > right_pt {
        eprintln!(
            "[WARN] Display equation #{index} is {:.1}pt wide and exceeds the {:.1}pt text width - consider splitting or shortening the equation",
            width_pt, right_pt
        );
    }
}

/// Resolve the Para Equation tab geometry and trailing equation number for a top-level display math path.
fn display_equation_context(
    document: &Element,
    styles: &Element,
    math_path: &[usize],
) -> Option<(f64, f64, String)> {
    let style = styles.elements().find(|style| {
        style.child("w:name").and_then(|name| name.attr("w:val")) == Some("Para Equation")
    })?;
    let style_id = style.attr("w:styleId")?;
    // A top-level body paragraph sits at path [body_idx, para_idx, ...].
    if math_path.len() < 2 {
        return None;
    }
    let Node::Element(body) = document.children.get(math_path[0])? else {
        return None;
    };
    if body.name != "w:body" {
        return None;
    }
    let para_idx = math_path[1];
    let Node::Element(paragraph) = body.children.get(para_idx)? else {
        return None;
    };
    if paragraph.name != "w:p" || super::formatting::paragraph_style(paragraph) != Some(style_id) {
        return None;
    }
    let tabs = style
        .child("w:pPr")
        .and_then(|ppr| ppr.child("w:tabs"));
    let tab_pos = |kind: &str| {
        tabs.and_then(|t| {
            t.elements()
                .find(|tab| tab.name == "w:tab" && tab.attr("w:val") == Some(kind))
                .and_then(|tab| tab.attr("w:pos"))
                .and_then(|raw| raw.parse::<f64>().ok())
                .map(|twips| twips / 20.0)
        })
    };
    let section_width = section_text_width_pt(body, para_idx);
    let right_pt = match (tab_pos("right"), section_width) {
        (Some(tab), Some(sec)) => tab.min(sec),
        (Some(tab), None) => tab,
        (None, Some(sec)) => sec,
        (None, None) => return None,
    };
    let center_pt = tab_pos("center")
        .map(|tab| tab.min(right_pt / 2.0))
        .unwrap_or(right_pt / 2.0);
    let label = trailing_equation_label(paragraph);
    Some((center_pt, right_pt, label))
}

/// Read the active section's text width in points for a child of `w:body`.
fn section_text_width_pt(body: &Element, para_idx: usize) -> Option<f64> {
    let sect_pr = body.children[para_idx..]
        .iter()
        .find_map(|node| {
            let Node::Element(el) = node else {
                return None;
            };
            if el.name == "w:sectPr" {
                Some(el)
            } else if el.name == "w:p" {
                el.child("w:pPr").and_then(|ppr| ppr.child("w:sectPr"))
            } else {
                None
            }
        })?;
    let width = sect_pr
        .child("w:pgSz")
        .and_then(|sz| sz.attr("w:w"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(11906.0);
    let margins = sect_pr.child("w:pgMar");
    let left = margins
        .and_then(|m| m.attr("w:left"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(1080.0);
    let right = margins
        .and_then(|m| m.attr("w:right"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(1080.0);
    let text = (width - left - right) / 20.0;
    (text > 0.0).then_some(text)
}

/// Collect visible equation-number text after the last tab stop, skipping field instructions.
fn trailing_equation_label(paragraph: &Element) -> String {
    let Some(last_tab) = paragraph
        .children
        .iter()
        .rposition(|node| matches!(node, Node::Element(el) if el.contains("w:tab")))
    else {
        return String::new();
    };
    let mut out = String::new();
    for node in &paragraph.children[last_tab + 1..] {
        if let Node::Element(el) = node {
            el.visit(&mut |child| {
                if child.name == "w:t" {
                    let text = child.direct_text();
                    if !text.starts_with(MARKER) {
                        out.push_str(&text);
                    }
                } else if child.name == "w:noBreakHyphen" {
                    out.push('-');
                }
            });
        }
    }
    out.trim().to_owned()
}

/// Estimate rendered label width in points for proportional Latin/CJK equation numbers.
fn estimate_label_width_pt(label: &str, font_pt: f64) -> f64 {
    label
        .chars()
        .map(|ch| {
            let ratio = match ch {
                '(' | ')' | '[' | ']' | '-' | '\u{2011}' | '.' | ',' | ' ' => 0.34,
                '0'..='9' => 0.50,
                c if c.is_ascii() => 0.52,
                _ => 1.0,
            };
            ratio * font_pt
        })
        .sum()
}

/// Recover display layout after reply resolution rewrites numbered math as inline.
fn resolve_display_context(document: &Element, styles: &Element, bindings: &mut [Binding]) {
    let equation_style = styles
        .elements()
        .find(|style| {
            style.child("w:name").and_then(|name| name.attr("w:val")) == Some("Para Equation")
        })
        .and_then(|style| style.attr("w:styleId"));
    let Some(equation_style) = equation_style else {
        return;
    };
    for binding in bindings {
        let mut ancestor = document;
        for &index in &binding.math {
            if ancestor.name == "w:p"
                && super::formatting::paragraph_style(ancestor) == Some(equation_style)
            {
                // Reply equations are inline only for tab layout. Applying
                // an inline baseline shift makes them drop below their number.
                binding.style = "display".into();
                break;
            }
            let Some(Node::Element(child)) = ancestor.children.get(index) else {
                break;
            };
            ancestor = child;
        }
    }
}

/// Parse a hidden run marker without accepting malformed or unknown equation kinds.
fn marker(run: &Element) -> Result<Option<(String, String)>> {
    if run.name != "w:r" {
        return Ok(None);
    }
    let text = run.text();
    let Some(rest) = text.strip_prefix(MARKER) else {
        return Ok(None);
    };
    let (style, latex) = rest.split_once(':').context("Malformed MathType marker")?;
    ensure!(
        matches!(style, "inline" | "display"),
        "Unknown MathType marker kind: {style}"
    );
    Ok(Some((style.into(), latex.into())))
}

/// Bind document-order marker signals to the immediately following top-level OMML.
fn bindings(root: &Element) -> Result<Vec<Binding>> {
    let mut result = Vec::new();
    let mut pending = None;
    signals(root, &mut Vec::new(), &mut pending, &mut result)?;
    ensure!(
        pending.is_none(),
        "Trailing MathType marker was not followed by OMML"
    );
    Ok(result)
}

/// Skip nested OMML while retaining markers from paragraphs, tables, and wrappers.
fn signals(
    element: &Element,
    path: &mut Vec<usize>,
    pending: &mut Option<(String, String, Vec<usize>)>,
    result: &mut Vec<Binding>,
) -> Result<()> {
    if matches!(element.name.as_str(), "m:oMath" | "m:oMathPara") {
        if let Some((style, latex, marker)) = pending.take() {
            result.push(Binding {
                latex,
                style,
                marker,
                math: path.clone(),
                size: None,
            });
        }
        return Ok(());
    }
    if let Some((style, latex)) = marker(element)? {
        if pending.is_some() {
            bail!("MathType marker was not followed by OMML");
        }
        *pending = Some((style, latex, path.clone()));
        return Ok(());
    }
    for (index, node) in element.children.iter().enumerate() {
        if let Node::Element(child) = node {
            path.push(index);
            signals(child, path, pending, result)?;
            path.pop();
        }
    }
    Ok(())
}

/// Apply all changes using original child indices, then prune marker-only paragraphs.
fn edit(
    element: &mut Element,
    path: &mut Vec<usize>,
    replacements: &BTreeMap<Vec<usize>, Option<Element>>,
) -> bool {
    let mut removed_marker = false;
    let mut children = Vec::new();
    for (index, node) in std::mem::take(&mut element.children)
        .into_iter()
        .enumerate()
    {
        path.push(index);
        if let Some(replacement) = replacements.get(path) {
            if let Some(replacement) = replacement {
                children.push(Node::Element(replacement.clone()));
            } else {
                removed_marker = true;
            }
        } else if let Node::Element(mut child) = node {
            if !edit(&mut child, path, replacements) {
                children.push(Node::Element(child));
            }
        } else {
            children.push(node);
        }
        path.pop();
    }
    element.children = children;
    element.name == "w:p" && removed_marker && element.elements().all(|child| child.name == "w:pPr")
}

/// Resolve newly generated binary parts without changing unrelated content declarations.
fn content_type(root: &mut Element, extension: &str, content: &str) {
    if let Some(item) = root.elements_mut().find(|element| {
        element.name.ends_with("Default")
            && element
                .attr("Extension")
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    }) {
        item.set("ContentType", content);
        return;
    }
    let name = root
        .name
        .rsplit_once(':')
        .map(|(prefix, _)| format!("{prefix}:Default"))
        .unwrap_or("Default".into());
    root.children.insert(
        0,
        Node::Element(Element::with_attrs(
            &name,
            &[("Extension", extension), ("ContentType", content)],
        )),
    );
}

/// Remove unconverted MTLATEX hidden markers from footnote/endnote parts so they never leak.
fn strip_note_markers(package: &mut Package) -> Result<()> {
    for part in ["word/footnotes.xml", "word/endnotes.xml"] {
        if !package.entries.contains_key(part) {
            continue;
        }
        let mut root = package.xml(part)?;
        let mut changed = false;
        root.visit_mut(&mut |element| {
            let before = element.children.len();
            element.children.retain(|node| {
                !matches!(node, Node::Element(child) if child.name == "w:r" && child.text().starts_with("MTLATEX:"))
            });
            if element.children.len() != before {
                changed = true;
            }
        });
        if changed {
            package.set_xml(part, &root);
        }
    }
    Ok(())
}

/// Recover exact preview dimensions from a valid Aldus placeable WMF header.
pub(super) fn wmf_size(bytes: &[u8]) -> Result<(f64, f64)> {
    ensure!(
        bytes.len() >= 22 && bytes[..4] == [0xd7, 0xcd, 0xc6, 0x9a],
        "Invalid placeable WMF preview"
    );
    let signed = |offset| i16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as i32;
    let inch = u16::from_le_bytes([bytes[14], bytes[15]]) as f64;
    ensure!(inch > 0.0, "WMF preview has zero resolution");
    let width = (signed(10) - signed(6)) as f64 * 72.0 / inch;
    let height = (signed(12) - signed(8)) as f64 * 72.0 / inch;
    ensure!(
        width > 0.0 && height > 0.0,
        "WMF preview has empty dimensions"
    );
    Ok((width, height))
}

/// Render a minimal Word-native MathType shell with fresh preview and OLE identities.
fn object_run(
    equation: &Equation,
    image_rid: &str,
    ole_rid: &str,
    index: usize,
    inline: bool,
) -> Result<Element> {
    let (width, height) = wmf_size(&equation.wmf)?;
    let shape_id = format!("_x0000_i{}", 3000 + index);
    let mut run = Element::new("w:r");
    if inline {
        let baseline = equation.metadata["mathtype"]["baseline_from_bottom_pt"]
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0);
        let position = baseline
            .map(|value| -(value * 2.0).round_ties_even() as i64)
            .unwrap_or(-((height * 10.0 / 15.85).round_ties_even() as i64).max(1));
        run.word("w:rPr").word("w:position").set("w:val", position);
    }
    run.push(ole::object(
        "Equation.DSMT4",
        image_rid,
        ole_rid,
        &shape_id,
        &format!("_{}", 1841932809 + index),
        (width, height),
        "",
    ));
    Ok(run)
}

/// Apply Word-specific transparent WMF padding: asymmetric CJK/non-CJK horizontal
/// margins for inline formulas, and symmetric top/bottom margins for display formulas.
fn adjust_equation_padding(
    document: &Element,
    binding: &Binding,
    equation: &mut Equation,
) -> Result<()> {
    if equation.metadata["renderer"]["wmf_geometry"].as_str() != Some("flattened-svg-paths") {
        return Ok(());
    }
    let font_pt = binding
        .size
        .or_else(|| equation.metadata["renderer"]["font_size_pt"].as_f64())
        .filter(|size| size.is_finite() && *size > 0.0)
        .unwrap_or(12.0);
    if binding.style == "inline" {
        let (left_cjk, right_cjk) = inline_cjk_neighbors(document, &binding.math);
        let left_pt = font_pt
            * if left_cjk {
                INLINE_CJK_SIDE_PADDING_EM
            } else {
                INLINE_DEFAULT_SIDE_PADDING_EM
            };
        let right_pt = font_pt
            * if right_cjk {
                INLINE_CJK_SIDE_PADDING_EM
            } else {
                INLINE_DEFAULT_SIDE_PADDING_EM
            };
        equation.wmf = papper_platform::native::adjust_wmf_horizontal_padding(
            &equation.wmf,
            left_pt,
            right_pt,
        )?;
    } else if binding.style == "display" {
        let vertical_pt = font_pt * DISPLAY_VERTICAL_PADDING_EM;
        equation.wmf = papper_platform::native::adjust_wmf_vertical_padding(
            &equation.wmf,
            vertical_pt,
            vertical_pt,
        )?;
    }
    Ok(())
}

/// Inspect the nearest enclosing paragraph to determine whether each side of
/// `math_path` directly touches a CJK ideograph or syllabary character.
fn inline_cjk_neighbors(document: &Element, math_path: &[usize]) -> (bool, bool) {
    let mut node = document;
    let mut paragraph = None;
    for (depth, &index) in math_path.iter().enumerate() {
        if node.name == "w:p" {
            paragraph = Some((node, &math_path[depth..]));
        }
        let Some(Node::Element(child)) = node.children.get(index) else {
            return (false, false);
        };
        node = child;
    }
    let Some((paragraph, relative_target)) = paragraph else {
        return (false, false);
    };
    let mut seen_target = false;
    let mut prev_cjk = false;
    let mut next_cjk = None;
    let mut current_path = Vec::new();
    scan_paragraph_neighbors(
        paragraph,
        relative_target,
        &mut current_path,
        &mut seen_target,
        &mut prev_cjk,
        &mut next_cjk,
    );
    (prev_cjk, next_cjk.unwrap_or(false))
}

/// Walk visible inline content in document order around `target` inside one paragraph.
fn scan_paragraph_neighbors(
    element: &Element,
    target: &[usize],
    current_path: &mut Vec<usize>,
    seen_target: &mut bool,
    prev_cjk: &mut bool,
    next_cjk: &mut Option<bool>,
) {
    for (index, node) in element.children.iter().enumerate() {
        if *seen_target && next_cjk.is_some() {
            return;
        }
        let Node::Element(child) = node else {
            continue;
        };
        current_path.push(index);
        if current_path.as_slice() == target {
            *seen_target = true;
        } else {
            match child.name.as_str() {
                "w:pPr"
                | "w:rPr"
                | "w:bookmarkStart"
                | "w:bookmarkEnd"
                | "w:proofErr"
                | "w:permStart"
                | "w:permEnd"
                | "w:commentRangeStart"
                | "w:commentRangeEnd"
                | "w:fldChar"
                | "w:instrText"
                | "w:del"
                | "w:moveFrom" => {}
                "m:oMath" | "m:oMathPara" => {
                    record_neighbor(seen_target, prev_cjk, next_cjk, false);
                }
                "w:r" => {
                    if !is_hidden_run(child) {
                        for item in child.elements() {
                            if *seen_target && next_cjk.is_some() {
                                break;
                            }
                            match item.name.as_str() {
                                "w:t" => {
                                    let text = item.direct_text();
                                    if !text.is_empty() {
                                        let is_cjk = if !*seen_target {
                                            text.chars()
                                                .next_back()
                                                .is_some_and(is_cjk_spacing_char)
                                        } else {
                                            text.chars().next().is_some_and(is_cjk_spacing_char)
                                        };
                                        record_neighbor(seen_target, prev_cjk, next_cjk, is_cjk);
                                    }
                                }
                                "w:tab"
                                | "w:br"
                                | "w:cr"
                                | "w:noBreakHyphen"
                                | "w:object"
                                | "w:drawing"
                                | "w:pict"
                                | "w:sym"
                                | "w:footnoteReference"
                                | "w:endnoteReference" => {
                                    record_neighbor(seen_target, prev_cjk, next_cjk, false);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {
                    scan_paragraph_neighbors(
                        child,
                        target,
                        current_path,
                        seen_target,
                        prev_cjk,
                        next_cjk,
                    );
                }
            }
        }
        current_path.pop();
    }
}

/// Update either the latest pre-target neighbor or the first post-target neighbor.
fn record_neighbor(
    seen_target: &bool,
    prev_cjk: &mut bool,
    next_cjk: &mut Option<bool>,
    is_cjk: bool,
) {
    if !*seen_target {
        *prev_cjk = is_cjk;
    } else if next_cjk.is_none() {
        *next_cjk = Some(is_cjk);
    }
}

/// Identify vanished or MTLATEX marker runs that contribute no visible width.
fn is_hidden_run(run: &Element) -> bool {
    if run.text().starts_with(MARKER) {
        return true;
    }
    run.child("w:rPr")
        .and_then(|rpr| rpr.child("w:vanish"))
        .is_some_and(|vanish| !matches!(vanish.attr("w:val"), Some("0" | "false")))
}

/// Return whether Word applies East Asian auto-spacing between `ch` and Latin/math content.
fn is_cjk_spacing_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3005 | 0x3007 // CJK iteration mark and ideographic zero (々, 〇)
        | 0x3040..=0x309F // Hiragana
        | 0x30A0..=0x30FF // Katakana
        | 0x3100..=0x312F // Bopomofo
        | 0x3130..=0x318F // Hangul Compatibility Jamo
        | 0x31A0..=0x31BF // Bopomofo Extended
        | 0x31F0..=0x31FF // Katakana Phonetic Extensions
        | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xAC00..=0xD7AF // Hangul Syllables
        | 0x1100..=0x11FF // Hangul Jamo
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0x20000..=0x323AF // CJK Unified Ideographs Extensions B-I & Supplement
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verify asymmetric CJK vs punctuation/space/English neighbor classification in one paragraph.
    #[test]
    fn inline_cjk_neighbors_distinguishes_cjk_punct_space_and_english() -> Result<()> {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <w:r><w:t>尺寸为</w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>MTLATEX:inline:a</w:t></w:r>
            <m:oMath/>
            <w:r><w:t>，变量为</w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>MTLATEX:inline:b</w:t></w:r>
            <m:oMath/>
            <w:r><w:t>大于0，取（</w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>MTLATEX:inline:c</w:t></w:r>
            <m:oMath/>
            <w:r><w:t>），以及 </w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>MTLATEX:inline:d</w:t></w:r>
            <m:oMath/>
            <w:r><w:t> 和 where </w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>MTLATEX:inline:e</w:t></w:r>
            <m:oMath/>
            <w:r><w:t> is.</w:t></w:r>
        </w:p></w:body></w:document>"#;
        let doc = super::super::xml::parse(xml.as_bytes())?;
        let found = bindings(&doc)?;
        let neighbors: Vec<(bool, bool)> = found
            .iter()
            .map(|b| inline_cjk_neighbors(&doc, &b.math))
            .collect();
        assert_eq!(
            neighbors,
            vec![
                (true, false),  // 为 $a$ ，
                (true, true),   // 为 $b$ 大
                (false, false), // （ $c$ ）
                (false, false), // 显式空格 $d$ 显式空格
                (false, false), // where $e$ is
            ]
        );
        // Verify end-to-end WMF width adjustment reflects asymmetric CJK vs non-CJK neighbors.
        let preview = papper_platform::native::render_wmf(
            r"3 \times 5 \times 5",
            papper_platform::native::WmfRenderOptions {
                svg_backend: papper_platform::native::SvgBackend::Typst,
                formula_style: papper_platform::native::FormulaStyle::Inline,
                font_size_pt: 12.0,
            },
            papper_platform::native::MathFontSelection::default(),
        )?;
        let base_meta: serde_json::Value = serde_json::from_slice(&preview.metadata_json)?;
        let make_eq = || Equation {
            ole: Vec::new(),
            wmf: preview.wmf.clone(),
            metadata: base_meta.clone(),
            cache_hit: false,
        };
        let mut cjk_both = make_eq();
        let mut cjk_left = make_eq();
        let mut non_cjk = make_eq();
        adjust_equation_padding(&doc, &found[1], &mut cjk_both)?;
        adjust_equation_padding(&doc, &found[0], &mut cjk_left)?;
        adjust_equation_padding(&doc, &found[4], &mut non_cjk)?;
        let (w_both, _) = wmf_size(&cjk_both.wmf)?;
        let (w_left, _) = wmf_size(&cjk_left.wmf)?;
        let (w_none, _) = wmf_size(&non_cjk.wmf)?;
        assert!(
            ((w_both - w_left) - 2.25).abs() < 0.06,
            "one CJK side should add 2.25pt (3.0 - 0.75pt) over non-CJK: both={w_both}, left={w_left}"
        );
        assert!(
            ((w_left - w_none) - 2.25).abs() < 0.06,
            "left-only CJK should add 2.25pt over non-CJK: left={w_left}, none={w_none}"
        );
        // Verify display equations gain symmetric 0.25em (3.0pt at 12pt) top/bottom padding.
        let disp_preview = papper_platform::native::render_wmf(
            r"Q_j = W_q^{(j)} x_i",
            papper_platform::native::WmfRenderOptions {
                svg_backend: papper_platform::native::SvgBackend::Typst,
                formula_style: papper_platform::native::FormulaStyle::Display,
                font_size_pt: 12.0,
            },
            papper_platform::native::MathFontSelection::default(),
        )?;
        let disp_meta: serde_json::Value = serde_json::from_slice(&disp_preview.metadata_json)?;
        let (orig_dw, orig_dh) = wmf_size(&disp_preview.wmf)?;
        let mut disp_eq = Equation {
            ole: Vec::new(),
            wmf: disp_preview.wmf,
            metadata: disp_meta,
            cache_hit: false,
        };
        let disp_binding = Binding {
            latex: r"Q_j = W_q^{(j)} x_i".into(),
            style: "display".into(),
            marker: Vec::new(),
            math: Vec::new(),
            size: Some(12.0),
        };
        adjust_equation_padding(&doc, &disp_binding, &mut disp_eq)?;
        let (adj_dw, adj_dh) = wmf_size(&disp_eq.wmf)?;
        assert!((adj_dw - orig_dw).abs() < 1e-6);
        assert!(
            adj_dh >= orig_dh + 4.5,
            "display equation should gain ~5pt total vertical breathing room: orig={orig_dh}, adj={adj_dh}"
        );
        Ok(())
    }
}
