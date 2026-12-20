# Releasing NOIC

## Apple Silicon native preview

The [NOIC macOS workflow](../.github/workflows/noic-macos.yml) builds an ARM64 app from its own checkout.
Run the local core, real-browser, native and [interactive](../native/README.md) checks before tagging.
Use a fresh `noic-vX.Y.Z` tag matching the version in Python, Rust, both desktop package files and
the clone commands in every root README. Run `uv run pytest -q tests/test_release_workflows.py` to check the links.
The first Mac builds the app, runs the Python and Rust checks, then runs deferred checks against bundled
resources. A skip in either suite blocks packaging. The checks include case-insensitive Git paths, the
two-client demo, AppKit accessibility and private pasteboards. The Mac also runs the ACP and MCP
regressions for parallel sessions, working directories and tool discovery, plus terminal scrollback
and cross-window queue tests. In each theme six concurrent writers preview and save separate copies.
A seventh window restores a copy and checks the text and attachment without sending a message.
Terminal handoff uses the same packaged CLI as the app. The app needs macOS 13
or later. Its installation check starts and stops a local service in a fresh profile and renders 12
offline diagrams. Only the disposable GitHub-hosted build runner enables Safari WebDriver. It opens the
bundled service in an isolated automation window and checks the sign-in tile, multilingual input, actual
keystrokes and clearing the composer. The test never signs in or submits a message. Keep this job separate
from the signing runner. AppKit opens and closes search, reads the completion status, quotes an answer,
checks the reply field has focus and removes the quote using accessibility actions. A person using
VoiceOver can also check speech timing and pronunciation on their own setup.

The text input probe sends marked text and a Chinese candidate to the test window's AppKit text client.
It adds Return to the same egui input batch as the AppKit commit. Both the exact committed text and the
absence of a sent message are required. The probe leaves the system keyboard layout alone. Check candidate
selection and correction with a physical keyboard and the user's preferred input method separately.

A second Mac checks the candidate against its receipt, signs it when configured, unpacks the final archive
outside the checkout, verifies its binaries and launches the actual app in three fresh profiles. The receipt's
`window.samples` records observed window and service startup times, then memory after two seconds. A separate
WKWebView checks the logged-out web client without sending a message. No signing credentials are passed to
the launch tests.
The second Mac passes the digest of the verified receipt directly to the draft job. Linux checks both
the receipt and the archive before attaching three files to a new draft prerelease.
Keep the ZIP, `.zip.sha256` and `.checks.json` together. The receipt binds the source commit, run,
test names, Safari version, platform, signature and window checks to the digest of that ZIP. Use Developer ID
and notarization to verify the publisher's identity.

Manual runs and matching pushes to `noic-freehand-style` produce artifacts only, with ad hoc signing.
A numbered `+build.2` tag selects the alternate ARM64 runner if a build needs to be retried. Never move an
existing tag or overwrite an earlier test package. Do not use a plain `v*` tag for the native preview.

### Developer ID and Apple notarization

Only the tag job's distribution step can read the following GitHub Actions secrets. Restrict release tags to
trusted maintainers and review the workflow and signing code before pushing them. Keep all private material out
of Git, issues and build output.

| Secret | Value |
| --- | --- |
| `MAC_CSC_LINK` | Base64-encoded PKCS#12 file with one Developer ID Application identity and its private key |
| `MAC_CSC_KEY_PASSWORD` | Password for that file |
| `APPLE_API_KEY_CONTENT` | Complete, unencoded App Store Connect team API key in P8 format, including line breaks |
| `APPLE_API_KEY_ID` | Key ID for the team API key |
| `APPLE_API_ISSUER` | Issuer ID for the same team |

With all five present, the job signs nested binaries and the app with the hardened runtime, submits the
archive to Apple, staples the ticket and checks Gatekeeper on the unpacked result. Any partial configuration,
signing error or rejection stops the release. With all five absent the default is an ad hoc preview with
no Apple notarization. Set the repository **variable** `NOIC_REQUIRE_NOTARIZATION=true` to block that fallback.
Check the draft's signature notice and the receipt's `signature` section before distribution.
Public distribution also needs [component review](../native/NOTICE.md).

## Required checks for Electron and PyPI

Both the tag-triggered PyPI release and the manually triggered desktop release call
[the shared CI workflow](../.github/workflows/ci.yml) from the selected release commit. Publishing/packaging jobs
use `needs: checks`, so a failed or cancelled check prevents publication. They do not reuse a green result from a
different commit on `main`.

The shared checks include:

- one quick gate for Python lint, JavaScript/workflow syntax, CI contracts, documentation assets and package builds;
- non-browser tests on macOS and Linux, each on Python 3.10 and 3.14;
- real-browser tests on both macOS and Linux, on Python 3.10, in three deterministic shards per OS;
  Chrome is required, so a missing browser fails rather than silently skipping the suite;
- standard-library runtime imports on Python 3.9;
- installation through `install.sh` on Linux;
- a clean desktop `npm ci`, `npm audit` (`npm_audit.py`) including build dependencies, and
  `npm run test:build-deps` to exercise the patched build libraries, plus `npm run test:updates` for offline
  release discovery, installation guards, real updater architecture selection, metadata merging and draft protection;
- a final result that rejects failed, cancelled, missing or unexpectedly skipped checks.

Release callers always run the full shared checks, even for documentation-only release commits. The light path and
cancellation of superseded ordinary CI runs do not bypass or cancel a release caller's checks. See [CI](ci.md).

Desktop packaging does not repeat the entire source test suite after the shared checks succeed. Each native build
runner still installs and audits its own dependencies, exercises the build libraries, builds the self-contained CLI,
and runs that **built executable** with `--version` in an isolated home before creating the installers.
These checks use fake model providers; they do not need model API credentials. Real-provider compatibility checks
are a separate, optional nightly workflow and are not release gates.

## Desktop build dependencies

Use Node 22.12 or later, as required by the current Electron toolchain.

`desktop/package-lock.json` locks cross-spawn to a patched 7.x release for
[GHSA-ghv9-86vm-4v8m](https://github.com/advisories/GHSA-ghv9-86vm-4v8m).
The root `overrides` entry in `desktop/package.json` replaces only affected minimatch 7.x–11.0.0 dependencies with
patched 11.x for [GHSA-g3hv-75wg-m249](https://github.com/advisories/GHSA-g3hv-75wg-m249).
Older, unaffected minimatch majors are not overridden: their export shape differs from modern versions.

The minimatch override crosses a major version because patched 9.x/10.x releases are not currently available.
`npm run test:build-deps` checks electron-builder's actual inclusion/exclusion filters and the glob API used by
`@electron/universal`, plus cross-spawn argument handling. It also checks the build configuration against the
builder schema and validates deb/RPM package metadata through FPM. Run it after any dependency update. Remove
the override when the upstream consumers use patched versions themselves. Do not run `npm audit fix --force` blindly:
it can select a different electron-builder major and change packaging/signing behaviour.

`.github/scripts/npm_audit.py` runs `npm audit` and fails on every moderate or worse advisory except those in its
`ACCEPTED` table. An exception is only for an advisory whose range covers installed code that does not contain the
flaw and that no patched release or safe override can replace. It names the reviewed package versions and an expiry
date. Remove it as soon as the dependency can be updated.

Dependabot checks npm dependencies in `/desktop` weekly. To reproduce the dependency checks locally:

```sh
cd desktop
npm ci
python3 ../.github/scripts/npm_audit.py
npm run test:build-deps
npm run test:updates
```

## Platform targets

- CLI and web: macOS and Linux, including Linux under WSL2. There is no native Windows build.
- Desktop: macOS Apple Silicon/Intel and Linux x64; the release matrix uses native macOS runners and Ubuntu 24.04.
  Linux outputs are AppImage, deb and x86_64 RPM (for Fedora). The Ubuntu runner installs `rpm` and `xz-utils`
  for RPM packaging. All three formats are kept as workflow artifacts and, when `publish` is enabled, uploaded
  to the draft GitHub release. This does not create a dnf repository. Other Linux distributions are not tested
  by this matrix; Linux ARM64 desktop packages and WSL2 desktop GUI builds are not covered.

A configured workflow is not evidence that a signed installer has shipped. See
[desktop/README.md](../desktop/README.md) for signing, notarization and update-feed requirements.

## Before publishing

1. Review license obligations, security, third-party notices and branding for the selected packages.
2. Review the release diff, update the changelog and keep CLI/runtime/desktop release versions aligned.
3. In repository settings, configure the PyPI trusted publisher for `release.yml` and the `pypi` environment;
   restrict release-tag creation and configure any required environment reviewers. These settings are not created
   by the workflow files.
4. For PyPI, push the matching `vX.Y.Z` tag only when publication is intended. The workflow re-runs the shared
   checks, verifies the tag against the package version, builds and publishes.
5. For desktop, select the intended release ref in **Desktop release (explicit)** and choose `channel=preview`
   (the default, includes GitHub prereleases) or `stable`. Leave `publish` false for an artifact-only build.
   macOS normally requires signing and notarization credentials. The explicit `allow_unsigned=true` exception is
   permitted only for previews; those Mac apps offer manual downloads, not automatic installation. Stable builds
   require a stable version and signed/notarized Mac artifacts. All builds require matching CLI/desktop versions.
6. With `publish=true`, each native builder still uses `--publish never`. Only after CI and all platforms succeed does
   one publishing job validate and merge the manifests, then create a draft for the selected commit. It combines
   Apple Silicon and Intel ZIP/DMG entries in `latest-mac.yml`, preserves all three Linux package types, and includes
   `SHA256SUMS-desktop.txt`. The draft's prerelease flag matches the chosen channel. No public release is overwritten.
   An existing draft is also refused: after investigating a partial upload, remove only that draft explicitly before
   retrying. An existing tag must resolve to the selected commit; never move a published tag to retry a build.
7. On clean target machines, verify installation, sign-in, a small task, interrupt/resume and uninstall. Before making
   the draft public, verify the signatures/notarization and perform the desktop update acceptance tests below.
   For RPM, use a clean Fedora x86_64 machine to install with dnf, query the installed version with
   `rpm -q noic-desktop`, launch from the application menu, upgrade and remove with dnf.

Do not treat local partial test results or dependency-audit success as a substitute for the complete release checks.

## Updates

The native and Electron clients use manual upgrades. Neither client loads the upstream FreeHand release feed.
The updater contract tests exercise standalone helpers. A green result does not establish a signed upgrade path.
Keep the previous package while trying a new preview. Confirm that a new session uses the expected version
after any older background tasks finish.
