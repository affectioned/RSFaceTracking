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
//! Mouth shapes (from a Babble face tracker) are ignored for now.

use crate::tracking::{shape, Tracking};
use rsf_osc::Message;

/// What a message changed, so a lost source can be put back to neutral.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub eyes: bool,
}

/// Apply one message. Unknown addresses are ignored.
pub fn apply(t: &mut Tracking, m: &Message) -> Touched {
    let Some(v) = m.float() else {
        return Touched::default();
    };
    if !v.is_finite() {
        return Touched::default();
    }
    let a = m.addr.trim_start_matches('/');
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
    Touched { eyes: true }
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
        assert!(!apply(&mut t, &msg("/jawOpen", 0.5)).eyes);
        assert!(!apply(&mut t, &Message::new("/LeftEyeX", vec![])).eyes);
        neutral_eyes(&mut t);
        assert_eq!(t, Tracking::default());
    }
}
