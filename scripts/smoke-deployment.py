#!/usr/bin/env python3
"""Opt-in acceptance of the single-server Greyhaven deployment (#1355, docs/DEPLOYMENT.md).

Drives `deploy/greyhaven/greyhavenctl` exactly as the runbook does, on this machine in Docker:

- provision a clean instance (PostgreSQL primary + standby, RustFS, migration, serving logins)
  and bootstrap an invitation-only world registered with a loopback setup service;
- a headless native guest (`hosted-client-probe`) is admitted and moves; its saved position
  survives a graceful restart (new link);
- the host is killed abruptly: `start` refuses the unretired grant with a diagnosis, and
  `retire --confirm-stopped` + `start` recover the same world at a later epoch;
- a backup taken while the world runs is restored into an isolated second instance: it
  refuses to serve until retired, then continues the same world and timeline from the backup's
  journal (no reset), with the guest's committed profile exactly as backed up, later
  progress absent, and journal and checkpoints advancing;
- broken object-store or database credentials and invalid configs prevent serving with a
  diagnosis, and leave no grant to retire;
- no generated secret appears in any container log, command output or backup;
- backup retention keeps the configured number.

Needs Docker with compose, openssl, curl, and the setup service checkout beside this repository
(or MMORPG_TEST_SETUP_SERVICE_DIR). --image TAG reuses a release image; --no-build reuses the
probe and setup-service binaries already in the target directory.
"""
import argparse
import json
import os
import re
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
CTL = ROOT / "deploy" / "greyhaven" / "greyhavenctl"


def free_port(kind=socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET, kind) as reservation:
        reservation.bind(("127.0.0.1", 0))
        return reservation.getsockname()[1]


def target(directory):
    result = subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
                                     cwd=directory, timeout=60)
    return Path(json.loads(result)["target_directory"]) / "debug"


def wait_for(predicate, timeout, description):
    deadline = time.monotonic() + timeout
    while True:
        value = predicate()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise TimeoutError(f"timed out waiting for {description}")
        time.sleep(0.5)


class Instance:
    """One deployment: its config file, state directory and greyhavenctl."""

    def __init__(self, root, name, image, setup_endpoint, transcript, **settings):
        self.state = root / name
        self.state.mkdir(parents=True)
        self.config = root / f"{name}.env"
        self.name = name
        self.transcript = transcript
        self.settings = dict(
            MMORPG_INSTANCE=name, MMORPG_STATE_DIR=str(self.state), MMORPG_IMAGE=image,
            MMORPG_HOST_ID=f"{name}-host", MMORPG_INVITES="1",
            MMORPG_PRIMARY_PORT=str(free_port()), MMORPG_STANDBY_PORT=str(free_port()),
            MMORPG_OBJECTS_PORT=str(free_port()), MMORPG_PORT=str(free_port(socket.SOCK_DGRAM)),
            MMORPG_STATUS_PORT=str(free_port()), MMORPG_WEBRTC_BIND_IP="127.0.0.1",
            MMORPG_TEST_SETUP_ENDPOINT=setup_endpoint, MMORPG_CHECKPOINT_INTERVAL_TICKS="60",
            MMORPG_READY_TIMEOUT_S="120", **settings)
        self.write()

    def write(self, **changes):
        settings = {key: value for key, value in dict(self.settings, **changes).items() if value is not None}
        self.config.write_text("".join(f"{key}={value}\n" for key, value in settings.items()))

    def ctl(self, *arguments, check=True, timeout=600):
        clean = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
        result = subprocess.run([str(CTL), "--config", str(self.config), *arguments], env=clean,
                                capture_output=True, text=True, timeout=timeout)
        self.transcript.append(result.stdout + result.stderr)
        if check and result.returncode != 0:
            raise RuntimeError(f"greyhavenctl {' '.join(arguments)} ({self.name}) failed:\n{result.stderr}")
        return result

    def owner_status(self):
        result = self.ctl("owner", "status", check=False)
        return json.loads(result.stdout) if result.returncode == 0 else None

    def link(self):
        return wait_for(lambda: (self.owner_status() or {}).get("invitation"), 90, f"{self.name}'s world link")

    def psql(self, sql):
        result = subprocess.run(["docker", "exec", f"{self.name}-primary-1", "psql", "-At", "-F", " ", "-U",
                                 "postgres", "-d", "mmorpg", "-c", sql], capture_output=True, text=True,
                                check=True, timeout=60)
        return result.stdout.strip()

    def grant(self):
        epoch, host, retired = self.psql(
            "SELECT epoch, host_id, retired FROM mmorpg_coordination.zones WHERE zone_id=1").split()
        return {"epoch": int(epoch), "host": host, "retired": retired == "t"}

    def stream(self):
        world, timeline, last_tick, checkpoint_tick = self.psql(
            "SELECT world_id, timeline, last_tick, coalesce(checkpoint_tick, -1) FROM mmorpg_persistence.streams"
            " WHERE zone_id=1").split()
        return {"world": world, "timeline": int(timeline), "lastTick": int(last_tick),
                "checkpointTick": int(checkpoint_tick)}

    def profile(self, character):
        return json.loads(self.ctl("profile", character).stdout.strip().splitlines()[-1])

    def ready(self):
        url = f"http://127.0.0.1:{self.settings['MMORPG_STATUS_PORT']}/readyz"
        return subprocess.run(["curl", "-sf", url], capture_output=True).returncode == 0

    def logs(self):
        text = []
        for service in ("host", "primary", "standby", "objects"):
            result = subprocess.run(["docker", "logs", f"{self.name}-{service}-1"], capture_output=True, text=True)
            text.append(result.stdout + result.stderr)
        return "\n".join(text)

    def secret_values(self):
        directory = self.state / "secrets"
        return [path.read_text().strip() for path in directory.iterdir()
                if path.is_file() and not path.name.endswith(".env")]

    def destroy(self):
        self.ctl("stop", check=False)
        self.ctl("destroy", "--yes-delete-world", check=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--image", help="use this release image instead of building one")
    parser.add_argument("--no-build", action="store_true", help="use the probe and setup-service binaries already built")
    parser.add_argument("--keep", action="store_true", help="keep the instances and files for inspection")
    options = parser.parse_args()
    setup = Path(os.environ.get("MMORPG_TEST_SETUP_SERVICE_DIR", ROOT.parent / "multiplayer-setup-service"))
    if not options.no_build:
        subprocess.run(["cargo", "build", "--locked", "-p", "mmorpg-client", "--example", "hosted-client-probe"],
                       cwd=ROOT, check=True, timeout=1800)
        subprocess.run(["cargo", "build", "--locked", "--bin", "multiplayer-setup-service"], cwd=setup,
                       check=True, timeout=600)
    probe = target(ROOT) / "examples" / "hosted-client-probe"
    api = target(setup) / "multiplayer-setup-service"
    image = options.image or subprocess.run([str(CTL), "build"], check=True, capture_output=True, text=True,
                                            timeout=3600).stdout.strip()

    temporary_root = ROOT / "target" / "deployment-smoke"
    temporary_root.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="run-", dir=temporary_root))
    tag = f"mmorpg-smoke-{os.getpid()}"
    transcript, receipts, processes, instances = [], [], [], []
    clean = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}

    try:
        setup_port = free_port()
        endpoint = f"http://127.0.0.1:{setup_port}"
        setup_log = (directory / "setup.log").open("w")
        # TURN credentials point at a closed port: guests take the direct loopback path.
        processes.append(subprocess.Popen([str(api)], stdout=setup_log, stderr=setup_log, env=dict(
            clean, BIND_ADDR=f"127.0.0.1:{setup_port}", TURN_URLS=f"turn:127.0.0.1:{free_port()}?transport=tcp",
            TURN_SHARED_SECRET=secrets.token_hex(16))))
        wait_for(lambda: subprocess.run(["curl", "-sf", f"{endpoint}/health"], capture_output=True).returncode == 0,
                 30, "setup service")
        guest_env = dict(clean, MMORPG_TEST_SETUP_ENDPOINT=endpoint, MMORPG_WEBRTC_BIND_IP="127.0.0.1",
                         MMORPG_CONFIG_DIR=str(directory / "guest"))

        source = Instance(directory, f"{tag}-a", image, endpoint, transcript, MMORPG_BACKUP_KEEP="2")
        instances.append(source)

        def visit(instance, link, approve, seconds=6):
            log = (directory / "probe.log").open("a")
            process = subprocess.Popen([str(probe), "visit", "ada", link, str(seconds)], env=guest_env,
                                       stdout=subprocess.PIPE, stderr=log, text=True)
            if approve:
                pending = wait_for(lambda: [g for g in (instance.owner_status() or {"guests": []})["guests"]
                                            if g["pending"]], 60, "the guest's admission request")
                instance.ctl("owner", "approve", pending[0]["code"])
            output, _ = process.communicate(timeout=180)
            log.close()
            assert process.returncode == 0, f"guest visit failed; see {directory}/probe.log"
            events = [json.loads(line) for line in output.splitlines() if line.startswith("{")]
            entered = next(e for e in events if e["event"] == "guest_ready")["position"]
            left = next(e for e in events if e["event"] == "guest_left")["position"]
            return entered, left

        def near(a, b):
            return sum(abs(x - y) for x, y in zip(a, b)) < 150

        def character():
            entitlements = json.loads((source.state / "invites" / "guest-access.json").read_text())
            (entry,) = entitlements.values()
            return entry["character"]

        # 1. Provision from a clean environment and bootstrap the world.
        source.ctl("provision")
        source.ctl("bootstrap")
        link = source.link()
        assert link.startswith("https://moenarch.com/native.html?")
        source.ctl("owner", "invite", "1")
        _, first = visit(source, link, approve=True)
        receipts.append({"phase": "provisioned_bootstrapped_guest_admitted", "grant": source.grant()})

        # 2. Graceful restart: the guest's saved position survives.
        source.ctl("restart")
        link = source.link()
        entered, second = visit(source, link, approve=False)
        assert near(entered, first), f"restart lost the guest's position: {entered} vs {first}"
        receipts.append({"phase": "graceful_restart_keeps_progress", "saved": first, "entered": entered})

        # 3. Abrupt loss: no automatic takeover, explicit retirement, then the same world.
        world = source.stream()
        killed = source.grant()
        subprocess.run(["docker", "kill", f"{source.name}-host-1"], check=True, capture_output=True)
        refused = source.ctl("start", check=False)
        assert refused.returncode != 0 and "retire --confirm-stopped" in refused.stderr, refused.stderr
        assert not source.grant()["retired"], "a crashed host's grant was retired without the operator"
        source.ctl("retire", "--confirm-stopped")
        source.ctl("start")
        link = source.link()
        recovered = source.stream()
        assert (recovered["world"], recovered["timeline"]) == (world["world"], world["timeline"])
        assert source.grant()["epoch"] > killed["epoch"]
        entered, third = visit(source, link, approve=False)
        assert near(entered, second), f"crash recovery lost the guest's position: {entered} vs {second}"
        receipts.append({"phase": "abrupt_kill_refused_then_retired_and_recovered",
                         "killed_epoch": killed["epoch"], "recovered_epoch": source.grant()["epoch"],
                         "lastTick": world["lastTick"], "recoveredTick": recovered["lastTick"]})

        # 4. Backup while serving; later progress must not reach the restored copy.
        hero = character()
        at_backup = source.profile(hero)
        backup = Path(source.ctl("backup").stdout.strip().splitlines()[-1])
        backed_up_tick = int((backup / "streams.tsv").read_text().split("\t")[7])
        _, fourth = visit(source, link, approve=False)
        later = source.profile(hero)
        assert later["revision"] > at_backup["revision"]
        receipts.append({"phase": "backup_while_serving", "profile": at_backup, "later": later})

        # 5. Restore into an isolated instance.
        drill = Instance(directory, f"{tag}-b", image, endpoint, transcript)
        instances.append(drill)
        drill.ctl("restore", str(backup))
        stale = drill.ctl("start", check=False)
        assert stale.returncode != 0 and "retire --confirm-stopped" in stale.stderr, stale.stderr
        drill.ctl("retire", "--confirm-stopped")
        drill.ctl("start")
        restored = drill.stream()
        assert (restored["world"], restored["timeline"]) == (world["world"], world["timeline"]), "silent reset"
        assert restored["lastTick"] >= backed_up_tick
        assert drill.profile(hero) == at_backup, "the restored profile differs from the backed-up one"
        drill_link = drill.link()
        assert drill_link != link
        entered, _ = visit(drill, drill_link, approve=False)
        assert near(entered, third), f"restored guest did not enter at the backed-up position: {entered} vs {third}"
        continued = wait_for(lambda: (lambda s: s if s["checkpointTick"] > restored["lastTick"] else None)(
            drill.stream()), 120, "a checkpoint after the restore")
        assert source.ready() and not source.grant()["retired"], "the drill disturbed the source world"
        receipts.append({"phase": "isolated_restore_continues_journal_and_checkpoints",
                         "backedUpTick": backed_up_tick, "restoredTick": restored["lastTick"],
                         "checkpointAfterRestore": continued["checkpointTick"],
                         "entered": entered, "backedUpPosition": third, "laterPosition": fourth})

        # 6. Broken storage and invalid config refuse to serve, with a diagnosis.
        drill.ctl("stop")
        host_env = drill.state / "secrets" / "host.env"
        good = host_env.read_text()
        for broken, expected in (("AWS_SECRET_ACCESS_KEY", "checkpoint"), ("MMORPG_ZONE_STANDBY_URL", "db error")):
            # The object store's key, or the standby login's password, is wrong.
            host_env.write_text("".join(
                re.sub(r"^(AWS_SECRET_ACCESS_KEY=).*$|^(MMORPG_ZONE_STANDBY_URL=postgres://[^:]+:)[^@]+",
                       lambda match: (match.group(1) or match.group(2)) + "wrong", line)
                if line.startswith(broken + "=") else line
                for line in good.splitlines(keepends=True)))
            failed = drill.ctl("start", check=False)
            assert failed.returncode != 0 and expected in failed.stderr and not drill.ready(), failed.stderr
            host_env.write_text(good)
        for changes, expected in (
                ({"MMORPG_INVITES": "0", "MMORPG_BIND_IP": "0.0.0.0"}, "must be loopback"),
                ({"MMORPG_ZONE_DATABASE_URL": "postgres://x"}, "not a deployment setting"),
                ({"MMORPG_INVITES": "yes"}, "MMORPG_INVITES must be"),
                ({"MMORPG_GRANT_TTL_MS": "soon"}, "MMORPG_GRANT_TTL_MS")):
            drill.write(**changes)
            failed = drill.ctl("start", check=False)
            assert failed.returncode != 0 and expected in failed.stderr and not drill.ready(), failed.stderr
        drill.write()
        assert drill.grant()["retired"], "a refused start left a grant behind"
        drill.ctl("start")
        receipts.append({"phase": "broken_storage_and_config_refuse_with_diagnosis", "grant": drill.grant()})

        # 7. Retention keeps MMORPG_BACKUP_KEEP=2.
        source.ctl("backup")
        time.sleep(1.1)
        source.ctl("backup")
        kept = sorted(path.name for path in (source.state / "backups").iterdir())
        assert len(kept) == 2 and backup.name not in kept, kept
        receipts.append({"phase": "retention", "kept": kept})

        # 8. No generated secret anywhere visible.
        values = [value for instance in instances for value in instance.secret_values()]
        visible = "\n".join(transcript + [instance.logs() for instance in instances])
        for path in (source.state / "backups").rglob("*"):
            if path.is_file():
                visible += path.read_bytes().decode("latin-1")
        assert len(values) >= 14 and not any(value in visible for value in values), "a secret leaked"
        receipts.append({"phase": "no_secrets_in_logs_outputs_or_backups", "secrets_checked": len(values)})

        print(json.dumps({"passed": True, "image": image, "receipts": receipts, "directory": str(directory)},
                         indent=1))
    finally:
        if not options.keep:
            for instance in instances:
                instance.destroy()
        for process in processes:
            process.terminate()
            process.wait(timeout=30)
        if not options.keep:
            shutil.rmtree(directory, ignore_errors=True)


if __name__ == "__main__":
    main()
