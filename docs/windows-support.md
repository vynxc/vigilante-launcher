# Windows Support Research

Status: **research complete, implementation-ready**. No Windows build/runtime
has been shipped yet and no Windows host was available for live testing; the
signatures below were verified against the current Windows `steamclient64.dll`
that ships with the Linux Steam install.

## Target binary

| Property | Value |
|---|---|
| File | `steamclient64.dll` (PE32+ x86-64 DLL) |
| Preferred image base | `0x138000000` |
| FileVersion | `11.34.72.15` |
| Timestamp / build date | `2026-12-16` |
| SizeOfImage | `0x1ca5000` (29,459,608 bytes on disk) |
| Local copy used | `/home/vynxc/.local/share/Steam/steamclient64.dll` |

The 32-bit `steamclient.dll` (`2026-12-16`, 23 MB) is also present locally for
future x86 client/game parity, but first shipping target is Windows 10/11 x64
with `steamclient64.dll`.

### Verification done for this pass

- Downloaded the official Windows installer from
  `https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe`
  (SHA-256 `7d3654531c32d941b8cae81c4137fc542172bfa9635f169cb392f245a0a12bcb`,
  2,380,800 bytes; matches the published Steam CDN/winget manifest hash).
- Installed it in an isolated Windows 10/11 x64 VM (cloned overlay on the
  existing KVM/libvirt VM; original VM disk untouched), launched Steam, and let
  the Windows client update to build `1797451042`.
- The resulting Windows `steamclient64.dll` SHA-256 is
  `ab7eded105e9c88bcd7a45fb34fc52a339ac99142725c53265ae98bf49f4d6b5`
  (29,459,608 bytes), **identical** to the local Windows DLL used for signature
  derivation and to the public `steam-monitor` pattern entry
  `steamclient/ab7eded105e9c88bcd7a45fb34fc52a339ac99142725c53265ae98bf49f4d6b5.toml`.
- Found and cross-checked the public pattern channel
  [`JYM34/steam-monitor`](https://github.com/JYM34/steam-monitor) branch
  `pattern` (also consumed by
  [`OpenSteam001/OpenSteamTool`](https://github.com/OpenSteam001/OpenSteamTool)).
  Its current-build pattern set provides the remaining depot/package/callback
  patterns, all verified unique against the VM/local DLL.
- Steam client build `1797451042` is the Beta channel build from
  `2026-12-16 19:57:22 UTC`; the pattern channel also contains later Beta
  builds (e.g. `1797808375`, 2026-12-20). Signatures are largely stable across
  these builds; RVAs shift and a few field-offset bytes change (for example
  `MarkLicenseAsChanged` changed `83 B9 2C 24...` to `83 B9 5C 24...`), so the
  Windows injector should resolve patterns by signature at runtime and keep
  per-pattern fallbacks, never hardcode RVAs.

## 1. Injection / loader design

From the existing `steam-tools` research (`vynxc/steam-tools`, `research.md` and
`steamforge/src/loader/`) plus the current client behavior:

- **Loader = `hid.dll` proxy in the Steam directory.**
  - Steam loads a local `hid.dll` before the System32 copy.
  - `version.dll` proxy caused Steam not to start and should not be used.
  - `winmm.dll` is used by the legacy LuaTools Windows LuaLoader; detect it and
    avoid/clobber conflicts.
- **Recommended loader behavior:**
  1. Only act when the host process image is `steam.exe`.
  2. Load the real `C:\Windows\System32\hid.dll` with `LoadLibraryW`.
  3. Resolve all 47 HID exports via `GetProcAddress`; forward each export with
     a bare x64 tail jump (`jmp qword ptr [table + N*8]`) so stack/register
     state is untouched. On Linux we can build this with mingw/`global_asm!`
     or C+`.S` in `build.rs`; no MASM availability needed. Export the 47 names
     via a `.def` file (same list as `steam-tools/steamforge/src/loader/version.def`).
  4. Load `vigilante-core.dll` (or `freebooter-core.dll`) from the same folder.
  5. On `DLL_PROCESS_DETACH`, unload the real `hid.dll`.
- **Core DLL initialization:**
  - `DllMain(DLL_PROCESS_ATTACH)` must only call `DisableThreadLibraryCalls` and
    create a worker thread with `CreateThread`; do not use `std::thread` in
    `DllMain` (loader-lock deadlock).
  - Worker thread waits for Steam to initialize, then uses
    `LdrRegisterDllNotification` from `ntdll.dll` to detect
    `steamclient64.dll` loading, plus `GetModuleHandleW` in case it is already
    loaded.
  - Avoid static-init-heavy libraries / logging at DLL load time; open log file
    lazily under `%LOCALAPPDATA%\steam-freebooter\logs\`.
- **Installer behavior:**
  - Copy loader and core DLL into the Steam root (usually
    `C:\Program Files (x86)\Steam`; may need UAC elevation). Back up any
    existing `hid.dll`/`vigilante-core.dll`.
  - Detect legacy/other proxies (`winmm.dll`, `version.dll`, existing `hid.dll`
    not ours) and refuse/report rather than silently chaining.
  - Fail open: if the core DLL or signature set is invalid, the loader still
    forwards real `hid.dll` and Steam runs normally.
  - Steam updates may overwrite the loader; the desktop app should detect a
    missing/outdated loader on startup and offer repair. `hid.dll` is loaded by
    every new `steam.exe` start, so Steam self-updates do not need the Linux
    self-exec preload workaround.
- **Steam autostart on Windows:**
  - Add a per-user Registry Run value under
    `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (e.g.
    `VigilanteLauncher` -> `"C:\Program Files (x86)\Steam\steam.exe" -silent`)
    or a Startup-folder shortcut via `IShellLinkW`; use the Registry path for
    reliability and easy validate/backup/uninstall. Do not patch `steam.exe`.
  - Steam's own "Start Steam when my computer starts" setting is separate; avoid
    duplicate launch entries (check existing Run values/shortcuts first).
- **Game process / EOS DLL:** Windows has no `LD_PRELOAD`. For EOS native hooks,
  the Steam core DLL should inject a small EOS hook DLL into launched game
  processes (hook `CreateProcessW` in `steam.exe` or use `CUser::SpawnProcess`
  metadata to identify game PID, then `CreateRemoteThread(LoadLibraryW)` /
  thread-hijack injection), or use a per-game proxy as fallback. Prefer
  injection of the real EOS SDK module in memory because the old
  `sf-eos-proxy` fixed 244-export forwarder list was SDK-version fragile.

## 2. Verified current signatures (`steamclient64.dll` 11.34.72.15)

Defined in code at
[`crates/freebooter-injector/src/win64_patterns.rs`](../crates/freebooter-injector/src/win64_patterns.rs).
All are unique matches unless noted. RVAs are relative to `0x138000000`.

| Function | RVA | Unique | Stolen bytes | Signature |
|---|---:|---|---:|---|
| `CUser::CheckAppOwnership` | `0xac8420` | 1 | 23 (full prologue: 3+3+4+1+1+4+7) | `48 8B C4 89 50 10 48 89 48 08 55 53 48 8D 68 D8 48 81 EC 18 01 00 00` |
| `CUser::GetSubscribedApps` | `0xad0be0` | 1 | 33 (full prologue: 3+4+4+4+4+1+1+1+4+7) | `48 8B C4 44 88 48 20 44 89 40 18 48 89 50 10 48 89 48 08 55 53 56 48 8D 68 A1 48 81 EC A0 00 00 00` |
| `IClientUserMap::GetSubscribedApps` (IPC proxy, optional) | `0x8780b0` | 1 | 29 | `48 89 5C 24 10 55 56 57 41 56 41 57 48 8B EC 48 83 EC 60 41 0F B6 D9 41 8B F8 4C 8B FA 4C 8B F1 45 33 C9 48 8D 4D D0 BA 40 00 00 00 41 B8 20 00 00 00 E8 ?? ?? ?? ?? B2 01 48 8D 4D D0 E8 ?? ?? ?? ?? B2 01` |
| `CUser::SpawnProcess` | `0xae3920` | 1 | 15 (or full 41) | `48 89 5C 24 18 4C 89 4C 24 20 48 89 54 24 10 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 ?? ?? ?? ??` |
| `CSteamEngine::Init` | `0xa79c60` | 1 | 23 | `4C 8B DC 49 89 73 20 55 57 41 56 48 8D 6C 24 80 48 81 EC 80 01 00 00` |
| `CProtoBufMsgBase::InitFromPacket` | `0xe0da80` | 3 matches (`0xaace60`, `0xe0da80`, `0xe31c90`) | 17 (has RIP-relative at +0x0a) | `48 89 5C 24 10 57 48 83 EC 20 48 8B 05 ?? ?? ?? ?? 48 8B FA 48 8B D9 44 8B 00` |
| `CProtoBufMsgBase::InitFromPacketV2` | `0xe0db00` | 2 (`0xe0db00`, `0xe0dc00`) | 16 (RIP-relative at +0x09) | `40 53 55 56 57 48 83 EC 28 48 8B 05 ?? ?? ?? ?? 48 8B EA 48 8B D9 44 8B 00` |
| `CProtoBufMsgBase::SerializeWriteBytes` | `0xe0f5b0` | 1 | 20 (RIP-relative at +0x0d) | `48 89 5C 24 18 56 57 41 56 48 83 EC 20 48 8B 05 ?? ?? ?? ?? 4C 8B F2 41 8B D8 48 8B F1` |
| `CProtoBufMsgBase::SerializeWriteBytesV2` | `0xe0f7e0` | 1 | 16 (RIP-relative at +0x09) | `40 53 55 56 57 48 83 EC 28 48 8B 05 ?? ?? ?? ?? 48 8B FA 41 8B E8 48 8B F1 44 8B 08` |

### Changes vs old SteamForge patterns

- `CUser::CheckAppOwnership`: old signature
  `48 8B C4 89 50 10 55 53 ...` no longer matches; compiler inserted
  `48 89 48 08` (store RCX) before the pushes. New signature is 23 bytes.
- `CUser::GetSubscribedApps`: old long `48 89 5C 24 10 55 ...` pattern still
  matches `0x8780b0`, but that is `IClientUserMap::GetSubscribedApps` (IPC map
  proxy). Actual `CUser::GetSubscribedApps` is `0xad0be0` (CUser vtable slot
  183) and has a different prologue. Hook CUser for in-client ownership/library
  behavior; optionally hook the map proxy too.
- `CUser::SpawnProcess`: old 32-bit/PIC-style pattern does not apply; new
  x64 function found via string xref `SpawnProcessInternal` at RVA `0xae3920`.
  The C++ MSVC symbol name in `.data` is
  `SpawnProcess@CUser@@QEAA?AW4EAppUpdateError@@PEBD00VCGameID@@0IIW4ELaunchSource@@IAEAI@Z@X`.
- `CSteamEngine::Init`: old pattern no longer matches; new prologue starts
  `4C 8B DC 49 89 73 20 55 57 ...` at `0xa79c60`.
- `CProtoBufMsgBase::InitFromPacket` old pattern still matches 3 locations;
  variant 2 pattern changed completely (`0xe0db00`/`0xe0dc00`).
- `CProtoBufMsgBase::SerializeWriteBytes` old pattern no longer matches;
  current variants at `0xe0f5b0` and `0xe0f7e0`.

### Additional patterns now ready (online channel + VM-verified)

The full constants live in
[`crates/freebooter-injector/src/win64_patterns.rs`](../crates/freebooter-injector/src/win64_patterns.rs)
and cover the remaining Windows parity hooks:

| Area | Patterns / RVAs (build `1797451042`) |
|---|---|
| Depot/manifest patching | `BuildDepotDependency` (`0x59f210`), `GetAppDataFromAppInfo` (`0x58fa40`), `GetOrAddAppData` (`0x590d60`), `GetPackageInfo` (`0x590ee0`), `LoadPackage` (`0x58bee0`), `CUtlBufferEnsureCapacity` (`0xde2680`), `CUtlMemoryGrow` (`0x1855f0`), `KeyValues_FindOrCreateKey` (`0xe68cb0`), `KeyValues_ReadAsBinary` (`0xe6c1c0`) |
| Depot decryption keys | `LoadDepotDecryptionKey` (also listed as `ConfigStoreGetBinary`) at `0x6a9500` |
| Manifest request codes | `OpenSteamTool` intercepts `ContentServerDirectory.GetManifestRequestCode#1` at the packet layer using `BBuildAndAsyncSendFrame` (`0xe31770`) and `RecvPkt` (`0x68cfe0`), with `IPCProcessMessage` (`0x982a10`) / `GetPipeClient` (`0x983410`). This avoids needing a direct `GetManifestRequestCode` function signature. |
| License/hot reload | `SendCallbackToPipe` (`0xa7cd20`), `MarkLicenseAsChanged` (`0xad5470`), `ProcessPendingLicenseUpdates` (`0xabe950`), `GetAppIDForCurrentPipe` (`0xa77c80`) |
| Spawn/EOS handoff | `BuildSpawnEnvBlock` (`0xae1e00`), `SpawnProcess` (`0xae3920`), `GetRedirectedAppId` (`0xb290c0`) |
| Cloud/local saves | `CloseAppCloud` (`0xb2dfb0`), `RemoteStorage_ResolvePath` (`0xb31380`) |

Notes:
- `GetPipeClient` and `GetRedirectedAppId` contain short conditional branches in
  their prologues; the Windows detour engine must relocate branches (or avoid
  detouring those entry points directly) before patching.
- `CProtoBufMsgBase::InitFromPacket` and `InitFromPacketV2` match multiple
  locations (3 and 2 respectively); resolve by module/function context or hook
  all intended variants after validating callers.
- `MarkLicenseAsChanged` has a changed immediate in newer builds; use the
  pattern-channel TOML matching the running `steamclient64.dll` SHA-256 or
  maintain both variants.

## 3. VFT indices verified in current build

MSVC x64 interface-map vtables found in `.rdata`:

| Interface map | Vtable RVA | Slots | Verified slots |
|---|---:|---:|---|
| `IClientUtilsMap` | `0x1521fa0` | 118 | 17 `GetOfflineMode`, 18 `SetAppIDForCurrentPipe`, 19 `GetAppID`, 20 `SetAPIDebuggingActive` |
| `IClientAppsMap` | `0x15239a8` | 16 | 8 `GetDLCCount` (slot 9+ need verification before DLC hooks) |
| `IClientUserMap` | `0x151c4e8` | 261 | 4 `BLoggedOn` (matches old Linux slot 4), 183 `GetSubscribedApps` (matches CUser slot 183) |

- Slot 17 (`0x8699c0`), slot 18 (`0x94f250`), slot 19 (`0x83db20`) were
  verified via the method-name strings referenced by the map functions.
- Old `vft_indices.hpp` had off-by-one guesses for `IClientApps`; actual
  verified `GetDLCCount` is slot **8**.
- `force_offline` on Windows should be implemented with a VFT hook on
  `IClientUtils::GetOfflineMode` (slot 17) returning `true` for active offline
  apps, plus `IClientUser::BLoggedOn` (slot 4) returning `false`, matching the
  corrected Linux semantics. Track active app via
  `IClientUtils::SetAppIDForCurrentPipe`/`GetAppID` or `SpawnProcess`.
- Windows `CAppOwnershipInfo` is `0x38` bytes on x64. SteamForge research
  confirms `info->field_00 == -1` is the reliable "not owned" signal and that
  the real Steam3 account ID (`HKCU\SOFTWARE\Valve\Steam\ActiveProcess\ActiveUser`)
  must be used as owner; do not use guessed owner IDs. Verify field offsets
  against the Windows build before enabling the full `patch_app_ownership`
  set (the Linux core struct has different boolean placement than SteamForge's
  older C++ layout).

## 4. Windows core portability checklist

Paths/registry:

- `freebooter-core/src/config.rs` currently only reads `HOME` / XDG variables.
  Add Windows branches:
  - config: `%APPDATA%\steam-freebooter\config.yaml`
  - data: `%LOCALAPPDATA%\steam-freebooter`
  - state/logs: `%LOCALAPPDATA%\steam-freebooter\state` and `logs`
  - Steam root: `HKCU\Software\Valve\Steam\SteamPath` / `InstallPath`, then
    fallback `C:\Program Files (x86)\Steam`, `C:\Program Files\Steam`.
- `steam_persistence.rs` / depot keys: Windows Steam reads depot keys from
  `HKCU\SOFTWARE\Valve\Steam\Depots\<depot_id>\DecryptionKey` as `REG_BINARY`
  (32 bytes), not only `config.vdf`. Keep in-memory hook injection and add
  Registry write/read persistence; Steam's `ReadDepotKeyFromRegistry` hook can
  still intercept before disk/registry lookup.
- `appinfo.vdf` / `appmanifest_*.acf` / `libraryfolders.vdf` parsing works on
  Windows with `Path`; just use detected Steam root and libraries.
- `SteamStub` PE unpacker is already Windows PE focused and platform-neutral.

Injector:

- Current `crates/freebooter-injector` is Linux-specific (`LD_PRELOAD`,
  `execve` hooks, `/proc/self/maps`, `libc::mprotect`, ELF/`steamclient.so`).
  Keep it as the Linux crate; add a Windows crate (e.g.
  `crates/freebooter-windows-core` plus `crates/freebooter-windows-loader`) or
  `#[cfg(windows)]` modules in a new cdylib target.
- Use the verified patterns in `win64_patterns.rs`; add a Windows inline detour
  engine with:
  - `VirtualProtect(PAGE_EXECUTE_READWRITE)` + `FlushInstructionCache`;
  - instruction-aware stolen-byte length (must not split instructions; see
    stolen lengths above);
  - RIP-relative relocation fixups for the protobuf hooks;
  - `VirtualAlloc` trampoline near target (within ±2GB) where possible;
  - fail-open install: only hook if all required signatures resolve safely.
- Replace `steamclient_readable_ranges()` with
  `GetModuleHandleW(L"steamclient64.dll")` + `GetModuleInformation` (PSAPI).
- Reuse core logic: config, Lua scanner, `RuntimeIndex`, manifest/depot
  persistence, local cloud RPC, app ownership decision, SteamStub scanner.
- Ownership hooks:
  - `CheckAppOwnership`: call original, if not owned (`field_00 == -1`) and app
    is managed, fill ownership using real ActiveUser; preserve return value.
  - `GetSubscribedApps`: call original; append managed app IDs (dedupe, respect
    `maxCount`, support count query).
  - `SpawnProcess`: use to capture real app ID/working dir and optionally
    rewrite CGameID for `spacewar_fix`; on Windows no `STEAM_COMPAT_DATA_PATH`;
    set env/metadata for child injection (EOS helper) and preserve original
    arguments.
  - `CSteamEngine::Init`: capture engine pointer for later interfaces if
    needed.
- Crash-loop guard: move `~/.local/state/...` equivalent to
  `%LOCALAPPDATA%\steam-freebooter\state\crash-guard.json`; fail-open after 3
  rapid starts; worker thread only, no writes from `DllMain`.

Desktop app (`crates/luatools`):

- `steam::is_steam_running` uses `/proc`; add Windows process enumeration
  (`CreateToolhelp32Snapshot` + executable name `steam.exe`) and process
  termination (`TerminateProcess` after graceful close or PowerShell/taskkill
  equivalent) with same crash-safety behavior: exit app 5s after Steam stops.
- `steam::start_steam` launches wrapper; on Windows with `hid.dll` installed,
  normal `steam.exe -silent`/`steam.exe` is already patched. No `.desktop`/
  wrapper required.
- `freebooter.rs` Linux `.desktop`/XDG autostart code should be cfg-gated;
  Windows installer uses Registry Run entry + Start Menu/Desktop shortcut
  detection, installs loader/core DLLs, backs up existing files, and supports
  repair/uninstall.
- Replace `pkill`, `/proc`, Unix path assumptions, `std::os::unix` permission
  calls, and `desktop-file-edit` invocations with `#[cfg(unix)]` / Windows
  implementations. `dirs` crate already handles `%APPDATA%`.
- DepotDownloaderMod sidecar: current bundled vendor folder is Linux x64; ship
  the Windows .NET sidecar in the Windows release and point `depotdl.rs` at
  `DepotDownloaderMod.exe` on Windows.
- GPUI already supports Windows through `gpui-kit`; verify font loading, window
  titlebar/icon, opening URLs, and drop handling in a Windows CI/build.

EOS on Windows:

- Reuse the version-aware EOS API layout fixes from
  `crates/freebooter-injector/src/eos_native.rs` (dispatch on caller
  `ApiVersion`, pointer-width-aware access, fail-open unknown versions).
- The Windows hook DLL needs a Windows detour implementation and must be
  injected into the game process after `EOSSDK-Win64-Shipping.dll` is mapped
  (or hook the real DLL's exports in memory). Do not go back to forwarding a
  fixed export table list; that was the old version-mismatch failure mode.
- Launch metadata (`SF_EPIC_FIX_APP_ID`, EOS DLL detected) can be carried from
  Steam `SpawnProcess`/launch args; child process injection can happen from the
  Steam core DLL by hooking `CreateProcessW`/using a launcher wrapper.

## 5. Suggested implementation phases

1. **Windows core + loader scaffold**
   - Add Windows crates/targets; implement loader (`hid.dll`) and core DLL with
     config/Lua/runtime + `CheckAppOwnership`/`GetSubscribedApps` hooks using
     verified patterns above; log events to `%LOCALAPPDATA%`.
   - Validate compile with `x86_64-pc-windows-gnu` and `x86_64-pc-windows-msvc`.
   - Add signature self-check tests using local DLL only in developer scripts
     (do not ship Valve DLL).
2. **Windows app support**
   - cfg-gate Unix code, add Windows paths/process control/Registry autostart,
     installer/repair/uninstaller, sidecar selection.
3. **Windows feature parity**
   - Derive remaining depot/key/manifest/cloud signatures with Ghidra on a live
     Windows install; port hook functions; add `SpawnProcess`/Spacewar and VFT
     `GetOfflineMode`/`BLoggedOn` fake-offline.
4. **EOS + game process injection**
   - Port version-aware EOS hooks to Windows detours; inject into game process
     and test with EOS titles (including both `EOSSDK-Win64-Shipping.dll` and
     Win32 if supported).
5. **Live Windows validation**
   - Test on Windows 10/11 x64: clean Steam install, hidden injection, library
     visibility, ownership, launch, download/depot keys, offline, Spacewar, EOS,
     Steam update overwrite/repair, crash-loop guard, uninstall restore.
   - Expand CI matrix and add Windows smoke tests where possible.
