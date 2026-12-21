# Vigilante Launcher

Native Rust Steam library manager and Linux Steam client hooks, in one Cargo
workspace (`vynxc/vigilante-launcher`). Built from the former LuaTools Linux
app, steam-freebooter core, and steamstub-drm work.

## Crates

- `crates/luatools` — **Vigilante Launcher** desktop app (GPUI `gpui-kit 0.7.1`)
  and CLI. Library/Game/Discover/Downloads/Fixes/Sources/Settings UI, local
  metadata/media cache, local Steam Cloud saves, SteamStub removal, loader
  setup, desktop/autostart integration.
- `.` (`freebooter-core`) — runtime index, Lua/manifest parsing, depot/key
  persistence, local Steam Cloud RPC backend, launch-fix planning, app unlock.
- `crates/freebooter-injector` — Linux preload/audit injector (x86_64 SteamRT3 +
  legacy i686) with Steam ownership/depot/cloud hooks, automatic Spacewar/EOS
  launch fixes, version-aware EOS native hooks, and crash-loop protection.
- `crates/steamstub-drm` — SteamStub v3 unpacking crate.

The old in-Steam CEF UI (store/settings panel, remote-debugging port 8080) has
been removed completely. All status and controls live in the desktop app.

## Build

```bash
# Linux desktop dependencies for GPUI:
# libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libx11-xcb-dev
# libwayland-dev libudev-dev libfontconfig-dev libfreetype-dev

cargo build --release -p luatools
cargo build --release --target x86_64-unknown-linux-gnu -p freebooter-injector

# install app + bundled injector wrapper/desktop/autostart
./crates/luatools/scripts/install.sh
```

The injector binary is embedded by `crates/luatools/src/freebooter.rs` from
`crates/luatools/vendor/freebooter/lib64/libfreebooter_injector.so`; rebuild the
injector and copy the resulting `.so` there before building the app.

## Safety and Linux integration

- **No in-Steam UI/CEF**: injector never writes `.cef-enable-remote-debugging`
  markers and never enables a steamwebhelper debugging port. Existing legacy
  markers/port files are cleaned up.
- **Desktop/autostart**: `desktop-file-edit` + `desktop-file-validate` are used
  to edit/validate `.desktop` files atomically. Existing user overrides and
  third-party wrapper chains are preserved. An XDG autostart entry is created at
  `~/.config/autostart/steam.desktop`.
- **SteamOS / Steam Deck safety**: only user home paths are touched. The GUI
  exits shortly after Steam stops running so it cannot keep mutating Steam state
  in the background. The injector has a persistent crash-loop guard under
  `~/.local/state/steam-freebooter/` and fails open (skips hooks) after repeated
  rapid restarts.
- **Automatic launch fixes**: the injector detects EOSSDK DLLs in the game
  install/working directory and applies EOS hooks automatically; Spacewar
  compatdata/identity rewrites are applied automatically when a launch is
  resolved to a managed app. `force_offline` semantics remain config-compatible.
- **EOS version handling**: native EOS hooks dispatch on the caller's
  `ApiVersion`, use pointer-width-correct layout helpers, validate supported
  API versions, and pass through unknown versions instead of corrupting memory.
- **Self-update resilience**: preload is re-applied on Steam's own
  `steamrt64/steam` re-exec so post-update relaunches stay patched.

## Windows support research

Windows x64 support is researched and implementation-ready: loader design
(`hid.dll` proxy), current `steamclient64.dll` 11.34.72.15 verified signatures,
VFT indices, portability checklist, EOS strategy, and phased plan are in
[`docs/windows-support.md`](docs/windows-support.md) with code constants in
`crates/freebooter-injector/src/win64_patterns.rs`.

## Configuration

`~/.config/steam-freebooter/config.yaml` and `~/.config/steam-freebooter/lua/`
remain compatible with the previous freebooter/LuaTools layout. Provider keys
are environment-only or local config; never commit `.env` files.

## License and attribution

AGPL-3.0-or-later (see `LICENSE`). Fonts (Red Hat Text/Mono) are SIL OFL 1.1
(see `crates/luatools/licenses/OFL-1.1.txt`). DepotDownloaderMod remains under
its own license in `crates/luatools/vendor/depotdownloader/`.
