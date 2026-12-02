#!/usr/bin/env bash
# Decides where a pull request's `Tauri build` runs (the `app-inputs` job in ci.yml): prints `true`
# when the change can affect the macOS app build or its bundle, `false` when it cannot.
#
#   app-bundle-inputs.sh <base> <head>   compare two commits
#   app-bundle-inputs.sh --self-test     check the rules against sample changes
#
# Any error exits non-zero, which ci.yml treats as `true` (the full macOS build).
set -euo pipefail

# Paths whose change can affect the macOS build: any crate's manifest or build script, the Cargo
# lockfile and config, the toolchain, pnpm's version and settings (root package.json,
# pnpm-workspace.yaml), the Tauri CLI's version (the app's package.json), every file at the top of
# the app's Tauri folder (tauri.conf.json and its platform variants, Info.plist, entitlements), its
# capabilities and icons, and this check and its workflow.
inputs='(^|/)Cargo\.(toml|lock)$|(^|/)build\.rs$|^rust-toolchain\.toml$|^\.cargo/|^package\.json$|^pnpm-workspace\.yaml$|^apps/desktop/package\.json$|^apps/desktop/src-tauri/([^/]+$|capabilities/|icons/)|^\.github/(workflows/ci\.yml|scripts/app-bundle-inputs\.sh)$'

# needs_macos <changed paths, one per line> <diff of pnpm-lock.yaml>
needs_macos() {
  local matched status=0
  # grep exits 1 when nothing matches and 2 on an error: only 1 means "no match".
  matched=$(grep -E "$inputs" <<< "$1") || status=$?
  if [ "$status" -gt 1 ]; then return 2; fi
  if [ -n "$matched" ]; then
    printf 'App bundle input changed: %s\n' $matched >&2
    echo true
    return
  fi
  # pnpm-lock.yaml changes with any package; only a Tauri CLI change matters here.
  status=0
  grep -q '@tauri-apps/cli' <<< "$2" || status=$?
  case "$status" in
    0) echo 'App bundle input changed: the Tauri CLI in pnpm-lock.yaml' >&2; echo true ;;
    1) echo 'No app bundle input changed' >&2; echo false ;;
    *) return 2 ;;
  esac
}

# Compares two commits. `--no-renames` lists a moved file under its old path too.
compare() {
  local changed lock
  changed=$(git diff --no-renames --name-only "$1" "$2")
  lock=$(git diff --no-renames "$1" "$2" -- pnpm-lock.yaml)
  needs_macos "$changed" "$lock"
}

self_test() {
  local failed=0
  expect() {
    local want=$1 got
    got=$(needs_macos "$2" "${3:-}" 2> /dev/null)
    if [ "$got" != "$want" ]; then
      printf 'FAIL: expected %s, got %s for:\n%s\n' "$want" "$got" "$2" >&2
      failed=1
    fi
  }
  expect false ''
  expect false 'apps/desktop/src/App.vue'
  expect false $'apps/desktop/src-tauri/src/lib.rs\ncrates/nakama-core/src/lib.rs'
  expect false $'packages/ui/src/Button.vue\npackages/ui/src/theme.css\npackages/ui/vitest.stories.config.ts'
  expect false 'packages/ui/package.json'
  expect false 'pnpm-lock.yaml' '+  vue@3.6.0:'
  expect true 'pnpm-lock.yaml' '+  '\''@tauri-apps/cli@2.13.0'\'':'
  expect true 'crates/nakama-core/Cargo.toml'
  expect true 'Cargo.lock'
  expect true 'crates/nakama-helper/build.rs'
  expect true 'rust-toolchain.toml'
  expect true 'package.json'
  expect true 'pnpm-workspace.yaml'
  expect true 'apps/desktop/package.json'
  expect true 'apps/desktop/src-tauri/tauri.macos.conf.json'
  expect true 'apps/desktop/src-tauri/Entitlements.plist'
  expect true 'apps/desktop/src-tauri/icons/icon.icns'
  expect true 'apps/desktop/src-tauri/capabilities/default.json'
  expect true '.github/workflows/ci.yml'

  # A file moved out of an input folder counts by its old path.
  local repo
  repo=$(mktemp -d)
  git -C "$repo" init -q
  mkdir -p "$repo/apps/desktop/src-tauri/icons" "$repo/assets"
  echo icon > "$repo/apps/desktop/src-tauri/icons/icon.icns"
  git -C "$repo" add -A
  git -C "$repo" -c user.name=ci -c user.email=ci@example.invalid commit -qm base
  git -C "$repo" mv apps/desktop/src-tauri/icons/icon.icns assets/icon.icns
  git -C "$repo" -c user.name=ci -c user.email=ci@example.invalid commit -qm move
  local got
  got=$(cd "$repo" && compare HEAD^ HEAD 2> /dev/null)
  rm -rf "$repo"
  if [ "$got" != true ]; then
    echo "FAIL: a file moved out of icons/ gave $got" >&2
    failed=1
  fi

  if [ "$failed" -ne 0 ]; then return 1; fi
  echo 'Self-test passed' >&2
}

case "${1:-}" in
  --self-test) self_test ;;
  *)
    if [ "$#" -ne 2 ]; then
      echo "usage: $0 <base> <head> | --self-test" >&2
      exit 2
    fi
    compare "$1" "$2"
    ;;
esac
