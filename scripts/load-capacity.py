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
one host), delay (one-way ms), loss (share per direction), churn (reconnects per bot-minute),
seconds, warmup, hz (bot command rate), join-rate (bot joins and logouts per second),
window (the host's MMORPG_MAX_UNCOMMITTED_MS; 0 = serial commits) and
contention=1 (a direct-I/O writer on the database volumes' filesystem for the
run). `--recovery N` adds a run that kills the host under
N players, retires it and measures recovery. Needs Docker with compose, a Rust toolchain and
openssl; no GPU or bundles.
"""
import argparse
import concurrent.futures
import hashlib
import json
import math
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

ROOT = Path(__file__).resolve().parent.parent
COMPOSE = ROOT / "deploy" / "greyhaven" / "compose.yaml"
TICK_HZ = 60
CLOCK = os.sysconf("SC_CLK_TCK")
PAGE = os.sysconf("SC_PAGE_SIZE")


def free_port(kind=socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET, kind) as reservation:
        reservation.bind(("127.0.0.1", 0))
        return reservation.getsockname()[1]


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
    return {"commit": commit, "dirty": dirty, "rustc": run(["rustc", "-V"]),
            "cargoLockSha256": hashlib.sha256(lock).hexdigest(), "host": host,
            "profile": "release", "features": ["mmorpg-game-server/postgres"]}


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
            MMORPG_IMAGE="unused-by-storage", MMORPG_UID=str(os.getuid()), MMORPG_GID=str(os.getgid()),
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
        self.environment.update(
            MMORPG_HOST_ID=name, MMORPG_ZONE_IDS=",".join(str(zone) for zone in zones),
            MMORPG_PORT=str(self.port), MMORPG_STATUS_PORT=str(self.status_port),
            MMORPG_BIND_IP="127.0.0.1", MMORPG_DRAIN_GRACE_MS="500",
            MMORPG_CERT_PEM=str(certificate), MMORPG_KEY_PEM=str(key),
            MMORPG_OPERATOR_DIR=str(self.operator))
        if not self.durable:
            self.environment.pop("MMORPG_OPERATOR_DIR")
            # A development character directory remembers its zones: one per host.
            characters = directory / f"{name}-characters"
            characters.mkdir(exist_ok=True)
            self.environment["MMORPG_CHARACTER_DIR"] = str(characters)
        self.environment.update(extra or {})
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
    return {"cpuSeconds": (int(fields[11]) + int(fields[12])) / CLOCK, "rssMiB": rss, "threads": threads,
            "threadCpuSeconds": by_name}


class Sampler(threading.Thread):
    """Samples hosts' operator status and /proc, the load generator and the database."""

    def __init__(self, hosts, storage, steady_start, period=0.25):
        super().__init__(daemon=True)
        self.hosts = hosts
        self.storage = storage
        self.steady_start = steady_start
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
            # The container commands can take seconds. Only the steady window uses their data.
            if now >= self.steady_start and now - last_containers > 5:
                last_containers = now
                try:
                    entry = {"t": now, "stats": self.storage.container_stats()}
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
            zones.setdefault(zone["zone"], []).append((t, zone))
    result["zones"] = {}
    for zone, series in zones.items():
        storage = [entry["storage"] for _, entry in series]
        journal = [item["journal"] for item in storage]
        commit = [item["lastCommitMs"] for item in journal]
        span = series[-1][0] - series[0][0] if len(series) > 1 else 0
        ticks = journal[-1]["committedTick"] - journal[0]["committedTick"] if len(series) > 1 else 0
        sim_ticks = series[-1][1]["tick"] - series[0][1]["tick"] if len(series) > 1 else 0
        hz = ticks / span if span else None
        result["zones"][str(zone)] = {
            "committedTickHz": round(hz, 2) if hz else None,
            "simulatedTickHz": round(sim_ticks / span, 2) if span else None,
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
            "checkpointAgeSMax": max(item["checkpoint"]["ageS"] for item in storage),
            "live": all(item["live"] for item in storage),
            "fenced": any(item["fenced"] for item in storage),
            "problems": sorted({item["problem"] for item in storage if item["problem"]}),
            "activePlayers": series[-1][1]["players"]["active"],
        }
    degraded = sorted({problem for _, status in statuses for problem in status.get("degraded", [])})
    result["degraded"] = degraded
    result["statusSamples"] = len(statuses)
    return result


def summarize_load_process(samples, window):
    procs = [(sample["t"], sample["load"]) for sample in samples
             if sample["load"] and window[0] <= sample["t"] <= window[1]]
    if len(procs) < 2:
        return None
    span = procs[-1][0] - procs[0][0]
    return {"cpuCores": round((procs[-1][1]["cpuSeconds"] - procs[0][1]["cpuSeconds"]) / span, 3),
            "rssMiBMax": round(max(proc["rssMiB"] for _, proc in procs), 1)}


def capture_join_window(samples, started, join_span, steady_start):
    """Keep the original sampling cadence and offsets before the steady window."""
    observations = []
    for sample in samples:
        if not started <= sample["t"] < steady_start:
            continue
        hosts = {}
        for name, entry in sample["hosts"].items():
            status = entry["status"]
            zones = None
            if status is not None:
                zones = []
                for zone in status["zones"]:
                    journal = zone["storage"]["journal"]
                    zones.append({"zone": zone["zone"], "tick": zone["tick"], "players": zone["players"],
                                  "committedTick": journal["committedTick"], "lagTicks": journal["lagTicks"],
                                  "lastCommitMs": journal["lastCommitMs"]})
            proc = entry["proc"]
            hosts[name] = {"rssMiB": proc["rssMiB"] if proc else None, "zones": zones}
        observations.append({"elapsedS": round(sample["t"] - started, 3), "hosts": hosts})
    return {"scheduledJoinSeconds": join_span, "samples": observations}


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

def positive_join_rate(text):
    try:
        rate = float(text)
    except ValueError:
        rate = 0.0
    if not math.isfinite(rate) or rate <= 0.0:
        raise argparse.ArgumentTypeError("join rate must be a finite positive number")
    return rate


def parse_run(text):
    head, _, options = text.partition("@")
    mix, _, players = head.partition(":")
    spec = {"mix": mix, "players": int(players), "zones": 1, "delay": 0, "loss": 0.0, "churn": 0.0}
    for item in filter(None, options.split(",")):
        key, value = item.split("=", 1)
        if key == "join-rate":
            spec[key] = positive_join_rate(value)
        else:
            spec[key] = float(value) if key in ("loss", "churn", "seconds", "warmup", "hz") else int(value)
    if mix not in ("crowd", "dispersed", "seam"):
        raise SystemExit(f"unknown mix {mix}")
    return spec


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
        if spec["mix"] != "seam":
            host = Host(self.binaries, self.storage, self.directory, f"{label}-host",
                        self.zones(spec["zones"]), self.certificate, self.key, "bootstrap", extra)
            return [host], [(zone, host) for zone in host.zones]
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
        out = self.directory / f"{label}.load.json"
        join_rate = spec.get("join-rate", self.arguments.join_rate)
        command = [str(self.binaries / "mmorpg-scenario"), "load", "--cert", str(self.certificate),
                   "--players", str(spec["players"]), "--mix", spec["mix"], "--seconds", str(seconds),
                   "--warmup", str(warmup), "--join-rate", str(join_rate),
                   "--command-hz", str(spec.get("hz", 10)), "--delay-ms", str(spec["delay"]),
                   "--loss", str(spec["loss"]), "--churn-per-minute", str(spec["churn"]),
                   "--prefix", f"{label}-{os.getpid()}", "--threads", str(self.arguments.load_threads),
                   "--out", str(out)]
        for zone, host in targets:
            command += ["--zone", f"{zone}={host.url(zone)}"]
        started = time.monotonic()
        join_span = spec["players"] / join_rate
        steady_start = started + join_span + warmup
        window = (steady_start, steady_start + seconds)
        database_before = None
        load_log = (self.directory / f"{label}.load.log").open("w")
        process = subprocess.Popen(command, stdout=load_log, stderr=load_log)
        sampler = Sampler(hosts, self.storage, steady_start)
        sampler.load_pid = process.pid
        sampler.start()
        killed_at = None
        while process.poll() is None:
            now = time.monotonic()
            if database_before is None and now >= window[0] and self.storage.durable:
                database_before = (now, self.storage.database_stats())
            if recovery and killed_at is None and now >= window[0] + seconds / 2:
                killed_at = now
                result["recovery"] = self.recover(hosts[0], spec, window)
            if available_memory_mib() < self.arguments.min_available_mib:
                # The machine is shared: never let a run push other work into the OOM killer.
                process.kill()
                sampler.done.set()
                raise RuntimeError(f"{label}: aborted, available memory fell below "
                                   f"{self.arguments.min_available_mib} MiB")
            time.sleep(0.2)
        database_after = (time.monotonic(), self.storage.database_stats()) if self.storage.durable else None
        sampler.done.set()
        sampler.join()
        load_log.close()
        if process.returncode != 0 or not out.exists():
            raise RuntimeError(f"{label}: load generator failed; see {self.directory / (label + '.load.log')}")
        report = json.loads(out.read_text())
        result["load"] = {key: value for key, value in report.items() if key not in ("progression", "timeline")}
        result["timeline"] = report["timeline"]
        result["joinWindow"] = capture_join_window(sampler.samples, started, join_span, steady_start)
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
        (self.directory / f"{label}.result.json").write_text(json.dumps(result, indent=2))
        print(f"    joined={report['joined']}/{spec['players']} ack p95={report['commandAckMs'].get('p95')} ms "
              f"snapshots={report['snapshots']['perPlayerHz']} Hz errors={sum(report['errors'].values())} "
              f"hosts={json.dumps({name: {z: v['committedTickHz'] for z, v in h['zones'].items()} for name, h in result['hosts'].items()})}",
              flush=True)
        return result

    def recover(self, host, spec, window):
        """Kills the host abruptly mid-window, retires its grants and recovers it."""
        status = host.status() or {}
        epochs = {zone["zone"]: zone["epoch"] for zone in status.get("zones", [])}
        committed = {zone["zone"]: zone["storage"]["journal"]["committedTick"] for zone in status.get("zones", [])}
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
        return {"killedAtWindowS": round(killed - window[0], 1), "retireS": round(retire_s, 3),
                "recoverToReadyS": round(ready_s, 3), "outageS": round(time.monotonic() - killed, 3),
                "lastSampledCommittedTick": committed, "lastCommittedTick": durable, "recoveredTick": recovered,
                "epochsBefore": epochs}


def build(arguments):
    environment = dict(os.environ)
    if not arguments.no_build:
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "mmorpg-game-server", "--features",
                        "postgres", "--bin", "mmorpg-zone-host", "-p", "mmorpg-scenarios", "--bin",
                        "mmorpg-scenario"],
                       cwd=ROOT, check=True, env=environment, timeout=3600)
    metadata = json.loads(run(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"], cwd=ROOT))
    return Path(metadata["target_directory"]) / "release"


def main():
    # A terminated harness still stops its hosts and removes its database containers.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0],
                                     formatter_class=argparse.RawDescriptionHelpFormatter, epilog=__doc__)
    parser.add_argument("--out", type=Path, help="directory for raw results (kept)")
    parser.add_argument("--summarize", nargs="+", metavar="SUMMARY_JSON",
                        help="print the report's markdown results table from earlier runs and exit")
    parser.add_argument("--runs", action="append", default=[], help="MIX:PLAYERS[@key=value,...]")
    parser.add_argument("--recovery", type=int, help="players of a crash-and-recover run")
    parser.add_argument("--seconds", type=float, default=120.0, help="measured seconds per run")
    parser.add_argument("--warmup", type=float, default=15.0)
    parser.add_argument("--join-rate", type=positive_join_rate, default=4.0,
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
    parser.add_argument("--host-env", action="append", default=[], metavar="KEY=VALUE",
                        type=lambda text: tuple(text.split("=", 1)),
                        help="extra environment for the zone hosts only, such as a heap profiler's "
                             "LD_PRELOAD and MALLOC_CONF (#1476)")
    arguments = parser.parse_args()
    if arguments.summarize:
        summarize(arguments.summarize)
        return
    if arguments.out is None:
        parser.error("--out is required")
    try:
        runs = [parse_run(text) for text in (arguments.runs or ["crowd:16", "crowd:64"])]
    except (ValueError, argparse.ArgumentTypeError) as error:
        parser.error(str(error))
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
    largest = max([spec["players"] for spec in runs] + [arguments.recovery or 0])
    if arguments.max_players is not None and largest > arguments.max_players:
        raise SystemExit(f"a run asks for {largest} players, above --max-players {arguments.max_players}")
    seam = [index for index, spec in enumerate(runs) if spec["mix"] == "seam"]
    arguments.last_seam = seam[-1] if seam else None
    arguments.out.mkdir(parents=True, exist_ok=True)
    binaries = build(arguments)
    summary = {"schema": "mmorpg.capacity-run/v1", "startedAt": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
               "hardware": hardware(), "identity": identity(binaries),
               "command": sys.argv, "memoryCapBytes": cap, "maxPlayers": arguments.max_players,
               "runs": []}
    print(json.dumps({"hardware": summary["hardware"], "identity": summary["identity"]}, indent=2), flush=True)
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
            plan = [(spec, False) for spec in runs]
            if arguments.recovery:
                plan.append(({"mix": "crowd", "players": arguments.recovery, "zones": 1, "delay": 0,
                              "loss": 0.0, "churn": 0.0}, True))
            for index, (spec, recovery) in enumerate(plan):
                try:
                    result = runner.execute(spec, index, recovery=recovery)
                except (RuntimeError, TimeoutError, subprocess.SubprocessError) as error:
                    print(f"    run failed: {error}", flush=True)
                    result = {"label": f"r{index:02d}", "spec": spec, "failed": str(error)}
                summary["runs"].append(result)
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


def summarize(paths):
    """Markdown rows of the report's results table from `summary.json` files."""
    def number(value, digits=1):
        return "–" if value is None else f"{value:.{digits}f}"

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
            join_rate = load.get("config", {}).get("joinRate")
            if join_rate is not None:
                extras.append(f"{join_rate:g} joins/s")
            if spec.get("contention"):
                extras.append("disk contention")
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
