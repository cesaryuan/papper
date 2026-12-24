//! Coordinate native commands using shared metadata, document and engine modules.

use anyhow::{Context, Result, bail};
use papper_core::metadata::{
    ConversionMethod, MetadataOptions, load_effective_metadata_text, markdown_without_yaml_header,
    reply_manuscript_text, write_pandoc_metadata,
};
use papper_core::paths::{
    atomic_write, canonical_project, display_path, pandoc_path, project_state_dir,
};
use papper_core::resources::ResourcePaths;
use papper_engine::{PandocCli, discover_engine};
use papper_server::{HtmlBuildRequest, build_html};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{BuildArgs, BuildTarget, CleanArgs, CliCommand, InitArgs};

/// Dispatch to native implementations, loading resources only when a command needs them.
pub fn dispatch(command: CliCommand) -> Result<()> {
    match command {
        CliCommand::Config(args) => match args.command {
            crate::ConfigCommand::Describe { .. } => {
                let contract =
                    papper_core::configuration::describe_configuration(env!("CARGO_PKG_VERSION"))?;
                serde_json::to_writer_pretty(std::io::stdout().lock(), &contract)?;
                Ok(())
            }
        },
        CliCommand::Guide(args) => crate::guide::print(args),
        CliCommand::NativeServer(args) => papper_server::run_server_with_options(
            &args.config,
            &args.host,
            args.port,
            args.refresh_runtime,
        ),
        CliCommand::NativeDocxPreviewServer { token, work_dir } => {
            crate::docx_preview::run(&token, &work_dir)
        }
        CliCommand::NativeDecode(args) => {
            let decoded = papper_platform::native::decode_documents(&args.documents)?;
            serde_json::to_writer(std::io::stdout().lock(), &decoded)?;
            Ok(())
        }
        CliCommand::Build(args) => build(args),
        CliCommand::Init(args) => initialize(args),
        CliCommand::Clean(args) => clean(args),
        CliCommand::Setup(args) => crate::tools::setup(&ResourcePaths::discover()?, args.force),
        CliCommand::Doctor(_) => doctor(),
        CliCommand::Audit(args) => crate::audit::run(args),
        CliCommand::NativeUpdate => crate::tools::run_update_worker(),
        CliCommand::Convert(args) => convert_docx(args),
        CliCommand::BuildReply(args) => crate::reply::build(&args),
        CliCommand::NativePdf(args) => crate::reply::extract_pdf_command(&args.input),
    }
}

/// Resolve files relative to the project and strip Windows extended prefixes.
fn absolute(path: &Path, project: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.join(path)
    }
}

/// Validate target-specific options before creating any output or service state.
fn validate_build(args: &BuildArgs) -> Result<()> {
    anyhow::ensure!(
        args.markdown.is_none() || args.manuscript.is_none(),
        "Specify the markdown file either positionally or with --manuscript, not both."
    );
    if args.target != BuildTarget::Docx {
        anyhow::ensure!(
            args.mathtype.is_none() && !args.no_mathtype,
            "--mathtype/--no-mathtype is only supported by the docx target."
        );
        anyhow::ensure!(
            args.lang.is_none(),
            "--lang is only supported by the docx target."
        );
        anyhow::ensure!(
            args.reference_doc.is_none(),
            "--reference-doc is only supported by the docx target."
        );
        anyhow::ensure!(
            args.export_reference_doc.is_none(),
            "--export-reference-doc is only supported by the docx target."
        );
        anyhow::ensure!(
            !args.update_fields,
            "--update-fields is only supported by the docx target."
        );
    }
    anyhow::ensure!(
        !(args.update_fields && args.export_reference_doc.is_some()),
        "--update-fields cannot be combined with --export-reference-doc."
    );
    anyhow::ensure!(
        !args.start_server || args.target == BuildTarget::Html,
        "--start-server is only supported by the html target."
    );
    anyhow::ensure!(
        args.manuscript_line_source.is_none()
            || matches!(args.target, BuildTarget::Docx | BuildTarget::Html),
        "--manuscript-line-source is only supported by html/docx reply builds."
    );
    Ok(())
}

/// Build a fully specified output through native Rust configuration and the retained engine.
fn build(mut args: BuildArgs) -> Result<()> {
    validate_build(&args)?;
    let project = canonical_project(&std::env::current_dir()?)?;
    let source_arg = args.manuscript.as_deref().or(args.markdown.as_deref());
    let default_source = std::env::var_os("PMT_MANUSCRIPT_FILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("manuscript.md"));
    let source = absolute(source_arg.unwrap_or(&default_source), &project);
    // Reference export can use project/bundled styles without a default
    // manuscript. Explicit input paths still fail when missing or not files.
    let export_without_source = args.export_reference_doc.is_some()
        && source_arg.is_none()
        && std::env::var_os("PMT_MANUSCRIPT_FILE")
            .filter(|value| !value.is_empty())
            .is_none()
        && !source.exists();
    anyhow::ensure!(
        source.is_file() || export_without_source,
        "Markdown file not found: {}",
        source.display()
    );
    let source = if export_without_source {
        source
    } else {
        PathBuf::from(display_path(&source.canonicalize()?))
    };
    let name = if source_arg.is_some() {
        source
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    } else {
        std::env::var("PMT_PROJECT_NAME")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "manuscript".into())
    };
    let (directory, extension) = match args.target {
        BuildTarget::Html => ("html", "html"),
        BuildTarget::Docx => ("docx", "docx"),
        BuildTarget::Latex => ("latex", "tex"),
        BuildTarget::Json => ("json", "json"),
    };
    let output = if let Some(explicit) = &args.output {
        absolute(explicit, &project)
    } else {
        let variable = format!("PMT_{}_DIR", directory.to_uppercase());
        let output_dir = std::env::var_os(variable)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("output").join(directory));
        absolute(&output_dir, &project).join(format!("{name}.{extension}"))
    };
    // Preserve runtime settings that the old CLI left configurable through PMT_.
    // Explicit CLI settings still win, and metadata fields never inherit env vars.
    if args.style_file.is_none() {
        args.style_file = std::env::var_os("PMT_STYLE_FILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
    }
    if let Some(style) = &args.style_file {
        let selected = absolute(style, &project);
        anyhow::ensure!(
            selected.exists(),
            "Style file not found: {}",
            style.display()
        );
        anyhow::ensure!(
            selected.is_file(),
            "Style path is not a file: {}",
            style.display()
        );
    }
    if args.target == BuildTarget::Docx && args.reference_doc.is_none() {
        args.reference_doc = std::env::var_os("PMT_REFERENCE_DOC")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
    }
    if let Some(reference) = &args.reference_doc {
        let selected = absolute(reference, &project);
        anyhow::ensure!(
            selected.is_file(),
            "Reference DOCX file not found: {}",
            selected.display()
        );
    }
    let resources = ResourcePaths::discover()?;
    if args.logging.verbose {
        eprintln!(
            "[DEBUG] Native input: {}; output: {}",
            source.display(),
            output.display()
        );
    }
    if args.export_reference_doc.is_some() {
        return build_other(&args, &project, &source, &output, &resources);
    }
    println!("[{}] Building {}...", directory.to_uppercase(), directory);
    if args.target == BuildTarget::Html {
        let style_file = args.style_file.map(|style| absolute(&style, &project));
        let request = HtmlBuildRequest {
            project,
            source,
            output: output.clone(),
            style_file,
            resource_path: args.resource_path,
            manuscript_line_source: args.manuscript_line_source,
            resources,
        };
        let command = args.server_command.or_else(|| {
            std::env::var("PMT_PANDOC_SERVER_COMMAND")
                .ok()
                .filter(|value| !value.is_empty())
        });
        build_html(
            &request,
            args.start_server,
            &args.server_host,
            args.server_port,
            command.as_deref(),
        )?;
    } else {
        build_other(&args, &project, &source, &output, &resources)?;
    }
    println!(
        "[OK] {} created: {}",
        directory.to_uppercase(),
        output.display()
    );
    Ok(())
}

/// Load effective styles, then export the reference or convert a non-HTML source snapshot.
fn build_other(
    args: &BuildArgs,
    project: &Path,
    source: &Path,
    output: &Path,
    resources: &ResourcePaths,
) -> Result<()> {
    build_other_with_worker(args, project, source, output, resources, None, None)
}

/// Share the complete build pipeline with the private editor-preview builder.
pub(crate) fn build_other_with_worker(
    args: &BuildArgs,
    project: &Path,
    source: &Path,
    output: &Path,
    resources: &ResourcePaths,
    source_text: Option<&str>,
    mut resident: Option<&mut crate::docx_preview::PreviewBuilder>,
) -> Result<()> {
    let temporary = if let Some(worker) = &resident {
        tempfile::Builder::new()
            .prefix("build-")
            .tempdir_in(worker.directory.path())?
    } else {
        tempfile::Builder::new().prefix("papper-build-").tempdir()?
    };
    // An explicit style (including style.yml) selects exactly one project-relative
    // file; source-directory discovery must not override that user selection.
    let mut styles = if let Some(style) = &args.style_file {
        vec![absolute(style, project)]
    } else {
        vec![
            source.parent().unwrap().join("style.yml"),
            project.join("style.yml"),
        ]
    };
    styles.dedup();
    let roots = vec![
        source.parent().unwrap().to_path_buf(),
        project.to_path_buf(),
        resources.root.clone(),
    ];
    let text = if let Some(text) = source_text {
        text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
    } else if source.is_file() {
        std::fs::read_to_string(source)?
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
    } else {
        String::new()
    };
    let reply = if args.target == BuildTarget::Docx {
        reply_manuscript_text(&text, source)?
    } else {
        None
    };
    if let Some(manuscript) = &reply
        && args.export_reference_doc.is_none()
    {
        anyhow::ensure!(
            manuscript.is_file(),
            "Reply manuscript not found: {}",
            manuscript.display()
        );
        eprintln!("[REPLY] Using manuscript: {}", manuscript.display());
    }
    let options = MetadataOptions {
        style_paths: styles.into_iter().filter(|path| path.is_file()).collect(),
        bundled_style_dir: resources.resource("defaults"),
        allow_missing_header: true,
        lang_override: args.lang.clone(),
        reply: reply.is_some(),
        docx: args.target == BuildTarget::Docx,
        resource_roots: roots,
        ..MetadataOptions::default()
    };
    let mut effective = load_effective_metadata_text(&text, source, &options)?;
    let selected_reference = args
        .reference_doc
        .as_deref()
        .map(|path| absolute(path, project))
        .or_else(|| effective.pmt_settings.fields().docx_reference_doc.clone());
    if args.target == BuildTarget::Docx {
        let reference = selected_reference
            .clone()
            .unwrap_or_else(|| resources.resource("pandoc/manuscript-template/reference-doc.docx"));
        anyhow::ensure!(
            reference.is_file(),
            "Reference DOCX file not found: {}",
            reference.display()
        );
        let reference = crate::docx_pipeline::resolved_destination(&reference)?;
        if let Some(export) = &args.export_reference_doc {
            let export_path = absolute(export, project);
            anyhow::ensure!(
                export_path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("docx")),
                "--export-reference-doc requires a .docx output path: {}",
                export.display()
            );
            let export = crate::docx_pipeline::resolved_destination(&export_path)?;
            for protected in [source, output, &reference] {
                anyhow::ensure!(
                    export != crate::docx_pipeline::resolved_destination(protected)?,
                    "Reference export must not overwrite the manuscript, reference input or DOCX output: {}",
                    export.display()
                );
            }
        } else {
            anyhow::ensure!(
                reference != crate::docx_pipeline::resolved_destination(output)?,
                "DOCX output must not overwrite the reference document"
            );
        }
    }
    if let Some(export) = &args.export_reference_doc {
        effective = papper_document::docx::prepare_docx_metadata(&effective)?;
        let reference = crate::docx_pipeline::prepare_reference(
            resources,
            &effective,
            selected_reference.as_deref(),
            temporary.path(),
        )?;
        let export = absolute(export, project);
        // Exit before reply resolution, engine discovery, image filters or
        // MathType checks: export mode must never create a manuscript output.
        atomic_write(&export, &std::fs::read(reference)?)
            .with_context(|| format!("Could not export reference DOCX: {}", export.display()))?;
        println!("[OK] Reference DOCX exported: {}", export.display());
        return Ok(());
    }
    let mut environment = BTreeMap::from([(
        "PMT_CITATION_NUMBER_RANGE_DELIMITER".into(),
        effective
            .pmt_settings
            .fields()
            .citation_number_range_delimiter
            .as_deref()
            .filter(|raw| *raw != "–")
            .map(str::to_string),
    )]);
    let mut use_mathtype = false;
    environment.insert(
        "PMT_TABLE_AUTOFIT".into(),
        Some(
            effective
                .pmt_settings
                .fields()
                .table_autofit
                .as_str()
                .into(),
        ),
    );
    if args.target == BuildTarget::Docx {
        effective = papper_document::docx::prepare_docx_metadata(&effective)?;
        if args.no_mathtype {
            effective.pmt_settings.set_mathtype(false);
        }
        if let Some(raw) = &args.mathtype {
            let enabled = match raw.as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                "auto" => None,
                _ => bail!("--mathtype requires true, false or auto"),
            };
            if let Some(enabled) = enabled {
                effective.pmt_settings.set_mathtype(enabled);
            }
        }
        if effective.pmt_settings.fields().mathtype {
            if resident.is_some()
                && effective.pmt_settings.fields().mathtype_conversion_method
                    != ConversionMethod::Rust
            {
                // Docxide cannot draw SDK WMF text records. Override only the
                // preview's effective backend, before SDK checks and cache selection;
                // Rust emits outlines while native-equation opt-outs stay intact.
                eprintln!(
                    "[DOCX preview] Using Rust outline WMF for MathType equations (project method: {})",
                    effective
                        .pmt_settings
                        .fields()
                        .mathtype_conversion_method
                        .as_str()
                );
                effective
                    .pmt_settings
                    .set_mathtype_conversion_method(ConversionMethod::Rust);
            }
            match papper_document::docx::check_mathtype_available(resources, &effective) {
                Ok(()) => use_mathtype = true,
                Err(error) => eprintln!(
                    "[WARN] MathType is unavailable; retaining native Word equations: {error:#}"
                ),
            }
        }
        let chinese = effective
            .pandoc_metadata
            .get("lang")
            .is_some_and(papper_core::metadata::is_chinese_language);
        environment.insert(
            "PMT_CHINESE_MODE".into(),
            if chinese { Some("true".into()) } else { None },
        );
        // Preview uses Pandoc's resolved numbers: Word fields are not refreshed by
        // the PDF renderer, and must remain enabled for ordinary exports only.
        let native = resident.is_none()
            && reply.is_none()
            && effective.pmt_settings.fields().docx_native_crossref;
        environment.insert("PMT_DOCX_NATIVE_CROSSREFS".into(), Some(native.to_string()));
        environment.insert(
            "PMT_ENABLE_MATHTYPE_MARKERS".into(),
            use_mathtype.then(|| "true".into()),
        );
        if native {
            let namespace = format!(
                "{:x}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
            );
            environment.insert(
                "PMT_DOCX_BOOKMARK_NAMESPACE".into(),
                Some(
                    namespace
                        .chars()
                        .filter(|c| c.is_ascii_hexdigit())
                        .take(24)
                        .collect(),
                ),
            );
        }
    }
    let pandoc_metadata = if args.target == BuildTarget::Docx {
        papper_document::docx::derive_docx_pandoc_metadata(&effective, use_mathtype)?
    } else {
        effective.pandoc_metadata.clone()
    };
    let metadata_file =
        write_pandoc_metadata(&pandoc_metadata, temporary.path().join("metadata.yml"))?;
    let input = temporary.path().join("input.md");
    let raw_body = markdown_without_yaml_header(&text);
    let header_len = text.len() - raw_body.len();
    let expanded = papper_core::includes::expand_markdown_includes(raw_body, source)?;
    let expanded_source_text = if expanded.included_files.is_empty() {
        text.clone()
    } else {
        format!("{}{}", &text[..header_len], expanded.text)
    };
    let body = expanded.text.as_str();
    let resolved;
    let body = if let Some(manuscript) = &reply {
        let engine = PandocCli::new(discover_engine(&resources.root)?);
        let resolver = papper_document::reply::ReplyResolver {
            manuscript,
            metadata: &metadata_file,
            work: temporary.path(),
            effective: &effective,
            from_format: "markdown",
            engine: &engine,
            environment: &environment,
        };
        let numbered = papper_document::reply::resolve_reply_markdown(
            body,
            &resolver,
            papper_document::reply::ReplyFormat::Docx,
        )?;
        let line_source = args
            .manuscript_line_source
            .as_deref()
            .map(|path| absolute(path, project))
            .unwrap_or_else(|| manuscript.clone());
        resolved = papper_document::reply::resolve_line_regexes(
            &numbered,
            &line_source,
            temporary.path(),
        )?;
        resolved.as_str()
    } else {
        body
    };
    atomic_write(&input, body.as_bytes())?;
    let defaults = if args.target == BuildTarget::Latex {
        "pandoc/pandoc-latex.yml"
    } else {
        "pandoc/pandoc-docx.yml"
    };
    let defaults_path = if reply.is_some() {
        papper_document::reply::reply_defaults(resources, temporary.path(), "docx")?
    } else if args.target == BuildTarget::Latex {
        native_latex_defaults(resources, temporary.path())?
    } else {
        resources.resource(defaults)
    };
    let generated = temporary.path().join(format!(
        "output.{}",
        if args.target == BuildTarget::Latex {
            "tex"
        } else if args.target == BuildTarget::Json {
            "json"
        } else {
            "docx"
        }
    ));
    let resource_path = args.resource_path.clone().unwrap_or_else(|| {
        [source.parent().unwrap(), project]
            .iter()
            .map(|path| pandoc_path(path))
            .collect::<Vec<_>>()
            .join(if cfg!(windows) { ";" } else { ":" })
    });
    let mut command: Vec<OsString> = vec![
        "--defaults".into(),
        defaults_path.into_os_string(),
        "--metadata-file".into(),
        metadata_file.into_os_string(),
        "--output".into(),
        generated.as_os_str().to_owned(),
        "--resource-path".into(),
        resource_path.clone().into(),
    ];
    let resource_roots: Vec<PathBuf> = std::env::split_paths(&resource_path)
        .map(|path| absolute(&path, project))
        .collect();
    if args.target == BuildTarget::Latex {
        environment.insert(
            "PMT_LATEX_TARGET_DIR".into(),
            Some(pandoc_path(output.parent().unwrap_or(project))),
        );
        environment.insert(
            "PMT_LATEX_RESOURCE_PATH".into(),
            Some(serde_json::to_string(&resource_roots)?),
        );
    }
    if args.target == BuildTarget::Json {
        command.extend(["--to".into(), "json".into()]);
    }
    if args.target == BuildTarget::Docx {
        crate::docx_pipeline::append_reference(
            &mut command,
            resources,
            &effective,
            selected_reference.as_deref(),
            temporary.path(),
        )?;
        crate::docx_pipeline::append_output_filters(&mut command, resources);
        crate::docx_pipeline::configure_footer(&mut environment, &effective, temporary.path())?;
        let cache = project_state_dir(project)?.join("cache");
        environment.extend(crate::images::filter_environment(
            resources,
            &effective.pmt_settings,
            &resource_roots,
            &cache.join("svg-embedded"),
            &cache.join("svg-png"),
            &cache.join("svg-rsvg"),
        )?);
    }
    command.push(input.into_os_string());
    if let Some(worker) = resident.as_deref_mut() {
        worker.convert(
            &command,
            &environment,
            &resource_roots,
            &effective.pandoc_metadata,
            source,
            &expanded_source_text,
        )?;
    } else {
        PandocCli::new(discover_engine(&resources.root)?).run(&command, project, &environment)?;
    }
    if args.target == BuildTarget::Docx {
        let debug_parent = std::env::var_os("PMT_MATHTYPE_WORK_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let project_name = if args.markdown.is_some() || args.manuscript.is_some() {
            source
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        } else {
            std::env::var("PMT_PROJECT_NAME")
                .ok()
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "manuscript".into())
        };
        let postprocess = std::env::var("PMT_ENABLE_DOCX_POSTPROCESS")
            .map(|raw| !matches!(raw.to_lowercase().as_str(), "false" | "no" | "0" | "off"))
            .unwrap_or(true);
        let formatting = papper_document::docx::DocxPostprocessOptions {
            reply_style_formatting: reply.is_some(),
            native_crossrefs: resident.is_none()
                && reply.is_none()
                && effective.pmt_settings.fields().docx_native_crossref,
        };
        let work = debug_parent
            .as_ref()
            .map(|parent| parent.join(&project_name));
        let marked = debug_parent
            .as_ref()
            .map(|parent| parent.join(format!("{project_name}.marked.docx")));
        let equations = use_mathtype.then_some(papper_document::docx::DocxMathTypeOptions {
            resources,
            project_dir: project,
            work_dir: work.as_deref(),
            marked_output: marked.as_deref(),
        });
        papper_document::docx::finalize_docx(
            &generated,
            output,
            &effective,
            postprocess.then_some(&formatting),
            equations.as_ref(),
        )?;
        if args.update_fields && resident.is_none() {
            crate::word_fields::update_docx_fields(output, args.logging.verbose)?;
        }
        Ok(())
    } else {
        atomic_write(output, &std::fs::read(generated)?)
    }
}

/// Resolve authored Lua filter paths while preserving LaTeX defaults and order.
fn native_latex_defaults(resources: &ResourcePaths, work: &Path) -> Result<PathBuf> {
    let mut text = std::fs::read_to_string(resources.resource("pandoc/pandoc-latex.yml"))?;
    text = text.replace("${.}", &pandoc_path(&resources.pandoc));
    let path = work.join("pandoc-latex.yml");
    atomic_write(&path, text.as_bytes())?;
    Ok(path)
}

/// Import DOCX with retained Lua filters and the existing native MathType decoder.
fn convert_docx(args: crate::ConvertArgs) -> Result<()> {
    let project = canonical_project(&std::env::current_dir()?)?;
    let source = absolute(&args.input, &project);
    anyhow::ensure!(
        source.is_file()
            && source
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("docx")),
        "Expected an existing DOCX file: {}",
        source.display()
    );
    let source = PathBuf::from(display_path(&source.canonicalize()?));
    let destination = absolute(&args.output_dir, &project);
    let resources = ResourcePaths::discover()?;
    let reference_template = resources.resource("pandoc/manuscript-template/reference-doc.docx");
    let reference_export = args
        .export_reference_doc
        .as_ref()
        .map(|path| absolute(path, &project));
    if let Some(export) = &reference_export {
        anyhow::ensure!(
            export
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("docx")),
            "--export-reference-doc requires a .docx output path"
        );
        let export_key = crate::docx_pipeline::resolved_destination(export)?;
        for protected in [&source, &reference_template] {
            let protected = crate::docx_pipeline::resolved_destination(protected)?;
            anyhow::ensure!(
                protected != export_key,
                "Reference export must not overwrite the source or bundled reference DOCX: {}",
                export.display()
            );
        }
    }
    let decoded = papper_platform::native::decode_documents(std::slice::from_ref(&source))?;
    let temporary = tempfile::Builder::new()
        .prefix("papper-convert-")
        .tempdir()?;
    let cropped_source = temporary.path().join("image-crops.docx");
    // Stage TIFF panel PNGs even without --subfigure-svg so irregular subfigure
    // groups can fall back to editable SVGs cleanly; non-TIFF DOCX files incur no work.
    let svg_rasters = Some(temporary.path().join("svg-rasters"));
    let crop_attributes = matches!(args.image_crop, crate::ImageCropMode::Attributes);
    let import_source = if papper_document::docx::prepare_image_crops(
        &source,
        &cropped_source,
        crop_attributes,
        svg_rasters.as_deref(),
    )? {
        &cropped_source
    } else {
        &source
    };
    let map = temporary.path().join("equations.json");
    atomic_write(&map, &serde_json::to_vec(&decoded)?)?;
    let output_name = format!("{}.md", source.file_stem().unwrap().to_string_lossy());
    let output = temporary.path().join(&output_name);
    let crossref_report_name = "fuzzy-crossrefs.json";
    let crossref_report = temporary.path().join(crossref_report_name);
    let crossref_exclusions = if args.fuzzy_crossrefs_exclude.is_empty() {
        None
    } else {
        // Windows Lua's getenv can replace Unicode dashes or IDs with question marks.
        let name = "fuzzy-crossref-exclusions.json";
        atomic_write(
            &temporary.path().join(name),
            &serde_json::to_vec(&args.fuzzy_crossrefs_exclude)?,
        )?;
        Some(name.into())
    };
    let zotero_data_dir = args
        .zotero_data_dir
        .as_ref()
        .map(|path| absolute(path, &project));
    let bundled_csl_dir = resources.resource("pandoc/csl");
    let restored_csl = crate::convert_csl::RestoredCsl::prepare(
        &source,
        &output,
        zotero_data_dir.as_deref(),
        bundled_csl_dir.is_dir().then_some(bundled_csl_dir.as_path()),
        args.offline,
    )
    .unwrap_or_else(|error| {
        // Broken optional plugin properties must not prevent recovery of manuscript content.
        eprintln!("[WARN] Could not read Zotero style preferences: {error:#}");
        None
    });
    let mut command = vec![
        import_source.as_os_str().to_owned(),
        // Retain supported Word citation fields as editable citations instead of plain text.
        "--from=docx+citations".into(),
        // Simple/multiline tables can split long image syntax at a column
        // boundary. Pipe/grid tables retain conservatively preserved layouts.
        // Disable smart typography so Word's curly quotes stay curly in Markdown
        // instead of flattening to ASCII quotes that break CJK quote pairing on rebuild.
        "--to=markdown-smart-simple_tables-multiline_tables".into(),
        "--wrap=none".into(),
        // Filters can add metadata such as subfigGrid even to English documents.
        "--standalone".into(),
    ];
    let chinese_ratio = papper_document::docx::chinese_character_ratio(&source)?;
    let chinese = chinese_ratio >= 0.6;
    if chinese {
        command.push("--metadata=lang:zh-CN".into());
        println!(
            "[convert] Chinese characters: {:.1}%; adding lang: zh-CN",
            chinese_ratio * 100.0
        );
    }
    // Compare directory styles against the same language defaults as a fresh
    // build. A requested reference already carries the source typography.
    let staged_reference = temporary.path().join("reference.docx");
    let reference_matches = if reference_export.is_some() {
        papper_document::docx::export_reference_styles(
            &source,
            &reference_template,
            &staged_reference,
        )?
    } else {
        let defaults = load_effective_metadata_text(
            "",
            &output,
            &MetadataOptions {
                // The working directory may belong to a different manuscript.
                style_paths: Vec::new(),
                bundled_style_dir: resources.resource("defaults"),
                allow_missing_header: true,
                lang_override: chinese.then(|| "zh-CN".into()),
                docx: true,
                ..MetadataOptions::default()
            },
        )?;
        let reference =
            crate::docx_pipeline::prepare_reference(&resources, &defaults, None, temporary.path())?;
        if reference != staged_reference {
            std::fs::copy(reference, &staged_reference)?;
        }
        Vec::new()
    };
    for filename in [
        "docx_layout.lua",
        "image_crops.lua",
        "mtef_parser.lua",
        "remove_toc_anchors.lua",
        "detect_subfigures.lua",
        "extract_inline_images.lua",
        "detect_figure.lua",
        "detect_table.lua",
        "equation_terms.lua",
        "equation_tables.lua",
        "crossrefs.lua",
        "round_image_dimensions.lua",
    ] {
        let filter = resources.resource(format!("pandoc/filters/convert/{filename}"));
        anyhow::ensure!(
            filter.is_file(),
            "Convert filter is missing: {}",
            filter.display()
        );
        command.extend(["--lua-filter".into(), filter.into_os_string()]);
    }
    // Scan and apply both need the original Word numbers from bookmarked equations.
    let fuzzy_filter = resources.resource("pandoc/filters/convert/crossrefs_fuzz.lua");
    anyhow::ensure!(
        fuzzy_filter.is_file(),
        "Convert filter is missing: {}",
        fuzzy_filter.display()
    );
    command.extend([
        "--metadata=papper-fuzzy-crossrefs:true".into(),
        "--lua-filter".into(),
        fuzzy_filter.into_os_string(),
    ]);
    command.extend([
        "--lua-filter".into(),
        resources
            .resource("pandoc/filters/convert/media_paths.lua")
            .into_os_string(),
    ]);
    command.extend([
        "--lua-filter".into(),
        resources
            .resource("pandoc/filters/convert/subfigure_svg.lua")
            .into_os_string(),
    ]);
    command.extend([
        "--lua-filter".into(),
        resources
            .resource("pandoc/filters/convert/docx_layout_finish.lua")
            .into_os_string(),
    ]);
    command.extend([
        "--extract-media=.".into(),
        "--output".into(),
        output_name.clone().into(),
    ]);
    let environment = BTreeMap::from([
        ("MATHTYPE_LATEX_MAP".into(), Some(display_path(&map))),
        (
            "PAPPER_CONVERT_ATTRIBUTE_NAMES".into(),
            Some(
                match args.attribute_names {
                    crate::AttributeNames::Short => "short",
                    crate::AttributeNames::Full => "full",
                }
                .into(),
            ),
        ),
        (
            "PAPPER_CONVERT_TOC_REFERENCE".into(),
            Some("reference.docx".into()),
        ),
        (
            "PAPPER_CONVERT_PRESERVE_UNNUMBERED_HEADINGS".into(),
            Some("1".into()),
        ),
        (
            "PAPPER_CONVERT_SUBFIGURE_SVG".into(),
            Some(
                if args.subfigure_svg {
                    "1"
                } else {
                    "irregular"
                }
                .into(),
            ),
        ),
        (
            "PAPPER_CONVERT_OUTPUT_DIR".into(),
            Some(pandoc_path(&destination)),
        ),
        (
            "PAPPER_CONVERT_SVG_RASTERS".into(),
            svg_rasters.as_deref().map(pandoc_path),
        ),
        (
            "PAPPER_CONVERT_CROSSREF_REPORT".into(),
            Some(crossref_report_name.into()),
        ),
        (
            "PAPPER_CONVERT_CROSSREF_MODE".into(),
            Some(
                if args.fuzzy_crossrefs {
                    "apply"
                } else {
                    "scan"
                }
                .into(),
            ),
        ),
        (
            "PAPPER_CONVERT_CROSSREF_EXCLUSIONS_FILE".into(),
            crossref_exclusions,
        ),
    ]);
    PandocCli::new(discover_engine(&resources.root)?).run(
        &command,
        temporary.path(),
        &environment,
    )?;
    // Pandoc emits CRLF on Windows; the original importer published portable LF
    // Markdown, so preserve that user-visible format when leaving Python.
    let mut markdown = std::fs::read_to_string(&output)?
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("](./media/", "](media/");
    markdown = compact_docx_style_yaml(&markdown);
    let report: serde_json::Value = serde_json::from_slice(&std::fs::read(&crossref_report)?)?;
    if let Some(restored) = &restored_csl {
        let mut csl_fields = String::new();
        if let Some(csl) = &restored.csl {
            csl_fields.push_str(&format!(
                "csl: {}\n",
                serde_json::to_string(&csl.file_name().unwrap().to_string_lossy())?
            ));
        }
        csl_fields.push_str(&format!(
            "zotero-style-id: {}\n",
            serde_json::to_string(&restored.zotero_style_id)?
        ));
        if let Some(locale) = &restored.zotero_style_locale {
            csl_fields.push_str(&format!(
                "zotero-style-locale: {}\n",
                serde_json::to_string(locale)?
            ));
        }
        if markdown
            .strip_prefix("---\n")
            .and_then(|text| text.split_once("\n---\n"))
            .is_some()
        {
            markdown.insert_str(4, &csl_fields);
        } else {
            markdown.insert_str(0, &format!("---\n{csl_fields}---\n\n"));
        }
    }
    if let Some(export) = &reference_export {
        let reference_path = relative_reference_path(&destination, export);
        let setting = format!(
            "  docxReferenceDoc: {}\n",
            serde_json::to_string(&reference_path)?
        );
        // Insert the path without reserializing the page-story Markdown in YAML.
        if let Some((header, _)) = markdown
            .strip_prefix("---\n")
            .and_then(|text| text.split_once("\n---\n"))
        {
            if let Some(index) = header
                .match_indices("papperSettings:\n")
                .find_map(|(index, _)| {
                    (index == 0 || header.as_bytes()[index - 1] == b'\n').then_some(index)
                })
            {
                markdown.insert_str(4 + index + "papperSettings:\n".len(), &setting);
            } else {
                markdown.insert_str(4, &format!("papperSettings:\n{setting}"));
            }
        } else {
            markdown.insert_str(0, &format!("---\npapperSettings:\n{setting}---\n\n"));
        }
        atomic_write(export, &std::fs::read(&staged_reference)?)?;
        for (style, imported) in reference_matches {
            println!("[convert] Reference style {style} <- {imported}");
        }
        println!("[convert] Wrote {}", export.display());
    }
    // Do not expose half-built Markdown if decoding or Pandoc fails. Media is
    // published only after conversion succeeds, preserving existing user files.
    std::fs::create_dir_all(&destination)?;
    if temporary.path().join("media").is_dir() {
        publish_media_tree(&temporary.path().join("media"), &destination.join("media"))?;
    }
    if let Some(restored) = &restored_csl
        && let Some(csl) = &restored.csl
    {
        let target = destination.join(csl.file_name().unwrap());
        atomic_write(&target, &std::fs::read(csl)?)?;
        println!("[convert] Wrote {}", target.display());
    }
    // The Lua filter stages recovered references before page-story metadata is serialized.
    // Publish only after Pandoc succeeds, before Markdown starts referring to the file.
    let bibliography = output.with_extension("bib");
    if bibliography.is_file() {
        let target = destination.join(bibliography.file_name().unwrap());
        atomic_write(&target, &std::fs::read(&bibliography)?)?;
        println!("[convert] Wrote {}", target.display());
    }
    atomic_write(&destination.join(&output_name), markdown.as_bytes())?;
    println!(
        "[convert] Wrote {}",
        destination.join(&output_name).display()
    );
    print_crossref_report(&report, args.fuzzy_crossrefs);
    println!(
        "[convert] AI: Review remaining citations and uncertain references. Read `papper guide syntax cross-references` and `papper guide syntax citations`."
    );
    // Confirmed Word targets are already in the manuscript, even in scan mode.
    let summary = &report["summary"];
    if summary["target_changes"] == 0 && summary["reference_changes"] == 0 {
        println!("[convert] No inferred cross-reference edits to apply.");
        return Ok(());
    }
    if args.fuzzy_crossrefs {
        println!(
            "[convert] Review records with status \"applied\". To skip an incorrect target and its inferred references, rerun from the original DOCX with the same options and add --fuzzy-crossrefs-exclude <key-or-id> (repeat for each target)."
        );
    } else {
        println!(
            "[convert] Word targets marked \"recovered\" are already in the manuscript. Review inferred edits, then rerun with --fuzzy-crossrefs to apply them. Repeat --fuzzy-crossrefs-exclude <key-or-id> for uncertain targets and their references."
        );
    }
    Ok(())
}

/// Write a path relative to the Markdown directory, or an absolute path on another drive.
fn relative_reference_path(directory: &Path, reference: &Path) -> String {
    let base: Vec<_> = directory.components().collect();
    let target: Vec<_> = reference.components().collect();
    let common = base
        .iter()
        .zip(&target)
        .take_while(|(a, b)| {
            a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
        })
        .count();
    if common == 0 {
        return pandoc_path(reference);
    }
    let path: PathBuf = std::iter::repeat_n(std::ffi::OsStr::new(".."), base.len() - common)
        .chain(
            target[common..]
                .iter()
                .map(|component| component.as_os_str()),
        )
        .collect();
    if path.as_os_str().is_empty() {
        ".".into()
    } else {
        pandoc_path(&path)
    }
}

/// Print individual JSON records so terminal users and agents can filter candidates without a sidecar.
fn print_crossref_report(report: &serde_json::Value, apply: bool) {
    let mode = if apply { "apply" } else { "scan" };
    println!("[crossrefs-fuzz] mode {mode}");
    for (field, record) in [("targets", "target"), ("references", "reference")] {
        for item in report[field].as_array().into_iter().flatten() {
            println!("[crossrefs-fuzz] {record} {item}");
        }
    }
    println!("[crossrefs-fuzz] summary {}", report["summary"]);
}

/// Publish extracted media without replacing any existing file, including concurrent imports.
fn publish_media_tree(source: &Path, destination: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            publish_media_tree(&entry.path(), &target)?;
        } else {
            papper_core::paths::publish_media(&target, &std::fs::read(entry.path())?)?;
        }
    }
    Ok(())
}

/// Validate the bundled engine and its embedded crossref before using managed tools.
fn setup() -> Result<()> {
    crate::tools::setup(&ResourcePaths::discover()?, false)
}

/// Report actual native capabilities and current project files without importing Python dependencies.
fn doctor() -> Result<()> {
    let status = crate::tools::doctor(&ResourcePaths::discover()?, &std::env::current_dir()?)?;
    anyhow::ensure!(status == 0, "Project diagnostics failed");
    Ok(())
}

/// Copy selected templates while retaining user data and generated-directory exclusions.
fn initialize(args: InitArgs) -> Result<()> {
    let resources = ResourcePaths::discover()?;
    let language = args
        .lang
        .as_deref()
        .unwrap_or("")
        .trim()
        .replace('_', "-")
        .to_lowercase();
    anyhow::ensure!(
        language.is_empty() || language == "zh-cn",
        "Only `--lang zh-cn` is currently supported by `papper init`."
    );
    anyhow::ensure!(
        !(args.force && args.merge),
        "Use only one of --force or --merge for `papper init`."
    );
    let root = absolute(&args.directory, &std::env::current_dir()?);
    std::fs::create_dir_all(&root)?;
    let manuscript = if language == "zh-cn" {
        "manuscript-cn.md"
    } else {
        "manuscript.md"
    };
    let reply = if language == "zh-cn" {
        "reply_to_reviewers-cn.md"
    } else {
        "reply_to_reviewers.md"
    };
    let entries = [
        (".agents", ".agents"),
        (".vscode", ".vscode"),
        ("examples", "examples"),
        (".gitignore", ".gitignore"),
        ("AGENTS.md", "AGENTS.md"),
        (manuscript, "manuscript.md"),
        (reply, "reply_to_reviewers.md"),
        ("style-project.yml", "style.yml"),
    ];
    let existing: Vec<_> = entries
        .iter()
        .map(|(_, target)| *target)
        .filter(|name| std::fs::symlink_metadata(root.join(name)).is_ok())
        .collect();
    anyhow::ensure!(
        existing.is_empty() || args.force || args.merge,
        "Target already contains template files: {}. Use --force to overwrite them: {}",
        existing.join(", "),
        root.display()
    );
    for (source_name, target_name) in entries {
        // Merge updates project support files without introducing template examples.
        if args.merge && target_name == "examples" {
            println!("[INFO] Skipped examples in merge mode");
            continue;
        }
        let source = resources.template.join(source_name);
        if !source.exists() {
            continue;
        }
        let destination = root.join(target_name);
        if let Ok(meta) = std::fs::symlink_metadata(&destination) {
            if !args.force {
                if args.merge && source.is_dir() && meta.is_dir() {
                    copy_tree(&source, &destination, true)?;
                } else {
                    println!("[INFO] Kept existing: {}", destination.display());
                }
                continue;
            }
            if meta.is_dir() && !meta.file_type().is_symlink() {
                std::fs::remove_dir_all(&destination)?;
            } else {
                std::fs::remove_file(&destination)?;
            }
        }
        copy_tree(&source, &destination, false)?;
    }
    std::fs::create_dir_all(root.join("images"))?;
    if args.setup {
        setup()?;
    }
    println!("[OK] Initialized manuscript project: {}", root.display());
    Ok(())
}

/// Recursively copy template assets; merge mode never replaces existing user files.
fn copy_tree(source: &Path, destination: &Path, merge: bool) -> Result<()> {
    if source.is_dir() {
        std::fs::create_dir_all(destination)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            let name = entry.file_name();
            let name_text = name.to_string_lossy();
            if [
                ".git",
                ".papper",
                ".pmt",
                ".pandoc-cache",
                ".venv",
                "__pycache__",
                "output",
                "tmp",
                "target",
            ]
            .contains(&name_text.as_ref())
                || name_text.ends_with(".pyc")
            {
                continue;
            }
            copy_tree(&entry.path(), &destination.join(name), merge)?;
        }
    } else if !merge || std::fs::symlink_metadata(destination).is_err() {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(source, destination)?;
    }
    Ok(())
}

/// Stop the project service and remove outputs, work, and caches, refusing unsafe output paths.
fn clean(args: CleanArgs) -> Result<()> {
    let project = canonical_project(&std::env::current_dir()?)?;
    let output = absolute(&args.output_dir, &project);
    let legacy_cache = project.join(".pandoc-cache");
    if output.exists() {
        let resolved = PathBuf::from(display_path(&output.canonicalize()?));
        anyhow::ensure!(
            resolved != project && resolved.starts_with(&project),
            "Refusing to clean unsafe output directory: {}",
            output.display()
        );
    }
    if legacy_cache.exists() {
        let resolved = PathBuf::from(display_path(&legacy_cache.canonicalize()?));
        anyhow::ensure!(
            resolved.starts_with(&project) && resolved != project,
            "Refusing to remove unsafe legacy cache"
        );
    }
    papper_server::stop_project_server(&project)?;
    if output.exists() {
        std::fs::remove_dir_all(&output).context("Could not clean generated output")?;
    }
    let state = project_state_dir(&project)?;
    if state.exists() {
        std::fs::remove_dir_all(state)?;
    }
    if legacy_cache.exists() {
        std::fs::remove_dir_all(legacy_cache)?;
    }
    println!("[OK] Clean complete (outputs, work and project caches).");
    Ok(())
}

/// Format compact `papperSettings.docxStyle` entries as single-line flow YAML in converted Markdown.
fn compact_docx_style_yaml(markdown: &str) -> String {
    let Some(rest) = markdown.strip_prefix("---\n") else {
        return markdown.to_owned();
    };
    let Some((header, tail)) = rest.split_once("\n---\n") else {
        return markdown.to_owned();
    };
    let lines: Vec<&str> = header.split('\n').collect();
    let mut in_settings = false;
    let mut start = None;
    let mut end = lines.len();
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with(' ') && !line.is_empty() {
            in_settings = *line == "papperSettings:";
            continue;
        }
        if in_settings && *line == "  docxStyle:" {
            start = Some(index + 1);
            end = index + 1;
            while end < lines.len() {
                let candidate = lines[end];
                if candidate.is_empty() || candidate.starts_with("   ") {
                    end += 1;
                } else {
                    break;
                }
            }
            break;
        }
    }
    let Some(body_start) = start else {
        return markdown.to_owned();
    };
    if body_start >= end {
        return markdown.to_owned();
    }
    let block = lines[body_start..end].join("\n");
    let Ok(mapping) = serde_yaml::from_str::<serde_yaml::Mapping>(&block) else {
        return markdown.to_owned();
    };
    let Some(formatted) = render_compact_docx_style_entries(&mapping) else {
        return markdown.to_owned();
    };
    let mut updated = Vec::with_capacity(lines.len());
    updated.extend(lines[..body_start].iter().copied());
    updated.extend(formatted.iter().map(String::as_str));
    updated.extend(lines[end..].iter().copied());
    format!("---\n{}\n---\n{}", updated.join("\n"), tail)
}

/// Render each `docxStyle` entry as single-line flow YAML when compact, or multi-line with inline nested maps.
fn render_compact_docx_style_entries(entries: &serde_yaml::Mapping) -> Option<Vec<String>> {
    const MAX_INLINE_CHARS: usize = 96;
    let mut out = Vec::new();
    for (style_key, style_val) in entries {
        let key_text = yaml_mapping_key_str(style_key)?;
        let props = style_val.as_mapping()?;
        if props.is_empty() {
            out.push(format!("    {}: {{}}", format_yaml_scalar(key_text, false)));
            continue;
        }
        if props.len() <= 3
            && count_yaml_leaves(style_val) <= 3
            && let Some(flow) = format_yaml_flow_value(style_val)
        {
            let single = format!("    {}: {flow}", format_yaml_scalar(key_text, false));
            if single.chars().count() <= MAX_INLINE_CHARS {
                out.push(single);
                continue;
            }
        }
        out.push(format!("    {}:", format_yaml_scalar(key_text, false)));
        for (prop_key, prop_val) in props {
            let prop_name = yaml_mapping_key_str(prop_key)?;
            let rendered_key = format_yaml_scalar(prop_name, false);
            if let Some(nested) = prop_val.as_mapping() {
                if nested.is_empty() {
                    out.push(format!("      {rendered_key}: {{}}"));
                    continue;
                }
                if let Some(flow) = format_yaml_flow_value(prop_val) {
                    let line = format!("      {rendered_key}: {flow}");
                    if line.chars().count() <= MAX_INLINE_CHARS {
                        out.push(line);
                        continue;
                    }
                }
                out.push(format!("      {rendered_key}:"));
                for (sub_key, sub_val) in nested {
                    let sub_name = yaml_mapping_key_str(sub_key)?;
                    let sub_rendered = format_yaml_block_scalar(sub_val)?;
                    out.push(format!(
                        "        {}: {sub_rendered}",
                        format_yaml_scalar(sub_name, false)
                    ));
                }
            } else {
                let value_rendered = format_yaml_block_scalar(prop_val)?;
                out.push(format!("      {rendered_key}: {value_rendered}"));
            }
        }
    }
    Some(out)
}

/// Extract a string key from a `serde_yaml` mapping key.
fn yaml_mapping_key_str(value: &serde_yaml::Value) -> Option<&str> {
    value.as_str()
}

/// Count scalar leaf properties inside a YAML mapping value.
fn count_yaml_leaves(value: &serde_yaml::Value) -> usize {
    match value {
        serde_yaml::Value::Mapping(map) if !map.is_empty() => {
            map.values().map(count_yaml_leaves).sum()
        }
        _ => 1,
    }
}

/// Format a YAML value as an inline flow expression if it contains only simple scalars and maps.
fn format_yaml_flow_value(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::Null => Some("null".to_owned()),
        serde_yaml::Value::Bool(flag) => Some(if *flag { "true" } else { "false" }.to_owned()),
        serde_yaml::Value::Number(number) => Some(number.to_string()),
        serde_yaml::Value::String(text) => {
            (!text.contains('\n') && !text.contains('\r')).then(|| format_yaml_scalar(text, true))
        }
        serde_yaml::Value::Mapping(map) => {
            let mut items = Vec::with_capacity(map.len());
            for (k, v) in map {
                let key_text = yaml_mapping_key_str(k)?;
                let rendered_val = format_yaml_flow_value(v)?;
                items.push(format!(
                    "{}: {rendered_val}",
                    format_yaml_scalar(key_text, true)
                ));
            }
            Some(format!("{{{}}}", items.join(", ")))
        }
        serde_yaml::Value::Sequence(_) | serde_yaml::Value::Tagged(_) => None,
    }
}

/// Format a leaf YAML scalar for block-style `key: value` emission.
fn format_yaml_block_scalar(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::Null => Some("null".to_owned()),
        serde_yaml::Value::Bool(flag) => Some(if *flag { "true" } else { "false" }.to_owned()),
        serde_yaml::Value::Number(number) => Some(number.to_string()),
        serde_yaml::Value::String(text) => {
            (!text.contains('\n') && !text.contains('\r')).then(|| format_yaml_scalar(text, false))
        }
        _ => None,
    }
}

/// Quote a string scalar when required for unambiguous YAML block or flow parsing.
fn format_yaml_scalar(text: &str, flow: bool) -> String {
    let needs_quotes = text.is_empty()
        || text.trim() != text
        || text.chars().any(|ch| ch.is_control())
        || text.starts_with([
            '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%',
            '@', '`',
        ])
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || (flow && text.contains([',', '[', ']', '{', '}']))
        || is_ambiguous_yaml_scalar(text);
    if needs_quotes {
        serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
    } else {
        text.to_owned()
    }
}

/// Return true when an unquoted YAML scalar would parse as null, bool, or a number instead of a string.
fn is_ambiguous_yaml_scalar(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "null"
            | "~"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "y"
            | "n"
            | ".nan"
            | ".inf"
            | "+.inf"
            | "-.inf"
    ) || text.parse::<f64>().is_ok()
        || text.starts_with("0x")
        || text.starts_with("0X")
        || text.starts_with("0o")
        || text.starts_with("0O")
}

#[cfg(test)]
mod tests {
    use super::compact_docx_style_yaml;

    #[test]
    fn compacts_short_docx_style_entries_and_preserves_yaml_semantics() {
        let source = "\
---
lang: zh-CN
papperSettings:
  docxShowLineNumbers: false
  docxStyle:
    标题 1:
      alignment: center
    标题 2:
      fontSize: 15pt
      paragraphSpacing:
        after: 0.5 lines
        before: 0.5 lines
    Imported 1:
      alignment: left
      basedOn: Body Text
      firstLineIndentChars: \"2.0\"
      fontColor: \"#115588\"
      fontFamily:
        chinese: 黑体
        western: Times New Roman
      fontSize: 14pt
      paragraphSpacing:
        after: 0pt
        before: 0pt
      type: paragraph
  docxFooter:
    alignment: center
    content: ''
---

Body
";
        let compacted = compact_docx_style_yaml(source);
        assert!(compacted.contains("    标题 1: {alignment: center}\n"));
        assert!(compacted.contains(
            "    标题 2: {fontSize: 15pt, paragraphSpacing: {after: 0.5 lines, before: 0.5 lines}}\n"
        ));
        assert!(compacted.contains("      fontFamily: {chinese: 黑体, western: Times New Roman}\n"));
        assert!(compacted.contains("      fontColor: \"#115588\"\n"));
        assert!(compacted.contains("      firstLineIndentChars: \"2.0\"\n"));

        let before_yaml: serde_yaml::Value =
            serde_yaml::from_str(source.strip_prefix("---\n").unwrap().split("\n---\n").next().unwrap())
                .unwrap();
        let after_yaml: serde_yaml::Value = serde_yaml::from_str(
            compacted
                .strip_prefix("---\n")
                .unwrap()
                .split("\n---\n")
                .next()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(before_yaml, after_yaml);
    }
}
