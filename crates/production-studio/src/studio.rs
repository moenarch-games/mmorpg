//! The durable studio: every project's review log in one state file, replaced atomically after
//! each change, and each project's artifacts in a content-addressed directory.
//!
//! ```text
//! <data>/state.json                       every project's tasks and audit trail
//! <data>/projects/<project>/blobs/<sha256> uploaded bytes, named by their digest
//! ```
//!
//! Bytes are verified against their digest when uploaded, again before a submission is
//! accepted, and again before a revision is approved or recorded as integrated: missing or
//! altered bytes refuse the request instead of approving something nobody saw.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::manifest::{Manifest, Sha256, check_asset};
use crate::review::{
    Actor, AuditEvent, Comment, Decide, Decision, Integrate, NewComment, ProjectLog, Reference,
    Refusal, Revise, Role, SetReference, Submitted, Task, TaskState, Verdict, check_reference_name,
    require,
};

const STATE_FILE: &str = "state.json";
const STATE_SCHEMA: &str = "production-studio/state/1";

#[derive(Default, Serialize, Deserialize)]
struct State {
    schema: String,
    projects: BTreeMap<String, ProjectLog>,
}

/// One row of a project's task list.
#[derive(Clone, Debug, Serialize)]
pub struct TaskSummary {
    pub id: u64,
    pub asset: String,
    pub state: TaskState,
    pub revision: u32,
    pub reviewer: Option<String>,
    pub updated_at: u64,
    pub integrated_revision: Option<u32>,
    /// The latest revision's technical checks and how many of them failed (a failure blocks
    /// approval), so an inbox shows technical state apart from the human decision.
    pub checks: usize,
    pub failed_checks: usize,
}

/// What a producer can act on for one task (`GET /api/projects/{p}/feedback`): the latest
/// revision, the decision on it and the comments anchored to it.
#[derive(Clone, Debug, Serialize)]
pub struct Feedback {
    pub task: u64,
    pub asset: String,
    pub state: TaskState,
    /// The latest revision: a new revision names it as `based_on`.
    pub revision: u32,
    pub decision: Option<Decision>,
    pub comments: Vec<Comment>,
}

pub struct Studio {
    root: PathBuf,
    state: Mutex<State>,
}

fn storage(error: impl std::fmt::Display) -> Refusal {
    Refusal::Storage(error.to_string())
}

/// A project ID: 1–64 characters of `a-z 0-9 -`.
pub fn check_project(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(format!("project ID {id:?} must be 1–64 of a-z 0-9 -"));
    }
    Ok(())
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut suffix = [0_u8; 8];
    getrandom::fill(&mut suffix).map_err(std::io::Error::other)?;
    let temporary = path.with_extension(format!(
        "tmp-{}",
        suffix
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    let result = (|| {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

impl Studio {
    /// Opens (or creates) the data directory `root` serving `projects`. History of projects no
    /// longer configured is kept but not served.
    pub fn open<'a>(
        root: &Path,
        projects: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(root)
            .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
        let path = root.join(STATE_FILE);
        let mut state = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<State>(&bytes)
                .map_err(|error| format!("{} is not valid: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State {
                schema: STATE_SCHEMA.into(),
                projects: BTreeMap::new(),
            },
            Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
        };
        if state.schema != STATE_SCHEMA {
            return Err(format!(
                "{} has schema {:?}, expected {STATE_SCHEMA}",
                path.display(),
                state.schema
            ));
        }
        for project in projects {
            check_project(project)?;
            state.projects.entry(project.to_owned()).or_default();
        }
        for log in state.projects.values_mut() {
            log.reindex();
        }
        Ok(Self {
            root: root.to_path_buf(),
            state: Mutex::new(state),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Refusal> {
        self.state
            .lock()
            .map_err(|_| Refusal::Storage("state lock poisoned".into()))
    }

    fn save(&self, state: &State) -> Result<(), Refusal> {
        let bytes = serde_json::to_vec(state).map_err(storage)?;
        write_atomically(&self.root.join(STATE_FILE), &bytes).map_err(storage)
    }

    /// Runs `change` on a copy of `project`'s log and keeps the copy, saved, when it recorded
    /// anything (every change appends to the audit trail), even when it then refused.
    fn change<T>(
        &self,
        project: &str,
        change: impl FnOnce(&mut ProjectLog) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let mut state = self.lock()?;
        let log = state.projects.get(project).ok_or(Refusal::NotFound)?;
        let mut next = log.clone();
        let result = change(&mut next);
        if next.audit.len() != log.audit.len() {
            let previous = state.projects.insert(project.to_owned(), next);
            if let Err(error) = self.save(&state) {
                if let Some(previous) = previous {
                    state.projects.insert(project.to_owned(), previous);
                }
                return Err(error);
            }
        }
        result
    }

    fn read<T>(&self, project: &str, read: impl FnOnce(&ProjectLog) -> T) -> Result<T, Refusal> {
        let state = self.lock()?;
        state
            .projects
            .get(project)
            .map(read)
            .ok_or(Refusal::NotFound)
    }

    fn blob_path(&self, project: &str, sha: &Sha256) -> PathBuf {
        self.root
            .join("projects")
            .join(project)
            .join("blobs")
            .join(sha.as_str())
    }

    /// Stores uploaded bytes under their digest; `Ok(false)` when they were already stored.
    pub fn put_blob(
        &self,
        actor: &Actor,
        project: &str,
        sha: &Sha256,
        bytes: &[u8],
    ) -> Result<bool, Refusal> {
        require(actor, Role::Producer, "only producers upload artifacts")?;
        self.read(project, |_| ())?;
        if &Sha256::of(bytes) != sha {
            return Err(Refusal::Tampered(sha.clone()));
        }
        let path = self.blob_path(project, sha);
        if std::fs::read(&path).is_ok_and(|stored| &Sha256::of(&stored) == sha) {
            return Ok(false);
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(storage)?;
        }
        write_atomically(&path, bytes).map_err(storage)?;
        Ok(true)
    }

    /// Stored bytes, verified against their digest.
    pub fn blob(&self, project: &str, sha: &Sha256) -> Result<Vec<u8>, Refusal> {
        self.read(project, |_| ())?;
        match std::fs::read(self.blob_path(project, sha)) {
            Ok(bytes) if &Sha256::of(&bytes) == sha => Ok(bytes),
            Ok(_) => Err(Refusal::Tampered(sha.clone())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(Refusal::NotFound),
            Err(error) => Err(storage(error)),
        }
    }

    /// Checks every byte reference of `manifest` against the stored bytes.
    fn verify(&self, project: &str, manifest: &Manifest) -> Result<(), Refusal> {
        for reference in manifest.references() {
            let bytes = match self.blob(project, &reference.sha256) {
                Err(Refusal::NotFound) => return Err(Refusal::Missing(reference.sha256.clone())),
                other => other?,
            };
            if bytes.len() as u64 != reference.bytes {
                return Err(Refusal::Invalid(format!(
                    "{} is {} bytes, not {}",
                    reference.name,
                    bytes.len(),
                    reference.bytes
                )));
            }
        }
        Ok(())
    }

    fn prepare(
        &self,
        actor: &Actor,
        project: &str,
        mut manifest: Manifest,
    ) -> Result<(Manifest, Sha256), Refusal> {
        require(actor, Role::Producer, "only producers submit candidates")?;
        manifest.normalize().map_err(Refusal::Invalid)?;
        let identity = manifest.identity(project);
        Ok((manifest, identity))
    }

    /// Opens a review task for a new candidate. Submitting the same candidate again returns
    /// the task it opened.
    pub fn submit(
        &self,
        actor: &Actor,
        project: &str,
        manifest: Manifest,
        now: u64,
    ) -> Result<Submitted, Refusal> {
        let (manifest, identity) = self.prepare(actor, project, manifest)?;
        if let Some((task, revision)) = self.read(project, |log| log.find(&identity))? {
            return Ok(Submitted {
                task,
                revision,
                identity,
                duplicate: true,
            });
        }
        self.verify(project, &manifest)?;
        self.change(project, |log| {
            // Another request may have submitted it meanwhile.
            if let Some((task, revision)) = log.find(&identity) {
                return Ok(Submitted {
                    task,
                    revision,
                    identity,
                    duplicate: true,
                });
            }
            Ok(log.open_task(actor, now, manifest, identity))
        })
    }

    /// Adds a revision to `task`. `based_on` must be its latest revision; repeating the
    /// submission that made the latest revision returns it.
    pub fn revise(
        &self,
        actor: &Actor,
        project: &str,
        task: u64,
        request: Revise,
        now: u64,
    ) -> Result<Submitted, Refusal> {
        let based_on = request.based_on;
        let (manifest, identity) = self.prepare(actor, project, request.manifest)?;
        if let Some(done) = self.read(project, |log| {
            log.check_revision(task, based_on, &manifest, &identity)
        })?? {
            return Ok(done);
        }
        self.verify(project, &manifest)?;
        self.change(project, |log| {
            if let Some(done) = log.check_revision(task, based_on, &manifest, &identity)? {
                return Ok(done);
            }
            log.add_revision(actor, now, task, manifest, identity)
        })
    }

    pub fn claim(
        &self,
        actor: &Actor,
        project: &str,
        task: u64,
        revision: u32,
        now: u64,
    ) -> Result<(), Refusal> {
        self.change(project, |log| log.claim(actor, now, task, revision))
    }

    /// Decides the latest revision. Approval verifies the revision's bytes first and records
    /// a failed verification in the audit trail.
    pub fn decide(
        &self,
        actor: &Actor,
        project: &str,
        task: u64,
        request: Decide,
        now: u64,
    ) -> Result<(), Refusal> {
        let Decide {
            revision,
            verdict,
            note,
        } = request;
        if verdict == Verdict::Approve {
            let manifest = self.read(project, |log| {
                log.check_decision(actor, task, revision, verdict)?;
                log.current(task, revision)
                    .map(|current| current.latest().manifest.clone())
            })??;
            if let Err(refusal) = self.verify(project, &manifest) {
                return self.change(project, |log| {
                    log.record_verification_failure(actor, now, (task, revision), &refusal);
                    Err(refusal)
                });
            }
        }
        self.change(project, |log| {
            log.decide(actor, now, task, revision, verdict, note)
        })
    }

    pub fn comment(
        &self,
        actor: &Actor,
        project: &str,
        task: u64,
        request: NewComment,
        now: u64,
    ) -> Result<u32, Refusal> {
        self.change(project, |log| {
            log.comment(
                actor,
                now,
                task,
                request.revision,
                request.body,
                request.anchor,
            )
        })
    }

    /// Records that the approved latest revision was integrated at `reference`, after verifying
    /// its bytes once more. Recording the same integration again changes nothing.
    pub fn integrate(
        &self,
        actor: &Actor,
        project: &str,
        task: u64,
        request: Integrate,
        now: u64,
    ) -> Result<(), Refusal> {
        let Integrate {
            revision,
            reference,
        } = request;
        let (done, manifest) = self.read(project, |log| {
            let done = log.check_integration(actor, task, revision, &reference)?;
            log.current(task, revision)
                .map(|current| (done, current.latest().manifest.clone()))
        })??;
        if done {
            return Ok(());
        }
        if let Err(refusal) = self.verify(project, &manifest) {
            return self.change(project, |log| {
                log.record_verification_failure(actor, now, (task, revision), &refusal);
                Err(refusal)
            });
        }
        self.change(project, |log| {
            if log.check_integration(actor, task, revision, &reference)? {
                return Ok(());
            }
            log.integrate(actor, now, task, revision, reference)
        })
    }

    /// Points the project's reference `name` at stored bytes (#1541), which must be uploaded and
    /// of the declared length; `Ok(false)` when it already pointed there.
    pub fn set_reference(
        &self,
        actor: &Actor,
        project: &str,
        name: &str,
        request: SetReference,
        now: u64,
    ) -> Result<bool, Refusal> {
        require(actor, Role::Producer, "only producers set references")?;
        check_reference_name(name)?;
        let bytes = match self.blob(project, &request.sha256) {
            Err(Refusal::NotFound) => {
                self.read(project, |_| ())?;
                return Err(Refusal::Missing(request.sha256));
            }
            other => other?,
        };
        if bytes.len() as u64 != request.bytes {
            return Err(Refusal::Invalid(format!(
                "{} holds {} bytes, {} declared",
                request.sha256,
                bytes.len(),
                request.bytes
            )));
        }
        self.change(project, |log| log.set_reference(actor, now, name, request))
    }

    /// The project's references, by name.
    pub fn references(&self, project: &str) -> Result<Vec<Reference>, Refusal> {
        self.read(project, |log| log.references.values().cloned().collect())
    }

    pub fn task(&self, project: &str, task: u64) -> Result<Task, Refusal> {
        self.read(project, |log| log.task(task).cloned())?
            .ok_or(Refusal::NotFound)
    }

    /// The project's tasks, optionally in one state and for one asset, oldest first.
    pub fn tasks(
        &self,
        project: &str,
        state: Option<TaskState>,
        asset: Option<&str>,
    ) -> Result<Vec<TaskSummary>, Refusal> {
        if let Some(asset) = asset {
            check_asset(asset).map_err(Refusal::Invalid)?;
        }
        self.read(project, |log| {
            log.tasks
                .values()
                .filter(|task| state.is_none_or(|state| task.state == state))
                .filter(|task| asset.is_none_or(|asset| task.asset == asset))
                .map(|task| TaskSummary {
                    id: task.id,
                    asset: task.asset.clone(),
                    state: task.state,
                    revision: task.latest().number,
                    reviewer: task.reviewer.clone(),
                    updated_at: task.updated_at,
                    integrated_revision: task.integrations.last().map(|done| done.revision),
                    checks: task.latest().manifest.technical.len(),
                    failed_checks: task.latest().manifest.failed_checks().count(),
                })
                .collect()
        })
    }

    /// Feedback a producer can act on: every task whose latest revision a reviewer sent back
    /// (`changes_requested`) or rejected, with that decision and the comments on that revision,
    /// optionally for one asset. A new revision of a `changes_requested` task names `revision`
    /// as its `based_on`; a rejected task takes none.
    pub fn feedback(&self, project: &str, asset: Option<&str>) -> Result<Vec<Feedback>, Refusal> {
        if let Some(asset) = asset {
            check_asset(asset).map_err(Refusal::Invalid)?;
        }
        self.read(project, |log| {
            log.tasks
                .values()
                .filter(|task| {
                    matches!(
                        task.state,
                        TaskState::ChangesRequested | TaskState::Rejected
                    )
                })
                .filter(|task| asset.is_none_or(|asset| task.asset == asset))
                .map(|task| {
                    let revision = task.latest().number;
                    Feedback {
                        task: task.id,
                        asset: task.asset.clone(),
                        state: task.state,
                        revision,
                        decision: task
                            .decisions
                            .iter()
                            .rev()
                            .find(|decision| decision.revision == revision)
                            .cloned(),
                        comments: task
                            .comments
                            .iter()
                            .filter(|comment| comment.revision == revision)
                            .cloned()
                            .collect(),
                    }
                })
                .collect()
        })
    }

    /// The project's audit trail from sequence number `after` on.
    pub fn audit(&self, project: &str, after: u64) -> Result<Vec<AuditEvent>, Refusal> {
        self.read(project, |log| {
            log.audit
                .iter()
                .filter(|event| event.seq > after)
                .cloned()
                .collect()
        })
    }
}
