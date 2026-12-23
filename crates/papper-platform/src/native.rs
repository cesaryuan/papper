//! Safe, directly linked Rust equation conversion and DOCX equation extraction.

use anyhow::{Context, Result};
pub use latex2wmf::{FormulaStyle, MathFontSelection, SvgBackend, WmfPreview, WmfRenderOptions};
pub use mathtype_rust::{
    ConversionProfile, EquationPayload, TranslationStatus, is_translation_placeholder,
    trim_latex_whitespace,
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::panic::UnwindSafe;
use std::path::{Path, PathBuf};

/// Build-time identity of equation code, embedded resources, dependency lock, and target.
pub const EQUATION_ENGINE_FINGERPRINT: &str = env!("PAPPER_EQUATION_ENGINE_FINGERPRINT");

/// Preserve per-equation fallback when an upstream renderer panics, as the old C ABI did.
fn conversion_result<T>(operation: impl FnOnce() -> Result<T, String> + UnwindSafe) -> Result<T> {
    std::panic::catch_unwind(operation)
        .map_err(|_| anyhow::anyhow!("Equation converter panicked"))?
        .map_err(anyhow::Error::msg)
}

/// Generate owned OLE/MTEF artifacts without JSON envelopes or allocator-sharing FFI.
pub fn encode_latex(latex: &str, preferences: Option<&Path>) -> Result<EquationPayload> {
    encode_latex_with_profile(latex, preferences, ConversionProfile::MathTypeCompatible)
}

/// Select package mappings independently of the installed MathType comparison path.
pub fn encode_latex_with_profile(
    latex: &str,
    preferences: Option<&Path>,
    profile: ConversionProfile,
) -> Result<EquationPayload> {
    conversion_result(|| mathtype_rust::encode_latex_with_profile(latex, preferences, profile))
}

/// Recover validated MTEF directly from a generated or cached OLE artifact.
pub fn mtef_from_ole(ole: &[u8]) -> Result<Vec<u8>> {
    conversion_result(|| mathtype_rust::mtef_from_ole(ole))
}

/// Render a typed preview directly in process while retaining upstream error recovery.
pub fn render_wmf(
    latex: &str,
    options: WmfRenderOptions,
    math_font: MathFontSelection<'_>,
) -> Result<WmfPreview> {
    conversion_result(|| latex2wmf::render_latex_to_wmf_with_fonts(latex, options, math_font))
}

/// Adjust left and right transparent margins of a flattened-path placeable WMF.
pub fn adjust_wmf_horizontal_padding(
    wmf: &[u8],
    left_pt: f64,
    right_pt: f64,
) -> Result<Vec<u8>> {
    conversion_result(|| latex2wmf::adjust_wmf_horizontal_padding(wmf, left_pt, right_pt))
}

/// Adjust top and bottom transparent margins of a flattened-path placeable WMF.
pub fn adjust_wmf_vertical_padding(
    wmf: &[u8],
    top_pt: f64,
    bottom_pt: f64,
) -> Result<Vec<u8>> {
    conversion_result(|| latex2wmf::adjust_wmf_vertical_padding(wmf, top_pt, bottom_pt))
}

/// Recover source TeX from OLE, then retain structural fallback for source-free equations.
pub fn ole_to_latex(ole: &[u8]) -> Result<String> {
    conversion_result(|| mathtype_rust::decode_ole(ole, mathtype_rust::DecodeMode::Auto))
}

/// Decode MTEF with structural-first freshness checks and return the full report.
fn decode_imported_mtef_report(data: &[u8]) -> Result<mathtype_rust::DecodeReport, String> {
    mathtype_rust::decode_mtef_report(
        data,
        mathtype_rust::DecodeMode::StructuralFirst,
        mathtype_rust::LatexOutputProfile::Faithful,
    )
    .map_err(|err| err.to_string())
}

/// A stale source comment must never replace a visibly edited Word equation.
pub fn decode_imported_mtef(data: &[u8]) -> Result<String, String> {
    decode_imported_mtef_report(data)?
        .into_verified()
        .map(|eq| eq.latex)
}

/// Import visible OLE records or let the caller retain the preview.
fn decode_imported_ole_report(ole: &[u8]) -> Result<mathtype_rust::DecodeReport> {
    conversion_result(|| decode_imported_mtef_report(&mathtype_rust::mtef_from_ole(ole)?))
}

/// Apply the same freshness policy to MTEF stored in WMF comments.
fn decode_imported_wmf_report(wmf: &[u8]) -> Result<Option<mathtype_rust::DecodeReport>> {
    conversion_result(|| {
        mathtype_rust::mtef_from_wmf(wmf)?
            .as_deref()
            .map(decode_imported_mtef_report)
            .transpose()
    })
}

/// Aggregate MathType import diagnostics per document so repeated notices never drown real warnings.
#[derive(Default)]
struct ImportDiagnosticSummary {
    size_preferences_equations: usize,
    substantive_equations: usize,
    substantive_counts: BTreeMap<mathtype_rust::DecodeIssue, usize>,
}

impl ImportDiagnosticSummary {
    /// Record every distinct issue on one successfully decoded equation.
    fn record(&mut self, diagnostics: &[mathtype_rust::DecodeDiagnostic]) {
        if diagnostics.is_empty() {
            return;
        }
        let issues: BTreeSet<_> = diagnostics.iter().map(|d| d.issue).collect();
        if issues.contains(&mathtype_rust::DecodeIssue::SizePreferences) {
            self.size_preferences_equations += 1;
        }
        let mut has_substantive = false;
        for issue in issues {
            if issue == mathtype_rust::DecodeIssue::SizePreferences {
                continue;
            }
            has_substantive = true;
            *self.substantive_counts.entry(issue).or_default() += 1;
        }
        if has_substantive {
            self.substantive_equations += 1;
        }
    }

    /// Emit concise per-document summaries separating substantive losses from global size preferences.
    fn emit(&self, document: &Path) {
        if self.substantive_equations > 0 {
            let breakdown = self
                .substantive_counts
                .iter()
                .map(|(issue, count)| format!("{issue:?} ({count})"))
                .collect::<Vec<_>>()
                .join(", ");
            eprintln!(
                "[WARN] MathType import normalized {} equation(s) in {}: {breakdown}",
                self.substantive_equations,
                document.display()
            );
        }
        if self.size_preferences_equations > 0 {
            eprintln!(
                "[INFO] MathType import omitted non-default size preferences on {} equation(s) in {} (controlled by style.yml on rebuild)",
                self.size_preferences_equations,
                document.display()
            );
        }
    }
}

/// Format small content digests used by cache keys and the Lua equation map.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(DIGITS[(byte >> 4) as usize] as char);
        result.push(DIGITS[(byte & 15) as usize] as char);
    }
    result
}

/// Resolve OPC relationship paths within an archive without directory traversal.
fn relationship_path(base: &str, target: &str) -> Option<String> {
    let target = target.replace('\\', "/");
    let joined = if target.starts_with('/') {
        target.trim_start_matches('/').to_string()
    } else {
        format!("{base}/{target}")
    };
    let mut segments = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => (),
            ".." => {
                segments.pop()?;
            }
            segment => segments.push(segment),
        }
    }
    Some(segments.join("/"))
}

/// Read OLE objects referenced as equations, preserving unrelated embedded attachments.
pub fn mathtype_objects(docx: &Path) -> Result<Vec<Vec<u8>>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(docx)?)?;
    let mut parts: Vec<_> = archive
        .file_names()
        .filter(|name| {
            name.starts_with("word/") && name.ends_with(".xml") && !name.contains("/_rels/")
        })
        .map(str::to_string)
        .collect();
    parts.sort();
    let mut result = Vec::new();
    for part in parts {
        let mut xml = String::new();
        archive.by_name(&part)?.read_to_string(&mut xml)?;
        let document = roxmltree::Document::parse(&xml)?;
        let ids: Vec<_> = document
            .descendants()
            .filter(|node| {
                node.has_tag_name(("urn:schemas-microsoft-com:office:office", "OLEObject"))
            })
            .filter(|node| {
                node.attribute("ProgID").is_some_and(|program| {
                    program.starts_with("Equation.") || program.contains("MathType")
                })
            })
            .filter_map(|node| {
                node.attribute((
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "id",
                ))
            })
            .map(str::to_string)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let (folder, filename) = part.rsplit_once('/').context("Invalid DOCX XML part")?;
        let mut rels_xml = String::new();
        let Ok(mut rels) = archive.by_name(&format!("{folder}/_rels/{filename}.rels")) else {
            continue;
        };
        rels.read_to_string(&mut rels_xml)?;
        drop(rels);
        let rels = roxmltree::Document::parse(&rels_xml)?;
        for id in ids {
            let target = rels
                .descendants()
                .find(|node| {
                    node.attribute("Id") == Some(id.as_str())
                        && node
                            .attribute("Type")
                            .is_some_and(|kind| kind.ends_with("/oleObject"))
                        && node.attribute("TargetMode") != Some("External")
                })
                .and_then(|node| node.attribute("Target"));
            if let Some(path) = target.and_then(|target| relationship_path(folder, target))
                && let Ok(mut object) = archive.by_name(&path)
            {
                let mut bytes = Vec::new();
                object.read_to_end(&mut bytes)?;
                result.push(bytes);
            }
        }
    }
    Ok(result)
}

/// Decode unique OLE and MTEF-bearing WMF equations, retaining unsupported previews.
pub fn decode_documents(documents: &[PathBuf]) -> Result<BTreeMap<String, Value>> {
    let mut result = BTreeMap::new();
    for document in documents {
        let mut summary = ImportDiagnosticSummary::default();
        for ole in mathtype_objects(document)? {
            let key = hex(&Sha1::digest(&ole));
            if result.contains_key(&key) {
                continue;
            }
            let value = match decode_imported_ole_report(&ole)
                .and_then(|report| {
                    let diagnostics = report.diagnostics.clone();
                    report
                        .into_verified()
                        .map(|eq| (eq.latex, diagnostics))
                        .map_err(anyhow::Error::msg)
                }) {
                Ok((latex, diagnostics)) => {
                    summary.record(&diagnostics);
                    json!(latex)
                }
                Err(error) => {
                    eprintln!(
                        "[WARN] Could not decode equation {key} in {}: {error}",
                        document.display()
                    );
                    json!(false)
                }
            };
            result.insert(key, value);
        }
        let mut archive = zip::ZipArchive::new(std::fs::File::open(document)?)?;
        let mut media: Vec<_> = archive
            .file_names()
            .filter(|name| {
                name.starts_with("word/media/") && name.to_ascii_lowercase().ends_with(".wmf")
            })
            .map(str::to_string)
            .collect();
        media.sort();
        for part in media {
            let mut wmf = Vec::new();
            archive.by_name(&part)?.read_to_end(&mut wmf)?;
            let key = hex(&Sha1::digest(&wmf));
            if result.contains_key(&key) {
                continue;
            }
            let decoded = decode_imported_wmf_report(&wmf).and_then(|report| {
                report
                    .map(|report| {
                        let diagnostics = report.diagnostics.clone();
                        report
                            .into_verified()
                            .map(|eq| (eq.latex, diagnostics))
                            .map_err(anyhow::Error::msg)
                    })
                    .transpose()
            });
            let value = match decoded {
                Ok(Some((latex, diagnostics))) => {
                    summary.record(&diagnostics);
                    json!(latex)
                }
                Ok(None) => continue,
                Err(error) => {
                    eprintln!(
                        "[WARN] Could not decode WMF {part} in {}: {error}",
                        document.display()
                    );
                    json!(false)
                }
            };
            result.insert(key, value);
        }
        summary.emit(document);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Import visible OLE records for unit tests using the same freshness check.
    fn decode_imported_ole(ole: &[u8]) -> Result<String> {
        decode_imported_ole_report(ole)?
            .into_verified()
            .map(|eq| eq.latex)
            .map_err(anyhow::Error::msg)
    }

    /// A control space in the editable object must survive even if a preview engine trims it.
    #[test]
    fn trailing_control_space_survives_encoding() -> Result<()> {
        for latex in ["x\\ ", "$x\\ $", "$$x\\ $$", "  x\\   \r\n"] {
            let encoded = encode_latex(latex, None)?;
            assert_eq!(ole_to_latex(&encoded.ole)?, "x\\ ");
        }
        assert!(
            encode_latex("x\\", None).is_err(),
            "a genuinely dangling slash must still fail"
        );
        Ok(())
    }

    /// Imported DOCX equations must trust the MTEF tree when a TeX comment is stale.
    #[test]
    fn imported_ole_prefers_mtef_structure_over_stale_tex_comment() -> Result<()> {
        let mut ole = encode_latex("E(t)", None)?.ole;
        let marker = b"TeX Input Language\0";
        let start = ole
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("encoded OLE should contain TeX Input Language record")
            + marker.len();
        assert_eq!(&ole[start..start + 4], b"E(t)");
        // Simulate MathType leaving stale TeX metadata after visual editing.
        ole[start..start + 4].copy_from_slice(b"a+bc");
        assert_eq!(ole_to_latex(&ole)?, "a+bc");
        let imported = decode_imported_ole(&ole)?;
        assert_eq!(imported.trim_matches('$'), "E(t)");
        Ok(())
    }

    /// The document importer must keep the original preview if only stale TeX remains readable.
    #[test]
    fn unknown_visual_edit_blocks_automatic_source_substitution() -> Result<()> {
        let mut ole = encode_latex(r"\acute{x}+y", None)?.ole;
        let pos = ole.windows(5).position(|v| v == [3, 0, 23, 32, 0]).unwrap();
        ole[pos + 2] = 99;
        assert_eq!(ole_to_latex(&ole)?, r"\acute{x}+y");
        assert!(decode_imported_ole(&ole).is_err());
        Ok(())
    }
}
