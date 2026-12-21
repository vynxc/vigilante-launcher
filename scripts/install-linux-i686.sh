#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

data_dir="${FREEBOOTER_DATA_DIR:-$HOME/.local/share/steam-freebooter}"
apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
stock_desktop="${FREEBOOTER_STEAM_DESKTOP:-/usr/share/applications/steam.desktop}"
desktop="$apps_dir/steam.desktop"
preload64="$data_dir/lib64/libfreebooter_injector.so"
preload32="$data_dir/lib32/libfreebooter_injector.so"
launcher="$data_dir/bin/freebooter-steam"

# SteamRT3 (current default, 64-bit client) + legacy ubuntu12_32 client.
cargo build --release --target x86_64-unknown-linux-gnu -p freebooter-injector
install -Dm755 \
  "$root/target/x86_64-unknown-linux-gnu/release/libfreebooter_injector.so" \
  "$preload64"

if rustup target list --installed 2>/dev/null | grep -qx 'i686-unknown-linux-gnu'; then
  cargo build --release --target i686-unknown-linux-gnu -p freebooter-injector
  install -Dm755 \
    "$root/target/i686-unknown-linux-gnu/release/libfreebooter_injector.so" \
    "$preload32"
else
  echo "warning: i686-unknown-linux-gnu target not installed; skipping 32-bit legacy injector" >&2
fi

install -d "$data_dir/bin"
cat > "$launcher" <<LAUNCHER_EOF
#!/usr/bin/env bash
set -euo pipefail

data_dir="$data_dir"
preload64="$preload64"
preload32="$preload32"
if [[ -n "\${FREEBOOTER_STEAM_BIN:-}" ]]; then
  steam_bin="\$FREEBOOTER_STEAM_BIN"
elif [[ -x "\$HOME/.local/share/Steam/steam.sh" ]]; then
  steam_bin="\$HOME/.local/share/Steam/steam.sh"
elif [[ -x "\$HOME/.steam/steam/steam.sh" ]]; then
  steam_bin="\$HOME/.steam/steam/steam.sh"
else
  steam_bin="/usr/bin/steam"
fi

export FREEBOOTER_EVENT_LOG="\${FREEBOOTER_EVENT_LOG:-\${XDG_STATE_HOME:-\$HOME/.local/state}/steam-freebooter/events.jsonl}"
export SF_INJECTOR_PRELOAD_64="\$preload64"
export SF_INJECTOR_PRELOAD_32="\$preload32"

steam_root=""
if [[ "\$steam_bin" == *.sh && -f "\$steam_bin" ]]; then
  steam_root="\$(cd "\$(dirname "\$steam_bin")" && pwd -P)"
fi
if [[ -n "\$steam_root" && -x "\$steam_root/steamrt64/steam" && ! -e "\$steam_root/.steam-disable-steamrt64-client" ]]; then
  # Current SteamRT3 client runs inside pressure-vessel; preload the 64-bit
  # injector for the wrapper chain and let the injector re-apply it to the
  # pv-run.sh container launcher.
  export LD_PRELOAD="\$preload64"
else
  export DEBUGGER=env
  export DEBUGGER_ARGS="LD_PRELOAD=\$preload32"
fi
exec "\$steam_bin" "\$@"
LAUNCHER_EOF
chmod 755 "$launcher"

if [[ ! -f "$stock_desktop" ]]; then
  echo "error: steam desktop entry not found: $stock_desktop" >&2
  exit 1
fi

mkdir -p "$apps_dir"
tmp="$(mktemp)"
awk -v preload="$preload32" '
  /^Exec=/ {
    cmd = substr($0, 6)
    gsub(/^env LD_PRELOAD="[^"]+" /, "", cmd)
    gsub(/^env LD_PRELOAD=[^ ]+ /, "", cmd)
    sub(/^\/usr\/bin\/steam/, "'"$launcher"'", cmd)
    print "Exec=" cmd
    next
  }
  { print }
' "$stock_desktop" > "$tmp"
install -m644 "$tmp" "$desktop"
rm -f "$tmp"

echo "installed $preload64"
[[ -f "$preload32" ]] && echo "installed $preload32"
echo "installed $launcher"
echo "updated $desktop"
