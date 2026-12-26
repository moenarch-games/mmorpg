#!/usr/bin/env bash
# Prints what CI's validation reads that is not in the repository, one line each: the published
# checksum of every bundle without a pin (scripts/fetch-bundles.sh --live) and the current releases
# of the tools CI installs without a version. The merge queue takes a pull request's result only
# while these are the same. Fails when one cannot be read; the queue then validates in full.
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CURL=(curl --proto '=https' --tlsv1.2 -fsS --retry 3 --retry-delay 2 --retry-connrefused --max-time 30)

"${ROOT_DIR}/scripts/fetch-bundles.sh" --live

# rust-toolchain.toml names a channel; its manifest's checksum changes with every release.
channel="$(sed -n 's/^channel = "\([A-Za-z0-9._-]*\)"$/\1/p' "${ROOT_DIR}/rust-toolchain.toml")"
rust="$("${CURL[@]}" "https://static.rust-lang.org/dist/channel-rust-${channel}.toml.sha256")"
[[ "${rust}" =~ ^[0-9a-f]{64}\  ]] || { echo "Unexpected Rust ${channel} checksum: ${rust}" >&2; exit 1; }
echo "rust ${channel} ${rust%% *}"

# The latest releases scripts/ci-install-bun.sh and scripts/ci-install-nextest.sh install, by the
# address their "latest" links lead to.
latest() {
  local tool="$1" url="$2" pattern="$3" target
  target="$("${CURL[@]}" -o /dev/null -w '%{redirect_url}' "${url}")"
  [[ "${target}" =~ ${pattern} ]] || { echo "Unexpected latest ${tool} release: ${target}" >&2; return 1; }
  echo "${tool} ${BASH_REMATCH[0]}"
}
latest bun https://github.com/oven-sh/bun/releases/latest 'bun-v[0-9][0-9A-Za-z.-]*$'
latest nextest https://get.nexte.st/latest/linux 'cargo-nextest-[0-9]+\.[0-9]+\.[0-9]+'
