# Testing without a headset

Same rules as RSOverlay: changes are verified automatically, without a
headset, VRChat or a tracker. Headset testing is for what genuinely needs
one (listed at the end).

```sh
cargo test --workspace                 # everything below that runs anywhere
cargo test --workspace -- --ignored    # + live tests (see each)
cargo clippy --workspace --all-targets -- -D warnings
```

## Harnesses

| What | Where | How it works |
|---|---|---|
| **VRChat output** | `crates/rsf-core/src/avatar.rs` | Scripted avatars (OSCQuery-style addresses): name matching with prefixes, v2 vs legacy, float / bool / binary bits (incl. Negative), send-only-on-change, VRChat's native blob for native-face-tracking avatars, built-in eye tracking for avatars without eye params. |
| **Parameter formulas** | `crates/rsf-core/src/params.rs` | Eye and face values (per-shape v2, combined v2, legacy SRanipal lip) against VRCFaceTracking's formulas for a known tracking state; name tables against its enums. |
| **Tracking model** | `crates/rsf-core/src/tracking.rs` | Blob byte layout (eyes and all 88 shapes), the Unified Expressions name / index table, pupil range normalisation (VRCFaceTracking's quirks kept). |
| **Babble input** | `crates/rsf-core/src/babble.rs` | Every eye address, ranges clamped, garbage ignored, neutral reset. |
| **Steam Frame link** | `crates/rsf-core/src/bfr.rs` | A scripted headset: beacon → offer, ping → session + pong with counters, data only from the session's headset, one headset at a time, bye, 3 s timeout, junk ignored. |
| **Bigscreen Beyond 2e** | `crates/rsf-core/src/beyond.rs` | Synthetic memory blocks in all three layout versions: gaze tangents, lids, pupils, blinks holding gaze, NaN / backward gaze rejected, stale detection. |
| **Bridge** | `crates/rsf-core/src/bridge.rs` | Data flow, quiet tracker → neutral, AFK, avatar change. |
| **OSC** | `crates/rsf-osc` | Round trips, known bytes, nested bundles, size-limited bundles, truncated / hostile packets never panic. |
| **VRChat discovery** | `crates/rsf-vrchat` | OSCQuery and avatar-config parsing; our OSCQuery HTTP host answered over real HTTP; config-file fallback picks the newest / named avatar. |
| **VRChat, live** | `rsf-vrchat: finds_a_running_vrchat` (ignored) | Finds a running VRChat over mDNS and reads its avatar. |
| **UI with laser input** | `crates/rsf-app/src/ui.rs` (`laser`) | Real egui frames with SteamVR-style clicks: tabs, source toggles restarting the bridge, and the About tab (Check now, Install update, Release page, Report a problem, Open logs, Include test builds, Check automatically and Install automatically leaving the bridge alone, the install progress and Restart now, Skip this version, the footer's update notice, a failed check (private repo: 404) shown quietly, Steam and local builds without update buttons), an update installed in the background (the "starts next time SteamVR starts RSFaceTracking" line in the footer and About, Restart now in both, no restart without a click), a failed background install shown quietly with Try again, and the once-only "Updated to" note (header until About is opened). |
| **Settings** | `crates/rsf-app/src/settings.rs` | Round trip, missing fields take defaults (`[updates]` check and automatic installs on), update preferences never restart the bridge, test builds following the build's channel, the one-time migration of older `[updates]` (a beta build: test builds and automatic installs on, the revision stored, the user's later change sticking; a stable build: test builds off), "Updated to" said once per new version (not on a first install or a local build). |
| **Updates: release check** | `crates/rsf-app/src/update.rs` (`tests`) | Sample GitHub `/releases` JSON, no network: newest version wins, semver order with `-beta.N`, pre-releases only with *Include test builds*, drafts and foreign release pages ignored, a skipped version hidden but the next one offered, download URLs outside this repo's releases dropped, checksum files parsed, the issue link carrying the version, local / Steam builds never checking, restart arguments. |
| **Updates: install** | `crates/rsf-app/src/update.rs` (`sandbox`) | A fake release server (transport) and a throwaway `rsfacetracking.exe` in a temp folder: download with progress, real SHA-256 (Windows CNG), a changed byte / non-exe / unreadable checksum rejected, foreign URLs never reaching the transport, the swap and the next start's cleanup, a locked exe left untouched, and the restarted copy waiting for a real process to exit. The whole background worker over a fake GitHub (`Updater::with_backend`): a found update installed with no click (and not downloaded again on the next check); with automatic installs off only offered, nothing downloaded until Install; a skipped version never installed; a failed checksum not installed, not retried until the next check, then installed. |
| **Updates, live** | `update::live::live_check_reaches_github` (ignored) | One real request to GitHub's releases API; prints what it would offer. Fails with HTTP 404 while the repository is private. |
| **Images** | `rsfacetracking --screenshot DIR` | The dashboard tabs at 1920 × 1080 with demo values, plus About up to date (`dashboard-about.png`), with an update downloading (`dashboard-about-update.png`), installed and waiting for the next start (`dashboard-about-installed.png`), and a new version's first start (`dashboard-status-updated.png`, `dashboard-about-updated.png`). Set `RSF_NOTES` to a release's notes when building to see What's new filled in. |

## Rules for new work

- Every feature or fix comes with a way to verify it here: a unit /
  scripted-session test, a fake for the device or VRChat part, or a render.
- Never test with side effects on the real VRChat, SteamVR or a tracker.
- Only call something "needs headset testing" when no harness can reach
  it, and say why.

## Still needs a headset

- **Steam Frame link:** the exact field set Babble Frame Runtime expects in
  `offer` / `pong` is from its wire format description; a real headset
  confirms the handshake.
- **Bigscreen Beyond 2e:** the block's real size, write rate, whether
  pupils are filled in, and the sign of z, on a real Beyond 2e.
- **VRChat:** mDNS discovery and avatar changes with a live VRChat (the
  ignored test covers the read).
- **How it looks:** whether eye motion on avatars matches VRCFaceTracking.
