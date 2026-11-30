//! ARKit's 52 face blendshapes, shared by the phone and webcam sources
//! (iFacialMocap, Live Link Face, MeowFace, VMC "perfect sync").
//!
//! The phone and webcam apps all produce ARKit-style coefficients; this is
//! the one place that turns them into Unified Expressions and eye
//! openness, so every source gives the same avatar values.
//!
//! The mapping follows VRCFaceTracking's ARKit compatibility table
//! (docs: `tutorial-avatars-extras/compatibility/arkit.mdx`, Apache-2.0,
//! see docs/VRCFaceTracking-LICENSE.txt) and the behaviour of its iPhone
//! and Android modules (VRCFaceTracking/LiveLinkTrackingModule,
//! VRCFaceTracking/VRC_iFacialMocap, regzo2/VRCFaceTracking-MeowFace;
//! the MeowFace module is Apache-2.0 and its mouth / eye maths is ported
//! in `meowface.rs`; for the other two only the behaviour is followed, no
//! code is used):
//! - single ARKit shapes that Unified Expressions splits are copied to
//!   every part (`browDown*` to BrowLowerer + BrowPinch, `browInnerUp` and
//!   `cheekPuff` to both sides, `mouthSmile*` to CornerPull + CornerSlant,
//!   `mouthFunnel` / `mouthPucker` to all four lip quarters, ...). This is
//!   the same table as [`crate::babble::FACE`] (a test keeps them equal);
//! - `mouthRollUpper` is the blended shape
//!   `min(1 - mouthUpperUp^(1/6), mouthRollUpper)` per side (the table
//!   marks LipSuckUpper as blended; the iPhone modules use this formula);
//! - eye openness is `1 - clamp(eyeBlink + eyeBlink * eyeSquint, 0, 1)`
//!   (the Quest Pro style calculation both iPhone modules use).
//!
//! Left and right are ARKit's names (`eyeBlinkLeft` drives the left eye)
//! unless a source says its app mirrors them ([`Arkit::mirrored`]).

use crate::tracking::{shape, Tracking};

pub use crate::tracking::Touched;

/// Number of ARKit blendshapes.
pub const COUNT: usize = 52;

/// Indices into [`Arkit::v`]: the order Live Link Face sends its first 52
/// floats in.
pub mod idx {
    pub const EYE_BLINK_LEFT: usize = 0;
    pub const EYE_LOOK_DOWN_LEFT: usize = 1;
    pub const EYE_LOOK_IN_LEFT: usize = 2;
    pub const EYE_LOOK_OUT_LEFT: usize = 3;
    pub const EYE_LOOK_UP_LEFT: usize = 4;
    pub const EYE_SQUINT_LEFT: usize = 5;
    pub const EYE_WIDE_LEFT: usize = 6;
    pub const EYE_BLINK_RIGHT: usize = 7;
    pub const EYE_LOOK_DOWN_RIGHT: usize = 8;
    pub const EYE_LOOK_IN_RIGHT: usize = 9;
    pub const EYE_LOOK_OUT_RIGHT: usize = 10;
    pub const EYE_LOOK_UP_RIGHT: usize = 11;
    pub const EYE_SQUINT_RIGHT: usize = 12;
    pub const EYE_WIDE_RIGHT: usize = 13;
    pub const JAW_FORWARD: usize = 14;
    pub const JAW_LEFT: usize = 15;
    pub const JAW_RIGHT: usize = 16;
    pub const JAW_OPEN: usize = 17;
    pub const MOUTH_CLOSE: usize = 18;
    pub const MOUTH_FUNNEL: usize = 19;
    pub const MOUTH_PUCKER: usize = 20;
    pub const MOUTH_LEFT: usize = 21;
    pub const MOUTH_RIGHT: usize = 22;
    pub const MOUTH_SMILE_LEFT: usize = 23;
    pub const MOUTH_SMILE_RIGHT: usize = 24;
    pub const MOUTH_FROWN_LEFT: usize = 25;
    pub const MOUTH_FROWN_RIGHT: usize = 26;
    pub const MOUTH_DIMPLE_LEFT: usize = 27;
    pub const MOUTH_DIMPLE_RIGHT: usize = 28;
    pub const MOUTH_STRETCH_LEFT: usize = 29;
    pub const MOUTH_STRETCH_RIGHT: usize = 30;
    pub const MOUTH_ROLL_LOWER: usize = 31;
    pub const MOUTH_ROLL_UPPER: usize = 32;
    pub const MOUTH_SHRUG_LOWER: usize = 33;
    pub const MOUTH_SHRUG_UPPER: usize = 34;
    pub const MOUTH_PRESS_LEFT: usize = 35;
    pub const MOUTH_PRESS_RIGHT: usize = 36;
    pub const MOUTH_LOWER_DOWN_LEFT: usize = 37;
    pub const MOUTH_LOWER_DOWN_RIGHT: usize = 38;
    pub const MOUTH_UPPER_UP_LEFT: usize = 39;
    pub const MOUTH_UPPER_UP_RIGHT: usize = 40;
    pub const BROW_DOWN_LEFT: usize = 41;
    pub const BROW_DOWN_RIGHT: usize = 42;
    pub const BROW_INNER_UP: usize = 43;
    pub const BROW_OUTER_UP_LEFT: usize = 44;
    pub const BROW_OUTER_UP_RIGHT: usize = 45;
    pub const CHEEK_PUFF: usize = 46;
    pub const CHEEK_SQUINT_LEFT: usize = 47;
    pub const CHEEK_SQUINT_RIGHT: usize = 48;
    pub const NOSE_SNEER_LEFT: usize = 49;
    pub const NOSE_SNEER_RIGHT: usize = 50;
    pub const TONGUE_OUT: usize = 51;
}

/// Identifier spelling of each blendshape, in [`idx`] order.
pub const NAMES: [&str; COUNT] = [
    "eyeBlinkLeft",
    "eyeLookDownLeft",
    "eyeLookInLeft",
    "eyeLookOutLeft",
    "eyeLookUpLeft",
    "eyeSquintLeft",
    "eyeWideLeft",
    "eyeBlinkRight",
    "eyeLookDownRight",
    "eyeLookInRight",
    "eyeLookOutRight",
    "eyeLookUpRight",
    "eyeSquintRight",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawRight",
    "jawOpen",
    "mouthClose",
    "mouthFunnel",
    "mouthPucker",
    "mouthLeft",
    "mouthRight",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
];

/// `0..EYE_COUNT` are the eye shapes (blink, look, squint, wide).
const EYE_COUNT: usize = 14;

/// Index of an ARKit blendshape name. Case-insensitive; accepts the
/// identifier (`eyeBlinkLeft`) and iFacialMocap's `_L` / `_R` spelling
/// (`eyeBlink_L`, ARKit's `rawValue`).
pub fn index_of(name: &str) -> Option<usize> {
    let name = name.trim();
    let (base, side) = match name
        .len()
        .checked_sub(2)
        .and_then(|n| name.split_at_checked(n))
    {
        Some((b, s)) if s.eq_ignore_ascii_case("_l") => (b, "Left"),
        Some((b, s)) if s.eq_ignore_ascii_case("_r") => (b, "Right"),
        _ => (name, ""),
    };
    NAMES.iter().position(|n| {
        n.len() == base.len() + side.len()
            && n.get(..base.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(base))
            && n[base.len()..].eq_ignore_ascii_case(side)
    })
}

/// One frame of ARKit coefficients (0..1) and which ones the source
/// actually sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Arkit {
    pub v: [f32; COUNT],
    seen: u64,
}

impl Default for Arkit {
    fn default() -> Arkit {
        Arkit {
            v: [0.0; COUNT],
            seen: 0,
        }
    }
}

impl Arkit {
    /// Sets one coefficient (clamped to 0..1). Non-finite values are
    /// ignored.
    pub fn set(&mut self, i: usize, v: f32) {
        if i < COUNT && v.is_finite() {
            self.v[i] = v.clamp(0.0, 1.0);
            self.seen |= 1 << i;
        }
    }

    /// Sets by name (see [`index_of`]); false for an unknown name.
    pub fn set_named(&mut self, name: &str, v: f32) -> bool {
        match index_of(name) {
            Some(i) => {
                self.set(i, v);
                true
            }
            None => false,
        }
    }

    /// Whether anything was set.
    pub fn any(&self) -> bool {
        self.seen != 0
    }

    /// Whether any eye shape (blink, look, squint, wide) was set.
    pub fn has_eyes(&self) -> bool {
        self.seen & ((1 << EYE_COUNT) - 1) != 0
    }

    /// Whether any non-eye shape was set.
    pub fn has_face(&self) -> bool {
        self.seen >> EYE_COUNT != 0
    }

    /// Left and right swapped, for apps whose names are mirrored (the app
    /// shows a mirror image, so its `_L` is the user's right).
    pub fn mirrored(&self) -> Arkit {
        let mut out = self.clone();
        for (i, name) in NAMES.iter().enumerate() {
            let other = if let Some(b) = name.strip_suffix("Left") {
                index_of(&format!("{b}Right"))
            } else if let Some(b) = name.strip_suffix("Right") {
                index_of(&format!("{b}Left"))
            } else {
                None
            };
            if let Some(o) = other {
                out.v[i] = self.v[o];
                if self.seen >> o & 1 == 1 {
                    out.seen |= 1 << i;
                } else {
                    out.seen &= !(1 << i);
                }
            }
        }
        out
    }

    /// Gaze from the eye-look coefficients, for sources without eye
    /// rotations: +x right, +y up, `[left eye, right eye]`. Looking right,
    /// the left eye turns in toward the nose and the right eye out.
    pub fn look_gaze(&self) -> [[f32; 2]; 2] {
        use idx::*;
        let v = &self.v;
        [
            [
                v[EYE_LOOK_IN_LEFT] - v[EYE_LOOK_OUT_LEFT],
                v[EYE_LOOK_UP_LEFT] - v[EYE_LOOK_DOWN_LEFT],
            ],
            [
                v[EYE_LOOK_OUT_RIGHT] - v[EYE_LOOK_IN_RIGHT],
                v[EYE_LOOK_UP_RIGHT] - v[EYE_LOOK_DOWN_RIGHT],
            ],
        ]
    }

    /// Sets the tracking state's gaze from [`Arkit::look_gaze`].
    pub fn apply_look_gaze(&self, t: &mut Tracking) {
        let [l, r] = self.look_gaze();
        t.left.gaze = l;
        t.right.gaze = r;
    }
}

/// ARKit shape → the Unified Expressions it drives (all but
/// `mouthRollUpper`, which is blended, and `eyeBlink` / `eyeLook`, which
/// give openness and gaze).
pub const FACE: &[(usize, &[usize])] = {
    use idx as a;
    use shape::*;
    &[
        (a::EYE_SQUINT_LEFT, &[EYE_SQUINT_LEFT]),
        (a::EYE_SQUINT_RIGHT, &[EYE_SQUINT_RIGHT]),
        (a::EYE_WIDE_LEFT, &[EYE_WIDE_LEFT]),
        (a::EYE_WIDE_RIGHT, &[EYE_WIDE_RIGHT]),
        (a::JAW_FORWARD, &[JAW_FORWARD]),
        (a::JAW_LEFT, &[JAW_LEFT]),
        (a::JAW_RIGHT, &[JAW_RIGHT]),
        (a::JAW_OPEN, &[JAW_OPEN]),
        (a::MOUTH_CLOSE, &[MOUTH_CLOSED]),
        (
            a::MOUTH_FUNNEL,
            &[
                LIP_FUNNEL_UPPER_LEFT,
                LIP_FUNNEL_UPPER_RIGHT,
                LIP_FUNNEL_LOWER_LEFT,
                LIP_FUNNEL_LOWER_RIGHT,
            ],
        ),
        (
            a::MOUTH_PUCKER,
            &[
                LIP_PUCKER_UPPER_LEFT,
                LIP_PUCKER_UPPER_RIGHT,
                LIP_PUCKER_LOWER_LEFT,
                LIP_PUCKER_LOWER_RIGHT,
            ],
        ),
        (a::MOUTH_LEFT, &[MOUTH_UPPER_LEFT, MOUTH_LOWER_LEFT]),
        (a::MOUTH_RIGHT, &[MOUTH_UPPER_RIGHT, MOUTH_LOWER_RIGHT]),
        (
            a::MOUTH_SMILE_LEFT,
            &[MOUTH_CORNER_PULL_LEFT, MOUTH_CORNER_SLANT_LEFT],
        ),
        (
            a::MOUTH_SMILE_RIGHT,
            &[MOUTH_CORNER_PULL_RIGHT, MOUTH_CORNER_SLANT_RIGHT],
        ),
        (a::MOUTH_FROWN_LEFT, &[MOUTH_FROWN_LEFT]),
        (a::MOUTH_FROWN_RIGHT, &[MOUTH_FROWN_RIGHT]),
        (a::MOUTH_DIMPLE_LEFT, &[MOUTH_DIMPLE_LEFT]),
        (a::MOUTH_DIMPLE_RIGHT, &[MOUTH_DIMPLE_RIGHT]),
        (a::MOUTH_STRETCH_LEFT, &[MOUTH_STRETCH_LEFT]),
        (a::MOUTH_STRETCH_RIGHT, &[MOUTH_STRETCH_RIGHT]),
        (
            a::MOUTH_ROLL_LOWER,
            &[LIP_SUCK_LOWER_LEFT, LIP_SUCK_LOWER_RIGHT],
        ),
        (a::MOUTH_SHRUG_LOWER, &[MOUTH_RAISER_LOWER]),
        (a::MOUTH_SHRUG_UPPER, &[MOUTH_RAISER_UPPER]),
        (a::MOUTH_PRESS_LEFT, &[MOUTH_PRESS_LEFT]),
        (a::MOUTH_PRESS_RIGHT, &[MOUTH_PRESS_RIGHT]),
        (a::MOUTH_LOWER_DOWN_LEFT, &[MOUTH_LOWER_DOWN_LEFT]),
        (a::MOUTH_LOWER_DOWN_RIGHT, &[MOUTH_LOWER_DOWN_RIGHT]),
        (a::MOUTH_UPPER_UP_LEFT, &[MOUTH_UPPER_UP_LEFT]),
        (a::MOUTH_UPPER_UP_RIGHT, &[MOUTH_UPPER_UP_RIGHT]),
        (a::BROW_DOWN_LEFT, &[BROW_LOWERER_LEFT, BROW_PINCH_LEFT]),
        (a::BROW_DOWN_RIGHT, &[BROW_LOWERER_RIGHT, BROW_PINCH_RIGHT]),
        (a::BROW_INNER_UP, &[BROW_INNER_UP_LEFT, BROW_INNER_UP_RIGHT]),
        (a::BROW_OUTER_UP_LEFT, &[BROW_OUTER_UP_LEFT]),
        (a::BROW_OUTER_UP_RIGHT, &[BROW_OUTER_UP_RIGHT]),
        (a::CHEEK_PUFF, &[CHEEK_PUFF_LEFT, CHEEK_PUFF_RIGHT]),
        (a::CHEEK_SQUINT_LEFT, &[CHEEK_SQUINT_LEFT]),
        (a::CHEEK_SQUINT_RIGHT, &[CHEEK_SQUINT_RIGHT]),
        (a::NOSE_SNEER_LEFT, &[NOSE_SNEER_LEFT]),
        (a::NOSE_SNEER_RIGHT, &[NOSE_SNEER_RIGHT]),
        (a::TONGUE_OUT, &[TONGUE_OUT]),
    ]
};

/// Eye openness from blink and squint (0..1, 1 = open).
pub fn openness(blink: f32, squint: f32) -> f32 {
    1.0 - (blink + blink * squint).clamp(0.0, 1.0)
}

/// Writes one frame into the tracking state: every expression shape the
/// frame carries, and eye openness. Gaze isn't touched (the sources have
/// different eye data: see [`Arkit::apply_look_gaze`]). Returns what was
/// written.
pub fn apply(t: &mut Tracking, a: &Arkit) -> Touched {
    use idx::*;
    let touched = Touched {
        eyes: a.has_eyes(),
        face: a.has_face(),
    };
    for (i, targets) in FACE {
        if a.seen >> i & 1 == 1 {
            for s in *targets {
                t.shapes[*s] = a.v[*i];
            }
        }
    }
    if a.seen >> MOUTH_ROLL_UPPER & 1 == 1 {
        for (up, target) in [
            (MOUTH_UPPER_UP_LEFT, shape::LIP_SUCK_UPPER_LEFT),
            (MOUTH_UPPER_UP_RIGHT, shape::LIP_SUCK_UPPER_RIGHT),
        ] {
            t.shapes[target] = (1.0 - a.v[up].powf(1.0 / 6.0)).min(a.v[MOUTH_ROLL_UPPER]);
        }
    }
    if a.seen >> EYE_BLINK_LEFT & 1 == 1 {
        t.left.openness = openness(a.v[EYE_BLINK_LEFT], a.v[EYE_SQUINT_LEFT]);
    }
    if a.seen >> EYE_BLINK_RIGHT & 1 == 1 {
        t.right.openness = openness(a.v[EYE_BLINK_RIGHT], a.v[EYE_SQUINT_RIGHT]);
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_indices_agree() {
        assert_eq!(NAMES.len(), 52);
        let mut seen = std::collections::HashSet::new();
        assert!(NAMES.iter().all(|n| seen.insert(*n)));
        for (i, n) in NAMES.iter().enumerate() {
            assert_eq!(index_of(n), Some(i), "{n}");
        }
        // Live Link Face's order (first 52 of its 61 floats).
        assert_eq!(idx::EYE_BLINK_LEFT, 0);
        assert_eq!(idx::EYE_WIDE_RIGHT, 13);
        assert_eq!(idx::JAW_OPEN, 17);
        assert_eq!(idx::MOUTH_UPPER_UP_RIGHT, 40);
        assert_eq!(idx::BROW_INNER_UP, 43);
        assert_eq!(idx::CHEEK_PUFF, 46);
        assert_eq!(idx::TONGUE_OUT, 51);
        assert_eq!(NAMES[idx::MOUTH_SHRUG_UPPER], "mouthShrugUpper");
    }

    #[test]
    fn name_spellings() {
        assert_eq!(index_of("eyeBlink_L"), Some(idx::EYE_BLINK_LEFT));
        assert_eq!(index_of("mouthSmile_R"), Some(idx::MOUTH_SMILE_RIGHT));
        assert_eq!(index_of("EyeBlinkRight"), Some(idx::EYE_BLINK_RIGHT));
        assert_eq!(index_of("jawopen"), Some(idx::JAW_OPEN));
        assert_eq!(index_of("cheekPuff"), Some(idx::CHEEK_PUFF));
        assert_eq!(index_of("jawOpen_L"), None);
        assert_eq!(index_of("Blink"), None);
        assert_eq!(index_of(""), None);
        assert_eq!(index_of("é"), None);
        assert_eq!(index_of("_L"), None);
    }

    #[test]
    fn table_matches_babble_osc() {
        for (name, targets) in crate::babble::FACE {
            let Some(i) = index_of(name) else { continue };
            if i == idx::MOUTH_ROLL_UPPER {
                continue; // the one blended shape
            }
            let (_, mine) = FACE
                .iter()
                .find(|(j, _)| *j == i)
                .unwrap_or_else(|| panic!("{name} is missing here"));
            let mut a = targets.to_vec();
            let mut b = mine.to_vec();
            a.sort();
            b.sort();
            assert_eq!(a, b, "{name}");
        }
        // Everything is covered: 52 shapes = FACE + the blended roll + the
        // blink and look shapes.
        assert_eq!(FACE.len() + 1 + 2 + 8, COUNT);
    }

    #[test]
    fn frame_maps_to_unified_expressions() {
        let mut a = Arkit::default();
        for (n, v) in [
            ("browDown_L", 0.5),
            ("browInnerUp", 0.4),
            ("browOuterUp_R", 0.3),
            ("cheekPuff", 0.2),
            ("cheekSquint_L", 0.1),
            ("mouthSmile_R", 0.8),
            ("jawOpen", 0.9),
            ("eyeWide_L", 0.6),
            ("eyeSquint_R", 0.7),
            ("mouthRollUpper", 0.5),
            ("mouthRollLower", 0.3),
        ] {
            assert!(a.set_named(n, v), "{n}");
        }
        let mut t = Tracking::default();
        let got = apply(&mut t, &a);
        assert!(got.eyes && got.face);
        let s = |i: usize| t.shapes[i];
        assert_eq!(s(shape::BROW_LOWERER_LEFT), 0.5);
        assert_eq!(s(shape::BROW_PINCH_LEFT), 0.5);
        assert_eq!(s(shape::BROW_LOWERER_RIGHT), 0.0);
        assert_eq!(s(shape::BROW_INNER_UP_LEFT), 0.4);
        assert_eq!(s(shape::BROW_INNER_UP_RIGHT), 0.4);
        assert_eq!(s(shape::BROW_OUTER_UP_RIGHT), 0.3);
        assert_eq!(s(shape::CHEEK_PUFF_LEFT), 0.2);
        assert_eq!(s(shape::CHEEK_PUFF_RIGHT), 0.2);
        assert_eq!(s(shape::CHEEK_SQUINT_LEFT), 0.1);
        assert_eq!(s(shape::MOUTH_CORNER_PULL_RIGHT), 0.8);
        assert_eq!(s(shape::MOUTH_CORNER_SLANT_RIGHT), 0.8);
        assert_eq!(s(shape::JAW_OPEN), 0.9);
        assert_eq!(s(shape::EYE_WIDE_LEFT), 0.6);
        assert_eq!(s(shape::EYE_SQUINT_RIGHT), 0.7);
        assert_eq!(s(shape::LIP_SUCK_LOWER_LEFT), 0.3);
        // mouthUpperUp is 0: LipSuckUpper = roll.
        assert_eq!(s(shape::LIP_SUCK_UPPER_LEFT), 0.5);
        // Raising the upper lip fades the suck: min(1 - up^(1/6), roll).
        a.set_named("mouthUpperUp_L", 1.0);
        apply(&mut t, &a);
        assert_eq!(t.shapes[shape::LIP_SUCK_UPPER_LEFT], 0.0);
        assert_eq!(t.shapes[shape::LIP_SUCK_UPPER_RIGHT], 0.5);
    }

    #[test]
    fn openness_matches_the_phone_modules() {
        assert_eq!(openness(0.0, 0.0), 1.0);
        assert_eq!(openness(1.0, 0.0), 0.0);
        assert!((openness(0.5, 0.0) - 0.5).abs() < 1e-6);
        assert!((openness(0.5, 0.5) - 0.25).abs() < 1e-6);
        assert_eq!(openness(1.0, 1.0), 0.0, "clamped");
        let mut a = Arkit::default();
        a.set_named("eyeBlinkLeft", 0.75);
        a.set_named("eyeBlinkRight", 0.0);
        let mut t = Tracking::default();
        assert!(apply(&mut t, &a).eyes);
        assert!((t.left.openness - 0.25).abs() < 1e-6);
        assert_eq!(t.right.openness, 1.0);
    }

    #[test]
    fn only_what_was_sent_is_written() {
        let mut t = Tracking::default();
        t.shapes[shape::JAW_OPEN] = 0.4;
        let mut a = Arkit::default();
        a.set_named("eyeBlinkLeft", 1.0);
        let got = apply(&mut t, &a);
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.4, "face untouched");
        assert!(!apply(&mut t, &Arkit::default()).any());
        // Garbage values.
        a.set_named("jawOpen", f32::NAN);
        a.set_named("noseSneer_L", 7.0);
        assert!(!a.has_face() || a.v[idx::JAW_OPEN] == 0.0);
        assert_eq!(a.v[idx::NOSE_SNEER_LEFT], 1.0);
        assert!(!a.set_named("notAShape", 1.0));
    }

    #[test]
    fn mirroring_swaps_sides_only() {
        let mut a = Arkit::default();
        a.set_named("eyeBlinkLeft", 0.9);
        a.set_named("mouthSmileRight", 0.4);
        a.set_named("jawOpen", 0.2);
        a.set_named("browInnerUp", 0.3);
        let m = a.mirrored();
        assert_eq!(m.v[idx::EYE_BLINK_RIGHT], 0.9);
        assert_eq!(m.v[idx::EYE_BLINK_LEFT], 0.0);
        assert_eq!(m.v[idx::MOUTH_SMILE_LEFT], 0.4);
        assert_eq!(m.v[idx::JAW_OPEN], 0.2);
        assert_eq!(m.v[idx::BROW_INNER_UP], 0.3);
        assert_eq!(m.mirrored(), a);
        let mut t = Tracking::default();
        apply(&mut t, &m);
        assert!(t.right.openness < 0.2 && t.left.openness == 1.0);
    }

    #[test]
    fn look_gaze_signs() {
        let mut a = Arkit::default();
        // Looking to the user's right: left eye in, right eye out.
        a.set_named("eyeLookInLeft", 0.5);
        a.set_named("eyeLookOutRight", 0.5);
        a.set_named("eyeLookUpLeft", 0.25);
        a.set_named("eyeLookDownRight", 0.25);
        let mut t = Tracking::default();
        a.apply_look_gaze(&mut t);
        assert_eq!(t.left.gaze, [0.5, 0.25]);
        assert_eq!(t.right.gaze, [0.5, -0.25]);
    }
}
