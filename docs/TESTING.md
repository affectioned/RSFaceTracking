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
| **Parameter formulas** | `crates/rsf-core/src/params.rs` | Every eye value against VRCFaceTracking's formulas for a known tracking state. |
| **Tracking model** | `crates/rsf-core/src/tracking.rs` | Blob byte layout, pupil range normalisation (VRCFaceTracking's quirks kept). |
| **Babble input** | `crates/rsf-core/src/babble.rs` | Every eye address, ranges clamped, garbage ignored, neutral reset. |
| **Steam Frame link** | `crates/rsf-core/src/bfr.rs` | A scripted headset: beacon → offer, ping → session + pong with counters, data only from the session's headset, one headset at a time, bye, 3 s timeout, junk ignored. |
| **Bigscreen Beyond 2e** | `crates/rsf-core/src/beyond.rs` | Synthetic memory blocks in all three layout versions: gaze tangents, lids, pupils, blinks holding gaze, NaN / backward gaze rejected, stale detection. |
| **Bridge** | `crates/rsf-core/src/bridge.rs` | Data flow, quiet tracker → neutral, AFK, avatar change. |
| **OSC** | `crates/rsf-osc` | Round trips, known bytes, nested bundles, size-limited bundles, truncated / hostile packets never panic. |
| **VRChat discovery** | `crates/rsf-vrchat` | OSCQuery and avatar-config parsing; our OSCQuery HTTP host answered over real HTTP; config-file fallback picks the newest / named avatar. |
| **VRChat, live** | `rsf-vrchat: finds_a_running_vrchat` (ignored) | Finds a running VRChat over mDNS and reads its avatar. |
| **UI with laser input** | `crates/rsf-app/src/ui.rs` (`laser`) | Real egui frames with SteamVR-style clicks: tabs, source toggles reporting a settings change. |
| **Images** | `rsfacetracking --screenshot DIR` | The dashboard tabs at 1920 × 1080 with demo values. |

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
