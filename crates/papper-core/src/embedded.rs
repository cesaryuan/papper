//! Install an embedded native runtime once, independently of uv's executable copies.

use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::path::PathBuf;

include!(concat!(env!("OUT_DIR"), "/embedded_resources.rs"));

/// Return a previously installed runtime or publish one complete archive atomically.
pub fn runtime_root() -> Result<Option<PathBuf>> {
    if ARCHIVE.is_empty() {
        return Ok(None);
    }
    let parent = crate::paths::home_dir().join("runtime");
    let root = parent.join(ID);
    let ready = |path: &std::path::Path| {
        path.join(".complete").is_file()
            && path.join("pandoc/pandoc-html.yml").is_file()
            && path.join("template/manuscript.md").is_file()
    };
    if ready(&root) {
        return Ok(Some(root));
    }
    std::fs::create_dir_all(&parent)?;
    let temporary = tempfile::Builder::new()
        .prefix("install-")
        .tempdir_in(&parent)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(ARCHIVE))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let relative = entry
            .enclosed_name()
            .context("Embedded runtime contains an unsafe path")?;
        let output = temporary.path().join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(output)?;
            continue;
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&output)?;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = entry.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count])?;
        }
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                std::fs::set_permissions(output, std::fs::Permissions::from_mode(mode & 0o777))?;
            }
        }
    }
    std::fs::write(temporary.path().join(".complete"), ID)?;
    anyhow::ensure!(
        ready(temporary.path()),
        "Embedded archive omitted required authored resources"
    );
    // Concurrent first launches or Windows AV scanners may transiently lock freshly
    // extracted executables. Retry briefly and recover from incomplete targets.
    let mut last_error = None;
    for attempt in 0..8 {
        match std::fs::rename(temporary.path(), &root) {
            Ok(()) => {
                let _ = temporary.keep();
                last_error = None;
                break;
            }
            Err(_) if ready(&root) => {
                last_error = None;
                break;
            }
            Err(error) => {
                let transient = cfg!(windows)
                    && matches!(error.raw_os_error(), Some(5 | 32 | 33 | 183));
                last_error = Some(error);
                if attempt == 4 && root.exists() && !ready(&root) {
                    let _ = std::fs::remove_dir_all(&root);
                } else if !transient {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
            }
        }
    }
    if let Some(error) = last_error {
        return Err(error)
            .context("Could not install embedded runtime; preserving existing files");
    }
    Ok(Some(root))
}
