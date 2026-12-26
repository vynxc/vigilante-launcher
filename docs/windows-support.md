# Windows Support

Status: **implemented and validated on Windows 11 x64**. Windows support ships
in the same Cargo workspace and the same desktop app as the Linux launcher:
there are no placeholder DLLs, and the desktop app embeds the built Windows
runtime binaries.

## Components

| Component | Crate / output | Purpose |
|---|---|---|
| Loader proxy | `crates/freebooter-windows-loader` → `hid.dll` | Loads the real `System32\hid.dll`, forwards all 47 HID exports with bare x64 tail jumps, and only for `steam.exe` starts a worker thread that loads `vigilante_core.dll` from the Steam folder. Fails open if the real HID DLL or core is missing. |
| Steam hook core | `crates/freebooter-windows-core` → `vigilante_core.dll` | Runs on a worker thread (never under loader lock). Resolves Steam patterns, installs client hooks, sweeps SteamStub, watches Lua hot reload, persists depot keys, and applies automatic launch fixes. |
| EOS hook payload | `crates/freebooter-windows-eos` → `vigilante_eos.dll` | Injected into 64-bit game processes. Loads shared version-aware EOS hooks and propagates itself into 64-bit child processes. |
| Shared EOS hooks | `crates/freebooter-eos` | Shared by the Linux injector (`LD_PRELOAD`) and Windows payload. |
| Pure Windows planning/IPC | root crate (`freebooter-core`) `win_launch.rs`, `spacewar.rs`, `win64_patterns.rs`, `windows_support.rs` | Host-testable launch plans, env rewriting, GamesPlayed protobuf rewrite, patterns and Registry helpers. |

The compiled DLLs are vendored in `crates/vigilante-launcher/vendor/freebooter/win64/`
and embedded into `vigilante-launcher.exe` with `include_bytes!`.

## Loader and installer behavior

- The desktop app copies `hid.dll`, `vigilante_core.dll`, and
  `vigilante_eos.dll` into the detected Steam root.
- It refuses to overwrite an existing third-party `hid.dll`, and refuses to
  install when legacy `winmm.dll` or `version.dll` proxies exist in the Steam
  folder.
- Existing own `hid.dll` is backed up before replacement.
- Steam discovers the local `hid.dll` automatically on each start; `steam.exe`
  is never patched.
- Autostart uses the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
  value `VigilanteLauncher` (`"<Steam>\Steam.exe" -silent`). If Steam already
  owns a `Steam` Run entry, no duplicate is added.
- Optional loader diagnostics: set `FREEBOOTER_LOADER_LOG=<path>` to append
  loader attach/core-load lines. `FREEBOOTER_EVENT_LOG` selects the core JSONL
  event log.

## Core hooks and patterns

The core locates `steamclient64.dll` and resolves signatures through
`PatternResolver`:

- embedded signatures in `src/win64_patterns.rs` cover the verified build
  `ab7eded105e9c88bcd7a45fb34fc52a339ac99142725c53265ae98bf49f4d6b5`
  (`11.34.72.15`, 29,459,608 bytes) and selected newer Beta variants;
- cached per-hash TOMLs are read from
  `%LOCALAPPDATA%\steam-freebooter\patterns\steamclient\<sha256>.toml`;
- if missing, the core fetches the hash TOML from the public
  `JYM34/steam-monitor` / `OpenSteam001/steam-monitor` pattern channel and
  caches it.

Resolved hooks (all fail open individually and emit JSONL events):

- `CheckAppOwnership`, `GetSubscribedApps`
- `ConfigStoreGetBinary` / depot decryption key lookup
- `BuildDepotDependency`, `LoadPackage`, `GetPackageInfo` (+ package 0
  extension/license refresh on anonymous package info)
- `SpawnProcess`
- `BBuildAndAsyncSendFrame` / `RecvPkt` for `ContentServerDirectory.GetManifestRequestCode#1`
  and outgoing `CMsgClientGamesPlayed` rewriting. `RecvPkt` supports both the older
  `CNetPacket` field layout (`m_pubData` at `+0x08`) and the newer layout seen in
  Steam build `1797911173` where eight extra bytes precede the fields; it detects
  the layout by checking whether the qword at `+0x08` points to readable memory and
  validates packet ranges with `VirtualQuery` before parsing.
- `CreateProcessW` and `CreateProcessA` for automatic launch fixes

Steam persistence on Windows writes 32-byte depot keys to
`HKCU\SOFTWARE\Valve\Steam\Depots\<id>\DecryptionKey` (`REG_BINARY`) and reads
the Steam root from `HKCU\Software\Valve\Steam\SteamPath`/`InstallPath` with
standard Program Files fallbacks.

## Spacewar (480) behavior

Windows follows the same authoritative semantics as the native Linux core:

1. `CUser::SpawnProcess` receives `CGameID*` in arg 5. When `spacewar_fix` is
   enabled for the real app ID (and the real ID is not already 480), the hook
   rewrites the low 24 bits of `CGameID` from the real app ID to **480**,
   passes `un_app_id = 480` to the original, and stores the real app ID for
   environment/IPC handling. It never rewrites 480 back to a real app ID.
2. `CreateProcessW`/`CreateProcessA` identify the game from the install dir
   (`steamapps/appmanifest_<id>.acf` + `installdir`) or the last spawned app
   ID. The hook builds a Unicode environment block (also handling ANSI input)
   and, when EOS is present, restores `SteamAppId`, `SteamGameId`,
   `SteamOverlayGameId`, and existing `STEAM_COMPAT_APP_ID` to the real app ID.
   `SF_EOS_*` handoff variables are added and `vigilante_eos.dll` is injected
   while the child is temporarily suspended.
3. `BBuildAndAsyncSendFrame` intercepts `CMsgClientGamesPlayed` (eMSGs 715,
   742, 5410) and rewrites matching `GamePlayed.game_id` entries to 480 while
   filling `game_extra_info` with the configured real game name. Unknown
   protobuf fields are preserved; the packet pool is bounded.

The pure planning code (`src/win_launch.rs`) and protobuf rewriter
(`src/spacewar.rs`) are covered by host and Windows-target unit tests.

## EOS compatibility

Automatic EOS handoff requires no config flag: any spawned managed game whose
install/working directory contains `EOSSDK-Win64-Shipping.dll` (preferred) or
`EOSSDK-Win32-Shipping.dll` gets:

- `SF_EPIC_FIX_APP_ID=<real app id>`
- `SF_EOS_HAS_DLL=1`
- `SF_EPIC_FIX=1`
- `SF_EOS_PROXY_LOG=<config dir>\epic_fix\eos-<app id>.log`

`SF_EOS_FORCE_ACCOUNT_PORTAL` and `SF_EOS_CONNECT_ACCOUNT_PORTAL_FALLBACK` are
opt-in only (set both to `1` to enable the Epic Account Portal fallback). By
default, Steam-ticket Connect failures fall back to Device ID login, matching
online-fix-style behavior and leaving valid Steam ExternalAuth logins alone.

`vigilante_eos.dll` is injected only for 64-bit (`Win64`) EOS SDKs. In the
game process it:

- waits for `EOSSDK-Win64-Shipping.dll` to map and hooks exports in memory (no
  fixed-export proxy DLL); unknown layouts fail open;
- handles EOS API version differences for `EOS_Auth_Credentials` API 1–4
  (32/64-bit struct layouts; API 3 and 4 both use the 48-byte 64-bit layout
  with `SystemAuthCredentialsOptions` at 32 and `ExternalType` at 40),
  `EOS_Auth_Login` API 1–3, and `EOS_Connect_Login`/`UserLoginInfo` versions;
- rewrites Steam `EOS_Auth_Login` ExternalAuth credentials to AccountPortal
  for Steam external credential types (`EOS_ECT_STEAM_APP_TICKET=1`,
  `EOS_ECT_STEAM_SESSION_TICKET=18`) using compatible API versions, preserving
  caller buffers;
- falls back from failed Steam-ticket `EOS_Connect_Login` to Device ID login
  (`EOS_Connect_CreateDeviceId` → Device ID `EOS_Connect_Login` →
  `EOS_Connect_CreateUser` when a continuance token is returned), with an
  opt-in AccountPortal `EOS_Auth_Login` → `EOS_Auth_CopyIdToken` → Epic ID
  token Connect fallback only when explicitly enabled;
- drives fallback work on `EOS_Platform_Tick` with timeouts, restores the
  game's original `ClientData`, and suppresses stale late callbacks after a
  timeout so the game callback is delivered once;
- suppresses `EOS_IntegratedPlatformOptionsContainer_Add` and
  `EOS_IntegratedPlatform_SetUserLoginStatus` with `EOS_Success`, clears the
  integrated-platform container in `EOS_Platform_Create` (API ≥ 12), and clears
  lobby/session presence flags compatible with LumaCore-style online
  compatibility;
- supports native Linux EOS SDKs as well as Windows EOS DLLs: on Linux it
  resolves exports from the loaded `libEOSSDK-Linux-Shipping.so` via `dlopen`/
  `dlsym` and uses the System V x86-64 ABI through shared `extern "system"`
  hook functions;
- also hooks `CreateProcessW`/`CreateProcessA`/`CreateProcessAsUserW`/
  `CreateProcessAsUserA` and propagates itself into 64-bit child processes
  (matching launcher/online-fix wrappers). Injection resolves
  `kernel32!LoadLibraryW` via `GetProcAddress` so the remote thread starts at a
  valid address in the target process.

## Build (cross-compiling from Linux)

```bash
rustup target add x86_64-pc-windows-gnu   # if not already installed
cargo build --release --target x86_64-pc-windows-gnu \
  -p freebooter-windows-loader \
  -p freebooter-windows-core \
  -p freebooter-windows-eos
cp target/x86_64-pc-windows-gnu/release/freebooter_hid.dll   crates/vigilante-launcher/vendor/freebooter/win64/hid.dll
cp target/x86_64-pc-windows-gnu/release/vigilante_core.dll   crates/vigilante-launcher/vendor/freebooter/win64/vigilante_core.dll
cp target/x86_64-pc-windows-gnu/release/vigilante_eos.dll    crates/vigilante-launcher/vendor/freebooter/win64/vigilante_eos.dll
cargo build --release --target x86_64-pc-windows-gnu -p vigilante-launcher
```

`gpui-pre-windows` is patched in `crates/vendor/gpui-pre-windows` so Windows
release builds embed shaders and compile HLSL at runtime with `D3DCompile`,
avoiding the need for Windows SDK `fxc.exe` on the Linux build host.

## Validation performed

Host / CI-style:

- `cargo test --workspace` passes (Linux) with additional tests for EOS layout
  API 1–4, AccountPortal rewrite rules, Device ID/AccountPortal callback state
  machines and timeout suppression, Spacewar planning/direction, GamesPlayed
  protobuf rewriting, and Windows env case-insensitivity.
- Cross-compiled `freebooter-core` unit tests pass under Windows 11 except the
  Linux-only Proton compat-file test (gated to `not(windows)`).

Wine (x86_64):

- `vigilante_eos.dll` hooks installed against official EOS SDK `1.17.1.3`,
  `1.19.1.2`, and Fortnite `1.20.4410.0`; synthetic `EOS_ProductUserId` hooks
  and suppressed `EOS_IntegratedPlatformOptionsContainer_Add` verified.

Windows 11 x64 VM (fresh overlay; original VM disk untouched):

- EOS hooks installed on real Windows against the same three EOS SDK DLLs
  (`1.17.1.3`, `1.19.1.2`, `1.20.4410.0`), including `EOS_IntegratedPlatform*`
  and lobby hooks; synthetic ProductUserId behavior verified.
- EOS payload propagation verified into child processes through both
  `CreateProcessA` and `CreateProcessW`.
- `hid.dll` proxy forwarding verified (real `HidD_GetHidGuid` +
  `FreebooterLoaderVersion`), and a dummy `steam.exe` loading `hid.dll`
  confirmed `vigilante_core.dll` loads from the loader directory.
- With the real verified Windows `steamclient64.dll`
  (`ab7eded...`) and matching `tier0_s64.dll`/`vstdlib_s64.dll` loaded in a
  Steam-named harness: all 9 core hooks resolved and installed (`SpawnProcess`,
  `CheckAppOwnership`, `GetSubscribedApps`, depot/package hooks, packet hooks,
  `CreateProcessW`, `CreateProcessA`). A dummy managed game launch through both
  `CreateProcessW` and `CreateProcessA` received rewritten identity env
  (`SteamAppId`/`SteamGameId`/`SteamOverlayGameId`/`STEAM_COMPAT_APP_ID` =
  real app ID 4704690), the `SF_EOS_*` handoff variables, and `vigilante_eos.dll`
  was injected into the child (`eos_loaded=1`, child exit 0).
- `vigilante-launcher.exe` Windows build ran its CLI on Windows 11: `help`,
  `steam`, `freebooter status`, `freebooter install-bundled` (wrote all three
  DLLs + Registry Run autostart + config/version marker), `freebooter flag`
  for `spacewar_fix`/`epic_fix`, and third-party `hid.dll` conflict refusal
  without overwriting the existing file.
- Live Steam validation (2026-12-26) on Windows 11 x64 against Steam client
  `1797911173` (`steamclient64.dll` SHA-256
  `86733271337f4da121be79dbf1112373ffe1dc96484e4f5d8882f4bdafe0a8b1`,
  30,040,064 bytes): installed the embedded runtime with
  `vigilante-launcher.exe freebooter install-bundled`, started Steam with the
  real cached account token, and verified `steamui_login.txt` reached
  `SetLoginState: Success`. The loader confirmed `real_hid_loaded=true`, loaded
  `vigilante_core.dll`, the per-hash online pattern TOML resolved all 9 hooks
  (`freebooter_windows_hooks_installed`, `installed=9`), and the live
  `GetSubscribedApps` hook observed all 402 subscribed apps on the signed-in
  account. No new crash dump was produced after the `RecvPkt` layout
  normalization fix.

Known limits:

- A heavily packed third-party “EOS Auth Wrapper” DLL (`Escape the Backrooms`
  `1.0.2.3`) could not be exercised under Wine because its loader blocks before
  hook installation; other SDK builds above validate the hook path on real
  Windows.
- The Steam friends UI and an actual multiplayer game session were not
  exercised; hook resolution, live login, launch env/injection and packet
  rewriting are covered by the live validation, harness, and unit tests above.

## Signature reference

The verified primary signature table lives in
[`src/win64_patterns.rs`](../src/win64_patterns.rs). The 2026-12-16 Windows
build `1797451042` (`steamclient64.dll` SHA-256 `ab7eded...`) is the embedded
fallback target; pattern resolution always scans by signature at runtime and
only uses RVAs as tie-breakers for an exact hash match. For other Steam builds
the pattern cache/channel supplies per-hash signatures instead of hardcoded
RVAs, and the 2026-12-21 client build `1797911173` (`8673327...`) was validated
through that path during live Steam login.
