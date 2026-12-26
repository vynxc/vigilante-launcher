#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
workspace_root="$(cd "$root/../.." && pwd)"
cd "$workspace_root"

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  cargo build --release -p vigilante-launcher
fi

prefix="${PREFIX:-$HOME/.local}"
bindir="$prefix/bin"
appdir="$prefix/share/applications"
icondir="$prefix/share/icons/hicolor/scalable/apps"

install -Dm755 "$workspace_root/target/release/vigilante-launcher" "$bindir/vigilante-launcher"
install -Dm644 "$root/assets/vigilante-launcher.svg" "$icondir/vigilante-launcher.svg"
install -Dm644 "$root/assets/vigilante-launcher.desktop" "$appdir/vigilante-launcher.desktop"

# Bundle the DepotDownloaderMod sidecar (Linux x64, .NET 10+ runtime required).
if [[ -d "$root/vendor/depotdownloader" ]]; then
  tool_dir="$prefix/share/vigilante-launcher/depotdownloader"
  mkdir -p "$tool_dir"
  cp -r "$root/vendor/depotdownloader/." "$tool_dir/"
  chmod 755 "$tool_dir/DepotDownloaderMod" 2>/dev/null || true
fi

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$appdir" >/dev/null 2>&1 || true
fi
if command -v xdg-mime >/dev/null 2>&1; then
  xdg-mime default vigilante-launcher.desktop x-scheme-handler/vigilante-launcher >/dev/null 2>&1 || true
fi

echo "Installed Vigilante Launcher to $bindir/vigilante-launcher"
echo "Desktop entry: $appdir/vigilante-launcher.desktop"
case ":$PATH:" in
  *":$bindir:"*) ;;
  *) echo "Note: $bindir is not on PATH. Add it or run $bindir/vigilante-launcher directly." ;;
esac
