//! EyeTrackVR (DIY eye tracking): its OSC output, and its gaze shared
//! memory as a zero-setup fallback.
//!
//! Mapping ported from EyeTrackVR's VRCFaceTracking module
//! (<https://github.com/EyeTrackVR/ETVRTrackingModule> @ ec448eef, MIT,
//! Copyright (c) 2023 Zdzislaw Goik): `ExpressionStrategies/V1Mapper.cs`,
//! `V2Mapper.cs`. The EyeTrackVR app itself (Babble Software Distribution
//! License) is not used; its OSC addresses and value scales, and the shared
//! memory layout of its published `eyetrackvr_gaze.h`, are wire format.
//!
//! ## OSC (UDP 8889, the module's default port)
//!
//! Single float messages; only the last path segment counts (the module's
//! rule), so `/avatar/parameters/v2/EyeLeftX` and `/EyeLeftX` are the same.
//!
//! | address (last segment)               | meaning                              |
//! |--------------------------------------|--------------------------------------|
//! | `EyeX` `EyeY` (v2, one camera)       | gaze -1..1 for both eyes, +x right, +y up |
//! | `EyeLeftX` `EyeLeftY` `EyeRightX` `EyeRightY` | per-eye gaze                |
//! | `LeftEyeX` `RightEyeX` `EyesY` (v1)  | per-eye yaw, shared pitch            |
//! | `EyeLid` `EyeLidLeft` `EyeLidRight`, v1 `LeftEyeLidExpandedSqueeze` `RightEyeLidExpandedSqueeze` | lid on VRCFT's `v2/EyeLid` scale: 0 closed, **0.75 normally open**, up to 0.95 wide |
//! | `PupilDilation`, v1 `EyesDilation`   | pupil, already ~0..1 (not mm)        |
//! | `EyeSquint` `EyeSquintLeft` `EyeSquintRight` | 0..1                         |
//! | `CheekSquintLeft` `CheekSquintRight` | 0..1                                 |
//! | `BrowExpression` (+`Left` / `Right`) | VRCFT's scale: -1 lowered, 0 rest, +1 raised |
//!
//! Differences from the module, on purpose (both because current
//! EyeTrackVR sends VRCFT's own parameter scales):
//! - lids: the module copies the lid straight into openness, which leaves
//!   every eye ~25% closed. Here the lid is split back into openness
//!   (`lid / 0.75`) and EyeWide (`(lid − 0.75) / 0.2`), EyeTrackVR's own
//!   split, so the avatar's `v2/EyeLid` (= openness·0.75 + wide·0.25) comes
//!   out as the value EyeTrackVR sent.
//! - brows: the module expects 0..1 with 0.5 at rest (older EyeTrackVR);
//!   current EyeTrackVR sends -1..1. Raise drives BrowInnerUp + BrowOuterUp,
//!   lower drives BrowLowerer + BrowPinch, as in the module.
//!
//! The module's One-Euro lid filter and its (off by default) widen / squint
//! / brow emulation aren't ported; the bridge's smoother does the calming.
//! Pupils are passed through like the module does (0..1 into the "mm"
//! field, which VRCFaceTracking then min/max-normalises).
//!
//! ## Shared memory `Local\EyeTrackVR.Gaze.v1` (256 bytes, little-endian)
//!
//! Exists while EyeTrackVR's "Foveated rendering support" output is on.
//!
//! | off | type     | field                                              |
//! |-----|----------|----------------------------------------------------|
//! | 0   | u8 × 4   | magic `ETVG`                                       |
//! | 4   | u16      | version (1)                                        |
//! | 6   | u16      | size (256)                                         |
//! | 8   | u32      | seq: seqlock, odd while being written              |
//! | 12  | u32      | CRC-32 (zlib) of bytes 16..256                     |
//! | 16  | u32      | clock (1 QPC ns, 2 monotonic ns)                   |
//! | 20  | u32      | sample count (+1 per sample, 0 = none yet)         |
//! | 24  | u64      | publisher pid                                      |
//! | 32  | i64      | publish time, ns                                   |
//! | 40  | i64      | sample time, ns                                    |
//! | 48  | eye × 3  | left, right, combined; 32 bytes each:              |
//! |     |          | +0 f32 × 3 direction (+x right, +y up, −z forward), +12 f32 openness 0..1, +16 f32 confidence, +20 u32 flags (1 gaze valid, 2 openness valid), +24 f32 × 2 reserved |
//! | 144 | f32      | yaw range, degrees                                 |
//! | 148 | f32      | pitch up range, degrees                            |
//! | 152 | f32      | pitch down range, degrees                          |
//! | 156 | u8 × 100 | reserved                                           |
//!
//! Gaze and openness only. Directions are turned into the same -1..1
//! values EyeTrackVR's OSC sends (±1 = the calibrated range:
//! `tan(angle) / tan(range)`).

use crate::tracking::{shape, Eye, Touched, Tracking};
use rsf_osc::Message;

/// The VRCFT module's listening port; EyeTrackVR's "VRCFT module port".
pub const PORT: u16 = 8889;

/// The lid value of a normally open eye, and of a fully wide one.
pub const LID_OPEN: f32 = 0.75;
pub const LID_WIDE: f32 = 0.95;

/// Lid (VRCFT `v2/EyeLid` scale) → (openness, EyeWide).
pub fn lid_split(lid: f32) -> (f32, f32) {
    (
        (lid / LID_OPEN).clamp(0.0, 1.0),
        ((lid - LID_OPEN) / (LID_WIDE - LID_OPEN)).clamp(0.0, 1.0),
    )
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
    Both,
}

impl Side {
    fn eyes(self) -> &'static [bool] {
        match self {
            Side::Left => &[true],
            Side::Right => &[false],
            Side::Both => &[true, false],
        }
    }
}

fn eye(t: &mut Tracking, left: bool) -> &mut Eye {
    if left {
        &mut t.left
    } else {
        &mut t.right
    }
}

fn lr(left: bool, l: usize, r: usize) -> usize {
    if left {
        l
    } else {
        r
    }
}

/// Apply one OSC message. Unknown addresses are ignored.
pub fn apply(t: &mut Tracking, m: &Message) -> Touched {
    let Some(v) = m.float() else {
        return Touched::default();
    };
    if !v.is_finite() {
        return Touched::default();
    }
    let name = m.addr.rsplit('/').next().unwrap_or("");
    let eyes = Touched {
        eyes: true,
        face: false,
    };
    let face = Touched {
        eyes: false,
        face: true,
    };
    let gaze = |t: &mut Tracking, side: Side, axis: usize| {
        for &l in side.eyes() {
            eye(t, l).gaze[axis] = v.clamp(-1.0, 1.0);
        }
        eyes
    };
    let lid = |t: &mut Tracking, side: Side| {
        let (open, wide) = lid_split(v);
        for &l in side.eyes() {
            eye(t, l).openness = open;
            t.shapes[lr(l, shape::EYE_WIDE_LEFT, shape::EYE_WIDE_RIGHT)] = wide;
        }
        eyes
    };
    let squint = |t: &mut Tracking, side: Side| {
        for &l in side.eyes() {
            t.shapes[lr(l, shape::EYE_SQUINT_LEFT, shape::EYE_SQUINT_RIGHT)] = v.clamp(0.0, 1.0);
        }
        eyes
    };
    let brow = |t: &mut Tracking, side: Side| {
        let b = v.clamp(-1.0, 1.0);
        let (up, down) = (b.max(0.0), (-b).max(0.0));
        for &l in side.eyes() {
            t.shapes[lr(l, shape::BROW_LOWERER_LEFT, shape::BROW_LOWERER_RIGHT)] = down;
            t.shapes[lr(l, shape::BROW_PINCH_LEFT, shape::BROW_PINCH_RIGHT)] = down;
            t.shapes[lr(l, shape::BROW_INNER_UP_LEFT, shape::BROW_INNER_UP_RIGHT)] = up;
            t.shapes[lr(l, shape::BROW_OUTER_UP_LEFT, shape::BROW_OUTER_UP_RIGHT)] = up;
        }
        face
    };
    match name {
        // v2, one camera.
        "EyeX" => gaze(t, Side::Both, 0),
        "EyeY" => gaze(t, Side::Both, 1),
        "EyeLid" => lid(t, Side::Both),
        "EyeSquint" => squint(t, Side::Both),
        "BrowExpression" => brow(t, Side::Both),
        // v2, per eye.
        "EyeLeftX" => gaze(t, Side::Left, 0),
        "EyeLeftY" => gaze(t, Side::Left, 1),
        "EyeRightX" => gaze(t, Side::Right, 0),
        "EyeRightY" => gaze(t, Side::Right, 1),
        "EyeLidLeft" => lid(t, Side::Left),
        "EyeLidRight" => lid(t, Side::Right),
        "EyeSquintLeft" => squint(t, Side::Left),
        "EyeSquintRight" => squint(t, Side::Right),
        "BrowExpressionLeft" => brow(t, Side::Left),
        "BrowExpressionRight" => brow(t, Side::Right),
        "CheekSquintLeft" => {
            t.shapes[shape::CHEEK_SQUINT_LEFT] = v.clamp(0.0, 1.0);
            face
        }
        "CheekSquintRight" => {
            t.shapes[shape::CHEEK_SQUINT_RIGHT] = v.clamp(0.0, 1.0);
            face
        }
        // v1.
        "LeftEyeX" => gaze(t, Side::Left, 0),
        "RightEyeX" => gaze(t, Side::Right, 0),
        "EyesY" => gaze(t, Side::Both, 1),
        "LeftEyeLidExpandedSqueeze" => lid(t, Side::Left),
        "RightEyeLidExpandedSqueeze" => lid(t, Side::Right),
        // Pupils, both versions: one value for both eyes.
        "PupilDilation" | "EyesDilation" => {
            let p = v.max(0.0);
            t.left.pupil_mm = p;
            t.right.pupil_mm = p;
            eyes
        }
        _ => Touched::default(),
    }
}

// ── Shared memory ────────────────────────────────────────────────────────

/// Windows name of the mapping (opened read-only).
pub const SHM_NAME: &str = "Local\\EyeTrackVR.Gaze.v1";
pub const SHM_LEN: usize = 256;
const CRC_START: usize = 16;
const FLAG_GAZE: u32 = 1;
const FLAG_OPENNESS: u32 = 2;

/// zlib CRC-32 (reflected, polynomial 0xEDB88320).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShmEye {
    pub direction: [f32; 3],
    pub openness: f32,
    pub flags: u32,
}

/// One consistent sample of the block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShmSample {
    pub sample_count: u32,
    /// Left, right, combined.
    pub eyes: [ShmEye; 3],
    /// Yaw, pitch up, pitch down ranges in degrees.
    pub range_deg: [f32; 3],
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}

/// Parse a copy of the block: None unless magic, version, size, an even
/// seq and the CRC all check out.
pub fn parse_shm(b: &[u8]) -> Option<ShmSample> {
    if b.len() < SHM_LEN
        || &b[0..4] != b"ETVG"
        || u16_at(b, 4) != 1
        || u16_at(b, 6) as usize != SHM_LEN
        || u32_at(b, 8) & 1 != 0
        || crc32(&b[CRC_START..SHM_LEN]) != u32_at(b, 12)
    {
        return None;
    }
    let mut s = ShmSample {
        sample_count: u32_at(b, 20),
        ..Default::default()
    };
    for (i, e) in s.eyes.iter_mut().enumerate() {
        let at = 48 + 32 * i;
        e.direction = [f32_at(b, at), f32_at(b, at + 4), f32_at(b, at + 8)];
        e.openness = f32_at(b, at + 12);
        e.flags = u32_at(b, at + 20);
    }
    s.range_deg = [f32_at(b, 144), f32_at(b, 148), f32_at(b, 152)];
    Some(s)
}

/// tan of a range in degrees; 45° when it's missing or silly.
fn range_tan(deg: f32) -> f32 {
    let d = if deg.is_finite() && (1.0..=89.0).contains(&deg) {
        deg
    } else {
        45.0
    };
    d.to_radians().tan()
}

/// Apply a shared-memory sample (per-eye entries; the combined one is
/// unused). Nothing published yet → nothing touched.
pub fn apply_shm(t: &mut Tracking, s: &ShmSample) -> Touched {
    let mut touched = Touched::default();
    if s.sample_count == 0 {
        return touched;
    }
    let [yaw, up, down] = s.range_deg.map(range_tan);
    for (i, left) in [(0usize, true), (1, false)] {
        let e = s.eyes[i];
        let eye = eye(t, left);
        let [x, y, z] = e.direction;
        if e.flags & FLAG_GAZE != 0 && x.is_finite() && y.is_finite() && z.is_finite() && z < -1e-4
        {
            let flat = (x * x + z * z).sqrt();
            let ty = y / flat;
            eye.gaze = [
                ((x / -z) / yaw).clamp(-1.0, 1.0),
                (ty / if ty >= 0.0 { up } else { down }).clamp(-1.0, 1.0),
            ];
            touched.eyes = true;
        }
        if e.flags & FLAG_OPENNESS != 0 && e.openness.is_finite() {
            eye.openness = e.openness.clamp(0.0, 1.0);
            touched.eyes = true;
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_osc::Arg;

    fn msg(a: &str, v: f32) -> Message {
        Message::new(a, vec![Arg::Float(v)])
    }

    #[test]
    fn v2_per_eye_addresses() {
        let mut t = Tracking::default();
        for (a, v) in [
            ("/avatar/parameters/v2/EyeLeftX", 0.25),
            ("/avatar/parameters/v2/EyeLeftY", -0.5),
            ("/avatar/parameters/v2/EyeRightX", 0.3),
            ("/avatar/parameters/v2/EyeRightY", 2.0),
            ("/avatar/parameters/v2/EyeSquintLeft", 0.4),
            ("/avatar/parameters/v2/PupilDilation", 0.6),
        ] {
            assert_eq!(
                apply(&mut t, &msg(a, v)),
                Touched {
                    eyes: true,
                    face: false
                },
                "{a}"
            );
        }
        assert_eq!(t.left.gaze, [0.25, -0.5]);
        assert_eq!(t.right.gaze, [0.3, 1.0], "clamped");
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.4);
        assert_eq!(t.left.pupil_mm, 0.6);
        assert_eq!(t.right.pupil_mm, 0.6);
    }

    #[test]
    fn lids_use_the_v2_eyelid_scale() {
        let mut t = Tracking::default();
        // 0.75 is a normally open eye: fully open, no widen.
        apply(&mut t, &msg("/avatar/parameters/v2/EyeLidLeft", 0.75));
        assert_eq!(t.left.openness, 1.0);
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.0);
        // Half of normal.
        apply(&mut t, &msg("/avatar/parameters/v2/EyeLidRight", 0.375));
        assert!((t.right.openness - 0.5).abs() < 1e-6);
        // Wide: 0.85 is half way to 0.95.
        apply(&mut t, &msg("/avatar/parameters/v2/EyeLid", 0.85));
        assert_eq!(t.left.openness, 1.0);
        assert!((t.shapes[shape::EYE_WIDE_RIGHT] - 0.5).abs() < 1e-5);
        assert!((t.shapes[shape::EYE_WIDE_LEFT] - 0.5).abs() < 1e-5);
        // v1 has the same scale.
        apply(
            &mut t,
            &msg("/avatar/parameters/LeftEyeLidExpandedSqueeze", 0.0),
        );
        assert_eq!(t.left.openness, 0.0);
    }

    #[test]
    fn single_camera_and_v1_drive_both_eyes() {
        let mut t = Tracking::default();
        apply(&mut t, &msg("/avatar/parameters/v2/EyeX", -0.4));
        apply(&mut t, &msg("/avatar/parameters/v2/EyeY", 0.2));
        apply(&mut t, &msg("/avatar/parameters/v2/EyeSquint", 0.3));
        assert_eq!(t.left.gaze, [-0.4, 0.2]);
        assert_eq!(t.right.gaze, [-0.4, 0.2]);
        assert_eq!(t.shapes[shape::EYE_SQUINT_RIGHT], 0.3);
        apply(&mut t, &msg("/avatar/parameters/LeftEyeX", 0.1));
        apply(&mut t, &msg("/avatar/parameters/RightEyeX", 0.2));
        apply(&mut t, &msg("/avatar/parameters/EyesY", -0.7));
        apply(&mut t, &msg("/avatar/parameters/EyesDilation", 0.9));
        assert_eq!(t.left.gaze, [0.1, -0.7]);
        assert_eq!(t.right.gaze, [0.2, -0.7]);
        assert_eq!(t.right.pupil_mm, 0.9);
    }

    #[test]
    fn brows_and_cheeks_are_face_shapes() {
        let mut t = Tracking::default();
        let tch = apply(
            &mut t,
            &msg("/avatar/parameters/v2/BrowExpressionLeft", 0.6),
        );
        assert_eq!(
            tch,
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.6);
        assert_eq!(t.shapes[shape::BROW_OUTER_UP_LEFT], 0.6);
        assert_eq!(t.shapes[shape::BROW_LOWERER_LEFT], 0.0);
        apply(&mut t, &msg("/avatar/parameters/v2/BrowExpression", -0.5));
        for i in [
            shape::BROW_LOWERER_LEFT,
            shape::BROW_LOWERER_RIGHT,
            shape::BROW_PINCH_LEFT,
            shape::BROW_PINCH_RIGHT,
        ] {
            assert_eq!(t.shapes[i], 0.5);
        }
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.0);
        assert!(apply(&mut t, &msg("/avatar/parameters/v2/CheekSquintRight", 0.3)).face);
        assert_eq!(t.shapes[shape::CHEEK_SQUINT_RIGHT], 0.3);
    }

    #[test]
    fn garbage_is_ignored() {
        let mut t = Tracking::default();
        assert!(!apply(&mut t, &msg("/avatar/parameters/v2/EyeLeftX", f32::NAN)).any());
        assert!(!apply(&mut t, &msg("/avatar/parameters/v2/JawOpen", 0.5)).any());
        assert!(!apply(&mut t, &msg("/command/set/gui_OutputMultiplier/", 1.0)).any());
        assert!(!apply(
            &mut t,
            &Message::new("/avatar/parameters/v2/EyeX", vec![Arg::Str("x".into())])
        )
        .any());
        assert!(!apply(&mut t, &Message::new("/avatar/parameters/v2/EyeX", vec![])).any());
        assert_eq!(t, Tracking::default());
    }

    /// A block as EyeTrackVR writes it.
    fn block(seq: u32, count: u32, eyes: [([f32; 3], f32, u32); 3]) -> Vec<u8> {
        let mut b = vec![0u8; SHM_LEN];
        b[0..4].copy_from_slice(b"ETVG");
        b[4..6].copy_from_slice(&1u16.to_le_bytes());
        b[6..8].copy_from_slice(&256u16.to_le_bytes());
        b[8..12].copy_from_slice(&seq.to_le_bytes());
        b[16..20].copy_from_slice(&1u32.to_le_bytes());
        b[20..24].copy_from_slice(&count.to_le_bytes());
        for (i, (d, open, flags)) in eyes.iter().enumerate() {
            let at = 48 + 32 * i;
            for (k, v) in d.iter().enumerate() {
                b[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
            }
            b[at + 12..at + 16].copy_from_slice(&open.to_le_bytes());
            b[at + 16..at + 20].copy_from_slice(&1f32.to_le_bytes());
            b[at + 20..at + 24].copy_from_slice(&flags.to_le_bytes());
        }
        for (at, v) in [(144, 40f32), (148, 15.0), (152, 40.0)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let crc = crc32(&b[16..]);
        b[12..16].copy_from_slice(&crc.to_le_bytes());
        b
    }

    #[test]
    fn crc_is_zlibs() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn shared_memory_gaze_matches_the_osc_scale() {
        let yaw = 20f32.to_radians();
        // Left eye 20° right; right eye at the full 15° up range.
        let left = [yaw.sin(), 0.0, -yaw.cos()];
        let up = 15f32.to_radians();
        let right = [0.0, up.sin(), -up.cos()];
        let b = block(
            4,
            9,
            [(left, 0.5, 3), (right, 1.0, 1), ([0.0, 0.0, -1.0], 1.0, 3)],
        );
        let s = parse_shm(&b).expect("valid block");
        assert_eq!(s.sample_count, 9);
        let mut t = Tracking::default();
        assert!(apply_shm(&mut t, &s).eyes);
        let want = 20f32.to_radians().tan() / 40f32.to_radians().tan();
        assert!((t.left.gaze[0] - want).abs() < 1e-5);
        assert!(t.left.gaze[1].abs() < 1e-6);
        assert_eq!(t.left.openness, 0.5);
        assert!((t.right.gaze[1] - 1.0).abs() < 1e-5);
        assert_eq!(t.right.openness, 1.0, "openness flag not set: untouched");
    }

    #[test]
    fn bad_shared_memory_is_rejected() {
        let good = block(2, 1, [([0.0, 0.0, -1.0], 1.0, 3); 3]);
        assert!(parse_shm(&good).is_some());
        let mut torn = good.clone();
        torn[60] ^= 0xFF; // body changed, CRC not updated
        assert!(parse_shm(&torn).is_none());
        let writing = block(3, 1, [([0.0, 0.0, -1.0], 1.0, 3); 3]);
        assert!(parse_shm(&writing).is_none(), "odd seq: mid-update");
        let mut magic = good.clone();
        magic[0] = b'X';
        assert!(parse_shm(&magic).is_none());
        assert!(parse_shm(&good[..255]).is_none());
        // Nothing published yet, or gaze backwards: untouched.
        let mut t = Tracking::default();
        let empty = parse_shm(&block(2, 0, [([0.0, 0.0, -1.0], 0.2, 3); 3])).unwrap();
        assert!(!apply_shm(&mut t, &empty).any());
        let back = parse_shm(&block(2, 5, [([0.0, 0.0, 1.0], f32::NAN, 3); 3])).unwrap();
        assert!(!apply_shm(&mut t, &back).any());
        assert_eq!(t, Tracking::default());
    }
}
