# Steam Library — UI design brief & implementation handoff

This document is the handoff for the desktop UI. It describes the product
framing, the new GPUI implementation, every page and element, the data each page
renders, and the local metadata/media caches that keep pages populated offline.

Screenshots of every page live in [`docs/screenshots/`](screenshots/). All
screenshots are current GPUI builds at 1440×900 client area, rendered offscreen
against the design reference.

---

## 1. Product framing

- **Product name:** “Vigilante Launcher” (window title and sidebar mark). The
  binary/package is `vigilante-launcher`.
- **Not a LuaTools-branded app anymore.** The UI is a source-agnostic Steam
  library / depot manager. **LuaTools is one connectable source** (account,
  manifests, DLC unlocks, usage limits) alongside Hubcap, extra manifest
  providers, and future launcher/store sources.
- **Local-first:** all metadata and images that can be fetched are persisted
  locally so pages still show names, cover art, descriptions, depots, fixes and
  featured items offline.
- **Cross-platform target:** Linux + Windows. The UI uses `gpui-kit = 0.7.1`
  (GPUI) with no OS-specific UI code. Steam paths/backends remain in the
  controller layer.
- **Design language:** the supplied **Steam Library - Screens** design —
  flat dark surfaces, ice-blue accent, compact 6px controls and Red Hat Text /
  Red Hat Mono typography. No glass cards or pill buttons; modals and popup
  menus use `#2a2a28` sheets with 12px radius and a dark veil.
- **No Steam restart flow** for Lua/manifest/DRM changes: the Downloads page
  shows “Changes apply live” with no restart button. `config.yaml` edits
  hot-reload.

Screenshots:

| File | Page |
| --- | --- |
| `screenshots/01-library-grid.png` | Library (grid view, detail aside) |
| `screenshots/02-library-list.png` | Library (list view, detail aside) |
| `screenshots/03-library-empty.png` | Library empty state |
| `screenshots/04-discover.png` | Discover (featured + detail aside) |
| `screenshots/05-discover-search.png` | Discover search results |
| `screenshots/06-game-overview.png` | Game: overview |
| `screenshots/07-game-depots.png` | Game: depots |
| `screenshots/08-game-achievements.png` | Game: achievements |
| `screenshots/09-game-stats.png` | Game: stats |
| `screenshots/10-game-launch.png` | Game: launch options |
| `screenshots/11-game-fixes.png` | Game: fixes |
| `screenshots/12-fixes.png` | Fixes global page |
| `screenshots/13-downloads.png` | Downloads |
| `screenshots/14-sources.png` | Sources (with loader details) |
| `screenshots/15-settings.png` | Settings |
| `screenshots/16-onboarding.png` | Welcome / first run modal |
| `screenshots/17-signin.png` | Connect LuaTools modal |

---

## 2. Application shell

**Sidebar** (224px, fixed left, `#1b1b1a` fill):

- Brand row: `Steam Library` (52px tall, 14px semibold).
- Search field: filled `#272726`, 32px high, 6px radius, search icon, `/` hint.
  Typing filters the Library from any page; `/` focuses search when the shell
  has focus.
- Primary navigation (32px rows, 6px radius, icon + 13px/500 label; active row
  `#30302e` + primary text; inactive `#b3b1ab`):
  - Library, Discover, Downloads (accent progress % while downloads active),
    Fixes, Sources, Settings.
- **Installed** section (when luas exist): 12px muted label; rows with 18px
  cover thumbnail + game name; active row when that game’s page is open. Order
  is most recently modified first; filters with the search query. Scrolls
  vertically for large libraries.

**Main area:** each page scrolls independently. Library/Discover split into a
flexible content column and a 344px right detail aside separated by a hairline.
Game pages have a full-bleed 52px top bar (Back to Library + game tabs) over
the page content. Sources/Settings use a centered 720px column under the 52px
window header strip. Library/Discover/Downloads/Fixes headers are 52px tall
with a 15px/600 page title.

**Overlays:** `#2a2a28` modal sheets (12px radius, 1px `#454542` border, 28px
padding, `0 16px 48px` shadow) on a `rgba(14,14,13,.66)` veil; bottom-right
toast card; overwrite, confirm, onboarding, connect, key, source, Steam-folder,
preset and playtime modals.

---

## 3. Theme tokens & shared elements

Source: `src/ui/theme.rs`, `src/ui/widgets.rs`.

- Colors: page `#222221`; sidebar `#1b1b1a`; input `#1b1b1a`; search field
  `#272726`; sheet `#2a2a28`; raised/row `#30302e`/`#343432`; borders
  `#454542`; row hairlines `#333331`; accent `#8fc7db` (hover `#a6d5e6`, text on
  accent `#12242b`); primary text `#ecebe8`; secondary `#b3b1ab`; muted
  `#9a9893`; body copy `#cfcdc7`; warning `#e3b86a`; danger `#e8958a`; success
  `#9bd8a6`.
- Fonts: body/headings **Red Hat Text** (400/500/600); monospace **Red Hat
  Mono** (400/500) for code, IDs, manifests and paths. Bundled static Latin
  TTFs under `assets/fonts/` (OFL 1.1).
- Radii: controls 6px, menus 8px, sheet/modal 12px. Buttons 32px small / 36px
  standard / 40px large; inputs 32px (36px in launch/depot/settings forms).
  Toggles 38×22 (dark knob on accent when on); checkboxes 18px radius 4; radios
  16px.
- Widgets: Primary / Outline / Ghost / Danger buttons; flat 32px icon buttons;
  accent text links; flat game tabs; compact text filter tabs; dropdowns built
  from `gpui-component` Button + PopupMenu restyled to the palette; switches,
  checkboxes, radios, progress bars, banners, dialog sheets, toast, code
  textarea.
- Icons: custom 16px stroke SVG subset under `assets/icons/ui-*.svg`
  (library, discover, downloads, sources, settings, fixes, search, filter, plus,
  grid, list, chevron, arrows, trash, check, close, refresh, edit, copy,
  folder, external, warning, play/pause/stop).
- Text inputs use `gpui-component` `Input`/`Textarea` in shared 6px bordered
  surfaces; placeholders and masked fields follow the same palette.

---

## 4. Local metadata & media persistence

Implemented so pages remain useful offline and so the design can always show
cached art/metadata:

| Cache | Location | Written by |
| --- | --- | --- |
| Steam appdetails JSON (names, header image, genres, categories, description, dev/pub, release date, metacritic, reviews, platforms, adult flag) | `~/.config/vigilante-launcher/details/<appid>.json` | `SteamAppInfoCache::ensure_full_details` (auto-backfilled on Library refresh and Discover selections) |
| Steam app-name list | `~/.config/vigilante-launcher/steam-applist.json` | `SteamAppListCache` |
| Cover/header/featured images | `~/.config/vigilante-launcher/cache/media/<sha256(url)>.img` | `Controller::request_image` (served from disk first, then downloaded and atomically saved) |
| Featured top sellers / new releases | `~/.config/vigilante-launcher/cache/metadata/featured.json` | `Controller::set_page(Add)` |
| DLC depot info | `~/.config/vigilante-launcher/cache/metadata/dlc_<appid>.json` | `Controller::fetch_sources` |
| Denuvo fixes listings | `~/.config/vigilante-launcher/cache/metadata/fixes_listings.json` | `Controller::refresh_fix_listings` |
| Per-game fixes | `~/.config/vigilante-launcher/cache/metadata/fixes_<appid>.json` | `Controller::select_fix_game` |
| steamcmd depot metadata (depots, OS/language tags, public manifest, build id, launch exes) | `~/.config/vigilante-launcher/cache/metadata/depots_<appid>.json` | `SteamDepotInfo::get` (prefetched in background for every installed game, and loaded on Discover selection) |
| steam-freebooter config | `~/.config/steam-freebooter/config.yaml` | `freebooter` sync + Sources loader editors |
| Local cloud saves | `~/.config/steam-freebooter/cloudsave/<account>/<appid>/…` | injector local cloud backend |
| Auth / general cache / vault | `~/.config/vigilante-launcher/auth.json`, `cache.json`, `luavault/` | existing services |

`Controller::game_header_url` prefers cached Steam details `header_image` then
the CDN header URL. Library grid/sidebar covers use the vertical
`library_600x900_2x.jpg` Steam capsule, falling back to header art and then a
monogram placeholder. `refresh_home`/`refresh_manage` prefetch header art,
vertical covers and missing depot metadata for all installed games; `refresh_manage`
also computes per-game `GameMeta` (playtime, size, depot/DLC/pin counts, active
preset label) cached in `ManageState.metas`.

---

## 5. Pages

### 5.1 Library (`Page::Library`, `src/ui/pages/library.rs`) — `01`–`03`

Purpose: grid/list browser of installed luas with a detail aside.

- Header: `Library` + `N games`; `Filter` (accent when filters active),
  `+ Add files` (platform file picker → `handle_dropped_paths`), grid/list view
  toggles.
- Filter panel: TYPE / GENRE / YEAR / PRICE / CONTENT / SORT BY option strips +
  `Clear filters` (clears filter fields and search).
- Grid: responsive 2:3 vertical cover cards (4 columns at 1440, 3 at 1280),
  selected 2px accent border, name, size (`format_size_binary`). Click selects
  the game (drives the aside).
- List: columns Game (thumb + name), File (`<appid>.lua`), Depots
  (`depot_count`), Preset (active variant label), Size; selected row highlight.
- Pagination row when results exceed page size.
- Empty states: “No games yet” + Open Discover / Add files; no-match message
  when search/filters exclude everything. Loading text while refreshing.
- Right detail aside (344px):
  - 16:9 cached header art, name (20px/600), developer + year.
  - Primary button: **Play** (`steam://rungameid/<id>`) in grid view, **Apply
    preset** (opens Depots tab) in list view; **Manage** opens the game page
    Overview.
  - Metadata rows: Played (playtime), Genre, Modes (categories), On Linux
    (Native / Proton / —); hairline; Size, Folder (`…/common/<dir>`), Preset,
    Depots (pinned/skipped, auto pins or depot count; accent link to Depots),
    DLC active count, Source (active variant source or LuaTools), Loader
    (selected mode), App ID.

### 5.2 Game page (`Page::Game`, `src/ui/pages/game.rs`) — `06`–`11`

Top bar: `‹ Library` back link + tabs Overview, Depots, Achievements, Stats,
Launch options, Fixes. Selecting a game loads `builds` (lua + variants + depot
metadata) and `tools` (playtime + stats snapshot + launch state) once.

- **Overview:**
  - Hero: 216×324 vertical cover; title 32px/600; developer + release date;
    3-line description with `More`/`Less`; Play (40px primary) + Store page;
    stats strip (Played, optional Last two weeks, Size, Genre, Metacritic, On
    Linux).
  - Achievements preview: unlocked/total accent link (opens Achievements tab),
    progress bar, first four still-locked achievements with descriptions (or
    loading/unavailable/empty copy).
  - Game settings rows: launch arguments input (bound to option 0; Apply link
    appears when changed), Depot preset dropdown (applies immediately),
    Recorded playtime + Edit (opens modal), Install folder + Open, App ID +
    Copy, Lua file Update / Show / Remove, SteamStub DRM status + Remove.
- **Depots:**
  - Header: `Depots`, Preset dropdown (variants; bullet marks selected), Manage
    dropdown (Rename selected…, Delete selected), Save as preset (modal), Apply
    preset.
  - Depot table: checkbox selection, name + depot id, System (OS/language),
    Manifest (pinned or public), Version dropdown (`Pinned` / `Latest` / `Skip`
    via `builds_set_depot_version`), size. Selected rows drive
    `builds.selected_depots`; auto-selects depots present in the lua.
  - Toolbar: selected count + size, Save to path input + Choose (folder picker)
    + Show, Get manifests, Download.
  - Lua editor: `<appid>.lua` heading + Show file; monospace textarea bound to
    `builds.editor_text`; unsaved-changes bar with Revert + Save changes.
- **Achievements:**
  - Header: title, unlocked/total count, search input, Lock all / Unlock all.
  - Rows split into Locked / Unlocked with 18px checkbox, name, description,
    right-side status/progress/date (`Will unlock`/`Will lock`, `N of M`,
    `Protected by Steam`, hidden placeholder). Protected rows are disabled.
  - Save bar when changes exist: “N change(s). Steam restarts when you save.”,
    Revert, Save changes (existing `tools_request_save_stats` flow; achievements
    edits and stat edits share the same save).
- **Stats:**
  - Header: title, count, search input.
  - Table columns Stat (name + API name), Value (32px input, or plain value if
    protected), Notes (`Was <original>` when edited, then `Protected by Steam`,
    `Can only go up`, `Decimal`). Schema-missing and no-stats empty states.
  - Save bar identical to Achievements.
- **Launch options:**
  - Header: title, “Changed from the original” when modified, Restore all games
    (when modified) and Restore original.
  - Left list of options (title, Default/Added by you, Add option); right pane
    form for selected option: Name, Executable, Arguments, Working folder,
    Systems checkboxes (Windows/Linux), Architecture dropdown (64-bit/32-bit/
    Any), Beta branch, Needs DLC, plus Up/Down/Delete icon buttons.
  - Dirty bar with Revert + Save and apply. Empty cached-info state with
    Refresh.
- **Fixes:**
  - Heading + app info, then the shared fixes detail panel (see 5.4) for the
    selected game with Fix / Manifest / Revert actions.

### 5.3 Discover (`Page::Add`, `src/ui/pages/discover.rs`) — `04`, `05`

- Header: `Discover` + 340px search field (`Name, App ID or Steam link`).
- Left section:
  - Search results (when open): `N results for “query”`, list rows with cached
    104×58 thumbnail/monogram, name, App ID; first result is auto-selected to
    populate the detail aside while the list stays visible; clicking another
    result re-loads details without clearing the list.
  - Featured (when no results): Top sellers + New releases (first 3 each, 3
    columns at 1440), cached 16:9 capsule art, selected accent border; clicking
    selects without filling the search field.
  - Loading/empty/searching copy as needed.
- Right detail aside:
  - 16:9 cached header image, name (+ DLC tag), developer/year, description
    with More/Less.
  - Primary: **Add to library** for games (`Controller::add_to_library`:
    starts from the first available source, checking sources first if needed;
    disabled while checking) or **Check DLC / Download .lua** for DLC; Store
    page outline button. Error/install status banners.
  - DLC details: Have/Missing depot list and daily-limit help copy.
  - **Get it from** source rows (real source list e.g. Hubcap/LuaTools
    providers): name, usage/status/locked hint, Discord link when available,
    `Add to library` primary when downloadable, `Enter key` (opens Hubcap modal)
    for locked Hubcap, `Sign in` for guest LuaTools, or disabled `Unavailable`.
    Signed-in usage line shown below (`N of M downloads used today` or
    `Unlimited downloads today`).
  - Metadata: Size (base Windows/content depots), Genre, On Linux, Depots, DLC,
    App ID.

### 5.4 Fixes (`Page::Fixes`, `src/ui/pages/fixes.rs`) — `11`, `12`

- Header: `Fixes` + search input.
- `My games`: tiles for listing games that have an installed lua (name, fix
  count, App ID); click selects and loads per-game fixes.
- `All fixes`: count + scrollable 4-column grid of 240px tiles (name, App ID,
  fix count); search filters name/appid.
- Selected detail panel (shared with Game → Fixes): title, App ID, Store page;
  warning if game folder isn’t installed; fix rows with title, APPLIED marker,
  tags, description, and Fix (primary) / Manifest (outline) or Revert (danger)
  after confirmation. Listings/fixes fall back to disk cache offline.

### 5.5 Downloads (`Page::Downloads`, `src/ui/pages/downloads.rs`) — `13`

- Header: `Downloads`.
- Hero (first active Downloading/Paused/Verifying/Installing item): 320px 16:9
  cached art; title 24px/600, subtitle + kind; progress bar + 88px
  Pause/Resume/Cancel button; percent, `X of Y` bytes, detail; message line.
- Empty state: “Nothing downloading right now”.
- `Up next`: thumbnail, title, status line/progress (Waiting, Checking files,
  Download failed with danger colour, etc.) and actions by status:
  AwaitingConfirmation → Skip / Review (Review opens the overwrite diff modal);
  Paused → Resume / Cancel; Failed/Cancelled → Remove / Try again; queued/
  active → Cancel; Completed → Remove.
- `Finished`: “Changes apply live” (no Steam restart button) + Clear history
  (confirm) when history exists; rows with 64×36 cached art, title, subtitle ·
  kind/message, Show link when a path exists, relative day (Today / Yesterday /
  N days ago). Empty copy when nothing finished.

### 5.6 Sources (`Page::Sources`, `src/ui/pages/sources.rs`) — `14`

Centered 720px column under the 52px top strip; title row `Sources` (24px) +
`+ Add source` (opens Add source modal).

- **Where files come from** rows (68px min height, hairline top):
  - **LuaTools** — connected as name (temporary Discord account note when bot
    provisioned) + usage (`N of M downloads used today` / unlimited); Disconnect
    and Refresh (re-fetches auth/usage/supporter status) when signed in, or
    Connect when signed out.
  - **Hubcap** — “Connected · status/saved” or “Community manifests. Needs an
    API key.”; Get a key + Enter key when unconfigured, Refresh + Change key
    when configured (key modal includes Clear key / Get a key / Validate & save).
  - Configured extra sources — name, id · URL template, Discord link, Remove.
- **Steam on this computer:** Steam folder row with path + Change (opens Steam
  folder modal: input, detected path, Reset to auto, Open stplug-in, Save);
  Loader section showing the single supported Linux loader, steam-freebooter,
  with its detected/not-loaded hint. SLSsteam and Custom selectors were removed
  from the UI; additional loader choices are deferred until Windows support.
- **Loader details** (replaces the old separate Steam/Mode page): summary row
  with ACTIVE / DEV BUILD / BUNDLED RUNTIME / DETECTED / NOT INSTALLED /
  64-BIT READY/MISSING markers and status line; Switch to this / Check for
  updates / Install-Update-Reinstall / Uninstall controls; error banner; path
  rows (launcher/data dir, 32/64-bit injector, Lua folder, Config, Log) with
  Open; when installed/config exists: `config.yaml` card with family-share-lock,
  play-not-owned and extended-logging switches, log-level tabs 1–4, synced key
  + cloud RPC line, scrollable entries with spacewar/epic/offline toggles per
  Steam entry; capabilities bullet list.

### 5.7 Settings (`Page::Settings`, `src/ui/pages/settings.rs`) — `15`

Centered 720px column; title `Settings` (24px).

- **General:** Keep games updated automatically (existing auto-update-apps
  setting, truthful description), Tint the window with game art (persisted
  `WindowTint` setting; draws selected header art dimmed behind the shell),
  Donate decryption keys.
- **Storage and network:** Keep game details offline (always-on indicator; copy
  explains metadata/media are always cached), FastFetch switch, Cache row with
  actual size (`format_bytes`) + config path + Clear (deletes `cache/` and
  `details/`, clears in-memory image cache and refreshes), DNS dropdown
  Automatic / Always use Cloudflare / System DNS only + explanation.
- **About:** version + `gpui-kit 0.7.1 on Linux[, Wayland/X11]`, Check for
  updates button + status line, links lua.tools / Discord / Source.

### 5.8 Overlays (`src/ui/overlays.rs`) — `16`, `17`

- **Onboarding (500px):** `Welcome to Steam Library`, “Check your setup. You can
  change any of this later.”; Steam folder row + Change (Steam folder modal);
  LuaTools row (Connected as X or Not connected + Connect); Use the recommended
  setup toggle + `steam-freebooter loader · FastFetch on`; footer Skip for now /
  Continue.
- **Connect LuaTools (400px):** “Sign in with Discord, or enter a code.”;
  full-width Continue with Discord (Waiting state + info banner while browser
  auth is pending); Code label, input (masked/placeholder “Paste your code”) +
  Redeem outline button; error banner; Cancel footer.
- **Hubcap API key (420px):** description, masked key input, status/error,
  Get a key, Clear key when saved, Cancel, Validate & save.
- **Add source (520px):** ID, Display name, URL template, optional API key,
  optional Discord URL, Requires key toggle, error banner; Clear all when any
  exist; Cancel / Add source.
- **Steam folder (460px):** override input + detected path; Reset to auto, Open
  stplug-in, Cancel, Save.
- **Save as preset / Rename preset (400px):** preset name input + Cancel /
  Save-Rename.
- **Recorded playtime (400px):** hours input + Cancel / Save (closes on
  success; error banner stays otherwise).
- **Overwrite dialog (500px):** opened from Downloads → Review; shows diff
  Added/Removed entries from `LuaDiff`; Skip / Replace.
- **Confirm dialog (460px):** generic title/body + Cancel / destructive action
  button; used for deleting luas, reverting fixes, clearing history, stats save
  with Steam restart, restoring launch options, removing SteamStub.
- **Toast:** bottom-right `#2a2a28` card with title/body, error border/colour,
  auto-dismiss 4s/6s.

---

## 6. Architecture (post-rewrite)

- `src/controller/` — **all UI-agnostic logic and state**
  - `state.rs`: `Page { Library, Game, Add, Fixes, Downloads, Settings,
    Sources }`, `GameTab { Overview, Depots, Achievements, Stats, Launch, Fixes }`,
    `GameMeta`, `LuaTile`, `SourceRowView`, per-page states, `ConfirmAction`,
    etc.
  - `mod.rs`: `Controller` (owns `AppCore`, `DownloadManager`, tokio runtime,
    task channel, watcher, cached image bytes, `game_tab`) + startup tasks, file
    watcher, startup URL handling, page switching, image fetch/disk cache,
    dropped paths.
  - `actions.rs` / `actions_ext.rs`: refreshes + per-game `GameMeta`/cover/depot
    prefetch, Discover search/source preview/add-to-library, `open_game`/
    `ensure_game_loaded`, downloads, vault/preset/depot version edits, stats,
    fixes, loader/mode, settings/cache, sources and confirm actions.
  - `util.rs`: formatting (`format_size_binary`, `format_playtime`, …),
    `game_cover_url`, app ID parsing, Lua text pin/addappid toggles.
- `src/ui/` — **pure GPUI presentation**
  - `mod.rs`: `run`, `AppView` shell/sidebar/search shortcut/optional art tint,
    timer tick polling controller tasks, screenshot/debug env hooks.
  - `inputs.rs`: `InputState`/`TextareaState` bindings + file/folder pickers.
  - `theme.rs`, `widgets.rs`, `icons.rs`, `assets.rs`, `overlays.rs`.
  - `pages/library.rs`, `game.rs`, `discover.rs`, `downloads.rs`, `fixes.rs`,
    `sources.rs`, `settings.rs`.
- Old egui UI, old per-page files and the old in-Steam store-page plugin/CEF
  injection UI remain removed.
- Debug/screenshot env hooks in `ui::run`:
  - `VIGILANTE_START_PAGE=library|game|add|fixes|downloads|sources|settings`
  - `VIGILANTE_START_TOOL_TAB=overview|depots|achievements|stats|launch|fixes`
  - `VIGILANTE_DEBUG_MODAL=onboarding|signin|hubcap|addsource|steam|playtime`
  - `VIGILANTE_DEBUG_BOUNDS=1`, `VIGILANTE_FIXED_BOUNDS=1` (1440×900)

---

## 7. Notes / known limitations

- Achievements/Stats/Launch screens show informative empty states until Steam
  has downloaded the game’s stats schema or `appinfo.vdf` cache; installed
  titles without those local files will not populate rows until launched in
  Steam.
- Steam restart behaviour remains only for the existing achievements/stats/
  launch-options file-save flows that require Steam closed; Lua/manifest/DRM
  changes and downloads never show a restart flow.
- Discover source rows reflect what the backend’s source check returns (e.g.
  Hubcap/LuaTools providers) rather than fixed mock names.
- Visual verification/screenshots were captured offscreen via Xvfb; the
  screenshots are client-area 1440×900 without window decorations.
