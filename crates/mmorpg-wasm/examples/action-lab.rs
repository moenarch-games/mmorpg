//! `cargo run -p mmorpg-wasm --locked --example action-lab -- promote <promotion.json>`
//!
//! Turns a promotion the Action Lab exported (#383, Atlas 5.6.7) into a reviewable change in this
//! checkout: the edited rule files under `content/fight/`, a promotion record and a pull request
//! description. It never commits, pushes or publishes anything; production rules change only when
//! the resulting pull request is reviewed and merged.
//!
//! Exit status: 0 when the files were written, 2 for usage errors or a
//! request the checkout refuses.

use std::path::Path;
use std::process::ExitCode;

use mmorpg_wasm::lab_promotion::{self, CONTENT, RECORDS, Request};

const USAGE: &str =
    "usage: cargo run -p mmorpg-wasm --locked --example action-lab -- promote <promotion.json>";

fn promote(path: &str) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let promotion = lab_promotion::promote(&Request::parse(&text)?)?;
    let write = |relative: &str, text: &str| {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, text).map_err(|error| format!("{relative}: {error}"))
    };
    let mut changed = Vec::new();
    for (path, text) in &promotion.files {
        let path = format!("{CONTENT}/{path}");
        write(&path, text)?;
        changed.push(path);
    }
    let record = format!("{RECORDS}/{}.json", promotion.slug);
    write(&record, &promotion.record)?;
    changed.push(record);
    let body = format!("target/action-lab/{}.md", promotion.slug);
    write(&body, &promotion.body)?;
    let slug = &promotion.slug;
    println!(
        "Wrote {changed} and {body}.\n\
         Production rules change only when a reviewed pull request merges. Next:\n\n  \
         cargo test -p mmorpg-core --locked\n  \
         git switch -c action-lab/{slug}\n  \
         git add {changed}\n  \
         git commit -m {title:?}\n  \
         git push -u origin action-lab/{slug}\n  \
         gh pr create --title {title:?} --body-file {body}",
        changed = changed.join(" "),
        title = promotion.title,
    );
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [command, path] = arguments.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if command != "promote" {
        eprintln!("unknown command {command}\n{USAGE}");
        return ExitCode::from(2);
    }
    match promote(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("action-lab promote: {error}");
            ExitCode::from(2)
        }
    }
}
