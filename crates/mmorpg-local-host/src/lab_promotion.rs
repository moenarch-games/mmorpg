//! Promoting an approved Action Lab configuration (#383, Atlas 5.6.7).
//!
//! The lab never changes production rules. A developer explicitly picks a saved configuration
//! version in the browser and exports a [`Request`]. The
//! `cargo run -p mmorpg-wasm --example action-lab -- promote` tool then, in a checkout,
//! re-validates it, replays its scenario under the production rules and the candidate, writes its
//! edits into the rule files under `content/fight/` and writes a promotion [`Record`] plus a pull
//! request description. The change becomes gameplay only when that pull request is reviewed and
//! merged; the record keeps what was replaced for comparison and rollback.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lab_diagnostics::{Finding, Severity};
use crate::lab_experiment::{self, Config, Edit, Run, ScenarioFile, identity};

/// The `format` of a promotion request the lab exports.
pub const REQUEST_FORMAT: &str = "mmorpg-fight-lab-promotion";
/// The `format` of a checked-in promotion record.
pub const RECORD_FORMAT: &str = "mmorpg-fight-lab-promotion-record";
/// Where the rule files live, relative to the repository root.
pub const CONTENT: &str = "content";
/// Where promotion records live, relative to the repository root.
pub const RECORDS: &str = "crates/mmorpg-wasm/promotions";

/// A saved configuration version a developer chose to promote, with the scenario that is its
/// evidence.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub format: String,
    /// The saved version's number under its configuration name.
    pub version: u32,
    /// The identity of the production rules the lab compared against.
    pub production: String,
    pub config: Config,
    pub scenario: ScenarioFile,
    /// Why this should become gameplay, for the pull request.
    pub note: String,
}

/// A checked-in promotion: the values it replaced, the ones it wrote and the scenario that shows
/// the difference. The lab imports it as A/B.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    pub format: String,
    pub name: String,
    pub version: u32,
    pub identity: String,
    pub note: String,
    /// The replaced values as edits, which bring the previous rules back.
    pub previous: Config,
    pub promoted: Config,
    pub scenario: ScenarioFile,
    pub diverges_at: Option<u64>,
}

/// The files a promotion writes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Promotion {
    /// A branch-name-safe name: the configuration's name and version.
    pub slug: String,
    /// Each changed rule file, its path under [`CONTENT`] and its new text.
    pub files: Vec<(String, String)>,
    /// The record, as pretty JSON, for `{RECORDS}/{slug}.json`.
    pub record: String,
    pub title: String,
    /// The pull request description.
    pub body: String,
}

impl Request {
    pub fn parse(json: &str) -> Result<Self, String> {
        let request: Self =
            serde_json::from_str(json).map_err(|error| format!("promotion: {error}"))?;
        if request.format != REQUEST_FORMAT {
            return Err(format!(
                "promotion format {:?} is not {REQUEST_FORMAT:?}",
                request.format
            ));
        }
        Ok(request)
    }
}

/// `text` as lowercase words joined by `-`.
#[must_use]
pub fn slug(text: &str) -> String {
    let mut slug = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

/// The shipped value `edit` replaces.
fn shipped(edit: &Edit) -> Result<Value, String> {
    let files = mmorpg_core::authoring::fight_rule_files();
    let text = files
        .get(&edit.file)
        .ok_or_else(|| format!("no file {}", edit.file))?;
    let file: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let value = file.pointer(&edit.path).cloned();
    value.ok_or_else(|| format!("{} has no {}", edit.file, edit.path))
}

/// The values `config` changes, as `file path: old → new` lines.
pub fn changes(config: &Config) -> Result<Vec<String>, String> {
    let mut changes = Vec::new();
    for edit in &config.edits {
        let old = shipped(edit)?;
        if old != edit.value {
            changes.push(format!(
                "{} {}: {old} → {}",
                edit.file, edit.path, edit.value
            ));
        }
    }
    Ok(changes)
}

/// The span of the value at JSON pointer `path` in `text`, so a file keeps its own layout, notes
/// and key order when one value in it changes.
fn span(text: &str, path: &str) -> Option<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let skip = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        at
    };
    // The end of the value that begins at `at`, by the parser itself.
    let end = |at: usize| {
        let mut values = serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>();
        values.next()?.ok()?;
        Some(at + values.byte_offset())
    };
    let mut at = skip(0);
    for part in path.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        let object = match bytes.get(at)? {
            b'{' => true,
            b'[' => false,
            _ => return None,
        };
        at = skip(at + 1);
        let mut index = 0_usize;
        loop {
            let found = if object {
                let close = end(at)?;
                let name: String = serde_json::from_str(&text[at..close]).ok()?;
                // Past the key's colon, to its value.
                at = skip(skip(close) + 1);
                name == key
            } else {
                index.to_string() == key
            };
            if found {
                break;
            }
            at = skip(end(at)?);
            if bytes.get(at) != Some(&b',') {
                return None;
            }
            at = skip(at + 1);
            index += 1;
        }
    }
    Some(at..end(at)?)
}

/// `text` with the value at `path` replaced.
fn written(text: &str, path: &str, value: &Value) -> Result<String, String> {
    let span = span(text, path).ok_or_else(|| format!("no {path} to write"))?;
    Ok(format!(
        "{}{value}{}",
        &text[..span.start],
        &text[span.end..]
    ))
}

fn mean_delay(run: &Run) -> String {
    let delays: Vec<u64> = run
        .commands
        .iter()
        .filter_map(|command| command.delay_ticks)
        .collect();
    if delays.is_empty() {
        return "—".to_owned();
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a display average of a few delays"
    )]
    let mean = delays.iter().sum::<u64>() as f64 / delays.len() as f64;
    format!("{mean:.1} t")
}

fn finding_lines(out: &mut String, findings: &[Finding]) {
    let warnings: Vec<&Finding> = findings
        .iter()
        .filter(|finding| finding.severity == Severity::Warning)
        .collect();
    if warnings.is_empty() {
        out.push_str("- none\n");
    }
    for finding in warnings {
        let _ = writeln!(out, "- tick {}: {}", finding.tick, finding.summary);
    }
}

/// Validates `request` against the production rules this build runs and produces the promotion's
/// files.
pub fn promote(request: &Request) -> Result<Promotion, String> {
    let baseline = Config::baseline();
    let production = identity(baseline.rules()?);
    if request.production != production {
        return Err(format!(
            "the lab compared against production {}, this checkout runs {production}: \
             re-run the comparison against the current rules and export again",
            request.production
        ));
    }
    let config = &request.config;
    let promoted_identity = identity(config.rules()?);
    let changed = changes(config)?;
    if changed.is_empty() {
        return Err("the configuration equals production: nothing to promote".to_owned());
    }
    if !config.sampled_sword() {
        return Err(
            "the sword's basic chain ships as a sampled take with its own timing: an edit to \
             that timing is for the lab alone, until the take is baked again"
                .to_owned(),
        );
    }
    let comparison = lab_experiment::compare(
        &request.scenario,
        &baseline,
        config,
        &lab_experiment::Network::LOCAL,
    )?;
    let slug = format!("{}-v{}", slug(&config.name), request.version);
    let mut files = mmorpg_core::authoring::fight_rule_files();
    let mut previous = baseline;
    previous.name = format!("Before {} v{}", config.name, request.version);
    for edit in &config.edits {
        let old = shipped(edit)?;
        let text = files
            .get_mut(&edit.file)
            .ok_or("a rule file went missing")?;
        *text = written(text, &edit.path, &edit.value)?;
        previous.edits.push(Edit {
            value: old,
            ..edit.clone()
        });
    }
    files.retain(|path, _| config.edits.iter().any(|edit| edit.file == *path));
    let mut promoted = config.clone();
    promoted.name = format!("{} v{}", config.name, request.version);
    let record = Record {
        format: RECORD_FORMAT.to_owned(),
        name: config.name.clone(),
        version: request.version,
        identity: promoted_identity.clone(),
        note: request.note.clone(),
        previous,
        promoted,
        scenario: request.scenario.clone(),
        diverges_at: comparison.diverges_at,
    };
    let title = format!(
        "Action Lab: promote {} v{} ({promoted_identity})",
        config.name, request.version
    );
    let (a, b) = (&comparison.a, &comparison.b);
    let mut body = String::new();
    let _ = writeln!(
        body,
        "Promotes the Action Lab configuration **{} v{}** (`{promoted_identity}`) to the fight rules under `content/fight/` (#383, Atlas 5.6.7). It becomes gameplay only when this PR merges.\n",
        config.name, request.version
    );
    if !request.note.trim().is_empty() {
        let _ = writeln!(body, "{}\n", request.note.trim());
    }
    let _ = writeln!(body, "**Rule changes** (from production `{production}`):");
    for change in &changed {
        let _ = writeln!(body, "- `{change}`");
    }
    let _ = writeln!(
        body,
        "\n**Evidence**: scenario *{}* ({} ticks, {} commands, `{RECORDS}/{slug}.json`), replayed by the promotion tool.\n",
        request.scenario.name,
        request.scenario.ticks,
        request.scenario.commands.len()
    );
    body.push_str("| | production | promoted |\n| --- | --- | --- |\n");
    let (left, right) = (&a.summary, &b.summary);
    for (name, left, right) in [
        ("Damage dealt", left.damage_dealt, right.damage_dealt),
        ("Damage taken", left.damage_taken, right.damage_taken),
        ("Refusals", left.refusals, right.refusals),
    ] {
        let _ = writeln!(body, "| {name} | {left} | {right} |");
    }
    let _ = writeln!(
        body,
        "| Mean input→effect | {} | {} |",
        mean_delay(a),
        mean_delay(b)
    );
    let diverges = comparison.diverges_at.map_or_else(
        || "The runs never diverge.".to_owned(),
        |tick| format!("Canonical state first diverges at tick {tick}."),
    );
    let _ = writeln!(body, "\n{diverges}\n");
    body.push_str(
        "**Diagnostic warnings under the promoted rules** (diagnostics, not a ranking):\n",
    );
    finding_lines(&mut body, &b.findings);
    body.push_str("\n**Moves that landed under production and fail now:**\n");
    finding_lines(&mut body, &comparison.regressions);
    body.push_str(
        "\nRollback: revert this PR. The record's `previous` holds the replaced values; import the record in the Action Lab to compare both.\n",
    );
    Ok(Promotion {
        slug,
        files: files.into_iter().collect(),
        record: serde_json::to_string_pretty(&record).map_err(|error| error.to_string())? + "\n",
        title,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab_experiment::tests::{edit, scenario};

    const SWORD: &str = "fight/weapons/sword.json";

    #[test]
    fn a_value_is_written_in_place() {
        let text = "{\n  \"note\": \"a \\\"{\\\" [ in a note\",\n  \"chain\": [\n    { \"ms\": 330, \"opens\": true }, { \"ms\": 480 }\n  ]\n}\n";
        assert_eq!(
            written(text, "/chain/1/ms", &Value::from(200)).unwrap(),
            text.replace("480", "200")
        );
        assert_eq!(
            written(text, "/chain/0/opens", &Value::from(false)).unwrap(),
            text.replace("true", "false")
        );
        for missing in ["/chain/2/ms", "/chain/0/other", "/note/0"] {
            assert!(
                written(text, missing, &Value::from(1)).is_err(),
                "{missing}"
            );
        }
        for (path, text) in mmorpg_core::authoring::fight_rule_files() {
            let span = span(&text, "/version").unwrap();
            assert_eq!(&text[span], "1", "{path}");
        }
    }

    #[test]
    fn a_promotion_edits_the_rule_files_and_records_what_it_replaced() {
        let mut config = Config::baseline();
        config.name = "Heavier chop".to_owned();
        config.edits = vec![edit(SWORD, "/chain/2/strike/damage_percent", 200)];
        let request = Request {
            format: REQUEST_FORMAT.to_owned(),
            version: 2,
            production: identity(Config::baseline().rules().unwrap()),
            config: config.clone(),
            scenario: scenario(&[]),
            note: "The finisher should feel final.".to_owned(),
        };
        let promotion = promote(&request).unwrap();
        assert_eq!(promotion.slug, "heavier-chop-v2");
        let [(path, text)] = promotion.files.as_slice() else {
            panic!("one file: {:?}", promotion.files);
        };
        assert_eq!(path, SWORD);
        // Only that number changes: the notes and the layout stay.
        let shipped = &mmorpg_core::authoring::fight_rule_files()[path];
        let changed: Vec<_> = shipped
            .lines()
            .zip(text.lines())
            .filter(|(a, b)| a != b)
            .collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert!(changed[0].1.contains("\"damage_percent\": 200"));
        let line = "`fight/weapons/sword.json /chain/2/strike/damage_percent: 160 → 200`";
        assert!(promotion.body.contains(line), "{}", promotion.body);
        let record: Record = serde_json::from_str(&promotion.record).unwrap();
        assert_eq!(record.previous.edits[0].value, 160);
        assert_eq!(record.identity, identity(config.rules().unwrap()));
        // Fails closed against changed production, no change at all or the sampled take's timing.
        let stale = Request {
            production: "exp-0".to_owned(),
            ..request.clone()
        };
        assert!(promote(&stale).is_err());
        for edits in [Vec::new(), vec![edit(SWORD, "/chain/2/recovery_ms", 200)]] {
            let mut refused = request.clone();
            refused.config.edits = edits;
            assert!(promote(&refused).is_err());
        }
    }

    #[test]
    fn slugs_are_branch_safe() {
        assert_eq!(slug("  Faster Bash (test)! "), "faster-bash-test");
    }
}
