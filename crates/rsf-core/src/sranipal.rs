//! HTC SRanipal: Vive Pro Eye, Vive Facial Tracker, and Focus 3 / XR
//! Elite eye and face add-ons through the SRanipal runtime.
//!
//! The app loads the user's own installed `SRanipal.dll` (never shipped
//! with RSFaceTracking) and calls `GetEyeData_v2` / `GetLipData_v2`; this
//! module holds the C structs those fill in and turns them into
//! [`Tracking`]. The app side is `rsf-app/src/sranipal_io.rs`.
//!
//! # Where the layouts come from
//!
//! Our own `#[repr(C)]` definitions of the SDK's structs (field order,
//! types and sizes are interoperability facts; no HTC code or header is
//! copied). x64, MSVC natural alignment, no `#pragma pack`; C++ `bool` is
//! one byte (held as `u8` so any byte value is sound). Every size and
//! offset below is pinned by compile-time asserts.
//!
//! `SingleEyeData` (48 bytes, align 8):
//!
//! | off | type | field |
//! |---|---|---|
//! | 0 | u64 | validity bits: 0 origin, 1 direction, 2 pupil diameter, 3 openness, 4 pupil position |
//! | 8 | f32 × 3 | gaze origin, mm |
//! | 20 | f32 × 3 | gaze direction, unit; +x = user's left, +y up, +z forward |
//! | 32 | f32 | pupil diameter, mm |
//! | 36 | f32 | openness 0..1 |
//! | 40 | f32 × 2 | pupil position in sensor area 0..1 |
//!
//! `CombinedEyeData` (56): eye data @0, `bool` convergence validity @48,
//! f32 convergence distance mm @52. `TrackingImprovements` (44): i32
//! count @0, i32 × 10 @4. `VerboseData` (200): left @0, right @48,
//! combined @96, improvements @152.
//!
//! `EyeData_v2` (240, align 8): `bool` no_user @0, i32 frame sequence @4,
//! i32 timestamp ms @8, verbose data @16, eye expressions @216 (left
//! wide / squeeze / frown f32 @216 / 220 / 224, right @228 / 232 / 236).
//!
//! `LipData_v2` (256, align 8): i32 frame sequence @0, i32 timestamp @4,
//! `char*` image @8 (a caller-allocated 800 × 400 greyscale buffer the
//! SDK writes into), f32 × 60 blend-shape weights @16 (0..36 used, in
//! [`crate::vivestreaming::lip`] order, which Khronos' `openxr.h`
//! documents publicly as `XrLipExpressionHTC`).
//!
//! # Mapping
//!
//! Matches what VRCFaceTracking's SRanipal module outputs (its observable
//! behaviour, re-implemented; that module has no licence and none of its
//! code is used):
//! - gaze `(-dir.x, dir.y)`: the raw unit-vector components with x
//!   flipped to +x right. A Vive Pro Eye gets per-eye gaze; other
//!   headsets get the average of both eyes, and only when both are valid;
//! - openness and pupil diameter only when their validity bit is set
//!   (otherwise the last value holds);
//! - eye wide / squeeze → `EyeWide` / `EyeSquint`, and emulated brows:
//!   inner / outer up from wide, pinch / lowerer from squeeze;
//! - lips: HTC's table ([`crate::vivestreaming::apply_lip`]), clamped to
//!   0..1, with `MouthStretchLeft` from `MouthSadLeft` (VRCFaceTracking's
//!   module reads `MouthSadRight` there).

use crate::tracking::{shape, Eye, Touched, Tracking};
use crate::vivestreaming::{self, lip};
use std::mem::{offset_of, size_of};

/// `Initial` / `Release` anipal types.
pub const ANIPAL_TYPE_EYE_V2: i32 = 2;
pub const ANIPAL_TYPE_LIP_V2: i32 = 3;

/// `ViveSR::Error::WORK`: success.
pub const WORK: i32 = 0;
/// "Lip sync not supported by the wireless adapter": VRCFaceTracking
/// retries `Initial` forever on it; we retry a bounded number of times.
pub const LIP_NOT_SUPPORT: i32 = 1051;

pub const LIP_IMAGE_WIDTH: usize = 800;
pub const LIP_IMAGE_HEIGHT: usize = 400;
pub const BLEND_SHAPES: usize = 60;

/// `SingleEyeDataValidity` bits.
pub mod valid {
    pub const GAZE_ORIGIN: u64 = 1 << 0;
    pub const GAZE_DIRECTION: u64 = 1 << 1;
    pub const PUPIL_DIAMETER: u64 = 1 << 2;
    pub const EYE_OPENNESS: u64 = 1 << 3;
    pub const PUPIL_POSITION: u64 = 1 << 4;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SingleEyeData {
    pub validity: u64,
    pub gaze_origin_mm: Vec3,
    pub gaze_direction: Vec3,
    pub pupil_diameter_mm: f32,
    pub eye_openness: f32,
    pub pupil_position_in_sensor_area: Vec2,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CombinedEyeData {
    pub eye_data: SingleEyeData,
    pub convergence_distance_validity: u8,
    pub convergence_distance_mm: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackingImprovements {
    pub count: i32,
    pub items: [i32; 10],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VerboseData {
    pub left: SingleEyeData,
    pub right: SingleEyeData,
    pub combined: CombinedEyeData,
    pub tracking_improvements: TrackingImprovements,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SingleEyeExpression {
    pub eye_wide: f32,
    pub eye_squeeze: f32,
    pub eye_frown: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeExpression {
    pub left: SingleEyeExpression,
    pub right: SingleEyeExpression,
}

/// `ViveSR::anipal::Eye::EyeData_v2`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeDataV2 {
    pub no_user: u8,
    pub frame_sequence: i32,
    pub timestamp: i32,
    pub verbose_data: VerboseData,
    pub expression_data: EyeExpression,
}

/// `ViveSR::anipal::Lip::LipData_v2`. `image` must point at a
/// [`LIP_IMAGE_WIDTH`] × [`LIP_IMAGE_HEIGHT`] byte buffer before every
/// `GetLipData_v2` call.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LipDataV2 {
    pub frame_sequence: i32,
    pub timestamp: i32,
    pub image: *mut u8,
    pub blend_shape_weight: [f32; BLEND_SHAPES],
}

impl Default for LipDataV2 {
    fn default() -> LipDataV2 {
        LipDataV2 {
            frame_sequence: 0,
            timestamp: 0,
            image: std::ptr::null_mut(),
            blend_shape_weight: [0.0; BLEND_SHAPES],
        }
    }
}

// Layout pins (x64). A mismatch here would make the DLL write past or
// into the wrong fields.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Vec3>() == 12);
    assert!(size_of::<SingleEyeData>() == 48);
    assert!(offset_of!(SingleEyeData, gaze_origin_mm) == 8);
    assert!(offset_of!(SingleEyeData, gaze_direction) == 20);
    assert!(offset_of!(SingleEyeData, pupil_diameter_mm) == 32);
    assert!(offset_of!(SingleEyeData, eye_openness) == 36);
    assert!(offset_of!(SingleEyeData, pupil_position_in_sensor_area) == 40);
    assert!(size_of::<CombinedEyeData>() == 56);
    assert!(offset_of!(CombinedEyeData, convergence_distance_validity) == 48);
    assert!(offset_of!(CombinedEyeData, convergence_distance_mm) == 52);
    assert!(size_of::<TrackingImprovements>() == 44);
    assert!(size_of::<VerboseData>() == 200);
    assert!(offset_of!(VerboseData, right) == 48);
    assert!(offset_of!(VerboseData, combined) == 96);
    assert!(offset_of!(VerboseData, tracking_improvements) == 152);
    assert!(size_of::<EyeExpression>() == 24);
    assert!(size_of::<EyeDataV2>() == 240);
    assert!(std::mem::align_of::<EyeDataV2>() == 8);
    assert!(offset_of!(EyeDataV2, frame_sequence) == 4);
    assert!(offset_of!(EyeDataV2, timestamp) == 8);
    assert!(offset_of!(EyeDataV2, verbose_data) == 16);
    assert!(offset_of!(EyeDataV2, expression_data) == 216);
    assert!(offset_of!(EyeDataV2, verbose_data.left.gaze_direction) == 36);
    assert!(offset_of!(EyeDataV2, verbose_data.left.pupil_diameter_mm) == 48);
    assert!(offset_of!(EyeDataV2, verbose_data.left.eye_openness) == 52);
    assert!(offset_of!(EyeDataV2, verbose_data.right.validity) == 64);
    assert!(offset_of!(EyeDataV2, verbose_data.right.gaze_direction) == 84);
    assert!(offset_of!(EyeDataV2, verbose_data.combined.convergence_distance_mm) == 164);
    assert!(offset_of!(EyeDataV2, verbose_data.tracking_improvements) == 168);
    assert!(offset_of!(EyeDataV2, expression_data.right.eye_wide) == 228);
    assert!(size_of::<LipDataV2>() == 256);
    assert!(offset_of!(LipDataV2, image) == 8);
    assert!(offset_of!(LipDataV2, blend_shape_weight) == 16);
};

fn finite(v: f32) -> Option<f32> {
    v.is_finite().then_some(v)
}

/// Raw SRanipal direction → our gaze (+x right, +y up), or None if it
/// isn't a usable number.
fn gaze(d: Vec3) -> Option<[f32; 2]> {
    Some([
        (-finite(d.x)?).clamp(-1.0, 1.0),
        finite(d.y)?.clamp(-1.0, 1.0),
    ])
}

fn has(e: &SingleEyeData, bit: u64) -> bool {
    e.validity & bit != 0
}

/// Apply one `EyeData_v2` frame. `pro_eye` is `IsViveProEye()`: per-eye
/// gaze on a Pro Eye, the both-eyes average on everything else.
pub fn apply_eye(t: &mut Tracking, d: &EyeDataV2, pro_eye: bool) -> Touched {
    let v = &d.verbose_data;
    if pro_eye {
        for (e, raw) in [(&mut t.left, &v.left), (&mut t.right, &v.right)] {
            if has(raw, valid::GAZE_DIRECTION) {
                if let Some(g) = gaze(raw.gaze_direction) {
                    e.gaze = g;
                }
            }
        }
    } else if has(&v.left, valid::GAZE_DIRECTION) && has(&v.right, valid::GAZE_DIRECTION) {
        if let (Some(l), Some(r)) = (gaze(v.left.gaze_direction), gaze(v.right.gaze_direction)) {
            let g = [(l[0] + r[0]) / 2.0, (l[1] + r[1]) / 2.0];
            t.left.gaze = g;
            t.right.gaze = g;
        }
    }
    let lids = |e: &mut Eye, raw: &SingleEyeData| {
        if has(raw, valid::EYE_OPENNESS) {
            if let Some(o) = finite(raw.eye_openness) {
                e.openness = o.clamp(0.0, 1.0);
            }
        }
        if has(raw, valid::PUPIL_DIAMETER) {
            if let Some(mm) = finite(raw.pupil_diameter_mm).filter(|v| *v >= 0.0) {
                e.pupil_mm = mm;
            }
        }
    };
    lids(&mut t.left, &v.left);
    lids(&mut t.right, &v.right);

    let x = &d.expression_data;
    for (v, targets) in [
        (
            x.left.eye_wide,
            [
                shape::EYE_WIDE_LEFT,
                shape::BROW_INNER_UP_LEFT,
                shape::BROW_OUTER_UP_LEFT,
            ],
        ),
        (
            x.right.eye_wide,
            [
                shape::EYE_WIDE_RIGHT,
                shape::BROW_INNER_UP_RIGHT,
                shape::BROW_OUTER_UP_RIGHT,
            ],
        ),
        (
            x.left.eye_squeeze,
            [
                shape::EYE_SQUINT_LEFT,
                shape::BROW_PINCH_LEFT,
                shape::BROW_LOWERER_LEFT,
            ],
        ),
        (
            x.right.eye_squeeze,
            [
                shape::EYE_SQUINT_RIGHT,
                shape::BROW_PINCH_RIGHT,
                shape::BROW_LOWERER_RIGHT,
            ],
        ),
    ] {
        if let Some(v) = finite(v) {
            for s in targets {
                t.shapes[s] = v.clamp(0.0, 1.0);
            }
        }
    }
    // A frame from a working tracker is live data even when a blink makes
    // the gaze invalid; the brows are face shapes.
    Touched {
        eyes: true,
        face: true,
    }
}

/// Apply SRanipal's blend-shape weights (the first 37 are used).
pub fn apply_lip_weights(t: &mut Tracking, w: &[f32; BLEND_SHAPES]) -> Touched {
    let w: Vec<Option<f32>> = w[..lip::COUNT].iter().map(|v| finite(*v)).collect();
    vivestreaming::apply_lip(t, &w)
}

/// Apply one `LipData_v2` frame.
pub fn apply_lip(t: &mut Tracking, d: &LipDataV2) -> Touched {
    apply_lip_weights(t, &d.blend_shape_weight)
}

/// A user-facing name for an SRanipal error code.
pub fn error_name(code: i32) -> &'static str {
    match code {
        -3 => "runtime not found",
        -2 => "not initialised",
        -1 => "failed",
        0 => "ok",
        1 => "invalid input",
        2 => "file not found",
        13 => "data not found",
        1001 => "initial failed",
        1003 => "not implemented",
        1007 => "Steam not installed",
        1017 => "busy",
        1018 => "not supported",
        1022 => "timed out",
        1023 => "device not found",
        1024 => "invalid device",
        1025 => "not authorised",
        1026 => "already initialised",
        1028 => "connection failed",
        1031 => "not available",
        1033 => "service not found",
        1034 => "disabled by the user",
        1035 => "EULA not accepted",
        1036 => "runtime not responding",
        1038 => "eye tracking not supported",
        LIP_NOT_SUPPORT => "lip tracking not supported (wireless adapter)",
        _ => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye(dir: [f32; 3], openness: f32, pupil: f32, bits: u64) -> SingleEyeData {
        SingleEyeData {
            validity: bits,
            gaze_direction: Vec3 {
                x: dir[0],
                y: dir[1],
                z: dir[2],
            },
            eye_openness: openness,
            pupil_diameter_mm: pupil,
            ..Default::default()
        }
    }

    const ALL: u64 = valid::GAZE_DIRECTION | valid::EYE_OPENNESS | valid::PUPIL_DIAMETER;

    fn frame(l: SingleEyeData, r: SingleEyeData) -> EyeDataV2 {
        let mut d = EyeDataV2::default();
        d.verbose_data.left = l;
        d.verbose_data.right = r;
        d
    }

    #[test]
    fn struct_layouts_match_the_sdk() {
        assert_eq!(size_of::<EyeDataV2>(), 240);
        assert_eq!(size_of::<LipDataV2>(), 256);
        assert_eq!(offset_of!(EyeDataV2, verbose_data), 16);
        assert_eq!(offset_of!(EyeDataV2, expression_data), 216);
        assert_eq!(offset_of!(LipDataV2, blend_shape_weight), 16);
    }

    #[test]
    fn golden_bytes_decode_at_the_documented_offsets() {
        // Build a 240-byte buffer by hand and read it as the struct.
        let mut b = [0u8; 240];
        let put =
            |b: &mut [u8; 240], at: usize, v: f32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        b[16..24].copy_from_slice(&ALL.to_le_bytes()); // left validity
        put(&mut b, 36, 0.25); // left dir x
        put(&mut b, 40, -0.5); // left dir y
        put(&mut b, 48, 3.0); // left pupil
        put(&mut b, 52, 0.7); // left openness
        put(&mut b, 220, 0.4); // left squeeze
        put(&mut b, 228, 0.9); // right wide
                               // SAFETY: EyeDataV2 is repr(C), 240 bytes, every bit pattern of
                               // its integer / float / u8 fields is valid; read_unaligned copes
                               // with the byte array's alignment.
        let d: EyeDataV2 = unsafe { std::ptr::read_unaligned(b.as_ptr().cast()) };
        let mut t = Tracking::default();
        apply_eye(&mut t, &d, true);
        assert_eq!(t.left.gaze, [-0.25, -0.5], "x flipped");
        assert_eq!(t.left.pupil_mm, 3.0);
        assert_eq!(t.left.openness, 0.7);
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.4);
        assert_eq!(t.shapes[shape::EYE_WIDE_RIGHT], 0.9);
        assert_eq!(t.right.gaze, [0.0, 0.0], "right validity bits clear");
    }

    #[test]
    fn pro_eye_gaze_is_per_eye_with_x_flipped() {
        let mut t = Tracking::default();
        let d = frame(
            eye([0.3, 0.2, 0.93], 0.9, 4.0, ALL),
            eye([-0.1, -0.4, 0.9], 0.5, 4.5, ALL),
        );
        let touched = apply_eye(&mut t, &d, true);
        assert!(touched.eyes);
        assert_eq!(t.left.gaze, [-0.3, 0.2]);
        assert_eq!(t.right.gaze, [0.1, -0.4]);
        assert_eq!((t.left.openness, t.right.openness), (0.9, 0.5));
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (4.0, 4.5));
    }

    #[test]
    fn other_headsets_average_both_eyes_only_when_both_are_valid() {
        let mut t = Tracking::default();
        let d = frame(
            eye([0.4, 0.2, 0.9], 1.0, 0.0, ALL),
            eye([0.2, 0.0, 0.9], 1.0, 0.0, ALL),
        );
        apply_eye(&mut t, &d, false);
        assert!((t.left.gaze[0] + 0.3).abs() < 1e-6);
        assert!((t.left.gaze[1] - 0.1).abs() < 1e-6);
        assert_eq!(t.left.gaze, t.right.gaze);
        let before = t.left.gaze;
        let d = frame(
            eye([0.9, 0.9, 0.1], 1.0, 0.0, ALL),
            eye([0.9, 0.9, 0.1], 1.0, 0.0, valid::EYE_OPENNESS),
        );
        apply_eye(&mut t, &d, false);
        assert_eq!(t.left.gaze, before, "one eye invalid: gaze holds");
    }

    #[test]
    fn validity_bits_gate_each_value() {
        let mut t = Tracking::default();
        apply_eye(
            &mut t,
            &frame(
                eye([0.1, 0.1, 1.0], 0.6, 3.0, ALL),
                eye([0.1, 0.1, 1.0], 0.6, 3.0, ALL),
            ),
            true,
        );
        // Nothing valid: everything holds (a blink with no openness bit).
        apply_eye(
            &mut t,
            &frame(
                eye([0.9, 0.9, 0.1], 0.0, 9.0, 0),
                eye([0.9, 0.9, 0.1], 0.0, 9.0, valid::EYE_OPENNESS),
            ),
            true,
        );
        assert_eq!(t.left.gaze, [-0.1, 0.1]);
        assert_eq!(t.left.openness, 0.6);
        assert_eq!(t.left.pupil_mm, 3.0);
        assert_eq!(t.right.openness, 0.0, "openness bit alone");
        assert_eq!(t.right.pupil_mm, 3.0, "pupil bit clear");
        // Out of range and NaN.
        apply_eye(
            &mut t,
            &frame(
                eye([f32::NAN, 0.0, 1.0], 1.7, f32::NAN, ALL),
                eye([-2.0, 0.0, 1.0], -0.5, 2.0, ALL),
            ),
            true,
        );
        assert_eq!(t.left.gaze, [-0.1, 0.1], "NaN gaze ignored");
        assert_eq!(t.left.openness, 1.0, "clamped");
        assert_eq!(t.left.pupil_mm, 3.0, "NaN pupil ignored");
        assert_eq!(t.right.gaze, [1.0, 0.0], "clamped after the flip");
        assert_eq!(t.right.openness, 0.0);
    }

    #[test]
    fn eye_expressions_drive_wide_squint_and_brows() {
        let mut t = Tracking::default();
        let mut d = EyeDataV2::default();
        d.expression_data.left.eye_wide = 0.5;
        d.expression_data.right.eye_squeeze = 1.4;
        d.expression_data.left.eye_frown = 1.0; // unused
        let touched = apply_eye(&mut t, &d, true);
        assert!(touched.face, "brows are face shapes");
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.5);
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.5);
        assert_eq!(t.shapes[shape::BROW_OUTER_UP_LEFT], 0.5);
        assert_eq!(t.shapes[shape::EYE_SQUINT_RIGHT], 1.0);
        assert_eq!(t.shapes[shape::BROW_PINCH_RIGHT], 1.0);
        assert_eq!(t.shapes[shape::BROW_LOWERER_RIGHT], 1.0);
        assert_eq!(t.shapes[shape::BROW_PINCH_LEFT], 0.0);
    }

    #[test]
    fn lip_frames_use_htcs_table_with_the_stretch_fix() {
        let mut d = LipDataV2::default();
        let w = &mut d.blend_shape_weight;
        w[lip::JAW_OPEN] = 0.8;
        w[lip::MOUTH_APE_SHAPE] = 0.5;
        w[lip::MOUTH_SAD_LEFT] = 0.6;
        w[lip::MOUTH_SAD_RIGHT] = 0.2;
        w[lip::MOUTH_UPPER_UP_RIGHT] = 0.1;
        w[lip::MOUTH_UPPER_OVERTURN] = 0.3;
        w[lip::MOUTH_POUT] = f32::NAN;
        w[50] = 1.0; // unused tail
        let mut t = Tracking::default();
        t.shapes[shape::LIP_PUCKER_UPPER_LEFT] = 0.33;
        let touched = apply_lip(&mut t, &d);
        assert_eq!(
            touched,
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 1.0, "clamped sum");
        assert_eq!(t.shapes[shape::MOUTH_STRETCH_LEFT], 0.6);
        assert_eq!(t.shapes[shape::MOUTH_STRETCH_RIGHT], 0.2);
        assert_eq!(t.shapes[shape::MOUTH_UPPER_UP_RIGHT], 0.0, "clamped");
        assert_eq!(t.shapes[shape::LIP_PUCKER_UPPER_LEFT], 0.33, "NaN kept old");
    }

    #[test]
    fn error_names() {
        assert_eq!(error_name(1023), "device not found");
        assert!(error_name(LIP_NOT_SUPPORT).contains("wireless"));
        assert_eq!(error_name(4242), "error");
    }
}
