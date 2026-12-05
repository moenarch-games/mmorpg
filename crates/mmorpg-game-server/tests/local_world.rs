//! One real-process lifecycle path: launch from a disposable client process, reuse,
//! reject a second writer, stop with durable recovery, and resume the same world.
use mmorpg_game_server::local_world;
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
    local_world::start(
        Path::new(&directory),
        Path::new(env!("CARGO_BIN_EXE_mmorpg-zone-host")),
    )
    .unwrap();
}

#[test]
fn managed_world_survives_client_exit_and_resumes() {
    let saved = SavedWorld(tempfile::tempdir().unwrap());
    let directory = saved.0.path();
    // The launching process exits completely. Its authoritative host must remain ready.
    let launched = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "launcher_process"])
        .env("MMORPG_TEST_SAVE", directory)
        .env("MMORPG_TEST_OFFLINE_HOST", "1")
        .output()
        .unwrap();
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    let running = local_world::running(directory).unwrap().unwrap();
    let reused = local_world::start(directory, Path::new("unused-when-already-running")).unwrap();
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
    let restarted = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "launcher_process"])
        .env("MMORPG_TEST_SAVE", directory)
        .env("MMORPG_TEST_OFFLINE_HOST", "1")
        .output()
        .unwrap();
    assert!(restarted.status.success());
    local_world::stop(directory).unwrap();
    let after = game_server::RecoveryImage::read_file(&recovery)
        .unwrap()
        .current_tick;
    assert!(after >= before, "saved world must continue, never reset");
    // Idempotent stop and no automatic restart.
    local_world::stop(directory).unwrap();
    assert!(local_world::running(directory).unwrap().is_none());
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
    let error = local_world::start(directory, host).err().unwrap();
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
    let launched = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "launcher_process"])
        .env("MMORPG_TEST_SAVE", directory)
        .env("MMORPG_TEST_OFFLINE_HOST", "1")
        .output()
        .unwrap();
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    assert!(local_world::running(directory).unwrap().is_some());
    // A running world is never archived underneath its host.
    assert!(local_world::archive_recovery(directory).is_err());
    local_world::stop(directory).unwrap();
    assert!(directory.join("characters").is_dir());
    // The new world has its own seed; the archived bundle is untouched.
    assert!(directory.join("recovery.world-seed").exists());
    assert!(archive.join("recovery/manifest").exists());
}
