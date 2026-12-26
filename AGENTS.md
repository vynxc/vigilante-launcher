# Agent rules for Vigilante Launcher

- NEVER ask the user to restart Steam. Never stop or pause the chat to wait for, request, or schedule a Steam restart. Do not put "restart Steam" as a next step, prerequisite, or caveat in responses, docs, scripts, or tests.
- Before changing Linux Steam hook resolution, read `docs/signature-research.md`. Never reintroduce hard-coded module RVAs or single-build full-prologue signatures; use runtime RTTI/vtable resolution plus short wildcarded/call-site fallbacks, verify both `steamrt64/steamclient.so` and `linux64/steamclient.so` with `cargo run --bin freebooterctl -- verify-linux-hooks <path>`, and keep `docs/signature-research.md` updated with verified findings.
- Delete obsolete patterns, dead code, and outdated duplicates from the current tree once verified; git history preserves them.
- Naming: the app/package/binary/desktop/config identity is `vigilante-launcher` (Vigilante Launcher). Keep `LuaTools` names only for the LuaTools provider/API/auth surface (`LuaToolsApi`, `lua.tools`, provider labels/URLs, upstream evidence), never for the app or its install paths.
