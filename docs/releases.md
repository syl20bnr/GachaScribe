# Publishing GachaScribe

The [release workflow](../.github/workflows/release.yml) builds seven packages
and publishes them when a tag such as `v0.2.0` is pushed. The tag must match the
version in the root `Cargo.toml`.

Installed copies read
`https://github.com/syl20bnr/GachaScribe/releases` without an
account. That repository must be public for them to find an update.

## Before the first release

1. Add two fine-grained GitHub tokens as repository Actions secrets. Give each
   token read-only **Contents** access to its private repository.
   - `UEYE_READ_TOKEN` for `tracel-ai/ueye`, including the vendored tag Cargo fetches.
   - `METABOLIC_READ_TOKEN` for `tracel-ai/metabolic`.
2. Check that Metabolic's license, `AGPL-3.0-only OR LicenseRef-Commercial`,
   allows the engine to be distributed the way you intend. GachaScribe has no
   license file of its own yet.

## Each release

1. Rename `## Unreleased` in [CHANGELOG.md](../CHANGELOG.md) to the version, for
   example `## 0.2.0`. The update page shows these notes, grouped by
   `### Nouveautés`, `### Améliorations`, `### Corrections` and
   `### Maintenance`. Without an entry, GitHub writes the notes.
2. Set the same version in the root `Cargo.toml` and refresh `Cargo.lock`.
3. Commit, tag and push the tag.

The [setup action](../.github/actions/setup/action.yml) names the Ueye and
Metabolic revisions a release is built on. Move them when the local checkouts
move, together with the revision of Burn in `engine/Cargo.toml` and the lock
files. A revision must be pushed to be fetched.

## Signing

Each system is signed when its secrets are set in **Settings → Secrets and
variables → Actions**, and packaged unsigned when none is. A partial set stops
the release. Once a signed version is out, keep the same identity: an installed
copy refuses an update from another one.

| Secret | Value |
| --- | --- |
| `WINDOWS_PFX_BASE64`, `WINDOWS_PFX_PASSWORD` | A PFX with one code signing identity, in Base64, and its password |
| `MACOS_P12_BASE64`, `MACOS_P12_PASSWORD` | The Developer ID Application certificate and its key, in Base64, and its password |
| `MACOS_TEAM_ID`, `MACOS_APPLE_ID`, `MACOS_APP_PASSWORD` | The Apple team, an account that can notarize for it, and an app-specific password |
| `MACOS_SELF_SIGNED_P12_BASE64`, `MACOS_SELF_SIGNED_P12_PASSWORD` | Without a Developer ID, a self-signed certificate |

macOS ties the permission to record sound to the signature. Without a
certificate the signature changes with each version, and macOS asks again after
each update. A self-signed certificate avoids that, but macOS still warns about
the first launch.

## Checksums

`SHA256SUMS` lists the digest of every package. The application checks it, and
the digest GitHub reports, before it installs an update. On Linux,
`sha256sum -c --ignore-missing SHA256SUMS` checks a download by hand.
