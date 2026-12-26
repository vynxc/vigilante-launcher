set shell := ["bash", "-eu", "-o", "pipefail", "-c"]

fmt:
    cargo fmt --all --check

lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --target x86_64-pc-windows-gnu --workspace --exclude freebooter-injector --all-targets -- -D warnings
    cargo clippy --target i686-unknown-linux-gnu -p freebooter-injector --all-targets -- -D warnings

test:
    cargo test --workspace --all-targets

build-vigilante-launcher:
    cargo build --release -p vigilante-launcher

build-linux-i686:
    cargo build --release --target x86_64-unknown-linux-gnu
    cargo build --release --target x86_64-unknown-linux-gnu -p freebooter-injector
    cargo build --release --target i686-unknown-linux-gnu
    cargo build --release --target i686-unknown-linux-gnu -p freebooter-injector

check-windows:
    cargo check --target x86_64-pc-windows-gnu --workspace --exclude freebooter-injector
    cargo check --target i686-pc-windows-gnu -p freebooter-core

smoke-steam:
    cargo run --bin freebooterctl -- steam-probe

config-init:
    cargo run --bin freebooterctl -- config-init

hubcap-configured:
    cargo run --bin freebooterctl -- hubcap-configured

install-linux-i686:
    scripts/install-linux-i686.sh

verify-live-steam log="":
    scripts/verify-live-steam.sh "{{log}}"

smoke-injector:
    tmp="$(mktemp -d)"; \
    mkdir -p "$tmp/steam/depotcache" "$tmp/lua" "$tmp/config" "$tmp/bin"; \
    printf 'abcdefgh' > "$tmp/steam/depotcache/100_12345.manifest"; \
    printf 'setManifestid(100, "12345", "678")\n' > "$tmp/lua/test.lua"; \
    cp /bin/true "$tmp/bin/steam"; \
    cargo build -p freebooter-injector; \
    FREEBOOTER_EVENT_LOG="$tmp/events.jsonl" FREEBOOTER_CONFIG_DIR="$tmp/config" FREEBOOTER_LUA_DIR="$tmp/lua" FREEBOOTER_STEAM_DIR="$tmp/steam" LD_PRELOAD="$PWD/target/debug/libfreebooter_injector.so" "$tmp/bin/steam"; \
    cargo run --bin freebooterctl -- verify-event-log "$tmp/events.jsonl"

smoke-hot-reload:
    tmp="$(mktemp -d)"; \
    mkdir -p "$tmp/steam/depotcache" "$tmp/lua" "$tmp/config" "$tmp/bin"; \
    printf 'abcdefgh' > "$tmp/steam/depotcache/100_12345.manifest"; \
    printf 'setManifestid(100, "12345", "678")\n' > "$tmp/lua/test.lua"; \
    cargo build --bin freebooter-preload-smoke; \
    cargo build -p freebooter-injector; \
    cp "$PWD/target/debug/freebooter-preload-smoke" "$tmp/bin/steam"; \
    FREEBOOTER_EVENT_LOG="$tmp/events.jsonl" FREEBOOTER_CONFIG_DIR="$tmp/config" FREEBOOTER_LUA_DIR="$tmp/lua" FREEBOOTER_STEAM_DIR="$tmp/steam" FREEBOOTER_PRELOAD_SMOKE_SLEEP_MS=3500 LD_PRELOAD="$PWD/target/debug/libfreebooter_injector.so" "$tmp/bin/steam" & \
    pid="$!"; \
    sleep 1; \
    printf 'setManifestid(100, "12345", "999")\n' > "$tmp/lua/test.lua"; \
    wait "$pid"; \
    cargo run --bin freebooterctl -- verify-event-log "$tmp/events.jsonl"; \
    grep -q '"event":"freebooter_lua_hot_reload"' "$tmp/events.jsonl"; \
    grep -q '"100":999' "$tmp/events.jsonl"

smoke-injector-i686:
    tmp="$(mktemp -d)"; \
    mkdir -p "$tmp/steam/depotcache" "$tmp/config/lua" "$tmp/bin"; \
    printf 'abcdefgh' > "$tmp/steam/depotcache/100_12345.manifest"; \
    printf 'setManifestid(100, "12345", "678")\n' > "$tmp/config/lua/test.lua"; \
    cargo build --release --target i686-unknown-linux-gnu --bin freebooter-preload-smoke; \
    cargo build --release --target i686-unknown-linux-gnu -p freebooter-injector; \
    cp "$PWD/target/i686-unknown-linux-gnu/release/freebooter-preload-smoke" "$tmp/bin/steam"; \
    FREEBOOTER_EVENT_LOG="$tmp/events.jsonl" FREEBOOTER_CONFIG_DIR="$tmp/config" FREEBOOTER_STEAM_DIR="$tmp/steam" LD_PRELOAD="$PWD/target/i686-unknown-linux-gnu/release/libfreebooter_injector.so" "$tmp/bin/steam"; \
    cargo run --bin freebooterctl -- verify-event-log "$tmp/events.jsonl"; \
    grep -q '"arch":"i686"' "$tmp/events.jsonl"; \
    grep -q '"config_loaded":true' "$tmp/events.jsonl"; \
    grep -q '2592160' "$tmp/events.jsonl"

ci: fmt lint test build-linux-i686 check-windows smoke-injector smoke-hot-reload smoke-injector-i686

act-ci:
    act pull_request -j ci --container-architecture linux/amd64
