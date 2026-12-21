#!/usr/bin/env bash
# Host Battle Royale arena matches on this computer for friends on other networks (#1418).
# Each match becomes a moenarch.com lobby; open the printed address to make its invite link.
# Players join over WebRTC (direct first, TURN relay as fallback); no router port is opened.
set -euo pipefail
ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT_DIR
readonly MODE_ROOT="${BATTLE_ROYALE_ROOT:-$ROOT_DIR/../battle-royale}"
readonly TLS_DIR="$ROOT_DIR/target/dev-tls"
if [[ ! -f "$MODE_ROOT/crates/battle-royale-game-server/Cargo.toml" ]]; then
  printf '%s\n' 'Set BATTLE_ROYALE_ROOT to the compatible battle-royale checkout documented in docs/BATTLE_ROYALE.md.' >&2
  exit 1
fi
# The WebTransport listener stays on loopback in invite mode, but the host still needs a certificate.
# shellcheck source-path=SCRIPTDIR source=lib/dev-tls.sh
source "$ROOT_DIR/scripts/lib/dev-tls.sh"
ensure_dev_certificate "$TLS_DIR"
# shellcheck source-path=SCRIPTDIR source=lib/arena-host.sh
source "$ROOT_DIR/scripts/lib/arena-host.sh"
host_binary=$(build_arena_host "$MODE_ROOT" --release)
readonly host_binary
bun "$ROOT_DIR/web/scripts/arena-wire.ts" pages "$host_binary"
# Match IDs use present-timeline combat unless explicitly suffixed with :rewind for diagnostics.
exec env -u BATTLE_ROYALE_RECOVERY_DIR BATTLE_ROYALE_INVITE=1 \
  BATTLE_ROYALE_CERT_PEM="$TLS_DIR/cert.pem" BATTLE_ROYALE_KEY_PEM="$TLS_DIR/key.pem" \
  BATTLE_ROYALE_MATCH_IDS="${BATTLE_ROYALE_MATCH_IDS:-1,2}" \
  BATTLE_ROYALE_PORT="${MMORPG_DEV_TRANSPORT_PORT:-4433}" BATTLE_ROYALE_STATUS_PORT="${MMORPG_DEV_STATUS_PORT:-8080}" \
  "$host_binary"
