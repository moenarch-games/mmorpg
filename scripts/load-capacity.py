#!/usr/bin/env python3
"""Opt-in sustained multiplayer load and capacity evidence (#1359, docs/reviews/capacity/README.md).

Runs real `mmorpg-zone-host` processes (release, durable PostgreSQL mode) on the deployment's
storage — `deploy/greyhaven/compose.yaml`'s PostgreSQL 17 primary, its streaming physical
standby that every acknowledged commit waits for, and RustFS (S3) checkpoints — and drives
them with `mmorpg-scenario load`: one real WebTransport session per bot, each claiming a
durable character, through a loopback relay that counts UDP bytes and can add delay and loss.

Each run samples the host's operator status (committed tick, per-tick commit time, journal,
checkpoints), host and load-generator CPU and memory from /proc, the database containers'
CPU and memory, PostgreSQL commits, WAL and standby replay lag. After the bots log out it
reads every character's committed profile with the host's `profile` step and compares it with
the level, experience and copper the bot was last shown: a lower committed value is lost
acknowledged progression, a higher one a duplicated grant.

Wall-clock numbers here are capacity evidence, never correctness gates (Atlas 7.1.i1256); the
deterministic contracts stay in .performance/contract.json and the scenario tests. Heavy:
run it on a quiet machine, never in routine CI.

Examples:
  scripts/load-capacity.py --memory-max 8G --out ../load-out --runs crowd:16 --runs dispersed:64 --seconds 90
  scripts/load-capacity.py --memory-max 8G --out ../load-out --runs crowd:16@zones=2 --runs seam:16 \
      --runs crowd:8@delay=50,loss=0.02,churn=2 --recovery 8

It refuses to start without a memory cap (`--memory-max SIZE` re-runs it inside its own
`systemd-run --user --scope` with MemoryMax and no swap; the Docker databases sit outside it)
or a `--max-players` bound, and aborts a run when the machine's available memory falls low.

Each `--runs` entry is MIX:PLAYERS[@key=value,...] with keys zones (concurrent Greyhaven zones on
one host), hosts (that many hosts, each with its own zones, sharing the replicated database),
sites (crowd bots' creature sites: local density, 1 = everyone at one site), join (joins and
logouts per second, a login burst; default --join-rate), delay (one-way ms), loss (share per
direction), churn (reconnects per bot-minute), dbdelay (one-way ms added to every database
connection of the hosts: durable commit latency), seconds, warmup, hz (bot command rate), seed,
window (the host's MMORPG_MAX_UNCOMMITTED_MS; 0 = serial commits), contention=1 (a direct-I/O
writer on the database volumes' filesystem for the run) and crashloss=selective|snapshot|events|wal (the
hosts' MMORPG_CRASH_LOSS, ADR 0023, default selective; the log is OUT/wal). `--recovery N[@key=value,...]`
(repeatable) adds a crowd run that kills the host under N players 9 s after its last snapshot,
from the window's middle, retires it and measures recovery: the loss window from the killed
tick back to the recovered one, and what the bots saw rolled back. Needs Docker with compose, a Rust
toolchain and openssl; no GPU or bundles.

Discovery sweeps (#1359): `--base SPEC --sweep KEY=V1,V2,...` runs SPEC once per value of one
dimension, in the given order of increasing stress, and stops that sweep at the first run that
misses service quality (`QUALITY`), so an overload is diagnosed rather than pushed further;
`--refine K` then bisects up to K times between the last good and the first bad value. Each
`--sweep` varies one dimension from the same base; `--repeat N` repeats every run (matched runs,
same seed). Every run records its complete versioned parameters, a one-line reproduction and the
hardware, build and content fingerprints; `--summarize` prints capacity curves.
"""
import argparse
import asyncio
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import secrets
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import ROOT, free_port, host_env

COMPOSE =ROOT / "deploy" / "greyhaven" / "compose.yaml"
TICK_HZ = 60
SCHEMA = "mmorpg.capacity-run/v2"
# The scenario parameters' version: bump it when a key's meaning or a default changes, so a
# recorded run never silently compares with one that drove a different workload.
SCENARIO_VERSION = 2
SPEC_DEFAULTS = {"zones": 1, "hosts": 1, "sites": 3, "delay": 0, "loss": 0.0, "churn": 0.0,
                 "dbdelay": 0, "hz": 10.0, "seed": 1359}
FLOAT_KEYS = ("loss", "churn", "seconds", "warmup", "hz", "join")
INT_KEYS = ("zones", "hosts", "sites", "delay", "dbdelay", "seed", "window", "contention")
# The hosts' crash-loss policy (`crashloss=`, MMORPG_CRASH_LOSS, ADR 0023): unset is the hosts'
# default, `selective`. Every host keeps its local write-ahead log (`selective`, `wal`) in the
# output directory, on disk whatever --storage says.
CRASH_LOSS = ("selective", "snapshot", "events", "wal")
# A recovery run kills its host this many ticks after the zone's last snapshot (9 s of the
# default 10 s interval), so the policies' loss windows compare near their worst case.
KILL_AFTER_SNAPSHOT_TICKS = 540
SNAPSHOT_TICKS = 600  # the hosts' default snapshot interval, 10 s
# Status samples further apart than this span a host outage (the sampler reads every 0.25 s).
OUTAGE_GAP_S = 1.0
# Service quality a run must hold to count as served (advisory evidence, never a gate): every
# bot joined and logged out, every zone committed ≥ 95 % of 60 Hz, and command→ack p95 within
# 250 ms (window + a commit on a quiet disk; the design target is 100 ms).
QUALITY = {"committedHzMin": 57.0, "ackP95MsMax": 250.0}
# The load generator counts as saturated when its own timers fire this late (p99) or it uses
# this share of its worker threads: its numbers then measure itself, not the host.
GENERATOR_LAG_P99_MS = 20.0
GENERATOR_CPU_SHARE = 0.85
MARK_PERIOD_S = 120  # diagnostics keep 128 sampled seconds: mark at least this often
# Outside work counts as contention above these (the machine is shared): a database sync
# slower than 5 ms (quiet: ~0.3 ms), I/O pressure above 10 % or a load above 3/4 of the cores.
CONTENDED_SYNC_MS = 5.0
CONTENDED_IO_PRESSURE = 10.0
CONTENDED_LOAD_SHARE = 0.75
CLOCK = os.sysconf("SC_CLK_TCK")
PAGE = os.sysconf("SC_PAGE_SIZE")


def percentile(values, p):
    if not values:
        return None
    ordered = sorted(values)
    index = round(p / 100 * (len(ordered) - 1))
    return round(ordered[min(index, len(ordered) - 1)], 3)


def dist(values):
    if not values:
        return {"count": 0}
    return {"count": len(values), "mean": round(statistics.fmean(values), 3),
            "p50": percentile(values, 50), "p95": percentile(values, 95),
            "p99": percentile(values, 99), "max": round(max(values), 3)}


def run(command, **kwargs):
    return subprocess.run(command, check=True, capture_output=True, text=True, **kwargs).stdout.strip()


# --- identity and hardware -----------------------------------------------------------------

def hardware():
    def read(path):
        try:
            return Path(path).read_text()
        except OSError:
            return ""
    cpu = next((line.split(":", 1)[1].strip() for line in read("/proc/cpuinfo").splitlines()
                if line.startswith("model name")), platform.processor())
    memory = next((int(line.split()[1]) // 1024 for line in read("/proc/meminfo").splitlines()
                   if line.startswith("MemTotal")), 0)
    release = dict(line.split("=", 1) for line in read("/etc/os-release").splitlines() if "=" in line)
    try:
        gpu = run(["nvidia-smi", "--query-gpu=name", "--format=csv,noheader"], timeout=10)
    except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
        gpu = "unknown"
    return {"cpu": cpu, "logicalCpus": os.cpu_count(), "memoryMiB": memory,
            "os": release.get("PRETTY_NAME", "").strip('"'), "kernel": platform.release(),
            "gpu": gpu, "note": "the GPU plays no part: hosts and bots are headless"}


def identity(binaries):
    lock = (ROOT / "Cargo.lock").read_bytes()
    host = json.loads(run([str(binaries / "mmorpg-zone-host"), "--version"]))
    try:
        commit = run(["git", "rev-parse", "HEAD"], cwd=ROOT)
        dirty = bool(run(["git", "status", "--porcelain"], cwd=ROOT))
    except (OSError, subprocess.CalledProcessError):
        commit, dirty = "unknown", True
    binaries_sha = {name: hashlib.sha256((binaries / name).read_bytes()).hexdigest()
                    for name in ("mmorpg-zone-host", "mmorpg-scenario")}
    return {"commit": commit, "dirty": dirty, "rustc": run(["rustc", "-V"]),
            "cargoLockSha256": hashlib.sha256(lock).hexdigest(), "host": host,
            "binariesSha256": binaries_sha, "profile": "release",
            "features": ["mmorpg-game-server/postgres"]}


def fingerprint(value):
    """A short stable hash of a JSON value: matched runs share hardware, build and content."""
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()[:16]


def fingerprints(hardware_info, identity_info):
    host = identity_info["host"]
    return {"hardware": fingerprint(hardware_info),
            "build": fingerprint({key: identity_info[key] for key in
                                  ("commit", "dirty", "rustc", "cargoLockSha256", "binariesSha256",
                                   "profile", "features")}),
            "content": host.get("greyhavenContentRevision"), "protocol": host.get("protocolId")}


def scope_memory():
    """(current, max) bytes of this process's own memory-capped cgroup, or None."""
    try:
        relative = Path("/proc/self/cgroup").read_text().strip().split("::", 1)[1]
        base = Path("/sys/fs/cgroup") / relative.lstrip("/")
        limit = (base / "memory.max").read_text().strip()
        return None if limit == "max" else (int((base / "memory.current").read_text()), int(limit))
    except (OSError, IndexError, ValueError):
        return None


def load_average():
    return [float(value) for value in Path("/proc/loadavg").read_text().split()[:3]]


def io_pressure():
    """The share of the last 60 s some task stalled on I/O (PSI), in percent."""
    try:
        line = Path("/proc/pressure/io").read_text().splitlines()[0]
    except OSError:
        return None
    return float(dict(item.split("=") for item in line.split()[1:])["avg60"])


def memory_cap():
    """This process's own cgroup v2 `memory.max` (the scope `--memory-max` or
    `systemd-run -p MemoryMax=` creates), in bytes, or None. A parent slice's cap is
    shared with unrelated work and does not count."""
    try:
        relative = Path("/proc/self/cgroup").read_text().strip().split("::", 1)[1]
        value = (Path("/sys/fs/cgroup") / relative.lstrip("/") / "memory.max").read_text().strip()
    except (OSError, IndexError):
        return None
    return None if value == "max" else int(value)


def available_memory_mib():
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith("MemAvailable"):
            return int(line.split()[1]) // 1024
    return 0


# --- storage: the deployment's compose services --------------------------------------------

class Storage:
    """PostgreSQL primary + streaming standby + RustFS from deploy/greyhaven/compose.yaml."""

    def __init__(self, directory, kind="disk"):
        self.kind = kind
        self.files = ["-f", str(COMPOSE)]
        if kind == "tmpfs":
            self.files += ["-f", str(Path(__file__).with_name("load-capacity.tmpfs.yaml"))]
        self.state = directory / "state"
        self.name = f"mmorpg-load-{os.getpid()}"
        self.ports = {"primary": free_port(), "standby": free_port(), "objects": free_port()}
        self.secret = {name: secrets.token_hex(16) for name in
                       ("postgres-superuser", "replication", "coordinator", "journal", "profiles",
                        "objects-access", "objects-secret")}
        self.bucket = "load-checkpoints"
        secrets_dir = self.state / "secrets"
        (self.state / "run").mkdir(parents=True)
        secrets_dir.mkdir(parents=True)
        for name in ("postgres-superuser", "replication"):
            (secrets_dir / name).write_text(self.secret[name])
            (secrets_dir / name).chmod(0o644)
        (secrets_dir / "objects.env").write_text(
            f"RUSTFS_ACCESS_KEY={self.secret['objects-access']}\n"
            f"RUSTFS_SECRET_KEY={self.secret['objects-secret']}\n")
        (secrets_dir / "objects-tool.env").write_text(
            "RCLONE_CONFIG_OBJ_TYPE=s3\nRCLONE_CONFIG_OBJ_PROVIDER=Other\n"
            f"RCLONE_CONFIG_OBJ_ENDPOINT=http://127.0.0.1:{self.ports['objects']}\n"
            f"RCLONE_CONFIG_OBJ_ACCESS_KEY_ID={self.secret['objects-access']}\n"
            f"RCLONE_CONFIG_OBJ_SECRET_ACCESS_KEY={self.secret['objects-secret']}\n"
            "RCLONE_CONFIG_OBJ_FORCE_PATH_STYLE=true\n")
        for name in ("secrets/host.env", "secrets/migrate.env", "run/host.env", "run/operator.env"):
            (self.state / name).write_text("")
        self.environment = dict(
            os.environ, MMORPG_INSTANCE=self.name, MMORPG_STATE_DIR=str(self.state),
            MMORPG_IMAGE="unused-by-storage", MMORPG_STOP_TIMEOUT_S="1", MMORPG_UID=str(os.getuid()), MMORPG_GID=str(os.getgid()),
            MMORPG_PRIMARY_PORT=str(self.ports["primary"]), MMORPG_STANDBY_PORT=str(self.ports["standby"]),
            MMORPG_OBJECTS_PORT=str(self.ports["objects"]))

    def compose(self, *arguments, check=True, timeout=600):
        return subprocess.run(["docker", "compose", *self.files, "-p", self.name, *arguments],
                              env=self.environment, check=check, capture_output=True, text=True,
                              timeout=timeout)

    def psql(self, statement, service="primary"):
        return self.compose("exec", "-T", service, "psql", "-v", "ON_ERROR_STOP=1", "--quiet",
                            "--no-align", "--tuples-only", "--username", "postgres", "--dbname",
                            "mmorpg", "-c", statement, timeout=60).stdout.strip()

    def up(self):
        self.compose("up", "-d", "--wait", "primary", "standby", "objects", timeout=900)
        deadline = time.monotonic() + 120
        while self.psql("SELECT count(*) FROM pg_stat_replication WHERE state='streaming'") != "1":
            if time.monotonic() > deadline:
                raise TimeoutError("the standby never streamed from the primary")
            time.sleep(1)
        deadline = time.monotonic() + 60
        while self.compose("run", "--rm", "objects-tool", "mkdir", f"obj:{self.bucket}",
                           check=False).returncode != 0:
            if time.monotonic() > deadline:
                raise TimeoutError("could not create the checkpoint bucket")
            time.sleep(1)

    def fsync_probe(self):
        """pg_test_fsync on the primary's data volume: the sync latency every commit pays."""
        result = self.compose("exec", "-T", "primary", "pg_test_fsync", "-s", "1", "-f",
                              "/var/lib/postgresql/data/fsync-probe", check=False, timeout=120)
        probe = {}
        section = None
        for line in result.stdout.splitlines():
            if "one 8kB write" in line:
                section = "one8kB"
            elif "two 8kB writes" in line:
                section = None
            elif section and "ops/sec" in line:
                name, rest = line.split(None, 1)
                probe[name] = {"opsPerSecond": float(rest.split()[0]), "usecsPerOp": float(rest.split()[2])}
        self.compose("exec", "-T", "primary", "rm", "-f", "/var/lib/postgresql/data/fsync-probe", check=False)
        return {"volume": self.kind, "oneWrite8kB": probe}

    def url(self, login, where="primary"):
        password = self.secret["postgres-superuser"] if login == "postgres" else self.secret[login]
        user = "postgres" if login == "postgres" else f"greyhaven_{login}"
        return f"postgres://{user}:{password}@127.0.0.1:{self.ports[where]}/mmorpg"

    def delayed_environment(self, proxies):
        """The hosts' database URLs through `proxies` ({"primary": DelayProxy, ...})."""
        environment = self.host_environment()
        for where, proxy in proxies.items():
            for key, value in environment.items():
                environment[key] = value.replace(f"127.0.0.1:{self.ports[where]}/", f"127.0.0.1:{proxy.port}/")
        return environment

    def logins(self):
        for login, role in (("coordinator", "mmorpg_zone_coordinator"), ("journal", "mmorpg_zone_journal"),
                            ("profiles", "mmorpg_character_profiles")):
            self.psql(f"CREATE ROLE greyhaven_{login} LOGIN PASSWORD '{self.secret[login]}' IN ROLE {role}")

    def host_environment(self):
        return {
            "MMORPG_COORDINATOR_DATABASE_URL": self.url("coordinator"),
            "MMORPG_COORDINATOR_STANDBY_URL": self.url("coordinator", "standby"),
            "MMORPG_CHARACTER_STANDBY_URL": self.url("profiles", "standby"),
            "MMORPG_ZONE_DATABASE_URL": self.url("journal"),
            "MMORPG_ZONE_STANDBY_URL": self.url("journal", "standby"),
            "AWS_ACCESS_KEY_ID": self.secret["objects-access"],
            "AWS_SECRET_ACCESS_KEY": self.secret["objects-secret"],
            "MMORPG_CHECKPOINT_S3_ENDPOINT": f"http://127.0.0.1:{self.ports['objects']}",
            "MMORPG_CHECKPOINT_S3_BUCKET": self.bucket,
            "MMORPG_CHECKPOINT_ALLOW_HTTP": "1",
        }

    def database_stats(self):
        """Commits, WAL position and standby replay lag, for rates over a window."""
        row = self.psql(
            "SELECT (SELECT xact_commit FROM pg_stat_database WHERE datname='mmorpg'),"
            " pg_wal_lsn_diff(pg_current_wal_lsn(),'0/0')::bigint,"
            " coalesce((SELECT extract(epoch FROM replay_lag)*1000 FROM pg_stat_replication LIMIT 1),0)")
        commits, wal, lag = row.split("|")
        return {"commits": int(commits), "walBytes": int(wal), "replayLagMs": float(lag)}

    def container_stats(self):
        result = subprocess.run(
            ["docker", "stats", "--no-stream", "--format", "{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}"],
            capture_output=True, text=True, timeout=30)
        stats = {}
        for line in result.stdout.splitlines():
            name, cpu, memory = line.split("\t")
            if not name.startswith(self.name):
                continue
            used = memory.split("/")[0].strip()
            scale = {"KiB": 1 / 1024, "MiB": 1, "GiB": 1024, "B": 1 / 1048576}
            unit = next(unit for unit in ("KiB", "MiB", "GiB", "B") if used.endswith(unit))
            stats[name.removeprefix(self.name + "-").rsplit("-", 1)[0]] = {
                "cpuPercent": float(cpu.rstrip("%")), "memoryMiB": float(used[:-len(unit)]) * scale[unit]}
        return stats

    def down(self):
        self.compose("down", "-v", "--remove-orphans", check=False, timeout=300)


class DelayProxy(threading.Thread):
    """A loopback TCP forwarder that delays every chunk by a fixed one-way time, in order:
    a database that far away (`dbdelay=MS`, the durable-commit-latency dimension)."""

    def __init__(self, target_port, delay_ms):
        super().__init__(daemon=True)
        self.target = target_port
        self.delay = delay_ms / 1000
        self.port = free_port()
        self.ready = threading.Event()
        self.loop = None
        self.server = None
        # Client→server chunks: each waits a round trip before its answer, so their rate
        # over the commit rate approximates round trips per commit.
        self.chunks = {"up": 0, "down": 0}

    def run(self):
        self.loop = asyncio.new_event_loop()
        self.loop.run_until_complete(self.serve())

    async def serve(self):
        self.server = await asyncio.start_server(self.client, "127.0.0.1", self.port)
        self.ready.set()
        try:
            await self.server.serve_forever()
        except asyncio.CancelledError:
            pass

    async def client(self, reader, writer):
        try:
            upstream_reader, upstream_writer = await asyncio.open_connection("127.0.0.1", self.target)
        except OSError:
            writer.close()
            return
        await asyncio.gather(self.pipe(reader, upstream_writer, "up"), self.pipe(upstream_reader, writer, "down"),
                             return_exceptions=True)

    async def pipe(self, reader, writer, direction):
        loop = asyncio.get_running_loop()
        queue = asyncio.Queue()

        async def deliver():
            while True:
                due, data = await queue.get()
                if data is None:
                    break
                wait = due - loop.time()
                if wait > 0:
                    await asyncio.sleep(wait)
                writer.write(data)
                await writer.drain()

        delivery = asyncio.create_task(deliver())
        try:
            while data := await reader.read(65536):
                self.chunks[direction] += 1
                queue.put_nowait((loop.time() + self.delay, data))
        finally:
            queue.put_nowait((0.0, None))
            try:
                await delivery
            finally:
                writer.close()

    def start_serving(self):
        self.start()
        if not self.ready.wait(10):
            raise RuntimeError("the database delay proxy did not start")
        return self

    def stop(self):
        if self.loop and self.server:
            self.loop.call_soon_threadsafe(self.server.close)


class NoStorage:
    """`--host memory`: the development character host (file characters, no PostgreSQL), a
    baseline of what simulation, projection and transport sustain without the durable path."""

    durable = False
    kind = "none"

    def __init__(self, directory):
        self.directory = directory

    def host_environment(self):
        return {}

    def container_stats(self):
        return {}

    def database_stats(self):
        return None

    def up(self):
        pass

    def down(self):
        pass


Storage.durable = True


# --- hosts ---------------------------------------------------------------------------------

class Host:
    """One `mmorpg-zone-host` process serving `zones`: durable, or the memory baseline."""

    def __init__(self, binaries, storage, directory, name, zones, certificate, key, mode, extra=None):
        self.binary = binaries / "mmorpg-zone-host"
        self.name = name
        self.zones = zones
        self.port = free_port(socket.SOCK_DGRAM)
        self.status_port = free_port()
        self.operator = directory / f"{name}-operator"
        self.operator.mkdir(mode=0o700, exist_ok=True)
        self.environment = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
        self.durable = storage.durable
        self.environment.update(storage.host_environment())
        self.environment.update(host_env(
            cert=certificate, key=key, zones=zones, port=self.port, status_port=self.status_port, drain_grace_ms=500,
            MMORPG_HOST_ID=name, MMORPG_BIND_IP="127.0.0.1", MMORPG_OPERATOR_DIR=self.operator))
        if not self.durable:
            self.environment.pop("MMORPG_OPERATOR_DIR")
            # A development character directory remembers its zones: one per host.
            characters = directory / f"{name}-characters"
            characters.mkdir(exist_ok=True)
            self.environment["MMORPG_CHARACTER_DIR"] = str(characters)
        self.environment.update(extra or {})
        if "MMORPG_DIAGNOSTICS_SCENARIO" in self.environment:
            self.environment["MMORPG_DIAGNOSTICS_DIR"] = str(directory / f"{name}-diagnostics")
        self.log_path = directory / f"{name}.log"
        self.mode = mode
        self.process = None

    def url(self, zone):
        return f"https://127.0.0.1:{self.port}/game/matches/zone-{zone}"

    def step(self, mode, **variables):
        environment = dict(self.environment, MMORPG_PERSISTENCE_MODE=mode, **variables)
        environment.pop("MMORPG_OPERATOR_DIR", None)
        return subprocess.run([str(self.binary)], env=environment, capture_output=True, text=True,
                              timeout=120)

    def start(self, mode=None):
        self.mode = mode or self.mode
        log = self.log_path.open("a")
        log.write(f"--- start mode={self.mode} at {time.time():.3f}\n")
        log.flush()
        started = time.monotonic()
        environment = dict(self.environment)
        if self.durable:
            environment["MMORPG_PERSISTENCE_MODE"] = self.mode
        self.process = subprocess.Popen([str(self.binary)], stdout=log, stderr=log, env=environment)
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        deadline = time.monotonic() + 180
        while True:
            if self.process.poll() is not None:
                raise RuntimeError(f"{self.name} exited during startup; see {self.log_path}")
            try:
                with opener.open(f"http://127.0.0.1:{self.status_port}/readyz", timeout=0.5) as answer:
                    if answer.status == 200:
                        return time.monotonic() - started
            except (urllib.error.URLError, TimeoutError, ConnectionError, OSError):
                pass
            if time.monotonic() > deadline:
                raise TimeoutError(f"{self.name} never became ready; see {self.log_path}")
            time.sleep(0.05)

    def status(self):
        if not self.durable:
            return None
        result = subprocess.run([str(self.binary), "--operator", str(self.operator), "status"],
                                capture_output=True, text=True, timeout=10)
        if result.returncode != 0:
            return None
        try:
            value = json.loads(result.stdout)
        except json.JSONDecodeError:
            return None
        return value.get("answer", value) if isinstance(value, dict) else None

    def mark(self, label):
        """A manual diagnostics capture (#1496); the bundle's name, or None if refused. A
        capture in progress or the cooldown after one (an automatic capture under overload)
        is waited out, for up to 20 s."""
        deadline = time.monotonic() + 20
        while True:
            result = subprocess.run([str(self.binary), "--operator", str(self.operator), "mark", label],
                                    capture_output=True, text=True, timeout=10)
            try:
                value = json.loads(result.stdout)
            except json.JSONDecodeError:
                return None
            answer = value.get("answer", value) if isinstance(value, dict) else {}
            if answer.get("accepted"):
                return answer.get("incident")
            if answer.get("reason") not in ("cooling down", "a capture is in progress") or time.monotonic() > deadline:
                return None
            time.sleep(1)

    def stop(self, graceful=True):
        if self.process is None or self.process.poll() is not None:
            return None
        started = time.monotonic()
        if graceful:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(timeout=150)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        else:
            self.process.kill()
            self.process.wait()
        return time.monotonic() - started


def proc_sample(pid):
    try:
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        status = Path(f"/proc/{pid}/status").read_text()
    except OSError:
        return None
    rss = next((int(line.split()[1]) / 1024 for line in status.splitlines() if line.startswith("VmRSS")), 0)
    threads = next((int(line.split()[1]) for line in status.splitlines() if line.startswith("Threads")), 0)
    # CPU by thread name: which part of the host (tokio workers running the tick task, the
    # storage worker, checkpoint publisher, ...) spends it. perf needs privileges; this does not.
    by_name = {}
    for task in Path(f"/proc/{pid}/task").glob("*"):
        try:
            name = (task / "comm").read_text().strip()
            task_fields = (task / "stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        by_name[name] = by_name.get(name, 0.0) + (int(task_fields[11]) + int(task_fields[12])) / CLOCK
    # Bytes the process sent to storage and its write calls (the local write-ahead log, #1548).
    try:
        io = dict(line.split(": ") for line in Path(f"/proc/{pid}/io").read_text().splitlines())
        written, writes = int(io["write_bytes"]), int(io["syscw"])
    except (OSError, KeyError, ValueError):
        written, writes = None, None
    return {"cpuSeconds": (int(fields[11]) + int(fields[12])) / CLOCK, "rssMiB": rss, "threads": threads,
            "writeBytes": written, "writeCalls": writes,
            "threadCpuSeconds": by_name}


class Sampler(threading.Thread):
    """Samples hosts' operator status and /proc, the load generator and the database."""

    def __init__(self, hosts, storage, period=0.25):
        super().__init__(daemon=True)
        self.hosts = hosts
        self.storage = storage
        self.period = period
        self.load_pid = None
        self.samples = []
        self.containers = []
        self.done = threading.Event()

    def run(self):
        last_containers = 0.0
        while not self.done.is_set():
            now = time.monotonic()
            sample = {"t": now, "hosts": {}, "load": proc_sample(self.load_pid) if self.load_pid else None}
            for host in self.hosts:
                sample["hosts"][host.name] = {"proc": proc_sample(host.process.pid) if host.process else None,
                                              "status": host.status()}
            self.samples.append(sample)
            if now - last_containers > 5:
                last_containers = now
                try:
                    entry = {"t": now, "stats": self.storage.container_stats(), "loadAverage": load_average()}
                    database = self.storage.database_stats()
                    if database:
                        entry["replayLagMs"] = database["replayLagMs"]
                    self.containers.append(entry)
                except (subprocess.SubprocessError, ValueError, StopIteration):
                    pass
            self.done.wait(max(0.0, self.period - (time.monotonic() - now)))


def summarize_host(name, samples, window, players):
    inside = [sample for sample in samples if window[0] <= sample["t"] <= window[1]]
    entries = [(sample["t"], sample["hosts"][name]) for sample in inside if name in sample["hosts"]]
    procs = [(t, entry["proc"]) for t, entry in entries if entry["proc"]]
    result = {}
    if len(procs) >= 2:
        span = procs[-1][0] - procs[0][0]
        # Positive steps only: a crash-and-recover run restarts the process (counters reset).
        pairs = list(zip(procs, procs[1:]))
        cpu = sum(max(0.0, b["cpuSeconds"] - a["cpuSeconds"]) for (_, a), (_, b) in pairs) / span
        rss = [proc["rssMiB"] for _, proc in procs]
        result["cpuCores"] = round(cpu, 3)
        result["cpuCoresPerPlayer"] = round(cpu / players, 5) if players else None
        result["rssMiB"] = {"start": round(rss[0], 1), "end": round(rss[-1], 1), "max": round(max(rss), 1)}
        result["rssMiBPerPlayer"] = round(rss[-1] / players, 3) if players else None
        result["threads"] = procs[-1][1]["threads"]
        if all(proc.get("writeBytes") is not None for _, proc in procs):
            result["diskWriteKiBPerSecond"] = round(sum(
                max(0, b["writeBytes"] - a["writeBytes"]) for (_, a), (_, b) in pairs) / 1024 / span, 1)
            result["writeCallsPerSecond"] = round(sum(
                max(0, b["writeCalls"] - a["writeCalls"]) for (_, a), (_, b) in pairs) / span, 1)
        by_thread = {}
        for (_, a), (_, b) in pairs:
            for name, seconds in b["threadCpuSeconds"].items():
                step = seconds - a["threadCpuSeconds"].get(name, 0.0)
                by_thread[name] = by_thread.get(name, 0.0) + max(0.0, step)
        result["cpuCoresByThread"] = {name: round(seconds / span, 3) for name, seconds in sorted(by_thread.items())
                                      if seconds > 0.005 * span}
    statuses = [(t, entry["status"]) for t, entry in entries if entry["status"]]
    zones = {}
    for t, status in statuses:
        for zone in status.get("zones", []):
            zones.setdefault(zone["zone"], []).append((t, dict(zone, serving=status.get("phase") == "serving")))
    result["zones"] = {}
    for zone, series in zones.items():
        storage = [entry["storage"] for _, entry in series]
        journal = [item["journal"] for item in storage]
        commit = [item["lastCommitMs"] for item in journal]
        # A crash-and-recover run restarts the zone, at an earlier tick or (a replayed
        # write-ahead log) the same one: rates count the sampled steps that went forward
        # while the host served (not across the outage's gap in the samples, nor while a
        # restarted host answers its operator but still recovers), and the steps back are
        # the rollback (#1548).
        steps = [(b[0] - a[0],
                  b[1]["storage"]["journal"]["committedTick"] - a[1]["storage"]["journal"]["committedTick"],
                  b[1]["tick"] - a[1]["tick"], a[1]["serving"] and b[1]["serving"])
                 for a, b in zip(series, series[1:])]
        serving = [(dt, committed, simulated) for dt, committed, simulated, served in steps
                   if served and committed >= 0 and dt <= OUTAGE_GAP_S]
        span = sum(dt for dt, _, _ in serving)
        ticks = sum(committed for _, committed, _ in serving)
        sim_ticks = sum(simulated for _, _, simulated in serving)
        rolled_back = sum(-simulated for _, _, simulated, _ in steps if simulated < 0)
        hz = ticks / span if span else None
        result["zones"][str(zone)] = {
            "committedTickHz": round(hz, 2) if hz else None,
            "simulatedTickHz": round(sim_ticks / span, 2) if span else None,
            "rolledBackTicks": rolled_back,
            "tickDeficitPercent": round(100 * (1 - hz / TICK_HZ), 2) if hz else None,
            "commitMsSampled": dist(commit),
            "maxCommitMs": journal[-1]["maxCommitMs"],
            "lagTicks": dist([item["lagTicks"] for item in journal]),
            "retainedBatches": {"max": max(item["retainedBatches"] for item in journal),
                                "limit": journal[-1]["maxBatches"]},
            "retainedBytes": {"max": max(item["retainedBytes"] for item in journal),
                              "limit": journal[-1]["maxBytes"]},
            "replayTicks": {"max": max(item["replayTicks"] for item in journal),
                            "limit": journal[-1]["maxReplayTicks"]},
            "headroomPercentMin": min(item["headroomPercent"] for item in journal),
            "checkpointsPublished": storage[-1]["checkpoint"]["published"] - storage[0]["checkpoint"]["published"],
            "checkpointFailures": storage[-1]["checkpoint"]["failures"],
            # Each snapshot's object upload and fenced transaction (ADR 0023): the last
            # value changes once per published snapshot.
            "snapshotTransactionMs": dist(sorted({item["checkpoint"]["transactionMs"] for item in storage
                                                  if item["checkpoint"].get("transactionMs")})),
            "snapshotUploadMsMax": storage[-1]["checkpoint"].get("maxUploadMs"),
            "snapshotTransactionMsMax": storage[-1]["checkpoint"].get("maxTransactionMs"),
            "checkpointAgeSMax": max(item["checkpoint"]["ageS"] for item in storage),
            "live": all(item["live"] for item in storage),
            "fenced": any(item["fenced"] for item in storage),
            "problems": sorted({item["problem"] for item in storage if item["problem"]}),
            "activePlayers": series[-1][1]["players"]["active"],
            "wal": summarize_wal(storage, span),
        }
    degraded = sorted({problem for _, status in statuses for problem in status.get("degraded", [])})
    result["degraded"] = degraded
    result["statusSamples"] = len(statuses)
    return result


def summarize_wal(storage, span):
    """The local write-ahead log over a run's window (`selective` and `wal`, #1548): rates and
    the durability delay from the operator status's cumulative counters, counting only the
    steps that went forward (a recovered host starts them again at zero)."""
    logs = [item.get("wal") for item in storage]
    if not logs or any(log is None for log in logs) or not logs[-1]["frames"] and not logs[0]["frames"]:
        return None

    def grown(read):
        return sum(max(0, read(b) - read(a)) for a, b in zip(logs, logs[1:]))

    bounds = logs[-1]["durability"]["boundsMs"]
    buckets = [grown(lambda log, index=index: log["durability"]["buckets"][index])
               for index in range(len(bounds) + 1)]
    total = sum(buckets)

    def at_most(p):
        if not total:
            return None
        rank, seen = -(-total * p // 100), 0
        for index, count in enumerate(buckets):
            seen += count
            if seen >= rank:
                return bounds[index] if index < len(bounds) else f">{bounds[-1]}"
        return None

    frames, written, syncs = (grown(lambda log, key=key: log[key]) for key in ("frames", "bytes", "syncs"))
    per = (lambda value: round(value / span, 1)) if span else (lambda value: None)
    return {"framesPerSecond": per(frames), "bytesPerSecond": per(written), "syncsPerSecond": per(syncs),
            "bytesTotal": written, "framesTotal": frames, "syncsTotal": syncs,
            "maxSyncMs": max(log["maxSyncMs"] for log in logs),
            "durabilityMsAtMost": {"p50": at_most(50), "p99": at_most(99)},
            "durabilityMsMax": max(log["durability"]["maxMs"] for log in logs),
            "loggedImportantTotal": grown(lambda log: log["loggedImportant"]),
            "loggedTransientTotal": grown(lambda log: log["loggedTransient"]),
            "loggedImportantPerSecond": per(grown(lambda log: log["loggedImportant"])),
            "loggedTransientPerSecond": per(grown(lambda log: log["loggedTransient"]))}


def summarize_load_process(samples, window):
    procs = [(sample["t"], sample["load"]) for sample in samples
             if sample["load"] and window[0] <= sample["t"] <= window[1]]
    if len(procs) < 2:
        return None
    span = procs[-1][0] - procs[0][0]
    return {"cpuCores": round((procs[-1][1]["cpuSeconds"] - procs[0][1]["cpuSeconds"]) / span, 3),
            "rssMiBMax": round(max(proc["rssMiB"] for _, proc in procs), 1)}


def summarize_containers(containers, window):
    inside = [entry["stats"] for entry in containers if window[0] <= entry["t"] <= window[1]]
    result = {}
    for stats in inside:
        for name, value in stats.items():
            result.setdefault(name, {"cpu": [], "memory": []})
            result[name]["cpu"].append(value["cpuPercent"])
            result[name]["memory"].append(value["memoryMiB"])
    summary = {name: {"cpuPercentMean": round(statistics.fmean(value["cpu"]), 1),
                      "cpuPercentMax": round(max(value["cpu"]), 1),
                      "memoryMiBMax": round(max(value["memory"]), 1)} for name, value in result.items()}
    lags = [entry["replayLagMs"] for entry in containers
            if "replayLagMs" in entry and window[0] <= entry["t"] <= window[1]]
    if lags:
        summary["standbyReplayLagMs"] = dist(lags)
    return summary


def window_load_average(containers, window):
    """The machine's 1-minute load average sampled through the window (contention record)."""
    return dist([entry["loadAverage"][0] for entry in containers
                 if "loadAverage" in entry and window[0] <= entry["t"] <= window[1]])


def diagnostics_window(directory, incidents, window_unix):
    """Per-second means over the measurement window from the run's captures' summary.json
    (waiting for `incidents`, its own marks, to be written): game-server's timings (ms of elapsed and CPU per second, max ms) and the
    zones' work counters (#1496), for correlating a run's latency with the work behind it."""
    by_second = {}
    for incident in incidents:
        deadline = time.monotonic() + 20  # written after the post-trigger period
        while not (directory / incident / "summary.json").exists() and time.monotonic() < deadline:
            time.sleep(0.5)
    # Every bundle's history counts, automatic captures' too: together they cover the window.
    for path in sorted(directory.glob("incident-*/summary.json")):
        try:
            summary = json.loads(path.read_text())
        except (OSError, json.JSONDecodeError):
            continue
        for second in summary.get("windows", []):
            if window_unix[0] * 1000 <= second.get("unixMs", 0) <= window_unix[1] * 1000:
                by_second[second["unixMs"]] = second
    seconds = [by_second[key] for key in sorted(by_second)]
    incident = ",".join(incidents)
    if not seconds:
        return {"incident": incident, "seconds": 0}
    count = len(seconds)
    timings = {}
    for second in seconds:
        for name, timing in second.get("timings", {}).items():
            entry = timings.setdefault(name, {"count": 0, "totalUs": 0, "cpuUs": 0, "maxUs": 0})
            entry["count"] += timing["count"]
            entry["totalUs"] += timing["totalUs"]
            entry["cpuUs"] += timing.get("cpuUs") or 0
            entry["maxUs"] = max(entry["maxUs"], timing["maxUs"])
    zone = {}
    for second in seconds:
        for key, value in second.get("zone", {}).items():
            if isinstance(value, dict):
                for inner, number in value.items():
                    zone[f"{key}.{inner}"] = zone.get(f"{key}.{inner}", 0) + number
            elif key != "peakLocalDensity":
                zone[key] = zone.get(key, 0) + value
    events = {}
    for second in seconds:
        for key, value in second.get("events", {}).items():
            events[key] = events.get(key, 0) + value
    return {
        "incident": incident,
        "seconds": count,
        "timingsPerSecond": {name: {"calls": round(t["count"] / count, 1),
                                    "elapsedMs": round(t["totalUs"] / count / 1000, 2),
                                    "cpuMs": round(t["cpuUs"] / count / 1000, 2),
                                    "maxMs": round(t["maxUs"] / 1000, 2)}
                             for name, t in sorted(timings.items())},
        "zonePerSecond": {key: round(value / count, 1) for key, value in sorted(zone.items())},
        "peakLocalDensity": max(second.get("zone", {}).get("peakLocalDensity", 0) for second in seconds),
        "players": max(second.get("zone", {}).get("players", 0) for second in seconds),
        "events": events,
        "uncommittedTicksMax": max(second.get("queues", {}).get("uncommittedTicksMax", 0) for second in seconds),
        "anomalousSeconds": sum(1 for second in seconds if second.get("anomalies")),
    }


def automatic_incidents(directory):
    """The automatic captures a run's host wrote: their rules and attribution verdict."""
    found = []
    for path in sorted(directory.glob("incident-*/summary.json")):
        try:
            summary = json.loads(path.read_text())
        except (OSError, json.JSONDecodeError):
            continue
        trigger = summary.get("trigger", {})
        if trigger.get("kind") == "manual":
            continue
        attribution = summary.get("attribution", {})
        found.append({"incident": summary.get("incident"), "reasons": trigger.get("reasons"),
                      "unixMs": trigger.get("unixMs"), "verdict": attribution.get("verdict"),
                      "timings": (attribution.get("timings") or [])[:5],
                      "workload": attribution.get("workload")})
    return found


def quality(result):
    """Whether a run held service quality (`QUALITY`), with each reason it did not."""
    load, spec = result["load"], result["spec"]
    reasons = []
    if load["joined"] < spec["players"]:
        reasons.append(f"joined {load['joined']}/{spec['players']}")
    if load.get("loggedOut", 0) < load["joined"]:
        reasons.append(f"logged out {load.get('loggedOut', 0)}/{load['joined']}")
    hz = [zone["committedTickHz"] for host in result["hosts"].values()
          for zone in host.get("zones", {}).values() if zone.get("committedTickHz") is not None]
    if not result["hosts"] or any(not host.get("zones") for host in result["hosts"].values()):
        hz = hz or [load["snapshots"]["servedTickHz"]]
    if hz and min(hz) < QUALITY["committedHzMin"]:
        reasons.append(f"committed {min(hz):.1f} Hz")
    p95 = load["commandAckMs"].get("p95")
    if p95 is None or p95 > QUALITY["ackP95MsMax"]:
        reasons.append(f"ack p95 {p95} ms")
    if load.get("lostSessions"):
        reasons.append(f"{load['lostSessions']} sessions lost")
    lost = sum(len(check.get("lost", [])) + len(check.get("duplicated", []))
               for check in result.get("progression", {}).values() if isinstance(check, dict))
    if lost:
        reasons.append(f"{lost} profiles lost or duplicated")
    return {"served": not reasons, "reasons": reasons, "thresholds": QUALITY}


def contention(result):
    """Whether outside work disturbed the run: a slow database sync before it (the per-run
    probe), I/O pressure or a machine load that leaves the run less than its cores. A run that
    misses service quality under contention says little about the host (#1359: every stalled
    run of the discovery cycle started with a 22–258 ms fdatasync instead of ~0.3 ms)."""
    probe = (result.get("fsyncBefore") or {}).get("oneWrite8kB", {}).get("fdatasync", {})
    sync_ms = probe["usecsPerOp"] / 1000 if "usecsPerOp" in probe else None
    pressure = max(value for value in (result.get("ioPressureBefore"), result.get("ioPressureAfter"), 0.0)
                   if value is not None)
    load = (result.get("loadAverageWindow") or {}).get("mean") or (result.get("loadAverageBefore") or [0])[0]
    reasons = []
    if sync_ms is not None and sync_ms > CONTENDED_SYNC_MS:
        reasons.append(f"fdatasync {sync_ms:.1f} ms")
    if pressure > CONTENDED_IO_PRESSURE:
        reasons.append(f"I/O pressure {pressure:.1f} %")
    if load > CONTENDED_LOAD_SHARE * (os.cpu_count() or 1):
        reasons.append(f"load average {load:.1f}")
    return {"contended": bool(reasons), "reasons": reasons, "fdatasyncMs": sync_ms}


def generator_state(result, threads):
    lag = (result["load"].get("generator") or {}).get("schedulerLagMs", {})
    cpu = (result.get("loadGenerator") or {}).get("cpuCores")
    saturated = bool((lag.get("p99") or 0) > GENERATOR_LAG_P99_MS or
                     (cpu is not None and cpu >= GENERATOR_CPU_SHARE * threads))
    return {"saturated": saturated, "schedulerLagMs": lag, "cpuCores": cpu, "threads": threads,
            "thresholds": {"lagP99Ms": GENERATOR_LAG_P99_MS, "cpuShareOfThreads": GENERATOR_CPU_SHARE}}


def verify_progression(host, report):
    """Compares each logged-out bot's last shown progression with its committed profile."""
    if not host.durable:
        return {"skipped": "the memory host keeps development characters in files; only the durable path is verified"}
    rows = [row for row in report["progression"] if row["loggedOut"] and row["experience"] is not None]

    def profile(row):
        result = host.step("profile", MMORPG_PROFILE_CHARACTER=row["character"])
        if result.returncode != 0:
            return row, None, result.stderr.strip()[-300:]
        return row, json.loads(result.stdout.strip().splitlines()[-1]), None

    checked, lost, duplicated, missing, errors, gained = 0, [], [], [], [], 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        for row, committed, error in pool.map(profile, rows):
            if error:
                errors.append({"character": row["character"], "error": error})
                continue
            if committed is None:
                missing.append(row["character"])
                continue
            checked += 1
            shown = (row["level"], row["experience"], row["copper"])
            stored = (committed["level"], committed["experience"], committed["copper"])
            if stored < shown:
                lost.append({"character": row["character"], "shown": shown, "committed": stored})
            elif stored > shown:
                duplicated.append({"character": row["character"], "shown": shown, "committed": stored})
            if shown != (1, 0, 0):
                gained += 1
    return {"checked": checked, "withProgress": gained, "lost": lost, "duplicated": duplicated,
            "missing": missing, "errors": errors[:10], "errorCount": len(errors),
            "notLoggedOut": len(report["progression"]) - len(rows)}


# --- one run -------------------------------------------------------------------------------

def parse_run(text):
    head, _, options = text.partition("@")
    mix, _, players = head.partition(":")
    spec = {"mix": mix, "players": int(players), "zones": 1, "delay": 0, "loss": 0.0, "churn": 0.0}
    for item in filter(None, options.split(",")):
        key, value = item.split("=", 1)
        set_key(spec, key, value)
    if mix not in ("crowd", "dispersed", "seam"):
        raise SystemExit(f"unknown mix {mix}")
    if mix == "seam" and (spec.get("hosts", 1) != 1 or spec.get("dbdelay")):
        raise SystemExit("seam runs use the two Seam Test hosts: no hosts= or dbdelay=")
    spec["text"] = spec_text(spec)
    return spec


def set_key(spec, key, value):
    if key == "players":
        spec[key] = int(value)
    elif key in FLOAT_KEYS:
        spec[key] = float(value)
    elif key in INT_KEYS:
        spec[key] = int(value)
    elif key == "crashloss" and value in CRASH_LOSS:
        spec[key] = value
    else:
        raise SystemExit(f"unknown run key {key}")


def spec_text(spec):
    """The canonical MIX:PLAYERS@key=value,... of a spec (sorted keys, defaults left out)."""
    options = [f"{key}={value:g}" if isinstance(value, float) else f"{key}={value}"
               for key, value in sorted(spec.items())
               if key not in ("mix", "players", "text") and value != SPEC_DEFAULTS.get(key, None)
               and not (key in ("delay", "loss", "churn") and not value)]
    return f"{spec['mix']}:{spec['players']}" + (f"@{','.join(options)}" if options else "")


def parameters(spec, arguments):
    """Every parameter the run's workload depends on, defaults resolved (versioned)."""
    resolved = dict(SPEC_DEFAULTS, **{key: value for key, value in spec.items() if key != "text"})
    resolved.setdefault("join", arguments.join_rate)
    resolved.setdefault("seconds", arguments.seconds)
    resolved.setdefault("warmup", arguments.warmup)
    resolved.setdefault("window", 1000)
    resolved.setdefault("contention", 0)
    resolved["storage"] = arguments.storage
    resolved["host"] = arguments.host
    resolved["loadThreads"] = arguments.load_threads
    resolved["diagnostics"] = arguments.diagnostics
    return {"scenarioVersion": SCENARIO_VERSION, **dict(sorted(resolved.items()))}


def reproduction(spec, arguments, recovery):
    command = ["scripts/load-capacity.py", "--memory-max", arguments.memory_max or "8G", "--out", "OUT",
               "--seconds", f"{spec.get('seconds', arguments.seconds):g}",
               "--warmup", f"{spec.get('warmup', arguments.warmup):g}",
               "--join-rate", f"{arguments.join_rate:g}", "--storage", arguments.storage, "--host", arguments.host]
    if arguments.diagnostics:
        command.append("--diagnostics")
    command += ["--recovery", spec_text(spec).split(":", 1)[1]] if recovery else ["--runs", spec_text(spec)]
    return " ".join(command)


class Runner:
    def __init__(self, arguments, binaries, storage, directory, certificate, key):
        self.arguments = arguments
        self.binaries = binaries
        self.storage = storage
        self.directory = directory
        self.certificate = certificate
        self.key = key
        self.next_zone = 100
        self.seam_hosts = None
        self.proxies = {}

    def zones(self, count):
        zones = list(range(self.next_zone, self.next_zone + count))
        self.next_zone += count
        return zones

    def hosts_for(self, spec, label):
        # `window=MS` sets the host's commit window (#1449); `window=0` commits every tick
        # before the next, as hosts did before pipelined commits.
        extra = dict(self.arguments.host_env)
        if "window" in spec:
            extra["MMORPG_MAX_UNCOMMITTED_MS"] = str(spec["window"])
        if "crashloss" in spec:
            extra["MMORPG_CRASH_LOSS"] = spec["crashloss"]
        # The hosts' default policy, `selective`, and `wal` keep a log on the host's own disk.
        extra["MMORPG_WAL_DIR"] = str(self.directory / "wal")
        if self.arguments.diagnostics:
            # Opt-in playtest diagnostics (#1496, docs/DIAGNOSTICS.md): incident bundles per run.
            extra["MMORPG_DIAGNOSTICS_SCENARIO"] = spec["text"]
        if spec.get("dbdelay"):
            # Every database connection of the hosts goes through a delaying forwarder: a
            # primary and standby `dbdelay` ms away, one way.
            self.proxies = {where: DelayProxy(self.storage.ports[where], spec["dbdelay"]).start_serving()
                            for where in ("primary", "standby")}
            extra = dict(self.storage.delayed_environment(self.proxies), **extra)
        if spec["mix"] != "seam":
            count = spec.get("hosts", 1)
            hosts = [Host(self.binaries, self.storage, self.directory,
                          f"{label}-host" if count == 1 else f"{label}-host{number}",
                          self.zones(spec["zones"]), self.certificate, self.key, "bootstrap", extra)
                     for number in range(count)]
            return hosts, [(zone, host) for host in hosts for zone in host.zones]
        if self.seam_hosts is None:
            links = {901: free_port(), 902: free_port()}
            west = Host(self.binaries, self.storage, self.directory, "seam-west", [901],
                        self.certificate, self.key, "bootstrap", extra)
            east = Host(self.binaries, self.storage, self.directory, "seam-east", [902],
                        self.certificate, self.key, "bootstrap", extra)
            for host, peer, zone, other in ((west, east, 901, 902), (east, west, 902, 901)):
                host.environment.update(
                    MMORPG_TRANSFER_LINK=f"127.0.0.1:{links[zone]}",
                    MMORPG_ZONE_ROUTES=f"{other}=127.0.0.1:{links[other]}@{peer.url(other)}")
            self.seam_hosts = [west, east]
        else:
            for host in self.seam_hosts:
                host.mode = "recover"
        return self.seam_hosts, [(901, self.seam_hosts[0]), (902, self.seam_hosts[1])]

    def execute(self, spec, index, recovery=False):
        seconds = spec.get("seconds", self.arguments.seconds)
        warmup = spec.get("warmup", self.arguments.warmup)
        label = f"r{index:02d}-{spec['mix']}-{spec['players']}"
        hosts, targets = self.hosts_for(spec, label)
        print(f"[{time.strftime('%H:%M:%S')}] {label}: {spec} load={load_average()} "
              f"available={available_memory_mib()} MiB", flush=True)
        result = {"label": label, "spec": spec, "seconds": seconds, "warmup": warmup,
                  "parameters": parameters(spec, self.arguments),
                  "reproduce": reproduction(spec, self.arguments, recovery),
                  "loadAverageBefore": load_average(), "ioPressureBefore": io_pressure(), "availableMiBBefore": available_memory_mib(),
                  "topology": {"hosts": [{"name": host.name, "zones": host.zones} for host in hosts],
                               "storage": ("PostgreSQL 17 primary + streaming standby + RustFS (deploy/greyhaven/compose.yaml), "
                                           f"{self.storage.kind} volumes") if self.storage.durable else
                                          "none: development character host (files)",
                               "transport": "WebTransport over loopback through the load relay"}}
        try:
            return self.measure(spec, index, recovery, label, hosts, targets, result, seconds, warmup)
        except BaseException:
            for host in hosts:
                host.stop()
            raise

    def measure(self, spec, index, recovery, label, hosts, targets, result, seconds, warmup):
        writer = self.contend(label) if spec.get("contention") else None
        try:
            return self.measured(spec, index, recovery, label, hosts, targets, result, seconds, warmup)
        finally:
            for proxy in self.proxies.values():
                proxy.stop()
            self.proxies = {}
            if writer is not None:
                os.killpg(writer.pid, signal.SIGKILL)
                writer.wait()
                for leftover in self.directory.glob(f"{label}.contention*"):
                    leftover.unlink()

    def contend(self, label):
        """`contention=1`: a direct-I/O writer on the filesystem holding the database volumes
        for the whole run (#1449), so every replicated commit's fsync waits behind it."""
        target = self.directory / f"{label}.contention"
        return subprocess.Popen(
            ["sh", "-c", f"while :; do dd if=/dev/zero of='{target}' bs=1M count=2048 oflag=direct "
                         f"conv=fsync status=none; rm -f '{target}'; done"],
            start_new_session=True)

    def measured(self, spec, index, recovery, label, hosts, targets, result, seconds, warmup):
        if self.storage.durable:
            # The machine is shared: what one sync costs right now bounds every commit.
            result["fsyncBefore"] = self.storage.fsync_probe()
        result["startupS"] = {host.name: round(host.start(), 3) for host in hosts
                              if host.process is None or host.process.poll() is not None}
        sampler = Sampler(hosts, self.storage)
        sampler.start()
        out = self.directory / f"{label}.load.json"
        join_rate = spec.get("join", self.arguments.join_rate)
        command = [str(self.binaries / "mmorpg-scenario"), "load", "--cert", str(self.certificate),
                   "--players", str(spec["players"]), "--mix", spec["mix"], "--seconds", str(seconds),
                   "--warmup", str(warmup), "--join-rate", str(join_rate),
                   "--command-hz", str(spec.get("hz", 10)), "--delay-ms", str(spec["delay"]),
                   "--loss", str(spec["loss"]), "--churn-per-minute", str(spec["churn"]),
                   "--sites", str(spec.get("sites", SPEC_DEFAULTS["sites"])),
                   "--seed", str(spec.get("seed", SPEC_DEFAULTS["seed"])),
                   "--prefix", f"{label}-{os.getpid()}", "--threads", str(self.arguments.load_threads),
                   "--out", str(out)]
        for zone, host in targets:
            command += ["--zone", f"{zone}={host.url(zone)}"]
        started = time.monotonic()
        window = (started + spec["players"] / join_rate + warmup,
                  started + spec["players"] / join_rate + warmup + seconds)
        # The same window on the wall clock, for the diagnostics' per-second windows.
        offset = time.time() - time.monotonic()
        window_unix = (window[0] + offset, window[1] + offset)
        database_before = None
        load_log = (self.directory / f"{label}.load.log").open("w")
        process = subprocess.Popen(command, stdout=load_log, stderr=load_log)
        sampler.load_pid = process.pid
        killed_at = None
        marks = {host.name: [] for host in hosts}
        next_mark = window[0] + MARK_PERIOD_S
        window_marked = False
        progress = {}  # host -> (committed ticks, when they last advanced)
        while process.poll() is None:
            now = time.monotonic()
            if database_before is None and now >= window[0] and self.storage.durable:
                database_before = (now, self.storage.database_stats())
                proxy_before = {where: dict(proxy.chunks) for where, proxy in self.proxies.items()}
            if recovery and killed_at is None and now >= window[0] + seconds / 2 and (
                    KILL_AFTER_SNAPSHOT_TICKS <= self.since_snapshot(sampler, now) < SNAPSHOT_TICKS
                    or now >= window[1] - 15):
                # From the window's middle, KILL_AFTER_SNAPSHOT_TICKS after the zone's last
                # snapshot: every policy is compared near the worst case of snapshot loss.
                killed_at = now
                result["recovery"] = self.recover(hosts[0], spec, window)
            if self.arguments.diagnostics and (now >= next_mark and now < window[1] - 10
                                               or now >= window[1] and not window_marked):
                # A manual capture at the window's end (diagnostics keep the last 128 s; long
                # windows are also marked as they go) holds the window's per-second counters.
                window_marked = now >= window[1]
                next_mark = now + MARK_PERIOD_S
                for host in hosts:
                    marks[host.name].append(host.mark("capacity-window"))
            overload = self.overloaded(hosts, sampler, progress, now, window, killed_at)
            if overload:
                # Stop and diagnose rather than push the machine further: the run's partial
                # samples and any diagnostics bundles stay in the output directory.
                if self.arguments.diagnostics:
                    for host in hosts:
                        marks[host.name].append(host.mark("capacity-overload"))
                    time.sleep(8)
                process.kill()
                sampler.done.set()
                raise RuntimeError(f"{label}: overload, stopped: {overload}")
            time.sleep(0.2)
        database_after = (time.monotonic(), self.storage.database_stats()) if self.storage.durable else None
        proxy_after = {where: dict(proxy.chunks) for where, proxy in self.proxies.items()}
        if self.arguments.diagnostics and not window_marked:
            for host in hosts:
                marks[host.name].append(host.mark("capacity-window"))
        sampler.done.set()
        sampler.join()
        load_log.close()
        if process.returncode != 0 or not out.exists():
            raise RuntimeError(f"{label}: load generator failed; see {self.directory / (label + '.load.log')}")
        report = json.loads(out.read_text())
        result["load"] = {key: value for key, value in report.items() if key not in ("progression", "timeline")}
        result["timeline"] = report["timeline"]
        result["hosts"] = {host.name: summarize_host(host.name, sampler.samples, window, spec["players"] // len(hosts))
                           for host in hosts}
        result["loadGenerator"] = summarize_load_process(sampler.samples, window)
        result["database"] = summarize_containers(sampler.containers, window)
        if database_before:
            span = database_after[0] - database_before[0]
            result["database"]["commitsPerSecond"] = round(
                (database_after[1]["commits"] - database_before[1]["commits"]) / span, 1)
            result["database"]["walKiBPerSecond"] = round(
                (database_after[1]["walBytes"] - database_before[1]["walBytes"]) / 1024 / span, 1)
            result["database"]["replayLagMsAtEnd"] = database_after[1]["replayLagMs"]
            if self.proxies:
                chunks = {where: {direction: (proxy_after[where][direction] - proxy_before[where][direction]) / span
                                  for direction in ("up", "down")} for where, proxy in self.proxies.items()}
                commits = result["database"]["commitsPerSecond"] or None
                result["database"]["proxy"] = {
                    "oneWayDelayMs": spec["dbdelay"],
                    "upChunksPerSecond": {where: round(rate["up"], 1) for where, rate in chunks.items()},
                    "primaryUpChunksPerCommit": round(chunks["primary"]["up"] / commits, 1) if commits else None}
        result["progression"] = {}
        by_zone = {zone: host for zone, host in targets}
        for host in hosts:
            rows = [row for row in report["progression"] if by_zone.get(row["zone"]) is host]
            result["progression"][host.name] = verify_progression(host, dict(report, progression=rows))
        result["stopS"] = {}
        if spec["mix"] != "seam" or self.arguments.last_seam == index:
            for host in hosts:
                result["stopS"][host.name] = round(host.stop() or 0, 3)
        result["loadAverageAfter"] = load_average()
        result["ioPressureAfter"] = io_pressure()
        result["loadAverageWindow"] = window_load_average(sampler.containers, window)
        if self.arguments.diagnostics:
            result["diagnostics"] = {}
            for host in hosts:
                directory = self.directory / f"{host.name}-diagnostics"
                result["diagnostics"][host.name] = {
                    "window": diagnostics_window(directory, [name for name in marks[host.name] if name],
                                                 window_unix),
                    "automatic": automatic_incidents(directory),
                    "bundles": str(directory)}
        result["quality"] = quality(result)
        result["generator"] = generator_state(result, self.arguments.load_threads)
        result["contention"] = contention(result)
        (self.directory / f"{label}.result.json").write_text(json.dumps(result, indent=2))
        print(f"    joined={report['joined']}/{spec['players']} ack p95={report['commandAckMs'].get('p95')} ms "
              f"snapshots={report['snapshots']['perPlayerHz']} Hz errors={sum(report['errors'].values())} "
              f"hosts={json.dumps({name: {z: v['committedTickHz'] for z, v in h['zones'].items()} for name, h in result['hosts'].items()})} "
              f"served={result['quality']['served']} {result['quality']['reasons']} "
              f"generator-saturated={result['generator']['saturated']}",
              flush=True)
        return result

    @staticmethod
    def since_snapshot(sampler, now):
        """Ticks the first host's first zone has simulated since its last snapshot: the last
        sample's count, advanced at 60 Hz by the sample's age (the sampler can fall a second
        behind, longer than the kill's window before the next snapshot)."""
        sample = sampler.samples[-1] if sampler.samples else {"t": now, "hosts": {}}
        status = next(iter(sample["hosts"].values()), {}).get("status") or {}
        zone = next(iter(status.get("zones", [])), None)
        if not zone:
            return 0
        return zone["tick"] - zone["storage"]["checkpoint"]["tick"] + (now - sample["t"]) * TICK_HZ

    def overloaded(self, hosts, sampler, progress, now, window, killed_at):
        """Why the run must stop now, or None: the machine or the run's memory scope running
        out, or a durable zone that committed nothing for `--stall-seconds` (#1359)."""
        if available_memory_mib() < self.arguments.min_available_mib:
            # The machine is shared: never let a run push other work into the OOM killer.
            return f"available memory fell below {self.arguments.min_available_mib} MiB"
        scope = scope_memory()
        if scope and scope[0] > 0.9 * scope[1]:
            return f"the run's scope holds {scope[0] >> 20} of its {scope[1] >> 20} MiB"
        if now < window[0] or not sampler.samples or (killed_at is not None and now - killed_at < 60):
            return None
        latest = sampler.samples[-1]["hosts"]
        for host in hosts:
            status = (latest.get(host.name) or {}).get("status")
            if not status or not status.get("zones"):
                continue
            committed = sum(zone["storage"]["journal"]["committedTick"] for zone in status["zones"])
            before = progress.get(host.name)
            if before is None or committed > before[0]:
                progress[host.name] = (committed, now)
            elif now - before[1] > self.arguments.stall_seconds:
                return f"{host.name} committed no tick for {now - before[1]:.0f} s"
        return None

    def recover(self, host, spec, window):
        """Kills the host abruptly mid-window, retires its grants and recovers it."""
        status = host.status() or {}
        epochs = {zone["zone"]: zone["epoch"] for zone in status.get("zones", [])}
        committed = {zone["zone"]: zone["storage"]["journal"]["committedTick"] for zone in status.get("zones", [])}
        simulated = {zone["zone"]: zone["tick"] for zone in status.get("zones", [])}
        killed = time.monotonic()
        host.stop(graceful=False)
        # The durable truth after the kill: the last tick each zone's journal committed
        # (#1449). The sampled status above may trail it by the commits that landed since.
        durable = {zone: int(self.storage.psql(
            f"SELECT last_tick FROM mmorpg_persistence.streams WHERE zone_id={int(zone)}") or 0)
            for zone in host.zones}
        retired = time.monotonic()
        for zone in host.zones:
            answer = host.step("retire", MMORPG_ZONE_IDS=str(zone), MMORPG_CONFIRM_SOURCE_STOPPED="1",
                               MMORPG_EXPECTED_ZONE_EPOCH=str(epochs.get(zone, 1)))
            if answer.returncode != 0:
                raise RuntimeError(f"retire failed: {answer.stderr[-500:]}")
        retire_s = time.monotonic() - retired
        ready_s = host.start("recover")
        after = host.status() or {}
        recovered = {zone["zone"]: zone["storage"]["recoveredTick"] for zone in after.get("zones", [])}
        # The loss window: the tick the zone had simulated when it died (read just before
        # the kill) back to the tick recovery resumed it at (#1548).
        lost = {zone: simulated[zone] - tick for zone, tick in recovered.items() if zone in simulated}
        return {"killTick": simulated, "lossTicks": lost,
                "lossSeconds": {zone: round(ticks / TICK_HZ, 2) for zone, ticks in lost.items()},
                "killedAtWindowS": round(killed - window[0], 1), "retireS": round(retire_s, 3),
                "recoverToReadyS": round(ready_s, 3), "outageS": round(time.monotonic() - killed, 3),
                "lastSampledCommittedTick": committed, "lastCommittedTick": durable, "recoveredTick": recovered,
                "epochsBefore": epochs}


def build(arguments):
    if arguments.binaries:
        # A saved build (paired before/after runs): its own fingerprints say which it was.
        return arguments.binaries.resolve()
    environment = dict(os.environ)
    if not arguments.no_build:
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "mmorpg-game-server", "--features",
                        "postgres", "--bin", "mmorpg-zone-host", "-p", "mmorpg-scenarios", "--bin",
                        "mmorpg-scenario"],
                       cwd=ROOT, check=True, env=environment, timeout=3600)
    metadata = json.loads(run(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"], cwd=ROOT))
    return Path(metadata["target_directory"]) / "release"


def sweep_plan(base, text):
    """`--sweep KEY=V1,V2,...` over `--base`: one spec per value, the rest of the base fixed."""
    key, _, values = text.partition("=")
    specs = []
    for value in filter(None, values.split(",")):
        spec = {name: item for name, item in parse_run(base).items() if name != "text"}
        set_key(spec, key, value)
        spec["text"] = spec_text(spec)
        specs.append(spec)
    if not specs:
        raise SystemExit(f"--sweep {text}: no values")
    return {"key": key, "base": base, "specs": specs}


def explore(sweep, attempt, refine):
    """Runs a sweep in its order of increasing stress and stops at the first run that misses
    service quality; then bisects up to `refine` times between the last served and the first
    unserved value. The record names the cliff's bracket and every value tried."""
    key = sweep["key"]
    group = f"sweep {key} from {sweep['base']}"
    tried, served, unserved = [], None, None
    for spec in sweep["specs"]:
        ok = attempt(spec, group, retry=True)
        tried.append({"value": spec.get(key), "served": ok})
        if ok:
            served = spec
            continue
        unserved = spec
        break
    for _ in range(refine if served and unserved else 0):
        low, high = served.get(key), unserved.get(key)
        middle = (low + high) / 2 if isinstance(low, float) or isinstance(high, float) else (low + high) // 2
        if middle in (low, high):
            break
        spec = dict(served, **{key: middle})
        spec["text"] = spec_text(spec)
        ok = attempt(spec, group, retry=True)
        tried.append({"value": middle, "served": ok, "refined": True})
        if ok:
            served = spec
        else:
            unserved = spec
    return {"key": key, "base": sweep["base"], "tried": tried,
            "lastServed": served.get(key) if served else None,
            "firstUnserved": unserved.get(key) if unserved else None,
            "skipped": [spec.get(key) for spec in sweep["specs"][len([t for t in tried if not t.get("refined")]):]]}


def main():
    # A terminated harness still stops its hosts and removes its database containers.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0],
                                     formatter_class=argparse.RawDescriptionHelpFormatter, epilog=__doc__)
    parser.add_argument("--out", type=Path, help="directory for raw results (kept)")
    parser.add_argument("--summarize", nargs="+", metavar="SUMMARY_JSON",
                        help="print the report's markdown results table from earlier runs and exit")
    parser.add_argument("--runs", action="append", default=[], help="MIX:PLAYERS[@key=value,...]")
    parser.add_argument("--recovery", action="append", default=[], metavar="PLAYERS[@key=value,...]",
                        help="a crowd run that kills the host mid-window and recovers it (repeatable)")
    parser.add_argument("--seconds", type=float, default=120.0, help="measured seconds per run")
    parser.add_argument("--warmup", type=float, default=15.0)
    parser.add_argument("--join-rate", type=float, default=4.0,
                        help="bot joins (and, at the end, logouts) per second")
    parser.add_argument("--load-threads", type=int, default=4, help="load generator worker threads")
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--min-available-mib", type=int, default=4096,
                        help="abort a run when the machine's available memory falls below this")
    parser.add_argument("--storage", choices=("disk", "tmpfs"), default="disk",
                        help="tmpfs: RAM-backed database volumes, a diagnostic that separates sync latency")
    parser.add_argument("--host", choices=("durable", "memory"), default="durable",
                        help="memory: the development character host without PostgreSQL (a baseline)")
    parser.add_argument("--memory-max", metavar="SIZE",
                        help="re-run inside `systemd-run --user --scope -p MemoryMax=SIZE -p MemorySwapMax=0` "
                             "(e.g. 8G): hosts and bots share that cap")
    parser.add_argument("--max-players", type=int,
                        help="refuse any run above this many players (required without a memory cap)")
    parser.add_argument("--diagnostics", action="store_true",
                        help="run the hosts with playtest diagnostics (#1496): incident bundles in "
                             "OUT/<host>-diagnostics on a sustained anomaly or an operator mark")
    parser.add_argument("--host-env", action="append", default=[], metavar="KEY=VALUE",
                        type=lambda text: tuple(text.split("=", 1)),
                        help="extra environment for the zone hosts only, such as a heap profiler's "
                             "LD_PRELOAD and MALLOC_CONF (#1476)")
    parser.add_argument("--binaries", type=Path, metavar="DIR",
                        help="run mmorpg-zone-host and mmorpg-scenario from DIR instead of building")
    parser.add_argument("--base", metavar="SPEC", help="the run every --sweep varies one key of")
    parser.add_argument("--sweep", action="append", default=[], metavar="KEY=V1,V2,...",
                        help="one dimension's values in increasing stress; stops at the first unserved run")
    parser.add_argument("--refine", type=int, default=0,
                        help="bisections between a sweep's last served and first unserved value")
    parser.add_argument("--repeat", type=int, default=1, help="matched repetitions of every run")
    parser.add_argument("--stall-seconds", type=float, default=30.0,
                        help="stop a run whose durable zone commits nothing this long (overload)")
    arguments = parser.parse_args()
    if arguments.summarize:
        summarize(arguments.summarize)
        return
    if arguments.out is None:
        parser.error("--out is required")
    if arguments.sweep and not arguments.base:
        parser.error("--sweep needs --base MIX:PLAYERS[@...]")
    defaults = [] if arguments.sweep or arguments.recovery else ["crowd:16", "crowd:64"]
    runs = [parse_run(text) for text in (arguments.runs or defaults)]
    sweeps = [sweep_plan(arguments.base, text) for text in arguments.sweep]
    cap = memory_cap()
    if arguments.memory_max and cap is None and not os.environ.get("MMORPG_LOAD_SCOPED"):
        # Hosts grow by GiB under load (docs/reviews/capacity/README.md): run the whole
        # process tree under a hard cap so an overload run can never take the machine down.
        command = ["systemd-run", "--user", "--scope", "--quiet", f"--property=MemoryMax={arguments.memory_max}",
                   "--property=MemorySwapMax=0", sys.executable, *sys.argv]
        os.execvpe(command[0], command, dict(os.environ, MMORPG_LOAD_SCOPED="1"))
    if cap is None and arguments.max_players is None:
        raise SystemExit("refusing to start without a memory cap: pass --memory-max SIZE (or run inside a "
                         "memory-capped scope), or bound the runs with --max-players N")
    every = runs + [spec for sweep in sweeps for spec in sweep["specs"]]
    recoveries = [parse_run(f"crowd:{text}") for text in arguments.recovery]
    largest = max(spec["players"] for spec in every + recoveries)
    if arguments.max_players is not None and largest > arguments.max_players:
        raise SystemExit(f"a run asks for {largest} players, above --max-players {arguments.max_players}")
    if any(spec["mix"] == "seam" for sweep in sweeps for spec in sweep["specs"]):
        raise SystemExit("seam runs cannot be swept: their two hosts persist between runs")
    # Plain runs execute first, each --repeat times: the seam hosts stop after the last one.
    seam = [index for index, spec in enumerate(runs) if spec["mix"] == "seam"]
    arguments.last_seam = seam[-1] * arguments.repeat + arguments.repeat - 1 if seam else None
    arguments.out.mkdir(parents=True, exist_ok=True)
    binaries = build(arguments)
    summary = {"schema": SCHEMA, "scenarioVersion": SCENARIO_VERSION,
               "startedAt": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
               "hardware": hardware(), "identity": identity(binaries),
               "command": sys.argv, "memoryCapBytes": cap, "maxPlayers": arguments.max_players,
               "quality": QUALITY, "runs": [], "sweeps": []}
    summary["fingerprints"] = fingerprints(summary["hardware"], summary["identity"])
    print(json.dumps({"hardware": summary["hardware"], "identity": summary["identity"],
                      "fingerprints": summary["fingerprints"]}, indent=2), flush=True)
    with tempfile.TemporaryDirectory(prefix="mmorpg-load-") as temporary:
        directory = Path(temporary)
        certificate, key = directory / "cert.pem", directory / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-keyout", str(key), "-out", str(certificate), "-sha256", "-days", "10", "-nodes",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                       check=True, capture_output=True, timeout=15)
        key.chmod(0o600)
        durable = arguments.host == "durable"
        storage = Storage(directory, arguments.storage) if durable else NoStorage(directory)
        if not durable and (any(spec["mix"] == "seam" for spec in runs) or arguments.recovery):
            raise SystemExit("seam and recovery runs need the durable host")
        summary["storage"] = {"host": arguments.host, "volumes": storage.kind}
        runner = None
        try:
            storage.up()
            if durable:
                summary["storage"]["fsyncBefore"] = storage.fsync_probe()
                print(json.dumps(summary["storage"]), flush=True)
                prepare(storage, binaries)
            runner = Runner(arguments, binaries, storage, arguments.out, certificate, key)
            counter = iter(range(1 << 30))

            def attempt(spec, group, recovery=False, retry=False):
                results = []
                for repeat in range(arguments.repeat):
                    index = next(counter)
                    try:
                        result = runner.execute(spec, index, recovery=recovery)
                    except (RuntimeError, TimeoutError, subprocess.SubprocessError) as error:
                        print(f"    run failed: {error}", flush=True)
                        result = {"label": f"r{index:02d}-{spec['mix']}-{spec['players']}", "spec": spec,
                                  "failed": str(error), "parameters": parameters(spec, arguments),
                                  "reproduce": reproduction(spec, arguments, recovery),
                                  "quality": {"served": False, "reasons": [str(error)[:200]]}}
                    result.update(group=group, repeat=repeat, fingerprints=summary["fingerprints"])
                    summary["runs"].append(result)
                    (arguments.out / "summary.json").write_text(json.dumps(summary, indent=2))
                    results.append(result)
                served = all(result["quality"]["served"] for result in results)
                disturbed = any(result.get("contention", {}).get("contended") or
                                result.get("generator", {}).get("saturated") for result in results)
                if not served and disturbed and retry:
                    # Outside work or the generator, not the host, may have missed quality:
                    # one more matched attempt before a sweep calls it a cliff.
                    print("    unserved under contention or a saturated generator: retrying once", flush=True)
                    return attempt(spec, group, recovery, retry=False)
                return served

            for spec in runs:
                attempt(spec, "runs")
            for spec in recoveries:
                attempt(spec, "recovery", recovery=True)
            for sweep in sweeps:
                summary["sweeps"].append(explore(sweep, attempt, arguments.refine))
                (arguments.out / "summary.json").write_text(json.dumps(summary, indent=2))
            if durable:
                summary["storage"]["fsyncAfter"] = storage.fsync_probe()
        finally:
            if runner and runner.seam_hosts:
                for host in runner.seam_hosts:
                    host.stop()
            storage.down()
    summary["finishedAt"] = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    (arguments.out / "summary.json").write_text(json.dumps(summary, indent=2))
    print(f"wrote {arguments.out / 'summary.json'}")


def curves(paths):
    """Capacity curves from v2 `summary.json` files: one markdown row per run, by group."""
    def number(value, digits=1):
        return "–" if value is None else f"{value:.{digits}f}"

    print("| Run | Joined | Committed Hz | Ack p50 / p95 / p99 ms | Join p95 s | Host CPU cores "
          "| CPU ms/s per player | Host RSS MiB | MiB per player | Down kbit/s per player | Commit p95 ms "
          "| DB commits/s | WAL KiB/s | Generator lag p99 ms | Served | Load avg |")
    print("| --- |" + " --- |" * 15)
    for path in paths:
        summary = json.loads(Path(path).read_text())
        for run in summary["runs"]:
            spec = run["spec"]
            name = spec.get("text") or spec_text(spec)
            if run.get("recovery") or run.get("group") == "recovery":
                name += " (killed and recovered)"
            if "failed" in run:
                print(f"| {name} | failed: {run['failed'][:90]} |" + " |" * 14)
                continue
            load = run["load"]
            ack = load["commandAckMs"]
            hosts = list(run["hosts"].values())
            players = max(load["joined"], 1)
            cpu = sum(host.get("cpuCores", 0) for host in hosts)
            rss = sum(host.get("rssMiB", {}).get("max", 0) for host in hosts)
            zones = [zone for host in hosts for zone in host.get("zones", {}).values()]
            hz = min((zone["committedTickHz"] for zone in zones if zone.get("committedTickHz")), default=None)
            commit = max((zone["commitMsSampled"].get("p95") or 0 for zone in zones), default=None)
            database = run.get("database", {})
            generator = run.get("generator", {})
            lag = (generator.get("schedulerLagMs") or {}).get("p99")
            saturated = " (saturated)" if generator.get("saturated") else ""
            quality_state = run.get("quality", {})
            served = "yes" if quality_state.get("served") else "no: " + "; ".join(quality_state.get("reasons", []))
            disturbed = (run.get("contention") or contention(run)).get("reasons")
            if disturbed:
                served += f" (contended: {', '.join(disturbed)})"
            load_average_window = (run.get("loadAverageWindow") or {}).get("mean") or run["loadAverageBefore"][0]
            join = (load.get("joinMs") or {}).get("p95")
            print(f"| {name} | {load['joined']}/{spec['players']} | {number(hz)} "
                  f"| {number(ack.get('p50'), 0)} / {number(ack.get('p95'), 0)} / {number(ack.get('p99'), 0)} "
                  f"| {number(join / 1000 if join else None)} | {number(cpu, 2)} | {number(cpu * 1000 / players)} "
                  f"| {number(rss, 0)} | {number(rss / players, 1)} | {number(load['udp']['perPlayerDownKbps'], 0)} "
                  f"| {number(commit, 0)} | {number(database.get('commitsPerSecond'), 0)} "
                  f"| {number(database.get('walKiBPerSecond'), 0)} | {number(lag)}{saturated} | {served} "
                  f"| {number(load_average_window)} |")


def summarize(paths):
    """Markdown rows of the report's results table from `summary.json` files."""
    def number(value, digits=1):
        return "–" if value is None else f"{value:.{digits}f}"

    if all(json.loads(Path(path).read_text()).get("schema") == SCHEMA for path in paths):
        curves(paths)
        return

    print("| Run | Host | Joined | Served tick Hz | Projections /player/s | Command→ack p50 / p95 / p99 ms "
          "| Host CPU cores | Host RSS max MiB | Down kbit/s /player | Commit ms p50 / p95 | fdatasync ms | Errors | Load avg |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for path in paths:
        summary = json.loads(Path(path).read_text())
        kind = summary.get("storage", {}).get("host", "durable")
        volumes = summary.get("storage", {}).get("volumes", "disk")
        for run in summary["runs"]:
            if "failed" in run:
                print(f"| {run['label']} | {kind} | failed: {run['failed'][:80]} |" + " |" * 10)
                continue
            load, spec = run["load"], run["spec"]
            ack = load["commandAckMs"]
            hosts = list(run["hosts"].values())
            cpu = sum(host.get("cpuCores", 0) for host in hosts)
            probe = (run.get("fsyncBefore") or {}).get("oneWrite8kB", {})  # per run only
            sync = number(probe["fdatasync"]["usecsPerOp"] / 1000) if "fdatasync" in probe and kind != "memory" else "–"
            rss = max((host.get("rssMiB", {}).get("max", 0) for host in hosts), default=0)
            zones = [zone for host in hosts for zone in host.get("zones", {}).values()]
            commits = [zone["commitMsSampled"] for zone in zones if zone["commitMsSampled"].get("count")]
            commit = " / ".join(f"{number(c['p50'], 0)} / {number(c['p95'], 0)}" for c in commits) or "–"
            extras = [f"{key}={spec[key]}" for key in ("zones", "delay", "loss", "churn", "hz")
                      if spec.get(key) and not (key == "zones" and spec[key] == 1)]
            if "recovery" in run:
                extras.append("host killed and recovered mid-window")
            extras.append(f"{run['seconds']:.0f} s")
            name = f"{spec['mix']} {spec['players']} ({', '.join(extras)})"
            if "recovery" in run and cpu < 0:
                cpu = None  # recorded before restarts were accounted for
            host = kind if kind == "memory" else f"durable ({volumes})"
            print(f"| {name} | {host} | {load['joined']}/{spec['players']} | {number(load['snapshots']['servedTickHz'])} "
                  f"| {number(load['snapshots']['perPlayerHz'])} "
                  f"| {number(ack.get('p50'), 0)} / {number(ack.get('p95'), 0)} / {number(ack.get('p99'), 0)} "
                  f"| {number(cpu, 2)} | {number(rss, 0)} | {number(load['udp']['perPlayerDownKbps'], 0)} "
                  f"| {commit} | {sync} | {sum(load['errors'].values())} "
                  f"| {number(run['loadAverageBefore'][0])} |")


def prepare(storage, binaries):
    """The explicit migration step with the superuser, then the serving logins."""
    environment = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
    environment.update(MMORPG_PERSISTENCE_MODE="migrate", MMORPG_MIGRATION_DATABASE_URL=storage.url("postgres"))
    migrate = subprocess.run([str(binaries / "mmorpg-zone-host")], capture_output=True, text=True,
                             timeout=300, env=environment)
    if migrate.returncode != 0:
        raise RuntimeError(f"migration failed: {migrate.stderr[-2000:]}")
    storage.logins()


if __name__ == "__main__":
    main()
