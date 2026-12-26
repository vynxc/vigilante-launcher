# Vigilante Launcher — Linux/Windows desktop app

A native Rust Steam library, depot and source manager built on
[GPUI](https://gpui.rs/) (`gpui-kit 0.7.1`) and the native Linux
[steam-freebooter](https://github.com/vynxc/steam-freebooter) backend.

The UI is **source-agnostic**: LuaTools is one connectable source (account,
manifests, DLC unlocks, usage limits) alongside Hubcap, extra manifest providers
and future launcher/store sources. It is no longer a LuaTools-branded egui app.
The old egui UI and the old in-Steam store plugin/CEF frontend were removed.

The desktop UI follows the supplied Steam Library design screens: flat dark
surfaces (`#222221` page, `#1b1b1a` sidebar), ice-blue accent (`#8fc7db`),
Red Hat Text / Red Hat Mono typography and compact 6px controls. Screenshots of
every page and the full design/data handoff live in
[`docs/ui-design-brief.md`](docs/ui-design-brief.md) and
[`docs/screenshots/`](docs/screenshots/).

## Features

- **Library** — grid and list views of installed luas with cached vertical cover
  art, search, filters (type/genre/year/price/content), sorting, pagination and
  a detail pane with Play/Manage, metadata, depots, preset, loader and App ID.
  Empty and no-match states included; drop `.lua`/`.manifest`/`.zip` files
  anywhere or use **Add files**.
- **Game page** — Overview, Depots, Achievements, Stats, Launch options and
  Fixes tabs for each installed game:
  - **Overview** — cover art, short/detailed description, Play/Store/Website
    links, playtime/size/genre/Metacritic/Linux metadata, recommendations,
    price/discount, publishers/categories/languages, achievements preview and
    Game settings
    (launch arguments, depot preset, recorded playtime editor, install folder,
    App ID, Lua update/show/remove, SteamStub DRM removal).
  - **Depots** — preset choose/save/rename/delete/apply, depot table with
    selection and Pinned/Latest/Skip versions, manifest fetching, DepotDownloader
    content downloads, Lua code editor with unsaved-changes bar and Show file.
  - **Achievements / Stats / Launch options** — search, bulk lock/unlock,
    stat editing, launch option list/forms (name, executable, arguments, working
    folder, systems, architecture, beta branch, DLC), dirty-state save bars.
  - **Fixes** — per-game Denuvo fix/manifest actions and revert.
- **Discover** — Steam search / App ID / link with featured Top sellers and New
  releases, search result list, cached detail pane, Add to library, Store page,
  DLC depot checks and per-source download actions.
- **Downloads** — active download hero with progress/pause-resume, Up next queue
  (overwrite review/skip, cancel, retry/remove) and Finished history. Changes
  apply live without a Steam restart flow.
- **Fixes** — Denuvo fix listings for installed and all games, with apply/revert
  and cached metadata.
- **Sources** — LuaTools connect/disconnect/usage refresh, Hubcap key management,
  extra manifest URL templates, Steam folder change, steam-freebooter loader
  status (the single Linux loader; extra loader choices are deferred until
  Windows support) and expanded steam-freebooter loader details
  (install/update/uninstall, paths, live `config.yaml` switches, log level and
  entry flags).
- **Settings** — keep games updated automatically, window art tint, donate keys
  (opt-in), always-on offline details, FastFetch, metadata/media cache size +
  clear, DNS mode, GitHub API token (env / Settings / `gh` CLI / optional Device
  Flow), about/update check and links to the official repository.
- **Local cloud saves** — steam-freebooter injector stores saves under
  `~/.config/steam-freebooter/cloudsave/<account>/<appid>/…` with a loopback
  HTTP blob server (no S3/remote cloud; local Steam AutoCloud RPC backend).
- **Local metadata & media cache** — details JSON, app list, vertical cover and
  header art, featured lists, DLC info, fixes, depot metadata are persisted so
  pages remain populated offline:
  - `~/.config/vigilante-launcher/details/<appid>.json`
  - `~/.config/vigilante-launcher/steam-applist.json`
  - `~/.config/vigilante-launcher/cache/media/<sha256(url)>.img`
  - `~/.config/vigilante-launcher/cache/metadata/{featured.json,dlc_<appid>.json,fixes_listings.json,fixes_<appid>.json,depots_<appid>.json}`

## Architecture

- `src/controller/` — UI-agnostic application logic and state:
  - `state.rs` — page/UI state types (`Page`, `GameTab`, `GameMeta`,
    `AddState`, `ManageState`, `BuildsState`, `ToolsState`, `FixesState`,
    `SourceRowView`, `ConfirmAction`, …)
  - `mod.rs` — `Controller`: core services, tokio runtime, background task queue,
    file watcher, startup tasks, cached image loading, drag/drop, startup URL
  - `actions.rs`, `actions_ext.rs` — refreshes, search, downloads, fixes, tools,
    loader/steam-freebooter config, settings, sources and confirm flows
  - `util.rs` — pure helpers (formatting, URLs, Lua text toggles)
- `src/ui/` — GPUI presentation only:
  - `mod.rs` — `AppView`, sidebar/shell, render loop polling controller
  - `theme.rs`, `widgets.rs`, `icons.rs`, `assets.rs`, `inputs.rs`, `overlays.rs`
  - `pages/` — `library`, `game`, `discover`, `downloads`, `fixes`, `sources`,
    `settings`
- Existing backend modules remain: `api`, `appinfo`, `auth`, `cache`, `config`,
  `core`, `depotdl`, `downloads`, `fixes`, `freebooter`, `gamestats`,
  `http_util`, `installer`, `lua`, `manifest`, `models`, `net`, `paths`,
  `playtime`, `settings`, `sources`, `steam`, `steamdata`, `steamstub`,
  `vault`, `cli`.

## Build

Requirements: Rust toolchain, a C linker, and Linux desktop development
libraries used by GPUI: `libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev
libx11-xcb-dev libwayland-dev libudev-dev libfontconfig-dev libfreetype-dev`
(plus fontconfig/freetype runtime libraries). On Arch/CachyOS install the
equivalent `libxkbcommon`, `libxcb`, `wayland`, `fontconfig`, `freetype2`
packages.

```bash
cargo build --release
./target/release/vigilante-launcher
```

Install into `~/.local`:

```bash
./scripts/install.sh
```

The optional DepotDownloaderMod sidecar (`vendor/depotdownloader`, Linux x64
.NET 10+) is installed by `scripts/install.sh` into
`~/.local/share/vigilante-launcher/depotdownloader`.

## Run & debug hooks

- `vigilante-launcher` launches the GPUI GUI.
- `vigilante-launcher <command>` runs the CLI (`steam`, `freebooter`, `auth`, `sources`,
  `search`, `details`, `add`, `list`, `remove`, `install`, `vault`, `fixes`,
  `depot-download`, `launch`, `stats`, `stats-set`, `ach-set`,
  `update-check`).
- Screenshot/design iteration env vars:
  - `VIGILANTE_START_PAGE=library|game|add|fixes|downloads|sources|settings`
  - `VIGILANTE_START_TOOL_TAB=overview|depots|achievements|stats|launch|fixes`
  - `VIGILANTE_DEBUG_MODAL=onboarding|signin|hubcap|addsource|steam|playtime`
  - `VIGILANTE_FIXED_BOUNDS=1` (1440×900), `VIGILANTE_DEBUG_BOUNDS=1`

## Loader note

On Linux the app uses the bundled **Vigilante Launcher** Steam injector only.
The installer updates the user `steam.desktop` override only when it is still a
stock Steam entry (preserving existing wrapper chains such as hideout), enables
an XDG autostart entry in `~/.config/autostart/steam.desktop`, and removes any
legacy CEF remote-debugging marker files. The injector now re-applies preload on
Steam's own `steamrt64/steam` self-exec, so post-update relaunches stay patched.
The launcher closes itself a few seconds after Steam exits or crashes to avoid
background mutations on SteamOS/Steam Deck.

## Attribution

- Design tokens and layout follow the supplied **Steam Library - Screens**
  design screens.
- Fonts: Red Hat Text (400/500/600) and Red Hat Mono (400/500) — SIL OFL 1.1,
  bundled under `assets/fonts/`, license in `licenses/OFL-1.1.txt`.
- Icons: custom stroke SVG subset under `assets/icons/ui-*.svg`.
- steam-freebooter injector: AGPL-3.0-or-later (`vendor/freebooter/`).
- DepotDownloaderMod: GPL-2.0 (`vendor/depotdownloader/`).
