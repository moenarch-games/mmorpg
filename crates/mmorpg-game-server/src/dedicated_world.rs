//! Invitations to a dedicated persistent world (#1353, [ADR 0013]). The durable host
//! serves the world on its own; `MMORPG_WORLD_INVITES` names this host's private
//! invitation directory: the guests' public keys and character entitlements
//! (`guest-access.json`, as Host World keeps them) and, while the host runs, the
//! loopback owner-control capability (`owner-control.json`, 0600). The owner works the
//! invitation with `mmorpg-zone-host --world-owner DIRECTORY ACTION` on the same machine.
//!
//! [ADR 0013]: ../../../docs/adr/0013-dedicated-world-invitations.md
use crate::{guest_access::GuestDecision, hosted_access::ManagedWorld, hosted_access::ShareStatus};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CONTROL_FILE: &str = "owner-control.json";

/// What an owner command needs to reach the running host: never printed or logged.
#[derive(Serialize, Deserialize)]
struct OwnerControl {
    control: SocketAddr,
    token: String,
    pid: u32,
}

/// Held by the durable host for as long as it serves: the directory lock (one host per
/// invitation directory), the guest entitlements and the owner-control listener.
pub struct DedicatedWorldOwner {
    _lock: File,
    directory: PathBuf,
    token: String,
    listener: Option<TcpListener>,
    pub managed: ManagedWorld,
}

impl DedicatedWorldOwner {
    pub fn acquire(directory: &Path) -> Result<Self> {
        let directory = std::path::absolute(directory)?;
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("invites.lock"))?;
        lock.try_lock().map_err(|_| {
            format!(
                "{} is already used by a running zone host; give each world its own invitation directory",
                directory.display()
            )
        })?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let mut random = [0; 32];
        getrandom::fill(&mut random)?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let managed = ManagedWorld::open_dedicated(&directory, token.as_bytes())?;
        let control = OwnerControl {
            control: listener.local_addr()?,
            token: token.clone(),
            pid: std::process::id(),
        };
        let mut options = OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(directory.join(CONTROL_FILE))?
            .write_all(&serde_json::to_vec(&control)?)?;
        Ok(Self {
            _lock: lock,
            directory,
            token,
            listener: Some(listener),
            managed,
        })
    }

    /// Starts the loopback owner control; `stop` requests the host's graceful shutdown.
    pub fn serve_control(&mut self, shutdown: tokio::sync::mpsc::Sender<()>) -> Result<()> {
        let listener = self
            .listener
            .take()
            .ok_or("owner control already started")?;
        Ok(crate::hosted_access::serve_owner_control(
            listener,
            self.token.clone(),
            self.managed.clone(),
            shutdown,
        )?)
    }
}

impl Drop for DedicatedWorldOwner {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.directory.join(CONTROL_FILE));
    }
}

/// The owner's side: commands to the host serving `directory`'s world.
pub struct DedicatedWorld(OwnerControl);

impl DedicatedWorld {
    pub fn open(directory: &Path) -> Result<Self> {
        let bytes = fs::read(directory.join(CONTROL_FILE)).map_err(|_| {
            format!(
                "No zone host is serving the world of {}. Start the durable host with MMORPG_WORLD_INVITES={}.",
                directory.display(),
                directory.display()
            )
        })?;
        Ok(Self(serde_json::from_slice(&bytes)?))
    }

    fn request(&self, action: &str) -> Result<std::net::TcpStream> {
        crate::local_world::control_socket(self.0.control, &self.0.token, action).map_err(|error| {
            format!(
                "The zone host (process {}) refused or did not answer `{}`: {error}",
                self.0.pid,
                action.split(' ').next().unwrap_or(action)
            )
            .into()
        })
    }

    pub fn status(&self) -> Result<ShareStatus> {
        crate::local_world::read_status(self.request("status")?)
    }

    /// Opens the world to new guests for `seconds`.
    pub fn invite(&self, seconds: u64) -> Result<()> {
        self.request(&format!("invite {seconds}")).map(drop)
    }

    /// Closes it to new guests; admitted guests keep their access.
    pub fn revoke(&self) -> Result<()> {
        self.request("revoke").map(drop)
    }

    /// Registers a new link now (the previous one stops locating the world).
    pub fn share(&self) -> Result<()> {
        self.request("share").map(drop)
    }

    pub fn stop(&self) -> Result<()> {
        self.request("stop").map(drop)
    }

    /// `key` is a guest's full key or the unique start of one (at least its 12-character code).
    pub fn decide(&self, key: &str, decision: GuestDecision) -> Result<String> {
        let key = key.to_ascii_lowercase();
        if key.len() < 12 || key.len() > 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Name a guest by its 12-character code or full key".into());
        }
        let matches: Vec<_> = self
            .status()?
            .guests
            .into_iter()
            .filter(|guest| guest.key.starts_with(&key))
            .map(|guest| guest.key)
            .collect();
        let [full] = matches.as_slice() else {
            return Err(if matches.is_empty() {
                "No guest has that code".into()
            } else {
                "Several guests share that code; give the full key".into()
            });
        };
        self.request(&format!("{} {full}", decision.word()))?;
        Ok(full.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn owner_control_needs_the_capability_and_stops_with_the_host() {
        let directory = tempfile::tempdir().unwrap();
        let mut owner = DedicatedWorldOwner::acquire(directory.path()).unwrap();
        assert!(
            DedicatedWorldOwner::acquire(directory.path()).is_err(),
            "one host per invitation directory"
        );
        let (stop, mut stopped) = tokio::sync::mpsc::channel(1);
        owner.serve_control(stop).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(directory.path().join(CONTROL_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let world = DedicatedWorld::open(directory.path()).unwrap();
        let control_file = directory.path().join(CONTROL_FILE);
        let blocking = |f: Box<dyn FnOnce() + Send>| tokio::task::spawn_blocking(f);

        blocking(Box::new(move || {
            let status = world.status().unwrap();
            assert_eq!(status.admission, Some(Default::default()), "starts closed");
            assert!(status.invitation.is_none(), "not registered while unserved");
            world.invite(3_600).unwrap();
            assert!(world.status().unwrap().admission.unwrap().open);
            assert!(world.invite(0).is_err());
            world.revoke().unwrap();
            assert!(!world.status().unwrap().admission.unwrap().open);
            assert!(
                world
                    .decide("0123456789ab", GuestDecision::Approve)
                    .is_err()
            );
            assert!(world.decide("short", GuestDecision::Approve).is_err());

            let forged = DedicatedWorld(OwnerControl {
                token: "0".repeat(64),
                ..serde_json::from_slice(&fs::read(control_file).unwrap()).unwrap()
            });
            assert!(
                forged.status().is_err(),
                "a wrong capability is not answered"
            );
            assert!(forged.invite(60).is_err());
            assert!(forged.stop().is_err());
            world.stop().unwrap();
        }))
        .await
        .unwrap();
        stopped.recv().await.unwrap();
        let path = owner.directory.join(CONTROL_FILE);
        drop(owner);
        assert!(!path.exists());
    }
}
