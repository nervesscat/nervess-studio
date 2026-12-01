# Everyday commands. `make dev` is the one to remember: the studio server plus the UI with hot
# reload. See docs/BUILDING.md for toolchains and system packages.

TAURI ?= npx --yes @tauri-apps/cli@2

.PHONY: help dev server ui ui-deps ui-build check check-windows test soak fmt desktop desktop-check bundle bundle-linux single-binary bundle-banks plugin clean

help: ## List the targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  make %-14s %s\n", $$1, $$2}'

# `make dev PROFILE=--release` builds the server optimised for heavy projects (dev builds are
# already optimised enough for real-time audio; see Cargo.toml's [profile.dev]).
PROFILE ?=

dev: ## Studio server + Vite dev server (UI at http://localhost:5173); PROFILE=--release for speed
	@PROFILE="$(PROFILE)" scripts/dev.sh

server: ## Just the studio server on 7340, serving ui/dist if built (PROFILE=--release)
	cargo run -p studio-server $(PROFILE)

ui-deps:
	cd ui && pnpm install --frozen-lockfile

ui: ui-deps ## Just the UI dev server (expects a studio on 7340)
	cd ui && pnpm dev

ui-build: ui-deps ## Build the UI into ui/dist
	cd ui && pnpm build

fmt: ## Format Rust
	cargo fmt --all

check: ui-deps ## What CI checks: fmt, clippy, tests, typecheck, UI tests
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D clippy::correctness -D clippy::suspicious
	cargo test --workspace
	cd ui && pnpm typecheck && pnpm test

check-windows: ## Cross-compile for Windows (workspace and shell) and run the tests under wine
	scripts/check-windows.sh

test: ## Rust and UI tests
	cargo test --workspace
	cd ui && pnpm test

# Ten minutes by default; SOAK_SECONDS=3600 for an hour, SOAK_SEED=<n> to replay a run.
SOAK_SECONDS ?= 600
# Then the server under eight concurrent clients for this long.
SERVER_STRESS_SECONDS ?= 120

soak: ## Realtime engine soak, then the server under concurrent clients (SOAK_SECONDS, SOAK_SEED)
	SOAK_SECONDS=$(SOAK_SECONDS) cargo test -p studio-bench --test soak -- --nocapture
	SERVER_STRESS_SECONDS=$(SERVER_STRESS_SECONDS) cargo test -p studio-e2e --test server_stress -- --nocapture

# The starter sample sets (about 30 MB) fetched from their pinned URLs and hash-checked into
# build/soundbanks, which the bundles carry. Offline it still makes the folder and says what is
# missing (the app then lists those sets as downloads); `REQUIRE=--require` fails instead.
REQUIRE ?=
bundle-banks: ## Fetch the starter sample sets into build/soundbanks (REQUIRE=--require: fail offline)
	cargo run --release -p studio-soundbank --bin bundle-banks -- --out build/soundbanks $(REQUIRE)

# Nervess Soundbank, the instrument plugin (CLAP and VST3), built in release into build/plugins
# for the packages to install (Linux for now; see scripts/bundle-plugin.sh).
plugin: ## Nervess Soundbank as CLAP and VST3 in build/plugins (release)
	scripts/bundle-plugin.sh

# The .deb carries the plugin; Windows and macOS bundles do not (and a Windows make may not run
# the script), so only the Linux bundle targets wait for it.
ifeq ($(OS),Windows_NT)
PLUGIN_DEP :=
else
PLUGIN_DEP := plugin
endif

desktop: ui-build bundle-banks ## Run the desktop app (debug build)
	cd src-tauri && cargo run

# Needs xvfb, dbus, xdotool, playerctl and curl; the Wayland run also weston (skipped without).
# DESKTOP_BIN is where cargo puts the debug build (set it if CARGO_TARGET_DIR is elsewhere).
DESKTOP_BIN ?= src-tauri/target/debug/nervess-studio-desktop
desktop-check: ui-build bundle-banks ## Build the desktop app and run its headless checks (X11, Wayland HiDPI, desktop integration)
	cd src-tauri && cargo build
	scripts/smoke-desktop.sh $(DESKTOP_BIN)
	if command -v weston >/dev/null; then scripts/smoke-wayland.sh $(DESKTOP_BIN) 2; else echo "weston not installed: no Wayland run"; fi
	scripts/check-desktop-linux.sh $(DESKTOP_BIN)

bundle: ui-build bundle-banks $(PLUGIN_DEP) ## Desktop bundles for this platform (src-tauri/target/release/bundle)
	cd src-tauri && $(TAURI) build

bundle-linux: ui-build bundle-banks plugin ## AppImage and .deb only (the .deb carries the plugin)
	cd src-tauri && $(TAURI) build --bundles appimage,deb

single-binary: ui-build bundle-banks ## Release server binary with the UI and the starter sample sets inside (target/release/nervess-studio)
	cargo build --release -p studio-server --features embed-ui,embed-banks

clean: ## Remove build outputs
	cargo clean
	cd src-tauri && cargo clean
	rm -rf ui/dist
