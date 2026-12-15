//! Share DOCX defaults and final output filters between manuscript and reply builds.

use anyhow::Result;
use papper_core::metadata::EffectiveMetadata;
use papper_core::resources::ResourcePaths;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Append metadata and image filters after the shared defaults in writer order.
pub(crate) fn append_output_filters(command: &mut Vec<OsString>, resources: &ResourcePaths) {
    for path in output_filters(resources) {
        command.extend(["--lua-filter".into(), path.into_os_string()]);
    }
}

/// Share final DOCX filter paths between conversion and runtime diagnostics.
pub(crate) fn output_filters(resources: &ResourcePaths) -> Vec<PathBuf> {
    [
        "docx/docx_directives",
        "docx/docx_footer",
        // Run after page stories are parsed so local formatting works there too.
        "shared/paragraph_format",
        "docx/docx_metadata",
        "docx/svg_embed_images",
        "docx/svg_to_png",
        "docx/image_crops",
    ]
    .into_iter()
    .map(|kind| resources.resource(format!("pandoc/filters/{kind}.lua")))
    .collect()
}

/// Supply exact header/footer Markdown through build-local files, avoiding metadata transformations.
pub(crate) fn configure_footer(
    environment: &mut BTreeMap<String, Option<String>>,
    effective: &EffectiveMetadata,
    work: &Path,
) -> Result<()> {
    for (kind, config, default_content) in [
        (
            "FOOTER",
            &effective.pmt_settings.fields().docx_footer,
            "[]{t=\"pageNum\"}",
        ),
        ("HEADER", &effective.pmt_settings.fields().docx_header, ""),
    ] {
        let path = if let Some(config) = config {
            let path = work.join(format!("{}.md", kind.to_lowercase()));
            papper_core::paths::atomic_write(
                &path,
                config
                    .content
                    .as_deref()
                    .unwrap_or(default_content)
                    .as_bytes(),
            )?;
            Some(papper_core::paths::display_path(&path))
        } else {
            None
        };
        // Explicit removal keeps inherited environment variables from activating stale content.
        environment.insert(format!("PMT_DOCX_{kind}_CONTENT_PATH"), path);
    }
    Ok(())
}

/// Prepare the same effective reference for conversion and export-only commands.
pub(crate) fn prepare_reference(
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    override_path: Option<&Path>,
    work: &Path,
) -> Result<PathBuf> {
    let reference =
        papper_document::docx::prepare_reference(resources, effective, override_path, work)?
            .unwrap_or_else(|| resources.resource("pandoc/manuscript-template/reference-doc.docx"));
    // Export-only mode does not run Pandoc, so validate even an unchanged
    // reference here rather than publishing a corrupt/non-DOCX ZIP archive.
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&reference)?)?;
    archive.by_name("word/document.xml")?;
    archive.by_name("word/styles.xml")?;
    Ok(reference)
}

/// Append the effective reference shared with export-only commands.
pub(crate) fn append_reference(
    command: &mut Vec<OsString>,
    resources: &ResourcePaths,
    effective: &EffectiveMetadata,
    override_path: Option<&Path>,
    work: &Path,
) -> Result<()> {
    let reference = prepare_reference(resources, effective, override_path, work)?;
    command.extend(["--reference-doc".into(), reference.into_os_string()]);
    Ok(())
}

/// Resolve output aliases before checking whether an export would overwrite build data.
pub(crate) fn resolved_destination(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut resolved = PathBuf::new();
    // New outputs can alias other paths through symlinked parents or `..`.
    // Resolve existing components while retaining directories yet to be created.
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                resolved.pop();
            }
            component => {
                resolved.push(component.as_os_str());
                if matches!(component, std::path::Component::Normal(_)) && resolved.exists() {
                    resolved = resolved.canonicalize()?;
                }
            }
        }
    }
    // Windows paths compare case-insensitively even when the final file does
    // not exist yet and therefore cannot be canonicalized. Strip \\?\ so
    // non-existent and canonicalized paths compare consistently.
    Ok(if cfg!(windows) {
        PathBuf::from(papper_core::paths::display_path(&resolved).to_lowercase())
    } else {
        resolved
    })
}
