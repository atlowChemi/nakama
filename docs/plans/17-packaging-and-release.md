# Plan 17: Packaging and release

PRD: [17 Packaging and release](../prd/17-packaging-and-release.md)

### PKG-P1 · Probe: signing, notarization and updates

- **Kind:** probe
- **Stage:** M5
- **Blocked by:** FND-3
- **Build:** Sign the Tauri skeleton with a Developer ID certificate, hardened runtime and the helper
  inside `Contents/MacOS`, notarize and staple a `.dmg`, and run it on a clean macOS user. Check login
  item and notifications in the signed build (with SHL-P1's notes). Try the Tauri updater between two
  versions.
- **Touches:** `docs/probes/PKG-P1-signing.md`
- **Tests:** `codesign`, `spctl` and notarization outputs recorded.
- **Done when:** The write-up lists the entitlements and steps PKG-2 automates.

### PKG-P2 · Probe: the name

- **Kind:** probe
- **Stage:** parallel
- **Blocked by:** none
- **Build:** Check whether Nakama is free enough as an app name and domain, given Heroic Labs'
  open-source game server of the same name: search results, trademarks, app stores, Homebrew casks and
  candidate domains.
- **Touches:** `docs/probes/PKG-P2-name.md`
- **Tests:** None (research).
- **Done when:** The maintainer decides to keep or change the name, and the bundle id and domain
  follow.

### PKG-1 · Bundled helper and app icon

- **Kind:** task
- **Stage:** M5
- **Blocked by:** PKG-P1, HKH-1
- **Build:** Ship the `nakama` helper inside the app bundle, signed with it, at the path the guard
  script and MCP entry use; app icon set from the Icon board (dark default, light variant).
- **Touches:** `apps/desktop/src-tauri/tauri.conf.json`, build scripts, icon assets
- **Tests:** PRD 17 AC-2 on a built bundle.
- **Done when:** A built app runs hooks through its bundled helper.

### PKG-2 · Release workflow

- **Kind:** task
- **Stage:** M5
- **Blocked by:** PKG-1, PKG-P2
- **Build:** A tag-triggered workflow that builds, signs, notarizes, staples and publishes the `.dmg`
  with release notes; secrets only in GitHub Actions.
- **Touches:** `.github/workflows/release.yml`
- **Tests:** PRD 17 AC-1 and AC-4 on a pre-release tag.
- **Done when:** A tag produces an installable release.

### PKG-3 · Updates

- **Kind:** task
- **Stage:** M5
- **Blocked by:** PKG-2
- **Build:** The Tauri updater with signed manifests, hosted per the Q13 decision, with a setting to
  check for updates or not.
- **Touches:** `apps/desktop/src-tauri/**`, the release workflow
- **Tests:** PRD 17 AC-3 between two pre-releases.
- **Done when:** An installed version updates in place and integrations keep working.

### PKG-4 · Versioning, changelog and uninstall docs

- **Kind:** task
- **Stage:** M5
- **Blocked by:** PKG-2
- **Build:** Versioning scheme and changelog generation (for example Changesets), release notes
  template, and uninstall instructions (PRD 17 FR-8).
- **Touches:** `.changeset/` or equivalent, `docs/`
- **Tests:** A dry-run release produces the expected changelog entry.
- **Done when:** The release process is documented and repeatable.
