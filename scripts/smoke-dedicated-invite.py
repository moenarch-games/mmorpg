#!/usr/bin/env python3
"""Opt-in local journey of a dedicated persistent world's invitation (#1353).

Starts PostgreSQL 17 in Docker, a loopback multiplayer-setup-service and one durable
`mmorpg-zone-host` (trusted-LAN storage, zone 1, `MMORPG_WORLD_INVITES`), then drives
headless native guest sessions (`hosted-client-probe`) through the owner's
`--world-owner` commands:

- a closed invitation refuses a new key without ever asking the owner;
- the owner's own guest session leaves and the host keeps serving;
- two guests are admitted by code and see each other move in one authoritative world;
- revoking the invitation refuses new keys while an admitted guest returns unapproved;
- removing a guest refuses that key until the owner approves it again;
- after a graceful host restart the old link is refused and the guest returns through the
  new link to the same entitlement and saved position.

Everything runs on this machine over loopback: the reported route is the local ICE
path, not evidence of NAT traversal between networks.

Needs Docker, openssl and the setup service checkout beside this repository (or
MMORPG_TEST_SETUP_SERVICE_DIR). --no-build uses binaries already in the target directory.
"""
import argparse
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

POSTGRES_IMAGE = "postgres:17"
SERVING_LOGIN = "mmorpg_dedicated"


def free_port(kind=socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET, kind) as reservation:
        reservation.bind(("127.0.0.1", 0))
        return reservation.getsockname()[1]


def target(directory):
    result = subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
                                     cwd=directory, timeout=60)
    return Path(json.loads(result)["target_directory"]) / "debug"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--no-build", action="store_true", help="use the binaries already built")
    options = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    setup = Path(os.environ.get("MMORPG_TEST_SETUP_SERVICE_DIR", root.parent / "multiplayer-setup-service"))
    if not options.no_build:
        subprocess.run(["cargo", "build", "--locked", "-p", "mmorpg-game-server", "--features", "postgres",
                        "--bin", "mmorpg-zone-host"], cwd=root, check=True, timeout=1800)
        subprocess.run(["cargo", "build", "--locked", "-p", "mmorpg-client", "--example", "hosted-client-probe"],
                       cwd=root, check=True, timeout=1800)
        subprocess.run(["cargo", "build", "--locked", "--bin", "multiplayer-setup-service"], cwd=setup,
                       check=True, timeout=600)
    host_binary = target(root) / "mmorpg-zone-host"
    probe = target(root) / "examples" / "hosted-client-probe"
    api = target(setup) / "multiplayer-setup-service"
    temporary_root = root / "target" / "dedicated-invite-tmp"
    temporary_root.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="world-", dir=temporary_root))
    invites = directory / "invites"
    processes, logs, container = [], [], None
    receipts = []

    def spawn(arguments, env, name, capture=False):
        log = (directory / f"{name}.log").open("a")
        logs.append(log)
        process = subprocess.Popen(arguments, cwd=root, env=env, text=True, stderr=log,
                                   stdout=subprocess.PIPE if capture else log)
        processes.append(process)
        return process

    def events(process, timeout):
        """The JSON lines a probe prints until it exits."""
        try:
            output, _ = process.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            raise TimeoutError(f"probe did not finish; see {directory}")
        if process.returncode != 0:
            raise RuntimeError(f"probe failed ({process.returncode}); see {directory}")
        return [json.loads(line) for line in output.splitlines() if line.startswith("{")]

    def wait_for(predicate, timeout, description):
        deadline = time.monotonic() + timeout
        while True:
            value = predicate()
            if value:
                return value
            if time.monotonic() >= deadline:
                raise TimeoutError(f"timed out waiting for {description}; see {directory}")
            time.sleep(0.2)

    try:
        db_port = free_port()
        container = f"mmorpg-pg-1353-{os.getpid()}"
        subprocess.run(["docker", "run", "-d", "--rm", "--name", container, "-e", "POSTGRES_PASSWORD=smoke",
                        "-e", "POSTGRES_DB=mmorpg", "-p", f"127.0.0.1:{db_port}:5432", POSTGRES_IMAGE],
                       check=True, capture_output=True, timeout=120)
        wait_for(lambda: subprocess.run(["docker", "exec", container, "pg_isready", "-U", "postgres", "-d",
                                         "mmorpg", "-h", "127.0.0.1"], capture_output=True).returncode == 0,
                 60, "PostgreSQL")
        clean = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
        subprocess.run([str(host_binary)], env=dict(clean, MMORPG_PERSISTENCE_MODE="migrate",
                       MMORPG_MIGRATION_DATABASE_URL=f"postgres://postgres:smoke@127.0.0.1:{db_port}/mmorpg"),
                       check=True, capture_output=True, timeout=120)
        subprocess.run(["docker", "exec", container, "psql", "-U", "postgres", "-d", "mmorpg", "-v",
                        "ON_ERROR_STOP=1", "-c", f"CREATE ROLE {SERVING_LOGIN} LOGIN PASSWORD 'serve' "
                        "IN ROLE mmorpg_zone_coordinator, mmorpg_zone_journal"],
                       check=True, capture_output=True, timeout=60)
        database = f"postgres://{SERVING_LOGIN}:serve@127.0.0.1:{db_port}/mmorpg"

        certificate, key = directory / "cert.pem", directory / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
                        "-nodes", "-keyout", str(key), "-out", str(certificate), "-days", "2", "-subj",
                        "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                       check=True, capture_output=True, timeout=60)

        setup_port = free_port()
        endpoint = f"http://127.0.0.1:{setup_port}"
        # TURN credentials are issued but point at a closed port: the route is the direct path.
        spawn([str(api)], dict(clean, BIND_ADDR=f"127.0.0.1:{setup_port}",
                               TURN_URLS=f"turn:127.0.0.1:{free_port()}?transport=tcp",
                               TURN_SHARED_SECRET=secrets.token_hex(16)), "setup")
        wait_for(lambda: subprocess.run(["curl", "-sf", f"{endpoint}/health"], capture_output=True).returncode == 0,
                 30, "setup service")

        session = dict(clean, MMORPG_TEST_SETUP_ENDPOINT=endpoint, MMORPG_WEBRTC_BIND_IP="127.0.0.1")
        host_env = dict(session, MMORPG_HANDOFF_DATABASE_URL=database, MMORPG_HOST_ID="dedicated-world",
                        MMORPG_ZONE_IDS="1", MMORPG_PORT=str(free_port(socket.SOCK_DGRAM)),
                        MMORPG_STATUS_PORT=str(free_port()), MMORPG_TRANSFER_LINK=f"127.0.0.1:{free_port()}",
                        MMORPG_CHECKPOINT_DIR=str(directory / "checkpoints"), MMORPG_DRAIN_GRACE_MS="0",
                        MMORPG_CERT_PEM=str(certificate), MMORPG_KEY_PEM=str(key),
                        MMORPG_WORLD_INVITES=str(invites))

        def owner(*arguments, check=True):
            result = subprocess.run([str(host_binary), "--world-owner", str(invites), *arguments], env=clean,
                                    capture_output=True, text=True, timeout=30)
            if check and result.returncode != 0:
                raise RuntimeError(f"owner {arguments}: {result.stderr.strip()}")
            return result

        def status():
            result = owner("status", check=False)
            return json.loads(result.stdout) if result.returncode == 0 else None

        def start_host():
            host = spawn([str(host_binary)], host_env, "host")
            link = wait_for(lambda: (status() or {}).get("invitation"), 90, "a registered world link")
            return host, link

        def stop_host(host):
            owner("stop")
            assert host.wait(timeout=120) == 0, "host did not stop gracefully"

        def guest_env(slot):
            return dict(session, MMORPG_CONFIG_DIR=str(directory / "guests" / slot))

        def visit(slot, link, seconds, approve):
            process = spawn([str(probe), "visit", slot, link, str(seconds)], guest_env(slot), f"guest-{slot}", True)
            if approve:
                pending = wait_for(lambda: [g for g in (status() or {"guests": []})["guests"] if g["pending"]],
                                   60, f"{slot}'s admission request")
                assert len(pending) == 1
                owner("approve", pending[0]["code"])
            return process

        def refused(slot, link):
            process = spawn([str(probe), "refused", slot, link], guest_env(slot), f"refused-{slot}", True)
            asked = False
            while process.poll() is None:
                asked |= any(g["pending"] for g in (status() or {"guests": []})["guests"])
                time.sleep(0.5)
            (receipt,) = events(process, 10)
            assert receipt["event"] == "guest_refused", receipt
            assert not asked, f"{slot} reached the owner's admission requests"
            return receipt

        def entitlements():
            return {key: entry["character"]
                    for key, entry in json.loads((invites / "guest-access.json").read_text()).items()}

        def left(process, timeout=180):
            """The visit's receipts: where it entered, and where it logged out."""
            received = events(process, timeout)
            ready = next(e for e in received if e["event"] == "guest_ready")
            receipt = next(e for e in received if e["event"] == "guest_left")
            assert not receipt["relayed"]
            return dict(receipt, entered=ready["position"])

        def near(a, b):
            return sum(abs(x - y) for x, y in zip(a, b)) < 150

        host, link = start_host()
        assert (status() or {})["admission"] == {"open": False, "expiresAt": None}
        receipts.append({"phase": "registered", "link_is_public_locator": link.startswith("https://moenarch.com/native.html?")})
        refused("early", link)
        receipts.append({"phase": "closed_invitation_refuses_new_keys"})

        assert owner("invite", "1").stdout.strip() == link
        mine = visit("owner", link, 6, approve=True)
        left(mine)
        receipts.append({"phase": "owner_session_left_host_serving", "host_running": host.poll() is None})

        ada = visit("ada", link, 40, approve=True)
        bo = visit("bo", link, 40, approve=True)
        ada_left, bo_left = left(ada), left(bo)
        assert ada_left["peerMoved"] and bo_left["peerMoved"], "guests did not share one world"
        receipts.append({"phase": "two_guests_one_world", "ada": ada_left, "bo": bo_left})

        owner("revoke")
        refused("late", link)
        admitted = entitlements()
        assert len(admitted) == 3
        back = visit("ada", link, 4, approve=False)
        ada_back = left(back)
        assert entitlements() == admitted, "a returning guest gained a new character"
        assert near(ada_back["entered"], ada_left["position"]), "ada did not resume her saved character"
        receipts.append({"phase": "revoked_invitation_keeps_admitted_guests", "ada": ada_back})

        # Individual removal: a fresh guest is admitted, removed, refused, then restored.
        owner("invite", "1")
        dan = visit("dan", link, 3, approve=True)
        dan_first = left(dan)
        (dan_key,) = set(entitlements()) - set(admitted)
        dan_character = entitlements()[dan_key]
        owner("remove", dan_key[:12])
        refused("dan", link)
        owner("approve", dan_key[:12])
        dan_again = left(visit("dan", link, 3, approve=False))
        assert entitlements()[dan_key] == dan_character
        assert near(dan_again["entered"], dan_first["position"])
        receipts.append({"phase": "removal_refuses_then_reapproval_restores_the_character"})

        saved = entitlements()
        stop_host(host)
        host, new_link = start_host()
        assert new_link != link, "a restarted host registers a new link"
        refused("ada", link)
        ada_after = left(visit("ada", new_link, 4, approve=False))
        assert entitlements() == saved, "entitlements changed across the restart"
        assert near(ada_after["entered"], ada_back["position"]), "ada did not resume after the restart"
        receipts.append({"phase": "restart_stale_link_refused_same_character", "saved": ada_back["position"],
                         "entered_after_restart": ada_after["entered"]})
        stop_host(host)
        print(json.dumps({"passed": True, "receipts": receipts, "directory": str(directory)}, indent=1))
    finally:
        for process in processes:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    process.kill()
        for log in logs:
            log.close()
        if container:
            subprocess.run(["docker", "stop", container], capture_output=True, timeout=60)


if __name__ == "__main__":
    main()
