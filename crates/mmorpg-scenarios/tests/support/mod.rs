//! Shared by the scenario golden tests: the checked-in scenario files and the report checks.

use std::path::{Path, PathBuf};

use mmorpg_scenarios::Report;
use serde_json::Value;

/// The `scenarios/<tool>/*.toml` files, sorted.
pub fn scenario_files(tool: &str) -> Vec<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("scenarios")
        .join(tool);
    let mut files = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .collect::<Vec<_>>();
    files.sort();
    assert!(!files.is_empty(), "no scenarios in {}", directory.display());
    files
}

/// `report` passes and reproduces the scenario's `.expected` file byte for byte, or rewrites it.
pub fn check_golden(path: &Path, report: &Report) -> Result<(), String> {
    let actual = report.to_text();
    let expected_path = path.with_extension("expected");
    if updating() {
        std::fs::write(&expected_path, &actual).map_err(|error| error.to_string())?;
    } else {
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
        if expected != actual {
            return Err(format!(
                "scenario output changed; rerun with MMORPG_SCENARIOS_UPDATE=1 if intentional:\n\
                 --- expected\n{expected}--- actual\n{actual}"
            ));
        }
    }
    if !report.passed() {
        return Err(format!("checked-in scenario must pass:\n{actual}"));
    }
    check_json_matches_text(report);
    Ok(())
}

/// Whether expected outputs are being rewritten instead of compared.
fn updating() -> bool {
    std::env::var_os("MMORPG_SCENARIOS_UPDATE").is_some() || mmorpg_core::golden::updating()
}

/// `report`'s JSON lines agree with its text lines and end with its result.
fn check_json_matches_text(report: &Report) {
    let json = report.to_json_lines();
    let lines = json
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), report.to_text().lines().count());
    let result = lines.last().unwrap();
    assert_eq!(result["type"], "result");
    assert_eq!(result["passed"], report.passed());
}
