# Releasing RSFaceTracking

| | GitHub build | Steam build |
|---|---|---|
| Built by | `.github/workflows/release.yml`, job `github` (Windows) and `linux` (needs `github`, uploads to its release) | same workflow, job `steam` (off for now) |
| Cargo features | default | `--features steam` |
| Updates | In the app, by itself: installed in the background, used from the next start (see below). | Steam updates it; the in-app updater is off. |
| Testers | Pre-releases (`v0.1.0-beta.1`) | A Steam beta branch (default `testers`) |

## Cutting a GitHub release

1. Set the version in the root `Cargo.toml` (`[workspace.package] version`).
2. Write the release notes in `docs/releases/<tag>.md` (e.g.
   `docs/releases/v0.1.0-beta.1.md`), the same way as RSOverlay's: for
   testers and users, not a commit list. Install steps, what's new, known
   issues, how to report problems; no "please test" checklists.
   **Visual changes get screenshots**: render them (`rsfacetracking
   --screenshot <dir>`, see `docs/store`), commit them (refresh
   `docs/store/` or add `docs/releases/<tag>/`), and link them pinned to
   the tag:
   `![Caption](https://raw.githubusercontent.com/rsvr-apps/RSFaceTracking/<tag>/docs/store/<file>.png)`.
3. Tag and push. **Pushing the tag publishes the release straight away.**

   ```sh
   git tag v0.1.0-beta.1          # tester build (GitHub pre-release)
   git push origin v0.1.0-beta.1

   git tag v0.1.0                 # everyone
   git push origin v0.1.0
   ```

4. The workflow checks the tag against the Cargo version (a `-beta.N` /
   `-rc.N` suffix is allowed), runs the tests and clippy, builds
   `--release` with the full tag and commit stamped in (`RSF_VERSION`,
   `RSF_COMMIT`: dashboard footer, About, `rsfacetracking --version`, the
   log) and the notes from `docs/releases/<tag>.md` built in as About ›
   What's new (`RSF_NOTES`), zips `rsfacetracking.exe` with the README,
   the licences and the third-party notices (`THIRD-PARTY.md`,
   `VRCFaceTracking-LICENSE.txt`), and publishes the release with your
   notes, the zip, and the bare `RSFaceTracking-<tag>-windows-x64.exe` +
   `.exe.sha256` that the in-app updater downloads. Each has a SHA-256
   file.

   The `linux` job then runs after it (`needs: github`, since the release
   must exist): tests, clippy, a `--release` build with the same stamps,
   and uploads with `gh release upload --clobber`:

   - `RSFaceTracking-<tag>-linux-x64.tar.gz` (+ `.tar.gz.sha256`): the
     binary, README, both licences, the third-party notices, and Valve's
     `libopenvr_api.so` + `LICENSE-OPENVR` (fetched from the OpenVR SDK
     tag pinned in the workflow, `OPENVR_TAG`, and checked against
     `OPENVR_SO_SHA256`: update both together)
   - `RSFaceTracking-<tag>-linux-x64` (+ `.sha256`): the bare binary the
     Linux updater downloads. Its name must end in exactly `-linux-x64`:
     the updater picks assets by suffix (`-windows-x64.exe` on Windows,
     `-linux-x64` on Linux, plus `.sha256`).

   If the Linux job fails, the Windows release is already out; fix and
   re-run just that job from the Actions page (`--clobber` replaces any
   half-uploaded assets).

## How in-app updates work

- GitHub release builds only. Local builds (no `RSF_VERSION`) and the
  Steam build never check.
- At start and every 6 hours while the SteamVR dashboard tab runs, a
  background thread asks
  `api.github.com/repos/rsvr-apps/RSFaceTracking/releases` (one
  anonymous GET, generic User-Agent, nothing about the user is sent).
  Neither the dashboard loop nor the bridge thread ever waits for it:
  the loop reads what it found four times a second.
- If a newer version exists (and isn't the one the user skipped), with
  **Install updates automatically** on (the default) the same background
  thread installs it with no click (below). The footer then says
  "`<tag>` is installed: it starts next time SteamVR starts
  RSFaceTracking" with **Restart now**, and so does About › Updates.
  RSFaceTracking never restarts by itself mid-session: that would drop
  eye and face tracking for a moment. With the setting off, the footer
  says a version is available (a dot marks About) and About › Updates
  offers **Install update**, **Release page**, **Skip this version** and
  **Check now**, as before.
- A failed download, checksum or swap changes nothing and is shown
  quietly in About; the automatic install tries again at the next check
  (6 hours on, **Check now**, or a changed test-builds setting), never in
  a loop. **Try again** retries at once.
- Versions compare like semver with the full tag, so `0.1.0-beta.2` is
  offered to `0.1.0-beta.1`. Drafts are ignored. Pre-releases are offered
  only with **Include test builds**, which follows the build's channel
  by default: on when the running build is a pre-release (its version
  has a `-`), off on a stable build. So testers move from beta to beta,
  and the first stable release's users get only stable releases, with no
  code change. Release pages outside this repository's releases are
  ignored, and so are downloads outside
  `github.com/rsvr-apps/RSFaceTracking/releases/download/`.
- Existing settings are brought up once: `[updates] revision` (missing =
  0) below `UPDATES_REVISION` (1) gets check on, automatic installs on
  and test builds following the channel, then the revision is stored, so
  anything the user changes afterwards sticks. Bump `UPDATES_REVISION`
  and extend `UpdatesCfg::migrate` when the defaults change again.
- Changing the update preferences never restarts the bridge (other
  settings do).
- The install downloads the `.exe.sha256` first, then the exe, checks
  the hash and the `MZ` header, renames the running exe to
  `rsfacetracking.old.exe` and writes the new one in its place (put back
  on any failure). **Linux:** the same with the bare `-linux-x64` binary
  and its `.sha256`, an `\x7fELF` header check, the new file written next
  to the binary as `rsfacetracking.new`, made executable and renamed over
  the running one (Linux allows that; nothing is left to clean up but a
  stray `.new` after a crash). HTTPS is `ureq` with rustls and the bundled
  Mozilla roots (no OpenSSL needed), SHA-256 is the pure-Rust `sha2`;
  Windows keeps WinHTTP and CNG. Tracking keeps running meanwhile. **Restart now**
  starts the new exe with `--after-update <pid>` and quits; the new copy
  waits for the old one to exit (it holds the single-instance lock
  `Local\RSFaceTracking.single-instance`, Linux: a `flock` on
  `rsfacetracking.lock`, and the tracker ports),
  registers with SteamVR as usual and deletes `rsfacetracking.old.exe`.
  Without it, the new version starts the next time SteamVR starts it.
- The first start of a new version says "Updated to `<version>`" once
  (in the header until About is opened, and in About › Updates for that
  run), from `[updates] last_version`. A first install and local builds
  say nothing.

## What Linux testers do

Unpack the tarball somewhere writable, start SteamVR (or not: the window
works alone), run `./rsfacetracking` once from a terminal. Settings and the
log are in `~/.config/RSFaceTracking`. See the README's Linux section.

## What testers do

Unzip anywhere and run `rsfacetracking.exe` once with SteamVR running. It
registers itself with SteamVR (starting with SteamVR from then on, which
SteamVR's Startup / Shutdown settings can turn off) and appears as a tab
in the SteamVR dashboard. Settings live in `%APPDATA%\RSFaceTracking`.
Quit VRCFaceTracking first: both listen on the same ports.

## Turning on the Steam upload (later)

Once the Steamworks app exists: create the depot and a beta branch, a
build account limited to this app, its base64 `config.vdf`, then in
GitHub › Settings › Secrets and variables › Actions add the secrets
`STEAM_USERNAME`, `STEAM_CONFIG_VDF` and the variables `STEAM_APP_ID`,
`STEAM_BETA_BRANCH` (optional) and `STEAM_ENABLED=true`. Every tag then
also uploads a `--features steam` build to the beta branch; going live
stays a manual step in Steamworks.
