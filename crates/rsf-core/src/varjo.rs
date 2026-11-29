//! Varjo (Aero, VR-3 / XR-3, XR-4) eye tracking.
//!
//! Read through the Varjo Native SDK's C API (`VarjoLib.dll`, the user's
//! own copy; it finds `VarjoRuntime.dll` through Varjo Base). The struct
//! layouts below are defined from Varjo's publicly published headers
//! (`Varjo_types.h` / `Varjo.h` as shown on
//! <https://developer.varjo.com/docs/apidocs/>, fetched 2026-11-29), x64
//! natural alignment. No Varjo code or binary is included.
//!
//! Coordinates are head-relative, left-handed: +x right, +y up, +z
//! forward. Openness: 1 = open, 0 = closed (Varjo Base 3.7+; marked
//! experimental, like the pupil sizes).
//!
//! The conversion reproduces the *behaviour* of the VRCFaceTracking Varjo
//! module (Chickenbreadlp/VRCFTVarjoModule @ `e27303f`, default config),
//! so avatars see the same values. That module has no licence: none of
//! its code is used, only what it does, written fresh here:
//! - gaze = each eye ray's forward (x, y), raw unit components, no flip;
//! - an eye counts as tracked at status >= [`EYE_TRACKED`]; after a
//!   dropout it waits [`STABILISING_CYCLES`] samples first; while only one
//!   eye is tracked the other follows its movement from the last moment
//!   both were;
//! - pupil diameter (mm) only while that eye is tracked;
//! - openness is split at [`SQUEEZE_AT`] / [`WIDEN_AT`] into squint /
//!   openness / wide (squint also drives BrowPinch and BrowLowerer, wide
//!   BrowInnerUp and BrowOuterUp, as SRanipal's module does);
//! - while an eye is unreliable (status <= visible, or stabilising) its
//!   lid may not open by [`MAX_OPEN_STEP`] or more per sample ("restricted
//!   speed"), so lids don't shoot open on noisy frames.

use crate::tracking::{shape, Eye, Touched, Tracking};
use std::ffi::c_char;
use std::mem::{offset_of, size_of};

/// `varjo_GazeEyeStatus` (`int64_t`).
pub const EYE_INVALID: i64 = 0;
pub const EYE_VISIBLE: i64 = 1;
pub const EYE_COMPENSATED: i64 = 2;
pub const EYE_TRACKED: i64 = 3;

/// `varjo_GazeStatus` (`int64_t`).
pub const GAZE_INVALID: i64 = 0;
pub const GAZE_ADJUST: i64 = 1;
pub const GAZE_VALID: i64 = 2;

/// `varjo_PropertyKey` values used.
pub const PROPERTY_GAZE_ALLOWED: i64 = 0xA003;
pub const PROPERTY_GAZE_CALIBRATED: i64 = 0xA001;
pub const PROPERTY_HMD_CONNECTED: i64 = 0xE001;
pub const PROPERTY_HMD_PRODUCT_NAME: i64 = 0xE002;

/// `varjo_Error` values worth telling the user about.
pub const ERROR_NO_HMD_CONNECTED: i64 = 12;
pub const ERROR_GAZE_NOT_INITIALIZED: i64 = 100;
pub const ERROR_GAZE_NOT_CONNECTED: i64 = 101;
pub const ERROR_GAZE_NOT_ALLOWED: i64 = 103;

/// `varjo_GazeParameters` keys / values (`OutputFrequency`).
pub const PARAM_OUTPUT_FREQUENCY: &std::ffi::CStr = c"OutputFrequency";
pub const PARAM_100HZ: &std::ffi::CStr = c"OutputFrequency100Hz";

/// The module's defaults ("PickyTracking" on, 1 stabilising cycle,
/// thresholds 0.15 / 0.9, max open speed 0.1, untracked eye follows).
pub const STABILISING_CYCLES: u32 = 1;
pub const SQUEEZE_AT: f32 = 0.15;
pub const WIDEN_AT: f32 = 0.9;
pub const MAX_OPEN_STEP: f32 = 0.1;

/// `struct varjo_Ray` (`Varjo_types.h:345`), 48 bytes:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | f64 × 3 | origin (m) |
/// | 24  | f64 × 3 | forward (unit) |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ray {
    pub origin: [f64; 3],
    pub forward: [f64; 3],
}

/// `struct varjo_Gaze` (`Varjo_types.h:450`), 216 bytes, align 8:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | Ray | leftEye |
/// | 48  | Ray | rightEye |
/// | 96  | Ray | gaze (combined) |
/// | 144 | f64 | focusDistance (m) |
/// | 152 | f64 | stability 0..1 |
/// | 160 | i64 | captureTime (ns) |
/// | 168 | i64 | leftStatus (GazeEyeStatus) |
/// | 176 | i64 | rightStatus |
/// | 184 | i64 | status (GazeStatus) |
/// | 192 | i64 | frameNumber |
/// | 200 | f64 | leftPupilSize (deprecated) |
/// | 208 | f64 | rightPupilSize (deprecated) |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gaze {
    pub left_eye: Ray,
    pub right_eye: Ray,
    pub gaze: Ray,
    pub focus_distance: f64,
    pub stability: f64,
    pub capture_time: i64,
    pub left_status: i64,
    pub right_status: i64,
    pub status: i64,
    pub frame_number: i64,
    pub left_pupil_size: f64,
    pub right_pupil_size: f64,
}

/// `struct varjo_EyeMeasurements` (`Varjo_types.h:468`), 52 bytes of
/// data padded to 56, align 8:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | i64 | frameNumber |
/// | 8   | i64 | captureTime (ns) |
/// | 16  | f32 | interPupillaryDistanceInMM |
/// | 20  | f32 | leftPupilIrisDiameterRatio |
/// | 24  | f32 | rightPupilIrisDiameterRatio |
/// | 28  | f32 | leftPupilDiameterInMM |
/// | 32  | f32 | rightPupilDiameterInMM |
/// | 36  | f32 | leftIrisDiameterInMM |
/// | 40  | f32 | rightIrisDiameterInMM |
/// | 44  | f32 | leftEyeOpenness |
/// | 48  | f32 | rightEyeOpenness |
/// | 52  | (pad 4) | |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeMeasurements {
    pub frame_number: i64,
    pub capture_time: i64,
    pub inter_pupillary_distance_mm: f32,
    pub left_pupil_iris_diameter_ratio: f32,
    pub right_pupil_iris_diameter_ratio: f32,
    pub left_pupil_diameter_mm: f32,
    pub right_pupil_diameter_mm: f32,
    pub left_iris_diameter_mm: f32,
    pub right_iris_diameter_mm: f32,
    pub left_eye_openness: f32,
    pub right_eye_openness: f32,
}

/// `struct varjo_GazeParameters` (`Varjo_types.h:527`), 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GazeParameters {
    pub key: *const c_char,
    pub value: *const c_char,
}

const _: () = {
    assert!(size_of::<Ray>() == 48);
    assert!(offset_of!(Ray, forward) == 24);
    assert!(size_of::<Gaze>() == 216);
    assert!(offset_of!(Gaze, right_eye) == 48);
    assert!(offset_of!(Gaze, gaze) == 96);
    assert!(offset_of!(Gaze, focus_distance) == 144);
    assert!(offset_of!(Gaze, stability) == 152);
    assert!(offset_of!(Gaze, capture_time) == 160);
    assert!(offset_of!(Gaze, left_status) == 168);
    assert!(offset_of!(Gaze, right_status) == 176);
    assert!(offset_of!(Gaze, status) == 184);
    assert!(offset_of!(Gaze, frame_number) == 192);
    assert!(offset_of!(Gaze, left_pupil_size) == 200);
    assert!(offset_of!(Gaze, right_pupil_size) == 208);
    assert!(size_of::<EyeMeasurements>() == 56);
    assert!(offset_of!(EyeMeasurements, capture_time) == 8);
    assert!(offset_of!(EyeMeasurements, inter_pupillary_distance_mm) == 16);
    assert!(offset_of!(EyeMeasurements, left_pupil_iris_diameter_ratio) == 20);
    assert!(offset_of!(EyeMeasurements, left_pupil_diameter_mm) == 28);
    assert!(offset_of!(EyeMeasurements, right_pupil_diameter_mm) == 32);
    assert!(offset_of!(EyeMeasurements, left_iris_diameter_mm) == 36);
    assert!(offset_of!(EyeMeasurements, left_eye_openness) == 44);
    assert!(offset_of!(EyeMeasurements, right_eye_openness) == 48);
    assert!(size_of::<GazeParameters>() == 16);
    assert!(offset_of!(GazeParameters, value) == 8);
};

/// One eye's tracking state between samples.
#[derive(Clone, Debug, Default)]
struct EyeState {
    /// Samples still to wait after a dropout before trusting the eye.
    wait: u32,
    /// Gaze when both eyes were last tracked (the follow reference).
    reference: [f32; 2],
}

/// Per-source state for Varjo (dropout gating, follow references).
#[derive(Clone, Debug, Default)]
pub struct Varjo {
    eyes: [EyeState; 2],
}

/// Openness split into (openness, squint, wide).
pub fn split_openness(o: f32) -> (f32, f32, f32) {
    if o <= SQUEEZE_AT {
        (0.0, 1.0 - o / SQUEEZE_AT, 0.0)
    } else if o >= WIDEN_AT {
        (1.0, 0.0, (o - WIDEN_AT) / (1.0 - WIDEN_AT))
    } else {
        ((o - SQUEEZE_AT) / (WIDEN_AT - SQUEEZE_AT), 0.0, 0.0)
    }
}

fn forward_xy(r: &Ray) -> Option<[f32; 2]> {
    let [x, y, _] = r.forward;
    (x.is_finite() && y.is_finite())
        .then(|| [(x as f32).clamp(-1.0, 1.0), (y as f32).clamp(-1.0, 1.0)])
}

impl Varjo {
    /// Apply one new sample (`varjo_GetGazeData` returned true).
    pub fn apply(&mut self, t: &mut Tracking, g: &Gaze, m: &EyeMeasurements) -> Touched {
        // Tracked flags, with the stabilising wait after a dropout.
        let mut tracked = [false; 2];
        for (i, status) in [g.left_status, g.right_status].into_iter().enumerate() {
            let s = &mut self.eyes[i];
            if status >= EYE_TRACKED {
                if s.wait == 0 {
                    tracked[i] = true;
                } else {
                    s.wait -= 1;
                }
            } else {
                s.wait = STABILISING_CYCLES;
            }
        }

        let gaze = [forward_xy(&g.left_eye), forward_xy(&g.right_eye)];
        let pupils = [m.left_pupil_diameter_mm, m.right_pupil_diameter_mm];
        let set_pupil = |e: &mut Eye, mm: f32| {
            if mm.is_finite() && mm >= 0.0 {
                e.pupil_mm = mm;
            }
        };
        match (tracked, gaze) {
            ([true, true], [Some(l), Some(r)]) => {
                t.left.gaze = l;
                t.right.gaze = r;
                self.eyes[0].reference = l;
                self.eyes[1].reference = r;
                set_pupil(&mut t.left, pupils[0]);
                set_pupil(&mut t.right, pupils[1]);
            }
            ([true, false], [Some(l), _]) => {
                t.left.gaze = l;
                set_pupil(&mut t.left, pupils[0]);
                t.right.gaze = self.follow(1, 0, l);
            }
            ([false, true], [_, Some(r)]) => {
                t.right.gaze = r;
                set_pupil(&mut t.right, pupils[1]);
                t.left.gaze = self.follow(0, 1, r);
            }
            _ => {}
        }

        let mut face = false;
        let lids = [
            (0usize, g.left_status, m.left_eye_openness),
            (1, g.right_status, m.right_eye_openness),
        ];
        for (i, status, raw) in lids {
            if !raw.is_finite() {
                continue;
            }
            let e = if i == 0 { &mut t.left } else { &mut t.right };
            let (open, squint, wide) = split_openness(raw.clamp(0.0, 1.0));
            let unreliable = status <= EYE_VISIBLE || self.eyes[i].wait != 0;
            if unreliable && open >= e.openness + MAX_OPEN_STEP {
                continue; // too fast while unreliable: leave lid and shapes
            }
            e.openness = open;
            let (sq, wd, pinch, lower, inner, outer) = if i == 0 {
                (
                    shape::EYE_SQUINT_LEFT,
                    shape::EYE_WIDE_LEFT,
                    shape::BROW_PINCH_LEFT,
                    shape::BROW_LOWERER_LEFT,
                    shape::BROW_INNER_UP_LEFT,
                    shape::BROW_OUTER_UP_LEFT,
                )
            } else {
                (
                    shape::EYE_SQUINT_RIGHT,
                    shape::EYE_WIDE_RIGHT,
                    shape::BROW_PINCH_RIGHT,
                    shape::BROW_LOWERER_RIGHT,
                    shape::BROW_INNER_UP_RIGHT,
                    shape::BROW_OUTER_UP_RIGHT,
                )
            };
            for (s, v) in [
                (sq, squint),
                (wd, wide),
                (pinch, squint),
                (lower, squint),
                (inner, wide),
                (outer, wide),
            ] {
                t.shapes[s] = v;
            }
            face = true;
        }

        Touched { eyes: true, face }
    }

    /// The untracked eye `lost` copies the movement of `seen` since both
    /// were last tracked.
    fn follow(&self, lost: usize, seen: usize, now: [f32; 2]) -> [f32; 2] {
        let (r_seen, r_lost) = (self.eyes[seen].reference, self.eyes[lost].reference);
        [
            (now[0] - r_seen[0] + r_lost[0]).clamp(-1.0, 1.0),
            (now[1] - r_seen[1] + r_lost[1]).clamp(-1.0, 1.0),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ray(x: f64, y: f64) -> Ray {
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        Ray {
            origin: [0.0; 3],
            forward: [x, y, z],
        }
    }

    fn gaze(l: (f64, f64), r: (f64, f64), ls: i64, rs: i64) -> Gaze {
        Gaze {
            left_eye: ray(l.0, l.1),
            right_eye: ray(r.0, r.1),
            left_status: ls,
            right_status: rs,
            status: GAZE_VALID,
            ..Default::default()
        }
    }

    fn meas(open: [f32; 2], pupil: [f32; 2]) -> EyeMeasurements {
        EyeMeasurements {
            left_pupil_diameter_mm: pupil[0],
            right_pupil_diameter_mm: pupil[1],
            left_eye_openness: open[0],
            right_eye_openness: open[1],
            ..Default::default()
        }
    }

    #[test]
    fn sizes_match_the_published_headers() {
        assert_eq!(size_of::<Gaze>(), 216);
        assert_eq!(size_of::<EyeMeasurements>(), 56);
        assert_eq!(size_of::<GazeParameters>(), 16);
    }

    #[test]
    fn gaze_is_the_raw_forward_xy_without_a_flip() {
        let mut v = Varjo::default();
        let mut t = Tracking::default();
        let g = gaze((0.3, 0.1), (-0.2, -0.4), EYE_TRACKED, EYE_TRACKED);
        let m = meas([0.5, 0.5], [3.0, 3.5]);
        assert!(v.apply(&mut t, &g, &m).eyes);
        assert_eq!(t.left.gaze, [0.3, 0.1], "+x right stays +x");
        assert_eq!(t.right.gaze, [-0.2, -0.4]);
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (3.0, 3.5));
    }

    #[test]
    fn openness_split_matches_the_thresholds() {
        let close = |a: (f32, f32, f32), b: (f32, f32, f32)| {
            (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6 && (a.2 - b.2).abs() < 1e-6
        };
        assert!(close(split_openness(0.0), (0.0, 1.0, 0.0)));
        assert!(close(split_openness(0.075), (0.0, 0.5, 0.0)));
        assert!(close(split_openness(0.525), (0.5, 0.0, 0.0)));
        assert!(close(split_openness(0.95), (1.0, 0.0, 0.5)));
        assert!(close(split_openness(1.0), (1.0, 0.0, 1.0)));
    }

    #[test]
    fn lids_drive_squint_wide_and_brows() {
        let mut v = Varjo::default();
        let mut t = Tracking::default();
        let g = gaze((0.0, 0.0), (0.0, 0.0), EYE_TRACKED, EYE_TRACKED);
        let touched = v.apply(&mut t, &g, &meas([0.075, 0.95], [3.0, 3.0]));
        assert!(touched.face, "brows are face shapes");
        assert_eq!(t.left.openness, 0.0);
        assert!((t.shapes[shape::EYE_SQUINT_LEFT] - 0.5).abs() < 1e-6);
        assert!((t.shapes[shape::BROW_PINCH_LEFT] - 0.5).abs() < 1e-6);
        assert!((t.shapes[shape::BROW_LOWERER_LEFT] - 0.5).abs() < 1e-6);
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.0);
        assert_eq!(t.right.openness, 1.0);
        assert!((t.shapes[shape::EYE_WIDE_RIGHT] - 0.5).abs() < 1e-5);
        assert!((t.shapes[shape::BROW_INNER_UP_RIGHT] - 0.5).abs() < 1e-5);
        assert!((t.shapes[shape::BROW_OUTER_UP_RIGHT] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn unreliable_lids_open_slowly() {
        let mut v = Varjo::default();
        let mut t = Tracking::default();
        let tracked = gaze((0.0, 0.0), (0.0, 0.0), EYE_TRACKED, EYE_TRACKED);
        v.apply(&mut t, &tracked, &meas([0.0, 0.0], [3.0, 3.0]));
        assert_eq!(t.left.openness, 0.0);
        // Status drops to visible and the lid reads wide open: held.
        let visible = gaze((0.0, 0.0), (0.0, 0.0), EYE_VISIBLE, EYE_TRACKED);
        v.apply(&mut t, &visible, &meas([0.9, 0.9], [3.0, 3.0]));
        assert_eq!(t.left.openness, 0.0, "unreliable: no jump open");
        assert_eq!(t.right.openness, 1.0, "the tracked eye opens");
        // Small steps (< 0.1) still go through.
        let o = 0.15 + 0.05 * (WIDEN_AT - SQUEEZE_AT);
        v.apply(&mut t, &visible, &meas([o, 0.9], [3.0, 3.0]));
        assert!((t.left.openness - 0.05).abs() < 1e-5);
        // Closing is never held.
        v.apply(&mut t, &visible, &meas([0.0, 0.9], [3.0, 3.0]));
        assert_eq!(t.left.openness, 0.0);
        // Compensated (above visible) but still in its dropout: held.
        let compensated = gaze((0.0, 0.0), (0.0, 0.0), EYE_COMPENSATED, EYE_TRACKED);
        v.apply(&mut t, &compensated, &meas([0.9, 0.9], [3.0, 3.0]));
        assert_eq!(t.left.openness, 0.0);
        // Tracked again: the first tracked sample uses up the wait (as the
        // module counts it), so the lid is free at once.
        v.apply(&mut t, &tracked, &meas([0.9, 0.9], [3.0, 3.0]));
        assert_eq!(t.left.openness, 1.0);
    }

    #[test]
    fn dropouts_hold_pupils_and_the_lost_eye_follows() {
        let mut v = Varjo::default();
        let mut t = Tracking::default();
        v.apply(
            &mut t,
            &gaze((0.1, 0.0), (-0.1, 0.0), EYE_TRACKED, EYE_TRACKED),
            &meas([0.5, 0.5], [3.0, 3.0]),
        );
        // Right eye lost; left moves +0.2 right, +0.1 up.
        v.apply(
            &mut t,
            &gaze((0.3, 0.1), (0.9, 0.9), EYE_TRACKED, EYE_COMPENSATED),
            &meas([0.5, 0.5], [4.0, 9.0]),
        );
        assert_eq!(t.left.gaze, [0.3, 0.1]);
        assert!((t.right.gaze[0] - 0.1).abs() < 1e-6 && (t.right.gaze[1] - 0.1).abs() < 1e-6);
        assert_eq!(t.left.pupil_mm, 4.0);
        assert_eq!(t.right.pupil_mm, 3.0, "untracked pupil holds");
        // Right comes back: one stabilising sample still follows.
        v.apply(
            &mut t,
            &gaze((0.3, 0.1), (0.5, 0.5), EYE_TRACKED, EYE_TRACKED),
            &meas([0.5, 0.5], [4.0, 5.0]),
        );
        assert_eq!(t.right.pupil_mm, 3.0);
        v.apply(
            &mut t,
            &gaze((0.3, 0.1), (0.5, 0.5), EYE_TRACKED, EYE_TRACKED),
            &meas([0.5, 0.5], [4.0, 5.0]),
        );
        assert_eq!(t.right.gaze, [0.5, 0.5]);
        assert_eq!(t.right.pupil_mm, 5.0);
    }

    #[test]
    fn nothing_tracked_leaves_gaze_alone() {
        let mut v = Varjo::default();
        let mut t = Tracking::default();
        t.left.gaze = [0.2, 0.2];
        v.apply(
            &mut t,
            &gaze((0.9, 0.9), (0.9, 0.9), EYE_INVALID, EYE_INVALID),
            &meas([f32::NAN, f32::NAN], [9.0, 9.0]),
        );
        assert_eq!(t.left.gaze, [0.2, 0.2]);
        assert_eq!(t.left.pupil_mm, 0.0);
        assert_eq!(t.left.openness, 1.0, "NaN lid ignored");
    }
}
