//! Finalize DOCX empty-span fields, section stories, and caption indexes without Word automation.

use super::footer;
use super::formatting::{length_twips, style_index};
use super::package::Package;
use super::xml::{Element, Node};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MANUAL_TOC_MARKER: &str = "PMT_MANUAL_TOC:";

/// Consume layout requests even when optional DOCX formatting is disabled.
pub(super) fn apply(
    package: &mut Package,
    document: &mut Element,
    styles: &mut Element,
) -> Result<bool> {
    let mut changed = false;
    let mut has_directory = false;
    let mut records = Vec::new();
    let mut invalid = None;
    document.visit(&mut |element| {
        if element.name == "w:r" {
            let text = element.text();
            changed |= text.starts_with("PMT_FOOTER_PAGE:") || text.starts_with("PMT_DOCX_FIELD:");
            if text.starts_with(MANUAL_TOC_MARKER) {
                has_directory = true;
            }
        }
        if element.name == "w:p"
            && let Some(raw) = element.text().strip_prefix("PMT_DOCX_SECTION:")
        {
            match serde_json::from_str::<Value>(raw) {
                Ok(record) => records.push(record),
                Err(error) => invalid = Some(error),
            }
        }
        if element.name == "w:instrText" && element.direct_text().trim_start().starts_with("TOC ") {
            has_directory = true;
        }
    });
    if let Some(error) = invalid {
        return Err(error).context("Invalid DOCX section directive");
    }
    for child in &mut document.children {
        footer::finalize_page_fields(child, styles)?;
    }
    // Imported inline fields can occur in notes too. Without finalizing those
    // separate parts, a round trip exposes internal page/field markers as text.
    for part in ["word/footnotes.xml", "word/endnotes.xml"] {
        let has_fields = package.entries.get(part).is_some_and(|bytes| {
            std::str::from_utf8(bytes).is_ok_and(|text| {
                text.contains("PMT_FOOTER_PAGE:") || text.contains("PMT_DOCX_FIELD:")
            })
        });
        if has_fields {
            let mut notes = package.xml(part)?;
            for child in &mut notes.children {
                footer::finalize_page_fields(child, styles)?;
            }
            package.set_xml(part, &notes);
            changed = true;
        }
    }
    if has_directory
        && let Some(index) = style_index(styles, "TOC Heading")
        && let Node::Element(style) = &styles.children[index]
        && let Some(identifier) = style.attr("w:styleId")
    {
        document.visit_mut(&mut |paragraph| {
            if paragraph.name == "w:p"
                && paragraph
                    .child("w:pPr")
                    .and_then(|properties| properties.child("w:pStyle"))
                    .and_then(|style| style.attr("w:val"))
                    == Some(identifier)
            {
                // Custom references may base TOC Heading on Heading 1; exclude
                // directory titles from inherited numbering and outline entries.
                paragraph
                    .word("w:pPr")
                    .word("w:numPr")
                    .word("w:numId")
                    .set("w:val", "0");
                paragraph
                    .word("w:pPr")
                    .word("w:outlineLvl")
                    .set("w:val", "9");
                changed = true;
            }
        });
    }
    if !records.is_empty() {
        let mut stories = BTreeMap::new();
        for record in &records {
            let id = record["id"]
                .as_u64()
                .context("Missing section directive ID")?;
            for kind in ["header", "footer"] {
                for suffix in ["", "Default", "Even", "First"] {
                    let key = format!("{kind}{suffix}");
                    if record[&key].as_bool() != Some(true) {
                        continue;
                    }
                    let blocks = footer::take_rendered_blocks(
                        document,
                        &format!("SECTION_{id}_{}", key.to_uppercase()),
                    )?
                    .context("Missing rendered section header/footer")?;
                    let reference = footer::section_story(
                        package,
                        document,
                        styles,
                        blocks,
                        kind,
                        record[format!("{kind}Alignment")]
                            .as_str()
                            .unwrap_or("center"),
                    )?;
                    stories.insert((id, key), reference);
                }
            }
        }
        sections(package, document, &records, &stories)?;
        changed = true;
    }
    if finalize_manual_toc(document, styles)? {
        changed = true;
    }
    if has_directory {
        // Each directory already carries w:dirty. A document-wide refresh on
        // open also activates MathType and replaces the embedded WMF previews.
        let mut settings = package.xml("word/settings.xml")?;
        if settings.child("w:updateFields").is_some() {
            settings.remove("w:updateFields");
            package.set_xml("word/settings.xml", &settings);
            changed = true;
        }
    }
    Ok(changed)
}

/// Give caption-en lines and panels distinct styles while preserving default main captions.
pub(super) fn index_captions(document: &mut Element, styles: &mut Element) -> Result<bool> {
    let mut changed = false;
    document.visit_mut(&mut |paragraph| {
        if paragraph.name != "w:p" {
            return;
        }
        let mut kind = None;
        paragraph.children.retain(|node| {
            if let Node::Element(run) = node
                && run.name == "w:r"
                && let Some(value) = run.text().strip_prefix("PMT_DOCX_CAPTION:")
            {
                kind = Some(value.to_owned());
                return false;
            }
            true
        });
        let Some(kind) = kind else {
            return;
        };
        let (kind, source) = kind.split_once(':').unwrap_or((&kind, ""));
        let (identifier, name, fallback) = match (kind, source) {
            ("T", "en") => ("TableCaptionEN", "Table Caption EN", "Table Caption"),
            ("S", "en") => (
                "PapperSubfigureCaptionEN",
                "Papper Subfigure Caption EN",
                "Image Caption",
            ),
            ("S", _) => (
                "PapperSubfigureCaption",
                "Papper Subfigure Caption",
                "Image Caption",
            ),
            _ => ("ImageCaptionEN", "Image Caption EN", "Image Caption"),
        };
        if style_index(styles, name).is_none() {
            let base = paragraph
                .child("w:pPr")
                .and_then(|properties| properties.child("w:pStyle"))
                .and_then(|style| style.attr("w:val"))
                .map(str::to_owned)
                .or_else(|| {
                    style_index(styles, fallback).and_then(|index| match &styles.children[index] {
                        Node::Element(style) => style.attr("w:styleId").map(str::to_owned),
                        _ => None,
                    })
                })
                .unwrap_or_else(|| "Caption".into());
            let mut style = Element::with_attrs(
                "w:style",
                &[("w:type", "paragraph"), ("w:styleId", identifier)],
            );
            style.push(Element::with_attrs("w:name", &[("w:val", name)]));
            style.push(Element::with_attrs("w:basedOn", &[("w:val", &base)]));
            styles.push(style);
        }
        paragraph.word("w:pPr").word("w:pStyle").set(
            "w:val",
            style_index(styles, name)
                .and_then(|index| match &styles.children[index] {
                    Node::Element(style) => style.attr("w:styleId"),
                    _ => None,
                })
                .unwrap_or(identifier),
        );
        changed = true;
    });
    Ok(changed)
}

/// Close each preceding section and apply options to the following one in document order.
fn sections(
    package: &mut Package,
    document: &mut Element,
    records: &[Value],
    stories: &BTreeMap<(u64, String), Element>,
) -> Result<()> {
    let body = document
        .child("w:body")
        .context("DOCX is missing its document body")?;
    let mut current = body
        .child("w:sectPr")
        .context("DOCX is missing final section properties")?
        .clone();
    let mut settings = package.xml("word/settings.xml")?;
    let enabled = settings
        .child("w:evenAndOddHeaders")
        .is_some_and(|value| !matches!(value.attr("w:val"), Some("false" | "0" | "off")));
    let needs_even = records.iter().any(|record| {
        record["headerEven"].as_bool() == Some(true) || record["footerEven"].as_bool() == Some(true)
    });
    if needs_even && !enabled {
        // Enabling Word's document-wide switch must not expose dormant even stories
        // or turn unchanged sections' even pages blank, including the initial section.
        for kind in ["header", "footer"] {
            let name = format!("w:{kind}Reference");
            let primary = current
                .elements()
                .find(|child| child.name == name && child.attr("w:type") == Some("default"))
                .cloned();
            let mut even = match primary {
                Some(reference) => reference,
                None => footer::unlink_story(package, document, kind, None, "even")?,
            };
            even.set("w:type", "even");
            current.children.retain(|node| {
                !matches!(node,
                Node::Element(child) if child.name == name && child.attr("w:type") == Some("even"))
            });
            insert_story_reference(&mut current, even, kind);
        }
        settings.word("w:evenAndOddHeaders").set("w:val", "true");
        package.set_xml("word/settings.xml", &settings);
    }
    let mut inherited: BTreeMap<(String, String), Element> = BTreeMap::new();
    for reference in current.elements().filter(|element| {
        matches!(
            element.name.as_str(),
            "w:headerReference" | "w:footerReference"
        )
    }) {
        inherited.insert(
            (
                reference.name.clone(),
                reference.attr("w:type").unwrap_or("default").to_owned(),
            ),
            reference.clone(),
        );
    }
    let mut replacements = Vec::new();
    let mut even_active = enabled;
    for record in records {
        let id = record["id"]
            .as_u64()
            .context("Missing section directive ID")?;
        replacements.push(current.clone());
        current.remove("w:headerReference");
        current.remove("w:footerReference");
        // A page restart applies only to the authored section, not every section after it.
        if let Some(numbering) = current.child_mut("w:pgNumType") {
            numbering.attrs.remove("w:start");
        }
        if let Some(start) = record["pageStart"].as_str() {
            current.word("w:pgNumType").set("w:start", start);
        }
        // TOC and PAGEREF read the section format independently of footer PAGE switches.
        if let Some(format) = record["pageFormat"].as_str() {
            current.word("w:pgNumType").set("w:fmt", format);
        }
        for (key, side) in [
            ("headerDistance", "header"),
            ("footerDistance", "footer"),
            ("marginTop", "top"),
            ("marginBottom", "bottom"),
            ("marginLeft", "left"),
            ("marginRight", "right"),
        ] {
            if !record[key].is_null() {
                let distance = length_twips(&record[key])
                    .with_context(|| format!("Invalid sectionBreak {key}"))?;
                if !(0..=u32::MAX as i64).contains(&distance)
                    || papper_core::style_values::parse_length(&record[key], key)?.0 < 0
                {
                    bail!("sectionBreak {key} must be a nonnegative Word length");
                }
                current
                    .word("w:pgMar")
                    .set(&format!("w:{side}"), distance.to_string());
            }
        }
        if let Some(mode) = record["gridType"].as_str() {
            if !matches!(mode, "default" | "lines" | "linesAndChars" | "snapToChars") {
                bail!("Unsupported sectionBreak gridType: {mode}");
            }
            current.word("w:docGrid").set("w:type", mode);
        }
        if !record["gridLinePitch"].is_null() {
            let pitch = length_twips(&record["gridLinePitch"])?;
            if !(1..=i32::MAX as i64).contains(&pitch) {
                bail!("sectionBreak gridLinePitch must be a positive length");
            }
            current.word("w:docGrid").set("w:linePitch", pitch);
        }
        if !record["gridCharSpacing"].is_null() {
            // Word stores the increment relative to the normal font in 1/4096 pt.
            let length = papper_core::style_values::parse_length(
                &record["gridCharSpacing"],
                "sectionBreak gridCharSpacing",
            )?;
            let units = i32::try_from((length.pt() * 4096.).round() as i64)
                .context("sectionBreak gridCharSpacing is outside the Word range")?;
            current.word("w:docGrid").set("w:charSpace", units);
        }
        if let Some(mode) = record["lineNumbers"].as_str() {
            let restart = match mode {
                "false" => None,
                "continuous" => Some("continuous"),
                "restart-page" => Some("newPage"),
                "restart-section" => Some("newSection"),
                _ => bail!("Unsupported sectionBreak lineNumbers: {mode}"),
            };
            super::formatting::set_line_numbers(&mut current, restart);
        }
        let was_first = current
            .child("w:titlePg")
            .is_some_and(|value| !matches!(value.attr("w:val"), Some("false" | "0" | "off")));
        if let Some(first) = record["differentFirstPage"].as_bool() {
            current
                .word("w:titlePg")
                .set("w:val", if first { "true" } else { "false" });
        }
        current
            .word("w:type")
            .set("w:val", record["kind"].as_str().unwrap_or("nextPage"));
        for kind in ["header", "footer"] {
            let name = format!("w:{kind}Reference");
            let has_content = ["", "Default", "Even", "First"]
                .iter()
                .any(|suffix| stories.contains_key(&(id, format!("{kind}{suffix}"))));
            let mut references: Vec<Element> = Vec::new();
            for (variant, suffix) in [("default", "Default"), ("first", "First"), ("even", "Even")]
            {
                let authored = stories
                    .get(&(id, format!("{kind}{suffix}")))
                    .or_else(|| stories.get(&(id, kind.to_owned())));
                let reference = if let Some(reference) = authored {
                    let mut reference = reference.clone();
                    reference.set("w:type", variant);
                    Some(reference)
                } else if variant == "even"
                    && needs_even
                    && !even_active
                    && stories.contains_key(&(id, format!("{kind}Default")))
                {
                    // Before any authored even variant, normal content applied to both
                    // parities. A later section's global toggle must preserve that behavior.
                    let mut reference = references
                        .iter()
                        .find(|reference| reference.attr("w:type") == Some("default"))
                        .context("Missing rendered default section story")?
                        .clone();
                    reference.set("w:type", variant);
                    Some(reference)
                } else if variant == "first"
                    && !was_first
                    && record["differentFirstPage"].as_bool() == Some(true)
                {
                    // A first-page header must not unexpectedly blank the unchanged footer,
                    // or reveal an inactive first-page story inherited from an earlier section.
                    let primary = references
                        .iter()
                        .find(|reference| reference.attr("w:type") == Some("default"))
                        .or_else(|| inherited.get(&(name.clone(), "default".into())));
                    let mut reference = match primary {
                        Some(reference) => reference.clone(),
                        None => footer::unlink_story(package, document, kind, None, variant)?,
                    };
                    reference.set("w:type", variant);
                    Some(reference)
                } else if !has_content && record[format!("{kind}Link")].as_bool() == Some(false) {
                    Some(footer::unlink_story(
                        package,
                        document,
                        kind,
                        inherited.get(&(name.clone(), variant.to_owned())),
                        variant,
                    )?)
                } else if record["initial"].as_bool() == Some(true) {
                    // There is no preceding section to inherit global stories from
                    // after the leading configuration marker is removed.
                    inherited.get(&(name.clone(), variant.to_owned())).cloned()
                } else {
                    None
                };
                if let Some(reference) = reference {
                    references.push(reference);
                }
            }
            for reference in references {
                inherited.insert(
                    (
                        name.clone(),
                        reference.attr("w:type").unwrap_or("default").to_owned(),
                    ),
                    reference.clone(),
                );
                insert_story_reference(&mut current, reference, kind);
            }
        }
        even_active |= record["headerEven"].as_bool() == Some(true)
            || record["footerEven"].as_bool() == Some(true);
    }
    let body = document
        .child_mut("w:body")
        .context("DOCX is missing its document body")?;
    let mut index = 0;
    body.children.retain_mut(|node| {
        if let Node::Element(paragraph) = node
            && paragraph.name == "w:p"
            && paragraph.text().starts_with("PMT_DOCX_SECTION:")
        {
            // A leading continuous directive configures the initial section.
            // Removing its marker avoids a spurious empty section on DOCX reimport.
            if records[index]["initial"].as_bool() == Some(true) {
                index += 1;
                return false;
            }
            paragraph.children.clear();
            paragraph.word("w:pPr").push(replacements[index].clone());
            index += 1;
        }
        true
    });
    if index != records.len() {
        bail!(
            "DOCX sectionBreak must be a top-level body paragraph, outside tables, lists, and notes"
        );
    }
    *body
        .child_mut("w:sectPr")
        .context("Missing final section properties")? = current;
    Ok(())
}

/// Keep Word's required header-before-footer ordering when adding section references.
fn insert_story_reference(section: &mut Element, reference: Element, kind: &str) {
    let index = section.children.iter().take_while(|node| matches!(node,
        Node::Element(element) if element.name == "w:headerReference" || (kind == "footer" && element.name == "w:footerReference"))).count();
    section.children.insert(index, Node::Element(reference));
}

/// Extract text area width in twips from a section properties element.
fn section_text_width(sect_pr: &Element) -> Option<i64> {
    let width = sect_pr
        .child("w:pgSz")
        .and_then(|size| size.attr("w:w"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(11906);
    let left = sect_pr
        .child("w:pgMar")
        .and_then(|margin| margin.attr("w:left"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1080);
    let right = sect_pr
        .child("w:pgMar")
        .and_then(|margin| margin.attr("w:right"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1080);
    let available = width - left - right;
    (available > 0).then_some(available)
}

/// Collect inherited non-clear tab positions along a paragraph style's basedOn chain.
fn inherited_tab_positions(styles: &Element, style_id: Option<&str>) -> BTreeSet<i64> {
    let mut positions = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut current = style_id.map(str::to_owned);
    while let Some(id) = current {
        if !visited.insert(id.clone()) {
            break;
        }
        let Some(style) = styles
            .elements()
            .find(|el| el.name == "w:style" && el.attr("w:styleId") == Some(id.as_str()))
        else {
            break;
        };
        if let Some(tabs) = style.child("w:pPr").and_then(|ppr| ppr.child("w:tabs")) {
            for tab in tabs.elements().filter(|el| el.name == "w:tab") {
                if tab.attr("w:val") != Some("clear")
                    && let Some(pos) = tab.attr("w:pos").and_then(|v| v.parse::<i64>().ok())
                {
                    positions.insert(pos);
                }
            }
        }
        current = style
            .child("w:basedOn")
            .and_then(|base| base.attr("w:val"))
            .map(str::to_owned);
    }
    positions
}

/// Return whether a node is an internal vanished marker or bookmark that must stay directly under w:p.
fn keep_outside_hyperlink(node: &Node) -> bool {
    let Node::Element(element) = node else {
        return false;
    };
    if matches!(
        element.name.as_str(),
        "w:pPr" | "w:bookmarkStart" | "w:bookmarkEnd"
    ) {
        return true;
    }
    if element.name == "w:r"
        && element
            .child("w:rPr")
            .is_some_and(|properties| properties.child("w:vanish").is_some())
    {
        let text = element.text();
        return text.starts_with("PMT_PARAGRAPH_FORMAT:") || text.starts_with("PMT_PAPPER_WARNING:");
    }
    false
}

/// Finalize manual-toc paragraphs with section-exact right tab stops and optional internal hyperlinks.
fn finalize_manual_toc(document: &mut Element, styles: &Element) -> Result<bool> {
    let Some(body) = document.child_mut("w:body") else {
        return Ok(false);
    };
    let final_width = body
        .child("w:sectPr")
        .and_then(section_text_width)
        .unwrap_or(11906 - 2160);
    // Compute the effective text width of each top-level body child's enclosing section.
    let mut widths = vec![final_width; body.children.len()];
    let mut current_width = final_width;
    for index in (0..body.children.len()).rev() {
        if let Node::Element(element) = &body.children[index]
            && element.name == "w:p"
            && let Some(sect_pr) = element.child("w:pPr").and_then(|ppr| ppr.child("w:sectPr"))
            && let Some(width) = section_text_width(sect_pr)
        {
            current_width = width;
        }
        widths[index] = current_width;
    }

    let mut changed = false;
    let mut parse_error: Option<anyhow::Error> = None;
    for (index, node) in body.children.iter_mut().enumerate() {
        let Node::Element(element) = node else {
            continue;
        };
        let text_width = widths[index];
        element.visit_mut(&mut |paragraph| {
            if paragraph.name != "w:p" || parse_error.is_some() {
                return;
            }
            let marker = paragraph
                .children
                .iter()
                .enumerate()
                .find_map(|(pos, child)| {
                    if let Node::Element(run) = child
                        && run.name == "w:r"
                        && run
                            .child("w:rPr")
                            .is_some_and(|p| p.child("w:vanish").is_some())
                    {
                        return run
                            .text()
                            .strip_prefix(MANUAL_TOC_MARKER)
                            .map(|payload| (pos, payload.to_owned()));
                    }
                    None
                });
            let Some((marker_index, payload)) = marker else {
                return;
            };
            let record: Value = match serde_json::from_str(&payload) {
                Ok(value) => value,
                Err(error) => {
                    parse_error = Some(anyhow::Error::new(error).context("Invalid manual-toc marker"));
                    return;
                }
            };
            paragraph.children.remove(marker_index);

            // Prevent TOC 1..9 styles based on Heading 1..9 from appearing in Word's
            // Navigation Pane, being re-indexed by an automatic TOC field, or inheriting
            // centered Heading 1 alignment on wrapped multi-line entries.
            // Do NOT set a direct w:numPr on the paragraph: Word resets inherited TOC 2..9
            // left indentation when a paragraph carries direct numId=0 (TOC styles already set it).
            {
                let ppr = paragraph.word("w:pPr");
                ppr.word("w:outlineLvl").set("w:val", "9");
                ppr.word("w:jc").set("w:val", "left");
            }

            if record["tab"].as_bool() == Some(true) {
                let style_id = paragraph
                    .child("w:pPr")
                    .and_then(|ppr| ppr.child("w:pStyle"))
                    .and_then(|style| style.attr("w:val"))
                    .map(str::to_owned);
                let inherited = inherited_tab_positions(styles, style_id.as_deref());
                let ppr = paragraph.word("w:pPr");
                ppr.remove("w:tabs");
                let tabs = ppr.word("w:tabs");
                for pos in inherited.into_iter().filter(|pos| *pos != text_width) {
                    tabs.push(Element::with_attrs(
                        "w:tab",
                        &[("w:val", "clear"), ("w:pos", &pos.to_string())],
                    ));
                }
                let mut tab = Element::with_attrs(
                    "w:tab",
                    &[("w:val", "right"), ("w:pos", &text_width.to_string())],
                );
                if let Some(leader) = record["leader"].as_str()
                    && leader != "none"
                {
                    tab.set("w:leader", leader);
                }
                tabs.push(tab);
            }

            if let Some(anchor) = record["anchor"].as_str().filter(|value| !value.is_empty()) {
                let existing = std::mem::take(&mut paragraph.children);
                let mut outer = Vec::with_capacity(existing.len());
                let mut inner = Vec::new();
                for child in existing {
                    if keep_outside_hyperlink(&child) {
                        outer.push(child);
                    } else {
                        inner.push(child);
                    }
                }
                if !inner.is_empty() {
                    let mut hyperlink = Element::with_attrs(
                        "w:hyperlink",
                        &[("w:anchor", anchor), ("w:history", "1")],
                    );
                    hyperlink.children = inner;
                    outer.push(Node::Element(hyperlink));
                }
                paragraph.children = outer;
            }
            changed = true;
        });
    }
    if let Some(error) = parse_error {
        return Err(error);
    }
    Ok(changed)
}
