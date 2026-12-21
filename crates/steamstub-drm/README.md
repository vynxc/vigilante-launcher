# steamstub-drm

Standalone SteamStub v3 unpacking crate used by Steam Freebooter.

This repository intentionally keeps the unpacking behavior equivalent to the
old `sf-steamstub` crate while making it independently buildable and testable.

## Commands

```sh
just ci
```

Linux shipping support is limited to `i686-unknown-linux-gnu`. Windows targets
are checked in CI so the crate stays portable for the Windows-first structure.
