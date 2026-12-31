#!/usr/bin/env bash
# Downloads the release bundles the clients draw, each listed once in scripts/bundles.json
# (#1619) with its release, archive and directory under web/public/, where the browser serves it
# and the native client build embeds it. The directories are ignored build input, never committed.
# A bundle in scripts/bundles.pin.json comes from the build pinned there: its tar, or each of its
# files, is checked by SHA-256.
# With --identity it acquires nothing and prints one "<release> <identity> <path>" line per
# release, for scripts/ci-asset-cache.sh.
# With --live it prints one "<release> <sha256> <path>" line per bundle without a pin: the checksum
# its release currently publishes for the archive, or that of its list of files. It fails when one
# cannot be read (scripts/ci-outside-inputs.sh).
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="${ROOT_DIR}/scripts/bundles.json"
PINS="${ROOT_DIR}/scripts/bundles.pin.json"
# One "<kind> <repository> <release> <dest> [<archive> [<sha256>]]" line per bundle, in manifest order; the
# repository is the bundle's own or, without one, the manifest's; kind is files, rolling, pinned or pinned-files, whose
# release is the pinned version's tag and whose archive is SHA256SUMS. python3 reads the JSON because jq is not on every machine, and checks each
# entry as it goes.
read_manifest() {
  python3 -I -c 'import json, re, sys
manifest = json.load(open(sys.argv[1]))
word = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")
repositories = {}
for bundle in manifest["bundles"]:
    release, repository = bundle["release"], bundle.get("repository", manifest["repository"])
    if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9._-]+", repository):
        sys.exit(f"bundles.json: unexpected repository {repository!r}")
    if repositories.setdefault(release, repository) != repository:
        sys.exit(f"bundles.json: {release} is in two repositories")
pins = {}
for pin in json.load(open(sys.argv[2]))["pins"]:
    kind, file = ("files", r"(SHA256SUMS)") if "filesUrl" in pin else ("tar", r"([A-Za-z0-9._-]+)\.tar")
    if set(pin) != {"release", f"{kind}Url", f"{kind}Sha256"}:
        sys.exit(f"bundles.pin.json: unexpected pin {pin!r}")
    release, url, digest = pin["release"], pin[f"{kind}Url"], pin[f"{kind}Sha256"]
    repository = repositories.get(release, manifest["repository"])
    found = re.fullmatch(rf"https://github\.com/{re.escape(repository)}/releases/download/({re.escape(release)}-v[0-9]+)/{file}", url)
    if not found or not re.fullmatch(r"[0-9a-f]{64}", digest) or release in pins:
        sys.exit(f"bundles.pin.json: unexpected pin {pin!r}")
    pins[release] = (kind, *found.groups(), digest)
names = set()
for bundle in manifest["bundles"]:
    unknown = set(bundle) - {"dest", "repository", "release", "archive", "native", "about"}
    dest, release, archive = bundle["dest"], bundle["release"], bundle.get("archive")
    repository = repositories[release]
    parts = dest.split("/")
    if unknown or not all(word.fullmatch(part) for part in parts) or not word.fullmatch(release):
        sys.exit(f"bundles.json: unexpected bundle {bundle!r}")
    if parts[-1] in names:
        sys.exit(f"bundles.json: two bundles are named {parts[-1]}")
    names.add(parts[-1])
    if archive is not None and not word.fullmatch(archive):
        sys.exit(f"bundles.json: unexpected archive {archive!r}")
    if release in pins:
        kind, tag, pinned, digest = pins.pop(release)
        if kind == "files":
            if archive is not None:
                sys.exit(f"bundles.pin.json: {release} pins its files, but bundles.json names its archive ({archive})")
            print("pinned-files", repository, tag, dest, pinned, digest)
            continue
        if pinned != archive:
            sys.exit(f"bundles.pin.json: {release} pins {pinned}.tar, not the archive bundles.json names ({archive})")
        print("pinned", repository, tag, dest, archive, digest)
    elif archive is None:
        print("files", repository, release, dest)
    else:
        print("rolling", repository, release, dest, archive)
if pins:
    sys.exit(f"bundles.pin.json: bundles.json lists no {sorted(pins)}")' "${MANIFEST}" "${PINS}"
}
# A command substitution, so a manifest error stops the script before any download.
MANIFEST_LINES="$(read_manifest)"
mapfile -t BUNDLES <<< "${MANIFEST_LINES}"
IDENTITY="${1:-}"
case "${IDENTITY}" in
  "" | --identity | --live) ;;
  *)
    echo "usage: $0 [--identity | --live]" >&2
    exit 2
    ;;
esac
# curl's --retry covers 408, 429, 5xx and timeouts; no other 4xx is retried.
CURL_RETRY=(--retry 5 --retry-delay 5 --retry-connrefused)
# shellcheck source=scripts/lib/github-release.sh
source "${ROOT_DIR}/scripts/lib/github-release.sh"

# The repository whose releases the functions below read, set for each bundle.
REPOSITORY=""

# Downloads release `tag`'s asset `file` to `out`: from the public URL first, which the REST API's
# rate limit does not count, and through the REST API with a token when that fails. CI's token
# shares one hourly limit across the repository's jobs, and a file-by-file release holds hundreds
# of files, so downloading every file through the API exhausted it (#1412).
download_asset() {
  local tag="$1" file="$2" out="$3" max_time="$4" work="$5"
  if curl -fsSL "${CURL_RETRY[@]}" --max-time "${max_time}" -o "${out}" "https://github.com/${REPOSITORY}/releases/download/${tag}/${file}"; then
    return 0
  fi
  [[ -n "${GITHUB_RELEASE_TOKEN}" ]] || return 1
  echo "Public download of ${tag}/${file} failed; trying the authenticated API." >&2
  # Written beside and moved in, since files downloaded at the same time share it.
  { [[ -s "${work}/release.json" ]] ||
    { github_release_json "${REPOSITORY}/releases/tags/${tag}" "${work}/release.${BASHPID}.json" &&
      mv -f -- "${work}/release.${BASHPID}.json" "${work}/release.json"; }; } &&
    github_release_asset "${REPOSITORY}" "${work}/release.json" "${file}" "${out}" "${max_time}"
}

# Whether `file`, downloaded as `asset`, has the SHA-256 its pin says; explains it when not.
is_pinned() {
  local asset="$1" file="$2" digest="$3" actual
  actual="$(sha256sum "${file}" | cut -d' ' -f1)"
  [[ "${actual}" != "${digest}" ]] || return 0
  echo "${asset} is not the build scripts/bundles.pin.json pins: its SHA-256 is ${actual}, the pin says ${digest}." >&2
  echo "Either the pin moved without its hash or the release changed under it; find out which before changing the pin." >&2
  return 1
}

# Unpacks release `tag`'s `name`.tar into `work`/bundle, once its SHA-256 is `digest` where one is given.
unpack() {
  local tag="$1" name="$2" work="$3" digest="${4:-}"
  download_asset "${tag}" "${name}.tar" "${work}/bundle.tar" 300 "${work}"
  if [[ -n "${digest}" ]] && ! is_pinned "${tag}/${name}.tar" "${work}/bundle.tar" "${digest}"; then
    rm -rf -- "${work}"
    return 1
  fi
  mkdir "${work}/bundle"
  tar -xf "${work}/bundle.tar" -C "${work}/bundle"
  printf '%s\n' "${tag}" > "${work}/bundle/RELEASE"
}

# Swaps the unpacked bundle in for `dest`.
place() {
  local tag="$1" dest="$2" work="$3"
  rm -rf -- "${dest}"
  mkdir -p -- "$(dirname -- "${dest}")"
  mv -- "${work}/bundle" "${dest}"
  rm -rf -- "${work}"
  echo "Fetched ${tag} into ${dest}"
}

# A bundle pinned to one versioned build (scripts/bundles.pin.json): its tar must have the pinned
# SHA-256, which the copy records in PIN. A copy of that build is kept without asking the network.
fetch_pinned() {
  local tag="$1" name="$2" dest="${ROOT_DIR}/web/public/$3" digest="$4"
  if [[ -n "${IDENTITY}" ]]; then
    printf '%s %s web/public/%s\n' "${tag}" "${digest}" "$3"
    return 0
  fi
  if [[ -f "${dest}/PIN" && "$(cat "${dest}/PIN")" == "${tag} ${digest}" ]]; then
    return 0
  fi
  local work
  work="$(mktemp -d)"
  unpack "${tag}" "${name}" "${work}" "${digest}"
  printf '%s %s\n' "${tag}" "${digest}" > "${work}/bundle/PIN"
  place "${tag}" "${dest}" "${work}"
}

# A rolling release is read at whatever it currently holds, unpinned (#507): the local copy is
# keyed on the live release's export.ref.json, so a new upload refreshes it and an unchanged
# release is not downloaded again. Offline, an existing copy of the release is kept, except in
# CI, where it may be a restored cache of an older upload.
fetch_rolling() {
  local tag="$1" name="$2" dest="${ROOT_DIR}/web/public/$3"
  local work
  work="$(mktemp -d)"
  if ! download_asset "${tag}" export.ref.json "${work}/export.ref.json" 60 "${work}"; then
    if [[ -z "${IDENTITY}" && "${GITHUB_ACTIONS:-}" != true && -f "${dest}/RELEASE" && "$(cat "${dest}/RELEASE")" == "${tag}" ]]; then
      echo "Could not reach the ${tag} release; keeping ${dest}" >&2
      rm -rf -- "${work}"
      return 0
    fi
    echo "Could not download ${tag}/export.ref.json" >&2
    rm -rf -- "${work}"
    return 1
  fi
  if [[ -n "${IDENTITY}" ]]; then
    printf '%s %s web/public/%s\n' "${tag}" "$(sha256sum "${work}/export.ref.json" | cut -d' ' -f1)" "$3"
    rm -rf -- "${work}"
    return 0
  fi
  if [[ -f "${dest}/RELEASE" && "$(cat "${dest}/RELEASE")" == "${tag}" ]] &&
    cmp -s "${work}/export.ref.json" "${dest}/export.ref.json"; then
    rm -rf -- "${work}"
    return 0
  fi
  unpack "${tag}" "${name}" "${work}"
  cp -- "${work}/export.ref.json" "${work}/bundle/export.ref.json"
  place "${tag}" "${dest}" "${work}"
}

# The release's assets as "<name> <sha256>" lines, sorted, from its REST description `json`:
# every file but the review tar, which the file-by-file releases also publish.
release_digests() {
  python3 -I -c 'import json, re, sys
for asset in sorted(json.load(open(sys.argv[1]))["assets"], key=lambda asset: asset["name"]):
    name, digest = asset["name"], asset.get("digest") or ""
    if name.endswith((".tar", ".tar.sha256")):
        continue
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", name) or not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        sys.exit(f"unexpected release asset {name!r} ({digest!r})")
    print(name, digest.removeprefix("sha256:"))' "$1"
}

# Downloads release `tag`'s asset `name` into `work`/bundle and checks its SHA-256 `digest`.
fetch_file() {
  local tag="$1" name="$2" digest="$3" work="$4" actual
  download_asset "${tag}" "${name}" "${work}/bundle/${name}" 300 "${work}"
  actual="$(sha256sum "${work}/bundle/${name}" | cut -d' ' -f1)"
  if [[ "${actual}" != "${digest}" ]]; then
    echo "${tag}/${name} is not the file the release lists: its SHA-256 is ${actual}, the list says ${digest}." >&2
    return 1
  fi
}

# Writes the REST description of release `tag` to `out`: with the token when there is one.
release_json() {
  local tag="$1" out="$2"
  if [[ -n "${GITHUB_RELEASE_TOKEN}" ]]; then
    github_release_json "${REPOSITORY}/releases/tags/${tag}" "${out}"
  else
    curl -fsSL "${CURL_RETRY[@]}" --max-time 60 -H 'Accept: application/vnd.github+json' \
      -o "${out}" "${GITHUB_RELEASE_API}/${REPOSITORY}/releases/tags/${tag}"
  fi
}

# A rolling release published file by file, as the Ranger figures and their equipment are
# (#866): every file but the review tar, each refreshed when its SHA-256 digest in the live
# release changes, so a re-upload that keeps export.ref.json still reaches both clients, and only
# the changed files are downloaded again. Offline, an existing copy is kept, except in CI.
fetch_rolling_files() {
  local tag="$1" dest="${ROOT_DIR}/web/public/$2"
  local work
  work="$(mktemp -d)"
  if ! release_json "${tag}" "${work}/release.json" ||
    ! release_digests "${work}/release.json" > "${work}/DIGESTS"; then
    if [[ -z "${IDENTITY}" && "${GITHUB_ACTIONS:-}" != true && -f "${dest}/RELEASE" && "$(cat "${dest}/RELEASE")" == "${tag}" ]]; then
      echo "Could not read the ${tag} release; keeping ${dest}" >&2
      rm -rf -- "${work}"
      return 0
    fi
    echo "Could not read the ${tag} release's file digests" >&2
    rm -rf -- "${work}"
    return 1
  fi
  if [[ -n "${IDENTITY}" ]]; then
    printf '%s %s web/public/%s\n' "${tag}" "$(sha256sum "${work}/DIGESTS" | cut -d' ' -f1)" "$2"
    rm -rf -- "${work}"
    return 0
  fi
  if [[ -f "${dest}/RELEASE" && "$(cat "${dest}/RELEASE")" == "${tag}" ]] &&
    cmp -s "${work}/DIGESTS" "${dest}/DIGESTS"; then
    rm -rf -- "${work}"
    return 0
  fi
  place_files "${tag}" "${dest}" "${work}"
}

# Puts the files `work`/DIGESTS lists for release `tag` at `dest`, each checked against it, and keeps
# the files the copy there already holds.
place_files() {
  local tag="$1" dest="$2" work="$3"
  mkdir "${work}/bundle"
  local name digest pid failed=0
  local -a pids=()
  while read -r name digest; do
    if [[ -f "${dest}/DIGESTS" && -f "${dest}/${name}" ]] && grep -Fxq -- "${name} ${digest}" "${dest}/DIGESTS"; then
      cp -- "${dest}/${name}" "${work}/bundle/${name}"
      continue
    fi
    # Eight downloads at a time: a figure release holds a few hundred files.
    if ((${#pids[@]} >= 8)); then
      wait "${pids[0]}" || failed=1
      pids=("${pids[@]:1}")
    fi
    fetch_file "${tag}" "${name}" "${digest}" "${work}" &
    pids+=("$!")
  done < "${work}/DIGESTS"
  for pid in "${pids[@]}"; do
    wait "${pid}" || failed=1
  done
  if ((failed)); then
    echo "Could not download the ${tag} release" >&2
    rm -rf -- "${work}"
    return 1
  fi
  cp -- "${work}/DIGESTS" "${work}/bundle/DIGESTS"
  printf '%s\n' "${tag}" > "${work}/bundle/RELEASE"
  if [[ -f "${work}/PIN" ]]; then
    cp -- "${work}/PIN" "${work}/bundle/PIN"
  fi
  place "${tag}" "${dest}" "${work}"
}

# A pinned build's SHA256SUMS as `release_digests` writes a release: every file but the review tar.
listed_digests() {
  python3 -I -c 'import re, sys
files = {}
for line in open(sys.argv[1]).read().splitlines():
    found = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9][A-Za-z0-9._-]*)", line)
    if not found or found[2] in files:
        sys.exit(f"unexpected SHA256SUMS line {line!r}")
    files[found[2]] = found[1]
for name in sorted(files):
    if not name.endswith((".tar", ".tar.sha256")):
        print(name, files[name])' "$1"
}

# A bundle published file by file and pinned to one versioned build: the build's SHA256SUMS must have
# the pinned SHA-256, and each file the one listed there. A copy of that build is kept without asking
# the network, and a moved pin downloads only the files that differ.
fetch_pinned_files() {
  local tag="$1" list="$2" dest="${ROOT_DIR}/web/public/$3" digest="$4"
  if [[ -n "${IDENTITY}" ]]; then
    printf '%s %s web/public/%s\n' "${tag}" "${digest}" "$3"
    return 0
  fi
  if [[ -f "${dest}/PIN" && "$(cat "${dest}/PIN")" == "${tag} ${digest}" ]]; then
    return 0
  fi
  local work
  work="$(mktemp -d)"
  if ! download_asset "${tag}" "${list}" "${work}/${list}" 60 "${work}" ||
    ! is_pinned "${tag}/${list}" "${work}/${list}" "${digest}" ||
    ! listed_digests "${work}/${list}" > "${work}/DIGESTS"; then
    echo "Could not read the file list of ${tag}" >&2
    rm -rf -- "${work}"
    return 1
  fi
  printf '%s %s\n' "${tag}" "${digest}" > "${work}/PIN"
  place_files "${tag}" "${dest}" "${work}"
}

# The checksum rolling release `tag` publishes beside its archive `name`.tar, for --live.
live_checksum() {
  local tag="$1" name="$2" work line=""
  work="$(mktemp -d)"
  if ! download_asset "${tag}" "${name}.tar.sha256" "${work}/sha256" 60 "${work}" ||
    ! read -r line < "${work}/sha256" || [[ ! "${line}" =~ ^[0-9a-f]{64}(\ |$) ]]; then
    echo "Could not read ${tag}/${name}.tar.sha256" >&2
    rm -rf -- "${work}"
    return 1
  fi
  rm -rf -- "${work}"
  printf '%s %s web/public/%s\n' "${tag}" "${line%% *}" "$3"
}

if [[ "${IDENTITY}" == --live ]]; then
  for bundle in "${BUNDLES[@]}"; do
    read -r kind REPOSITORY release dest archive _ <<< "${bundle}"
    case "${kind}" in
      files) fetch_rolling_files "${release}" "${dest}" ;;
      rolling) live_checksum "${release}" "${archive}" "${dest}" ;;
    esac
  done
  exit 0
fi

for bundle in "${BUNDLES[@]}"; do
  read -r kind REPOSITORY release dest archive digest <<< "${bundle}"
  case "${kind}" in
    files) fetch_rolling_files "${release}" "${dest}" ;;
    rolling) fetch_rolling "${release}" "${archive}" "${dest}" ;;
    pinned) fetch_pinned "${release}" "${archive}" "${dest}" "${digest}" ;;
    pinned-files) fetch_pinned_files "${release}" "${archive}" "${dest}" "${digest}" ;;
    *) exit 1 ;;
  esac
done
