//! Display-free export and built-in PDF/X checks for print workflows and CI.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use zine::{export::export_pdf, model::PrintColorMode, pdfx, storage};

const HELP: &str = "Zine — photo publications\n\n  zine [--project] PROJECT.zine\n  zine --export-pdf PROJECT.zine OUTPUT.pdf [--pdfx-4|--cmyk|--rgb] [--report REPORT.json]\n  zine --check-pdfx4 FILE.pdf [--report REPORT.json]\n  zine --version\n\nPDF/X checks cover Zine's generated subset; a pass is not independent ISO certification.\n";
fn same(a: &Path, b: &Path) -> bool {
    let normalized = |path: &Path| {
        path.canonicalize().unwrap_or_else(|_| {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf())
                .join(path.file_name().unwrap_or_default())
        })
    };
    normalized(a) == normalized(b)
}

fn report(report: &pdfx::Report, output: Option<&Path>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?;
    if let Some(output) = output {
        use std::io::Write;
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary = parent.join(format!(".zine-report-{}-{stamp}.tmp", std::process::id()));
        let result = (|| -> Result<(), std::io::Error> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temporary, output)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|e| format!("Cannot write check report: {e}"))?;
    }
    println!("{}", String::from_utf8_lossy(&bytes));
    report.ensure_passed()
}
fn options(args: &[OsString]) -> Result<(Option<PrintColorMode>, Option<PathBuf>), String> {
    let mut mode = None;
    let mut report = None;
    let mut index = 0;
    while index < args.len() {
        let requested = match args[index].to_str() {
            Some("--pdfx-4") => Some(PrintColorMode::PdfX4),
            Some("--cmyk") => Some(PrintColorMode::Cmyk),
            Some("--rgb") => Some(PrintColorMode::Rgb),
            Some("--report") => {
                index += 1;
                if report.is_some() {
                    return Err("Specify --report only once".into());
                }
                report = Some(
                    args.get(index)
                        .map(PathBuf::from)
                        .ok_or("Missing report path")?,
                );
                None
            }
            _ => return Err(format!("Unknown option {}", args[index].to_string_lossy())),
        };
        if let Some(requested) = requested {
            if mode.replace(requested).is_some() {
                return Err("Choose one export color/standard option".into());
            }
        }
        index += 1;
    }
    Ok((mode, report))
}
pub fn run(args: &[OsString]) -> Option<Result<(), String>> {
    match args.first().and_then(|a| a.to_str()) {
        Some("--help" | "-h") => {
            print!("{HELP}");
            Some(Ok(()))
        }
        Some("--version" | "-V") => {
            println!("Zine {}", env!("CARGO_PKG_VERSION"));
            Some(Ok(()))
        }
        Some("--export-pdf") => Some((|| {
            let project = PathBuf::from(args.get(1).ok_or("Missing project path")?);
            let output = PathBuf::from(args.get(2).ok_or("Missing PDF destination")?);
            let (mode, report_path) = options(&args[3..])?;
            let mut doc = storage::load_project(&project)?;
            if let Some(mode) = mode {
                doc.settings.print.mode = mode;
            }
            if let Some(report) = &report_path {
                if same(report, &project)
                    || same(report, &output)
                    || doc
                        .assets
                        .iter()
                        .any(|a| same(report, &storage::asset_path(&project, a)))
                {
                    return Err(
                        "Choose a report path separate from PDF, project and original images"
                            .into(),
                    );
                }
                if doc.settings.print.mode != PrintColorMode::PdfX4 {
                    return Err("--report requires PDF/X-4 export".into());
                }
            }
            export_pdf(&doc, &project, &output)?;
            if doc.settings.print.mode == PrintColorMode::PdfX4 {
                report(&pdfx::audit_file(&output)?, report_path.as_deref())?;
            } else {
                println!("Exported {}", output.display());
            }
            Ok(())
        })()),
        Some("--check-pdfx4") => Some((|| {
            let file = PathBuf::from(args.get(1).ok_or("Missing PDF path")?);
            let (mode, output) = options(&args[2..])?;
            if mode.is_some() {
                return Err("Export mode flags do not apply to checks".into());
            }
            if output.as_deref().is_some_and(|output| same(output, &file)) {
                return Err("Report must not overwrite the PDF".into());
            }
            report(&pdfx::audit_file(&file)?, output.as_deref())
        })()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headless_options_reject_conflicts_and_missing_values() {
        let args = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(options(&args(&["--rgb", "--pdfx-4"])).is_err());
        assert!(options(&args(&["--report"])).is_err());
        assert!(options(&args(&["--unknown"])).is_err());
        assert_eq!(
            options(&args(&["--pdfx-4", "--report", "checks.json"])).unwrap(),
            (
                Some(PrintColorMode::PdfX4),
                Some(PathBuf::from("checks.json"))
            )
        );
    }
}
