# Linux Steam hook resolution research (2026-12-25)

This document is the canonical trace for why Linux Steam hooks kept breaking
after client updates, how the new resolver works, what was verified, and how a
future agent should handle a new Steam build. Read this before changing
`src/linux_resolve.rs` or `crates/freebooter-injector/src/lib.rs`.

## TL;DR

The old Linux injector hard-coded:

- long full-prologue signatures for one SteamRT3 build (no fallback),
- the `CUserAppInfo` vtable RVA (`base + 0x34ac150`),
- the `CSteamEngine` global pointer RVA (`base + 0x36d1390`),
- the `CPackageInfoCache` subobject offset/vtable,
- a `CUser` byte flag offset (`0x24b8`).

Steam updates move RVAs, change compiler stack frames, and sometimes change
struct layouts. A single mismatch disabled ownership hooks completely and the
injector retried the same failing scan 600 times without diagnostics (the event
log history contains 71 attempts with `get_subscribed_apps: null` followed by
`steamclient.so hook install timed out`).

The fix (committed in `src/linux_resolve.rs` + injector integration):

1. **Dynamic RTTI/vtable resolution** for `CUser::GetSubscribedApps`,
   `CUser::CheckAppOwnership` (via `CUser::BIsSubscribedApp`), `CUserAppInfo`,
   `CPackageInfoCache`, and the `CUser::RunPendingLicensesCheck` license flag.
2. **Short structural/call-site signatures with wildcards** for the remaining
   non-virtual functions (`SpawnProcess`, `BuildDepotDependency`,
   `ReadDepotKeyFromRegistry`, `LoadPackage`, `GetManifestRequestCode`,
   `SendCallbackToPipe`).
3. **Scanning executable mappings only**, requiring a unique result, and
   rejecting ambiguous matches instead of hooking the first accidental hit.
4. **Rich diagnostics**: every resolution logs its strategy in
   `freebooter_app_hooks_resolved`, plus a `freebooter_linux_resolver` event
   with the live RTTI/vtable/flag results.
5. **Offline verifier**: `cargo run --bin freebooterctl -- verify-linux-hooks
   <steamclient.so>` runs the exact resolver against an ELF file with relocations
   applied, and the unit test `linux_resolve::tests::resolves_installed_steamclient_builds`
   runs against both local Steam flavors when present.

No hand-maintained module RVAs remain in the Linux app-hook path.

## Evidence of the breakage (before the fix)

Environment inspected:

- SteamRT3 x86_64: `~/.local/share/Steam/steamrt64/steamclient.so`
  - SHA-256 `37d6ff5736c986d1d1d1a7515af7bb5e21c07daf217747d41076b9ba975263ab`
  - GNU BuildID `8561ad9bb90005ed3ad8919fc3f040099b9565a3` (2026-12-21)
- Native linux64: `~/.local/share/Steam/linux64/steamclient.so`
  - SHA-256 `3fb3f98c04a068994e6532ac57ed66eced63eb5f67b0f8cdd7cf5ffb9fbb9eb8`
  - GNU BuildID `5e41d4e0fc9b48861044d4d3adea1d5197bf9740` (2026-12-21)
- Historical event log: `~/.local/state/steam-freebooter/events.jsonl`

What was actually broken on the 2026-12-21 update:

1. **Hard-coded vtables moved by `0x880` in `.rodata`**:
   - old `CUserAppInfo` object vptr `base + 0x34ac150`; current
     `CUserAppInfo` vtable address point is `base + 0x34ac9d0` (steamrt64) /
     `base + 0x32746e0` (linux64);
   - old `CPackageInfoCache` expected vptr `base + 0x34ac1f0`; current vtable
     address point is `base + 0x34aca70` (steamrt64) / `base + 0x3274780`
     (linux64).
   - Consequence: `find_user_app_info_object()` returned `None`, so
     `RequestAppInfoUpdate`/appinfo depot lookup failed. The event log had 96
     `freebooter_appinfo_depots_unavailable` entries and the old
     `freebooter_request_app_info_update_call` events stopped on the old vptr
     `...c150`.
2. **The `CSteamEngine` global pointer RVA moved**: reading `base + 0x36d1390`
   in the live 2026-12-21 process returned `0`, so
   `find_anonymous_package_via_engine()` could no longer find package 0.
3. **One long signature matched only SteamRT3**:
   - `CHECK_APP_OWNERSHIP_SIGS` matched SteamRT3 (`file offset 0x1a2fe00`) but
     had **0 matches** in `linux64/steamclient.so`;
   - `BUILD_DEPOT_DEPENDENCY_SIGS` also matched SteamRT3 but had 0 matches in
     `linux64/steamclient.so` because the stack frame size changed
     (`0x288` vs `0x298`);
   - `SPAWN_PROCESS_SIGS` needed two separate exact signatures for the frame size
     (`0x10e8` vs `0x10f8`).
   - `GET_SUBSCRIBED_APPS_SIGS` happened to match both builds, so why did old
     runs sometimes fail? The historical log shows `get_subscribed_apps: null`
     for attempts 45–79 on an earlier build, followed by a hook-install timeout:
     the single prologue pattern broke when the compiler changed the prologue.
4. **Wrong license-walk flag field**: `request_steam_license_update_walk()`
   wrote byte `1` at `CUser + 0x24b8`. In the current binaries `0x24b8` is an
   8-byte pointer field used by `CUser` (e.g. saved/restored around
   `0x1a37b19`/`0x1a39a4e`). The actual wrapper `CUser::RunPendingLicensesCheck`
   checks `CUser+0x2494` and `CUser+0x24f0`, clears `0x24f0`, then calls
   `BCheckUserLicensesUpdate` (`CUser+0x24f0` in both current flavors). Writing
   `0x24b8` was at best a no-op and potentially corrupted a pointer.

## How other tools do it (research notes)

### SLSsteam-Plus (`Hintay/SLSsteam-Plus`)

- `src/vtablescan.cpp` discovers `IClient*Map` vtables at runtime:
  1. scans `.data.rel.ro` for `[offset_to_top=0, typeinfo_ptr, slot0->.text]`;
  2. reads the Itanium typeinfo name and keeps only `<len>IClient<Foo>Map`;
  3. walks each slot's wrapper function and decodes the method-name string pair
     (`lea rdi,"IClientFoo"` then `lea rdi,"MethodName"`) to build a runtime
     `(interface, method) -> (vtable, slot)` map.
- This eliminates hard-coded vtable RVAs and slot indices. Remaining
  `res/patterns.toml` entries are still 32-bit signatures for `RunIPCFrame`
  etc.
- We ported the method-name decoder for x86-64 and verified it decodes all 261
  `IClientUserMap` slots (259 unique names; two slots share a name) and 16/16
  `IClientAppsMap` slots in both current x86-64 builds:
  - `BIsSubscribedApp` = 182, `GetSubscribedApps` = 183
    (we resolve these dynamically, not hard-code them);
  - `GetAppDataSection` = 5, `RequestAppInfoUpdate` = 7.

### `lirenzzzin/luatools-arch`

- Uses the same runtime vtable/typeinfo approach and documents that vtable slot
  indices drift between builds; it regenerates slot tables offline with
  `luatools-resolve`.
- Its README says concrete `CClient*` classes are stripped of RTTI. That is not
  true for the ELF builds inspected here: `CUser`, `CUserAppInfo`,
  `CSteamEngine`, `CPackageInfoCache`, and `CClientUnifiedServiceTransport` all
  have Itanium typeinfo/vtables discoverable via `.data.rel.ro` and
  `R_X86_64_RELATIVE` relocations. We verified their typeinfo names and
  `offset_to_top`/base-class records on both 2026-12-21 binaries.

### Original `steam-freebooter` (`vynxc/steam-freebooter`)

- `crates/sf-patterns` uses two good ideas that the old Linux injector lacked:
  - short anchors at call sites + `FollowMode::Relative` (follow `E8 rel32` to
    the real function entry);
  - `PrologueUpwards` for interior matches.
- Its `sf-patterns` crate is 32-bit (`55 89 E5` prologues) and had known drift
  (`RunIPCFrame` anchor broke between builds). The technique is still right;
  our x86-64 resolver uses `FollowMode::Relative` for
  `GetManifestRequestCode` and wildcarded short structural signatures for the
  remaining non-virtual hooks.

### OpenSteamTool / `steam-monitor` pattern channel

- `JYM34/steam-monitor` (branch `pattern`) and `OpenSteam001/steam-monitor`
  publish TOMLs keyed by `steamclient64.dll` SHA-256. Windows already consumes
  this channel; our local Dec 22 beta DLL
  (`86733271337f4da121be79dbf1112373ffe1dc96484e4f5d8882f4bdafe0a8b1`) has a
  valid 200 TOML on the channel.
- The same channel has **no Linux entries**: requests for the current Linux
  SHAs (`37d6ff...`, `3fb3f98c...`, and both 32-bit SHAs) returned 404 from both
  repos. `subsurfmod/LuaToolsLinux`'s fallback patterns are generic compiler
  prologues (`55 48 89 E5 ...`) that are not unique and its own manifest-hook
  loader rejects them. We did not rely on that channel for Linux.

### Local `SteamTools-linux`

- Inspected with `file`/`strings`: a stripped Go UI/API wrapper, not a useful
  embedded signature database. No pattern approach to borrow.

## Reverse-engineered details now implemented

`src/linux_resolve.rs` contains the pure resolver + a testable `MappedElf`
loader that maps an ELF64 file into a buffer and applies `R_X86_64_RELATIVE`
relocations. The injector calls the same functions on live `/proc/self/maps`.

### 1. Itanium RTTI chain (x86-64)

- Typeinfo name strings are mangled C++ names in `.rodata`, e.g. `5CUser\0`,
  `12CUserAppInfo\0`, `12CSteamEngine\0`, `17CPackageInfoCache\0`.
- `find_typeinfo` finds a pointer to the name string in `.data.rel.ro`
  (`typeinfo+8`), then validates the typeinfo's vtable pointer. This rejects
  relocation-table addends that also contain small vaddrs.
- `vtable_address_points` finds relocated pointers equal to the typeinfo
  address (`_ZTV` start + 8), validates `offset_to_top` (0 or small negative)
  and that slot 0 points into executable `.text`.
- `CUser` is a `__vmi_class_type_info`; its base record for `11IClientUser`
  has `0x20b802` (`offset = 0x20b8`, flags `0x02`). The `IClientUser`
  subobject vtable therefore has `offset_to_top = -0x20b8` (seen as
  `0xffffffffffffdf48` in both builds).
- The wrapper for `GetSubscribedApps` in the `IClientUser` secondary vtable is
  a thunk `sub rdi, 0x20b8; jmp CUser::GetSubscribedApps`; the resolver follows
  that thunk automatically.
- `CheckAppOwnership` is non-virtual. `CUser::BIsSubscribedApp` (slot 182)
  calls it and tests AL (`E8 rel32 84 C0 75 ...`). The resolver reads the
  freshly-resolved `BIsSubscribedApp` function and follows the first such call
  to `CheckAppOwnership`. This removes the need for a prologue signature for
  either function.
- `CUserAppInfo`: RTTI gives its vtable address point. `IClientAppsMap`
  wrapper-name decoding gives the `GetAppDataSection` / `RequestAppInfoUpdate`
  slots dynamically (falling back to the verified 5/7 only if name decoding
  ever fails). The live object is found by searching the captured `CUser`
  object first, then writable maps, for that vtable pointer.
- `CPackageInfoCache`: RTTI gives its vtable address point; the global object
  is found by scanning module writable + anonymous `.bss` mappings for that
  pointer. Its CUtlMap fields were validated against the live process and both
  offline builds:
  - map memory pointer at `cache + 0x38`;
  - map count at `cache + 0x2c` (node stride `0x20`, `CPackageInfo*` at node
    `+0x18`);
  - first node `package_id == 0` is the anonymous package (`idx 0` in the live
    process). Field reads use `/proc/self/mem` `pread` to stay race-safe.
- `CClientUnifiedServiceTransport` Cloud hook already used RTTI; it now also
  benefits from the same `ModuleMaps` executable/readable ranges (slot indices
  5/7/8 remain interface-slot constants tied to its vtable layout).

### 2. License-walk flag

- `CUser::RunPendingLicensesCheck` (wrapper at `0x1a384b0` steamrt64 /
  `0x1929ef0` linux64) contains:
  - lookup/profiler string `"CUser::RunPendingLicensesCheck"`;
  - two `cmp byte [rdi+disp32],0` checks (guard offset `0x2494`, trigger offset
    `0x24f0`);
  - `mov byte [rbx+disp32],0` clearing the trigger, then
    `call BCheckUserLicensesUpdate`.
- `resolve_license_flag` finds the wrapper by wildcarded signature and/or the
  string xref, extracts the second compare displacement, verifies the matching
  byte write, and returns `flag_offset` (`0x24f0` in both current builds).
  `request_steam_license_update_walk()` writes volatile `1` to
  `CUser + flag_offset`; it never writes `0x24b8` any more.
- Also fixed: `hk_send_callback_to_pipe_common` no longer writes its
  `CSteamEngine*` `this` into `CUSER_PTR` (that could corrupt the captured
  `CUser*` if `SendCallbackToPipe` ran before ownership hooks). `CUSER_PTR` is
  only populated from `CheckAppOwnership`/`GetSubscribedApps`.

### 3. Signature fallbacks and scanner hardening

- Signatures are scanned in **executable mappings only**, using the longest
  fixed byte run as anchor. A non-relative signature must have exactly one
  unique match; multiple matches are rejected (not first-hit).
- `GetManifestRequestCode` now resolves via a call-site anchor with
  `FollowMode::Relative`:
  `E8 ? ? ? ? 83 F8 01 0F 85 ? ? ? ? 31 F6 48 89 DF E8`
  (one match in each flavor; target verified).
- Stack frames / displacements are wildcarded for `SpawnProcess`,
  `BuildDepotDependency`, `ReadDepotKeyFromRegistry`, `LoadPackage`. Obsolete
  build-specific exact duplicates and the unverified 2026-11 check prologue were
  deleted from the current tree; the remaining fallback table is verified by
  the resolver test against both current client flavors.
- `FindDepotVectorGrow` / `FindGrowFromLoadPackage` now validate targets
  against live module executable ranges instead of hard-coded address bounds.
- `find_user_app_info_object`, `RequestAppInfoUpdate`, `find_appinfo_depots`,
  `find_anonymous_package_via_engine`, and the license flag no longer contain
  any module RVA/global pointer constants.

## Verification record (2026-12-25)

All checks were run from `/mnt/ALPH/code/vigilante-launcher` on this machine.

### Offline ELF resolver against both current builds

```bash
cargo run --bin freebooterctl -- verify-linux-hooks \
  ~/.local/share/Steam/steamrt64/steamclient.so
cargo run --bin freebooterctl -- verify-linux-hooks \
  ~/.local/share/Steam/linux64/steamclient.so
```

Both printed `status=ok`. Results (offset relative to module base):

| Hook | steamrt64 | strategy | linux64 | strategy |
|---|---|---|---|---|
| CheckAppOwnership | `0x1a30e00` | RTTI `CUser::BIsSubscribedApp->CheckAppOwnership` | `0x19227c0` | RTTI same |
| GetSubscribedApps | `0x1a26640` | RTTI CUser vtable thunk | `0x1917e00` | RTTI same |
| SpawnProcess | `0x1a64700` | `spawn-wild-x86_64` (1) | `0x1955b40` | same |
| BuildDepotDependency | `0x1198dc0` | `build-depot-wild-x86_64` (1) | `0x10cca80` | `build-depot-wild-x86_64` (1) |
| ReadDepotKeyFromRegistry | `0x1a1e130` | `read-depot-key-wild-x86_64` (1) | `0x190f7d0` | same |
| LoadPackage | `0x117c180` | `load-package-wild-x86_64` (1) | `0x10afe00` | same |
| GetManifestRequestCode | `0x14e38a0` | `req-code-callsite-x86_64` (1) | `0x140df80` | same |
| SendCallbackToPipe | `0x11b7c40`, `0x11b7dc0` | 2 matches | `0x10ea480`, `0x10ea600` | 2 matches |
| CUserAppInfo vtable | `0x34ac9d0` | slots decoded from IClientAppsMap (`5`,`7`) | `0x32746e0` | same |
| CPackageInfoCache vtable | `0x34aca70` | RTTI | `0x3274780` | RTTI |
| License flag | wrapper `0x1a384b0`, flag `0x24f0` | signature wrapper | wrapper `0x1929ef0`, flag `0x24f0` | same |

Unit test output (`cargo test -p freebooter-core linux_resolve -- --nocapture`)
also passes and asserts both local builds resolve all hooks, two callback pipes,
dynamic slots 5/7, package-cache RTTI, and flag offset `0x24f0`, plus the
`CUser::RunPendingLicensesCheck` string xref.

### Live mapped-module harness

A small test binary named `steam` was built in `/tmp` that `dlopen`s the real
`steamclient.so` and sleeps while `target/debug/libfreebooter_injector.so` is
`LD_PRELOAD`ed with isolated `FREEBOOTER_*` temp dirs. This tests the actual
`/proc/self/maps` runtime path, not just the offline image:

- SteamRT3 build: resolved on the first mapped attempt (attempt 0 or 1
  depending on hook-thread timing) via the same RTTI/signature strategies
  above; all 2 required ownership detours + 5 optional app hooks + 2 callback
  detours installed; Cloud hook installed.
- Linux64 build: resolved on the first mapped attempt as well; all app hooks
  installed; callback count 2.
- The new `freebooter_linux_resolver` event on SteamRT3 reported:
  - `CUserAppInfo` vtable offset `0x34ac9d0`, slots 5/7 from decoded names;
  - `CPackageInfoCache` vtable offset `0x34aca70` and live object found via the
    module writable/BSS vtable scan;
  - `CUser::RunPendingLicensesCheck` wrapper offset `0x1a384b0`, flag `0x24f0`.

### Live running Steam process checks

Read-only `/proc/4998/maps` + `/proc/4998/mem` (current Steam client process,
2026-12-21 build) showed:

- `CUserAppInfo` vtable address point (`base+0x34ac9d0`) found as the vptr of
  the embedded object in the captured `CUser` object;
- `CSteamEngine` vtable pointer unique in module `.bss`;
- `CPackageInfoCache` vtable pointer unique at module `.bss` object; reading
  CUtlMap fields yielded `count=90`, a valid heap memory pointer, and
  `CPackageInfo` with `package_id==0` at index 0;
- `CUser::RunPendingLicensesCheck` wrapper has the expected byte checks at
  `0x2494`/`0x24f0`, confirming the old `0x24b8` write was wrong.

### Workspace checks / build

- `cargo fmt --all --check` passes.
- `cargo test --workspace` passes (including the live-binary resolver test).
- `cargo build --release -p freebooter-injector` succeeds; release injector is
  copied to `crates/vigilante-launcher/vendor/freebooter/lib64/libfreebooter_injector.so`.
- `cargo check --target x86_64-pc-windows-gnu -p freebooter-windows-core`
  still passes (Linux resolver module is cfg'd to Linux).
- Release build (`target/release/libfreebooter_injector.so`, 3.3 MB) was
  verified with the same isolated `steam` dlopen harness on both flavors:
  both resolved on the first mapped attempt (0/1 due to thread timing), all
  hooks installed, and `freebooter_linux_resolver` reported the expected
  vtable offsets and flag `0x24f0` (wildcarded `*-wild-x86_64` strategies).
- `vigilante-launcher` release was rebuilt, installed to `~/.local/bin/vigilante-launcher`, and
  `vigilante-launcher freebooter install-bundled` installed the new runtime marker
  `vigilante-2026.12.25-rtti-resolver-clean-x86_64`; installed runtime/vendor hashes
  match.
- Agents must never ask the user to restart Steam or pause work waiting for a
  restart. The installed runtime is written to the configured Steam-freebooter
  layout; future client processes pick it up automatically. The new injector
  was verified against the same on-disk Steam binaries in the offline and live
  dlopen harnesses above without asking for any restart.

## What is guaranteed / limits

- Verified on the two currently installed x86-64 Steam client flavors
  (SteamRT3 and native linux64) and against the live installed runtime layout.
  Future Valve builds can still rename RTTI typeinfo/log strings or change
  internal struct layouts (`CPackageInfoCache` CUtlMap internals, `CUser`
  field offsets other than the resolved license flag), so "100%" here means:
  all update-sensitive axes that caused the recurring breakage are now
  discovered at runtime or wildcarded, failures are isolated fail-open, and
  unresolved items are visible in events with strategy names.
- Remaining layout constants are validated and minimal:
  - `CPackageInfoCache` CUtlMap offsets `0x38`/`0x2c`/`0x18` and
    `CPackageInfo` vector offsets `0x40`/`0x48`/`0x50`;
  - Cloud `CClientUnifiedServiceTransport` interface slots 5/7/8 (vtable
    located via RTTI; slot order belongs to the interface);
  - x86 (32-bit) signatures remain the legacy prologue set; current work and
    verification target x86-64. `verify-linux-hooks` is ELF64-only.
- Windows already uses a different, hash-keyed path: embedded verified patterns
  + cached/online `JYM34/steam-monitor` TOMLs keyed by `steamclient64.dll`
  SHA-256. Its local Dec 22 beta DLL (`867332...`) has a valid online TOML; no
  Linux patterns exist in that channel.

## Playbook for the next Steam update

1. Run `cargo run --bin freebooterctl -- verify-linux-hooks <path>` on the new
   `steamrt64/steamclient.so` and `linux64/steamclient.so` before touching code.
   Check which strategies are `unresolved`.
2. If RTTI failed, inspect the ELF `.rodata` typeinfo names with
   `strings`/`readelf` and update the class name constants in
   `src/linux_resolve.rs` (e.g. `5CUser`, `14IClientUserMap`). If wrapper
   method names changed, inspect the wrappers with `objdump -d` around the
   string `lea` pairs.
3. For a failed non-virtual hook, prefer a short call-site anchor with
   `FollowMode::Relative` (find a unique `E8 rel32` + post-call test sequence)
   or a structural prologue with wildcarded frame sizes; add it to the
   per-hook `*_SPECS` list, keeping known-good entries as fallbacks. Never
   hard-code a module RVA in injector code.
4. Verify both flavors with `verify-linux-hooks`; run
   `cargo test -p freebooter-core linux_resolve -- --nocapture`; run
   `cargo test --workspace`; run the isolated `steam` dlopen harness if runtime
   mapping behavior might have changed.
5. Rebuild `freebooter-injector` in release, copy
   `target/release/libfreebooter_injector.so` to
   `crates/vigilante-launcher/vendor/freebooter/lib64/libfreebooter_injector.so`, bump
   `BUNDLED_VERSION` in `crates/vigilante-launcher/src/freebooter.rs`, rebuild/install
   `vigilante-launcher`, run `vigilante-launcher freebooter install-bundled`, and record any new
   findings in this file before committing/pushing.
