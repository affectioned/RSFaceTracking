//! Babble's eye data (Babble Frame Runtime on the Steam Frame, or desktop
//! Baballonia) into the tracking state.
//!
//! Written from the wire format only (interoperability; Babble's code is
//! GPL / non-commercial and isn't used). Addresses are single-float OSC
//! messages, first letter in either case:
//! - `/LeftEyeX` `/RightEyeX`: yaw -1..1 (angle / 45°), +right
//! - `/LeftEyeY` `/RightEyeY`: pitch -1..1, +up
//! - `/LeftEyeLid` `/RightEyeLid`: openness 0..1, 1 = open
//! - `/LeftEyeWiden` `/LeftEyeSquint` (and Right): 0..1
//! - `/LeftEyeDilation` (and Right): 0..1 (0 = constricted), shown as
//!   2..8 mm; `/LeftEyePupilDiameter`: already millimetres
//!
//! Face shapes (a Babble face tracker): single floats 0..1 on ARKit-style
//! names with a lower-case first letter (`/jawOpen`, `/mouthSmileLeft`,
//! `/cheekPuffLeft`, `/tongueOut`, ...), the address list of Baballonia's
//! OSC output. Baballonia can put a user-set prefix in front
//! (`/prefix/jawOpen`), so only the last path segment is matched, for the
//! eye addresses too. ARKit names become Unified Expressions by
//! VRCFaceTracking's ARKit compatibility table (its docs,
//! tutorial-avatars / compatibility / arkit): `mouthSmile*` is
//! MouthCornerPull + MouthCornerSlant, `mouthRoll*` LipSuck on both sides,
//! `mouthFunnel` / `mouthPucker` all four lip quarters, `mouthShrug*`
//! MouthRaiser, `mouthClose` MouthClosed, `mouthLeft` / `mouthRight` the
//! upper and lower lip; names Babble shares with Unified Expressions
//! (`cheekPuffLeft`, `cheekSuckLeft`, the tongue) map 1:1. See [`FACE`].

use crate::tracking::{shape, Tracking};
use rsf_osc::Message;

pub use crate::tracking::Touched;

/// Babble face address (last path segment, any case) → the Unified
/// Expressions shapes it drives.
pub const FACE: &[(&str, &[usize])] = {
    use shape::*;
    &[
        ("cheekPuffLeft", &[CHEEK_PUFF_LEFT]),
        ("cheekPuffRight", &[CHEEK_PUFF_RIGHT]),
        ("cheekSuckLeft", &[CHEEK_SUCK_LEFT]),
        ("cheekSuckRight", &[CHEEK_SUCK_RIGHT]),
        ("jawOpen", &[JAW_OPEN]),
        ("jawForward", &[JAW_FORWARD]),
        ("jawLeft", &[JAW_LEFT]),
        ("jawRight", &[JAW_RIGHT]),
        ("noseSneerLeft", &[NOSE_SNEER_LEFT]),
        ("noseSneerRight", &[NOSE_SNEER_RIGHT]),
        (
            "mouthFunnel",
            &[
                LIP_FUNNEL_UPPER_LEFT,
                LIP_FUNNEL_UPPER_RIGHT,
                LIP_FUNNEL_LOWER_LEFT,
                LIP_FUNNEL_LOWER_RIGHT,
            ],
        ),
        (
            "mouthPucker",
            &[
                LIP_PUCKER_UPPER_LEFT,
                LIP_PUCKER_UPPER_RIGHT,
                LIP_PUCKER_LOWER_LEFT,
                LIP_PUCKER_LOWER_RIGHT,
            ],
        ),
        ("mouthLeft", &[MOUTH_UPPER_LEFT, MOUTH_LOWER_LEFT]),
        ("mouthRight", &[MOUTH_UPPER_RIGHT, MOUTH_LOWER_RIGHT]),
        (
            "mouthRollUpper",
            &[LIP_SUCK_UPPER_LEFT, LIP_SUCK_UPPER_RIGHT],
        ),
        (
            "mouthRollLower",
            &[LIP_SUCK_LOWER_LEFT, LIP_SUCK_LOWER_RIGHT],
        ),
        ("mouthShrugUpper", &[MOUTH_RAISER_UPPER]),
        ("mouthShrugLower", &[MOUTH_RAISER_LOWER]),
        ("mouthClose", &[MOUTH_CLOSED]),
        (
            "mouthSmileLeft",
            &[MOUTH_CORNER_PULL_LEFT, MOUTH_CORNER_SLANT_LEFT],
        ),
        (
            "mouthSmileRight",
            &[MOUTH_CORNER_PULL_RIGHT, MOUTH_CORNER_SLANT_RIGHT],
        ),
        ("mouthFrownLeft", &[MOUTH_FROWN_LEFT]),
        ("mouthFrownRight", &[MOUTH_FROWN_RIGHT]),
        ("mouthDimpleLeft", &[MOUTH_DIMPLE_LEFT]),
        ("mouthDimpleRight", &[MOUTH_DIMPLE_RIGHT]),
        ("mouthUpperUpLeft", &[MOUTH_UPPER_UP_LEFT]),
        ("mouthUpperUpRight", &[MOUTH_UPPER_UP_RIGHT]),
        ("mouthLowerDownLeft", &[MOUTH_LOWER_DOWN_LEFT]),
        ("mouthLowerDownRight", &[MOUTH_LOWER_DOWN_RIGHT]),
        ("mouthPressLeft", &[MOUTH_PRESS_LEFT]),
        ("mouthPressRight", &[MOUTH_PRESS_RIGHT]),
        ("mouthStretchLeft", &[MOUTH_STRETCH_LEFT]),
        ("mouthStretchRight", &[MOUTH_STRETCH_RIGHT]),
        ("tongueOut", &[TONGUE_OUT]),
        ("tongueUp", &[TONGUE_UP]),
        ("tongueDown", &[TONGUE_DOWN]),
        ("tongueLeft", &[TONGUE_LEFT]),
        ("tongueRight", &[TONGUE_RIGHT]),
        ("tongueRoll", &[TONGUE_ROLL]),
        ("tongueBendDown", &[TONGUE_BEND_DOWN]),
        ("tongueCurlUp", &[TONGUE_CURL_UP]),
        ("tongueSquish", &[TONGUE_SQUISH]),
        ("tongueFlat", &[TONGUE_FLAT]),
        ("tongueTwistLeft", &[TONGUE_TWIST_LEFT]),
        ("tongueTwistRight", &[TONGUE_TWIST_RIGHT]),
    ]
};

/// Apply one message. Unknown addresses are ignored.
pub fn apply(t: &mut Tracking, m: &Message) -> Touched {
    let Some(v) = m.float() else {
        return Touched::default();
    };
    if !v.is_finite() {
        return Touched::default();
    }
    let a = m.addr.rsplit('/').next().unwrap_or("");
    if let Some((_, shapes)) = FACE.iter().find(|(n, _)| n.eq_ignore_ascii_case(a)) {
        for i in *shapes {
            t.shapes[*i] = v.clamp(0.0, 1.0);
        }
        return Touched {
            eyes: false,
            face: true,
        };
    }
    let (left, rest) = if let Some(r) = strip_ci(a, "lefteye") {
        (true, r)
    } else if let Some(r) = strip_ci(a, "righteye") {
        (false, r)
    } else {
        return Touched::default();
    };
    let eye = if left { &mut t.left } else { &mut t.right };
    match rest.to_ascii_lowercase().as_str() {
        "x" => eye.gaze[0] = v.clamp(-1.0, 1.0),
        "y" => eye.gaze[1] = v.clamp(-1.0, 1.0),
        "lid" => eye.openness = v.clamp(0.0, 1.0),
        "dilation" => eye.pupil_mm = 2.0 + 6.0 * v.clamp(0.0, 1.0),
        "pupildiameter" => eye.pupil_mm = v.max(0.0),
        "widen" => {
            t.shapes[if left {
                shape::EYE_WIDE_LEFT
            } else {
                shape::EYE_WIDE_RIGHT
            }] = v.clamp(0.0, 1.0)
        }
        "squint" => {
            t.shapes[if left {
                shape::EYE_SQUINT_LEFT
            } else {
                shape::EYE_SQUINT_RIGHT
            }] = v.clamp(0.0, 1.0)
        }
        _ => return Touched::default(),
    }
    Touched {
        eyes: true,
        face: false,
    }
}

fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &s[prefix.len()..])
}

/// Eyes back to neutral (open, ahead, no pupil data, no widen / squint).
pub fn neutral_eyes(t: &mut Tracking) {
    t.left = Default::default();
    t.right = Default::default();
    for i in [
        shape::EYE_WIDE_LEFT,
        shape::EYE_WIDE_RIGHT,
        shape::EYE_SQUINT_LEFT,
        shape::EYE_SQUINT_RIGHT,
    ] {
        t.shapes[i] = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_osc::Arg;

    fn msg(a: &str, v: f32) -> Message {
        Message::new(a, vec![Arg::Float(v)])
    }

    #[test]
    fn eye_addresses_land_in_the_right_places() {
        let mut t = Tracking::default();
        for (a, v) in [
            ("/LeftEyeX", 0.25),
            ("/leftEyeY", -0.5),
            ("/RightEyeLid", 0.3),
            ("/RightEyeWiden", 0.7),
            ("/LeftEyeSquint", 0.4),
            ("/LeftEyeDilation", 0.5),
            ("/RightEyePupilDiameter", 4.2),
        ] {
            assert!(apply(&mut t, &msg(a, v)).eyes, "{a}");
        }
        assert_eq!(t.left.gaze, [0.25, -0.5]);
        assert_eq!(t.right.openness, 0.3);
        assert_eq!(t.shapes[shape::EYE_WIDE_RIGHT], 0.7);
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.4);
        assert_eq!(t.left.pupil_mm, 5.0);
        assert_eq!(t.right.pupil_mm, 4.2);
    }

    #[test]
    fn out_of_range_and_unknown_values_are_safe() {
        let mut t = Tracking::default();
        apply(&mut t, &msg("/LeftEyeX", 7.0));
        apply(&mut t, &msg("/LeftEyeLid", -1.0));
        assert_eq!(t.left.gaze[0], 1.0);
        assert_eq!(t.left.openness, 0.0);
        assert!(!apply(&mut t, &msg("/LeftEyeX", f32::NAN)).eyes);
        assert!(!apply(&mut t, &msg("/jawOpen", f32::NAN)).any());
        assert!(!apply(&mut t, &msg("/mouthSomething", 0.5)).any());
        assert!(!apply(&mut t, &Message::new("/LeftEyeX", vec![])).eyes);
        neutral_eyes(&mut t);
        assert_eq!(t, Tracking::default());
    }

    #[test]
    fn face_addresses_map_to_unified_expressions() {
        let mut t = Tracking::default();
        for (a, v) in [
            ("/jawOpen", 0.8),
            ("/mouthSmileLeft", 0.6),
            ("/mouthFunnel", 0.4),
            ("/mouthRollLower", 0.3),
            ("/cheekPuffRight", 0.5),
            ("/mouthShrugUpper", 0.2),
            ("/mouthLeft", 0.7),
            ("/tongueTwistRight", 1.5),
            ("/babble/MouthClose", 0.1), // user prefix, any case
        ] {
            assert_eq!(
                apply(&mut t, &msg(a, v)),
                Touched {
                    eyes: false,
                    face: true
                },
                "{a}"
            );
        }
        let s = |i: usize| t.shapes[i];
        assert_eq!(s(shape::JAW_OPEN), 0.8);
        assert_eq!(s(shape::MOUTH_CORNER_PULL_LEFT), 0.6);
        assert_eq!(s(shape::MOUTH_CORNER_SLANT_LEFT), 0.6);
        assert_eq!(s(shape::MOUTH_CORNER_PULL_RIGHT), 0.0);
        for i in [
            shape::LIP_FUNNEL_UPPER_LEFT,
            shape::LIP_FUNNEL_UPPER_RIGHT,
            shape::LIP_FUNNEL_LOWER_LEFT,
            shape::LIP_FUNNEL_LOWER_RIGHT,
        ] {
            assert_eq!(s(i), 0.4);
        }
        assert_eq!(s(shape::LIP_SUCK_LOWER_RIGHT), 0.3);
        assert_eq!(s(shape::CHEEK_PUFF_RIGHT), 0.5);
        assert_eq!(s(shape::MOUTH_RAISER_UPPER), 0.2);
        assert_eq!(s(shape::MOUTH_UPPER_LEFT), 0.7);
        assert_eq!(s(shape::MOUTH_LOWER_LEFT), 0.7);
        assert_eq!(s(shape::TONGUE_TWIST_RIGHT), 1.0, "clamped");
        assert_eq!(s(shape::MOUTH_CLOSED), 0.1);
        assert_eq!(t.left, Default::default(), "eyes untouched");
        // A prefix works for the eyes too.
        assert!(apply(&mut t, &msg("/babble/LeftEyeX", 0.5)).eyes);
        assert_eq!(t.left.gaze[0], 0.5);
    }

    #[test]
    fn face_table_names_are_unique_and_in_range() {
        let mut seen = std::collections::HashSet::new();
        for (n, shapes) in FACE {
            assert!(seen.insert(n.to_ascii_lowercase()), "{n}");
            assert!(shapes
                .iter()
                .all(|i| *i >= 4 && *i < crate::tracking::SHAPES));
        }
        assert_eq!(FACE.len(), 45);
    }
}
