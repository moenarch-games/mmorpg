#!/usr/bin/env python3
"""Publish the game's catalogue to a Production Studio project (#1541, docs/PRODUCTION_STUDIO.md).

Compose and try-on read the catalogue of the game's geometry export (export-gameplay-geometry's
`catalogue`: looks, socket rules, items) and draw released parts and items from the studio's own
verified bytes. A revision whose export carries a catalogue uses its own; every other revision (such
as asset-tooling's automatic submissions, which carry no export) uses the export the project
publishes as its `gameplay-geometry` reference. This uploads every file the catalogue names from the
fetched bundles, then the export, then points the reference at it, as a producer. Nothing it sends is
reviewed: the reference never enters a review identity, a check or a decision.

Run:
  cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out artifacts/catalogue
  python3 scripts/publish-studio-catalogue.py --url https://moenarch.com/production-studio \
      --export artifacts/catalogue/gameplay-geometry.json --token-file ~/.config/production-studio/mmorpg-producer.token
"""
from __future__ import annotations

import argparse
import fnmatch
import hashlib
import json
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REFERENCE = "gameplay-geometry"


def request(method: str, url: str, token: str, body: bytes | None = None, content_type: str = "application/octet-stream") -> int:
    headers = {"authorization": f"Bearer {token}", "content-type": content_type}
    try:
        with urllib.request.urlopen(urllib.request.Request(url, data=body, method=method, headers=headers), timeout=300) as response:
            return response.status
    except urllib.error.HTTPError as error:
        raise SystemExit(f"{method} {url.split('/api/')[-1]}: {error.code} {error.read()[:300].decode(errors='replace')}") from None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--url", required=True, help="the studio's root, e.g. http://127.0.0.1:8738")
    parser.add_argument("--project", default="mmorpg")
    parser.add_argument("--export", type=Path, required=True, help="gameplay-geometry.json with a catalogue")
    parser.add_argument("--bundles", type=Path, default=ROOT / "web/public/characters", help="the fetched bundles the catalogue was exported from")
    parser.add_argument("--looks", default="*", help="glob of the look IDs whose released parts to upload (default every look; items and the bodies' clip libraries always)")
    parser.add_argument("--token-file", type=Path, required=True, help="a producer token of the project")
    parser.add_argument("--dry-run", action="store_true", help="list what would be uploaded")
    args = parser.parse_args()

    export_bytes = args.export.read_bytes()
    export = json.loads(export_bytes)
    catalogue = export.get("catalogue")
    if not catalogue:
        raise SystemExit(f"{args.export} has no catalogue: export it from a checkout with #1541")
    files: dict[str, dict] = {}
    for look in catalogue["looks"]:
        if fnmatch.fnmatch(look["id"], args.looks):
            for part in look["parts"]:
                for file in (part.get("release") or {}).get("files", []):
                    files[file["sha256"]] = file
    for item in catalogue["items"]:
        for file in item["release"]["files"]:
            files[file["sha256"]] = file
    for figure in catalogue["figures"]:
        for file in figure.get("clipLibraries", []):
            files[file["sha256"]] = file
    total = sum(file["bytes"] for file in files.values())
    print(f"{len(files)} files, {total / 1e6:.1f} MB, for game {export['game']['revision']}", flush=True)

    url = args.url.rstrip("/")
    token = "" if args.dry_run else args.token_file.expanduser().read_text().strip()
    api = f"{url}/api/projects/{args.project}"
    for index, (sha, file) in enumerate(sorted(files.items(), key=lambda entry: entry[1]["path"])):
        data = (args.bundles / file["path"]).read_bytes()
        if hashlib.sha256(data).hexdigest() != sha or len(data) != file["bytes"]:
            raise SystemExit(f"{file['path']} does not match the catalogue: export again from these bundles")
        if args.dry_run:
            print(f"  {file['path']} ({file['bytes']} bytes)")
            continue
        status = request("PUT", f"{api}/blobs/{sha}", token, data)
        if index % 25 == 0 or index == len(files) - 1:
            print(f"  {index + 1}/{len(files)} {file['path']} ({status})", flush=True)
    sha = hashlib.sha256(export_bytes).hexdigest()
    if args.dry_run:
        print(f"would point {REFERENCE} at {sha}")
        return 0
    request("PUT", f"{api}/blobs/{sha}", token, export_bytes)
    body = json.dumps({"sha256": sha, "bytes": len(export_bytes), "media_type": "application/json", "note": f"mmorpg {export['game']['revision']}"}).encode()
    request("PUT", f"{api}/references/{REFERENCE}", token, body, "application/json")
    print(f"{REFERENCE} → {sha} ({len(export_bytes)} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
