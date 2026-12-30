#!/usr/bin/env bash
set -euo pipefail

# Always launch the desktop app from the current source tree:
# build first (Cargo skips work when nothing changed), then start the binary.
cd "$(dirname "$(readlink -f "$0")")/../desktop"
export PATH="$HOME/.cargo/bin:$PATH"

log="${XDG_CACHE_HOME:-$HOME/.cache}/crow-browser-dev-build.log"
mkdir -p "$(dirname "$log")"

if ! cargo build >"$log" 2>&1; then
  notify-send "Crow (Dev)" "Dev build failed. See $log" 2>/dev/null || true
  exit 1
fi

exec ./target/debug/crow-browser "$@"
