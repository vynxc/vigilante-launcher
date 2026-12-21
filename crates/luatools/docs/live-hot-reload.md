# Zero-restart LuaTools live reload (Linux / SteamRT3)

LuaTools' GUI no longer prompts for or performs a Steam restart when Lua /
manifest files change. The bundled 64-bit `freebooter-injector` applies the
change inside the running Steam client.

## SteamRT3 client hook chain (verified on 2026-12-16 64-bit client)

1. **Ownership + subscription**
   - `CUser::CheckAppOwnership` (`steamclient.so+0x1a305c0` on the verified build)
   - `CUser::GetSubscribedApps` (`+0x1a25e00`)
   - Signatures are entry-anchored and wildcarded for RIP-relative operands.
2. **Anonymous package update**
   - `CPackageInfo::LoadPackage` (`+0x117bf00`) detour plus a startup lookup of
     the anonymous package in `CSteamEngine + 0x2158` (CPackageInfoCache) ->
     package id 0 -> `m_vecAppIDs` at `CPackageInfo + 0x40`.
   - Managed Lua app/depot IDs are appended with `CUtlMemory<DepotEntry>::Grow`
     resolved from the `BuildDepotDependency` call sites.
3. **License refresh**
   - Set `CUser + 0x24b8` so Steam's own main loop runs
     `BCheckUserLicensesUpdate` (`+0x1a36d80`).
   - `SendCallbackToPipe` (`+0x11b7a40`, `+0x11b78c0`) detours force
     `AppLicensesChanged_t::m_bReloadAll = 1` (64-bit payload size `0x118`,
     bool at offset 0). When a callback is observed on the owning IPC thread,
     a queued `AppLicensesChanged_t` is also dispatched on that same thread.
4. **App info refresh**
   - `CUserAppInfo::RequestAppInfoUpdate` via the captured
     `CUser + 0x3938` (`CUserAppInfo`) vtable slot 7 (`+0x11776e0`).
   - For hot-added apps that Steam's license cache still omits from
     `BuildDepotDependency`, depots are read from
     `IClientApps::GetAppDataSection(app, k_EAppInfoSectionDepots)` and appended
     to the depot vector with the resolved `CUtlMemory<DepotEntry>::Grow`
     (`+0x118fc70` in the verified build).
5. **Manifest request code + depot keys**
   - `BuildDepotDependency` (`+0x1198a40`) patches pinned manifest GIDs/sizes.
   - `ReadDepotKeyFromRegistry` (`+0x1a1d8f0`) injects Lua depot keys with the
     64-bit `CUtlBuffer` layout (ptr `0x00`, alloc `0x08`, grow `0x0c`,
     get `0x10`, put `0x14`, maxput `0x18`).
   - `GetManifestRequestCode` (`+0x14e30a0`) supplies:
     - local `depotcache/<depot>_<gid>.manifest` -> success/code 0 when Steam
       denies the request code,
     - otherwise a provider code for the manifest GID (wudrm, then
       manifest.steam.run).

## Automatic SteamStub removal & Proton mapping

- SteamStub unpacker fix: the 16-byte `stolen` field in the stub header is the
  first CBC ciphertext block. Prepending it to `.text` and decrypting yields
  the original prologue in `work[0..16]`; the previous code copied the raw
  header bytes, leaving the `.text` prologue encrypted and crashing games
  (fixed in both `src/steamstub` and `freebooter-core/crates/steamstub-drm`).
- The injector runs a background watcher over managed apps: when an
  appmanifest transitions to `StateFlags & 4` (fully installed) or changes
  (Steam update), the app folder is scanned and unpacked automatically. It
  also scans right before a `SteamLaunch` so a fresh install is stripped
  before the game process starts.
- LuaTools also runs the same fixed unpacker after adding a manifest and in a
  background GUI watcher for Steam downloads that complete while Steam is
  already running.
- `steam_persistence` no longer overwrites existing per-app
  `CompatToolMapping` choices. When Steam's in-memory compatibility cache
  ignores a mapping persisted by the injector, the launch-client command and
  `STEAM_COMPAT_TOOL_PATHS` are rewritten to the tool recorded in
  `config.vdf` (`proton-cachyos-slr` by default here), so the user-selected
  Proton applies without restarting Steam.

## Verified end-to-end

While Steam was running under Xvfb:

- Adding a new `.lua` file to the watched Lua folder caused the watcher to
  update the anonymous package, request app info, refresh licenses and update
  the library UI without changing the Steam client PID.
- Installing the newly added game downloaded the full content (all chunks,
  manifest GID pinned/mounted, depot key injected, `SizeOnDisk` matches the
  manifest total) with no Steam restart.
- A pinned/local-manifest game also installed fully with its exact manifest
  override and all shared depots mounted.
