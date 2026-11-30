//! iPhone (and Android) iFacialMocap: its UDP text stream into the
//! tracking state. For testing face tracking on desktop VRChat without a
//! headset.
//!
//! Wire format from iFacialMocap's developer page
//! (<https://www.ifacialmocap.com/for-developer/>) and the Apache-2.0
//! UnityIFM receiver (<https://github.com/Menithal/UnityIFM>, © 2021
//! Matti 'Menithal' Lahtinen; the handshake and the packet shape). No code
//! is copied; the eye and openness behaviour follows VRCFaceTracking's
//! iFacialMocap module (VRCFaceTracking/VRC_iFacialMocap, no licence: its
//! behaviour only), the shapes go through [`crate::arkit`].
//!
//! ## Connecting
//!
//! Either way the data arrives on UDP **49983** of this PC:
//! - the phone is told this PC's address (iFacialMocap settings →
//!   Destination IP address) and sends on its own; or
//! - this PC sends the handshake [`HANDSHAKE`] (optionally with
//!   [`HANDSHAKE_V2_SUFFIX`]) to the phone's UDP 49983 and the app starts
//!   sending to the sender's address. RSFaceTracking answers the first
//!   packet it gets with that handshake, like the Unity receiver and
//!   VRCFaceTracking's module do (the app then sends the v2 text).
//!
//! ## Packet (one UDP datagram per frame, ASCII, about 60 per second)
//!
//! ```text
//! mouthSmile_R-0|jawOpen-12|eyeBlink_L-7|...|=head#rx,ry,rz,px,py,pz|rightEye#x,y,z|leftEye#x,y,z
//! ```
//!
//! - `|` separates items. Blendshape items are `name-value` (default) or
//!   `name&value` (v2, so negative values stay unambiguous); names are
//!   ARKit's `rawValue` spelling (`eyeBlink_L`, `jawOpen`, `mouthSmile_R`);
//!   values are 0..100 (can go negative or over 100: clamped here).
//! - `=head#` (note the `=`), `rightEye#` and `leftEye#` carry
//!   comma-separated degrees (head: 3 rotations then 3 position values;
//!   eyes: 3 rotations).
//! - The page's own sample has stray fragments, so unknown items are
//!   skipped; a packet with no blendshape at all is rejected.
//!
//! ## Mapping (as the VRCFaceTracking module does)
//!
//! - The app shows a mirror image, so its `_L` is the user's right: the
//!   blendshape sides are swapped ([`crate::arkit::Arkit::mirrored`]) for
//!   shapes and openness. The eye rotations are not.
//! - Gaze: `x = clamp(eye.y / 30°)`, `y = -clamp(eye.x / 30°)` per eye;
//!   without eye rotations, from the `eyeLook*` shapes.

use crate::arkit::{self, Arkit};
use crate::tracking::{Touched, Tracking};

/// UDP port of the app and of this receiver.
pub const PORT: u16 = 49983;

/// What the PC sends to the phone's UDP 49983 to start the stream.
pub const HANDSHAKE: &str = "iFacialMocap_sahuasouryya9218sauhuiayeta91555dy3719";

/// Appended (`HANDSHAKE` + this) to ask for the v2 (`&`) text.
pub const HANDSHAKE_V2_SUFFIX: &str = "|sendDataVersion=v2";

/// The handshake RSFaceTracking sends back, v2 text requested.
pub fn handshake() -> String {
    format!("{HANDSHAKE}{HANDSHAKE_V2_SUFFIX}")
}

/// Full deflection of the eye rotations, degrees (VRCFaceTracking's
/// iFacialMocap module).
pub const GAZE_FULL_DEG: f32 = 30.0;

/// One parsed packet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Packet {
    /// Blendshape coefficients, 0..1 (the wire's 0..100 scaled).
    pub blend: Arkit,
    /// Head rotation (degrees) and position, when sent.
    pub head: Option<[f32; 6]>,
    /// `[rx, ry, rz]` degrees, when sent.
    pub right_eye: Option<[f32; 3]>,
    pub left_eye: Option<[f32; 3]>,
}

fn floats<const N: usize>(s: &str) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    let mut parts = s.split(',');
    for o in &mut out {
        let v: f32 = parts.next()?.trim().parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        *o = v;
    }
    parts.next().is_none().then_some(out)
}

/// Parses one datagram. None for anything that isn't an iFacialMocap
/// frame (no blendshape, not text).
pub fn parse(data: &[u8]) -> Option<Packet> {
    if data.is_empty() || data.len() > 16 * 1024 {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?;
    let mut p = Packet::default();
    let mut blends = 0;
    for item in text.split('|') {
        let item = item.trim();
        if let Some((name, rest)) = item.split_once('#') {
            match name.trim_start_matches('=') {
                "head" => p.head = floats(rest),
                "rightEye" => p.right_eye = floats(rest),
                "leftEye" => p.left_eye = floats(rest),
                _ => {}
            }
            continue;
        }
        // v2 uses '&'; v1's '-' may also be a minus sign (`name--5`).
        let Some((name, value)) = item.split_once('&').or_else(|| item.split_once('-')) else {
            continue;
        };
        let Ok(v) = value.trim().parse::<f32>() else {
            continue;
        };
        if v.is_finite() && p.blend.set_named(name, v / 100.0) {
            blends += 1;
        }
    }
    (blends > 0).then_some(p)
}

/// Applies a frame.
pub fn apply_packet(t: &mut Tracking, p: &Packet) -> Touched {
    let frame = p.blend.mirrored();
    let mut touched = arkit::apply(t, &frame);
    match (p.left_eye, p.right_eye) {
        (Some(l), Some(r)) => {
            for (eye, rot) in [(&mut t.left, l), (&mut t.right, r)] {
                eye.gaze = [
                    (rot[1] / GAZE_FULL_DEG).clamp(-1.0, 1.0),
                    -(rot[0] / GAZE_FULL_DEG).clamp(-1.0, 1.0),
                ];
            }
            touched.eyes = true;
        }
        _ if frame.has_eyes() => frame.apply_look_gaze(t),
        _ => {}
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
    use crate::arkit::idx;
    use crate::tracking::shape;

    const SAMPLE: &str = "mouthSmile_R-50|jawOpen-12|eyeBlink_L-70|eyeBlink_R-0|browInnerUp-40|cheekPuff-100|=head#-21.488958,-6.038993,-6.6019735,-0.030653415,-0.10287084,-0.6584072|rightEye#6.0,15.0,0.25|leftEye#-3.0,-60.0,-0.17";

    #[test]
    fn the_handshake_is_the_documented_string() {
        assert_eq!(
            HANDSHAKE,
            "iFacialMocap_sahuasouryya9218sauhuiayeta91555dy3719"
        );
        assert_eq!(
            handshake(),
            "iFacialMocap_sahuasouryya9218sauhuiayeta91555dy3719|sendDataVersion=v2"
        );
    }

    #[test]
    fn parses_blendshapes_head_and_eyes() {
        let p = parse(SAMPLE.as_bytes()).unwrap();
        assert!((p.blend.v[idx::MOUTH_SMILE_RIGHT] - 0.5).abs() < 1e-6);
        assert!((p.blend.v[idx::JAW_OPEN] - 0.12).abs() < 1e-6);
        assert!((p.blend.v[idx::EYE_BLINK_LEFT] - 0.7).abs() < 1e-6);
        assert_eq!(p.blend.v[idx::CHEEK_PUFF], 1.0);
        let h = p.head.unwrap();
        assert!((h[0] + 21.488958).abs() < 1e-4 && (h[5] + 0.6584072).abs() < 1e-6);
        assert_eq!(p.right_eye, Some([6.0, 15.0, 0.25]));
        assert_eq!(p.left_eye, Some([-3.0, -60.0, -0.17]));
    }

    #[test]
    fn v2_ampersand_and_negative_values() {
        let p = parse(b"jawOpen&25|mouthLeft&-40|eyeBlink_L&7").unwrap();
        assert!((p.blend.v[idx::JAW_OPEN] - 0.25).abs() < 1e-6);
        assert_eq!(p.blend.v[idx::MOUTH_LEFT], 0.0, "negative: clamped");
        // v1's '-' with a negative value.
        let p = parse(b"jawOpen--30|mouthRight-80").unwrap();
        assert_eq!(p.blend.v[idx::JAW_OPEN], 0.0);
        assert!((p.blend.v[idx::MOUTH_RIGHT] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn applies_the_way_the_vrcft_module_does() {
        let mut t = Tracking::default();
        let got = apply(&mut t, SAMPLE.as_bytes());
        assert!(got.eyes && got.face);
        // The app mirrors: its eyeBlink_L closes the user's right eye.
        assert!(
            (t.right.openness - 0.3).abs() < 1e-6,
            "{}",
            t.right.openness
        );
        assert_eq!(t.left.openness, 1.0);
        // mouthSmile_R is the user's left.
        assert!((t.shapes[shape::MOUTH_CORNER_PULL_LEFT] - 0.5).abs() < 1e-6);
        assert_eq!(t.shapes[shape::MOUTH_CORNER_PULL_RIGHT], 0.0);
        assert!((t.shapes[shape::JAW_OPEN] - 0.12).abs() < 1e-6);
        assert_eq!(t.shapes[shape::CHEEK_PUFF_LEFT], 1.0);
        assert_eq!(t.shapes[shape::BROW_INNER_UP_RIGHT], 0.4);
        // Gaze: x = ry / 30°, y = -rx / 30° (not mirrored).
        assert!((t.right.gaze[0] - 0.5).abs() < 1e-6);
        assert!((t.right.gaze[1] + 0.2).abs() < 1e-6);
        assert_eq!(t.left.gaze[0], -1.0, "-60° clamps");
        assert!((t.left.gaze[1] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn without_eye_rotations_gaze_comes_from_the_look_shapes() {
        let mut t = Tracking::default();
        // Mirrored app: its eyeLookOut_L is the user's right eye looking out.
        let got = apply(&mut t, b"eyeLookOut_L-50|eyeLookUp_L-20|eyeBlink_L-0");
        assert!(got.eyes);
        assert_eq!(t.right.gaze, [0.5, 0.2]);
        assert_eq!(t.left.gaze, [0.0, 0.0]);
    }

    #[test]
    fn stray_items_are_skipped_and_garbage_is_rejected() {
        let p = parse(b"1|jawOpen-10|?|bogus-5|eyeBlink_L-abc|=head#1,2|rightEye#nan,1,2").unwrap();
        assert!((p.blend.v[idx::JAW_OPEN] - 0.1).abs() < 1e-6);
        assert_eq!(p.head, None, "wrong count");
        assert_eq!(p.right_eye, None, "not finite");
        for bad in [
            &b""[..],
            b"hello",
            b"bogus-5|other-6",
            b"jawOpen-nan",
            b"\xff\xfe\x00",
            HANDSHAKE.as_bytes(),
            b"=head#1,2,3,4,5,6",
        ] {
            assert_eq!(parse(bad), None, "{:?}", String::from_utf8_lossy(bad));
            assert!(!apply(&mut Tracking::default(), bad).any());
        }
        assert_eq!(parse(&vec![b'a'; 20_000]), None);
        let mut t = Tracking::default();
        apply(&mut t, b"hello");
        assert_eq!(t, Tracking::default());
    }

    #[test]
    fn touched_reflects_what_arrived() {
        let mut t = Tracking::default();
        assert_eq!(
            apply(&mut t, b"jawOpen-30"),
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(
            apply(&mut t, b"eyeBlink_L-30"),
            Touched {
                eyes: true,
                face: false
            }
        );
    }
}
