# RSFaceTracking

Eye and face tracking for VRChat: a free, open-source, small and fast
**VRCFaceTracking alternative**, in the RSOverlay family. Written in Rust.

> Early beta. Steam release planned. Tested on a Steam Frame; the other
> headsets are built from their published formats and VRCFaceTracking's
> behaviour, with tests, and should work. Reports welcome:
> [issues](https://github.com/rsvr-apps/RSFaceTracking/issues).

![Status: your eyes and face live, the tracker and what VRChat gets](docs/store/dashboard-status.png)

| | |
|---|---|
| ![Sources: Steam Frame, Babble, Bigscreen Beyond 2e](docs/store/dashboard-sources.png) | ![More headsets: Quest Pro, PICO, HTC, PS VR2, Pimax, Varjo, EyeTrackVR](docs/store/dashboard-sources-more.png) |
| ![No headset needed: iPhone, Android, webcam](docs/store/dashboard-sources-phone.png) | ![Settings: eye smoothing](docs/store/dashboard-settings.png) |
| ![About: updates, report a problem, logs](docs/store/dashboard-about-update.png) | |

<sub>Everything at a glance: [overview.png](docs/store/overview.png). Real UI
renders with demo values (`rsfacetracking --screenshot docs/store`, then
`python tools/make-overview.py`).</sub>

## Why RSFaceTracking

VRCFaceTracking is what everyone uses, but its recent releases drew a lot of bug reports, it's a large .NET app, it sends crash reports to a third-party service (Sentry), and every headset needs a separate module installed.

RSFaceTracking is one small native app with every supported headset built in, no telemetry, a SteamVR dashboard tab next to its desktop window, and the same avatar parameters VRCFaceTracking sends, so avatars built for it work unchanged.


## What it does

It takes eye and face data from your headset and drives your VRChat avatar with it,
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

### Headsets

| Headset | How | Setup |
|---|---|---|
| Steam Frame | Babble Frame Runtime's link (UDP 6767) | none: Babble's default output connects by itself |
| Anything Babble (eyes and face) | Babble OSC (UDP 8888) | desktop Baballonia, or the Frame's "Babble OSC" output |
| Bigscreen Beyond 2e | Bigscreen's eye-tracking client (shared memory) | turn on its "VRCFT" output, turn off its "VRChat OSC" |
| Meta Quest Pro | Virtual Desktop (shared memory) | Streaming › Forward tracking data to PC |
| Meta Quest Pro / PICO | ALVR (UDP 41463) | face tracking sink: VRCFaceTracking |
| Meta Quest Pro | Steam Link face-tracking OSC (UDP 9015) | OSC on, share eye and face data, port 9015 |
| PICO 4 Pro / Enterprise | PICO Connect / Streaming Assistant (UDP 29765 / 29763) | PICO Connect: `"faceTrackingTransferProtocol": 2` under `"lab"` in its settings.json |
| HTC Vive Pro Eye, Vive Facial Tracker | SRanipal (your installed `SRanipal.dll`) | SRanipal runtime running |
| HTC Focus 3, XR Elite, Focus Vision | Vive Streaming (your installed `VS_PC_SDK.dll`) | VIVE Hub 1.6.6+ / Business Streaming 1.15.5+ |
| PlayStation VR2 | PSVR2 Toolkit | its eye tracking on |
| Pimax Crystal / Crystal Super | BrokenEye (TCP 5555) | Pimax Play calibration, BrokenEye running |
| Varjo Aero / XR-3 / XR-4 | your installed `VarjoLib.dll` | Varjo Base › Allow eye tracking |
| EyeTrackVR (DIY) | its OSC (UDP 8889) | VRCFT v2 output to port 8889 |
| Phone / webcam: iPhone iFacialMocap | UDP 49983 (LAN) | app: Settings › Destination IP address = this PC; open the tracking screen |
| Phone / webcam: iPhone Live Link Face | UDP 11111 (LAN) | app: Settings › Live Link › Targets: add this PC; Capture Mode ARKit; tap LIVE |
| Phone / webcam: Android MeowFace | UDP 12345 (LAN) | app: tap the top-left text, enter this PC's IP and port 12345 |
| Phone / webcam: webcam through VMC (VSeeFace and others) | VMC / OSC (UDP 39539, this PC only) | the tracker's VMC sender to 127.0.0.1 port 39539, with ARKit "perfect sync" blendshapes |

The Phone / webcam sources are for trying face tracking on a desktop
VRChat avatar without a headset (a phone's or webcam's face tracking can't
see your face under a headset). The phone apps send to this PC, so
RSFaceTracking listens on your local network for them (iFacialMocap, Live
Link Face, MeowFace); the VMC source listens on this PC only. Turn off the
ones you don't use.

Each headset's card on the Sources tab shows whether it's connected or
what it's waiting for. Steam Frame, Beyond and PS VR2 are eye tracking
only; the others also send face expressions. Only the Steam Frame has
been tested on real hardware so far: the rest are built from their
published formats and the VRCFaceTracking modules' behaviour, with
tests on recorded-format sample data, and should work.

Quit VRCFaceTracking first: both listen on the same ports.

## Starting it

Double-click `rsfacetracking.exe`: its window opens, with everything
(status, sources, settings, About). No SteamVR needed, so you can try face
tracking on a desktop VRChat avatar from a webcam or phone tracker.

With SteamVR running, the same menu is also RSFaceTracking's tab in the
SteamVR dashboard. Window and tab are one app: a change in one shows in the
other. SteamVR starts RSFaceTracking with itself (after the first run) and
its window opens too.

- Close the window: RSFaceTracking quits (tracking stops, settings are saved).
- SteamVR quits: RSFaceTracking quits with it, if SteamVR ran while it was
  open. Started without SteamVR ever running, it runs until you close the
  window.
- Double-click it again while it runs: the running copy's window comes to
  the front. Never a second copy.

## Privacy and security

- No telemetry. Tracking stays on your own PC and, for the Steam Frame,
  your local network (the link to your headset, or your phone's face
  tracking app sending to this PC). The only thing that
  goes online is updating, and exactly this:
  - one anonymous HTTPS GET to
    `api.github.com/repos/rsvr-apps/RSFaceTracking/releases` at start
    and every 6 hours, to see which version is newest. It carries a
    generic `RSFaceTracking` User-Agent and nothing about you, your PC,
    your headset or your face
  - when there's a newer version, its exe and `.sha256` downloaded from
    this repository's GitHub releases (nowhere else), in the
    background. The exe is checked against the SHA-256 before it
    replaces the old one, and it's used from the next time SteamVR
    starts RSFaceTracking (or when you press **Restart now**); tracking
    is never restarted under you
  - **Report a problem** and **Release page** open your browser; nothing
    is sent until you submit the issue yourself

  To install updates only when you press **Install update**, turn off
  About › *Install updates automatically*; to stop checking altogether,
  turn off *Check at start and every 6 hours*. Local builds and the
  Steam build never check (Steam updates its own build).
- Trackers are read from your own PC only: local ports (127.0.0.1 where
  the sender allows it), and shared memory (Bigscreen, Virtual Desktop,
  EyeTrackVR) opened read-only and never created by us
- No vendor software is included: for HTC, PS VR2 and Varjo it loads the
  copy already installed on your PC (or one you point it at)
- Settings and the log stay in `%APPDATA%\RSFaceTracking`
- `unsafe` only at FFI boundaries; OpenVR vtable slots are pinned by
  compile-time asserts against Valve's official headers
- Never asks for administrator rights

## Performance targets

| | Target | Measured |
|---|---|---|
| Cold start → bridging | < 1 s | |
| Idle RAM | < 60 MB | ~138 MB working set with the window open: over target |
| CPU | < 1 % | ~1.2 % of one core |
| GPU memory (dedicated) | | ~104 MB (window and dashboard share one GPU device) |
| Added latency | ≤ 10 ms (100 Hz output) | ≤ 10 ms (100 Hz output) |

Measured 2026-11-30, idle, SteamVR running (null headset driver), on a desktop with an RTX 5080; CPU is % of one core.

## Building

Windows x64, Rust stable (edition 2021).

```sh
cargo build --release          # target/release/rsfacetracking.exe
cargo test --workspace         # no headset, VRChat or GPU needed; see docs/TESTING.md
target/debug/rsfacetracking.exe --screenshot docs/store   # the dashboard as PNGs
```

Releases: [docs/RELEASING.md](docs/RELEASING.md) (tag, notes, in-app updates).

Run it once with SteamVR running: it registers itself and starts with
SteamVR from then on.

## Layout

```
crates/
├── rsf-osc/      OSC 1.0 encode / decode
├── rsf-core/     tracking model, source formats (one module per headset), VRChat output rules
├── rsf-vrchat/   OSCQuery / mDNS, avatar discovery
├── rsf-openvr/   hand-rolled OpenVR bindings (shared with the RS family)
└── rsf-app/      the bridge thread, the desktop window, the dashboard tab
```

## License

MIT or Apache-2.0, at your option.

The avatar parameter names, value formulas, binary encoding and native
blob layout are ported from
[VRCFaceTracking](https://github.com/benaclejames/VRCFaceTracking)
(Apache-2.0, see [docs/VRCFaceTracking-LICENSE.txt](docs/VRCFaceTracking-LICENSE.txt)),
so avatars behave identically. The headset inputs are ported from, or
follow, MIT / Apache / HTC-licensed reference modules, or are built from
the senders' wire formats only: see
[docs/THIRD-PARTY.md](docs/THIRD-PARTY.md) for every source and HTC's
required notice.

Bundled third-party assets keep their own licences:

- Fonts: Inter, SIL Open Font License (`crates/rsf-app/fonts/`)
- Icons: [Tabler Icons](https://tabler.io/icons), MIT (`crates/rsf-app/icons/`)
