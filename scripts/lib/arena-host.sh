# shellcheck shell=bash
# Select the executable Cargo built, including when a custom target directory is configured.
build_arena_host() {
  local mode_root=$1
  shift
  cargo build --manifest-path "$mode_root/Cargo.toml" --locked "$@" \
    -p battle-royale-game-server --bin battle-royale-host --message-format=json-render-diagnostics |
    python3 -c '
import json, sys
paths = [event["executable"] for event in map(json.loads, sys.stdin)
         if event["reason"] == "compiler-artifact" and event["target"]["name"] == "battle-royale-host"
         and event["executable"]]
if len(paths) != 1:
    sys.exit("Expected one battle-royale-host executable from Cargo")
print(paths[0])'
}
