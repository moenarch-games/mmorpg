//! Native hosting controls; work runs off the window thread, status is always observed.
use mmorpg_game_server::{
    guest_access::GuestDecision,
    local_world::{self, RunningWorld},
};
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::watch;

#[derive(Clone)]
pub enum State {
    Stopped,
    Working(&'static str),
    Ready(RunningWorld, mmorpg_game_server::hosted_access::ShareStatus),
    Failed(String),
    /// The saved world cannot be loaded by this build; the owner may archive it (#1600).
    Unrecoverable(String),
}

#[derive(Clone)]
pub struct Hosting {
    state: watch::Sender<State>,
    operation: Arc<Mutex<()>>,
    revision: Arc<AtomicU64>,
    directory: Option<PathBuf>,
    /// The zone host to launch; none means `mmorpg-zone-host` beside this executable.
    executable: Option<PathBuf>,
    /// The zone the hosted world starts in (#2117).
    start_zone: TerrainZone,
    pub available: bool,
}

impl Default for Hosting {
    fn default() -> Self {
        let (state, _) = watch::channel(State::Stopped);
        Self {
            state,
            operation: Arc::default(),
            revision: Arc::default(),
            available: true,
            directory: crate::roster::config_dir().map(|dir| dir.join("worlds/default")),
            executable: None,
            start_zone: TerrainZone::default(),
        }
    }
}

/// One hosting operation, run on the worker thread.
enum Action {
    Probe,
    Start,
    /// Archive the unrecoverable saved world, then start a new one (#1600).
    ArchiveAndStart,
    Stop,
    Guest(String, GuestDecision),
    Share,
}

impl Action {
    fn working(&self) -> &'static str {
        match self {
            Self::Probe => "Checking local world…",
            Self::Start => "Starting world…",
            Self::ArchiveAndStart => "Archiving the saved world and starting a new one…",
            Self::Stop => "Stopping world and saving…",
            Self::Guest(..) => "Updating guest access…",
            Self::Share => "Retrying world registration…",
        }
    }
}

impl Hosting {
    /// Host World in `zone`, for a zone a world can start in. Every start zone has its own save
    /// (#2117): Greyhaven's stays `worlds/default`, another one's is named after it.
    pub fn for_zone(zone: mmorpg_core::ZoneId) -> Self {
        let Some(start) = TerrainZone::of_id(zone) else {
            return Self {
                available: false,
                ..Self::default()
            };
        };
        let mut hosting = Self {
            start_zone: start,
            ..Self::default()
        };
        if start != TerrainZone::default() {
            hosting.directory = crate::roster::config_dir()
                .map(|directory| directory.join("worlds").join(start.directory()));
        }
        hosting
    }

    /// The zone a new character of the hosted world starts in.
    #[must_use]
    pub fn start_zone(&self) -> TerrainZone {
        self.start_zone
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    /// Probe only; opening the game never starts a world.
    pub fn refresh(&self) {
        self.run(Action::Probe);
    }
    pub fn start(&self) {
        self.run(Action::Start);
    }
    /// Only on the owner's click: the saved world is moved aside, never deleted.
    pub fn archive_and_start(&self) {
        self.run(Action::ArchiveAndStart);
    }
    pub fn stop(&self) {
        self.run(Action::Stop);
    }

    pub fn guest_decision(&self, key: String, decision: GuestDecision) {
        self.run(Action::Guest(key, decision));
    }
    pub fn retry_sharing(&self) {
        self.run(Action::Share);
    }
    fn run(&self, action: Action) {
        if matches!(self.state(), State::Working(_)) {
            return;
        }
        let probe = matches!(action, Action::Probe);
        // A user action queues behind a read-only probe instead of silently disappearing.
        if probe && self.operation.try_lock().is_err() {
            return;
        }
        let revision = if probe {
            self.revision.load(Ordering::Acquire)
        } else {
            self.revision.fetch_add(1, Ordering::AcqRel) + 1
        };
        // Polls must not remove and reposition Copy/Approve underneath the pointer.
        // The worker mutex still serializes background probes and user actions.
        if !probe || !matches!(self.state(), State::Ready(..)) {
            self.state.send_replace(State::Working(action.working()));
        }
        let this = self.clone();
        std::thread::spawn(move || {
            let Ok(_guard) = this.operation.lock() else {
                this.state.send_replace(State::Failed(
                    "Local hosting operation failed. Restart the client to retry.".into(),
                ));
                return;
            };
            let result = this.perform(action);
            // A probe started before a user action must not replace its Working state.
            if this.revision.load(Ordering::Acquire) == revision {
                this.state
                    .send_replace(result.unwrap_or_else(State::Failed));
            }
        });
    }

    fn perform(&self, action: Action) -> Result<State, String> {
        let directory = self
            .directory
            .as_ref()
            .ok_or("No save directory. Set MMORPG_CONFIG_DIR to a writable directory.")?;
        let ready = |world: RunningWorld| -> Result<State, String> {
            let status = world.share_status().map_err(|e| e.to_string())?;
            Ok(State::Ready(world, status))
        };
        let running = || {
            local_world::running(directory)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Local world stopped".to_owned())
        };
        match action {
            Action::Stop => {
                local_world::stop(directory).map_err(|error| error.to_string())?;
                return Ok(State::Stopped);
            }
            Action::Guest(key, decision) => {
                let world = running()?;
                world
                    .guest_decision(&key, decision)
                    .map_err(|e| e.to_string())?;
                return ready(world);
            }
            Action::Share => {
                let world = running()?;
                world.retry_sharing().map_err(|e| e.to_string())?;
                return ready(world);
            }
            Action::Probe => {
                return local_world::running(directory)
                    .map_err(|e| e.to_string())
                    .and_then(|world| world.map_or(Ok(State::Stopped), ready))
                    .map_err(|error| {
                        format!(
                            "Cannot reach the local world: {error}. Check {}.",
                            directory.join("host.log").display()
                        )
                    });
            }
            Action::ArchiveAndStart => {
                local_world::archive_recovery(directory)
                    .map_err(|error| format!("Could not archive the saved world: {error}"))?;
            }
            Action::Start => {}
        }
        let executable = match &self.executable {
            Some(executable) => executable.clone(),
            None => std::env::current_exe()
                .map_err(|error| error.to_string())?
                .with_file_name(if cfg!(windows) {
                    "mmorpg-zone-host.exe"
                } else {
                    "mmorpg-zone-host"
                }),
        };
        match local_world::start(directory, &executable, self.start_zone) {
            Ok(world) => ready(world),
            // The host exited because the save cannot be loaded: offer the archive.
            Err(error)
                if error
                    .downcast_ref::<local_world::StartFailure>()
                    .is_some_and(|failure| failure.unrecoverable) =>
            {
                Ok(State::Unrecoverable(error.to_string()))
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Called after Host World selected a character. Wait for the real /readyz result.
    pub async fn ready(&self) -> Result<RunningWorld, String> {
        let mut state = self.state.subscribe();
        loop {
            let current = state.borrow_and_update().clone();
            match current {
                State::Ready(world, _) => return Ok(world),
                State::Working(_) => {}
                State::Failed(error) | State::Unrecoverable(error) => return Err(error),
                State::Stopped => return Err("Choose Host World to start the saved world.".into()),
            }
            state
                .changed()
                .await
                .map_err(|_| "Local host controls closed.")?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stop_is_not_lost_while_a_background_probe_owns_the_worker() {
        let directory = tempfile::tempdir().unwrap();
        let hosting = Hosting {
            directory: Some(directory.path().into()),
            ..Hosting::default()
        };
        let mut state = {
            let _probe = hosting.operation.lock().unwrap();
            hosting.stop();
            assert!(matches!(hosting.state(), State::Working(_)));
            hosting.state.subscribe()
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            state.wait_for(|state| matches!(state, State::Stopped)),
        )
        .await
        .unwrap()
        .unwrap();
    }

    /// A host that exits at startup is reported with what it logged, and an unrecoverable
    /// save offers the archive, which moves the bundle aside before the next start (#1600).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_host_that_exits_at_startup_fails_with_its_reason() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let save = directory.path().join("save");
        let host = |name: &str, line: &str, code: i32| {
            let path = directory.path().join(name);
            std::fs::write(
                &path,
                format!("#!/bin/sh\necho '{line}' >&2\nexit {code}\n"),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        std::fs::create_dir_all(save.join("recovery")).unwrap();
        let mut hosting = Hosting {
            directory: Some(save.clone()),
            executable: Some(host(
                "unrecoverable",
                "Error: the recovery bundle has no readable world seed",
                local_world::UNRECOVERABLE_WORLD_EXIT_CODE,
            )),
            ..Hosting::default()
        };
        let settled = |hosting: &Hosting| {
            let mut state = hosting.state.subscribe();
            async move {
                tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    state.wait_for(|state| !matches!(state, State::Working(_))),
                )
                .await
                .expect("a dead host is reported well before the readiness deadline")
                .unwrap()
                .clone()
            }
        };
        hosting.start();
        let State::Unrecoverable(message) = settled(&hosting).await else {
            panic!("an unloadable save offers the archive");
        };
        assert!(message.contains("no readable world seed"), "{message}");
        assert!(message.contains("host.log"), "{message}");
        assert!(save.join("recovery").is_dir(), "never reset on failure");

        hosting.executable = Some(host("broken", "Error: boom", 1));
        hosting.start();
        let State::Failed(message) = settled(&hosting).await else {
            panic!("any other startup failure is Failed");
        };
        assert!(message.contains("boom"), "{message}");

        hosting.archive_and_start();
        assert!(matches!(settled(&hosting).await, State::Failed(_)));
        assert!(!save.join("recovery").exists());
        let archived: Vec<_> = std::fs::read_dir(save.join("archive"))
            .unwrap()
            .map(|entry| entry.unwrap().path().join("recovery"))
            .collect();
        assert!(matches!(archived.as_slice(), [recovery] if recovery.is_dir()));
    }
}
