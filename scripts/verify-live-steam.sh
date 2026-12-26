#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lib="$root/target/i686-unknown-linux-gnu/release/libfreebooter_injector.so"
log="${1:-}"

[[ -f "$lib" ]] || {
  echo "missing injector: $lib" >&2
  echo "run: cargo build --release --target i686-unknown-linux-gnu -p freebooter-injector" >&2
  exit 1
}

cargo build --bin freebooterctl >/dev/null

file "$lib"
readelf -h "$lib" | grep -E 'Class:|Machine:'
file "$lib" | grep -q 'ELF 32-bit'

pid="$(pgrep -xo steam || true)"
[[ -n "$pid" ]] || {
  echo "steam is not running" >&2
  exit 1
}

exe="$(readlink -f "/proc/$pid/exe")"
echo "steam_pid=$pid"
echo "steam_exe=$exe"
file "$exe"
[[ "$exe" == */ubuntu12_32/steam ]]
file "$exe" | grep -q 'ELF 32-bit'

inode="$(stat -Lc '%i' "$lib")"
if ! awk -v lib="$lib" -v inode="$inode" '$0 ~ lib && $5 == inode { found=1; print } END { exit !found }' "/proc/$pid/maps"; then
  echo "injector_not_mapped=$lib" >&2
  echo "start a fresh Steam process with:" >&2
  echo "  FREEBOOTER_EVENT_LOG=/tmp/freebooter-steam-preload.jsonl LD_PRELOAD=\"$lib\" /home/vynxc/.local/share/Steam/steam.sh -srt-logger-opened" >&2
  exit 1
fi

"$root/target/debug/freebooterctl" steam-probe

if [[ -n "$log" ]]; then
  "$root/target/debug/freebooterctl" verify-event-log "$log"
fi
