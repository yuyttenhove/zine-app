//! The release executable's display-free export/check workflow, including path safety.
use std::{path::Path, process::Command};
use zine::{model::*, storage::save_project};
fn run(args: &[&Path]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_zine"))
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap()
}
#[test]
fn headless_pdfx_export_report_and_checks_preserve_sources_and_reject_report_aliases() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("A project with spaces.zine");
    let output = directory.path().join("Print.pdf");
    let report = directory.path().join("checks.json");
    let mut document = Document::default();
    document.pages.truncate(1);
    save_project(&project, &document).unwrap();
    let original = std::fs::read(&project).unwrap();
    let exported = run(&[
        Path::new("--export-pdf"),
        &project,
        &output,
        Path::new("--pdfx-4"),
        Path::new("--report"),
        &report,
    ]);
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let checks: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    assert_eq!(checks["passed"], true);
    assert_eq!(checks["independently_certified"], false);
    assert!(run(&[Path::new("--check-pdfx4"), &output]).status.success());
    assert_eq!(std::fs::read(&project).unwrap(), original);
    #[cfg(unix)]
    {
        // Canonical paths do not identify hard links. Replacing the report's
        // directory entry must not truncate the source file behind the link.
        let linked = directory.path().join("linked-report.json");
        std::fs::hard_link(&project, &linked).unwrap();
        assert!(run(&[
            Path::new("--check-pdfx4"),
            &output,
            Path::new("--report"),
            &linked
        ])
        .status
        .success());
        assert_eq!(std::fs::read(&project).unwrap(), original);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(linked).unwrap()).unwrap()
                ["passed"],
            true
        );
    }
    let new_output = directory.path().join("New.pdf");
    let alias = directory.path().join(".").join("New.pdf");
    let rejected = run(&[
        Path::new("--export-pdf"),
        &project,
        &new_output,
        Path::new("--pdfx-4"),
        Path::new("--report"),
        &alias,
    ]);
    assert!(!rejected.status.success());
    assert!(!new_output.exists());
    let review = run(&[
        Path::new("--export-pdf"),
        &project,
        &output,
        Path::new("--cmyk"),
    ]);
    assert!(review.status.success());
    let checked = run(&[
        Path::new("--check-pdfx4"),
        &output,
        Path::new("--report"),
        &report,
    ]);
    assert!(!checked.status.success());
    let checks: serde_json::Value =
        serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
    assert_eq!(checks["passed"], false);
}
