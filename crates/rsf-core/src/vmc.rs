//! Webcam (and anything else) through the VMC protocol: OSC from VSeeFace,
//! VTube-style trackers and other VMC "performers" that send ARKit
//! "perfect sync" blendshapes. For testing face tracking on desktop
//! VRChat from a webcam.
//!
//! Wire format: the VMC protocol specification, v2.x
//! (<https://protocol.vmc.info/english>, MIT). RSFaceTracking is the
//! receiving side (the spec's "marionette"):
//!
//! | OSC address | arguments | use |
//! |---|---|---|
//! | `/VMC/Ext/Blend/Val` | string name, float value | one blendshape (name is case sensitive in the spec; matched case-insensitively here) |
//! | `/VMC/Ext/Blend/Apply` | none | all `Val`s of this frame have been sent: commit |
//! | `/VMC/Ext/Bone/Pos` | string bone, float p.xyz, float q.xyzw | `LeftEye` / `RightEye` local rotations (Unity `HumanBodyBones` names; Unity axes: +x right, +y up, +z forward, left-handed) |
//! | `/VMC/Ext/T`, `/VMC/Ext/OK`, root / other bones | | ignored |
//!
//! Port: **39539** is the spec's default for a receiving application
//! (performers send to it); 39540 is the spec's default for an
//! "assistant". The receiver port is configurable.
//!
//! Blendshape names: the 52 ARKit names in any case ("perfect sync" VRM
//! models name their clips like that); other names (VRM's `A`, `Blink`,
//! `Joy`, ...) are ignored. Left and right are ARKit's own, unswapped.
//!
//! Eyes: from the eye bones if the sender sends them, else from the
//! `eyeLook*` blendshapes. Bone gaze is the eye's forward vector as
//! angles, `x = yaw / 30°` (+ right), `y = pitch / 30°` (+ up), clamped to
//! -1..1 (the same 30° full deflection as VRCFaceTracking's iFacialMocap
//! module). Openness and the shapes go through [`crate::arkit`].

use crate::arkit::{self, Arkit};
use crate::tracking::{Touched, Tracking};
use rsf_osc::{Arg, Message};

/// The spec's default receiver (marionette) port.
pub const PORT: u16 = 39539;

/// Full deflection of an eye bone, degrees.
pub const GAZE_FULL_DEG: f32 = 30.0;

/// Receiver state: the frame being collected and whether eye bones come.
#[derive(Clone, Debug, Default)]
pub struct Vmc {
    frame: Arkit,
    /// Eye bone gaze, `[left, right]`, once a bone message came.
    bone_gaze: [Option<[f32; 2]>; 2],
}

fn float(m: &Message, i: usize) -> Option<f32> {
    match m.args.get(i)? {
        Arg::Float(f) if f.is_finite() => Some(*f),
        Arg::Int(n) => Some(*n as f32),
        _ => None,
    }
}

fn string(m: &Message, i: usize) -> Option<&str> {
    match m.args.get(i)? {
        Arg::Str(s) => Some(s),
        _ => None,
    }
}

/// Gaze `[x, y]` (-1..1, +x right, +y up) of an eye bone's local
/// rotation `q` (x, y, z, w; Unity axes), or None for a non-unit /
/// non-finite quaternion.
pub fn bone_gaze(q: [f32; 4]) -> Option<[f32; 2]> {
    let [x, y, z, w] = q;
    let n = x * x + y * y + z * z + w * w;
    if !n.is_finite() || (n - 1.0).abs() > 0.05 {
        return None;
    }
    // The rotated forward vector (0, 0, 1).
    let fx = 2.0 * (x * z + w * y);
    let fy = 2.0 * (y * z - w * x);
    let fz = 1.0 - 2.0 * (x * x + y * y);
    let yaw = fx.atan2(fz).to_degrees();
    let pitch = fy.clamp(-1.0, 1.0).asin().to_degrees();
    Some([
        (yaw / GAZE_FULL_DEG).clamp(-1.0, 1.0),
        (pitch / GAZE_FULL_DEG).clamp(-1.0, 1.0),
    ])
}

impl Vmc {
    /// Handles one OSC message. Blendshapes are collected and written when
    /// `/VMC/Ext/Blend/Apply` arrives; eye bones are written right away.
    pub fn apply(&mut self, t: &mut Tracking, m: &Message) -> Touched {
        match m.addr.as_str() {
            "/VMC/Ext/Blend/Val" => {
                if let (Some(name), Some(v)) = (string(m, 0), float(m, 1)) {
                    self.frame.set_named(name, v);
                }
                Touched::default()
            }
            "/VMC/Ext/Blend/Apply" => self.commit(t),
            "/VMC/Ext/Bone/Pos" => {
                let side = match string(m, 0) {
                    Some("LeftEye") => 0,
                    Some("RightEye") => 1,
                    _ => return Touched::default(),
                };
                let mut q = [0.0; 4];
                for (k, o) in q.iter_mut().enumerate() {
                    match float(m, 4 + k) {
                        Some(f) => *o = f,
                        None => return Touched::default(),
                    }
                }
                let Some(g) = bone_gaze(q) else {
                    return Touched::default();
                };
                self.bone_gaze[side] = Some(g);
                if let [Some(l), Some(r)] = self.bone_gaze {
                    t.left.gaze = l;
                    t.right.gaze = r;
                    return Touched {
                        eyes: true,
                        face: false,
                    };
                }
                Touched::default()
            }
            _ => Touched::default(),
        }
    }

    fn commit(&mut self, t: &mut Tracking) -> Touched {
        let mut touched = arkit::apply(t, &self.frame);
        if self.bone_gaze.iter().all(Option::is_none) && self.frame.has_eyes() {
            self.frame.apply_look_gaze(t);
        }
        touched.eyes |= self.bone_gaze.iter().all(Option::is_some);
        touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::shape;

    fn val(n: &str, v: f32) -> Message {
        Message::new(
            "/VMC/Ext/Blend/Val",
            vec![Arg::Str(n.into()), Arg::Float(v)],
        )
    }

    fn apply_msg() -> Message {
        Message::new("/VMC/Ext/Blend/Apply", vec![])
    }

    fn bone(name: &str, q: [f32; 4]) -> Message {
        let mut a = vec![Arg::Str(name.into())];
        a.extend([0.0, 0.0, 0.0].map(Arg::Float));
        a.extend(q.map(Arg::Float));
        Message::new("/VMC/Ext/Bone/Pos", a)
    }

    fn quat(axis: char, deg: f32) -> [f32; 4] {
        let (s, c) = (deg.to_radians() / 2.0).sin_cos();
        match axis {
            'x' => [s, 0.0, 0.0, c],
            'y' => [0.0, s, 0.0, c],
            _ => [0.0, 0.0, s, c],
        }
    }

    #[test]
    fn blendshapes_are_applied_on_apply() {
        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        for (n, x) in [
            ("jawOpen", 0.7),
            ("MouthSmileLeft", 0.5),
            ("eyeBlinkRight", 0.6),
            ("browInnerUp", 0.2),
            ("Joy", 1.0),
            ("A", 1.0),
        ] {
            assert_eq!(v.apply(&mut t, &val(n, x)), Touched::default());
        }
        assert_eq!(t, Tracking::default(), "nothing before Apply");
        let got = v.apply(&mut t, &apply_msg());
        assert!(got.eyes && got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.7);
        assert_eq!(t.shapes[shape::MOUTH_CORNER_PULL_LEFT], 0.5);
        assert_eq!(t.shapes[shape::MOUTH_CORNER_PULL_RIGHT], 0.0);
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.2);
        assert!((t.right.openness - 0.4).abs() < 1e-6);
        assert_eq!(t.left.openness, 1.0);
    }

    #[test]
    fn gaze_from_the_eye_bones() {
        assert_eq!(bone_gaze([0.0, 0.0, 0.0, 1.0]), Some([0.0, 0.0]));
        let g = bone_gaze(quat('y', 15.0)).unwrap();
        assert!((g[0] - 0.5).abs() < 1e-4 && g[1].abs() < 1e-4, "{g:?}");
        // Positive Unity x rotation looks down.
        let g = bone_gaze(quat('x', 15.0)).unwrap();
        assert!(g[0].abs() < 1e-4 && (g[1] + 0.5).abs() < 1e-4, "{g:?}");
        assert_eq!(bone_gaze(quat('y', -80.0)).unwrap()[0], -1.0);
        assert_eq!(bone_gaze([0.0; 4]), None);
        assert_eq!(bone_gaze([f32::NAN, 0.0, 0.0, 1.0]), None);
        assert_eq!(bone_gaze([2.0, 0.0, 0.0, 1.0]), None);

        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        assert!(!v.apply(&mut t, &bone("LeftEye", quat('y', 15.0))).any());
        let got = v.apply(&mut t, &bone("RightEye", quat('y', -15.0)));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert!((t.left.gaze[0] - 0.5).abs() < 1e-4);
        assert!((t.right.gaze[0] + 0.5).abs() < 1e-4);
        // Other bones and bad quaternions do nothing.
        assert!(!v.apply(&mut t, &bone("Head", quat('y', 40.0))).any());
        assert!(!v.apply(&mut t, &bone("LeftEye", [0.0; 4])).any());
        let short = Message::new(
            "/VMC/Ext/Bone/Pos",
            vec![Arg::Str("LeftEye".into()), Arg::Float(0.0)],
        );
        assert!(!v.apply(&mut t, &short).any());
    }

    #[test]
    fn look_blendshapes_drive_gaze_only_without_bones() {
        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        v.apply(&mut t, &val("eyeLookOutRight", 0.4));
        v.apply(&mut t, &val("eyeLookUpRight", 0.1));
        v.apply(&mut t, &apply_msg());
        assert_eq!(t.right.gaze, [0.4, 0.1]);

        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        v.apply(&mut t, &bone("LeftEye", quat('y', 15.0)));
        v.apply(&mut t, &bone("RightEye", quat('y', 15.0)));
        v.apply(&mut t, &val("eyeLookOutRight", 0.4));
        v.apply(&mut t, &apply_msg());
        assert!((t.right.gaze[0] - 0.5).abs() < 1e-4, "bones win");
    }

    #[test]
    fn junk_is_ignored() {
        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        for m in [
            Message::new("/VMC/Ext/Blend/Val", vec![]),
            Message::new(
                "/VMC/Ext/Blend/Val",
                vec![Arg::Float(1.0), Arg::Str("x".into())],
            ),
            val("jawOpen", f32::NAN),
            Message::new("/VMC/Ext/T", vec![Arg::Float(1.0)]),
            Message::new("/VMC/Ext/OK", vec![Arg::Int(1)]),
            Message::new("/other", vec![]),
        ] {
            assert!(!v.apply(&mut t, &m).any());
        }
        assert!(!v.apply(&mut t, &apply_msg()).any(), "nothing collected");
        assert_eq!(t, Tracking::default());
    }

    #[test]
    fn arrives_in_an_osc_bundle() {
        let msgs = [val("jawOpen", 0.5), val("eyeBlinkLeft", 0.0), apply_msg()];
        let bytes = rsf_osc::encode_bundle(&msgs);
        let (mut v, mut t) = (Vmc::default(), Tracking::default());
        let mut touched = Touched::default();
        for m in rsf_osc::decode(&bytes) {
            touched |= v.apply(&mut t, &m);
        }
        assert!(touched.eyes && touched.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.5);
    }
}
