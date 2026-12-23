//! Optional post-build field and directory refresh using desktop Microsoft Word on Windows.

use anyhow::{Context, Result, bail};
use std::path::Path;

#[cfg(windows)]
const UPDATE_SCRIPT: &str = include_str!("update_word_fields.ps1");

/// Update Word directories, PAGEREF, and other fields in-place via local Microsoft Word.
pub(crate) fn update_docx_fields(output: &Path, verbose: bool) -> Result<()> {
    #[cfg(not(windows))]
    {
        let _ = (output, verbose);
        bail!("--update-fields requires Windows with desktop Microsoft Word installed");
    }

    #[cfg(windows)]
    {
        use papper_core::paths::atomic_write;
        use serde_json::{Value, json};
        use std::process::Command;
        use std::time::{SystemTime, UNIX_EPOCH};

        let temp = tempfile::Builder::new()
            .prefix("papper-word-fields-")
            .tempdir()
            .context("Failed to create temporary directory for Word field update")?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let owned = temp
            .path()
            .join(format!("word-owned-{}-{stamp:x}.docx", std::process::id()));
        let script = temp.path().join("update_word_fields.ps1");
        let request = temp.path().join("request.json");
        let result_path = temp.path().join("result.json");

        std::fs::write(&script, UPDATE_SCRIPT)
            .context("Failed to stage Word field-update script")?;
        let payload = json!({
            "source": output,
            "owned": owned,
            "result": result_path,
        });
        std::fs::write(&request, serde_json::to_vec(&payload)?)
            .context("Failed to write Word field-update request")?;

        if verbose {
            eprintln!(
                "[DEBUG] Updating Word fields for {} via Microsoft Word",
                output.display()
            );
        }
        let completed = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .arg("-RequestPath")
            .arg(&request)
            .output()
            .context("Failed to invoke Windows PowerShell for --update-fields")?;

        if !completed.status.success() {
            let stdout = String::from_utf8_lossy(&completed.stdout);
            let stderr = String::from_utf8_lossy(&completed.stderr);
            let detail = format!("{stdout}{stderr}").trim().to_string();
            bail!("Word field update failed (--update-fields): {detail}");
        }

        let summary_raw = std::fs::read_to_string(&result_path)
            .context("Word field update did not produce a status report")?;
        let summary: Value = serde_json::from_str(summary_raw.trim_start_matches('\u{feff}'))
            .context("Invalid Word field-update status report")?;
        let passes = summary["passes"].as_u64().unwrap_or(0);
        let pages = summary["pages"].as_u64().unwrap_or(0);
        let stabilized = summary["stabilized"].as_bool().unwrap_or(false);

        let updated_bytes = std::fs::read(&owned)
            .context("Failed to read updated DOCX produced by Microsoft Word")?;
        atomic_write(output, &updated_bytes).with_context(|| {
            format!(
                "Could not replace output {}; close applications locking it and retry",
                output.display()
            )
        })?;

        if !stabilized {
            eprintln!(
                "[WARN] Word field pagination did not fully stabilize after {passes} pass(es) ({pages} page(s))"
            );
        } else {
            println!(
                "[DOCX] Updated Word fields and directories ({pages} page(s), {passes} pass(es))"
            );
        }
        Ok(())
    }
}
