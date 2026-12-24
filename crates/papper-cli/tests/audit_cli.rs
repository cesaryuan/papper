//! CLI-level safety and argument-validation regression tests for `papper audit`.

use std::process::{Command, Output};

fn run_audit(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_papper"))
        .arg("audit")
        .args(args)
        .env("PAPPER_DISABLE_UPDATE_CHECK", "1")
        .output()
        .expect("papper audit must execute")
}

/// P0 safety guard: audit must refuse to overwrite the manuscript, included chapters, or colliding outputs.
#[test]
fn audit_refuses_to_overwrite_inputs_or_colliding_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let chapter = dir.path().join("chapter.md");
    let main_md = dir.path().join("manuscript.md");
    let chapter_body = "# Introduction\n\nBridge monitoring evaluates structural stiffness under load.\n";
    let main_body = "---\ntitle: Demo\n---\n\n[]{t=\"include\" path=\"chapter.md\"}\n";
    std::fs::write(&chapter, chapter_body).unwrap();
    std::fs::write(&main_md, main_body).unwrap();

    // 1. -o pointing at manuscript itself
    let out1 = run_audit(&[
        main_md.to_str().unwrap(),
        "--json",
        "-o",
        main_md.to_str().unwrap(),
    ]);
    assert!(!out1.status.success());
    assert_eq!(std::fs::read_to_string(&main_md).unwrap(), main_body);

    // 2. --candidates pointing at included chapter
    let out2 = run_audit(&[
        main_md.to_str().unwrap(),
        "--candidates",
        chapter.to_str().unwrap(),
    ]);
    assert!(!out2.status.success());
    assert_eq!(std::fs::read_to_string(&chapter).unwrap(), chapter_body);

    // 3. --candidates and -o pointing at the same file
    let shared = dir.path().join("same.json");
    let out3 = run_audit(&[
        main_md.to_str().unwrap(),
        "--json",
        "--candidates",
        shared.to_str().unwrap(),
        "-o",
        shared.to_str().unwrap(),
    ]);
    assert!(!out3.status.success());
    assert!(!shared.exists());
}

/// Parent detect flags placed before a subcommand must error explicitly rather than being silently ignored.
#[test]
fn parent_flags_before_subcommand_are_rejected() {
    let out = run_audit(&["--json", "profiles"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("subcommand"));
}
