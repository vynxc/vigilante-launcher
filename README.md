# Vigilante Launcher

Native Rust Steam library manager and Linux Steam client hooks, in one Cargo
workspace (`vynxc/vigilante-launcher`). Built from the former LuaTools Linux
app, steam-freebooter core, and steamstub-drm work.

## Crates

- `crates/vigilante-launcher` — **Vigilante Launcher** desktop app (GPUI `gpui-kit 0.7.1`)
  and CLI. Library/Game/Discover/Downloads/Fixes/Sources/Settings UI, local
  metadata/media cache, local Steam Cloud saves, SteamStub removal, loader
  setup, desktop/autostart integration.
- `.` (`freebooter-core`) — runtime index, Lua/manifest parsing, depot/key
  persistence, local Steam Cloud RPC backend, launch-fix planning, app unlock.
- `crates/freebooter-injector` — Linux preload/audit injector (x86_64 SteamRT3 +
  legacy i686) with Steam ownership/depot/cloud hooks, automatic Spacewar/EOS
  launch fixes, version-aware EOS native hooks, and crash-loop protection.
- `crates/freebooter-eos` — shared version-aware EOS SDK in-memory hooks used by
  both Linux (`LD_PRELOAD`) and the Windows game payload.
- `crates/freebooter-windows-loader` / `freebooter-windows-core` /
  `freebooter-windows-eos` — Windows `hid.dll` proxy loader, Steam hook core
  (`vigilante_core.dll`), and EOS game payload (`vigilante_eos.dll`). Their
  built DLLs are embedded in the Windows desktop app.
- `crates/steamstub-drm` — SteamStub v3 unpacking crate.

The old in-Steam CEF UI (store/settings panel, remote-debugging port 8080) has
been removed completely. All status and controls live in the desktop app.

## Build

```bash
# Linux desktop dependencies for GPUI:
# libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libx11-xcb-dev
# libwayland-dev libudev-dev libfontconfig-dev libfreetype-dev

cargo build --release -p vigilante-launcher
cargo build --release --target x86_64-unknown-linux-gnu -p freebooter-injector

# install app + bundled injector wrapper/desktop/autostart
./crates/vigilante-launcher/scripts/install.sh
```

The injector binary is embedded by `crates/vigilante-launcher/src/freebooter.rs` from
`crates/vigilante-launcher/vendor/freebooter/lib64/libfreebooter_injector.so`; rebuild the
injector and copy the resulting `.so` there before building the app. Bump
`BUNDLED_VERSION` in `freebooter.rs` when shipping an updated injector so the
launcher offers/reinstalls the bundled runtime.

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
- **Automatic launch fixes**: the injector hooks `CUser::SpawnProcess` to rewrite
  the launch `CGameID` to Spacewar (480) for both native Linux and Proton games,
  then rewrites Proton compatdata/identity env as needed. EOS is detected
  automatically for Windows EOS DLLs under Proton and for native
  `libEOSSDK-Linux-Shipping.so` libraries; hooks are applied in-memory.
  `force_offline` semantics remain config-compatible.
- **EOS version handling**: native EOS hooks dispatch on the caller's
  `ApiVersion`, use pointer-width-correct layout helpers, validate supported
  API versions, and pass through unknown versions instead of corrupting memory.
- **Update-resilient hook resolution**: Linux app hooks resolve dynamically via
  Itanium RTTI/vtables and `IClient*Map` wrapper method-name decoding, with
  short wildcarded/call-site signatures as fallbacks, executable-only unique
  matching, and detailed resolution strategies in the event log. There are no
  hand-maintained module RVAs in the Linux app-hook path. Verify a client build
  with `cargo run --bin freebooterctl -- verify-linux-hooks <steamclient.so>`.
  See [`docs/signature-research.md`](docs/signature-research.md) for the full
  investigation, verified offsets, and the future-update playbook.
- **Self-update resilience**: preload is re-applied on Steam's own
  `steamrt64/steam` re-exec so post-update relaunches stay patched.

## Windows support

Windows x64 support is implemented and validated on Windows 11:

- `hid.dll` proxy loader in the Steam folder forwards all 47 HID exports to the
  real System32 DLL and loads `vigilante_core.dll` only inside `steam.exe`;
  installers refuse to clobber third-party `hid.dll`/`winmm.dll`/`version.dll`.
- `vigilante_core.dll` installs Steam ownership/depot/package/packet hooks using
  runtime signature resolution (embedded verified patterns plus cached/online
  `steam-monitor` TOMLs), with Registry depot-key persistence, Lua hot reload,
  SteamStub sweeps, and crash-loop protection.
- Spacewar `spacewar_fix` rewrites `CGameID` real app ID → 480 in
  `CUser::SpawnProcess`, preserves the real ID for Steam identity env and name
  reporting, and rewrites outgoing `CMsgClientGamesPlayed` entries.
- Automatic EOS handoff detects `EOSSDK-Win64-Shipping.dll`, sets `SF_EOS_*`
  variables, rewrites identity env in `CreateProcessW`/`CreateProcessA`, and
  injects `vigilante_eos.dll` into the game and its 64-bit children. EOS hooks
  handle API-versioned auth structs, AccountPortal/Device ID login fallbacks,
  lobby presence flags, and platform-option suppression.
- Windows autostart uses the per-user Registry Run value and preserves existing
  Steam Run entries. Desktop paths use `%APPDATA%`/`%LOCALAPPDATA%`.

See [`docs/windows-support.md`](docs/windows-support.md) for architecture,
build steps, exact Spacewar/EOS semantics, and the Windows 11/Wine validation
matrix.

### Building the Windows runtime

```bash
cargo build --release --target x86_64-pc-windows-gnu \
  -p freebooter-windows-loader -p freebooter-windows-core -p freebooter-windows-eos
cp target/x86_64-pc-windows-gnu/release/freebooter_hid.dll crates/vigilante-launcher/vendor/freebooter/win64/hid.dll
cp target/x86_64-pc-windows-gnu/release/vigilante_core.dll crates/vigilante-launcher/vendor/freebooter/win64/vigilante_core.dll
cp target/x86_64-pc-windows-gnu/release/vigilante_eos.dll crates/vigilante-launcher/vendor/freebooter/win64/vigilante_eos.dll
cargo build --release --target x86_64-pc-windows-gnu -p vigilante-launcher
```

## Desktop app highlights

- Branding, update checks and About links point to
  [`vynxc/vigilante-launcher`](https://github.com/vynxc/vigilante-launcher);
  LuaTools remains an optional connectable manifest source.
- GitHub authentication supports `VIGILANTE_GITHUB_TOKEN` / `GITHUB_TOKEN` /
  `GH_TOKEN`, a saved token in Settings (validated against `/user`), and the
  `gh auth token` CLI fallback. Tokens are sent only to `api.github.com`.
  `vigilante-launcher github status|token <token>|device|clear` covers CLI use, including
  OAuth Device Flow when `VIGILANTE_GITHUB_CLIENT_ID` is configured.
- Richer Steam appdetails metadata (detailed descriptions, publishers,
  categories, languages, website, price/discount, recommendations) is cached
  and shown on the game overview.
- Built-in manifest providers beyond LuaTools/Hubcap and user ExtraSources:
  **Ryuu** (`generator.ryuu.lol`, public), **Walftech** (`walftech.com` public
  DB proxy), **DepotBox** (`depotbox.lol` REST API with `X-API-Key`), and
  **SteamTools API / LuaVault** through the signed `manilua.steamtools.app`
  desktop proxy. Configure keys/sessions from Settings or the CLI:
  `vigilante-launcher providers status|ryuu <key>|depotbox <key>|steamtools <token>|steamtools-pair|clear`.
  `steamtools-pair` starts a Discord login-code pairing flow in the terminal.
- Fixes aggregate LuaTools' API with public **Ryuu** (`files/fixes.json`) and
  **SkyFix** (`skyflarefox/fix` GitHub release assets) archives; provider fixes
  download directly and apply through the same backup/revert-safe extractor.
- Hot reload is crash/race safe: installer and vault/editor writes replace live
  `.lua` and `.manifest` files via atomic temp-file rename (and replace
  previously truncated manifests instead of skipping them). The injector
  defers a zero-byte observation once, retries transient parse failures, and
  keeps retrying files that failed to parse instead of dropping them.
- Release builds use `opt-level = "s"`, thin LTO, single codegen unit,
  `strip = "symbols"` and `panic = "abort"`; the bundled Linux injector is
  stripped before embedding. This reduced the Linux release binary to ~40 MB
  and the Windows release app to ~45 MB.

## Configuration

`~/.config/steam-freebooter/config.yaml` and `~/.config/steam-freebooter/lua/`
remain compatible with the previous freebooter/LuaTools layout. Provider keys
are environment-only or local config; never commit `.env` files.

## License and attribution

AGPL-3.0-or-later (see `LICENSE`). Fonts (Red Hat Text/Mono) are SIL OFL 1.1
(see `crates/vigilante-launcher/licenses/OFL-1.1.txt`). DepotDownloaderMod remains under
its own license in `crates/vigilante-launcher/vendor/depotdownloader/`.
