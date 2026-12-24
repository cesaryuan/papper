//! Native CLI handlers for `papper audit` (detect, candidates, report, calibrate, profiles).

use crate::{AuditArgs, AuditCommand, AuditReportFormat};
use anyhow::{Context, Result, ensure};
use papper_audit::calibrate::calibrate_from_markdown_dir;
use papper_audit::candidates::CandidateBundle;
use papper_audit::profile::AuditProfile;
use papper_audit::report::{ReportFormat, render_comparison_report};
use papper_audit::{AuditOptions, AuditReport, audit_file, format_text_report};
use papper_core::paths::{atomic_write, canonical_project};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Dispatch `papper audit` subcommands or default manuscript auditing.
pub fn run(args: AuditArgs) -> Result<()> {
    if let Some(sub) = args.command {
        return match sub {
            AuditCommand::Report(rep) => run_report(rep),
            AuditCommand::Calibrate(cal) => run_calibrate(cal),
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

    if let Some(cand_path) = args.candidates
        && let Some(bundle) = candidates
    {
        let payload = serde_json::to_string_pretty(&bundle)?;
        atomic_write(&cand_path, payload.as_bytes())
            .with_context(|| format!("Failed to write candidates JSON to {}", cand_path.display()))?;
        eprintln!(
            "[audit] Wrote semantic candidates ({} term_drift, {} lit_synthesis, {} result_mechanism, {} process_leak, {} para_ending) to {}",
            bundle.term_drift.len(),
            bundle.lit_synthesis.len(),
            bundle.result_mechanism.len(),
            bundle.process_leak.len(),
            bundle.para_ending.len(),
            cand_path.display()
        );
    }

    let rendered = if args.json {
        serde_json::to_string_pretty(&report)? + "\n"
    } else {
        format_text_report(&report, args.max_hits)
    };

    if let Some(out_path) = args.output {
        atomic_write(&out_path, rendered.as_bytes())
            .with_context(|| format!("Failed to write audit report to {}", out_path.display()))?;
    } else {
        std::io::stdout().lock().write_all(rendered.as_bytes())?;
    }
    Ok(())
}

/// Generate a before/after comparison report in Markdown or HTML.
fn run_report(args: crate::AuditReportArgs) -> Result<()> {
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
        Some(
            serde_json::from_str(&raw)
                .with_context(|| format!("Invalid semantic JSON {}", sem_path.display()))?,
        )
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
        atomic_write(&out_path, rendered.as_bytes())
            .with_context(|| format!("Failed to write report to {}", out_path.display()))?;
        eprintln!("[audit] Wrote comparison report to {}", out_path.display());
    } else {
        std::io::stdout().lock().write_all(rendered.as_bytes())?;
    }
    Ok(())
}

/// Calibrate a custom JSON baseline profile from a folder of clean human Markdown files.
fn run_calibrate(args: crate::AuditCalibrateArgs) -> Result<()> {
    let profile_id = args
        .profile_id
        .unwrap_or_else(|| format!("custom-{}", args.lang.to_ascii_lowercase()));
    let domain = args
        .domain
        .unwrap_or_else(|| format!("Custom {} academic corpus", args.lang));
    let profile = calibrate_from_markdown_dir(&args.input, &args.lang, &profile_id, &domain)?;
    let json = serde_json::to_string_pretty(&profile)? + "\n";
    atomic_write(&args.out, json.as_bytes())
        .with_context(|| format!("Failed to write calibrated profile to {}", args.out.display()))?;
    eprintln!(
        "[audit] Calibrated `{}` from {} docs ({} units) -> {}",
        profile.profile_id,
        profile.calibration_corpus.human_docs,
        profile.calibration_corpus.human_units,
        args.out.display()
    );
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
    Ok(if chosen.is_absolute() {
        chosen.to_path_buf()
    } else {
        project.join(chosen)
    })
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
        let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(&raw) else {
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
