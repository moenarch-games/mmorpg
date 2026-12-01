#!/usr/bin/env python3
"""Repeatable incident diagnosis and recovery exercise (#1358, ADR 0016).

Starts a disposable PostgreSQL 17 container and runs the durable-host process test
`an_operator_diagnoses_an_incident_and_intervenes_through_the_audit` against it: a real
`mmorpg-zone-host` whose checkpoint store starts refusing writes (storage backpressure),
whose player stands at a seam toward a zone without a host (a stuck transfer) and whose
character stays bound to a crashed client's parked session (a stuck character). The
operator reads the failing zone and epoch from `--operator status` and the host log,
releases the character through the audited, fenced release (a forged capability, a
stale epoch, another host's zone and a missing reason change nothing; a repeat acts
once) and drains the host. The container is removed at the end, also on failure.

Needs Docker and a Rust toolchain; no GPU, bundles or setup service.
"""
import argparse
import os
import socket
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEST = "an_operator_diagnoses_an_incident_and_intervenes_through_the_audit"


def free_port():
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        return reservation.getsockname()[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--container", default=f"mmorpg-incident-{os.getpid()}",
                        help="name of the disposable PostgreSQL container (removed at the end)")
    parser.add_argument("--image", default="postgres:17")
    arguments = parser.parse_args()
    port = free_port()
    password = os.urandom(12).hex()
    subprocess.run(
        ["docker", "run", "-d", "--rm", "--name", arguments.container,
         "-e", f"POSTGRES_PASSWORD={password}", "-p", f"127.0.0.1:{port}:5432", arguments.image],
        check=True, stdout=subprocess.DEVNULL,
    )
    try:
        deadline = time.monotonic() + 60
        while subprocess.run(
            ["docker", "exec", arguments.container, "pg_isready", "-U", "postgres", "-h", "127.0.0.1"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        ).returncode != 0:
            if time.monotonic() > deadline:
                raise TimeoutError("PostgreSQL never became ready")
            time.sleep(0.5)
        environment = dict(os.environ)
        environment["MMORPG_CHARACTERS_POSTGRES_URL"] = (
            f"postgresql://postgres:{password}@127.0.0.1:{port}/postgres"
        )
        result = subprocess.run(
            ["cargo", "test", "--locked", "-p", "mmorpg-game-server", "--features", "postgres",
             "--test", "handoff_hosts", TEST, "--", "--exact", "--nocapture"],
            cwd=ROOT, env=environment,
        )
        if result.returncode != 0:
            print("incident exercise failed; the host logs are kept in the temporary "
                  "directory the test prints", file=sys.stderr)
        return result.returncode
    finally:
        subprocess.run(["docker", "rm", "-f", arguments.container],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    sys.exit(main())
