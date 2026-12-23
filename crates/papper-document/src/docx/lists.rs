//! Preserve square-bracket list markers as editable native Word numbering.

use super::formatting::style_index;
use super::package::Package;
use super::xml::{Element, Node};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Collect native list instances/levels carrying the Lua filter's paragraph style.
fn collect(document: &Element, style: &str, marked: &mut BTreeMap<String, BTreeSet<String>>) {
    document.visit(&mut |paragraph| {
        if paragraph.name != "w:p" {
            return;
        }
        let Some(properties) = paragraph.child("w:pPr") else {
            return;
        };
        if properties.child("w:pStyle").and_then(|s| s.attr("w:val")) != Some(style) {
            return;
        }
        if let Some(numbering) = properties.child("w:numPr")
            && let Some(id) = numbering.child("w:numId").and_then(|n| n.attr("w:val"))
        {
            let level = numbering
                .child("w:ilvl")
                .and_then(|n| n.attr("w:val"))
                .unwrap_or("0");
            marked.entry(id.into()).or_default().insert(level.into());
        }
    });
}

/// Override marked levels on their list instances, retaining restart values and indentation.
fn override_markers(
    numbering: &mut Element,
    marked: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    let definitions: BTreeMap<_, _> = numbering
        .elements()
        .filter(|e| e.name == "w:abstractNum")
        .filter_map(|e| {
            e.attr("w:abstractNumId")
                .map(|id| (id.to_owned(), e.clone()))
        })
        .collect();
    for instance in numbering.elements_mut().filter(|e| e.name == "w:num") {
        let Some(levels) = instance.attr("w:numId").and_then(|id| marked.get(id)) else {
            continue;
        };
        let abstract_id = instance
            .child("w:abstractNumId")
            .and_then(|e| e.attr("w:val"))
            .context("Bracketed list has no abstract numbering ID")?;
        let definition = definitions
            .get(abstract_id)
            .context("Bracketed list numbering definition is missing")?;
        for level in levels {
            let level = level.as_str();
            let base = definition
                .elements()
                .find(|e| e.name == "w:lvl" && e.attr("w:ilvl") == Some(level))
                .context("Bracketed list numbering level is missing")?;
            let index = instance.children.iter().position(|node| {
                matches!(node, Node::Element(e) if e.name == "w:lvlOverride" && e.attr("w:ilvl") == Some(level))
            }).unwrap_or_else(|| {
                instance.push(Element::with_attrs("w:lvlOverride", &[("w:ilvl", level)]));
                instance.children.len() - 1
            });
            let Node::Element(overrides) = &mut instance.children[index] else {
                unreachable!()
            };
            let mut rendered = overrides.child("w:lvl").unwrap_or(base).clone();
            let placeholder = level
                .parse::<u8>()
                .context("Invalid bracketed list level")?
                + 1;
            rendered
                .word("w:lvlText")
                .set("w:val", format!("[%{placeholder}]"));
            overrides.remove("w:lvl");
            overrides.push(rendered);
        }
    }
    Ok(())
}

/// Finalize bracketed lists in the body and notes without altering shared abstract definitions.
pub(crate) fn bracketed(
    package: &mut Package,
    document: &mut Element,
    styles: &mut Element,
) -> Result<()> {
    let Some(index) = style_index(styles, "Bracketed List") else {
        return Ok(());
    };
    let Node::Element(style) = &mut styles.children[index] else {
        unreachable!()
    };
    let id = style
        .attr("w:styleId")
        .context("Bracketed list style has no ID")?
        .to_owned();
    // Para is needed to preserve the AST marker, but should retain compact-list spacing.
    style.word("w:basedOn").set("w:val", "Compact");
    let mut marked = BTreeMap::new();
    collect(document, &id, &mut marked);
    for name in ["word/footnotes.xml", "word/endnotes.xml"] {
        if package.entries.contains_key(name) {
            collect(&package.xml(name)?, &id, &mut marked);
        }
    }
    if marked.is_empty() {
        return Ok(());
    }
    let mut numbering = package.xml("word/numbering.xml")?;
    override_markers(&mut numbering, &marked)?;
    package.set_xml("word/numbering.xml", &numbering);
    Ok(())
}

/// Find paragraph style IDs whose `w:basedOn` chain inherits a non-zero character
/// first-line or hanging indent (such as `FirstParagraph` -> `Body Text` in Chinese
/// manuscripts with `firstLineIndentChars: 2`).
fn char_indented_styles(styles: &Element) -> (HashSet<String>, Option<String>) {
    let mut parents: HashMap<String, String> = HashMap::new();
    let mut indents: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    let mut default_id = None;
    let mut all_ids = Vec::new();
    for style in styles.elements() {
        if style.name != "w:style" || style.attr("w:type") == Some("character") {
            continue;
        }
        let Some(id) = style.attr("w:styleId") else {
            continue;
        };
        all_ids.push(id.to_owned());
        if matches!(style.attr("w:default"), Some("1" | "true" | "on")) {
            default_id = Some(id.to_owned());
        }
        if let Some(base) = style
            .child("w:basedOn")
            .and_then(|node| node.attr("w:val"))
        {
            parents.insert(id.to_owned(), base.to_owned());
        }
        if let Some(ind) = style.child("w:pPr").and_then(|ppr| ppr.child("w:ind")) {
            indents.insert(
                id.to_owned(),
                (
                    ind.attr("w:firstLineChars").map(str::to_owned),
                    ind.attr("w:hangingChars").map(str::to_owned),
                ),
            );
        }
    }
    let nonzero = |value: Option<&str>| {
        value.is_some_and(|raw| raw.trim().parse::<f64>().is_ok_and(|n| n != 0.0))
    };
    let mut affected = HashSet::new();
    for id in all_ids {
        let mut first_chars = None;
        let mut hanging_chars = None;
        let mut visited = HashSet::new();
        let mut cursor = Some(id.as_str());
        while let Some(current) = cursor {
            if !visited.insert(current) {
                break;
            }
            if let Some((flc, hc)) = indents.get(current) {
                if first_chars.is_none() {
                    first_chars = flc.as_deref();
                }
                if hanging_chars.is_none() {
                    hanging_chars = hc.as_deref();
                }
                if first_chars.is_some() && hanging_chars.is_some() {
                    break;
                }
            }
            cursor = parents.get(current).map(String::as_str);
        }
        if nonzero(first_chars) || nonzero(hanging_chars) {
            affected.insert(id);
        }
    }
    (affected, default_id)
}

/// Collect `(numId, ilvl)` pairs in `numbering.xml` whose effective `<w:lvl>` defines
/// physical `w:hanging` or `w:firstLine` indentation (ordinary bullet/ordered lists,
/// excluding heading outline definitions that carry no list indentation).
fn physical_indent_levels(numbering: &Element) -> BTreeMap<String, BTreeSet<String>> {
    let mut abstract_indented: HashMap<&str, HashSet<&str>> = HashMap::new();
    for definition in numbering.elements().filter(|e| e.name == "w:abstractNum") {
        let Some(id) = definition.attr("w:abstractNumId") else {
            continue;
        };
        for lvl in definition.elements().filter(|e| e.name == "w:lvl") {
            let Some(ilvl) = lvl.attr("w:ilvl") else {
                continue;
            };
            if lvl
                .child("w:pPr")
                .and_then(|ppr| ppr.child("w:ind"))
                .is_some_and(|ind| {
                    ind.attr("w:hanging").is_some() || ind.attr("w:firstLine").is_some()
                })
            {
                abstract_indented.entry(id).or_default().insert(ilvl);
            }
        }
    }
    let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for instance in numbering.elements().filter(|e| e.name == "w:num") {
        let Some(num_id) = instance.attr("w:numId") else {
            continue;
        };
        let mut levels: BTreeSet<String> = instance
            .child("w:abstractNumId")
            .and_then(|e| e.attr("w:val"))
            .and_then(|aid| abstract_indented.get(aid))
            .map(|set| set.iter().map(|s| (*s).to_owned()).collect())
            .unwrap_or_default();
        for lvl_override in instance.elements().filter(|e| e.name == "w:lvlOverride") {
            let Some(ilvl) = lvl_override.attr("w:ilvl") else {
                continue;
            };
            if let Some(lvl) = lvl_override.child("w:lvl") {
                let has_physical = lvl
                    .child("w:pPr")
                    .and_then(|ppr| ppr.child("w:ind"))
                    .is_some_and(|ind| {
                        ind.attr("w:hanging").is_some() || ind.attr("w:firstLine").is_some()
                    });
                if has_physical {
                    levels.insert(ilvl.to_owned());
                } else {
                    levels.remove(ilvl);
                }
            }
        }
        if !levels.is_empty() {
            result.insert(num_id.to_owned(), levels);
        }
    }
    result
}

/// Set `w:firstLineChars="0"` and `w:hangingChars="0"` directly on list paragraphs whose
/// style inherits a character first-line indent (e.g. `FirstParagraph` -> `Body Text`).
/// Writing this on `<w:pPr>/<w:ind>` rather than `<w:lvl>` is required because Microsoft
/// Word strips `w:firstLineChars="0"` from `numbering.xml` levels when saving a document.
fn neutralize_part_list_paragraphs(
    part: &mut Element,
    affected_styles: &HashSet<String>,
    default_style: Option<&str>,
    indented_levels: &BTreeMap<String, BTreeSet<String>>,
) -> bool {
    let mut changed = false;
    part.visit_mut(&mut |paragraph| {
        if paragraph.name != "w:p" {
            return;
        }
        let Some(ppr) = paragraph.child_mut("w:pPr") else {
            return;
        };
        let Some((num_id, ilvl)) = ppr.child("w:numPr").and_then(|num_pr| {
            let num_id = num_pr.child("w:numId")?.attr("w:val")?.to_owned();
            let ilvl = num_pr
                .child("w:ilvl")
                .and_then(|n| n.attr("w:val"))
                .unwrap_or("0")
                .to_owned();
            Some((num_id, ilvl))
        }) else {
            return;
        };
        if !indented_levels
            .get(&num_id)
            .is_some_and(|levels| levels.contains(&ilvl))
        {
            return;
        }
        let style_id = ppr
            .child("w:pStyle")
            .and_then(|s| s.attr("w:val"))
            .or(default_style);
        if !style_id.is_some_and(|id| affected_styles.contains(id)) {
            return;
        }
        let ind = ppr.word("w:ind");
        for attr in ["w:firstLineChars", "w:hangingChars"] {
            if ind.attr(attr).is_none() {
                ind.set(attr, "0");
                changed = true;
            }
        }
    });
    changed
}

/// Prevent `Body Text`'s `w:firstLineChars` from overriding hanging indents on loose lists.
pub(crate) fn neutralize_inherited_indents(
    package: &mut Package,
    document: &mut Element,
    styles: &Element,
) -> Result<()> {
    if !package.entries.contains_key("word/numbering.xml") {
        return Ok(());
    }
    let (affected_styles, default_style) = char_indented_styles(styles);
    if affected_styles.is_empty() {
        return Ok(());
    }
    let numbering = package.xml("word/numbering.xml")?;
    let indented_levels = physical_indent_levels(&numbering);
    if indented_levels.is_empty() {
        return Ok(());
    }
    neutralize_part_list_paragraphs(
        document,
        &affected_styles,
        default_style.as_deref(),
        &indented_levels,
    );
    for name in ["word/footnotes.xml", "word/endnotes.xml"] {
        if package.entries.contains_key(name) {
            let mut note_part = package.xml(name)?;
            if neutralize_part_list_paragraphs(
                &mut note_part,
                &affected_styles,
                default_style.as_deref(),
                &indented_levels,
            ) {
                package.set_xml(name, &note_part);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::xml;

    #[test]
    fn loose_list_paragraphs_neutralize_inherited_body_first_line_chars() -> Result<()> {
        let styles = xml::parse(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
  <w:style w:type="paragraph" w:styleId="BodyText">
    <w:name w:val="Body Text"/><w:basedOn w:val="Normal"/>
    <w:pPr><w:ind w:firstLineChars="200"/></w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="FirstParagraph">
    <w:name w:val="First Paragraph"/><w:basedOn w:val="BodyText"/>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Compact">
    <w:name w:val="Compact"/><w:basedOn w:val="BodyText"/>
    <w:pPr><w:ind w:firstLineChars="0"/></w:pPr>
  </w:style>
</w:styles>"#,
        )?;
        let mut document = xml::parse(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:pPr><w:pStyle w:val="FirstParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="4"/></w:numPr></w:pPr></w:p>
    <w:p><w:pPr><w:pStyle w:val="Compact"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="5"/></w:numPr></w:pPr></w:p>
    <w:p><w:pPr><w:pStyle w:val="FirstParagraph"/></w:pPr></w:p>
  </w:body>
</w:document>"#,
        )?;
        let numbering = xml::parse(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="1">
    <w:lvl w:ilvl="0"><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
  </w:abstractNum>
  <w:abstractNum w:abstractNumId="2">
    <w:lvl w:ilvl="0"><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
  </w:abstractNum>
  <w:num w:numId="4"><w:abstractNumId w:val="1"/></w:num>
  <w:num w:numId="5"><w:abstractNumId w:val="2"/></w:num>
</w:numbering>"#,
        )?;

        let (affected, default_style) = char_indented_styles(&styles);
        let levels = physical_indent_levels(&numbering);
        assert!(neutralize_part_list_paragraphs(
            &mut document,
            &affected,
            default_style.as_deref(),
            &levels,
        ));

        let paragraphs: Vec<_> = document
            .child("w:body")
            .unwrap()
            .elements()
            .filter(|e| e.name == "w:p")
            .collect();
        let loose_ind = paragraphs[0].child("w:pPr").unwrap().child("w:ind").unwrap();
        assert_eq!(loose_ind.attr("w:firstLineChars"), Some("0"));
        assert_eq!(loose_ind.attr("w:hangingChars"), Some("0"));
        assert!(paragraphs[1].child("w:pPr").unwrap().child("w:ind").is_none());
        assert!(paragraphs[2].child("w:pPr").unwrap().child("w:ind").is_none());
        Ok(())
    }
}
