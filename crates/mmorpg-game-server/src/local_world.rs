//! Game-owned local world lifecycle. The host holds the save lock until graceful shutdown
//! has flushed persistence. Clients own no process handle that could end the world on exit.
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const TIMEOUT: Duration = Duration::from_secs(30);
/// A zone host that cannot bind the ports it picked exits with this code, and the launcher
/// starts it again on fresh ones: another process may take a port between the pick and the
/// host's bind (#1147).
pub const PORT_CONFLICT_EXIT_CODE: i32 = 75;
const PORT_CONFLICT_ATTEMPTS: u32 = 3;

/// Whether serving failed because the status listener or the WebTransport endpoint could not
/// bind its port. Both bind before recovery is consumed, so a retry starts from the same save.
pub fn is_port_conflict(error: &(dyn std::error::Error + 'static)) -> bool {
    use game_server::{MatchHostServerError, MatchHostTransportError};
    matches!(
        error.downcast_ref::<MatchHostServerError>(),
        Some(
            MatchHostServerError::Bind(_)
                | MatchHostServerError::Transport(MatchHostTransportError::Endpoint(_))
        )
    )
}

/// A local world host whose saved world this build cannot recover exits with this code, so
/// the launcher can offer to archive the save instead of retrying it (#1600).
pub const UNRECOVERABLE_WORLD_EXIT_CODE: i32 = 76;

/// The local world's recovery bundle in a save directory.
#[must_use]
pub fn recovery_directory(directory: &Path) -> PathBuf {
    directory.join("recovery")
}

/// A saved world exists but this build cannot recover it: a bundle without its world seed
/// (written before #1111), a content revision or protocol it cannot replay, or a corrupt
/// bundle. The host never resets such a world; only the owner's explicit
/// [`archive_recovery`] puts it aside (#1600).
#[derive(Debug)]
pub struct UnrecoverableWorld(pub String);

impl std::fmt::Display for UnrecoverableWorld {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UnrecoverableWorld {}

/// Whether serving failed because the saved world cannot be recovered.
pub fn is_unrecoverable_world(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<UnrecoverableWorld>().is_some()
}

/// A launched host that exited before it became ready, with the last error it logged.
#[derive(Debug)]
pub struct StartFailure {
    pub reason: String,
    pub log: PathBuf,
    /// The saved world cannot be recovered by this build ([`UnrecoverableWorld`]).
    pub unrecoverable: bool,
}

impl std::fmt::Display for StartFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.unrecoverable {
            write!(
                formatter,
                "This build cannot load the saved world: {}. See {}.",
                self.reason,
                self.log.display()
            )
        } else {
            write!(
                formatter,
                "The local world could not start: {}. See {}; saved data was retained.",
                self.reason,
                self.log.display()
            )
        }
    }
}

impl std::error::Error for StartFailure {}

#[derive(Clone, Serialize, Deserialize)]
pub struct RunningWorld {
    pub port: u16,
    pub status_port: u16,
    /// The zone it starts in (#2117).
    zone: u32,
    control: SocketAddr,
    token: String,
    pub certificate: PathBuf,
    /// The host process holding the save lock, so an unresponsive holder can be named
    /// (#1050).
    pid: u32,
}

impl RunningWorld {
    pub fn sign_owner_claim(&self, body: &[u8], player: u32, epoch: u32) -> Vec<u8> {
        let mut message = player.to_be_bytes().to_vec();
        message.extend_from_slice(&epoch.to_be_bytes());
        message.extend_from_slice(body);
        let signature = ring::hmac::sign(
            &ring::hmac::Key::new(ring::hmac::HMAC_SHA256, self.token.as_bytes()),
            &message,
        );
        let mut payload = vec![1, 3];
        payload.extend_from_slice(signature.as_ref());
        payload.extend_from_slice(body);
        payload
    }

    fn control_socket(&self, action: &str) -> Result<TcpStream> {
        control_socket(self.control, &self.token, action)
    }

    pub fn share_status(&self) -> Result<crate::hosted_access::ShareStatus> {
        read_status(self.control_socket("status")?)
    }

    pub fn guest_decision(
        &self,
        key: &str,
        decision: crate::guest_access::GuestDecision,
    ) -> Result<()> {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid guest key".into());
        }
        self.request(&format!("{} {key}", decision.word()))
    }
    pub fn retry_sharing(&self) -> Result<()> {
        self.request("share")
    }
    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "https://127.0.0.1:{}/game/matches/zone-{}",
            self.port, self.zone
        )
    }

    fn request(&self, action: &str) -> Result<()> {
        self.control_socket(action).map(|_| ())
    }

    fn ready(&self) -> Result<()> {
        self.request("status")?;
        let address = SocketAddr::from(([127, 0, 0, 1], self.status_port));
        // The owner control answers from the first moment, the status port only once the
        // saved world is loaded.
        let mut socket = TcpStream::connect_timeout(&address, Duration::from_millis(300))
            .map_err(|_| StillLoading)?;
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.set_write_timeout(Some(Duration::from_secs(1)))?;
        socket.write_all(b"GET /readyz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut response = [0; 12];
        socket.read_exact(&mut response)?;
        if &response != b"HTTP/1.1 200" && &response != b"HTTP/1.0 200" {
            return Err("local world is not ready".into());
        }
        Ok(())
    }
}

/// The host is alive and answers its owner, but has not finished loading its saved world.
/// Only a save older than baselines (ADR 0026) takes long: it is replayed once, whole.
#[derive(Debug)]
struct StillLoading;

impl std::fmt::Display for StillLoading {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(
            "The world is still loading its save. A save from an older version takes longer, once",
        )
    }
}

impl std::error::Error for StillLoading {}

/// One owner-control request ([`crate::hosted_access::serve_owner_control`]); fails
/// unless the host answers `OK`.
pub(crate) fn control_socket(control: SocketAddr, token: &str, action: &str) -> Result<TcpStream> {
    let mut socket = TcpStream::connect_timeout(&control, Duration::from_millis(300))?;
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    writeln!(socket, "{token} {action}")?;
    let mut response = [0; 2];
    socket.read_exact(&mut response)?;
    if &response != b"OK" {
        return Err("Local hosting action failed. Check local world status and retry.".into());
    }
    Ok(socket)
}

pub(crate) fn read_status(mut socket: TcpStream) -> Result<crate::hosted_access::ShareStatus> {
    let mut size = [0; 4];
    socket.read_exact(&mut size)?;
    let length = u32::from_be_bytes(size) as usize;
    if length > 1_048_576 {
        return Err("Invalid local hosting status".into());
    }
    let mut bytes = vec![0; length];
    socket.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn lock_file(directory: &Path) -> Result<File> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("world.lock"))?)
}

/// The save directory's launcher lock, held until the returned file drops: one start or archive
/// at a time.
fn lock_launcher(directory: &Path) -> Result<File> {
    // Creates the save directory.
    lock_file(directory)?;
    let launcher = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("launcher.lock"))?;
    launcher.lock()?;
    Ok(launcher)
}

fn read_running(directory: &Path) -> Result<RunningWorld> {
    Ok(serde_json::from_slice(&fs::read(
        directory.join("running.json"),
    )?)?)
}

/// Returns a ready managed host, or none if the save is unlocked. A held but unhealthy
/// lock is an error: starting another writer is never a recovery strategy.
pub fn running(directory: &Path) -> Result<Option<RunningWorld>> {
    let file = lock_file(directory)?;
    if file.try_lock().is_ok() {
        return Ok(None);
    }
    let world = read_running(directory)?;
    world.ready().map_err(|error| unresponsive(&world, error))?;
    Ok(Some(world))
}

/// A held lock whose holder does not answer is a hung or foreign host, not a disk or
/// network fault: a timed-out read would otherwise surface as a bare EAGAIN (#1050).
fn unresponsive(
    world: &RunningWorld,
    error: Box<dyn std::error::Error + Send + Sync>,
) -> Box<dyn std::error::Error + Send + Sync> {
    if error.downcast_ref::<std::io::Error>().is_none() {
        return error;
    }
    format!(
        "This world is held by zone host process {}, which is not responding ({error}). Stop that \
         process (it may be an older build that is still running), then choose Host World \
         again; saved data is kept",
        world.pid
    )
    .into()
}

/// Starts the sibling zone-host binary on the save `directory`, whose world starts in the zone
/// `start` (#2117; one save holds one zone's world), or reuses the holder of this save's lock.
/// Concurrent launchers may spawn contenders, but only the lock winner can read saves
/// or create a simulation. Failed starts retain logs and never reset a save.
pub fn start(directory: &Path, executable: &Path, start: TerrainZone) -> Result<RunningWorld> {
    let _launcher = lock_launcher(directory)?;
    let file = lock_file(directory)?;
    let mut host = None;
    if file.try_lock().is_ok() {
        // Release before spawning: the child must acquire and retain the lock itself.
        drop(file);
        host = Some(spawn_host(directory, executable, start)?);
    }
    let mut attempts = 1;
    let mut deadline = Instant::now() + TIMEOUT;
    let outcome = loop {
        let last = match running(directory) {
            Ok(Some(world)) => break Ok(world),
            Ok(None) => None,
            Err(error) => {
                // A host that answers while it loads is working, not hung: giving up on it
                // would leave a long save looking broken (its load ends or it exits).
                if error.is::<StillLoading>() {
                    deadline = Instant::now() + TIMEOUT;
                }
                Some(error)
            }
        };
        // Our host has exited and nothing holds the save: it will never become ready, so
        // report what it logged now instead of waiting out the deadline (#1600).
        if let Some(spawned) = &mut host
            && last.is_none()
            && let Some(status) = spawned.child.try_wait().ok().flatten()
        {
            // A host that lost a port before binding it starts again on fresh ones.
            if status.code() == Some(PORT_CONFLICT_EXIT_CODE) && attempts < PORT_CONFLICT_ATTEMPTS {
                attempts += 1;
                *spawned = spawn_host(directory, executable, start)?;
                continue;
            }
            let log = directory.join("host.log");
            break Err(StartFailure {
                reason: exit_reason(&log, spawned.log_start, status),
                log,
                unrecoverable: status.code() == Some(UNRECOVERABLE_WORLD_EXIT_CODE),
            }
            .into());
        }
        if Instant::now() >= deadline {
            break Err(match last {
                // The lock is held by a host that never answered: name it (#1050).
                Some(error) if error.to_string().contains("not responding") => error,
                _ => format!("World did not become ready. See {}. Retry Host World after correcting the error; saved data was retained.", directory.join("host.log").display()).into(),
            });
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if let Some(mut spawned) = host {
        // Reap the process without tying its lifetime to the launching client.
        std::thread::spawn(move || {
            let _ = spawned.child.wait();
        });
    }
    outcome
}

/// A launched host and where its output starts in the save's shared `host.log`.
struct Spawned {
    child: std::process::Child,
    log_start: u64,
}

/// What an exited host said last: its final `Error:` line, else its last line. Only the
/// output of this run counts, read from the tail of `host.log`.
fn exit_reason(log: &Path, from: u64, status: std::process::ExitStatus) -> String {
    const TAIL: u64 = 64 * 1024;
    let text = (|| -> std::io::Result<String> {
        use std::io::Seek;
        let mut file = File::open(log)?;
        let length = file.metadata()?.len();
        file.seek(std::io::SeekFrom::Start(
            from.max(length.saturating_sub(TAIL)),
        ))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })()
    .unwrap_or_default();
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let line = lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("Error: "))
        .or(lines.last().copied());
    match line {
        Some(line) => {
            // Bounded, but long enough for a message that names two save paths.
            const LIMIT: usize = 1000;
            let line = line.trim_end_matches('.');
            if line.chars().count() > LIMIT {
                line.chars().take(LIMIT).chain(['…']).collect()
            } else {
                line.to_owned()
            }
        }
        None => format!("the zone host exited ({status}) without a message"),
    }
}

fn spawn_host(directory: &Path, executable: &Path, start: TerrainZone) -> Result<Spawned> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("host.log"))?;
    let log_start = log.metadata()?.len();
    let mut command = Command::new(executable);
    // Managed hosting must not inherit development endpoints, stores or routing.
    use crate::settings::hooks;
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MMORPG_")
            && !matches!(
                name.to_str(),
                Some(
                    hooks::SHARED_ART_DIR
                        | hooks::TEST_SETUP_ENDPOINT
                        | hooks::WEBRTC_BIND_IP
                        | hooks::TEST_OFFLINE_HOST
                )
            )
        {
            command.env_remove(name);
        }
    }
    command
        .arg("--local-world")
        .arg(directory)
        .arg("--start")
        .arg(start.directory())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000008 | 0x00000200);
    }
    let child = command.spawn().map_err(|error| {
        format!(
            "Cannot start {}: {error}. Build/install mmorpg-zone-host beside mmorpg-client.",
            executable.display()
        )
    })?;
    Ok(Spawned { child, log_start })
}

/// Puts an unrecoverable saved world aside so a new one can start (#1600): moves its
/// recovery bundle, baselines and world seed into `archive/<UTC time>/` in the save and
/// returns that folder. Nothing is deleted, character records stay, and a running world is
/// refused.
/// Only the owner's explicit action calls this; startup never does.
pub fn archive_recovery(directory: &Path) -> Result<PathBuf> {
    let _launcher = lock_launcher(directory)?;
    let file = lock_file(directory)?;
    file.try_lock()
        .map_err(|_| "Stop the running world before archiving it; saved data was kept.")?;
    let recovery = recovery_directory(directory);
    let seed = crate::world_seed::path_for(&recovery);
    let mut seed_temporary = seed.clone().into_os_string();
    seed_temporary.push(".tmp");
    // The seed moves first: a new world draws a fresh seed over a seed file left behind.
    let beside = crate::baselines::saved_beside(&recovery);
    let items: Vec<PathBuf> = [seed, seed_temporary.into(), recovery]
        .into_iter()
        .chain(beside)
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    if items.is_empty() {
        return Err("There is no saved world to archive.".into());
    }
    let parent = directory.join("archive");
    fs::create_dir_all(&parent)?;
    let stamp = utc_stamp(std::time::SystemTime::now());
    let mut archive = parent.join(&stamp);
    let mut suffix = 1;
    while let Err(error) = fs::create_dir(&archive) {
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(error.into());
        }
        suffix += 1;
        archive = parent.join(format!("{stamp}-{suffix}"));
    }
    for item in items {
        let name = item.file_name().ok_or("archived path has no name")?;
        fs::rename(&item, archive.join(name))?;
    }
    Ok(archive)
}

/// `YYYYMMDDTHHMMSSZ`, a sortable folder name.
fn utc_stamp(time: std::time::SystemTime) -> String {
    let seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Requests graceful shutdown and waits for the *save lock*, including the final flush.
/// Never kills a PID read from a stale file and never forces a second shutdown signal.
pub fn stop(directory: &Path) -> Result<()> {
    let file = lock_file(directory)?;
    if file.try_lock().is_ok() {
        return Ok(());
    }
    read_running(directory)?.request("stop")?;
    let deadline = Instant::now() + TIMEOUT;
    while file.try_lock().is_err() {
        if Instant::now() >= deadline {
            return Err(format!(
                "World is still stopping. Check {} before retrying; do not delete world.lock.",
                directory.join("host.log").display()
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Retained by the zone-host main function through persistence shutdown.
pub struct LocalWorldHost {
    _lock: File,
    directory: PathBuf,
    pub world: RunningWorld,
    pub private_key: PathBuf,
    listener: Option<TcpListener>,
    pub managed: crate::hosted_access::ManagedWorld,
}

impl LocalWorldHost {
    /// Acquires exclusive ownership before touching certificate or persistence data.
    pub fn acquire(directory: &Path, start: TerrainZone) -> Result<Self> {
        let directory = std::path::absolute(directory)?;
        let lock = lock_file(&directory)?;
        lock.try_lock()
            .map_err(|_| "This world is already running; use Host World to reconnect.")?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        // The host binds these itself; losing one first exits with PORT_CONFLICT_EXIT_CODE.
        let port = UdpSocket::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let status_port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let identity = wtransport::Identity::self_signed(["localhost", "127.0.0.1"])?;
        let certificate = directory.join("certificate.pem");
        let private_key = directory.join("key.pem");
        fs::write(
            &certificate,
            identity.certificate_chain().as_slice()[0].to_pem(),
        )?;
        fs::write(&private_key, identity.private_key().to_secret_pem())?;
        let mut random = [0; 32];
        getrandom::fill(&mut random)?;
        let token = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let world = RunningWorld {
            port,
            status_port,
            zone: start.id().get(),
            control: listener.local_addr()?,
            token,
            certificate,
            pid: std::process::id(),
        };
        let mut managed =
            crate::hosted_access::ManagedWorld::open(&directory, world.token.as_bytes())?;
        if start != TerrainZone::default() {
            // Invitations join Greyhaven, zone 1 (#2117).
            managed.keep_private();
        }
        fs::write(directory.join("running.json"), serde_json::to_vec(&world)?)?;
        Ok(Self {
            _lock: lock,
            directory,
            world,
            private_key,
            listener: Some(listener),
            managed,
        })
    }

    /// Local control is loopback only and requires the private per-run capability.
    pub fn serve_control(&mut self, shutdown: mpsc::Sender<()>) -> Result<()> {
        let listener = self
            .listener
            .take()
            .ok_or("local control already started")?;
        Ok(crate::hosted_access::serve_owner_control(
            listener,
            self.world.token.clone(),
            self.managed.clone(),
            shutdown,
        )?)
    }
}

impl Drop for LocalWorldHost {
    fn drop(&mut self) {
        // Remove only transient discovery, while still holding the ownership lock.
        let _ = fs::remove_file(self.directory.join("running.json"));
        let _ = fs::remove_file(&self.private_key);
        let _ = fs::remove_file(&self.world.certificate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_lock_whose_host_never_answers_is_named_not_reported_as_eagain() {
        let directory = tempfile::tempdir().unwrap();
        // A hung host: it holds the save lock and its control socket accepts but never replies.
        let lock = lock_file(directory.path()).unwrap();
        lock.try_lock().unwrap();
        let silent = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let world = RunningWorld {
            port: 1,
            status_port: 1,
            zone: 1,
            control: silent.local_addr().unwrap(),
            token: "t".into(),
            certificate: directory.path().join("certificate.pem"),
            pid: 4242,
        };
        fs::write(
            directory.path().join("running.json"),
            serde_json::to_vec(&world).unwrap(),
        )
        .unwrap();
        let error = running(directory.path()).err().unwrap().to_string();
        assert!(error.contains("zone host process 4242"), "{error}");
        assert!(error.contains("not responding"), "{error}");
    }

    #[test]
    fn archive_folders_are_named_by_utc_time() {
        let at = |seconds| utc_stamp(std::time::UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "19700101T000000Z");
        assert_eq!(at(951_782_400), "20000229T000000Z");
        assert_eq!(at(1_796_467_985), "20261205T105305Z");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_start_reports_this_runs_last_error_line() {
        use std::os::unix::process::ExitStatusExt;
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("host.log");
        fs::write(&log, "Error: an older run\n").unwrap();
        let from = fs::metadata(&log).unwrap().len();
        let status = std::process::ExitStatus::from_raw(1 << 8);
        assert_eq!(
            exit_reason(&log, from, status),
            "the zone host exited (exit status: 1) without a message"
        );
        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        file.write_all(b"loading\nError: no seed.\nshutting down\n")
            .unwrap();
        assert_eq!(exit_reason(&log, from, status), "no seed");
    }

    #[test]
    fn only_a_lost_port_restarts_the_host() {
        use game_server::{MatchHostServerError, MatchHostTransportError};
        let boxed = |error: MatchHostServerError| -> Box<dyn std::error::Error + Send + Sync> {
            Box::new(error)
        };
        let taken = boxed(MatchHostServerError::Bind("address in use".into()));
        assert!(is_port_conflict(taken.as_ref()));
        let endpoint = boxed(MatchHostServerError::Transport(
            MatchHostTransportError::Endpoint("address in use".into()),
        ));
        assert!(is_port_conflict(endpoint.as_ref()));
        let identity = boxed(MatchHostServerError::Transport(
            MatchHostTransportError::Identity("bad key".into()),
        ));
        assert!(!is_port_conflict(identity.as_ref()));
        let other: Box<dyn std::error::Error + Send + Sync> = "corrupt save".into();
        assert!(!is_port_conflict(other.as_ref()));
    }
}
