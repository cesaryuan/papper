//! Declare named styles once for the Word reference and the HTML style reader.

use super::formatting::{get_style_mut, style_index};
use super::xml::{self, Element, Node};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// Supply the same names, IDs and parent links to HTML before its CSS cascade runs.
pub(crate) fn reference_xml<'a>(
    source: &'a str,
    records: &[Map<String, Value>],
) -> Result<Cow<'a, str>> {
    if !records
        .iter()
        .any(|r| r.contains_key("type") || r.contains_key("basedOn"))
    {
        return Ok(Cow::Borrowed(source));
    }
    let mut styles = xml::parse(source.as_bytes())?;
    declare(
        &mut styles,
        records
            .iter()
            .filter_map(|r| Some((r.get("style_name")?.as_str()?, r))),
    )?;
    Ok(Cow::Owned(String::from_utf8(styles.bytes())?))
}

/// Find a named style with the same localized lookup used for typography overrides.
fn lookup<'a>(styles: &'a Element, name: &str) -> Option<&'a Element> {
    match &styles.children[style_index(styles, name)?] {
        Node::Element(style) => Some(style),
        _ => None,
    }
}

/// Match auto-generated `Imported <n>` styles created during DOCX conversion.
fn is_imported_style(name: &str) -> bool {
    name.strip_prefix("Imported ")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

/// Create only explicitly typed styles, then resolve parent links in any declaration order.
pub(super) fn declare<'a>(
    styles: &mut Element,
    records: impl Iterator<Item = (&'a str, &'a Map<String, Value>)>,
) -> Result<()> {
    let records: Vec<_> = records.collect();
    // An ID must not shadow a later declaration or make an unknown parent look valid.
    let reserved: HashSet<_> = records
        .iter()
        .flat_map(|(name, record)| {
            [Some(*name), record.get("basedOn").and_then(Value::as_str)]
                .into_iter()
                .flatten()
                .map(str::to_ascii_lowercase)
        })
        .collect();
    let mut links = Vec::new();
    let mut serial = 0;
    for (name, record) in records {
        let kind = record.get("type").and_then(Value::as_str);
        let parent = record.get("basedOn").and_then(Value::as_str);
        if let Some(kind) = kind {
            if let Some(existing) = lookup(styles, name) {
                ensure!(
                    existing.attr("w:type") == Some(kind),
                    "docxStyle.{name}.type conflicts with the existing style type"
                );
            } else {
                // Internal IDs are independent of punctuation, spaces and localized display names.
                let id = loop {
                    serial += 1;
                    let candidate = format!("PapperStyle{serial}");
                    if !reserved.contains(&candidate.to_ascii_lowercase())
                        && lookup(styles, &candidate).is_none()
                    {
                        break candidate;
                    }
                };
                let mut style = Element::with_attrs(
                    "w:style",
                    &[("w:type", kind), ("w:customStyle", "1"), ("w:styleId", &id)],
                );
                style.word("w:name").set("w:val", name);
                if parent.is_none()
                    && let Some(base) = styles
                        .elements()
                        .find(|s| {
                            s.attr("w:type") == Some(kind)
                                && matches!(s.attr("w:default"), Some("1" | "true" | "on"))
                        })
                        .and_then(|s| s.attr("w:styleId"))
                {
                    style.word("w:basedOn").set("w:val", base);
                }
                if is_imported_style(name) {
                    // Keep auto-generated conversion styles out of Word's Styles Gallery and default list.
                    style.word("w:uiPriority").set("w:val", "99");
                    style.word("w:semiHidden");
                } else {
                    style.word("w:qFormat");
                }
                styles.push(style);
            }
        }
        if let Some(parent) = parent {
            links.push((name, parent));
        }
    }
    if links.is_empty() {
        return Ok(());
    }
    let mut changed = Vec::new();
    for (name, parent) in links {
        // An untyped misspelling retains the existing missing-style warning.
        let Some(child) = lookup(styles, name) else {
            continue;
        };
        let base = lookup(styles, parent).with_context(|| {
            format!("docxStyle.{name}.basedOn references unknown style '{parent}'")
        })?;
        ensure!(
            base.attr("w:type") == child.attr("w:type"),
            "docxStyle.{name}.basedOn must refer to the same style type as '{name}'"
        );
        let id = base
            .attr("w:styleId")
            .context("Parent style has no ID")?
            .to_owned();
        changed.push((
            name,
            child
                .attr("w:styleId")
                .context("Style has no ID")?
                .to_owned(),
        ));
        get_style_mut(styles, name)
            .context("Missing child style")?
            .word("w:basedOn")
            .set("w:val", id);
    }
    // Ignore unrelated legacy cycles but reject any chain a declaration would introduce.
    let parents: HashMap<_, _> = styles
        .elements()
        .filter_map(|style| {
            Some((
                style.attr("w:styleId")?,
                style.child("w:basedOn")?.attr("w:val")?,
            ))
        })
        .collect();
    for (name, id) in changed {
        let mut visited = HashSet::new();
        let mut current = id.as_str();
        while let Some(&parent) = parents.get(current) {
            ensure!(
                visited.insert(current),
                "docxStyle.{name}.basedOn creates an inheritance cycle"
            );
            current = parent;
        }
    }
    Ok(())
}
