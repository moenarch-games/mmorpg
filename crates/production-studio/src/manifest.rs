//! The candidate manifest a producer submits for review (`production-studio/candidate/1`).
//!
//! The manifest names bytes by SHA-256; it never carries them. Every field that decides what a
//! reviewer looked at is part of the review identity, so changing any of them is a new revision
//! that needs a new review. The service reads no field's meaning beyond that: a candidate
//! manifest, a producer receipt or a geometry export is opaque bytes to it.
use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::Digest;

use crate::github::GithubRef;

/// The schema every submitted manifest names.
pub const SCHEMA: &str = "production-studio/candidate/1";
/// The largest artifact the service stores.
pub const MAX_ARTIFACT_BYTES: u64 = 1 << 30;
const MAX_NAME: usize = 200;
const MAX_ARTIFACTS: usize = 256;

/// A SHA-256 in lowercase hexadecimal.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256(String);

impl Sha256 {
    /// The digest of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(hex(&sha2::Sha256::digest(bytes)))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    out
}

impl TryFrom<String> for Sha256 {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        if value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Ok(Self(value))
        } else {
            Err("a SHA-256 is 64 lowercase hexadecimal digits".into())
        }
    }
}

impl From<Sha256> for String {
    fn from(value: Sha256) -> Self {
        value.0
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Bytes a revision is made of, by name and digest.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    pub name: String,
    pub sha256: Sha256,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}

/// A technical check's outcome, as the producer's tooling reported it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Fail,
}

/// One technical check of the candidate (counts, budgets, validation), separate from the human
/// decision: a failed check keeps a revision from being approved.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TechnicalCheck {
    pub name: String,
    pub status: CheckStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// What a producer submits: one candidate revision of one logical asset.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Always [`SCHEMA`].
    pub schema: String,
    /// The project's logical asset ID (the game's own, e.g. a kit or asset reference).
    pub asset: String,
    /// The candidate manifest the producing tool wrote (asset-tooling's for MMORPG).
    pub candidate: ArtifactRef,
    /// The recipe that produced the candidate, when the tool names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_sha256: Option<Sha256>,
    /// The candidate's files: models, LODs, textures, previews.
    pub artifacts: Vec<ArtifactRef>,
    /// The producing tool's receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_receipt: Option<ArtifactRef>,
    /// The game revision the candidate is reviewed against.
    pub game_revision: String,
    /// The game's read-only export of its authoritative geometry for this asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry_export: Option<ArtifactRef>,
    /// Review settings that change what the reviewer sees (cameras, distances, clips).
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub review_config: Map<String, Value>,
    /// The currently accepted content this candidate would replace, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    /// The candidate is the content the game already ships, reviewed as it is (#1691): its
    /// `baseline` names that shipped release entry and revision, and approving it keeps it. It
    /// changes the question a reviewer answers, so it is part of the review identity; left out
    /// when false, so earlier manifests keep their identities.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub established: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub technical: Vec<TechnicalCheck>,
    /// The GitHub issue or pull request the task reports to (#1669). Not reviewed content: the
    /// service records it on the task, and it never changes the review identity.
    #[serde(default, alias = "githubRef", skip_serializing_if = "Option::is_none")]
    pub github_ref: Option<GithubRef>,
}

fn check_name(what: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > MAX_NAME || value.chars().any(char::is_control) {
        return Err(format!("{what} must be 1–{MAX_NAME} printable characters"));
    }
    Ok(())
}

impl Manifest {
    /// Checks the manifest and puts its lists in canonical order (by name).
    pub fn normalize(&mut self) -> Result<(), String> {
        if self.schema != SCHEMA {
            return Err(format!("schema must be {SCHEMA}"));
        }
        check_asset(&self.asset)?;
        check_name("game_revision", &self.game_revision)?;
        if let Some(baseline) = &self.baseline {
            check_name("baseline", baseline)?;
        } else if self.established {
            return Err(
                "an established revision names the shipped release entry it is as its baseline"
                    .into(),
            );
        }
        if self.artifacts.len() > MAX_ARTIFACTS {
            return Err(format!("at most {MAX_ARTIFACTS} artifacts"));
        }
        self.artifacts.sort_by(|a, b| a.name.cmp(&b.name));
        self.technical.sort_by(|a, b| a.name.cmp(&b.name));
        let mut names = BTreeSet::new();
        for artifact in &self.artifacts {
            if !names.insert(artifact.name.as_str()) {
                return Err(format!("artifact {} is listed twice", artifact.name));
            }
        }
        for reference in self.references() {
            check_name("an artifact name", &reference.name)?;
            if reference.bytes > MAX_ARTIFACT_BYTES {
                return Err(format!(
                    "{} is larger than the service stores",
                    reference.name
                ));
            }
        }
        let mut checks = BTreeSet::new();
        for check in &self.technical {
            check_name("a technical check name", &check.name)?;
            if !checks.insert(check.name.as_str()) {
                return Err(format!("technical check {} is listed twice", check.name));
            }
        }
        Ok(())
    }

    /// Every byte reference: the candidate manifest, the artifacts, the receipt and the
    /// geometry export.
    pub fn references(&self) -> impl Iterator<Item = &ArtifactRef> {
        std::iter::once(&self.candidate)
            .chain(&self.artifacts)
            .chain(&self.producer_receipt)
            .chain(&self.geometry_export)
    }

    /// The technical checks that failed.
    pub fn failed_checks(&self) -> impl Iterator<Item = &TechnicalCheck> {
        self.technical
            .iter()
            .filter(|check| check.status == CheckStatus::Fail)
    }

    /// The review identity: a digest over the project and every reviewed input, in canonical
    /// JSON. Equal identities are the same submission. The GitHub reference is not reviewed
    /// content and never part of it.
    #[must_use]
    pub fn identity(&self, project: &str) -> Sha256 {
        let mut reviewed = self.clone();
        reviewed.github_ref = None;
        let value = serde_json::json!({ "project": project, "manifest": reviewed });
        let mut text = String::new();
        canonical_json(&value, &mut text);
        Sha256::of(text.as_bytes())
    }
}

/// A logical asset ID: 1–200 characters of `A-Z a-z 0-9 . _ - : /`.
pub fn check_asset(asset: &str) -> Result<(), String> {
    if asset.is_empty()
        || asset.len() > MAX_NAME
        || !asset
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-:/".contains(&byte))
    {
        return Err("asset must be 1–200 characters of A-Z a-z 0-9 . _ - : /".into());
    }
    Ok(())
}

/// JSON with object keys in sorted order and no whitespace, whatever order a map kept them in.
fn canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                if let Some(item) = map.get(key) {
                    canonical_json(item, out);
                }
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_json(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_are_lowercase_hex() {
        assert_eq!(
            Sha256::of(b"abc").as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(Sha256::try_from("AB".repeat(32)).is_err());
    }

    #[test]
    fn identity_ignores_key_and_list_order_but_not_content() {
        let reference = |name: &str, bytes: &[u8]| ArtifactRef {
            name: name.into(),
            sha256: Sha256::of(bytes),
            bytes: bytes.len() as u64,
            media_type: None,
        };
        let mut a = Manifest {
            schema: SCHEMA.into(),
            asset: "figure/ranger".into(),
            candidate: reference("candidate.json", b"c"),
            recipe_sha256: None,
            artifacts: vec![reference("lod1.glb", b"1"), reference("lod0.glb", b"0")],
            producer_receipt: None,
            game_revision: "abc".into(),
            geometry_export: None,
            review_config: serde_json::from_str(r#"{"b": 1, "a": {"y": 2, "x": 1}}"#).unwrap(),
            baseline: None,
            established: false,
            technical: Vec::new(),
            github_ref: None,
        };
        let mut b = a.clone();
        b.artifacts.reverse();
        b.review_config = serde_json::from_str(r#"{"a": {"x": 1, "y": 2}, "b": 1}"#).unwrap();
        a.normalize().unwrap();
        b.normalize().unwrap();
        assert_eq!(a.identity("p"), b.identity("p"));
        assert_ne!(a.identity("p"), a.identity("q"));
        b.game_revision = "abd".into();
        assert_ne!(a.identity("p"), b.identity("p"));
    }

    #[test]
    fn an_established_revision_names_what_it_ships_and_is_its_own_identity() {
        let text = |established: &str| {
            format!(
                r#"{{"schema": "{SCHEMA}", "asset": "greyhaven.wild.bear",
                "candidate": {{"name": "candidate.json", "sha256": "{0}", "bytes": 1}},
                "artifacts": [], "game_revision": "mmorpg@abc",
                "baseline": "greyhaven-wildlife:greyhaven.wild.bear:default@{0}"{established}}}"#,
                "a".repeat(64)
            )
        };
        let mut candidate: Manifest = serde_json::from_str(&text("")).unwrap();
        let mut established: Manifest =
            serde_json::from_str(&text(r#", "established": true"#)).unwrap();
        candidate.normalize().unwrap();
        established.normalize().unwrap();
        assert!(!candidate.established && established.established);
        assert_ne!(candidate.identity("p"), established.identity("p"));
        // `false` is the default and left out, so earlier manifests keep their identities.
        let mut explicit: Manifest =
            serde_json::from_str(&text(r#", "established": false"#)).unwrap();
        explicit.normalize().unwrap();
        assert_eq!(explicit.identity("p"), candidate.identity("p"));
        assert!(
            !serde_json::to_string(&candidate)
                .unwrap()
                .contains("established")
        );

        established.baseline = None;
        assert!(established.normalize().unwrap_err().contains("baseline"));
    }
}
