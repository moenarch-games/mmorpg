#!/usr/bin/env python3
"""Exercise both PKCE clients against a disposable standard OIDC issuer and a real account host.

Linux: Docker, Node/npm, Bun, OpenSSL, certutil (libnss3-tools), Chrome and Playwright.
Run scripts/fetch-bundles.sh first, then uv run --with playwright scripts/smoke-account-signin.py.
The only published test dependency is oidc-provider in a temporary directory.
"""
import base64
from contextlib import ExitStack
from functools import partial
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import socket
import ssl
import subprocess
import tempfile
from threading import Thread
import time
from urllib.error import HTTPError
from urllib.parse import parse_qsl, urlencode, urlsplit
from urllib.request import urlopen

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
CAPACITY = runpy.run_path(str(ROOT / "scripts/load-capacity.py"))
HANDOFF = runpy.run_path(str(ROOT / "scripts/smoke-handoff.py"))
ENV = {key: value for key, value in os.environ.items() if not key.startswith(("MMORPG_", "VITE_"))}


def certificates(directory):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=directory, check=True, capture_output=True, timeout=30)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=Disposable Game CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign",
            "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
            "-subj", "/CN=game.localhost", "-out", "leaf.csr", "-keyout", "leaf.key")
    (directory / "extensions").write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,DNS:game.localhost\n")
    openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
            "-days", "2", "-extfile", "extensions", "-out", "leaf.pem")
    # Chrome's NSS database moved in M146. Both paths are inside a throwaway browser home.
    for path in (".pki/nssdb", ".local/share/pki/nssdb"):
        db = directory / "browser-home" / path
        db.mkdir(parents=True)
        for args in (["-N", "--empty-password"], ["-A", "-t", "C,,", "-n", "Disposable Game CA", "-i", str(directory / "ca.pem")]):
            subprocess.run(["certutil", "-d", "sql:" + str(db), *args], check=True, timeout=10)
    der = ssl.PEM_cert_to_DER_cert((directory / "leaf.pem").read_text())
    return base64.b64encode(hashlib.sha256(der).digest()).decode()


def process(stack, directory, name, args, env):
    log = stack.enter_context((directory / (name + ".log")).open("w"))
    child = subprocess.Popen(args, cwd=directory, env=env, stdout=log, stderr=subprocess.STDOUT)
    def stop():
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=15)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
    stack.callback(stop)
    return child


def consent(page):
    page.locator("[name=login]").fill("disposable-player")
    page.locator("[name=password]").fill("disposable-password")
    page.locator("button[type=submit]").click()
    page.locator("button[type=submit]").click()


def desktop(directory, executable, browser, route, env, case):
    ipc = directory / "desktop-authorization"
    ipc.unlink(missing_ok=True)
    env = dict(env, URL_IPC=str(ipc), PATH=f"{directory}/bin:{ENV['PATH']}", MMORPG_CONFIG_DIR=str(directory / "native"))
    origin = route.split("/game/")[0]
    with ExitStack() as run:
        args = [str(executable), "--certificate", str(directory / "leaf.pem"), "--class", "warden"]
        # Directory lookup signs in before connecting. Invalid grants must stop at the provider.
        args += ["--url", route, "--smoke"] if case == "valid" else ["--directory", origin]
        child = process(run, directory, "native", args, env)
        deadline = time.monotonic() + 180
        while not ipc.exists():
            if child.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("Desktop did not launch the sign-in browser")
            time.sleep(.1)
        auth = urlsplit(ipc.read_text())
        ipc.unlink()
        params = dict(parse_qsl(auth.query))
        assert params["scope"] == "openid" and params["code_challenge_method"] == "S256"
        try:
            urlopen(params["redirect_uri"] + "?code=unused&state=incorrect", timeout=3).close()
        except HTTPError as error:
            assert error.code == 400
        else:
            raise AssertionError("Wrong callback state accepted")
        if case == "nonce":
            params["nonce"] = "different-disposable-transaction"
        if case == "pkce":
            params["code_challenge"] = "3" * 43
        if case == "redirect":
            params["redirect_uri"] = "http://127.0.0.1:1/unregistered"
        page = browser.new_page()
        run.callback(page.close)
        page.goto(auth._replace(query=urlencode(params)).geturl())
        if case == "redirect":
            assert "redirect_uri" in page.locator("body").inner_text()
            return
        consent(page)
        status = child.wait(timeout=180)
        log = (directory / "native.log").read_text()
        expected = {"valid": "client_smoke_passed", "nonce": "ID token failed verification",
                    "pkce": "refused the authorization code exchange"}[case]
        assert expected in log and (status == 0) == (case == "valid"), f"Desktop {case} failed"


def browser_entry(browser, page_url, choice):
    page = browser.new_page(viewport={"width": 1280, "height": 800}, reduced_motion="reduce")
    try:
        page.goto(page_url, wait_until="domcontentloaded")
        enter = page.get_by_role("button", name=re.compile("^Enter World"))
        with page.context.expect_page(timeout=180_000) as opened:
            enter.click(timeout=170_000)
        consent(opened.value)
        dialog = page.get_by_role("dialog", name="Account characters")
        dialog.wait_for(timeout=20_000)
        rows = dialog.get_by_role("button", name=re.compile("^a-"))
        chosen = None
        if choice == "create":
            dialog.get_by_role("button", name=re.compile("^Create")).click()
        else:
            assert rows.count() == 2
            row = rows.nth(choice)
            chosen = row.inner_text().split(" · ")[0]
            row.click()
        page.wait_for_function("window.__valeDebug?.projection() != null", timeout=90_000)
        slots = page.evaluate("JSON.parse(localStorage.getItem('mmorpg.account-characters.v1'))")
        selected = next(iter(slots.values()))[-1]
        assert chosen is None or chosen == selected
        page.locator("#character-select").wait_for(state="hidden", timeout=90_000)
        # Drive the existing menu command directly: the renderer can still own pointer lock.
        page.locator("#return-to-characters").dispatch_event("click")
        page.locator("#character-select").wait_for(state="visible")
        return selected
    finally:
        page.close()


def main():
    subprocess.run(["cargo", "build", "--locked", "-p", "mmorpg-client", "-p", "mmorpg-game-server",
                    "--features", "mmorpg-game-server/postgres"], cwd=ROOT, check=True)
    metadata = subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"], cwd=ROOT)
    binaries = Path(json.loads(metadata)["target_directory"]) / "debug"
    with tempfile.TemporaryDirectory(prefix="mmorpg-account-") as tmp, ExitStack() as stack:
        directory = Path(tmp)
        pin = certificates(directory)
        storage = CAPACITY["Storage"](directory, "tmpfs")
        stack.callback(storage.down)
        storage.up()
        CAPACITY["prepare"](storage, binaries)
        port = CAPACITY["free_port"]
        issuer = f"https://127.0.0.1:{port()}"
        page_port, zone_port, status_port = port(), port(socket.SOCK_DGRAM), port()
        page_origin = f"https://game.localhost:{page_port}"
        game_origin = f"https://127.0.0.1:{zone_port}"
        route = game_origin + "/game/matches/zone-1"
        client_id = "disposable-game"
        env = dict(ENV, SSL_CERT_FILE=str(directory / "ca.pem"), MMORPG_OIDC_ISSUER=issuer, MMORPG_OIDC_AUDIENCE=client_id)
        subprocess.run(["npm", "install", "--no-audit", "--no-fund", "--ignore-scripts", "oidc-provider@9.16.0"],
                       cwd=directory, check=True, timeout=120)
        shutil.copy(ROOT / "scripts/fixtures/account-provider.mjs", directory)
        process(stack, directory, "issuer", ["node", "account-provider.mjs", issuer, page_origin], env)
        trust = ssl.create_default_context(cafile=str(directory / "ca.pem"))
        for attempt in range(100):
            try:
                urlopen(issuer + "/.well-known/openid-configuration", context=trust, timeout=1).close()
                break
            except OSError:
                if attempt == 99: raise
                time.sleep(.1)
        host = process(stack, directory, "host", [str(binaries / "mmorpg-zone-host")],
                       dict(env, **storage.host_environment(), MMORPG_PERSISTENCE_MODE="bootstrap",
                            MMORPG_HOST_ID="account-test", MMORPG_ZONE_IDS="1", MMORPG_PORT=str(zone_port),
                            MMORPG_STATUS_PORT=str(status_port), MMORPG_ALLOWED_ORIGINS=page_origin,
                            MMORPG_CERT_PEM=str(directory / "leaf.pem"), MMORPG_KEY_PEM=str(directory / "leaf.key")))
        HANDOFF["wait_ready"](host, status_port, "account host")
        (directory / "bin").mkdir()
        launcher = directory / "bin/xdg-open"
        launcher.write_text('#!/bin/sh\numask 077\nprintf "%s" "$1" > "$URL_IPC"\n')
        launcher.chmod(0o700)
        web_env = dict(ENV, VITE_ZONE_SERVER=route, VITE_OIDC_ISSUER=issuer, VITE_OIDC_AUDIENCE=client_id, VITE_ZONE_CERT_HASH=pin)
        for args in (["bun", "run", "build:wasm"], ["bun", "x", "vite", "build", "--outDir", str(directory / "site/mmorpg")]):
            subprocess.run(args, cwd=ROOT / "web", env=web_env, check=True, timeout=1800)
        class Quiet(SimpleHTTPRequestHandler):
            def log_message(self, *_):
                pass  # The callback URL contains a one-use code.
        server = ThreadingHTTPServer(("127.0.0.1", page_port), partial(Quiet, directory=str(directory / "site")))
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(directory / "leaf.pem", directory / "leaf.key")
        server.socket = tls.wrap_socket(server.socket, server_side=True)
        stack.callback(server.server_close)
        Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(channel="chrome", env=dict(ENV, HOME=str(directory / "browser-home")),
                                     args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader",
                                           "--host-resolver-rules=MAP game.localhost 127.0.0.1"])
        stack.callback(browser.close)
        for case in ("redirect", "nonce", "pkce", "valid"):
            desktop(directory, binaries / "mmorpg-client", browser, route, dict(env, MMORPG_ACCOUNT_ORIGINS=game_origin), case)
        page_url = page_origin + "/mmorpg/?" + urlencode({"debug": "", "server": route, "certHash": pin})
        created = browser_entry(browser, page_url, "create")
        first = browser_entry(browser, page_url, 0)
        second = browser_entry(browser, page_url, 1)
        assert first != second and created in (first, second)
        print("Desktop PKCE, state, nonce, redirect and durable reconnect passed. Chromium created a character"
              " and selected both same-class records from fresh browser contexts.")


if __name__ == "__main__":
    main()
