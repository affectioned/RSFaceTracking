//! PICO 4 Pro / PICO 4 Enterprise face and eye tracking.
//!
//! The PC streaming app (PICO Connect with `lab.faceTrackingTransferProtocol
//! = 2`, Streaming Assistant, Business Streaming) sends unsolicited UDP
//! datagrams to 127.0.0.1. No handshake: we only listen.
//!
//! Ported in part from UnifiedPicoModule
//! (<https://github.com/WolalaQAQ/UnifiedPicoModule> @ 7c766d89, MIT,
//! Copyright (c) 2026 UnifiedPicoModule contributors): the shape bindings
//! (`Mapping/NeutralFaceMapper.cs`), the eye derivation
//! (`Mapping/EyeResolver.cs`) and the acceptance rules of
//! `Protocol/Header16Decoder.cs` / `BodyOnlyDecoder.cs`. The packet layout is
//! PICO's own `PxrFTInfo` (`PxrTypes.h`) and `BlendShapeIndex` order
//! (PICO Unity Integration SDK `PXR_Type.cs`); those are facts of the format.
//!
//! ## Wire format (little-endian, packed)
//!
//! Port 29765 (current): a 16-byte header, then the body.
//!
//! | off | size | type | field                                         |
//! |-----|------|------|-----------------------------------------------|
//! | 0   | 1    | u8   | start code 1 (seen `0x00`)                    |
//! | 1   | 1    | u8   | start code 2 (seen `0x33`)                    |
//! | 2   | 1    | u8   | tracking type: **2 = face / eye** (checked)   |
//! | 3   | 1    | u8   | sub type (seen 1)                             |
//! | 4   | 1    | u8   | multi packet (seen 0)                         |
//! | 5   | 1    | u8   | current packet index (seen 1)                 |
//! | 6   | 2    | u16  | version (seen 1)                              |
//! | 8   | 8    | u64  | timestamp (units unknown, unused)             |
//!
//! Port 29763 (legacy Streaming Assistant): the body alone.
//!
//! Body (`PxrFTInfo`, 892 bytes; offsets from the body's start):
//!
//! | off | size | type      | field                                   |
//! |-----|------|-----------|-----------------------------------------|
//! | 0   | 8    | i64       | timestamp (unused)                      |
//! | 8   | 288  | f32 × 72  | blend shape weights, [`BLEND`] order    |
//! | 296 | 40   | f32 × 10  | videoInputValid (never set by PICO Connect; ignored) |
//! | 336 | 4    | f32       | laughingProb (unused)                   |
//! | 340 | 40   | f32 × 10  | emotionProb (unused)                    |
//! | 380 | 512  | f32 × 128 | reserved                                |
//!
//! So on 29765 shape `i` is at absolute offset `24 + 4 i`. PICO Connect
//! 10.6.6 sends 912 bytes (4 unknown trailing bytes): lengths are lower
//! bounds. There's no gaze vector, openness or pupil in the stream: eyes are
//! derived from the EyeLook* / EyeBlink* shapes, and pupils stay "no data".

use crate::tracking::{shape, Touched, Tracking};

/// Current format: header + body.
pub const PORT: u16 = 29765;
/// Legacy Streaming Assistant format: body only.
pub const LEGACY_PORT: u16 = 29763;

pub const HEADER_LEN: usize = 16;
pub const BODY_LEN: usize = 892;
/// Header `tracking_type` for face / eye data.
pub const TRACKING_FACE: u8 = 2;
/// Blend shapes in the body.
pub const BLENDS: usize = 72;
const SHAPES_AT: usize = 8;

/// What PICO Connect users have to change (read-only hint; we never write
/// PICO's settings).
pub const CONNECT_SETUP_HINT: &str = "PICO Connect doesn't send face tracking to PC apps by \
default. Quit PICO Connect, open %APPDATA%\\PICO Connect\\settings.json, set \
\"faceTrackingTransferProtocol\" to 2 inside \"lab\", save, then start PICO Connect again.";

/// PICO's `BlendShapeIndex` (ARKit names in PICO's order, then visemes).
pub mod blend {
    pub const EYE_LOOK_DOWN_L: usize = 0;
    pub const NOSE_SNEER_L: usize = 1;
    pub const EYE_LOOK_IN_L: usize = 2;
    pub const BROW_INNER_UP: usize = 3;
    pub const BROW_DOWN_R: usize = 4;
    pub const MOUTH_CLOSE: usize = 5;
    pub const MOUTH_LOWER_DOWN_R: usize = 6;
    pub const JAW_OPEN: usize = 7;
    pub const MOUTH_UPPER_UP_R: usize = 8;
    pub const MOUTH_SHRUG_UPPER: usize = 9;
    pub const MOUTH_FUNNEL: usize = 10;
    pub const EYE_LOOK_IN_R: usize = 11;
    pub const EYE_LOOK_DOWN_R: usize = 12;
    pub const NOSE_SNEER_R: usize = 13;
    pub const MOUTH_ROLL_UPPER: usize = 14;
    pub const JAW_RIGHT: usize = 15;
    pub const BROW_DOWN_L: usize = 16;
    pub const MOUTH_SHRUG_LOWER: usize = 17;
    pub const MOUTH_ROLL_LOWER: usize = 18;
    pub const MOUTH_SMILE_L: usize = 19;
    pub const MOUTH_PRESS_L: usize = 20;
    pub const MOUTH_SMILE_R: usize = 21;
    pub const MOUTH_PRESS_R: usize = 22;
    pub const MOUTH_DIMPLE_R: usize = 23;
    pub const MOUTH_LEFT: usize = 24;
    pub const JAW_FORWARD: usize = 25;
    pub const EYE_SQUINT_L: usize = 26;
    pub const MOUTH_FROWN_L: usize = 27;
    pub const EYE_BLINK_L: usize = 28;
    pub const CHEEK_SQUINT_L: usize = 29;
    pub const BROW_OUTER_UP_L: usize = 30;
    pub const EYE_LOOK_UP_L: usize = 31;
    pub const JAW_LEFT: usize = 32;
    pub const MOUTH_STRETCH_L: usize = 33;
    pub const MOUTH_PUCKER: usize = 34;
    pub const EYE_LOOK_UP_R: usize = 35;
    pub const BROW_OUTER_UP_R: usize = 36;
    pub const CHEEK_SQUINT_R: usize = 37;
    pub const EYE_BLINK_R: usize = 38;
    pub const MOUTH_UPPER_UP_L: usize = 39;
    pub const MOUTH_FROWN_R: usize = 40;
    pub const EYE_SQUINT_R: usize = 41;
    pub const MOUTH_STRETCH_R: usize = 42;
    pub const CHEEK_PUFF: usize = 43;
    pub const EYE_LOOK_OUT_L: usize = 44;
    pub const EYE_LOOK_OUT_R: usize = 45;
    pub const EYE_WIDE_R: usize = 46;
    pub const EYE_WIDE_L: usize = 47;
    pub const MOUTH_RIGHT: usize = 48;
    pub const MOUTH_DIMPLE_L: usize = 49;
    pub const MOUTH_LOWER_DOWN_L: usize = 50;
    pub const TONGUE_OUT: usize = 51;
    // 52..72: visemes (PP CH o O I u RR XX aa i FF U TH kk SS e DD E nn sil),
    // unused by every PC module.
}

/// PICO shape → Unified Expressions shapes (UnifiedPicoModule's
/// `NeutralFaceMapper` bindings; values clamped to 0..1).
const BINDINGS: &[(usize, &[usize])] = {
    use blend as p;
    use shape as u;
    &[
        (p::EYE_SQUINT_L, &[u::EYE_SQUINT_LEFT]),
        (p::EYE_SQUINT_R, &[u::EYE_SQUINT_RIGHT]),
        (p::EYE_WIDE_L, &[u::EYE_WIDE_LEFT]),
        (p::EYE_WIDE_R, &[u::EYE_WIDE_RIGHT]),
        (p::BROW_DOWN_L, &[u::BROW_PINCH_LEFT, u::BROW_LOWERER_LEFT]),
        (
            p::BROW_DOWN_R,
            &[u::BROW_PINCH_RIGHT, u::BROW_LOWERER_RIGHT],
        ),
        (p::BROW_OUTER_UP_L, &[u::BROW_OUTER_UP_LEFT]),
        (p::BROW_OUTER_UP_R, &[u::BROW_OUTER_UP_RIGHT]),
        (
            p::BROW_INNER_UP,
            &[u::BROW_INNER_UP_LEFT, u::BROW_INNER_UP_RIGHT],
        ),
        (p::CHEEK_SQUINT_L, &[u::CHEEK_SQUINT_LEFT]),
        (p::CHEEK_SQUINT_R, &[u::CHEEK_SQUINT_RIGHT]),
        (p::CHEEK_PUFF, &[u::CHEEK_PUFF_LEFT, u::CHEEK_PUFF_RIGHT]),
        (p::JAW_OPEN, &[u::JAW_OPEN]),
        (p::JAW_LEFT, &[u::JAW_LEFT]),
        (p::JAW_RIGHT, &[u::JAW_RIGHT]),
        (p::JAW_FORWARD, &[u::JAW_FORWARD]),
        (p::MOUTH_CLOSE, &[u::MOUTH_CLOSED]),
        (
            p::MOUTH_ROLL_UPPER,
            &[u::LIP_SUCK_UPPER_LEFT, u::LIP_SUCK_UPPER_RIGHT],
        ),
        (
            p::MOUTH_ROLL_LOWER,
            &[u::LIP_SUCK_LOWER_LEFT, u::LIP_SUCK_LOWER_RIGHT],
        ),
        (
            p::MOUTH_FUNNEL,
            &[
                u::LIP_FUNNEL_UPPER_LEFT,
                u::LIP_FUNNEL_UPPER_RIGHT,
                u::LIP_FUNNEL_LOWER_LEFT,
                u::LIP_FUNNEL_LOWER_RIGHT,
            ],
        ),
        (
            p::MOUTH_PUCKER,
            &[
                u::LIP_PUCKER_UPPER_LEFT,
                u::LIP_PUCKER_UPPER_RIGHT,
                u::LIP_PUCKER_LOWER_LEFT,
                u::LIP_PUCKER_LOWER_RIGHT,
            ],
        ),
        (
            p::MOUTH_UPPER_UP_L,
            &[u::MOUTH_UPPER_UP_LEFT, u::MOUTH_UPPER_DEEPEN_LEFT],
        ),
        (
            p::MOUTH_UPPER_UP_R,
            &[u::MOUTH_UPPER_UP_RIGHT, u::MOUTH_UPPER_DEEPEN_RIGHT],
        ),
        (p::NOSE_SNEER_L, &[u::NOSE_SNEER_LEFT]),
        (p::NOSE_SNEER_R, &[u::NOSE_SNEER_RIGHT]),
        (p::MOUTH_LOWER_DOWN_L, &[u::MOUTH_LOWER_DOWN_LEFT]),
        (p::MOUTH_LOWER_DOWN_R, &[u::MOUTH_LOWER_DOWN_RIGHT]),
        (p::MOUTH_LEFT, &[u::MOUTH_UPPER_LEFT, u::MOUTH_LOWER_LEFT]),
        (
            p::MOUTH_RIGHT,
            &[u::MOUTH_UPPER_RIGHT, u::MOUTH_LOWER_RIGHT],
        ),
        (
            p::MOUTH_SMILE_L,
            &[u::MOUTH_CORNER_PULL_LEFT, u::MOUTH_CORNER_SLANT_LEFT],
        ),
        (
            p::MOUTH_SMILE_R,
            &[u::MOUTH_CORNER_PULL_RIGHT, u::MOUTH_CORNER_SLANT_RIGHT],
        ),
        (p::MOUTH_FROWN_L, &[u::MOUTH_FROWN_LEFT]),
        (p::MOUTH_FROWN_R, &[u::MOUTH_FROWN_RIGHT]),
        (p::MOUTH_STRETCH_L, &[u::MOUTH_STRETCH_LEFT]),
        (p::MOUTH_STRETCH_R, &[u::MOUTH_STRETCH_RIGHT]),
        (p::MOUTH_DIMPLE_L, &[u::MOUTH_DIMPLE_LEFT]),
        (p::MOUTH_DIMPLE_R, &[u::MOUTH_DIMPLE_RIGHT]),
        (p::MOUTH_SHRUG_UPPER, &[u::MOUTH_RAISER_UPPER]),
        (p::MOUTH_SHRUG_LOWER, &[u::MOUTH_RAISER_LOWER]),
        (p::MOUTH_PRESS_L, &[u::MOUTH_PRESS_LEFT]),
        (p::MOUTH_PRESS_R, &[u::MOUTH_PRESS_RIGHT]),
        (p::TONGUE_OUT, &[u::TONGUE_OUT]),
    ]
};

/// Which of the two formats a datagram is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Port 29765: 16-byte header + body.
    Header16,
    /// Port 29763: body only.
    BodyOnly,
}

impl Format {
    pub fn port(self) -> u16 {
        match self {
            Format::Header16 => PORT,
            Format::BodyOnly => LEGACY_PORT,
        }
    }
}

/// The 72 blend shapes of a datagram, or None if it isn't face data.
/// Non-finite weights come back as None ("not present").
pub fn blends(format: Format, d: &[u8]) -> Option<[Option<f32>; BLENDS]> {
    let body = match format {
        Format::Header16 => {
            if d.len() < HEADER_LEN + BODY_LEN || d[2] != TRACKING_FACE {
                return None;
            }
            &d[HEADER_LEN..]
        }
        Format::BodyOnly => {
            if d.len() < BODY_LEN {
                return None;
            }
            d
        }
    };
    let mut out = [None; BLENDS];
    for (i, o) in out.iter_mut().enumerate() {
        let at = SHAPES_AT + 4 * i;
        let v = f32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]);
        *o = v.is_finite().then_some(v);
    }
    Some(out)
}

/// Apply one datagram. Missing (non-finite) shapes keep their last value,
/// as UnifiedPicoModule does.
pub fn apply(t: &mut Tracking, format: Format, d: &[u8]) -> Touched {
    match blends(format, d) {
        Some(b) => apply_blends(t, &b),
        None => Touched::default(),
    }
}

/// Apply decoded blend shapes: eyes derived, face shapes 1:1.
pub fn apply_blends(t: &mut Tracking, b: &[Option<f32>; BLENDS]) -> Touched {
    use blend as p;
    let mut touched = Touched::default();
    // Gaze: (in − out, up − down) for the left eye, (out − in, up − down)
    // for the right; +x right, +y up. Expression weights, not angles.
    for left in [true, false] {
        let (inside, outside, up, down, blink) = if left {
            (
                p::EYE_LOOK_IN_L,
                p::EYE_LOOK_OUT_L,
                p::EYE_LOOK_UP_L,
                p::EYE_LOOK_DOWN_L,
                p::EYE_BLINK_L,
            )
        } else {
            (
                p::EYE_LOOK_IN_R,
                p::EYE_LOOK_OUT_R,
                p::EYE_LOOK_UP_R,
                p::EYE_LOOK_DOWN_R,
                p::EYE_BLINK_R,
            )
        };
        let eye = if left { &mut t.left } else { &mut t.right };
        if let (Some(i), Some(o), Some(u), Some(d)) = (b[inside], b[outside], b[up], b[down]) {
            let x = if left { i - o } else { o - i };
            eye.gaze = [x.clamp(-1.0, 1.0), (u - d).clamp(-1.0, 1.0)];
            touched.eyes = true;
        }
        if let Some(bl) = b[blink] {
            eye.openness = (1.0 - bl).clamp(0.0, 1.0);
            touched.eyes = true;
        }
        // No pupil in this stream.
        eye.pupil_mm = 0.0;
    }
    for (input, outputs) in BINDINGS {
        let Some(v) = b[*input] else { continue };
        for o in *outputs {
            t.shapes[*o] = v.clamp(0.0, 1.0);
            if *o < 4 {
                touched.eyes = true;
            } else {
                touched.face = true;
            }
        }
    }
    touched
}

/// Is PICO Connect (or Business Streaming 2.x) set up to send face
/// tracking? From its `settings.json` (read only, never written).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectSetup {
    /// `lab.faceTrackingTransferProtocol` is 2.
    Ready,
    /// Missing or another value (0 is PICO Connect's default).
    NotSet(Option<i64>),
    /// Not JSON (or not an object).
    Unreadable,
}

/// Check PICO Connect's `settings.json` text.
pub fn connect_setup(json: &str) -> ConnectSetup {
    let json = json.trim_start_matches('\u{feff}');
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return ConnectSetup::Unreadable;
    };
    if !v.is_object() {
        return ConnectSetup::Unreadable;
    }
    let p = v
        .get("lab")
        .and_then(|l| l.get("faceTrackingTransferProtocol"));
    let n = p.and_then(|p| {
        p.as_i64()
            .or_else(|| p.as_f64().map(|f| f as i64))
            .or_else(|| p.as_str().and_then(|s| s.trim().parse().ok()))
    });
    if n == Some(2) {
        ConnectSetup::Ready
    } else {
        ConnectSetup::NotSet(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body with the given shapes (rest 0).
    fn body(set: &[(usize, f32)]) -> Vec<u8> {
        let mut b = vec![0u8; BODY_LEN];
        b[0..8].copy_from_slice(&123i64.to_le_bytes());
        for (i, v) in set {
            let at = SHAPES_AT + 4 * i;
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    fn header16(set: &[(usize, f32)]) -> Vec<u8> {
        let mut d = vec![0x00, 0x33, 2, 1, 0, 1, 1, 0];
        d.extend_from_slice(&7u64.to_le_bytes());
        d.extend(body(set));
        d.extend_from_slice(&[0; 4]); // PICO Connect 10.6.6's trailing bytes
        assert_eq!(d.len(), 912);
        d
    }

    #[test]
    fn offsets_match_the_struct() {
        // Shape i at absolute 24 + 4 i on 29765.
        let d = header16(&[(blend::JAW_OPEN, 0.5), (blend::TONGUE_OUT, 0.25)]);
        let at = 24 + 4 * blend::JAW_OPEN;
        assert_eq!(f32::from_le_bytes(d[at..at + 4].try_into().unwrap()), 0.5);
        let b = blends(Format::Header16, &d).unwrap();
        assert_eq!(b[blend::JAW_OPEN], Some(0.5));
        assert_eq!(b[blend::TONGUE_OUT], Some(0.25));
        // Body-only: the same struct from 0.
        let b = blends(Format::BodyOnly, &body(&[(blend::JAW_OPEN, 0.5)])).unwrap();
        assert_eq!(b[blend::JAW_OPEN], Some(0.5));
        assert_eq!(BINDINGS.len(), 42);
    }

    #[test]
    fn eyes_are_derived_from_the_look_and_blink_shapes() {
        use blend::*;
        let mut t = Tracking::default();
        let d = header16(&[
            // Both eyes look right and a bit up; left half closed.
            (EYE_LOOK_IN_L, 0.6),
            (EYE_LOOK_OUT_L, 0.1),
            (EYE_LOOK_UP_L, 0.3),
            (EYE_LOOK_OUT_R, 0.7),
            (EYE_LOOK_IN_R, 0.2),
            (EYE_LOOK_DOWN_R, 0.4),
            (EYE_BLINK_L, 0.5),
            (EYE_BLINK_R, 1.0),
        ]);
        let tch = apply(&mut t, Format::Header16, &d);
        assert!(tch.eyes);
        assert!((t.left.gaze[0] - 0.5).abs() < 1e-6, "in − out");
        assert!((t.left.gaze[1] - 0.3).abs() < 1e-6, "up − down");
        assert!((t.right.gaze[0] - 0.5).abs() < 1e-6, "out − in");
        assert!((t.right.gaze[1] + 0.4).abs() < 1e-6);
        assert_eq!(t.left.openness, 0.5);
        assert_eq!(t.right.openness, 0.0);
        assert_eq!(t.left.pupil_mm, 0.0, "no pupil data");
    }

    #[test]
    fn face_shapes_map_to_unified_expressions() {
        use blend::*;
        let mut t = Tracking::default();
        let d = header16(&[
            (JAW_OPEN, 0.8),
            (MOUTH_FUNNEL, 0.4),
            (MOUTH_SMILE_L, 0.6),
            (BROW_INNER_UP, 0.3),
            (CHEEK_PUFF, 0.9),
            (MOUTH_UPPER_UP_R, 0.2),
            (EYE_WIDE_L, 0.7),
            (TONGUE_OUT, 1.5), // clamped
            (60, 1.0),         // a viseme: unused
        ]);
        let tch = apply(&mut t, Format::Header16, &d);
        assert_eq!(
            tch,
            Touched {
                eyes: true,
                face: true
            }
        );
        let s = |i| t.shapes[i];
        assert_eq!(s(shape::JAW_OPEN), 0.8);
        for i in [
            shape::LIP_FUNNEL_UPPER_LEFT,
            shape::LIP_FUNNEL_UPPER_RIGHT,
            shape::LIP_FUNNEL_LOWER_LEFT,
            shape::LIP_FUNNEL_LOWER_RIGHT,
        ] {
            assert_eq!(s(i), 0.4);
        }
        assert_eq!(s(shape::MOUTH_CORNER_PULL_LEFT), 0.6);
        assert_eq!(s(shape::MOUTH_CORNER_SLANT_LEFT), 0.6);
        assert_eq!(s(shape::BROW_INNER_UP_LEFT), 0.3);
        assert_eq!(s(shape::BROW_INNER_UP_RIGHT), 0.3);
        assert_eq!(s(shape::CHEEK_PUFF_RIGHT), 0.9);
        assert_eq!(s(shape::MOUTH_UPPER_DEEPEN_RIGHT), 0.2);
        assert_eq!(s(shape::EYE_WIDE_LEFT), 0.7);
        assert_eq!(s(shape::TONGUE_OUT), 1.0);
        assert_eq!(s(shape::TONGUE_UP), 0.0);
    }

    #[test]
    fn malformed_packets_are_rejected() {
        let mut t = Tracking::default();
        let good = header16(&[(blend::JAW_OPEN, 0.5)]);
        // Too short.
        assert!(!apply(&mut t, Format::Header16, &good[..907]).any());
        assert!(!apply(&mut t, Format::BodyOnly, &body(&[])[..891]).any());
        assert!(!apply(&mut t, Format::Header16, &[]).any());
        // Not face data.
        let mut other = good.clone();
        other[2] = 1;
        assert!(!apply(&mut t, Format::Header16, &other).any());
        assert_eq!(t, Tracking::default());
        // Exactly 908 (no trailing bytes) is fine.
        assert!(apply(&mut t, Format::Header16, &good[..908]).face);
    }

    #[test]
    fn non_finite_weights_keep_the_last_value() {
        use blend::*;
        let mut t = Tracking::default();
        apply(
            &mut t,
            Format::BodyOnly,
            &body(&[(JAW_OPEN, 0.5), (EYE_BLINK_L, 0.2)]),
        );
        apply(
            &mut t,
            Format::BodyOnly,
            &body(&[(JAW_OPEN, f32::NAN), (EYE_BLINK_L, f32::INFINITY)]),
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.5);
        assert!((t.left.openness - 0.8).abs() < 1e-6);
    }

    #[test]
    fn pico_connect_settings_are_checked() {
        let real = r#"{"lab":{"quic":false,"superResolution":false,"gamma":100,
            "faceTrackingMode":4,"faceTrackingTransferProtocol":0,"bodyTracking":false}}"#;
        assert_eq!(connect_setup(real), ConnectSetup::NotSet(Some(0)));
        let set = real.replace(
            "\"faceTrackingTransferProtocol\":0",
            "\"faceTrackingTransferProtocol\":2",
        );
        assert_eq!(connect_setup(&set), ConnectSetup::Ready);
        assert_eq!(
            connect_setup(&format!("\u{feff}{set}")),
            ConnectSetup::Ready,
            "BOM"
        );
        // At the top level (a wrong guide's advice) doesn't count.
        assert_eq!(
            connect_setup(r#"{"faceTrackingTransferProtocol":2}"#),
            ConnectSetup::NotSet(None)
        );
        assert_eq!(
            connect_setup(r#"{"lab":{"faceTrackingTransferProtocol":"2"}}"#),
            ConnectSetup::Ready
        );
        assert_eq!(connect_setup("{"), ConnectSetup::Unreadable);
        assert_eq!(connect_setup("[1]"), ConnectSetup::Unreadable);
        assert!(CONNECT_SETUP_HINT.contains("faceTrackingTransferProtocol"));
    }
}
