//! One real-process lifecycle path: launch from a disposable client process, reuse,
//! reject a second writer, stop with durable recovery, and resume the same world.
use mmorpg_game_server::local_world;
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use std::{path::Path, process::Command};

struct SavedWorld(tempfile::TempDir);
impl Drop for SavedWorld {
    fn drop(&mut self) {
        let _ = local_world::stop(self.0.path());
    }
}

#[test]
#[ignore = "helper process invoked by managed_world_survives_client_exit_and_resumes"]
fn launcher_process() {
    let directory = std::env::var_os("MMORPG_TEST_SAVE").unwrap();
    let zone = std::env::var("MMORPG_TEST_START").map_or(TerrainZone::default(), |name| {
        TerrainZone::named(&name).expect("a start zone")
    });
    local_world::start(
        Path::new(&directory),
        Path::new(env!("CARGO_BIN_EXE_mmorpg-zone-host")),
        zone,
    )
    .unwrap();
}

/// Starts the save's host from a launching process, which then exits.
fn launch(directory: &Path) {
    launch_in(directory, TerrainZone::default());
}

/// [`launch`], with the world started in `zone` (#2117).
fn launch_in(directory: &Path, zone: TerrainZone) {
    let launched = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "launcher_process"])
        .env("MMORPG_TEST_SAVE", directory)
        .env("MMORPG_TEST_START", zone.directory())
        .env("MMORPG_TEST_OFFLINE_HOST", "1")
        .output()
        .unwrap();
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
}

#[test]
fn a_managed_world_starts_in_the_zone_it_is_given() {
    let saved = SavedWorld(tempfile::tempdir().unwrap());
    let directory = saved.0.path();
    launch_in(directory, TerrainZone::Isendale);
    let running = local_world::running(directory).unwrap().unwrap();
    assert!(running.url().ends_with("/zone-2"), "{}", running.url());
    // Invitations join Greyhaven only, so this world offers none.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        let status = running.share_status().unwrap();
        if status.problem.is_some() || std::time::Instant::now() > deadline {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(status.invitation, None);
    assert!(status.problem.unwrap().contains("Greyhaven"));
    local_world::stop(directory).unwrap();
    let recovery = local_world::recovery_directory(directory);
    assert!(recovery.join("zone-2.recovery").is_file());
    assert!(!recovery.join("zone-1.recovery").exists());
}

#[test]
fn managed_world_survives_client_exit_and_resumes() {
    let saved = SavedWorld(tempfile::tempdir().unwrap());
    let directory = saved.0.path();
    // The launching process exits completely. Its authoritative host must remain ready.
    launch(directory);
    let running = local_world::running(directory).unwrap().unwrap();
    let reused = local_world::start(
        directory,
        Path::new("unused-when-already-running"),
        TerrainZone::default(),
    )
    .unwrap();
    assert_eq!(running.url(), reused.url());
    assert_eq!(
        std::fs::read(&running.certificate).unwrap(),
        std::fs::read(&reused.certificate).unwrap()
    );
    let duplicate = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
        .arg("--local-world")
        .arg(directory)
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("already running"));
    assert!(local_world::running(directory).unwrap().is_some());
    local_world::stop(directory).unwrap();
    assert!(local_world::running(directory).unwrap().is_none());
    assert!(!running.certificate.exists());
    let recovery = std::fs::read_dir(directory.join("recovery"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "recovery"))
        .unwrap();
    let before = game_server::RecoveryImage::read_file(&recovery)
        .unwrap()
        .current_tick;
    assert!(before > 0);
    launch(directory);
    local_world::stop(directory).unwrap();
    let after = game_server::RecoveryImage::read_file(&recovery)
        .unwrap()
        .current_tick;
    assert!(after >= before, "saved world must continue, never reset");
    // Idempotent stop and no automatic restart.
    local_world::stop(directory).unwrap();
    assert!(local_world::running(directory).unwrap().is_none());
}

/// The tick the last start of the save's host continued from, as it logged it.
#[cfg(unix)]
fn last_loaded_tick(directory: &Path) -> u64 {
    let log = std::fs::read_to_string(directory.join("host.log")).unwrap();
    log.lines()
        .rev()
        .find_map(|line| line.strip_prefix("world loaded at tick "))
        .and_then(|rest| rest.split(' ').next())
        .and_then(|tick| tick.parse().ok())
        .unwrap_or_else(|| panic!("no world was loaded: {log}"))
}

/// A host killed at an arbitrary moment leaves a startable save (ADR 0026): it held no
/// recovery bundle then, only its baselines. So does one whose newest baseline the crash
/// damaged, and the owner's archive takes the baselines along.
#[cfg(unix)]
#[test]
fn a_killed_world_continues_from_its_newest_baseline() {
    let saved = SavedWorld(tempfile::tempdir().unwrap());
    let directory = saved.0.path();
    let kill = || {
        let running: serde_json::Value =
            serde_json::from_slice(&std::fs::read(directory.join("running.json")).unwrap())
                .unwrap();
        let killed = Command::new("kill")
            .args(["-9", &running["pid"].to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        // The kernel releases the save's lock with the process.
        let started = std::time::Instant::now();
        while !matches!(local_world::running(directory), Ok(None)) {
            assert!(started.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    let baselines = || {
        let mut files: Vec<_> = std::fs::read_dir(directory.join("recovery.baselines"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|name| name == "baseline"))
            .collect();
        files.sort();
        files
    };
    launch(directory);
    // The first save pass can run before tick one and publish the same state under
    // a new sequence number. With no players, only a tick changes the saved world.
    let mut latest = baselines().pop().unwrap();
    let initial = std::fs::read(&latest).unwrap();
    let started = std::time::Instant::now();
    loop {
        let next = baselines().pop().unwrap();
        if next != latest {
            if std::fs::read(&next).unwrap() != initial {
                break;
            }
            latest = next;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    kill();
    assert!(!directory.join("recovery").exists());
    let seed = std::fs::read(directory.join("recovery.world-seed")).unwrap();
    launch(directory);
    let resumed = last_loaded_tick(directory);
    assert!(resumed > 0, "the killed world goes on, never a fresh one");
    kill();
    let files = baselines();
    let whole = std::fs::read(files.last().unwrap()).unwrap();
    std::fs::write(files.last().unwrap(), &whole[..whole.len() / 2]).unwrap();
    launch(directory);
    assert!(last_loaded_tick(directory) > 0);
    let log = std::fs::read_to_string(directory.join("host.log")).unwrap();
    assert!(log.contains("WARNING: the newest saved state could not be loaded"));
    assert_eq!(
        std::fs::read(directory.join("recovery.world-seed")).unwrap(),
        seed
    );
    local_world::stop(directory).unwrap();
    let archive = local_world::archive_recovery(directory).unwrap();
    assert!(archive.join("recovery.baselines").is_dir());
    assert!(archive.join("recovery").is_dir());
    assert!(!directory.join("recovery.baselines").exists());
}

#[test]
fn an_unrecoverable_save_fails_with_its_reason_and_archives_for_a_new_world() {
    let saved = SavedWorld(tempfile::tempdir().unwrap());
    let directory = saved.0.path();
    // A bundle written before per-world seeds (#1111): the host cannot recover it.
    let recovery = local_world::recovery_directory(directory);
    std::fs::create_dir_all(&recovery).unwrap();
    std::fs::write(recovery.join("manifest"), b"GSHR 1\nzone-1\n").unwrap();
    let host = Path::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"));
    // The dead host is reported as a typed failure; the readiness deadline would be a
    // plain message after 30 s.
    let error = local_world::start(directory, host, TerrainZone::default())
        .err()
        .unwrap();
    let failure = error
        .downcast_ref::<local_world::StartFailure>()
        .unwrap_or_else(|| panic!("not reported as a failed start: {error}"));
    assert!(failure.unrecoverable, "{failure}");
    assert!(
        failure.reason.contains("no readable world seed"),
        "{failure}"
    );
    assert_eq!(failure.log, directory.join("host.log"));
    assert!(
        recovery.join("manifest").exists(),
        "a failed start never resets"
    );
    // The owner's explicit archive keeps the bundle and lets a new world start.
    let archive = local_world::archive_recovery(directory).unwrap();
    assert_eq!(archive.parent().unwrap(), directory.join("archive"));
    assert_eq!(
        std::fs::read(archive.join("recovery/manifest")).unwrap(),
        b"GSHR 1\nzone-1\n"
    );
    assert!(!recovery.exists());
    launch(directory);
    assert!(local_world::running(directory).unwrap().is_some());
    // A running world is never archived underneath its host.
    assert!(local_world::archive_recovery(directory).is_err());
    local_world::stop(directory).unwrap();
    assert!(directory.join("characters").is_dir());
    // The new world has its own seed; the archived bundle is untouched.
    assert!(directory.join("recovery.world-seed").exists());
    assert!(archive.join("recovery/manifest").exists());
}
