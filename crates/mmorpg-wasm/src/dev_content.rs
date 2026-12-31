//! The tuning loop's browser half (#1591), only in the dev build (`bun run dev`, the
//! `dev-content` feature): the page hands over the content files edited since the dev server
//! started, as `{path under content/: text}` JSON, and these exports check them with the zone's
//! own loaders or install them before anything reads content. Every answer is a JSON report:
//! `{"applied": [paths], "ignored": [paths], "errors": [messages]}`, where `ignored` lists edits
//! no tuning loader reads (they need a rebuild).

use std::collections::BTreeMap;

use mmorpg_greyhaven::sources::{self as content_sources, Sources};
use wasm_bindgen::prelude::wasm_bindgen;

fn report(applied: &BTreeMap<String, String>, ignored: &[String], errors: &[String]) -> String {
    serde_json::json!({
        "applied": applied.keys().collect::<Vec<_>>(),
        "ignored": ignored,
        "errors": errors,
    })
    .to_string()
}

fn plan(edited: &str) -> Result<content_sources::Plan, String> {
    serde_json::from_str::<BTreeMap<String, String>>(edited)
        .map(content_sources::plan)
        .map_err(|error| format!("edited content: {error}"))
}

/// Checks the edited files without touching this module's content.
#[wasm_bindgen(js_name = devCheckContent)]
#[must_use]
pub fn dev_check_content(edited: &str) -> String {
    match plan(edited) {
        Ok(plan) => report(
            &plan.changed,
            &plan.ignored,
            &content_sources::check(Sources::overriding(&plan.changed)),
        ),
        Err(error) => report(&BTreeMap::new(), &[], &[error]),
    }
}

/// Installs the edited files as this module's tuning content when they check clean; call it
/// before anything reads content. With errors, the module keeps the compiled-in content.
#[wasm_bindgen(js_name = devInstallContent)]
#[must_use]
pub fn dev_install_content(edited: &str) -> String {
    match plan(edited) {
        Ok(plan) if plan.changed.is_empty() => report(&plan.changed, &plan.ignored, &[]),
        Ok(plan) => {
            let applied = plan.changed.clone();
            match content_sources::install(plan.changed) {
                Ok(()) => report(&applied, &plan.ignored, &[]),
                Err(error) => report(&BTreeMap::new(), &plan.ignored, &[error]),
            }
        }
        Err(error) => report(&BTreeMap::new(), &[], &[error]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_reports_errors_and_edits_that_need_a_rebuild() {
        let edited = serde_json::json!({
            "greyhaven/waystones.json": "{\"version\": 1}",
            "greyhaven/fort-bodies.json": "{}",
        })
        .to_string();
        let report: serde_json::Value = serde_json::from_str(&dev_check_content(&edited)).unwrap();
        assert_eq!(
            report["applied"],
            serde_json::json!(["greyhaven/waystones.json"])
        );
        assert_eq!(
            report["ignored"],
            serde_json::json!(["greyhaven/fort-bodies.json"])
        );
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1);
        assert!(
            errors[0]
                .as_str()
                .unwrap()
                .starts_with("greyhaven/waystones.json: ")
        );
    }

    #[test]
    fn an_install_with_errors_keeps_the_compiled_content() {
        let edited = serde_json::json!({ "greyhaven/region.json": "[]" }).to_string();
        let report: serde_json::Value =
            serde_json::from_str(&dev_install_content(&edited)).unwrap();
        assert_eq!(report["applied"], serde_json::json!([]));
        assert_eq!(report["errors"].as_array().unwrap().len(), 1);
    }
}
