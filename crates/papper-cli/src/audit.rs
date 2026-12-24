//! Native CLI handlers for `papper audit` (detect, candidates, report, calibrate, discover, profiles).

use crate::{AuditArgs, AuditCommand, AuditReportFormat};
use anyhow::{Context, Result, bail, ensure};
use papper_audit::calibrate::calibrate_from_markdown_dir;
use papper_audit::candidates::CandidateBundle;
use papper_audit::discover::{discover_from_dirs, format_discover_report};
use papper_audit::profile::AuditProfile;
use papper_audit::report::{ReportFormat, render_comparison_report};
use papper_audit::{AuditOptions, AuditReport, audit_file, format_text_report};
use papper_core::paths::{atomic_write, canonical_project};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Dispatch `papper audit` subcommands or default manuscript auditing.
pub fn run(args: AuditArgs) -> Result<()> {
    if let Some(sub) = args.command {
        // Reject parent-level detect options when invoking a subcommand so flags are never silently ignored.
        ensure!(
            args.markdown.is_none()
                && args.manuscript.is_none()
                && args.profile.is_none()
                && args.lang.is_none()
                && !args.section_breakdown
                && !args.json
                && args.candidates.is_none()
                && args.output.is_none(),
            "Do not place detect options before a subcommand; pass subcommand flags after `report`, `calibrate`, `discover`, or `profiles`."
        );
        return match sub {
            AuditCommand::Report(rep) => run_report(rep),
            AuditCommand::Calibrate(cal) => run_calibrate(cal),
            AuditCommand::Discover(disc) => run_discover(disc),
            AuditCommand::Profiles => run_profiles(),
        };
    }

    let project = canonical_project(&std::env::current_dir()?)?;
    let source = resolve_manuscript_path(args.markdown.as_deref(), args.manuscript.as_deref(), &project)?;
    ensure!(
        source.is_file(),
        "Markdown file not found: {}",
        source.display()
    );

    let style_lang = discover_style_lang(&source, &project);
    let options = AuditOptions {
        profile: args.profile,
        lang_override: args.lang,
        style_lang,
        section_breakdown: args.section_breakdown,
        max_hits_per_rule: args.max_hits,
    };

    let want_candidates = args.candidates.is_some();
    let (report, candidates) = audit_file(&source, Some(&project), &options, want_candidates)?;

    // P0 safety guard: reject any output colliding with the manuscript, included chapters, or another output.
    let mut protected_inputs = vec![source.clone()];
    protected_inputs.extend(report.included_files.iter().cloned());
    let mut outputs = Vec::new();
    if let Some(cand_path) = &args.candidates {
        outputs.push(resolve_rel(cand_path, &project));
    }
    if let Some(out_path) = &args.output {
        outputs.push(resolve_rel(out_path, &project));
    }
    ensure_no_output_conflicts(&protected_inputs, &outputs)?;

    if let Some(cand_path) = args.candidates
        && let Some(bundle) = candidates
    {
        let cand_abs = resolve_rel(&cand_path, &project);
        let payload = serde_json::to_string_pretty(&bundle)?;
        atomic_write(&cand_abs, payload.as_bytes())
            .with_context(|| format!("Failed to write candidates JSON to {}", cand_abs.display()))?;
        eprintln!(
            "[audit] Wrote semantic candidates ({} term_drift, {} lit_synthesis, {} result_mechanism, {} process_leak, {} para_ending) to {}",
            bundle.term_drift.len(),
            bundle.lit_synthesis.len(),
            bundle.result_mechanism.len(),
            bundle.process_leak.len(),
            bundle.para_ending.len(),
            cand_abs.display()
        );
    }

    let rendered = if args.json {
        serde_json::to_string_pretty(&report)? + "\n"
    } else {
        format_text_report(&report, args.max_hits)
    };

    if let Some(out_path) = args.output {
        let out_abs = resolve_rel(&out_path, &project);
        atomic_write(&out_abs, rendered.as_bytes())
            .with_context(|| format!("Failed to write audit report to {}", out_abs.display()))?;
    } else {
        std::io::stdout().lock().write_all(rendered.as_bytes())?;
    }
    Ok(())
}

/// Generate a before/after comparison report in Markdown or HTML.
fn run_report(args: crate::AuditReportArgs) -> Result<()> {
    let project = canonical_project(&std::env::current_dir()?)?;
    let mut protected_inputs = vec![
        resolve_rel(&args.before_md, &project),
        resolve_rel(&args.after_md, &project),
        resolve_rel(&args.before_json, &project),
        resolve_rel(&args.after_json, &project),
    ];
    if let Some(sem_path) = &args.semantic {
        protected_inputs.push(resolve_rel(sem_path, &project));
    }
    if let Some(out_path) = &args.out {
        ensure_no_output_conflicts(&protected_inputs, &[resolve_rel(out_path, &project)])?;
    }

    let before_text = std::fs::read_to_string(&args.before_md)
        .with_context(|| format!("Failed to read {}", args.before_md.display()))?;
    let after_text = std::fs::read_to_string(&args.after_md)
        .with_context(|| format!("Failed to read {}", args.after_md.display()))?;
    let before: AuditReport = serde_json::from_str(
        &std::fs::read_to_string(&args.before_json)
            .with_context(|| format!("Failed to read {}", args.before_json.display()))?,
    )
    .with_context(|| format!("Invalid before audit JSON: {}", args.before_json.display()))?;
    let after: AuditReport = serde_json::from_str(
        &std::fs::read_to_string(&args.after_json)
            .with_context(|| format!("Failed to read {}", args.after_json.display()))?,
    )
    .with_context(|| format!("Invalid after audit JSON: {}", args.after_json.display()))?;

    let semantic: Option<CandidateBundle> = if let Some(sem_path) = &args.semantic {
        let raw = std::fs::read_to_string(sem_path)
            .with_context(|| format!("Failed to read semantic JSON {}", sem_path.display()))?;
        let bundle: CandidateBundle = serde_json::from_str(&raw)
            .with_context(|| format!("Invalid semantic JSON {}", sem_path.display()))?;
        bundle.validate_labels()?;
        Some(bundle)
    } else {
        None
    };

    let fmt = match args.format {
        AuditReportFormat::Md => ReportFormat::Markdown,
        AuditReportFormat::Html => ReportFormat::Html,
    };
    let rendered = render_comparison_report(
        &before_text,
        &after_text,
        &before,
        &after,
        semantic.as_ref(),
        fmt,
    );

    if let Some(out_path) = args.out {
        let out_abs = resolve_rel(&out_path, &project);
        atomic_write(&out_abs, rendered.as_bytes())
            .with_context(|| format!("Failed to write report to {}", out_abs.display()))?;
        eprintln!("[audit] Wrote comparison report to {}", out_abs.display());
    } else {
        std::io::stdout().lock().write_all(rendered.as_bytes())?;
    }
    Ok(())
}

/// Calibrate a custom JSON baseline profile from a folder of clean human Markdown files.
fn run_calibrate(args: crate::AuditCalibrateArgs) -> Result<()> {
    let project = canonical_project(&std::env::current_dir()?)?;
    let out_abs = resolve_rel(&args.out, &project);
    let in_abs = resolve_rel(&args.input, &project);
    ensure_output_not_inside_existing_file(&in_abs, &out_abs)?;

    let profile_id = args
        .profile_id
        .unwrap_or_else(|| format!("custom-{}", args.lang.to_ascii_lowercase()));
    let domain = args
        .domain
        .unwrap_or_else(|| format!("Custom {} academic corpus", args.lang));
    let profile = calibrate_from_markdown_dir(&in_abs, &args.lang, &profile_id, &domain)?;
    let json = serde_json::to_string_pretty(&profile)? + "\n";
    atomic_write(&out_abs, json.as_bytes())
        .with_context(|| format!("Failed to write calibrated profile to {}", out_abs.display()))?;
    eprintln!(
        "[audit] Calibrated `{}` from {} docs ({} units) -> {}",
        profile.profile_id,
        profile.calibration_corpus.human_docs,
        profile.calibration_corpus.human_units,
        out_abs.display()
    );
    Ok(())
}

/// Run unsupervised bottom-up feature discovery between human and AI Markdown directories.
fn run_discover(args: crate::AuditDiscoverArgs) -> Result<()> {
    let project = canonical_project(&std::env::current_dir()?)?;
    if let Some(out_path) = &args.out {
        let out_abs = resolve_rel(out_path, &project);
        ensure_output_not_inside_existing_file(&resolve_rel(&args.human, &project), &out_abs)?;
        ensure_output_not_inside_existing_file(&resolve_rel(&args.ai, &project), &out_abs)?;
    }

    let report = discover_from_dirs(&args.human, &args.ai, &args.lang, args.min_df, args.top)?;
    let rendered = if args.json {
        serde_json::to_string_pretty(&report)? + "\n"
    } else {
        format_discover_report(&report)
    };
    if let Some(out_path) = args.out {
        let out_abs = resolve_rel(&out_path, &project);
        atomic_write(&out_abs, rendered.as_bytes())
            .with_context(|| format!("Failed to write discovery report to {}", out_abs.display()))?;
        eprintln!("[audit] Wrote discovery report to {}", out_abs.display());
    } else {
        std::io::stdout().lock().write_all(rendered.as_bytes())?;
    }
    Ok(())
}

/// Print available built-in discipline baseline profiles.
fn run_profiles() -> Result<()> {
    let mut out = String::from("Built-in `papper audit` baseline profiles:\n\n");
    for name in AuditProfile::builtin_names() {
        let p = AuditProfile::from_builtin(name)?;
        out.push_str(&format!(
            "- `{}` ({}): {}\n  Calibrated on {} human docs ({} units), {} paired triplets\n",
            p.profile_id,
            p.language,
            p.domain,
            p.calibration_corpus.human_docs,
            p.calibration_corpus.human_units,
            p.calibration_corpus.paired_triplets,
        ));
    }
    std::io::stdout().lock().write_all(out.as_bytes())?;
    Ok(())
}

/// Resolve a relative path against `project`.
fn resolve_rel(path: &Path, project: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.join(path)
    }
}

/// Normalize a path into a canonical file identity (handling non-existent outputs via canonical parent
/// and case-folding on Windows) so path-conflict checks catch aliases reliably.
fn normalized_identity(path: &Path) -> PathBuf {
    let resolved = if let Ok(canon) = std::fs::canonicalize(path) {
        canon
    } else if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        match std::fs::canonicalize(parent) {
            Ok(canon_parent) => canon_parent.join(name),
            Err(_) => path.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    };
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if cfg!(windows) {
        PathBuf::from(stripped.to_ascii_lowercase())
    } else {
        PathBuf::from(stripped)
    }
}

/// Reject any output colliding with any protected input file or with another output path.
fn ensure_no_output_conflicts(inputs: &[PathBuf], outputs: &[PathBuf]) -> Result<()> {
    let input_ids: HashSet<PathBuf> = inputs.iter().map(|p| normalized_identity(p)).collect();
    let mut seen_outputs: HashSet<PathBuf> = HashSet::new();

    for out in outputs {
        let id = normalized_identity(out);
        if input_ids.contains(&id) {
            bail!(
                "Refusing to overwrite input file with audit output: {}",
                out.display()
            );
        }
        if !seen_outputs.insert(id) {
            bail!(
                "Multiple audit outputs point to the same file: {}",
                out.display()
            );
        }
    }
    Ok(())
}

/// Prevent writing a `.md` output inside an input corpus directory where it could overwrite an existing source.
fn ensure_output_not_inside_existing_file(input_dir: &Path, out_path: &Path) -> Result<()> {
    if out_path.is_file() {
        let in_id = normalized_identity(input_dir);
        let out_id = normalized_identity(out_path);
        if out_id.starts_with(&in_id)
            && out_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            bail!(
                "Refusing to overwrite Markdown corpus file inside {}: {}",
                input_dir.display(),
                out_path.display()
            );
        }
    }
    Ok(())
}

/// Resolve positional or `-m` manuscript path with the same fallback as `papper build`.
fn resolve_manuscript_path(
    positional: Option<&Path>,
    flag: Option<&Path>,
    project: &Path,
) -> Result<PathBuf> {
    ensure!(
        positional.is_none() || flag.is_none(),
        "Specify the manuscript file either positionally or with --manuscript, not both."
    );
    let default_source = std::env::var_os("PMT_MANUSCRIPT_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("manuscript.md"));
    let chosen = flag.or(positional).unwrap_or(&default_source);
    Ok(resolve_rel(chosen, project))
}

/// Read `pandocMetadata.lang` (or top-level `lang`) from `style.yml` if present next to the manuscript.
fn discover_style_lang(manuscript: &Path, project: &Path) -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(parent) = manuscript.parent() {
        candidates.push(parent.join("style.yml"));
    }
    let proj_style = project.join("style.yml");
    if !candidates.contains(&proj_style) {
        candidates.push(proj_style);
    }
    for path in candidates {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(cleaned) else {
            continue;
        };
        if let Some(s) = val
            .get("pandocMetadata")
            .and_then(|m| m.get("lang"))
            .and_then(|v| v.as_str())
            .or_else(|| val.get("lang").and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_owned());
        }
    }
    None
}
