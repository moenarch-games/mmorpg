//! The review workflow: tasks, revisions, decisions, comments, integrations and the audit trail
//! of one project. Game-neutral: it knows assets only by ID and candidates only by digest.
//!
//! A task holds the revisions of one logical asset. Its state concerns the latest revision only:
//!
//! ```text
//! pending ──claim──▶ in_review ──decide──▶ approved | changes_requested | rejected
//!    ▲                                        │            │
//!    └──────────── new revision ──────────────┴────────────┘   (rejected takes none)
//! ```
//!
//! A decision names the revision it decides, so a decision about an older revision is stale.
//! A new revision returns the task to pending and so invalidates an approval. Integration is
//! recorded separately, only for the approved latest revision.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::github::{GithubRef, Notice};
use crate::manifest::{Manifest, Sha256};

/// A task's review state (of its latest revision).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Pending,
    InReview,
    ChangesRequested,
    Rejected,
    Approved,
}

impl TaskState {
    /// Whether the latest revision still awaits a decision.
    #[must_use]
    pub fn open(self) -> bool {
        matches!(self, Self::Pending | Self::InReview)
    }
}

/// A reviewer's verdict on one revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approve,
    RequestChanges,
    Reject,
}

impl Verdict {
    fn state(self) -> TaskState {
        match self {
            Self::Approve => TaskState::Approved,
            Self::RequestChanges => TaskState::ChangesRequested,
            Self::Reject => TaskState::Rejected,
        }
    }
}

/// What an authenticated caller may do in a project.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A human who reviews and decides.
    Reviewer,
    /// A tool or agent that submits candidates, reads feedback and records integration.
    Producer,
}

/// An authenticated caller acting in one project. The ID comes from authentication, never from
/// the request body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Actor {
    pub id: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revision {
    pub number: u32,
    pub identity: Sha256,
    pub based_on: Option<u32>,
    pub submitted_by: String,
    pub submitted_at: u64,
    pub manifest: Manifest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Decision {
    pub revision: u32,
    pub verdict: Verdict,
    pub reviewer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub at: u64,
}

/// Where in a revision a comment points. Every part is optional and opaque to the service.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Comment {
    pub id: u32,
    pub revision: u32,
    pub author: String,
    pub role: Role,
    pub body: String,
    #[serde(default)]
    pub anchor: Anchor,
    pub at: u64,
}

/// A record that the approved revision was integrated (merged, adopted) somewhere.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Integration {
    pub revision: u32,
    /// Where it landed: a commit, pull request or release, as the integrator names it.
    pub reference: String,
    pub by: String,
    pub at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub asset: String,
    pub state: TaskState,
    /// The reviewer who claimed the latest revision.
    pub reviewer: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub revisions: Vec<Revision>,
    pub decisions: Vec<Decision>,
    pub comments: Vec<Comment>,
    pub integrations: Vec<Integration>,
    /// The GitHub issue or pull request decisions and reviewer comments are posted to (#1669).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_ref: Option<GithubRef>,
}

impl Task {
    #[must_use]
    pub fn latest(&self) -> &Revision {
        // A task is created with its first revision and never loses one.
        &self.revisions[self.revisions.len() - 1]
    }

    /// The revision `number`, if the task has it.
    #[must_use]
    pub fn revision(&self, number: u32) -> Option<&Revision> {
        self.revisions
            .iter()
            .find(|revision| revision.number == number)
    }
}

/// One entry of a project's append-only audit trail.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEvent {
    pub seq: u64,
    pub at: u64,
    pub actor: String,
    pub role: Role,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// Why a request was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// No such project, task, revision or blob for this caller.
    NotFound,
    /// The caller's role may not do this.
    Forbidden(&'static str),
    /// The request or manifest is malformed.
    Invalid(String),
    /// The request was made against a revision that is no longer the latest.
    Stale(String),
    /// The task's state does not allow it.
    Conflict(String),
    /// A referenced artifact was never uploaded.
    Missing(Sha256),
    /// Stored or uploaded bytes do not match their digest.
    Tampered(Sha256),
    /// The service could not read or write its storage.
    Storage(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("not found"),
            Self::Forbidden(message) => formatter.write_str(message),
            Self::Invalid(message)
            | Self::Stale(message)
            | Self::Conflict(message)
            | Self::Storage(message) => formatter.write_str(message),
            Self::Missing(sha) => write!(formatter, "artifact {sha} was not uploaded"),
            Self::Tampered(sha) => write!(formatter, "bytes do not match {sha}"),
        }
    }
}

/// One project's review history: everything the service persists about it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectLog {
    pub tasks: BTreeMap<u64, Task>,
    pub audit: Vec<AuditEvent>,
    /// Named pointers to stored bytes that the project's viewers read beside every task (#1541),
    /// such as a game's catalogue export: never part of a review identity or decision.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<String, Reference>,
    /// GitHub comments waiting to be posted (#1669), saved with the event they report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outbox: Vec<Notice>,
    /// Review identity → (task, revision), rebuilt from the tasks on load.
    #[serde(skip)]
    identities: BTreeMap<Sha256, (u64, u32)>,
}

/// A project reference (#1541): a name a producer points at stored bytes, which every member reads
/// beside the tasks. The service never interprets the bytes; a viewer may draw them as context
/// (a game's item catalogue), but they never enter a review identity, a check or a decision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub name: String,
    pub sha256: Sha256,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub by: String,
    pub at: u64,
}

/// A producer's request to point a reference at stored bytes.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReference {
    pub sha256: Sha256,
    pub bytes: u64,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub note: String,
}

/// A reference name: 1–100 characters of `a-z 0-9 . _ -`.
pub fn check_reference_name(name: &str) -> Result<(), Refusal> {
    if name.is_empty()
        || name.len() > 100
        || !name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        })
    {
        return Err(Refusal::Invalid(
            "a reference name must be 1–100 of a-z 0-9 . _ -".into(),
        ));
    }
    Ok(())
}

/// What a submission produced, or found already submitted.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Submitted {
    pub task: u64,
    pub revision: u32,
    pub identity: Sha256,
    /// The same submission was already recorded; nothing changed.
    pub duplicate: bool,
}

pub(crate) fn require(actor: &Actor, role: Role, what: &'static str) -> Result<(), Refusal> {
    if actor.role == role {
        Ok(())
    } else {
        Err(Refusal::Forbidden(what))
    }
}

fn text(what: &str, value: &str, max: usize) -> Result<(), Refusal> {
    if value.trim().is_empty() || value.len() > max {
        return Err(Refusal::Invalid(format!("{what} must be 1–{max} bytes")));
    }
    Ok(())
}

impl ProjectLog {
    /// Rebuilds derived indexes after loading.
    pub(crate) fn reindex(&mut self) {
        self.identities = self
            .tasks
            .values()
            .flat_map(|task| {
                task.revisions
                    .iter()
                    .map(move |revision| (revision.identity.clone(), (task.id, revision.number)))
            })
            .collect();
    }

    fn record(
        &mut self,
        actor: &Actor,
        at: u64,
        action: &str,
        target: Option<(u64, u32)>,
        detail: String,
    ) {
        let seq = self.audit.last().map_or(1, |event| event.seq + 1);
        self.audit.push(AuditEvent {
            seq,
            at,
            actor: actor.id.clone(),
            role: actor.role,
            action: action.into(),
            task: target.map(|(task, _)| task),
            revision: target.map(|(_, revision)| revision),
            detail,
        });
    }

    /// Records that verification of a revision's bytes failed.
    pub(crate) fn record_verification_failure(
        &mut self,
        actor: &Actor,
        at: u64,
        target: (u64, u32),
        refusal: &Refusal,
    ) {
        self.record(
            actor,
            at,
            "verification_failed",
            Some(target),
            refusal.to_string(),
        );
    }

    /// Points reference `name` at stored bytes the caller verified; `false` when it already did.
    pub(crate) fn set_reference(
        &mut self,
        actor: &Actor,
        at: u64,
        name: &str,
        request: SetReference,
    ) -> Result<bool, Refusal> {
        require(actor, Role::Producer, "only producers set references")?;
        check_reference_name(name)?;
        if request.note.len() > 400 {
            return Err(Refusal::Invalid("note must be at most 400 bytes".into()));
        }
        if request
            .media_type
            .as_ref()
            .is_some_and(|media| media.is_empty() || media.len() > 100)
        {
            return Err(Refusal::Invalid("media_type must be 1–100 bytes".into()));
        }
        let unchanged = self.references.get(name).is_some_and(|current| {
            current.sha256 == request.sha256
                && current.bytes == request.bytes
                && current.media_type == request.media_type
                && current.note == request.note
        });
        if unchanged {
            return Ok(false);
        }
        let detail = format!("{name} → {}", request.sha256);
        self.references.insert(
            name.to_owned(),
            Reference {
                name: name.to_owned(),
                sha256: request.sha256,
                bytes: request.bytes,
                media_type: request.media_type,
                note: request.note,
                by: actor.id.clone(),
                at,
            },
        );
        self.record(actor, at, "reference_set", None, detail);
        Ok(true)
    }

    #[must_use]
    pub fn task(&self, id: u64) -> Option<&Task> {
        self.tasks.get(&id)
    }

    fn task_mut(&mut self, id: u64) -> Result<&mut Task, Refusal> {
        self.tasks.get_mut(&id).ok_or(Refusal::NotFound)
    }

    /// An earlier identical submission, if any.
    #[must_use]
    pub fn find(&self, identity: &Sha256) -> Option<(u64, u32)> {
        self.identities.get(identity).copied()
    }

    /// Opens a task with its first revision. The manifest is normalized and its bytes verified
    /// by the caller.
    pub(crate) fn open_task(
        &mut self,
        actor: &Actor,
        at: u64,
        manifest: Manifest,
        identity: Sha256,
        github_ref: Option<GithubRef>,
    ) -> Submitted {
        let id = self.tasks.keys().next_back().map_or(1, |last| last + 1);
        self.tasks.insert(
            id,
            Task {
                id,
                asset: manifest.asset.clone(),
                state: TaskState::Pending,
                reviewer: None,
                created_at: at,
                updated_at: at,
                revisions: vec![Revision {
                    number: 1,
                    identity: identity.clone(),
                    based_on: None,
                    submitted_by: actor.id.clone(),
                    submitted_at: at,
                    manifest,
                }],
                decisions: Vec::new(),
                comments: Vec::new(),
                integrations: Vec::new(),
                github_ref,
            },
        );
        self.identities.insert(identity.clone(), (id, 1));
        self.record(actor, at, "submitted", Some((id, 1)), identity.to_string());
        Submitted {
            task: id,
            revision: 1,
            identity,
            duplicate: false,
        }
    }

    /// Checks whether `manifest` may become the next revision of `task`: `Ok(Some)` when it
    /// already is the latest one (a retried submission), `Ok(None)` when it may be added.
    pub(crate) fn check_revision(
        &self,
        task: u64,
        based_on: u32,
        manifest: &Manifest,
        identity: &Sha256,
    ) -> Result<Option<Submitted>, Refusal> {
        let current = self.task(task).ok_or(Refusal::NotFound)?;
        if manifest.asset != current.asset {
            return Err(Refusal::Invalid(format!(
                "task {task} reviews {}, not {}",
                current.asset, manifest.asset
            )));
        }
        let latest = current.latest();
        if &latest.identity == identity {
            return Ok(Some(Submitted {
                task,
                revision: latest.number,
                identity: identity.clone(),
                duplicate: true,
            }));
        }
        if let Some((other_task, other_revision)) = self.find(identity) {
            return Err(Refusal::Conflict(format!(
                "already submitted as task {other_task} revision {other_revision}"
            )));
        }
        if current.state == TaskState::Rejected {
            return Err(Refusal::Conflict(format!(
                "task {task} was rejected; submit a new task"
            )));
        }
        if based_on != latest.number {
            return Err(Refusal::Stale(format!(
                "based on revision {based_on}, but the latest is {}",
                latest.number
            )));
        }
        Ok(None)
    }

    /// Adds the next revision, after [`Self::check_revision`] and byte verification.
    pub(crate) fn add_revision(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        manifest: Manifest,
        identity: Sha256,
        github_ref: Option<GithubRef>,
    ) -> Result<Submitted, Refusal> {
        let current = self.task_mut(task)?;
        if github_ref.is_some() {
            current.github_ref = github_ref;
        }
        let previous = current.latest().number;
        let number = previous + 1;
        let invalidated = current.state == TaskState::Approved;
        current.revisions.push(Revision {
            number,
            identity: identity.clone(),
            based_on: Some(previous),
            submitted_by: actor.id.clone(),
            submitted_at: at,
            manifest,
        });
        current.state = TaskState::Pending;
        current.reviewer = None;
        current.updated_at = at;
        self.identities.insert(identity.clone(), (task, number));
        if invalidated {
            self.record(
                actor,
                at,
                "approval_invalidated",
                Some((task, previous)),
                format!("superseded by revision {number}"),
            );
        }
        self.record(
            actor,
            at,
            "revised",
            Some((task, number)),
            identity.to_string(),
        );
        Ok(Submitted {
            task,
            revision: number,
            identity,
            duplicate: false,
        })
    }

    /// The latest revision of `task` if it is `revision`, else why not.
    pub(crate) fn current(&self, task: u64, revision: u32) -> Result<&Task, Refusal> {
        let current = self.task(task).ok_or(Refusal::NotFound)?;
        let latest = current.latest().number;
        if revision != latest {
            return Err(Refusal::Stale(format!(
                "revision {revision} is not the latest ({latest})"
            )));
        }
        Ok(current)
    }

    /// A reviewer takes the latest revision into review.
    pub(crate) fn claim(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        revision: u32,
    ) -> Result<(), Refusal> {
        require(actor, Role::Reviewer, "only reviewers claim tasks")?;
        let current = self.current(task, revision)?;
        match (current.state, &current.reviewer) {
            (TaskState::Pending, _) => {}
            (TaskState::InReview, Some(reviewer)) if *reviewer == actor.id => return Ok(()),
            (TaskState::InReview, _) => {
                return Err(Refusal::Conflict("another reviewer has this task".into()));
            }
            (state, _) => {
                return Err(Refusal::Conflict(format!(
                    "revision {revision} is already decided ({state:?})"
                )));
            }
        }
        let current = self.task_mut(task)?;
        current.state = TaskState::InReview;
        current.reviewer = Some(actor.id.clone());
        current.updated_at = at;
        self.record(actor, at, "claimed", Some((task, revision)), String::new());
        Ok(())
    }

    /// Checks that `actor` may decide the latest revision `revision` with `verdict`; bytes are
    /// verified by the caller before approval.
    pub(crate) fn check_decision(
        &self,
        actor: &Actor,
        task: u64,
        revision: u32,
        verdict: Verdict,
    ) -> Result<(), Refusal> {
        require(actor, Role::Reviewer, "only reviewers decide")?;
        let current = self.current(task, revision)?;
        if !current.state.open() {
            return Err(Refusal::Conflict(format!(
                "revision {revision} is already decided ({:?})",
                current.state
            )));
        }
        if let Some(reviewer) = &current.reviewer
            && current.state == TaskState::InReview
            && *reviewer != actor.id
        {
            return Err(Refusal::Conflict("another reviewer has this task".into()));
        }
        if verdict == Verdict::Approve
            && let Some(check) = current.latest().manifest.failed_checks().next()
        {
            return Err(Refusal::Conflict(format!(
                "technical check {} failed; it cannot be approved",
                check.name
            )));
        }
        Ok(())
    }

    pub(crate) fn decide(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        revision: u32,
        verdict: Verdict,
        note: String,
    ) -> Result<(), Refusal> {
        self.check_decision(actor, task, revision, verdict)?;
        if note.len() > 10_000 {
            return Err(Refusal::Invalid("a note is at most 10000 bytes".into()));
        }
        let current = self.task_mut(task)?;
        current.state = verdict.state();
        current.reviewer = Some(actor.id.clone());
        current.updated_at = at;
        current.decisions.push(Decision {
            revision,
            verdict,
            reviewer: actor.id.clone(),
            note: note.clone(),
            at,
        });
        let action = match verdict {
            Verdict::Approve => "approved",
            Verdict::RequestChanges => "changes_requested",
            Verdict::Reject => "rejected",
        };
        self.record(actor, at, action, Some((task, revision)), note);
        Ok(())
    }

    pub(crate) fn comment(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        revision: u32,
        body: String,
        anchor: Anchor,
    ) -> Result<u32, Refusal> {
        text("a comment", &body, 10_000)?;
        let current = self.task_mut(task)?;
        if current.revision(revision).is_none() {
            return Err(Refusal::NotFound);
        }
        let id = current.comments.last().map_or(1, |comment| comment.id + 1);
        current.comments.push(Comment {
            id,
            revision,
            author: actor.id.clone(),
            role: actor.role,
            body,
            anchor,
            at,
        });
        current.updated_at = at;
        self.record(
            actor,
            at,
            "commented",
            Some((task, revision)),
            format!("comment {id}"),
        );
        Ok(id)
    }

    /// Checks that the latest revision `revision` is approved and may be recorded as
    /// integrated at `reference`: `Ok(true)` when it already is.
    pub(crate) fn check_integration(
        &self,
        actor: &Actor,
        task: u64,
        revision: u32,
        reference: &str,
    ) -> Result<bool, Refusal> {
        require(actor, Role::Producer, "only producers record integration")?;
        text("reference", reference, 400)?;
        let current = self.current(task, revision)?;
        if current.state != TaskState::Approved {
            return Err(Refusal::Conflict(format!(
                "revision {revision} is not approved ({:?})",
                current.state
            )));
        }
        Ok(current
            .integrations
            .iter()
            .any(|done| done.revision == revision && done.reference == reference))
    }

    pub(crate) fn integrate(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        revision: u32,
        reference: String,
    ) -> Result<(), Refusal> {
        let current = self.task_mut(task)?;
        current.integrations.push(Integration {
            revision,
            reference: reference.clone(),
            by: actor.id.clone(),
            at,
        });
        current.updated_at = at;
        self.record(actor, at, "integrated", Some((task, revision)), reference);
        Ok(())
    }

    /// A producer links `task` to a GitHub issue or pull request, or unlinks it (`None`);
    /// `false` when it already was.
    pub(crate) fn link_github(
        &mut self,
        actor: &Actor,
        at: u64,
        task: u64,
        github_ref: Option<GithubRef>,
    ) -> Result<bool, Refusal> {
        require(actor, Role::Producer, "only producers link tasks to GitHub")?;
        let current = self.task_mut(task)?;
        if current.github_ref == github_ref {
            return Ok(false);
        }
        current.github_ref.clone_from(&github_ref);
        let revision = current.latest().number;
        let detail = github_ref.map_or_else(|| "unlinked".to_owned(), |target| target.to_string());
        self.record(actor, at, "github_linked", Some((task, revision)), detail);
        Ok(true)
    }
}

/// A reviewer takes a revision into review.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub revision: u32,
}

/// A reviewer's decision on a revision.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decide {
    pub revision: u32,
    pub verdict: Verdict,
    #[serde(default)]
    pub note: String,
}

/// A comment on a revision.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewComment {
    pub revision: u32,
    pub body: String,
    #[serde(default)]
    pub anchor: Anchor,
}

/// A new revision of a task.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revise {
    /// The latest revision the producer saw; anything else is a stale submission.
    pub based_on: u32,
    pub manifest: Manifest,
}

/// A producer links a task to a GitHub issue or pull request (`null` unlinks it).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkGithub {
    #[serde(alias = "githubRef")]
    pub github_ref: Option<GithubRef>,
}

/// A record that the approved revision was integrated.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Integrate {
    pub revision: u32,
    pub reference: String,
}
