# RSFaceTracking

Eye and face tracking for VRChat: a small, private replacement for
VRCFaceTracking, in the RSOverlay family. Written in Rust.

> Private work in progress. Steam release planned.

![Status: your eyes, the tracker and what VRChat gets](docs/store/dashboard-status.png)

## What it does

It takes eye data from your headset and drives your VRChat avatar with it,
the same way VRCFaceTracking does, so avatars built for VRCFaceTracking
work unchanged:

- **Avatars with face-tracking parameters** (`FT/v2/…` or the older names)
  get the same values VRCFaceTracking sends: floats, bools and binary bits
- **Avatars with VRChat's native face tracking** get VRChat's
  `/tracking/face/v1` data
- **Avatars without any** still get VRChat's built-in eye tracking
- AFK rests your eyes; a tracker that stops sending goes back to neutral
- Finds VRChat and your current avatar on its own (OSCQuery), so it doesn't
  take port 9001 from other OSC apps

### Headsets (phase 1)

| Headset | How | Setup |
|---|---|---|
| Steam Frame | Babble Frame Runtime's link (UDP 6767) | none: Babble's default output connects by itself |
| Anything Babble | Babble OSC (UDP 8888) | desktop Baballonia, or the Frame's "Babble OSC" output |
| Bigscreen Beyond 2e | Bigscreen's eye-tracking client (shared memory) | turn on its "VRCFT" output, turn off its "VRChat OSC" |

Quit VRCFaceTracking first: both listen on the same ports. Mouth and face
shapes, and more headsets, come in later phases.

Everything is in RSFaceTracking's tab in the SteamVR dashboard. Without
SteamVR it keeps bridging in the background.

## Privacy and security

- No telemetry and no network access beyond your own PC and, for the
  Steam Frame, your headset on your local network
- Bigscreen's shared memory is opened read-only and never created by us
- Settings and the log stay in `%APPDATA%\RSFaceTracking`
- `unsafe` only at FFI boundaries; OpenVR vtable slots are pinned by
  compile-time asserts against Valve's official headers
- Never asks for administrator rights

## Performance targets

| | Target |
|---|---|
| Cold start → bridging | < 1 s |
| Idle RAM | < 60 MB |
| CPU | < 1 % |
| Added latency | ≤ 10 ms (100 Hz output) |

## Building

Windows x64, Rust stable (edition 2021).

```sh
cargo build --release          # target/release/rsfacetracking.exe
cargo test --workspace         # no headset, VRChat or GPU needed; see docs/TESTING.md
target/debug/rsfacetracking.exe --screenshot docs/store   # the dashboard as PNGs
```

Run it once with SteamVR running: it registers itself and starts with
SteamVR from then on.

## Layout

```
crates/
├── rsf-osc/      OSC 1.0 encode / decode
├── rsf-core/     tracking model, sources (Babble, Frame link, Beyond), VRChat output rules
├── rsf-vrchat/   OSCQuery / mDNS, avatar discovery
├── rsf-openvr/   hand-rolled OpenVR bindings (shared with the RS family)
└── rsf-app/      the bridge thread, the dashboard tab
```

## License

MIT or Apache-2.0, at your option.

The avatar parameter names, value formulas, binary encoding and native
blob layout are ported from
[VRCFaceTracking](https://github.com/benaclejames/VRCFaceTracking)
(Apache-2.0, see [docs/VRCFaceTracking-LICENSE.txt](docs/VRCFaceTracking-LICENSE.txt)),
so avatars behave identically. The Babble (Babble Frame Runtime, Baballonia)
and Bigscreen inputs are implemented from their wire formats only; none of
their code is used.

Bundled third-party assets keep their own licences:

- Fonts: Inter, SIL Open Font License (`crates/rsf-app/fonts/`)
- Icons: [Tabler Icons](https://tabler.io/icons), MIT (`crates/rsf-app/icons/`)
