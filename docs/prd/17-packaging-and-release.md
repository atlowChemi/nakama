# PRD 17: Packaging and release

## Goal

Nakama installs from a signed, notarized `.dmg` without Gatekeeper warnings, carries its helper at a
stable path the installer can point to, and updates in place.

## User stories

- As a user, I download a `.dmg`, drag Nakama to Applications, and open it without security warnings.
- As a user, updates arrive in place and my integrations keep working afterwards.
- As the maintainer, a tag produces a release with no manual signing steps.

## Functional requirements

- **FR-1** A Developer ID signed, notarized and stapled `.dmg`, with the hardened runtime. The app is
  not sandboxed, since it must edit other tools' configs and read their transcripts. Bundle
  identifier `dev.atlow.nakama` (spec question Q6), renamed only if the name probe requires it.
- **FR-2** The `nakama` helper ships inside the bundle (as in the design:
  `Nakama.app/Contents/MacOS/nakama`), signed with the app, so the guard script and MCP entry can point
  to it.
- **FR-3** Install location changes and updates are handled by the installer's verify and repair step
  (PRD 05, FR-6).
- **FR-4** Updates use the Tauri updater with signed update manifests. Where updates are hosted, and
  whether checking for updates counts as network egress the spec forbids, is spec question Q13.
- **FR-5** A release workflow on tag builds, signs, notarizes and publishes the `.dmg` and update
  manifest, with release notes from the changelog.
- **FR-6** macOS 15 Sequoia or later, Apple Silicon only (spec question Q20), stated on the download
  page and enforced by the bundle's minimum system version.
- **FR-7** The app name, bundle identifier and icon are final before the first public release (name
  probe).
- **FR-8** An uninstall section in the docs: Disconnect integrations, then delete the app; the guard
  keeps sessions safe if the user skips the first step.

## Acceptance criteria

- **AC-1** On a clean Mac (or VM), the downloaded `.dmg` opens and the app launches with no Gatekeeper
  warning; `spctl --assess` and `codesign --verify --deep --strict` pass, and the notarization ticket
  is stapled.
- **AC-2** The bundled helper runs from the guard script on a machine with only the released app
  installed.
- **AC-3** Updating from version N to N+1 keeps integrations connected and sessions reporting.
- **AC-4** The release workflow runs end to end from a tag with secrets in GitHub Actions only.
- **AC-5** Deleting the app without disconnecting leaves Claude Code sessions working (hooks exit 0).

## Out of scope

- Mac App Store distribution (the sandbox rules it out).
- Windows and Linux builds.

## Dependencies

- PRD 01 (build), PRD 04 (helper), PRD 05 (repair on launch), PRD 06 (login item behaviour in signed
  builds).

## Untested assumptions it depends on

- **Build:** signing and notarization (and login item and notifications behaving the same in signed
  builds).
- **Name:** is Nakama free enough as an app name and domain, given Heroic Labs' open-source game
  server of the same name?

## Open questions

- Q13 (updater egress and hosting).
