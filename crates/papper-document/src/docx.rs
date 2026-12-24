//! Prepare DOCX metadata and edit Word packages without a Python runtime.

mod borders;
mod captions;
mod directives;
mod footer;
mod formatting;
mod image_crops;
mod lists;
mod mathtype;
pub(crate) mod named_styles;
mod native;
mod note_marks;
mod ole;
mod package;
mod paragraph_format;
mod reference_import;
mod syntax;
mod tables;
mod xml;

use anyhow::{Context, Result, bail};
use package::Package;
use papper_core::metadata::{EffectiveMetadata, LineNumberMode, is_chinese_language};
use papper_core::resources::ResourcePaths;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub use image_crops::prepare_image_crops;
pub use mathtype::{
    MathTypeConversionResult, check_mathtype_available, convert_marked_docx,
    convert_marked_docx_with_work_dir,
};
pub use reference_import::export_reference_styles;

/// Control manuscript/reply formatting without changing shared metadata state.
#[derive(Clone, Debug, Default)]
pub struct DocxPostprocessOptions {
    pub reply_style_formatting: bool,
    pub native_crossrefs: bool,
}

/// Supply optional equation conversion and explicitly requested inspection artifacts.
pub struct DocxMathTypeOptions<'a> {
    pub resources: &'a ResourcePaths,
    pub project_dir: &'a Path,
    pub work_dir: Option<&'a Path>,
    pub marked_output: Option<&'a Path>,
}

/// East Asian compatibility flags written by Chinese Word by default, ordered before compatSetting.
const EAST_ASIAN_COMPAT_FLAGS: [&str; 7] = [
    "w:spaceForUL",
    "w:balanceSingleByteDoubleByteWidth",
    "w:doNotLeaveBackslashAlone",
    "w:ulTrailSpace",
    "w:doNotExpandShiftReturn",
    "w:adjustLineHeightInTable",
    "w:useFELayout",
];

/// Align default East Asian compat flags and punctuation compression with Word's locale defaults.
fn apply_word_compat_defaults(
    package: &mut Package,
    effective: &EffectiveMetadata,
) -> Result<bool> {
    let is_chinese = effective
        .pandoc_metadata
        .get("lang")
        .is_some_and(is_chinese_language);
    let balance = effective
        .pmt_settings
        .fields()
        .docx_balance_character_widths
        .unwrap_or(is_chinese);
    let target_spacing = if is_chinese {
        "compressPunctuation"
    } else {
        "doNotCompress"
    };
    let desired_flags: Vec<&str> = EAST_ASIAN_COMPAT_FLAGS
        .iter()
        .copied()
        .filter(|&flag| {
            if flag == "w:balanceSingleByteDoubleByteWidth" {
                balance
            } else {
                is_chinese
            }
        })
        .collect();

    let mut settings = package.xml("word/settings.xml")?;
    let mut changed = false;

    if let Some(spacing) = settings.child_mut("w:characterSpacingControl") {
        if spacing.attr("w:val") != Some(target_spacing) {
            spacing.set("w:val", target_spacing);
            changed = true;
        }
    } else {
        let mut spacing = xml::Element::new("w:characterSpacingControl");
        spacing.set("w:val", target_spacing);
        // Keep characterSpacingControl before compat when absent from a custom reference DOCX.
        let index = settings
            .children
            .iter()
            .position(|node| matches!(node, xml::Node::Element(el) if el.name == "w:compat"))
            .unwrap_or(settings.children.len());
        settings.children.insert(index, xml::Node::Element(spacing));
        changed = true;
    }

    let has_existing_flags = settings.child("w:compat").is_some_and(|compat| {
        compat
            .elements()
            .any(|el| EAST_ASIAN_COMPAT_FLAGS.contains(&el.name.as_str()))
    });
    if has_existing_flags || !desired_flags.is_empty() {
        let compat = settings.word("w:compat");
        let already_matches = {
            let mut existing = compat
                .elements()
                .filter(|el| EAST_ASIAN_COMPAT_FLAGS.contains(&el.name.as_str()));
            desired_flags.iter().all(|&flag| {
                existing
                    .next()
                    .is_some_and(|el| el.name == flag && el.attrs.is_empty())
            }) && existing.next().is_none()
        };
        if !already_matches {
            for flag in EAST_ASIAN_COMPAT_FLAGS {
                compat.remove(flag);
            }
            // Compatibility flags precede the version-specific compatSetting entries.
            for (index, flag) in desired_flags.iter().enumerate() {
                compat
                    .children
                    .insert(index, xml::Node::Element(xml::Element::new(flag)));
            }
            changed = true;
        }
    }

    if changed {
        package.set_xml("word/settings.xml", &settings);
    }
    Ok(changed)
}

/// Format and inject equations in one package, then publish the complete DOCX atomically.
pub fn finalize_docx(
    input: &Path,
    output: &Path,
    effective: &EffectiveMetadata,
    postprocess: Option<&DocxPostprocessOptions>,
    equations: Option<&DocxMathTypeOptions<'_>>,
) -> Result<()> {
    let mut package = Package::open(input)?;
    let visio_changed = ole::embed_visio(&mut package, input)?;
    let compat_changed = apply_word_compat_defaults(&mut package, effective)?;
    let custom_properties_changed = package.normalize_custom_properties()?;
    let (changed, equation_terms_tables) = if let Some(options) = postprocess {
        let equation_terms_tables = postprocess_package(&mut package, effective, options)?;
        // Previously the intermediate save normalized these parts before
        // MathType read them. Preserve that order without recompressing media.
        package.normalize()?;
        (true, equation_terms_tables)
    } else {
        (
            finalize_package_content(&mut package, effective)?,
            std::collections::BTreeSet::new(),
        )
    };
    let changed = changed || custom_properties_changed || visio_changed || compat_changed;
    let report = if let Some(options) = equations {
        if let Some(marked) = options.marked_output {
            // Explicit inspection keeps the pre-conversion DOCX; ordinary
            // builds never write this additional archive.
            if changed {
                package.save_preserving(marked)?;
            } else {
                papper_core::paths::atomic_write(marked, &std::fs::read(input)?)?;
            }
        }
        let report = mathtype::convert_package(
            &mut package,
            options.resources,
            effective,
            options.project_dir,
            options.work_dir,
        )?;
        // Re-measure equation-terms symbol columns using the exact rendered MathType WMF widths.
        if !equation_terms_tables.is_empty() && report.total > 0 {
            let mut document = package.xml("word/document.xml")?;
            let styles = package.xml("word/styles.xml")?;
            tables::resize_equation_terms(&mut document, &styles, &equation_terms_tables);
            package.set_xml("word/document.xml", &document);
        }
        Some(report)
    } else {
        None
    };
    if changed || report.as_ref().is_some_and(|report| report.total > 0) {
        package.save_preserving(output)?;
    } else if input != output {
        papper_core::paths::atomic_write(output, &std::fs::read(input)?)?;
    }
    if let Some(report) = report {
        mathtype::log_conversion(&report);
    }
    Ok(())
}

/// Identify auto-generated Word bibliography fields whose rendered list is exported to .bib.
fn is_bibliography_field(instruction: &str) -> bool {
    let mut tokens = instruction.split_whitespace();
    let Some(first) = tokens.next() else {
        return false;
    };
    if first.eq_ignore_ascii_case("BIBLIOGRAPHY") {
        return true;
    }
    if first.eq_ignore_ascii_case("ADDIN") {
        let Some(second) = tokens.next() else {
            return false;
        };
        let upper = second.to_ascii_uppercase();
        return upper.starts_with("ZOTERO_BIBL")
            || upper.starts_with("EN.REFLIST")
            || upper.starts_with("MENDEL_BIBL")
            || upper == "CSL_BIBLIOGRAPHY"
            || tokens.any(|token| token.eq_ignore_ascii_case("CSL_BIBLIOGRAPHY"));
    }
    false
}

/// Count authored alphanumeric and Han characters while skipping generated bibliography fields.
fn count_authored_text(
    node: roxmltree::Node<'_, '_>,
    han: &regex::Regex,
    field_stack: &mut Vec<(String, bool)>,
    chinese: &mut u64,
    total: &mut u64,
) {
    const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    if node.has_tag_name((WORD_NS, "fldSimple")) {
        if node
            .attribute((WORD_NS, "instr"))
            .is_some_and(is_bibliography_field)
        {
            return;
        }
    } else if node.has_tag_name((WORD_NS, "fldChar")) {
        match node.attribute((WORD_NS, "fldCharType")) {
            Some("begin") => field_stack.push((String::new(), false)),
            Some("separate") => {
                if let Some((_, separated)) = field_stack.last_mut() {
                    *separated = true;
                }
            }
            Some("end") => {
                field_stack.pop();
            }
            _ => {}
        }
        return;
    } else if node.has_tag_name((WORD_NS, "instrText")) {
        if let Some((instruction, false)) = field_stack.last_mut()
            && let Some(text) = node.text()
        {
            instruction.push_str(text);
        }
        return;
    } else if node.has_tag_name((WORD_NS, "t")) {
        // Generated bibliography fields (Zotero/EndNote/Word) contain mostly English
        // references that are exported to .bib rather than authored manuscript prose.
        let in_bibliography = field_stack
            .iter()
            .any(|(instruction, separated)| *separated && is_bibliography_field(instruction));
        if !in_bibliography {
            let text = node.text().unwrap_or_default();
            *total += text.chars().filter(|c| c.is_alphanumeric()).count() as u64;
            *chinese += han
                .find_iter(text)
                .filter(|matched| matched.as_str().chars().all(char::is_alphanumeric))
                .count() as u64;
        }
        return;
    }
    for child in node.children() {
        count_authored_text(child, han, field_stack, chinese, total);
    }
}

/// Measure Han characters among letters and numbers in DOCX body and note text.
pub fn chinese_character_ratio(input: &Path) -> Result<f64> {
    use std::io::Read;

    let mut archive = zip::ZipArchive::new(std::fs::File::open(input)?)?;
    let han = regex::Regex::new(r"\p{Han}")?;
    let mut chinese = 0_u64;
    let mut total = 0_u64;
    for name in [
        "word/document.xml",
        "word/footnotes.xml",
        "word/endnotes.xml",
    ] {
        let mut part = match archive.by_name(name) {
            Ok(part) => part,
            Err(zip::result::ZipError::FileNotFound) if name != "word/document.xml" => continue,
            Err(error) => return Err(error.into()),
        };
        let mut text = String::new();
        part.read_to_string(&mut text)?;
        let document = roxmltree::Document::parse(&text)
            .with_context(|| format!("Cannot parse DOCX part {name}"))?;
        let mut field_stack = Vec::new();
        count_authored_text(
            document.root_element(),
            &han,
            &mut field_stack,
            &mut chinese,
            &mut total,
        );
    }
    // Empty and picture-only documents have no evidence of a Chinese language.
    Ok(if total == 0 {
        0.0
    } else {
        chinese as f64 / total as f64
    })
}

/// Apply Chinese-only line-number defaults to a cloned effective configuration.
pub fn prepare_docx_metadata(effective: &EffectiveMetadata) -> Result<EffectiveMetadata> {
    let mut prepared = effective.clone();
    if effective
        .pandoc_metadata
        .get("lang")
        .is_some_and(is_chinese_language)
        && !effective.pmt_settings.was_provided("docxShowLineNumbers")
    {
        prepared
            .pmt_settings
            .set_line_numbers(LineNumberMode::Enabled(false));
    }
    Ok(prepared)
}

/// Prepare reference styles and page geometry before Pandoc sizes images and tables.
pub fn prepare_reference(
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    override_path: Option<&Path>,
    work_dir: &Path,
) -> Result<Option<PathBuf>> {
    let settings = &effective.pmt_settings;
    let page_width = settings
        .fields()
        .docx_page_width
        .as_ref()
        .map(formatting::configured_length_twips)
        .transpose()
        .context("Invalid docxPageWidth")?;
    if page_width.is_some_and(|width| !(1..=31680).contains(&width)) {
        bail!("docxPageWidth must be positive and at most 22 inches");
    }
    let margins = settings
        .fields()
        .docx_page_margins
        .as_ref()
        .filter(|margins| !margins.is_empty());
    let has_styles = settings
        .fields()
        .docx_style
        .as_ref()
        .is_some_and(|styles| styles.iter().next().is_some());
    // Retaining reference margins must not skip an explicit paper width or text styles.
    if margins.is_none() && page_width.is_none() && !has_styles {
        return Ok(override_path.map(Path::to_path_buf));
    }
    let bundled = resources
        .root
        .join("pandoc/manuscript-template/reference-doc.docx");
    let source = override_path.unwrap_or(&bundled);
    let mut package = Package::open(source)?;
    if has_styles {
        let mut styles = package.xml("word/styles.xml")?;
        formatting::apply_styles(&mut styles, settings)?;
        package.set_xml("word/styles.xml", &styles);
    }
    if margins.is_some() || page_width.is_some() {
        let mut document = package.xml("word/document.xml")?;
        let mut parsed = Vec::new();
        for (side, aliases) in [
            ("top", vec!["top"]),
            ("bottom", vec!["bottom"]),
            ("left", vec!["left", "inside"]),
            ("right", vec!["right", "outside"]),
        ] {
            if let Some(value) =
                margins.and_then(|m| aliases.iter().find_map(|alias| m.get(*alias)))
            {
                let amount = formatting::configured_length_twips(value)?;
                if amount < 0 {
                    bail!("docxPageMargins.{side} must be greater than or equal to 0");
                }
                parsed.push((format!("w:{side}"), amount));
            }
        }
        let mut no_text_area = false;
        document.visit_mut(&mut |element| {
            if element.name == "w:sectPr" {
                if !parsed.is_empty() {
                    let margins = element.word("w:pgMar");
                    for (name, amount) in &parsed {
                        margins.set(name, amount);
                    }
                }
                if let Some(width) = page_width {
                    let size = element.word("w:pgSz");
                    size.set("w:w", width);
                    // A printer's named paper size can conflict with the custom width.
                    size.attrs.remove("w:code");
                    if let Some(margins) = element.child("w:pgMar") {
                        let reserved: i64 = ["w:left", "w:right"]
                            .iter()
                            .filter_map(|side| margins.attr(side)?.parse::<i64>().ok())
                            .sum();
                        no_text_area |= width <= reserved;
                    }
                }
            }
        });
        if no_text_area {
            bail!("docxPageWidth must exceed the sum of the left and right margins");
        }
        package.set_xml("word/document.xml", &document);
    }
    let target = work_dir.join("reference.docx");
    package.save(&target)?;
    Ok(Some(target))
}

/// Derive the existing crossref equation templates for native Word or MathType layout.
pub fn derive_docx_pandoc_metadata(
    effective: &EffectiveMetadata,
    use_mathtype: bool,
) -> Result<Map<String, Value>> {
    let mut metadata = effective.pandoc_metadata.clone();
    metadata.insert("tableEqns".into(), json!(true));
    if use_mathtype {
        // Inline XML supplies tab characters only. Para Equation derives the
        // stops from the final section width without injecting a second pPr.
        metadata.insert(
            "eqnBlockTemplate".into(),
            json!("`<w:r><w:tab /></w:r>`{=openxml}$$t$$`<w:r><w:tab /></w:r>`{=openxml}$$nmi$$"),
        );
        metadata.insert("eqnBlockInlineMath".into(), json!(true));
    } else {
        metadata.insert("eqnBlockTemplate".into(), json!("+:------+:--------------------------------------------------:+--------:+\n|       | $$t$$                                              | $$nmi$$ |\n+-------+----------------------------------------------------+---------+\n"));
        metadata.remove("eqnBlockInlineMath");
    }
    Ok(metadata)
}

/// Reproduce the ordered document pipeline and atomically preserve complete OPC data.
pub fn postprocess_docx(
    input: &Path,
    output: &Path,
    effective: &EffectiveMetadata,
    options: &DocxPostprocessOptions,
) -> Result<()> {
    finalize_docx(input, output, effective, Some(options), None)
        .with_context(|| format!("DOCX post-processing failed: {}", output.display()))
}

/// Apply the ordered formatting pipeline to an open package without publishing intermediate media.
fn postprocess_package(
    package: &mut Package,
    effective: &EffectiveMetadata,
    options: &DocxPostprocessOptions,
) -> Result<std::collections::BTreeSet<usize>> {
    let mut document = package.xml("word/document.xml")?;
    let mut styles = package.xml("word/styles.xml")?;
    footer::apply(package, &mut document, &styles, &effective.pmt_settings)?;
    formatting::apply_line_numbers(&mut document, &effective.pmt_settings)?;
    directives::apply(package, &mut document, &mut styles)?;
    note_marks::apply(package, &mut document)?;
    if options.native_crossrefs {
        native::finalize(package, &mut document, &mut styles)?;
    }
    lists::bracketed(package, &mut document, &mut styles)?;
    lists::neutralize_inherited_indents(package, &mut document, &styles)?;
    tables::convert_table_text_styles(&mut document, &styles);
    tables::equation_metadata(&mut document);
    // Unwrap Pandoc's 1x1 FigureTable around TableSubfigure before table_metadata indexes tables.
    tables::normalize_subfigure_tables(&mut document);
    let equation_terms_tables = tables::table_metadata(&mut document, &styles)?;
    captions::keep_groups(&mut document, &styles);
    tables::format_equations(&mut document, &mut styles)?;
    formatting::apply_para_equation(&mut document, &mut styles)?;
    if options.reply_style_formatting {
        formatting::apply_reply_style(&mut document, &mut styles);
    }
    directives::index_captions(&mut document, &mut styles)?;
    paragraph_format::apply(package, &mut document, &styles)?;
    captions::tighten_english_spacing(&mut document, &styles);
    image_crops::finalize(package, &mut document)?;
    syntax::annotate(package, &mut document)?;
    package.set_xml("word/document.xml", &document);
    package.set_xml("word/styles.xml", &styles);
    Ok(equation_terms_tables)
}

/// Finalize generated header/footer content and note marks even when optional formatting is disabled.
pub fn finalize_output_content(
    input: &Path,
    output: &Path,
    effective: &EffectiveMetadata,
) -> Result<()> {
    finalize_docx(input, output, effective, None, None)
}

/// Finalize mandatory story and note content, reporting whether publication needs a new archive.
fn finalize_package_content(package: &mut Package, effective: &EffectiveMetadata) -> Result<bool> {
    let mut document = package.xml("word/document.xml")?;
    let mut styles = package.xml("word/styles.xml")?;
    if effective.pmt_settings.fields().docx_footer.is_some()
        || effective.pmt_settings.fields().docx_header.is_some()
    {
        footer::apply(package, &mut document, &styles, &effective.pmt_settings)?;
    }
    let directives_changed = directives::apply(package, &mut document, &mut styles)?;
    let captions_changed = directives::index_captions(&mut document, &mut styles)?;
    let paragraph_format_changed = paragraph_format::apply(package, &mut document, &styles)?;
    let caption_spacing_changed = captions::tighten_english_spacing(&mut document, &styles);
    let image_crops_changed = image_crops::finalize(package, &mut document)?;
    let warnings_stripped = syntax::strip_warnings(&mut document);
    if note_marks::apply(package, &mut document)?
        || directives_changed
        || captions_changed
        || paragraph_format_changed
        || caption_spacing_changed
        || image_crops_changed
        || warnings_stripped
        || effective.pmt_settings.fields().docx_footer.is_some()
        || effective.pmt_settings.fields().docx_header.is_some()
    {
        package.set_xml("word/document.xml", &document);
        package.set_xml("word/styles.xml", &styles);
        Ok(true)
    } else {
        Ok(false)
    }
}
