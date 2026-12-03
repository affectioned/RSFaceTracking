//! The tracking state every source writes into and every output reads.
//!
//! Same model and conventions as VRCFaceTracking's `UnifiedTrackingData`
//! (Apache-2.0, see docs/VRCFaceTracking-LICENSE.txt), so avatars built
//! for it get identical values:
//! - gaze x / y in -1..1, +x right, +y up;
//! - openness 0..1, 1 = open;
//! - pupil diameter in millimetres (0 = no pupil data);
//! - expression shapes 0..1, indexed in Unified Expressions order.

/// Unified Expressions shape count carried in VRChat's native blob
/// (102 bytes - 14 eye bytes).
pub const SHAPES: usize = 88;

/// Unified Expressions indices, in VRCFaceTracking's enum order
/// (`Params/Expressions/UnifiedExpressions.cs`). The order is the wire
/// format: it is the shape order in VRChat's native blob and in
/// `SHAPE_NAMES`, so never reorder.
pub mod shape {
    pub const EYE_SQUINT_RIGHT: usize = 0;
    pub const EYE_SQUINT_LEFT: usize = 1;
    pub const EYE_WIDE_RIGHT: usize = 2;
    pub const EYE_WIDE_LEFT: usize = 3;
    pub const BROW_PINCH_RIGHT: usize = 4;
    pub const BROW_PINCH_LEFT: usize = 5;
    pub const BROW_LOWERER_RIGHT: usize = 6;
    pub const BROW_LOWERER_LEFT: usize = 7;
    pub const BROW_INNER_UP_RIGHT: usize = 8;
    pub const BROW_INNER_UP_LEFT: usize = 9;
    pub const BROW_OUTER_UP_RIGHT: usize = 10;
    pub const BROW_OUTER_UP_LEFT: usize = 11;
    pub const NASAL_DILATION_RIGHT: usize = 12;
    pub const NASAL_DILATION_LEFT: usize = 13;
    pub const NASAL_CONSTRICT_RIGHT: usize = 14;
    pub const NASAL_CONSTRICT_LEFT: usize = 15;
    pub const CHEEK_SQUINT_RIGHT: usize = 16;
    pub const CHEEK_SQUINT_LEFT: usize = 17;
    pub const CHEEK_PUFF_RIGHT: usize = 18;
    pub const CHEEK_PUFF_LEFT: usize = 19;
    pub const CHEEK_SUCK_RIGHT: usize = 20;
    pub const CHEEK_SUCK_LEFT: usize = 21;
    pub const JAW_OPEN: usize = 22;
    pub const JAW_RIGHT: usize = 23;
    pub const JAW_LEFT: usize = 24;
    pub const JAW_FORWARD: usize = 25;
    pub const JAW_BACKWARD: usize = 26;
    pub const JAW_CLENCH: usize = 27;
    pub const JAW_MANDIBLE_RAISE: usize = 28;
    pub const MOUTH_CLOSED: usize = 29;
    pub const LIP_SUCK_UPPER_RIGHT: usize = 30;
    pub const LIP_SUCK_UPPER_LEFT: usize = 31;
    pub const LIP_SUCK_LOWER_RIGHT: usize = 32;
    pub const LIP_SUCK_LOWER_LEFT: usize = 33;
    pub const LIP_SUCK_CORNER_RIGHT: usize = 34;
    pub const LIP_SUCK_CORNER_LEFT: usize = 35;
    pub const LIP_FUNNEL_UPPER_RIGHT: usize = 36;
    pub const LIP_FUNNEL_UPPER_LEFT: usize = 37;
    pub const LIP_FUNNEL_LOWER_RIGHT: usize = 38;
    pub const LIP_FUNNEL_LOWER_LEFT: usize = 39;
    pub const LIP_PUCKER_UPPER_RIGHT: usize = 40;
    pub const LIP_PUCKER_UPPER_LEFT: usize = 41;
    pub const LIP_PUCKER_LOWER_RIGHT: usize = 42;
    pub const LIP_PUCKER_LOWER_LEFT: usize = 43;
    pub const MOUTH_UPPER_UP_RIGHT: usize = 44;
    pub const MOUTH_UPPER_UP_LEFT: usize = 45;
    pub const MOUTH_UPPER_DEEPEN_RIGHT: usize = 46;
    pub const MOUTH_UPPER_DEEPEN_LEFT: usize = 47;
    pub const NOSE_SNEER_RIGHT: usize = 48;
    pub const NOSE_SNEER_LEFT: usize = 49;
    pub const MOUTH_LOWER_DOWN_RIGHT: usize = 50;
    pub const MOUTH_LOWER_DOWN_LEFT: usize = 51;
    pub const MOUTH_UPPER_RIGHT: usize = 52;
    pub const MOUTH_UPPER_LEFT: usize = 53;
    pub const MOUTH_LOWER_RIGHT: usize = 54;
    pub const MOUTH_LOWER_LEFT: usize = 55;
    pub const MOUTH_CORNER_PULL_RIGHT: usize = 56;
    pub const MOUTH_CORNER_PULL_LEFT: usize = 57;
    pub const MOUTH_CORNER_SLANT_RIGHT: usize = 58;
    pub const MOUTH_CORNER_SLANT_LEFT: usize = 59;
    pub const MOUTH_FROWN_RIGHT: usize = 60;
    pub const MOUTH_FROWN_LEFT: usize = 61;
    pub const MOUTH_STRETCH_RIGHT: usize = 62;
    pub const MOUTH_STRETCH_LEFT: usize = 63;
    pub const MOUTH_DIMPLE_RIGHT: usize = 64;
    pub const MOUTH_DIMPLE_LEFT: usize = 65;
    pub const MOUTH_RAISER_UPPER: usize = 66;
    pub const MOUTH_RAISER_LOWER: usize = 67;
    pub const MOUTH_PRESS_RIGHT: usize = 68;
    pub const MOUTH_PRESS_LEFT: usize = 69;
    pub const MOUTH_TIGHTENER_RIGHT: usize = 70;
    pub const MOUTH_TIGHTENER_LEFT: usize = 71;
    pub const TONGUE_OUT: usize = 72;
    pub const TONGUE_UP: usize = 73;
    pub const TONGUE_DOWN: usize = 74;
    pub const TONGUE_RIGHT: usize = 75;
    pub const TONGUE_LEFT: usize = 76;
    pub const TONGUE_ROLL: usize = 77;
    pub const TONGUE_BEND_DOWN: usize = 78;
    pub const TONGUE_CURL_UP: usize = 79;
    pub const TONGUE_SQUISH: usize = 80;
    pub const TONGUE_FLAT: usize = 81;
    pub const TONGUE_TWIST_RIGHT: usize = 82;
    pub const TONGUE_TWIST_LEFT: usize = 83;
    pub const SOFT_PALATE_CLOSE: usize = 84;
    pub const THROAT_SWALLOW: usize = 85;
    pub const NECK_FLEX_RIGHT: usize = 86;
    pub const NECK_FLEX_LEFT: usize = 87;
}

/// VRCFaceTracking's name for each shape, in enum order. The per-shape
/// avatar parameters are `v2/<name>`.
pub const SHAPE_NAMES: [&str; SHAPES] = [
    "EyeSquintRight",
    "EyeSquintLeft",
    "EyeWideRight",
    "EyeWideLeft",
    "BrowPinchRight",
    "BrowPinchLeft",
    "BrowLowererRight",
    "BrowLowererLeft",
    "BrowInnerUpRight",
    "BrowInnerUpLeft",
    "BrowOuterUpRight",
    "BrowOuterUpLeft",
    "NasalDilationRight",
    "NasalDilationLeft",
    "NasalConstrictRight",
    "NasalConstrictLeft",
    "CheekSquintRight",
    "CheekSquintLeft",
    "CheekPuffRight",
    "CheekPuffLeft",
    "CheekSuckRight",
    "CheekSuckLeft",
    "JawOpen",
    "JawRight",
    "JawLeft",
    "JawForward",
    "JawBackward",
    "JawClench",
    "JawMandibleRaise",
    "MouthClosed",
    "LipSuckUpperRight",
    "LipSuckUpperLeft",
    "LipSuckLowerRight",
    "LipSuckLowerLeft",
    "LipSuckCornerRight",
    "LipSuckCornerLeft",
    "LipFunnelUpperRight",
    "LipFunnelUpperLeft",
    "LipFunnelLowerRight",
    "LipFunnelLowerLeft",
    "LipPuckerUpperRight",
    "LipPuckerUpperLeft",
    "LipPuckerLowerRight",
    "LipPuckerLowerLeft",
    "MouthUpperUpRight",
    "MouthUpperUpLeft",
    "MouthUpperDeepenRight",
    "MouthUpperDeepenLeft",
    "NoseSneerRight",
    "NoseSneerLeft",
    "MouthLowerDownRight",
    "MouthLowerDownLeft",
    "MouthUpperRight",
    "MouthUpperLeft",
    "MouthLowerRight",
    "MouthLowerLeft",
    "MouthCornerPullRight",
    "MouthCornerPullLeft",
    "MouthCornerSlantRight",
    "MouthCornerSlantLeft",
    "MouthFrownRight",
    "MouthFrownLeft",
    "MouthStretchRight",
    "MouthStretchLeft",
    "MouthDimpleRight",
    "MouthDimpleLeft",
    "MouthRaiserUpper",
    "MouthRaiserLower",
    "MouthPressRight",
    "MouthPressLeft",
    "MouthTightenerRight",
    "MouthTightenerLeft",
    "TongueOut",
    "TongueUp",
    "TongueDown",
    "TongueRight",
    "TongueLeft",
    "TongueRoll",
    "TongueBendDown",
    "TongueCurlUp",
    "TongueSquish",
    "TongueFlat",
    "TongueTwistRight",
    "TongueTwistLeft",
    "SoftPalateClose",
    "ThroatSwallow",
    "NeckFlexRight",
    "NeckFlexLeft",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub gaze: [f32; 2],
    pub openness: f32,
    pub pupil_mm: f32,
}

impl Default for Eye {
    fn default() -> Eye {
        Eye {
            gaze: [0.0; 2],
            openness: 1.0,
            pupil_mm: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tracking {
    pub left: Eye,
    pub right: Eye,
    pub shapes: [f32; SHAPES],
    /// The gaze value that means "eyes turned as far as they go" for
    /// VRChat's native blob, whose EyeLook keys are strengths 0..1
    /// (sources use different gaze units: see `Source::full_gaze`).
    pub full_gaze: f32,
}

impl Default for Tracking {
    fn default() -> Tracking {
        Tracking {
            left: Eye::default(),
            right: Eye::default(),
            shapes: [0.0; SHAPES],
            full_gaze: 1.0,
        }
    }
}

impl Tracking {
    pub fn shape(&self, i: usize) -> f32 {
        self.shapes[i]
    }

    /// Gaze averaged over both eyes.
    pub fn combined_gaze(&self) -> [f32; 2] {
        [
            (self.left.gaze[0] + self.right.gaze[0]) / 2.0,
            (self.left.gaze[1] + self.right.gaze[1]) / 2.0,
        ]
    }

    pub fn combined_openness(&self) -> f32 {
        (self.left.openness + self.right.openness) / 2.0
    }

    /// VRChat's native face-tracking blob (`/tracking/face/v1`, 102 bytes):
    /// 14 eye bytes, then the shapes. Byte layout as VRChat defines it
    /// (and VRCFaceTracking writes it).
    pub fn native_blob(&self) -> [u8; 102] {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        let look = |v: f32| b(v / self.full_gaze.max(0.1));
        let (l, r) = (&self.left, &self.right);
        let mut out = [0u8; 102];
        // Right eye: look out / in / up / down, closed.
        out[0] = look(r.gaze[0]);
        out[1] = look(-r.gaze[0]);
        out[2] = look(r.gaze[1]);
        out[3] = look(-r.gaze[1]);
        out[8] = b(1.0 - r.openness);
        // Left eye: mirrored horizontally.
        out[4] = look(-l.gaze[0]);
        out[5] = look(l.gaze[0]);
        out[6] = look(l.gaze[1]);
        out[7] = look(-l.gaze[1]);
        out[9] = b(1.0 - l.openness);
        // Pupils: 0..10 mm split around 5 mm into dilate / constrict.
        let (rp, lp) = (pupil_weight(r.pupil_mm), pupil_weight(l.pupil_mm));
        out[10] = b(rp.max(0.0));
        out[11] = b(lp.max(0.0));
        out[12] = b((-rp).max(0.0));
        out[13] = b((-lp).max(0.0));
        for (i, v) in self.shapes.iter().enumerate() {
            out[14 + i] = b(*v);
        }
        out
    }
}

/// -1..1 around 5 mm; no data (0 or invalid) is neutral.
fn pupil_weight(mm: f32) -> f32 {
    if !mm.is_finite() || mm <= 0.0 {
        return 0.0;
    }
    (mm / 5.0 - 1.0).clamp(-1.0, 1.0)
}

/// Normalises the average pupil diameter to 0..1 over the smallest and
/// largest seen so far (VRCFaceTracking's `Combined()` behaviour, used by
/// `v2/PupilDilation` and `EyesDilation`; kept exactly, quirks included,
/// so avatars see the same values).
#[derive(Clone, Debug)]
pub struct PupilRange {
    max: f32,
    min: f32,
    last: [f32; 2],
}

impl Default for PupilRange {
    fn default() -> PupilRange {
        PupilRange {
            max: 0.0,
            min: 999.0,
            last: [0.0; 2],
        }
    }
}

impl PupilRange {
    pub fn update(&mut self, t: &Tracking) -> f32 {
        let (l, r) = (t.left.pupil_mm, t.right.pupil_mm);
        let avg = (l + r) / 2.0;
        let (ld, rd) = (
            (self.last[0] - l).abs() > 0.0,
            (self.last[1] - r).abs() > 0.0,
        );
        if ld || rd {
            if avg > self.max {
                self.max = avg;
            } else if avg < self.min {
                self.min = avg;
            }
        }
        if ld {
            self.last[0] = l;
        }
        if rd {
            self.last[1] = r;
        }
        let n = (avg - self.min) / (self.max - self.min);
        if n.is_nan() {
            0.5
        } else {
            n
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_is_eyes_open_looking_ahead() {
        let t = Tracking::default();
        let b = t.native_blob();
        assert!(
            b.iter().all(|&v| v == 0),
            "open eyes, straight ahead, no pupil: all zero"
        );
    }

    #[test]
    fn blob_layout_matches_vrchat() {
        let mut t = Tracking::default();
        t.right.gaze = [1.0, -1.0];
        t.left.gaze = [-0.5, 0.5];
        t.right.openness = 0.0;
        t.left.pupil_mm = 10.0;
        t.right.pupil_mm = 2.5;
        t.shapes[shape::EYE_WIDE_LEFT] = 1.0;
        let b = t.native_blob();
        assert_eq!(&b[0..4], &[255, 0, 0, 255]); // right: out, -, -, down
        assert_eq!(&b[4..8], &[127, 0, 127, 0]); // left: in (x<0), -, up, -
        assert_eq!(b[8], 255); // right closed
        assert_eq!(b[9], 0); // left open
        assert_eq!(b[11], 255); // left dilated (10 mm)
        assert_eq!(b[12], 127); // right constricted (2.5 mm)
        assert_eq!(b[14 + shape::EYE_WIDE_LEFT], 255);
    }

    #[test]
    fn shape_table_is_vrcfts_enum() {
        assert_eq!(SHAPE_NAMES.len(), 88);
        let mut seen = std::collections::HashSet::new();
        assert!(SHAPE_NAMES.iter().all(|n| seen.insert(*n)), "unique");
        // Spot checks against UnifiedExpressions.cs (enum value = index).
        for (i, name) in [
            (shape::EYE_SQUINT_RIGHT, "EyeSquintRight"),
            (shape::EYE_WIDE_LEFT, "EyeWideLeft"),
            (shape::BROW_PINCH_RIGHT, "BrowPinchRight"),
            (shape::CHEEK_PUFF_LEFT, "CheekPuffLeft"),
            (shape::JAW_OPEN, "JawOpen"),
            (shape::MOUTH_CLOSED, "MouthClosed"),
            (shape::MOUTH_CORNER_PULL_LEFT, "MouthCornerPullLeft"),
            (shape::TONGUE_OUT, "TongueOut"),
            (shape::NECK_FLEX_LEFT, "NeckFlexLeft"),
        ] {
            assert_eq!(SHAPE_NAMES[i], name);
        }
        assert_eq!(shape::JAW_OPEN, 22);
        assert_eq!(shape::TONGUE_OUT, 72);
        assert_eq!(shape::NECK_FLEX_LEFT, SHAPES - 1);
    }

    #[test]
    fn face_shapes_fill_the_rest_of_the_blob() {
        let mut t = Tracking::default();
        t.shapes[shape::JAW_OPEN] = 1.0;
        t.shapes[shape::NECK_FLEX_LEFT] = 0.5;
        t.shapes[shape::TONGUE_OUT] = 2.0; // clamped
        let b = t.native_blob();
        assert_eq!(b[14 + 22], 255);
        assert_eq!(b[101], 127, "last shape is the last byte");
        assert_eq!(b[14 + 72], 255);
    }

    #[test]
    fn pupil_range_normalises_over_what_it_has_seen() {
        let mut p = PupilRange::default();
        let mut t = Tracking::default();
        // No pupil data at all reads 1.0, exactly like VRCFaceTracking (its
        // range starts at max 0, min 999).
        assert_eq!(p.update(&t), 1.0, "no data yet");
        for mm in [3.0, 7.0, 5.0] {
            t.left.pupil_mm = mm;
            t.right.pupil_mm = mm;
            p.update(&t);
        }
        t.left.pupil_mm = 7.0;
        t.right.pupil_mm = 7.0;
        assert!((p.update(&t) - 1.0).abs() < 1e-6);
        t.left.pupil_mm = 3.0;
        t.right.pupil_mm = 3.0;
        assert!(p.update(&t).abs() < 1e-6);
    }
}

/// What one reading from a source changed, so the app knows which data
/// is live (and a lost source can be put back to neutral).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// Gaze, openness, pupils or the eye shapes.
    pub eyes: bool,
    /// Any face (non-eye) expression shape.
    pub face: bool,
}

impl Touched {
    pub fn any(self) -> bool {
        self.eyes || self.face
    }
}

impl std::ops::BitOrAssign for Touched {
    fn bitor_assign(&mut self, o: Touched) {
        self.eyes |= o.eyes;
        self.face |= o.face;
    }
}
