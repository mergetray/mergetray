# App updates

See also the [local updater test harness](LOCAL-UPDATER.md) for running packaged
updater verification locally.

Production releases are promoted from verified preview builds — there is no
independent production build workflow. To ship a release:

1. Manually run **Actions → Build macOS preview → Run workflow** on `main` to
   build, sign, notarize, and publish an Apple Silicon build to the Preview
   channel.
2. Verify that build on the Preview channel.
3. Manually run **Actions → Promote preview to production → Run workflow** on
   `main` (leave `version` blank to promote the latest preview, or specify an
   earlier unpromoted preview version).

Merges do not trigger app builds. Each preview run builds an Apple Silicon app
with the next monotonic `0.3.<N>` version above both the latest Stable release
and the latest published preview (no `-preview` suffix in the binary, so the
exact signed and notarized archive can be promoted byte-for-byte without
rebuilding). Local builds keep their existing configuration and do not require
the release signing key.
`pnpm install:app` refuses to replace an app with a different version, including
a CI `0.3.N` app, with the local `0.1.0` build. It checks again after building,
before replacement. Use in-app updates for CI builds and `pnpm dev` for isolated
development; the local installer does not join the update feed.

CI merges `tauri.updater.conf.json`, signs the Tauri updater package with
`TAURI_SIGNING_PRIVATE_KEY` from repository Actions secrets, verifies the
archive's extracted app with `codesign` and checks that `LICENSE`, `NOTICE`, and
`THIRD-PARTY-LICENSES.txt` are bundled in `Contents/Resources/`, uploads the
signed archive (`MergeTray.app.tar.gz`, `MergeTray.app.tar.gz.sig`, and
`release.json`) as a 90-day Actions artifact (`MergeTray-preview-<version>`),
and publishes it to the `preview` GitHub prerelease. Signing, publishing, and
promotion are guarded to `mergetray/mergetray` on `refs/heads/main`, so forks
and manual dispatches of other branches are skipped and never signed or
published.

When **Promote preview to production** (`promote-release.yml`) runs on Linux, it
downloads the matching unexpired `MergeTray-preview-<version>` artifact from the
successful `preview-macos.yml` run on `main`, checks that its version is newer
than the latest Stable release and its commit is not behind Stable, verifies its
Ed25519 minisign signature against `apps/desktop/src-tauri/tauri.updater.conf.json`,
uploads `MergeTray-update-<version>-<commit>` for the website workflow, and
publishes the GitHub Release (`v<version>`) targeting the preview's build commit
with release notes collected from GitHub's compare API.

By default, release creation uses `GITHUB_TOKEN`. Because GitHub blocks
`GITHUB_TOKEN` from creating a tag on an older commit whose `.github/workflows/`
files differ from `main`, you can optionally configure a `RELEASE_TOKEN`
repository Actions secret (a fine-grained PAT or GitHub App token scoped to
`mergetray/mergetray` with **Contents: write** and **Workflows: write**), used
only by the **Publish GitHub Release** step. Without `RELEASE_TOKEN`, promoting
a preview across a workflow change on `main` fails with a hint to configure it
or cut a fresh preview from `main`.

`apps/website/updates/notes.txt` is embedded in each preview artifact's
`release.json` as initial/fallback release notes. When
`scripts/build-website.mjs` publishes a newer version than the currently live
`https://mergetray.com/updates/latest.json`, it collects the commit subjects
between the previous published commit and the promoted build commit via GitHub's
compare API and prepends them to the previous release notes in `latest.json`
(see `scripts/publish-update.mjs`). If the previous commit does not exist in
the current repository (HTTP 404, such as the first release from a fresh public
repository), it falls back to `release.json`'s `notes` while preserving prior
release notes history. Keep `notes.txt` accurate as the baseline summary when
no prior manifest or shared git history exists.

The website workflow (`.github/workflows/website.yml`) selects the newest
successful manual **Promote preview to production** run on `main` (falling back
to historical `build-macos.yml` runs until the first promotion completes),
downloads its signed artifact using its short-lived GitHub token, checks its
commit and version, and copies only the archive and generated manifest into
GitHub Pages. Neither the signing key nor a GitHub token is published.
Publishing a partial/expired release fails the workflow and leaves the deployed
site in place. The website and update package deploy together, after promotion
succeeds. This coupling avoids publishing a feed ahead of its package. To deploy
the current site independently, manually dispatch **Publish website**; it reuses
the latest promoted package. If that artifact has expired, build and promote a
new preview first. See [website and build feed](WEBSITE.md).

- Feed: `https://mergetray.com/updates/latest.json`
- Package: `https://mergetray.com/updates/<full commit>/MergeTray.app.tar.gz`
- Build identity metadata: `https://mergetray.com/updates/edge.json`

The manifest uses Tauri's static updater format, including version, notes,
publication date, platform, download URL and signature. Public downloads need no
GitHub account. Pages contains the latest package; a checked update whose package
has since been replaced may return 404. Check again to get the current release.
Artifacts are retained for 90 days so a website-only rebuild can republish the
latest build. If that artifact expires, build main again first.

The core observes the update feed on startup and every 30 minutes, independently
of the interface. Background checks update status without writing action logs;
manual checks remain human actions.
Checks retain the known candidate while checking and on feed failures. A
successful check may replace or clear it. The confirmation dialog keeps the
version and notes it opened with; the install action refuses a different current
version and asks the person to review it again.
The bottom-left **Update available…** button opens release notes and an explicit
**Update and restart** confirmation. Settings → General retains manual checking.
Download, signature verification, extraction, replacement and restart use the
existing Rust updater actions. Before confirmation, the update dialog displays
how many terminals and streams are currently running and warns that applying the
update interrupts running work. Once confirmed, `UpdateAndRestart` takes an
exclusive core action lease (blocking concurrent actions and pausing new actions
and automation admission), downloads and installs the verified package, shuts
down active agent sessions and terminals, and restarts the app.

Replacing `MergeTray.app` manually leaves
`~/Library/Application Support/com.mergetray.app/` and `~/.mergetray/worktrees`
in place. Database migrations have no automatic rollback, and an older app
refuses to open a newer database schema.

Before migrating, the app copies the database to
`~/Library/Application Support/com.mergetray.app/backups/mergetray/schema-<version>.sqlite`
and keeps the last two schema versions. If the copy fails, the app reports it and
does not migrate. On APFS the copy is a clone: it starts out sharing the
database's disk space and takes more only as the database changes. To go back,
quit MergeTray, move `mergetray.sqlite` and any `mergetray.sqlite-wal` and
`mergetray.sqlite-shm` aside, copy the backup to `mergetray.sqlite`, and install
the matching older build. Everything recorded since the backup is lost.
Worktrees and GitHub are not rolled back.

The updater signature authenticates packages but is separate from Apple signing.
CI requires a Developer ID Application certificate and notarization credentials.
Tauri signs with hardened runtime (its default), submits to Apple, and staples
the ticket before creating the updater archive. CI checks the ticket and
Gatekeeper assessment on both the built app and the extracted updater package.
Do not bypass Gatekeeper to install a blocked build.

Publication contract tests cover build selection, artifact identity and expiry,
metadata previews, API failures, and feed publishing. Cryptographic signature
verification is owned by Tauri. Run the [local updater test harness](LOCAL-UPDATER.md)
(`scripts/local-updater.py`) when changing signing or updater packaging.

Protect and back up the private signing key in a password manager or equivalent
secure storage. GitHub secrets cannot be read back. Losing the key requires a
manual installation of a build with a replacement public key. Never generate a
fresh key on every build or commit a private key.

## Preview builds

The Preview channel offers builds of `main` before they are promoted to Stable.
It is the same app, with the same bundle identifier, data, and worktrees,
reading a different feed. People choose it in Settings → General → App updates,
and the sidebar footer displays a **Preview** tag while on the Preview channel.

Manually run **Actions → Build macOS preview → Run workflow** on `main` to
publish one. Merges do not trigger it. It signs and notarizes via
`.github/actions/build-macos-app` and skips the full check, which the merge
queue already ran. It uploads the package and `latest.json` to the GitHub
prerelease tagged `preview` and stores a 90-day `MergeTray-preview-<version>`
artifact for promotion, without touching the website, the stable feed, or the
latest release. The `preview` tag stays on the first commit published; the
release notes name the current one.

- Feed: `https://github.com/mergetray/mergetray/releases/download/preview/latest.json`
- Version: `0.3.<max(latest stable patch, latest preview patch) + 1>`

Because every preview carries its final clean `0.3.<N>` version, promoting a
preview to Stable publishes the exact signed binary without rebuilding, and
people already running that preview don't have to download or restart again.
Stable version numbers skip unpromoted previews. Start a new preview run instead
of rerunning an old one: the workflow refuses to publish a commit older than the
latest stable release or an existing newer preview.

Going back to Stable takes effect at the next release, because a preview has
usually migrated the database. Fix a bad preview by fixing `main` and publishing
another. For the same reason, a migration counts as shipped once it is on `main`.

To start using previews before a release has the Channel setting, quit
MergeTray, download the package from the `preview` release, and replace the app
in Applications. Then choose Preview in Settings.

## Anonymous usage pings

To enable usage pings in release builds, deploy the Cloudflare Worker in
`workers/ping/` and set the repository Actions variable
`MERGETRAY_TELEMETRY_URL` to its `/ping` endpoint (for example,
`https://mergetray-ping.<subdomain>.workers.dev/ping`). Leave the variable empty
to ship with telemetry disabled. See `workers/ping/README.md` for deployment and
D1 query examples (DAU, WAU, MAU, and version breakdown).

## Apple signing credentials

Following [Tauri's macOS signing setup](https://v2.tauri.app/distribute/sign/macos/),
configure these repository Actions secrets before running the macOS workflow:

- `APPLE_CERTIFICATE`: base64-encoded Developer ID Application `.p12`, including its private key.
- `APPLE_CERTIFICATE_PASSWORD`: the `.p12` export password.
- `APPLE_SIGNING_IDENTITY`: the exact Developer ID Application identity from `security find-identity -v -p codesigning`.
- `APPLE_API_ISSUER`: the App Store Connect team API key issuer ID.
- `APPLE_API_KEY`: the API key ID.
- `APPLE_API_PRIVATE_KEY`: the downloaded `.p8` file contents.

CI imports the certificate into a temporary keychain and removes it and the
credential files after packaging, including on failure. These Apple credentials
are separate from `TAURI_SIGNING_PRIVATE_KEY`; retain the existing updater key.
Keep the bundle identifier `com.mergetray.app` and the same developer
team across releases so macOS can recognize the app across updates.
