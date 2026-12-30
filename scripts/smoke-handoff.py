#!/usr/bin/env python3
"""Two-host handoff smoke (#145): the native client walks and teleports between zone hosts.

Starts a disposable PostgreSQL 17 container (or uses --database-url), two durable trusted-LAN
handoff hosts for Seam Test West (901) and East (902) sharing it (zone journals in PostgreSQL,
checkpoints in a temporary directory per host, #1139), and runs the native
client's --autopilot against West: the character walks through the seam to East and
teleports back to West by waystone, each time following the redirect notice to the
other host. Requires Docker (unless --database-url), OpenSSL and the client's bundles;
no GPU.

Migration is its own step (#1142): `MMORPG_PERSISTENCE_MODE=migrate` applies the schemas with
the container's superuser, then the hosts serve with a login that holds only the serving roles,
over TLS verified against a throwaway authority (`sslmode=verify-full`). With --database-url
both steps use that URL as given.

With --routed (#1356) the hosts publish their routes and the client starts from the route
service (`mmorpg-zone-host --route-service`, trusted-LAN, loopback) instead of a configured URL:
it connects where the directory publishes its character and resolves every destination there.
The route service reads through a login holding only `mmorpg_zone_routes`.
"""
import argparse
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import (POSTGRES_IMAGE, ROOT, debug_directory, free_port, host_env, localhost_certificate, migrate,
                     postgres_port, stop_process, wait_postgres, wait_ready)


SERVING_LOGIN = "mmorpg_handoff"
ROUTES_LOGIN = "mmorpg_routes"


def database_certificates(directory):
    """A throwaway authority and the PostgreSQL server certificate it signs, in a new
    `directory`; returns the authority's certificate. Verification refuses a self-signed
    authority as the server's own certificate, so the server gets a separate leaf."""
    directory.mkdir()

    def openssl(*arguments):
        subprocess.run(["openssl", *arguments], check=True, capture_output=True, timeout=15)

    curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"]
    openssl("req", "-x509", *curve, "-keyout", str(directory / "ca.key"), "-out", str(directory / "ca.pem"),
            "-sha256", "-days", "10", "-subj", "/CN=mmorpg smoke database authority")
    openssl("req", *curve, "-keyout", str(directory / "key.pem"), "-out", str(directory / "server.csr"),
            "-subj", "/CN=localhost")
    extensions = directory / "server.ext"
    extensions.write_text("subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\n")
    openssl("x509", "-req", "-in", str(directory / "server.csr"), "-CA", str(directory / "ca.pem"),
            "-CAkey", str(directory / "ca.key"), "-CAcreateserial", "-out", str(directory / "cert.pem"),
            "-sha256", "-days", "10", "-extfile", str(extensions))
    return directory / "ca.pem"


def start_postgres(tls_directory):
    """A throwaway PostgreSQL 17 container serving TLS with the server certificate in
    `tls_directory`; returns its port and container ID."""
    port = free_port(socket.SOCK_STREAM)
    # PostgreSQL only reads a private key its own user owns, so copy it in before starting.
    start = (
        "install -o postgres -m 600 /tls/key.pem /var/lib/postgresql/server.key"
        " && install -o postgres -m 644 /tls/cert.pem /var/lib/postgresql/server.crt"
        " && exec docker-entrypoint.sh postgres -c ssl=on"
        " -c ssl_cert_file=/var/lib/postgresql/server.crt -c ssl_key_file=/var/lib/postgresql/server.key"
    )
    container = subprocess.check_output([
        "docker", "run", "-d", "--rm", "-e", "POSTGRES_PASSWORD=smoke", "-e", "POSTGRES_DB=mmorpg",
        "-v", f"{tls_directory}:/tls:ro", *postgres_port(port),
        "--entrypoint", "bash", POSTGRES_IMAGE, "-c", start,
    ], text=True, timeout=300).strip()
    wait_postgres(container)
    return port, container


def psql(container, statement):
    return subprocess.check_output([
        "docker", "exec", container, "psql", "-U", "postgres", "-d", "mmorpg", "-v", "ON_ERROR_STOP=1",
        "-tA", "-c", statement,
    ], text=True, timeout=30).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--database-url", help="an existing PostgreSQL database to migrate and serve from")
    parser.add_argument("--routed", action="store_true", help="the client follows the route service (#1356)")
    args = parser.parse_args()
    root = ROOT
    subprocess.run([str(root / "scripts" / "fetch-bundles.sh")], cwd=root, check=True, timeout=600)
    subprocess.run([
        "cargo", "build", "--locked", "-p", "mmorpg-client", "-p", "mmorpg-game-server",
        "--features", "mmorpg-game-server/postgres",
    ], cwd=root, check=True, timeout=1800)
    suffix = ".exe" if os.name == "nt" else ""
    binaries = debug_directory()
    container = None
    processes = []
    with tempfile.TemporaryDirectory(prefix="mmorpg-handoff-") as temporary:
        directory = Path(temporary)
        try:
            certificate, key = localhost_certificate(directory)
            if args.database_url is not None:
                url = args.database_url
                routes_url = url
                migrate(binaries / f"mmorpg-zone-host{suffix}", url)
            else:
                authority = database_certificates(directory / "database")
                port, container = start_postgres(directory / "database")
                tls = f"sslmode=verify-full&sslrootcert={authority}"
                migrate(binaries / f"mmorpg-zone-host{suffix}", f"postgres://postgres:smoke@127.0.0.1:{port}/mmorpg?{tls}")
                # The serving login holds the serving roles only: no rights to change schemas. The
                # hosts are durable (#1139): zone grants and journals besides the characters.
                psql(container, f"CREATE ROLE {SERVING_LOGIN} LOGIN PASSWORD 'serve' "
                                "IN ROLE mmorpg_zone_coordinator, mmorpg_zone_journal")
                url = f"postgres://{SERVING_LOGIN}:serve@127.0.0.1:{port}/mmorpg?{tls}"
                # The route service only reads (#1356).
                psql(container, f"CREATE ROLE {ROUTES_LOGIN} LOGIN PASSWORD 'routes' IN ROLE mmorpg_zone_routes")
                routes_url = f"postgres://{ROUTES_LOGIN}:routes@127.0.0.1:{port}/mmorpg?{tls}"
            zones = {"west": 901, "east": 902}
            ports = {name: free_port(socket.SOCK_DGRAM) for name in zones}
            links = {name: free_port(socket.SOCK_STREAM) for name in zones}
            status = {name: free_port(socket.SOCK_STREAM) for name in zones}

            def route(name):
                return f"https://127.0.0.1:{ports[name]}/game/matches/zone-{zones[name]}"

            base = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
            for name, peer in (("west", "east"), ("east", "west")):
                environment = dict(base)
                environment.update(host_env(
                    cert=certificate, key=key, zones=zones[name], port=ports[name], status_port=status[name],
                    drain_grace_ms=0, MMORPG_HANDOFF_DATABASE_URL=url, MMORPG_HOST_ID=f"smoke-{name}",
                    MMORPG_TRANSFER_LINK=f"127.0.0.1:{links[name]}",
                    MMORPG_CHECKPOINT_DIR=str(directory / f"{name}-checkpoints"),
                    MMORPG_ZONE_ROUTES=f"{zones[peer]}=127.0.0.1:{links[peer]}@{route(peer)}",
                ))
                if args.routed:
                    environment.update(MMORPG_PUBLIC_URL=f"https://127.0.0.1:{ports[name]}")
                log = (directory / f"{name}.log").open("w+")
                process = subprocess.Popen([str(binaries / f"mmorpg-zone-host{suffix}")], cwd=root, env=environment, stdout=log, stderr=log)
                processes.append((name, process, log))
            for name, process, _ in processes:
                wait_ready(process, status[name], f"{name} host")
            target = ["--url", route("west"), "--zone", "901"]
            if args.routed:
                routes_port = free_port(socket.SOCK_STREAM)
                environment = dict(base)
                environment.update(
                    MMORPG_ROUTES_DATABASE_URL=routes_url, MMORPG_ROUTES_PORT=str(routes_port),
                    MMORPG_START_ZONE="901", MMORPG_CERT_PEM=str(certificate), MMORPG_KEY_PEM=str(key),
                )
                log = (directory / "routes.log").open("w+")
                process = subprocess.Popen([str(binaries / f"mmorpg-zone-host{suffix}"), "--route-service"],
                                           cwd=root, env=environment, stdout=log, stderr=log)
                processes.append(("route service", process, log))
                target = ["--directory", f"https://127.0.0.1:{routes_port}"]
            if container is not None:
                encrypted = psql(container, "SELECT count(*) FILTER (WHERE ssl), count(*) FROM pg_stat_ssl "
                                            f"JOIN pg_stat_activity USING (pid) WHERE usename = '{SERVING_LOGIN}'")
                tls_connections, connections = (int(value) for value in encrypted.split("|"))
                if connections == 0 or tls_connections != connections:
                    raise RuntimeError(f"hosts connected without TLS: {tls_connections} of {connections}")
            character = f"seam-smoke-{time.time_ns()}"
            subprocess.run([
                str(binaries / f"mmorpg-client{suffix}"), *target,
                "--certificate", str(certificate), "--class", "warden", "--character-id", character,
                "--autopilot",
            ], cwd=root, check=True, timeout=180)
        except BaseException:
            for name, _, log in processes:
                log.flush()
                log.seek(0)
                print(f"--- {name} host ---\n{log.read()}")
            raise
        finally:
            for _, process, log in processes:
                stop_process(process, 5)
                log.close()
            if container is not None:
                subprocess.run(["docker", "stop", container], capture_output=True, timeout=60)


if __name__ == "__main__":
    main()
