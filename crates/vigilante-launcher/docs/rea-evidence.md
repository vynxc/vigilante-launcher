# REA analysis record

Target: `/home/vynxc/code/lua-tools-linux/LuaTools-win-Portable/current/`
(`LuaTools.dll` + apphost `LuaTools.exe`, LuaTools 1.3.4, win-x64/net8 desktop).

Tooling used: `rea-agents 6.7.0` (`npx rea-agents`, cached at
`~/.npm/_npx/9b9809298fe40d2c/node_modules/.bin/rea`), managed static provider
`rea-dotnet-static` v1. No native disassembler was required.

## REA commands run

```bash
rea inspect-managed-artifact current/LuaTools.dll --format json
rea inspect-managed-members  current/LuaTools.dll --format json
rea inspect-managed-artifact current/LuaTools.exe --format json
rea inspect-managed-native-boundaries current/LuaTools.dll --format json
```

Evidence outputs were kept outside the repo under `/tmp/opencode/rea-luatools/`:
`artifact-dll.json`, `members-dll.json`, `artifact-exe.json`, `native-boundaries.json`.

## Evidence identities

| Item | Value |
| --- | --- |
| `inspect-managed-artifact` evidence id (`LuaTools.dll`) | `ev_ff094e84e5427e4cf093781a449c0616d16aec66d2698562b9588c07b4d281f9` |
| `inspect-managed-members` evidence id (`LuaTools.dll`) | `ev_744d2ebd5ed3dbb42906105c9ee528fcb539143b0e60b88452b6f89be7f9658a` |
| `inspect-managed-artifact` evidence id (`LuaTools.exe`) | `ev_3f9a21bc3bf13676065d1d800388e1768f667f5ce0ad11a3e7161f40e4ebcbc0` |
| `LuaTools.dll` SHA-256 | `b8ccf908920fe026a35412cb6861392b815fd3a01eb14ae1d6e9e37d8511d9bf` |
| `LuaTools.dll` MVID | `08c5380a-1018-4f33-8130-efa91da31a31` |
| `LuaTools.exe` SHA-256 | `23dbd9d6a29fa6f8e6c28f1b797a18996e2022e12eaaa5471243a3b7d109fa2e` |
| Assembly | `LuaTools` 1.3.4.0, `.NETCoreApp,Version=v8.0`, IL-only, AnyCPU |

`LuaTools.exe` (current/) is the native apphost: `classification.status = not-managed`,
CLI data directory absent. All application logic is in `LuaTools.dll`.

## Managed metadata summary

- PE32, 3 sections, IL-only, runtime `v4.0.30319`, metadata 722,104 bytes
- 865 TypeDefs, 500 TypeRefs, 4,813 fields, 6,384 MethodDefs, 3,020 MemberRefs,
  10,833 CustomAttributes, 48 AssemblyRefs, 2 ManifestResources
- Embedded resources: `LuaTools.g.resources` (240,309 bytes),
  `LuaToolsGui.Resources.Strings.resources` (50,255 bytes) — 30 UI languages in satellite
  assemblies
- User strings (`ldstr`) are the richest quick source of API routes, Lua syntax,
  User-Agents and UI copy (state `partial`, 34 invalid-string encoding issues recorded by
  REA but UTF-16 text remained readable)
- Coverage: `complete`; limitations: static only, no CLR loading/decompilation/execution

## Native boundaries (REA)

`inspect-managed-native-boundaries` reported:

- 1 module ref: `kernel32.dll`
- 3 P/Invoke imports (all used by `SAM.API` native loader):
  `GetProcAddress`, `LoadLibraryExW`, `SetDllDirectoryW`
- 155 runtime-provided/internal native implementation entries
- no ReadyToRun, no mixed-mode/native header

This confirmed the port needed no Windows binary logic outside WPF/DPAPI/registry,
SAM's `steamclient` loader, and the plugin/DLL helper tooling.

## Key findings from REA members + C# decompilation

REA member inventory/call edges/string literals identified the service graph; C#
decompilation (`ilspycmd` 11.3.0.10298) was used for logic reconstruction.

### Auth (`LuaToolsGui.Services.AuthService`)
- Supabase project `https://db.lua.tools`, public anon JWT reused verbatim
- Discord OAuth PKCE: `GET /auth/v1/authorize?provider=discord&redirect_to=http://localhost:53789/callback&code_challenge=...&code_challenge_method=s256`
- Loopback `HttpListener` on port `53789`, 5-minute timeout, HTML result page
- `POST /auth/v1/token?grant_type=pkce` with `{auth_code, code_verifier}` + `apikey`
- `POST /auth/v1/token?grant_type=refresh_token` with `{refresh_token}` + `apikey`
- Bot code: `POST https://lua.tools/api/auth/code/redeem` `{code}` →
  `POST https://db.lua.tools/auth/v1/verify` `{type:"magiclink", token_hash}` + `apikey`
- Windows storage: `%APPDATA%\LuaToolsGui\auth.dat` protected with DPAPI
  (`ProtectedData.Protect`, CurrentUser). Linux port replaces this with
  `~/.config/vigilante-launcher/auth.json` mode 0600.

### API + sources (`LuaToolsApiClient`, `HubcapService`, `GithubProxy`)
- Base `https://lua.tools`; bearer access token for `/api/*`
- Steam store search/featuredcategories/appdetails
- `GET http://167.235.229.108/check_apis?appid=...`, UA `secretgoonpoon`
- Standard usage: Supabase REST `HEAD /rest/v1/user_downloads?...&downloaded_at=gte.<UTC date>`
  with `Prefer: count=exact`, parsed from `Content-Range`; limit 25/day
- `/api/me/supporter-status`, `/api/luacloud`, `/api/dlc/info`, `/api/dlc/generate`,
  `/api/manifest/download`, `/api/givemethemanifestpunk/{depot}/{gid}`, `/api/denuvo/*`
- Hubcap `https://hubcapmanifest.com/api/v1/{user/stats,status/<appid>,manifest/<appid>}`,
  key format `^smm_[0-9a-f]{96}$`
- GitHub proxy mirrors: `https://lua.tools/api/gh/` for API;
  `ghproxy.net`, `ghfast.top`, `gh.ddlc.top` for downloads
- Donate keys: `POST http://167.235.229.108/donatekeys/send`, UA
  `discord(dot)gg/luatools`, extracting `DecryptionKey` pairs from `config/config.vdf`

### Lua + install (`LuaFileParser`, `LuaInstaller`, `LuaVault`, `ManifestFile`)
- Lua dialect builtins: `addappid(id[, 1, "key"])`, `setManifestid(depot, "gid"[, size])`,
  commented lines `-- ...`
- Auto Update Apps on → comment out active `setManifestid` lines on install unless the
  lua comes from a build filename (`<appid>_<buildid>.lua`) or a forced-lock source
- Vault stores per-app `index.json` + `<sha256>.lua` variants (`default`, `build`,
  `preset`) with `EditBaseHash`
- Manifest metadata parser reads protobuf sections (`0x1F4E0E2A` metadata,
  `0x71F6A7E0` payload), zip-wrapped manifests supported; key check decrypts first
  encrypted filename with AES-256-ECB IV + CBC body

### Plugin (`PluginInstallerService`, `CefInjectorService`, `HttpServerService`)
- GitHub repo `madoiscool/LTSP`, asset `plugin.zip` (Windows build also `winmm.dll`)
- Windows loads frontend into `%APPDATA%\LuaToolsGui\plugin` and injects `luatools.js`
  into store tabs via CEF CDP `127.0.0.1:8080/json`
- Local bridge on `127.0.0.1:6767` with routes `/has/{appid}`, `/add/{appid}`,
  `/add-status/{appid}`, `/add-source/{appid}`, `/check-sources/{appid}`,
  `/download/{appid}`, `/download-status/{appid}`, `/cancel/{appid}`,
  `/remove/{appid}`, `/open/fix/{appid}`, `/open/settings`, `/restart-steam`,
  `/open-url`, `/check-updates`, `/loaded-apps`, `/api-list`, `/icon`
- Linux port implements the same bridge and CEF evaluation loop; CEF calls are dispatched
  in-process as well as via optional HTTP listener 6767

### Other UI/service areas found via REA member graph
- `SteamService` (registry-based on Windows), `SteamLibraryService` (libraryfolders.vdf /
  appmanifest parsing), `SteamDepotInfo` (`api.steamcmd.net`), `SteamlessService`,
  `SteamAutoCrackService`, `UnlockerService` (BetterSteamTools manifest at
  `raw.githubusercontent.com/madoiscool/BetterSteamTools/.../latest.toml`),
  `CloudRedirectService`, `DepotDownloaderService` (DepotDownloaderMod),
  `PluginAddService`, `GameStatsService`/`StatsHelper` (SAM live helper),
  `PlaytimeService`, `LaunchOptionsService` (appinfo binary VDF),
  `SettingsService`, `CacheService`, `UpdateService`.
- Windows-only dependencies identified: WPF/WPF-UI/Markdig.Wpf, DPAPI
  (`ProtectedData`), registry, `System.Windows.Forms.NotifyIcon`, Windows process names,
  Windows `.exe`/DLL helper downloads.

## Linux port adaptation decisions

- Keep all network/auth contracts and file formats compatible with LuaTools.
- Use XDG dirs (`~/.config/vigilante-launcher`) rather than `%APPDATA%\LuaToolsGui`.
- Use Linux Steam paths/process control (`steam.sh`, `pkill -x steam`, `/proc` scan).
- Store auth in mode-0600 JSON; never call DPAPI.
- Detect native Linux loaders for Mode; do not install Windows DLLs.
- Keep the store-page plugin flow via CEF + local bridge; skip `winmm.dll`.
- Replace Windows registry appdetails helpers with Steam store API + local caches.
- Keep DoH DNS mode (`Auto`/`Always`/`Never`) using Cloudflare JSON API in a custom
  `reqwest::dns::Resolve`.
