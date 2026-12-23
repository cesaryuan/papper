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
            Ok(equation) => {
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
