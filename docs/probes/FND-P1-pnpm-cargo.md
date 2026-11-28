# FND-P1: pnpm Cargo support with a Tauri 2 workspace

- **Date and versions:** 2026-11-28. macOS 26.4.1 on Apple Silicon, Xcode installed. pnpm 12.23.0,
  rustup 1.29.1, Rust 1.98.0, Tauri 2.12 (crate 2.12.7, `@tauri-apps/api` 2.12.5), Vue 3.5 with the
  `vue-ts` template from create-tauri-app 4.7.5.
- **Issue:** [#1](https://github.com/atlowChemi/nakama/issues/1)
- **Question:** Does `pnpm install` with `cargo.enabled` and a `rust-toolchain.toml` install the
  toolchain and crates of a Cargo workspace containing a Tauri 2 app, does `pnpm tauri dev` run it,
  and does `cargo build` still work without pnpm? (Also spec question Q26: does the feature exist?)

## Setup

A throwaway workspace laid out as PRD 01 proposes:

```
pnpm-workspace.yaml      packages: apps/*; cargo: { enabled: true }
package.json             root scripts (tauri, cargo:build, cargo:version)
rust-toolchain.toml      channel = "1.98.0", profile = "default"
Cargo.toml               [workspace] members = crates/*, apps/desktop/src-tauri; [profile.release]
crates/nakama-schema     library (serde)
crates/nakama-core       library depending on nakama-schema (serde_json), one unit test
apps/desktop             create-tauri-app vue-ts template; src-tauri depends on nakama-core
```

"Clean machine" was simulated in a shell with `~/.cargo/bin` removed from `PATH` (no `cargo`, `rustc`
or `rustup` reachable) and empty `CARGO_HOME` and `RUSTUP_HOME`. A second run used an empty pnpm store
(`--store-dir`) to time a cold install. A true fresh macOS user account was not used.

## Observations

| Check                                                                 | Result                                                                                                                              |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Feature exists (Q26)                                                  | Yes. Cargo support since pnpm 12.4, toolchain install since 12.11. The docs mark it experimental.                                   |
| `pnpm install` with no Rust on the machine                            | Installed Rust 1.98.0 into pnpm's store, linked it at `.pnpm/rust`, vendored about 211 crates into `.pnpm/crates`, about 60 s.        |
| Managed Cargo config                                                  | Wrote an optional `[[include]]` of `.pnpm/crates/config.toml` into `.cargo/config.toml`, between `pnpm-managed cargo sources` markers. |
| Toolchain through pnpm                                                | `pnpm run` and `pnpm exec` find `cargo`, `rustc`, `clippy` and `rustfmt` from the linked 1.98.0 toolchain.                             |
| `pnpm exec cargo test -p nakama-core`                                 | Passes.                                                                                                                             |
| `pnpm tauri build --debug --no-bundle` (no rustup)                    | Builds the app (about 24 s incremental after the first compile).                                                                     |
| `pnpm tauri dev` (no rustup)                                          | The Vite server starts and the app window process is up about 22 s after launch.                                                     |
| `cargo build --workspace` with rustup, without pnpm                   | Builds (about 41 s); rustup honours `rust-toolchain.toml` (1.98.0 "overridden by rust-toolchain.toml").                              |
| Cold install with an empty pnpm store                                 | About 19 s on this machine (pnpm's download cache was warm), store grew to 1.8 GB for npm packages, crates and the toolchain.          |

### Problems found

1. **Tauri versions drifted apart on a release day.** With the template's floating `^2` ranges, pnpm
   locked the `tauri` crate at 2.13.0 (published 5 hours earlier) but `@tauri-apps/api` at 2.12.5,
   because pnpm's default `minimumReleaseAge` (1,440 minutes) held back the 7-hour-old npm 2.13.0.
   The crate side evidently is not covered by that guard. `tauri build` then refused to run: "Found
   version mismatched Tauri packages". Pinning the crate to `~2.12` fixed it.
2. **The toolchain is resolved through the configured store.** In a copy installed with a one-off
   `--store-dir`, plain `pnpm exec cargo` said "cargo not found" until the same `--store-dir` was
   passed. With the default store this never happens; a custom store must be set in
   `pnpm-workspace.yaml` (`storeDir`), not per command. (The `npm_config_store_dir` environment
   variable was also ignored by pnpm 12.)
3. **Store size.** One workspace's store reached 1.8 GB (the Rust toolchain plus about 350 crates
   plus npm packages). Worth knowing for CI caching.

## Answer

**Keep pnpm as the single entry point.** `pnpm install` brings in the pinned Rust toolchain and every
crate on a machine without rustup, `pnpm tauri dev` and `pnpm tauri build` run against it, and plain
Cargo with rustup keeps working on the same workspace. The fallback (plain Cargo plus rustup) is
confirmed to work but is not needed.

## Consequences

For FND-1 and later tasks:

- **Pin Tauri in lockstep.** Pin the `tauri` crate and `@tauri-apps/api`, `@tauri-apps/cli` and the
  plugins to the same minor version (for example `~2.12` in `Cargo.toml` and `~2.12.0` in
  `package.json`), commit both lockfiles, and update them together in one pull request.
- **Pin Rust exactly** in `rust-toolchain.toml` (`channel = "1.98.0"`, `profile = "default"` so
  clippy and rustfmt come with it); a moving channel is re-checked daily.
- **Git:** ignore `.pnpm/`; commit `.cargo/config.toml` with pnpm's managed block (Cargo 1.95 and
  later read it; without `.pnpm` it is skipped and Cargo fetches from crates.io as usual).
- **CI:** no separate Rust setup step; cache pnpm's store keyed on `pnpm-lock.yaml`, `Cargo.lock` and
  `rust-toolchain.toml`, and expect a large cache.
- **Experimental:** pnpm warns that the settings and layout may change. Keep the Cargo workspace valid
  on its own (as PRD 01 FR-1 requires) so the fallback stays one documented step away.
- **Spec question Q26** is answered: the feature exists and works for this layout.
