//! Android MeowFace (Suvidriel): its UDP JSON stream into the tracking
//! state. For testing face tracking on desktop VRChat without a headset.
//!
//! Ported in part from VRCFaceTracking's MeowFace module
//! (<https://github.com/regzo2/VRCFaceTracking-MeowFace>, Apache-2.0, see
//! docs/VRCFaceTracking-LICENSE.txt for the licence text): the JSON shape,
//! the eye maths (degrees to radians, openness from blink and squint) and
//! the few mouth bindings that differ from [`crate::arkit`]'s table.
//!
//! ## Connecting
//!
//! No request packet: the app sends UDP datagrams to the PC IP and port
//! typed into it (tap "Waiting for connection or Click to enter PC ip").
//! The default port, which the VRCFaceTracking module listens on, is
//! **12345**. The PC never sends anything.
//!
//! ## Datagram (UTF-8 JSON, one frame)
//!
//! ```json
//! {"Timestamp":1700000000000,"Hotkey":-1,"FaceFound":true,
//!  "Rotation":{"x":0,"y":0,"z":0},"Position":{"x":0,"y":0,"z":0},
//!  "EyeLeft":{"x":0,"y":0,"z":0},"EyeRight":{"x":0,"y":0,"z":0},
//!  "BlendShapes":[{"k":"jawOpen","v":0.1},{"k":"eyeBlinkLeft","v":0.0}]}
//! ```
//!
//! Blendshape names are ARKit's identifiers plus `browInnerUpLeft` /
//! `browInnerUpRight` and `head*` entries; values 0..1. `EyeLeft` /
//! `EyeRight` are rotations in degrees.
//!
//! ## Mapping (VRCFaceTracking's module)
//!
//! - Gaze (radians, as the module): `x = eye.y * pi/180`,
//!   `y = -eye.x * pi/180`; clamped to -1..1.
//! - Openness: `1 - min(1, blink + blink^0.33 * squint^1.25)`.
//! - Shapes through [`crate::arkit`], except: both LipSuckUpper sides are
//!   `mouthRollUpper` as it is, MouthUpperDeepen follows `mouthUpperUp`,
//!   MouthRaiserLower follows `mouthShrugUpper` (MeowFace has no lower
//!   shrug), and the shapes MeowFace doesn't track are simulated:
//!   CheekSquint = `mouthSmile`, MouthDimple = `mouthSmile * 0.5`,
//!   MouthStretch = `mouthFrown * 0.5`.

use crate::arkit::{self, idx, Arkit};
use crate::tracking::{shape, Touched, Tracking};
use serde_json::Value;

/// The app's default port (and the VRCFaceTracking module's).
pub const PORT: u16 = 12345;

/// Degrees to radians, the module's constant.
const RADIAN: f32 = 0.0174533;

/// One parsed frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Packet {
    /// False when the app lost the face: such a frame is ignored.
    pub face_found: bool,
    /// `[x, y, z]` degrees.
    pub eye_left: Option<[f32; 3]>,
    pub eye_right: Option<[f32; 3]>,
    pub blend: Arkit,
    /// `browInnerUpLeft`, `browInnerUpRight` (MeowFace sends them apart).
    pub brow_inner: [Option<f32>; 2],
}

fn vec3(v: &Value) -> Option<[f32; 3]> {
    let f = |k: &str| {
        let x = v.get(k)?.as_f64()? as f32;
        x.is_finite().then_some(x)
    };
    Some([f("x")?, f("y")?, f("z")?])
}

/// Parses one datagram. None unless it's a JSON object with a
/// `BlendShapes` array.
pub fn parse(data: &[u8]) -> Option<Packet> {
    if data.is_empty() || data.len() > 64 * 1024 {
        return None;
    }
    let v: Value = serde_json::from_slice(data).ok()?;
    let shapes = v.get("BlendShapes")?.as_array()?;
    let mut p = Packet {
        face_found: v.get("FaceFound").and_then(Value::as_bool).unwrap_or(true),
        eye_left: v.get("EyeLeft").and_then(vec3),
        eye_right: v.get("EyeRight").and_then(vec3),
        ..Packet::default()
    };
    for s in shapes {
        let (Some(k), Some(x)) = (
            s.get("k").and_then(Value::as_str),
            s.get("v").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let x = x as f32;
        if !x.is_finite() {
            continue;
        }
        if k.eq_ignore_ascii_case("browInnerUpLeft") {
            p.brow_inner[0] = Some(x.clamp(0.0, 1.0));
        } else if k.eq_ignore_ascii_case("browInnerUpRight") {
            p.brow_inner[1] = Some(x.clamp(0.0, 1.0));
        } else {
            p.blend.set_named(k, x);
        }
    }
    Some(p)
}

/// Applies a frame.
pub fn apply_packet(t: &mut Tracking, p: &Packet) -> Touched {
    if !p.face_found {
        return Touched::default();
    }
    let a = &p.blend;
    let mut touched = arkit::apply(t, a);
    let v = &a.v;
    // MeowFace's own bindings where they differ from the ARKit table.
    if a.has_face() {
        let s = &mut t.shapes;
        s[shape::LIP_SUCK_UPPER_LEFT] = v[idx::MOUTH_ROLL_UPPER];
        s[shape::LIP_SUCK_UPPER_RIGHT] = v[idx::MOUTH_ROLL_UPPER];
        s[shape::MOUTH_UPPER_DEEPEN_LEFT] = v[idx::MOUTH_UPPER_UP_LEFT];
        s[shape::MOUTH_UPPER_DEEPEN_RIGHT] = v[idx::MOUTH_UPPER_UP_RIGHT];
        s[shape::MOUTH_RAISER_LOWER] = v[idx::MOUTH_SHRUG_UPPER];
        s[shape::CHEEK_SQUINT_LEFT] = v[idx::MOUTH_SMILE_LEFT];
        s[shape::CHEEK_SQUINT_RIGHT] = v[idx::MOUTH_SMILE_RIGHT];
        s[shape::MOUTH_DIMPLE_LEFT] = v[idx::MOUTH_SMILE_LEFT] * 0.5;
        s[shape::MOUTH_DIMPLE_RIGHT] = v[idx::MOUTH_SMILE_RIGHT] * 0.5;
        s[shape::MOUTH_STRETCH_LEFT] = v[idx::MOUTH_FROWN_LEFT] * 0.5;
        s[shape::MOUTH_STRETCH_RIGHT] = v[idx::MOUTH_FROWN_RIGHT] * 0.5;
    }
    for (side, inner) in p.brow_inner.iter().enumerate() {
        if let Some(x) = inner {
            let target = [shape::BROW_INNER_UP_LEFT, shape::BROW_INNER_UP_RIGHT][side];
            t.shapes[target] = *x;
            touched.face = true;
        }
    }
    if a.has_eyes() {
        let open =
            |blink: f32, squint: f32| 1.0 - (blink + blink.powf(0.33) * squint.powf(1.25)).min(1.0);
        t.left.openness = open(v[idx::EYE_BLINK_LEFT], v[idx::EYE_SQUINT_LEFT]);
        t.right.openness = open(v[idx::EYE_BLINK_RIGHT], v[idx::EYE_SQUINT_RIGHT]);
    }
    if let (Some(l), Some(r)) = (p.eye_left, p.eye_right) {
        for (eye, rot) in [(&mut t.left, l), (&mut t.right, r)] {
            eye.gaze = [
                (rot[1] * RADIAN).clamp(-1.0, 1.0),
                (-rot[0] * RADIAN).clamp(-1.0, 1.0),
            ];
        }
        touched.eyes = true;
    } else if a.has_eyes() {
        a.apply_look_gaze(t);
    }
    touched
}

/// Parses and applies one datagram. Nothing is touched for a bad one.
pub fn apply(t: &mut Tracking, data: &[u8]) -> Touched {
    match parse(data) {
        Some(p) => apply_packet(t, &p),
        None => Touched::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"Timestamp":1700000000000,"Hotkey":-1,"FaceFound":true,
        "Rotation":{"x":1,"y":2,"z":3},"Position":{"x":0,"y":0,"z":0},
        "EyeLeft":{"x":10,"y":20,"z":0},"EyeRight":{"x":-10,"y":-40,"z":0},
        "BlendShapes":[
          {"k":"jawOpen","v":0.6},{"k":"mouthSmileLeft","v":0.8},
          {"k":"mouthFrownRight","v":0.4},{"k":"eyeBlinkLeft","v":0.5},
          {"k":"eyeSquintLeft","v":0.5},{"k":"eyeBlinkRight","v":0.0},
          {"k":"browDownLeft","v":0.3},{"k":"browInnerUpLeft","v":0.7},
          {"k":"mouthRollUpper","v":0.5},{"k":"mouthShrugUpper","v":0.2},
          {"k":"mouthUpperUpRight","v":0.9},{"k":"headLeft","v":0.4},
          {"k":"tongueOut","v":0.1},{"k":"cheekPuff","v":0.25}]}"#;

    #[test]
    fn applies_the_vrcft_module_mapping() {
        let mut t = Tracking::default();
        let got = apply(&mut t, SAMPLE.as_bytes());
        assert!(got.eyes && got.face);
        let s = |i: usize| t.shapes[i];
        assert_eq!(s(shape::JAW_OPEN), 0.6);
        assert_eq!(s(shape::MOUTH_CORNER_PULL_LEFT), 0.8);
        assert_eq!(s(shape::MOUTH_CORNER_SLANT_LEFT), 0.8);
        assert_eq!(s(shape::MOUTH_FROWN_RIGHT), 0.4);
        assert_eq!(s(shape::BROW_LOWERER_LEFT), 0.3);
        assert_eq!(s(shape::BROW_PINCH_LEFT), 0.3);
        assert_eq!(s(shape::BROW_INNER_UP_LEFT), 0.7);
        assert_eq!(s(shape::BROW_INNER_UP_RIGHT), 0.0);
        assert_eq!(s(shape::TONGUE_OUT), 0.1);
        assert_eq!(s(shape::CHEEK_PUFF_RIGHT), 0.25);
        // MeowFace's own bindings.
        assert_eq!(s(shape::LIP_SUCK_UPPER_LEFT), 0.5, "plain roll");
        assert_eq!(s(shape::LIP_SUCK_UPPER_RIGHT), 0.5);
        assert_eq!(s(shape::MOUTH_UPPER_DEEPEN_RIGHT), 0.9);
        assert_eq!(s(shape::MOUTH_RAISER_LOWER), 0.2);
        assert_eq!(s(shape::CHEEK_SQUINT_LEFT), 0.8);
        assert_eq!(s(shape::MOUTH_DIMPLE_LEFT), 0.4);
        assert_eq!(s(shape::MOUTH_STRETCH_RIGHT), 0.2);
    }

    #[test]
    fn eyes_follow_the_module_maths() {
        let mut t = Tracking::default();
        apply(&mut t, SAMPLE.as_bytes());
        // gaze.x = eye.y in radians, gaze.y = -eye.x in radians.
        assert!((t.left.gaze[0] - 20.0 * RADIAN).abs() < 1e-6);
        assert!((t.left.gaze[1] + 10.0 * RADIAN).abs() < 1e-6);
        assert!((t.right.gaze[0] + 40.0 * RADIAN).abs() < 1e-6);
        assert!((t.right.gaze[1] - 10.0 * RADIAN).abs() < 1e-6);
        // 1 - (0.5 + 0.5^0.33 * 0.5^1.25)
        let want = 1.0 - (0.5 + 0.5f32.powf(0.33) * 0.5f32.powf(1.25));
        assert!((t.left.openness - want).abs() < 1e-6, "{}", t.left.openness);
        assert_eq!(t.right.openness, 1.0);
        let mut closed = Tracking::default();
        apply(
            &mut closed,
            br#"{"BlendShapes":[{"k":"eyeBlinkLeft","v":1.0},{"k":"eyeSquintLeft","v":1.0}]}"#,
        );
        assert_eq!(closed.left.openness, 0.0);
    }

    #[test]
    fn without_eye_vectors_gaze_comes_from_the_look_shapes() {
        let mut t = Tracking::default();
        let got = apply(
            &mut t,
            br#"{"BlendShapes":[{"k":"eyeLookOutRight","v":0.5},{"k":"eyeBlinkLeft","v":0}]}"#,
        );
        assert!(got.eyes);
        assert_eq!(t.right.gaze, [0.5, 0.0]);
    }

    #[test]
    fn a_lost_face_is_ignored() {
        let mut t = Tracking::default();
        let d = br#"{"FaceFound":false,"BlendShapes":[{"k":"jawOpen","v":1.0}]}"#;
        assert!(parse(d).is_some());
        assert!(!apply(&mut t, d).any());
        assert_eq!(t, Tracking::default());
    }

    #[test]
    fn malformed_input_is_rejected() {
        for bad in [
            &b""[..],
            b"hello",
            b"[]",
            b"{}",
            b"{\"BlendShapes\":5}",
            b"{\"BlendShapes\":[",
            b"\xff\xfe",
            b"jawOpen-30|eyeBlink_L-4",
        ] {
            assert_eq!(parse(bad), None, "{:?}", String::from_utf8_lossy(bad));
        }
        // Bad entries are skipped, not fatal.
        let mut t = Tracking::default();
        let got = apply(
            &mut t,
            br#"{"BlendShapes":[{"k":"jawOpen"},{"v":1},{"k":"nope","v":1},{"k":"jawOpen","v":"x"},{"k":"jawLeft","v":0.5}]}"#,
        );
        assert_eq!(
            got,
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::JAW_LEFT], 0.5);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.0);
        // Out of range values clamp; an eye vector with a missing axis is dropped.
        let p =
            parse(br#"{"EyeLeft":{"x":1,"y":2},"BlendShapes":[{"k":"jawOpen","v":7}]}"#).unwrap();
        assert_eq!(p.eye_left, None);
        assert_eq!(p.blend.v[idx::JAW_OPEN], 1.0);
        assert!(parse(&vec![b' '; 70_000]).is_none());
    }
}
