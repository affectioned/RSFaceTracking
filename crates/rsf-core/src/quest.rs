//! Meta Quest Pro eye and face tracking, through the three PC paths that
//! carry it: Virtual Desktop, ALVR and Steam Link. Pure parsing; the app
//! owns the shared memory and sockets (`rsf-app/src/quest_io.rs`).
//!
//! All three carry Meta's `XR_FB_face_tracking2` weights (70 shapes,
//! [`fb`] order) and head-relative eye orientations or a gaze point. The
//! output matches what each VRCFaceTracking module produces, so avatars
//! tuned with VRCFaceTracking look the same:
//!
//! - Virtual Desktop: `guygodin/VirtualDesktop.VRCFaceTracking` @1c04992
//!   (module v1.5), MIT, Copyright (c) 2023 guygodin. Its conversion
//!   credits regzo2's Quest OpenXR module; that repo has no licence and
//!   isn't used.
//! - ALVR: `alvr-org/VRCFT-ALVR` @0c4442b, Apache-2.0, for the receiver;
//!   `alvr-org/ALVR` @4401c90 (`server_core/src/tracking/face.rs`), MIT,
//!   for the wire format.
//! - Steam Link: `ykeara/LinkFT` @b043175, MIT, Copyright (c) 2023 ykeara
//!   (`docs/SteamLinkSpec.md`, `OSCHandler.cs`, `SteamLinkVRCFTModule.cs`).
//!
//! The formulas, tables and the shape mapping below are ported from those
//! (MIT / Apache-2.0); no code is copied. Where a module does something
//! odd, we do the same (avatars are tuned to it) and say so.
//!
//! Conventions differ from VRCFaceTracking in two places, both invisible
//! to VRChat: gaze is clamped to ±1 and shapes to 0..1 (VRChat clamps its
//! float parameters to ±1 anyway, and the native blob clamps to 0..1), and
//! non-finite input is ignored instead of passed on. No path carries pupil
//! size; every module fakes 5 mm, we leave 0 ("no pupil data").

use crate::tracking::{shape, Touched, Tracking};

/// `XR_FB_face_tracking2` expression indices (`XR_FACE_EXPRESSION2_*_FB`,
/// `openxr.h`). 0..62 are the same as v1 (`XR_FB_face_tracking`, 63).
pub mod fb {
    pub const COUNT: usize = 70;
    /// v1 count (ALVR's legacy `FaceFb` segment).
    pub const COUNT_V1: usize = 63;

    pub const BROW_LOWERER_L: usize = 0;
    pub const BROW_LOWERER_R: usize = 1;
    pub const CHEEK_PUFF_L: usize = 2;
    pub const CHEEK_PUFF_R: usize = 3;
    pub const CHEEK_RAISER_L: usize = 4;
    pub const CHEEK_RAISER_R: usize = 5;
    pub const CHEEK_SUCK_L: usize = 6;
    pub const CHEEK_SUCK_R: usize = 7;
    pub const CHIN_RAISER_B: usize = 8;
    pub const CHIN_RAISER_T: usize = 9;
    pub const DIMPLER_L: usize = 10;
    pub const DIMPLER_R: usize = 11;
    pub const EYES_CLOSED_L: usize = 12;
    pub const EYES_CLOSED_R: usize = 13;
    pub const EYES_LOOK_DOWN_L: usize = 14;
    pub const EYES_LOOK_DOWN_R: usize = 15;
    pub const EYES_LOOK_LEFT_L: usize = 16;
    pub const EYES_LOOK_LEFT_R: usize = 17;
    pub const EYES_LOOK_RIGHT_L: usize = 18;
    pub const EYES_LOOK_RIGHT_R: usize = 19;
    pub const EYES_LOOK_UP_L: usize = 20;
    pub const EYES_LOOK_UP_R: usize = 21;
    pub const INNER_BROW_RAISER_L: usize = 22;
    pub const INNER_BROW_RAISER_R: usize = 23;
    pub const JAW_DROP: usize = 24;
    pub const JAW_SIDEWAYS_LEFT: usize = 25;
    pub const JAW_SIDEWAYS_RIGHT: usize = 26;
    pub const JAW_THRUST: usize = 27;
    pub const LID_TIGHTENER_L: usize = 28;
    pub const LID_TIGHTENER_R: usize = 29;
    pub const LIP_CORNER_DEPRESSOR_L: usize = 30;
    pub const LIP_CORNER_DEPRESSOR_R: usize = 31;
    pub const LIP_CORNER_PULLER_L: usize = 32;
    pub const LIP_CORNER_PULLER_R: usize = 33;
    pub const LIP_FUNNELER_LB: usize = 34;
    pub const LIP_FUNNELER_LT: usize = 35;
    pub const LIP_FUNNELER_RB: usize = 36;
    pub const LIP_FUNNELER_RT: usize = 37;
    pub const LIP_PRESSOR_L: usize = 38;
    pub const LIP_PRESSOR_R: usize = 39;
    pub const LIP_PUCKER_L: usize = 40;
    pub const LIP_PUCKER_R: usize = 41;
    pub const LIP_STRETCHER_L: usize = 42;
    pub const LIP_STRETCHER_R: usize = 43;
    pub const LIP_SUCK_LB: usize = 44;
    pub const LIP_SUCK_LT: usize = 45;
    pub const LIP_SUCK_RB: usize = 46;
    pub const LIP_SUCK_RT: usize = 47;
    pub const LIP_TIGHTENER_L: usize = 48;
    pub const LIP_TIGHTENER_R: usize = 49;
    pub const LIPS_TOWARD: usize = 50;
    pub const LOWER_LIP_DEPRESSOR_L: usize = 51;
    pub const LOWER_LIP_DEPRESSOR_R: usize = 52;
    pub const MOUTH_LEFT: usize = 53;
    pub const MOUTH_RIGHT: usize = 54;
    pub const NOSE_WRINKLER_L: usize = 55;
    pub const NOSE_WRINKLER_R: usize = 56;
    pub const OUTER_BROW_RAISER_L: usize = 57;
    pub const OUTER_BROW_RAISER_R: usize = 58;
    pub const UPPER_LID_RAISER_L: usize = 59;
    pub const UPPER_LID_RAISER_R: usize = 60;
    pub const UPPER_LIP_RAISER_L: usize = 61;
    pub const UPPER_LIP_RAISER_R: usize = 62;
    pub const TONGUE_TIP_INTERDENTAL: usize = 63;
    pub const TONGUE_TIP_ALVEOLAR: usize = 64;
    pub const TONGUE_FRONT_DORSAL_PALATE: usize = 65;
    pub const TONGUE_MID_DORSAL_PALATE: usize = 66;
    pub const TONGUE_BACK_DORSAL_VELAR: usize = 67;
    pub const TONGUE_OUT: usize = 68;
    pub const TONGUE_RETREAT: usize = 69;

    /// The names Steam Link uses after `/sl/xrfb/facew/` (FB names
    /// without the `XR_FACE_EXPRESSION2_` prefix, CamelCase). The four
    /// unused tongue names (63, 65..67) aren't confirmed on the wire.
    pub const NAMES: [&str; COUNT] = [
        "BrowLowererL",
        "BrowLowererR",
        "CheekPuffL",
        "CheekPuffR",
        "CheekRaiserL",
        "CheekRaiserR",
        "CheekSuckL",
        "CheekSuckR",
        "ChinRaiserB",
        "ChinRaiserT",
        "DimplerL",
        "DimplerR",
        "EyesClosedL",
        "EyesClosedR",
        "EyesLookDownL",
        "EyesLookDownR",
        "EyesLookLeftL",
        "EyesLookLeftR",
        "EyesLookRightL",
        "EyesLookRightR",
        "EyesLookUpL",
        "EyesLookUpR",
        "InnerBrowRaiserL",
        "InnerBrowRaiserR",
        "JawDrop",
        "JawSidewaysLeft",
        "JawSidewaysRight",
        "JawThrust",
        "LidTightenerL",
        "LidTightenerR",
        "LipCornerDepressorL",
        "LipCornerDepressorR",
        "LipCornerPullerL",
        "LipCornerPullerR",
        "LipFunnelerLB",
        "LipFunnelerLT",
        "LipFunnelerRB",
        "LipFunnelerRT",
        "LipPressorL",
        "LipPressorR",
        "LipPuckerL",
        "LipPuckerR",
        "LipStretcherL",
        "LipStretcherR",
        "LipSuckLB",
        "LipSuckLT",
        "LipSuckRB",
        "LipSuckRT",
        "LipTightenerL",
        "LipTightenerR",
        "LipsToward",
        "LowerLipDepressorL",
        "LowerLipDepressorR",
        "MouthLeft",
        "MouthRight",
        "NoseWrinklerL",
        "NoseWrinklerR",
        "OuterBrowRaiserL",
        "OuterBrowRaiserR",
        "UpperLidRaiserL",
        "UpperLidRaiserR",
        "UpperLipRaiserL",
        "UpperLipRaiserR",
        "TongueTipInterdental",
        "TongueTipAlveolar",
        "TongueFrontDorsalPalate",
        "TongueMidDorsalPalate",
        "TongueBackDorsalVelar",
        "TongueOut",
        "TongueRetreat",
    ];

    /// FB weights that drive the eyes (lids, widen, squint).
    pub fn is_eye(i: usize) -> bool {
        matches!(
            i,
            EYES_CLOSED_L
                | EYES_CLOSED_R
                | LID_TIGHTENER_L
                | LID_TIGHTENER_R
                | UPPER_LID_RAISER_L
                | UPPER_LID_RAISER_R
        )
    }
}

// ── Shared conversions ─────────────────────────────────────────────────

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A head-relative eye orientation (OpenXR view space: +x right, +y up,
/// -z forward; quaternion x, y, z, w) to gaze, the way every Quest
/// module does it (VD `Quaternion.Cartesian()`, VRCFT-ALVR
/// `NormalizedGaze`):
///
/// ```text
/// x = asin(2(xz - wy))                      // "pitch" in their code; it's yaw
/// y = atan2(2(yz + wx), ww - xx - yy + zz)  // "yaw" in their code; it's pitch
/// ```
///
/// Looking left by θ (rotation about +y) gives x = -θ; looking up by φ
/// gives y = +φ. VRCFaceTracking quirk kept: the result is in **radians**
/// although VRCFaceTracking treats gaze as a tangent (its `ToYaw()` is
/// `atan(x)`), so 30° reaches avatars as 27.6°. A zero or non-finite
/// quaternion is rejected (the modules would pass NaN on).
pub fn quat_gaze(q: [f32; 4]) -> Option<[f32; 2]> {
    if !q.iter().all(|v| v.is_finite()) {
        return None;
    }
    let m = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if m < 1e-6 {
        return None;
    }
    let [x, y, z, w] = q.map(|v| v / m);
    let gx = (2.0 * (x * z - w * y)).clamp(-1.0, 1.0).asin();
    let gy = (2.0 * (y * z + w * x)).atan2(w * w - x * x - y * y + z * z);
    Some([gx.clamp(-1.0, 1.0), gy.clamp(-1.0, 1.0)])
}

/// Eye openness from FB weights: `1 - clamp(EC + EC·LT, 0, 1)` (VD
/// current, VRCFT-ALVR and LinkFT all agree).
fn openness(closed: f32, tightener: f32) -> f32 {
    1.0 - (closed + closed * tightener).clamp(0.0, 1.0)
}

/// Writes a value if it's finite (non-finite input keeps the old one).
fn put(t: &mut Tracking, i: usize, v: f32) {
    if v.is_finite() {
        t.shapes[i] = v.clamp(0.0, 1.0);
    }
}

/// FB weights to openness, eye shapes and brows (VD's
/// `UpdateEyeExpressions`, the eye half of VRCFT-ALVR's `FbFaceTracking`).
/// `w` must hold at least [`fb::COUNT_V1`] weights.
pub fn fb_eyes(t: &mut Tracking, w: &[f32]) {
    use fb::*;
    let o = |c: usize, l: usize| openness(w[c], w[l]);
    let (lo, ro) = (
        o(EYES_CLOSED_L, LID_TIGHTENER_L),
        o(EYES_CLOSED_R, LID_TIGHTENER_R),
    );
    if lo.is_finite() {
        t.left.openness = lo;
    }
    if ro.is_finite() {
        t.right.openness = ro;
    }
    for (to, from) in [
        (shape::EYE_WIDE_LEFT, UPPER_LID_RAISER_L),
        (shape::EYE_WIDE_RIGHT, UPPER_LID_RAISER_R),
        (shape::EYE_SQUINT_LEFT, LID_TIGHTENER_L),
        (shape::EYE_SQUINT_RIGHT, LID_TIGHTENER_R),
    ] {
        put(t, to, w[from]);
    }
    fb_brows(t, w);
}

/// FB weights to the brows (part of [`fb_eyes`]).
pub fn fb_brows(t: &mut Tracking, w: &[f32]) {
    use fb::*;
    for (to, from) in [
        (shape::BROW_INNER_UP_LEFT, INNER_BROW_RAISER_L),
        (shape::BROW_INNER_UP_RIGHT, INNER_BROW_RAISER_R),
        (shape::BROW_OUTER_UP_LEFT, OUTER_BROW_RAISER_L),
        (shape::BROW_OUTER_UP_RIGHT, OUTER_BROW_RAISER_R),
        (shape::BROW_PINCH_LEFT, BROW_LOWERER_L),
        (shape::BROW_LOWERER_LEFT, BROW_LOWERER_L),
        (shape::BROW_PINCH_RIGHT, BROW_LOWERER_R),
        (shape::BROW_LOWERER_RIGHT, BROW_LOWERER_R),
    ] {
        put(t, to, w[from]);
    }
}

/// FB weights to the lower face (VD's `UpdateMouthExpressions` without
/// the tongue; identical in VRCFT-ALVR). `w` must hold at least
/// [`fb::COUNT_V1`] weights.
pub fn fb_mouth(t: &mut Tracking, w: &[f32]) {
    use fb::*;
    for (to, from) in [
        (shape::JAW_OPEN, JAW_DROP),
        (shape::JAW_LEFT, JAW_SIDEWAYS_LEFT),
        (shape::JAW_RIGHT, JAW_SIDEWAYS_RIGHT),
        (shape::JAW_FORWARD, JAW_THRUST),
        (shape::MOUTH_CLOSED, LIPS_TOWARD),
        (shape::MOUTH_UPPER_LEFT, MOUTH_LEFT),
        (shape::MOUTH_LOWER_LEFT, MOUTH_LEFT),
        (shape::MOUTH_UPPER_RIGHT, MOUTH_RIGHT),
        (shape::MOUTH_LOWER_RIGHT, MOUTH_RIGHT),
        // Slant is baked into the corner puller (the modules' comment).
        (shape::MOUTH_CORNER_PULL_LEFT, LIP_CORNER_PULLER_L),
        (shape::MOUTH_CORNER_SLANT_LEFT, LIP_CORNER_PULLER_L),
        (shape::MOUTH_CORNER_PULL_RIGHT, LIP_CORNER_PULLER_R),
        (shape::MOUTH_CORNER_SLANT_RIGHT, LIP_CORNER_PULLER_R),
        (shape::MOUTH_FROWN_LEFT, LIP_CORNER_DEPRESSOR_L),
        (shape::MOUTH_FROWN_RIGHT, LIP_CORNER_DEPRESSOR_R),
        (shape::MOUTH_LOWER_DOWN_LEFT, LOWER_LIP_DEPRESSOR_L),
        (shape::MOUTH_LOWER_DOWN_RIGHT, LOWER_LIP_DEPRESSOR_R),
        (shape::MOUTH_RAISER_UPPER, CHIN_RAISER_T),
        (shape::MOUTH_RAISER_LOWER, CHIN_RAISER_B),
        (shape::MOUTH_DIMPLE_LEFT, DIMPLER_L),
        (shape::MOUTH_DIMPLE_RIGHT, DIMPLER_R),
        (shape::MOUTH_TIGHTENER_LEFT, LIP_TIGHTENER_L),
        (shape::MOUTH_TIGHTENER_RIGHT, LIP_TIGHTENER_R),
        (shape::MOUTH_PRESS_LEFT, LIP_PRESSOR_L),
        (shape::MOUTH_PRESS_RIGHT, LIP_PRESSOR_R),
        (shape::MOUTH_STRETCH_LEFT, LIP_STRETCHER_L),
        (shape::MOUTH_STRETCH_RIGHT, LIP_STRETCHER_R),
        (shape::LIP_PUCKER_UPPER_LEFT, LIP_PUCKER_L),
        (shape::LIP_PUCKER_LOWER_LEFT, LIP_PUCKER_L),
        (shape::LIP_PUCKER_UPPER_RIGHT, LIP_PUCKER_R),
        (shape::LIP_PUCKER_LOWER_RIGHT, LIP_PUCKER_R),
        (shape::LIP_FUNNEL_UPPER_LEFT, LIP_FUNNELER_LT),
        (shape::LIP_FUNNEL_UPPER_RIGHT, LIP_FUNNELER_RT),
        (shape::LIP_FUNNEL_LOWER_LEFT, LIP_FUNNELER_LB),
        (shape::LIP_FUNNEL_LOWER_RIGHT, LIP_FUNNELER_RB),
        (shape::LIP_SUCK_LOWER_LEFT, LIP_SUCK_LB),
        (shape::LIP_SUCK_LOWER_RIGHT, LIP_SUCK_RB),
        (shape::CHEEK_PUFF_LEFT, CHEEK_PUFF_L),
        (shape::CHEEK_PUFF_RIGHT, CHEEK_PUFF_R),
        (shape::CHEEK_SUCK_LEFT, CHEEK_SUCK_L),
        (shape::CHEEK_SUCK_RIGHT, CHEEK_SUCK_R),
        (shape::CHEEK_SQUINT_LEFT, CHEEK_RAISER_L),
        (shape::CHEEK_SQUINT_RIGHT, CHEEK_RAISER_R),
        (shape::NOSE_SNEER_LEFT, NOSE_WRINKLER_L),
        (shape::NOSE_SNEER_RIGHT, NOSE_WRINKLER_R),
    ] {
        put(t, to, w[from]);
    }
    // "Workaround for upper lip up weird tracking quirk": the nose
    // wrinkler is taken back out of the upper lip raiser.
    let up_l = (w[UPPER_LIP_RAISER_L] - w[NOSE_WRINKLER_L]).max(0.0);
    let up_r = (w[UPPER_LIP_RAISER_R] - w[NOSE_WRINKLER_R]).max(0.0);
    put(t, shape::MOUTH_UPPER_UP_LEFT, up_l);
    put(t, shape::MOUTH_UPPER_DEEPEN_LEFT, up_l);
    put(t, shape::MOUTH_UPPER_UP_RIGHT, up_r);
    put(t, shape::MOUTH_UPPER_DEEPEN_RIGHT, up_r);
    // The upper lip can't be sucked in while it's raised.
    put(
        t,
        shape::LIP_SUCK_UPPER_LEFT,
        lip_suck(w[UPPER_LIP_RAISER_L], w[LIP_SUCK_LT]),
    );
    put(
        t,
        shape::LIP_SUCK_UPPER_RIGHT,
        lip_suck(w[UPPER_LIP_RAISER_R], w[LIP_SUCK_RT]),
    );
}

/// `min(1 - raiser^(1/6), suck)`. A negative raiser would be NaN in the
/// modules; it counts as 0 here.
fn lip_suck(raiser: f32, suck: f32) -> f32 {
    (1.0 - raiser.max(0.0).powf(1.0 / 6.0)).min(suck)
}

// ── Virtual Desktop ────────────────────────────────────────────────────

/// Virtual Desktop Streamer (1.30+) shared memory.
///
/// Mapping `VirtualDesktop.BodyState` (session-local) and auto/manual
/// reset (unconfirmed) event `VirtualDesktop.BodyStateEvent`, signalled
/// per update. No lock or sequence counter. The struct is VD's C#
/// `FaceState` (sequential, natural alignment, bools as 1 byte), a
/// flattened `XrFaceExpressionWeights2FB` + `XrEyeGazesFB`. Little-endian:
///
/// | offset | size | type     | field                                    |
/// |--------|------|----------|------------------------------------------|
/// | 0      | 1    | u8       | face flags: bit0 face valid, bit1 tongue in VD's own 63..67 scheme |
/// | 1      | 1    | u8       | eye-following blendshapes valid          |
/// | 2      | 2    | -        | padding                                  |
/// | 4      | 280  | f32 × 70 | FB v2 weights ([`fb`] order)             |
/// | 284    | 8    | f32 × 2  | confidences: lower, upper face (unused)  |
/// | 292    | 1    | u8       | left eye valid                           |
/// | 293    | 1    | u8       | right eye valid                          |
/// | 294    | 2    | -        | padding                                  |
/// | 296    | 16   | f32 × 4  | left eye orientation x, y, z, w          |
/// | 312    | 12   | f32 × 3  | left eye position (unused)               |
/// | 324    | 16   | f32 × 4  | right eye orientation                    |
/// | 340    | 12   | f32 × 3  | right eye position (unused)              |
/// | 352    | 4    | f32      | left eye confidence (unused)             |
/// | 356    | 4    | f32      | right eye confidence (unused)            |
///
/// Offsets verified by the research against .NET `Marshal.OffsetOf`.
/// Whether the mapping is larger than 360 bytes (body data after it) is
/// unconfirmed; only the first 360 are read. The eye pose space is taken
/// as head-relative (the module's maths only works that way; VD is closed).
pub mod vd {
    use super::*;

    pub const MAP_NAME: &str = "VirtualDesktop.BodyState";
    pub const EVENT_NAME: &str = "VirtualDesktop.BodyStateEvent";
    pub const LEN: usize = 360;

    pub const FLAGS: usize = 0;
    pub const EYE_SHAPES_VALID: usize = 1;
    pub const WEIGHTS: usize = 4;
    pub const CONFIDENCES: usize = 284;
    pub const LEFT_VALID: usize = 292;
    pub const RIGHT_VALID: usize = 293;
    pub const LEFT_ORIENTATION: usize = 296;
    pub const RIGHT_ORIENTATION: usize = 324;

    pub const FACE_VALID: u8 = 0b01;
    pub const ALT_TONGUE: u8 = 0b10;

    fn quat(b: &[u8], at: usize) -> Option<[f32; 4]> {
        Some([
            f32_at(b, at)?,
            f32_at(b, at + 4)?,
            f32_at(b, at + 8)?,
            f32_at(b, at + 12)?,
        ])
    }

    /// Is anything in the snapshot valid? (VD's "tracking active" test;
    /// all false means "Forward tracking data to PC" is off or no VR app
    /// is running.)
    pub fn tracking_active(b: &[u8]) -> bool {
        b.len() >= LEN
            && (b[LEFT_VALID] != 0
                || b[RIGHT_VALID] != 0
                || b[EYE_SHAPES_VALID] != 0
                || b[FLAGS] & FACE_VALID != 0)
    }

    /// Apply one 360-byte snapshot (a private copy, not the live view).
    /// Shorter input is rejected; longer input is fine (bytes past 360
    /// are ignored).
    pub fn apply(t: &mut Tracking, b: &[u8]) -> Touched {
        let mut out = Touched::default();
        if b.len() < LEN {
            return out;
        }
        let mut w = [0f32; fb::COUNT];
        for (i, v) in w.iter_mut().enumerate() {
            *v = f32_at(b, WEIGHTS + 4 * i).unwrap_or(0.0);
        }
        let flags = b[FLAGS];

        // VD's test is `_eyeAvailable && L || R` (precedence slip; same
        // result for us). Either eye valid updates both eyes from their
        // own poses, as VD does.
        if b[LEFT_VALID] != 0 || b[RIGHT_VALID] != 0 {
            let l = quat(b, LEFT_ORIENTATION).and_then(quat_gaze);
            let r = quat(b, RIGHT_ORIENTATION).and_then(quat_gaze);
            if let Some(g) = l {
                t.left.gaze = g;
            }
            if let Some(g) = r {
                t.right.gaze = g;
            }
            out.eyes |= l.is_some() || r.is_some();
        }
        // Lids, widen / squint and brows ride on the eye-following flag
        // (since VD 4845b58 openness doesn't depend on gaze validity).
        if b[EYE_SHAPES_VALID] != 0 {
            fb_eyes(t, &w);
            out.eyes = true;
            out.face = true; // brows
        }
        if flags & FACE_VALID != 0 {
            fb_mouth(t, &w);
            if flags & ALT_TONGUE != 0 {
                // VD reuses FB slots 63..67 for its own tongue set
                // (non-Meta headsets, unconfirmed which).
                put(t, shape::TONGUE_OUT, w[63]);
                put(t, shape::TONGUE_LEFT, w[64]);
                put(t, shape::TONGUE_RIGHT, w[65]);
                put(t, shape::TONGUE_UP, w[66]);
                put(t, shape::TONGUE_DOWN, w[67]);
            } else {
                put(t, shape::TONGUE_OUT, w[fb::TONGUE_OUT]);
                put(t, shape::TONGUE_CURL_UP, w[fb::TONGUE_TIP_ALVEOLAR]);
            }
            out.face = true;
        }
        out
    }
}

// ── ALVR ───────────────────────────────────────────────────────────────

/// ALVR's "VRCFaceTracking" face-tracking sink.
///
/// ALVR (`server_core/src/tracking/face.rs`) sends one UDP datagram per
/// tracking update from 127.0.0.1:9942 to 127.0.0.1:[`PORT`]. Not OSC: a
/// run of segments, each an 8-byte ASCII tag then that tag's fixed number
/// of little-endian f32. No header, length or version; an empty datagram
/// means "no face data this update".
///
/// | tag        | floats | content                                    |
/// |------------|--------|--------------------------------------------|
/// | `EyesQuat` | 8      | left quat x,y,z,w, right quat x,y,z,w (view space) |
/// | `CombQuat` | 4      | combined gaze quat (only without `EyesQuat`) |
/// | `Face2Fb\0`| 70     | FB v2 weights (Quest Pro)                  |
/// | `FaceFb\0\0`| 63    | FB v1 weights (no longer sent; accepted)   |
/// | `FacePico` | 52     | Pico / ByteDance facial simulation (ARKit-like) |
/// | `EyesHtc\0`| 14     | XR_HTC eye expressions                     |
/// | `LipHtc\0\0`| 37    | XR_HTC lip expressions                     |
///
/// Conversions follow VRCFT-ALVR (Apache-2.0). Its receiver doesn't skip
/// unknown tags (the rest is misparsed); we stop at the first unknown or
/// truncated segment and keep what came before.
pub mod alvr {
    use super::*;

    /// 0xA1F7, fixed in ALVR.
    pub const PORT: u16 = 41463;

    const TAG: usize = 8;

    /// Pico facial simulation indices (VRCFT-ALVR `FacePico`). ALVR sends
    /// the first 52; VRCFT-ALVR's enum goes on to 72 visemes and reads 72
    /// floats, which only works because the segment comes last (it reads
    /// past the end into stale bytes). Visemes aren't used.
    mod pico {
        pub const COUNT: usize = 52;
        pub const NOSE_SNEER_L: usize = 1;
        pub const BROW_INNER_UP: usize = 3;
        pub const BROW_DOWN_R: usize = 4;
        pub const MOUTH_CLOSE: usize = 5;
        pub const MOUTH_LOWER_DOWN_R: usize = 6;
        pub const JAW_OPEN: usize = 7;
        pub const MOUTH_UPPER_UP_R: usize = 8;
        pub const MOUTH_SHRUG_UPPER: usize = 9;
        pub const MOUTH_FUNNEL: usize = 10;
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
        pub const JAW_LEFT: usize = 32;
        pub const MOUTH_STRETCH_L: usize = 33;
        pub const MOUTH_PUCKER: usize = 34;
        pub const BROW_OUTER_UP_R: usize = 36;
        pub const CHEEK_SQUINT_R: usize = 37;
        pub const EYE_BLINK_R: usize = 38;
        pub const MOUTH_UPPER_UP_L: usize = 39;
        pub const MOUTH_FROWN_R: usize = 40;
        pub const EYE_SQUINT_R: usize = 41;
        pub const MOUTH_STRETCH_R: usize = 42;
        pub const CHEEK_PUFF: usize = 43;
        pub const EYE_WIDE_R: usize = 46;
        pub const EYE_WIDE_L: usize = 47;
        pub const MOUTH_RIGHT: usize = 48;
        pub const MOUTH_DIMPLE_L: usize = 49;
        pub const MOUTH_LOWER_DOWN_L: usize = 50;
        pub const TONGUE_OUT: usize = 51;
    }

    fn segment_len(tag: &[u8]) -> Option<usize> {
        Some(match tag {
            b"EyesQuat" => 8,
            b"CombQuat" => 4,
            b"Face2Fb\0" => fb::COUNT,
            b"FaceFb\0\0" => fb::COUNT_V1,
            b"FacePico" => pico::COUNT,
            b"EyesHtc\0" => 14,
            b"LipHtc\0\0" => 37,
            _ => return None,
        })
    }

    /// Apply one datagram.
    pub fn apply(t: &mut Tracking, d: &[u8]) -> Touched {
        let mut out = Touched::default();
        let mut at = 0;
        while d.len() - at >= TAG {
            let tag = &d[at..at + TAG];
            let Some(n) = segment_len(tag) else {
                break; // unknown tag: can't know its length
            };
            let body = at + TAG;
            if d.len() - body < 4 * n {
                break; // truncated
            }
            let v: Vec<f32> = (0..n)
                .map(|i| f32_at(d, body + 4 * i).unwrap_or(0.0))
                .collect();
            at = body + 4 * n;
            match tag {
                b"EyesQuat" => {
                    let l = quat_gaze([v[0], v[1], v[2], v[3]]);
                    let r = quat_gaze([v[4], v[5], v[6], v[7]]);
                    if let Some(g) = l {
                        t.left.gaze = g;
                    }
                    if let Some(g) = r {
                        t.right.gaze = g;
                    }
                    out.eyes |= l.is_some() || r.is_some();
                }
                b"CombQuat" => {
                    if let Some(g) = quat_gaze([v[0], v[1], v[2], v[3]]) {
                        t.left.gaze = g;
                        t.right.gaze = g;
                        out.eyes = true;
                    }
                }
                b"Face2Fb\0" | b"FaceFb\0\0" => {
                    fb_eyes(t, &v);
                    fb_mouth(t, &v);
                    if n == fb::COUNT {
                        // VRCFT-ALVR: only TongueOut (no TongueCurlUp,
                        // unlike VD).
                        put(t, shape::TONGUE_OUT, v[fb::TONGUE_OUT]);
                    }
                    out.eyes = true;
                    out.face = true;
                }
                b"FacePico" => {
                    apply_pico(t, &v);
                    out.eyes = true;
                    out.face = true;
                }
                b"EyesHtc\0" => {
                    apply_htc_eyes(t, &v);
                    out.eyes = true;
                    out.face = true; // brows
                }
                _ => {
                    apply_htc_lips(t, &v);
                    out.face = true;
                }
            }
        }
        out
    }

    fn set_openness(t: &mut Tracking, l: f32, r: f32) {
        if l.is_finite() {
            t.left.openness = l;
        }
        if r.is_finite() {
            t.right.openness = r;
        }
    }

    /// VRCFT-ALVR `PicoFaceTracking.SetFacePicoParams`.
    fn apply_pico(t: &mut Tracking, p: &[f32]) {
        use pico::*;
        set_openness(
            t,
            openness(p[EYE_BLINK_L], p[EYE_SQUINT_L]),
            openness(p[EYE_BLINK_R], p[EYE_SQUINT_R]),
        );
        for (to, from) in [
            (shape::EYE_SQUINT_RIGHT, EYE_SQUINT_R),
            (shape::EYE_SQUINT_LEFT, EYE_SQUINT_L),
            (shape::EYE_WIDE_RIGHT, EYE_WIDE_R),
            (shape::EYE_WIDE_LEFT, EYE_WIDE_L),
            (shape::BROW_PINCH_RIGHT, BROW_DOWN_R),
            (shape::BROW_PINCH_LEFT, BROW_DOWN_L),
            (shape::BROW_LOWERER_RIGHT, BROW_DOWN_R),
            (shape::BROW_LOWERER_LEFT, BROW_DOWN_L),
            (shape::BROW_INNER_UP_RIGHT, BROW_INNER_UP),
            (shape::BROW_INNER_UP_LEFT, BROW_INNER_UP),
            (shape::BROW_OUTER_UP_RIGHT, BROW_OUTER_UP_R),
            (shape::BROW_OUTER_UP_LEFT, BROW_OUTER_UP_L),
            (shape::CHEEK_SQUINT_RIGHT, CHEEK_SQUINT_R),
            (shape::CHEEK_SQUINT_LEFT, CHEEK_SQUINT_L),
            (shape::CHEEK_PUFF_RIGHT, CHEEK_PUFF),
            (shape::CHEEK_PUFF_LEFT, CHEEK_PUFF),
            (shape::JAW_OPEN, JAW_OPEN),
            (shape::JAW_RIGHT, JAW_RIGHT),
            (shape::JAW_LEFT, JAW_LEFT),
            (shape::JAW_FORWARD, JAW_FORWARD),
            (shape::MOUTH_CLOSED, MOUTH_CLOSE),
            (shape::LIP_SUCK_UPPER_RIGHT, MOUTH_ROLL_UPPER),
            (shape::LIP_SUCK_UPPER_LEFT, MOUTH_ROLL_UPPER),
            (shape::LIP_SUCK_LOWER_RIGHT, MOUTH_ROLL_LOWER),
            (shape::LIP_SUCK_LOWER_LEFT, MOUTH_ROLL_LOWER),
            (shape::LIP_FUNNEL_UPPER_RIGHT, MOUTH_FUNNEL),
            (shape::LIP_FUNNEL_UPPER_LEFT, MOUTH_FUNNEL),
            (shape::LIP_FUNNEL_LOWER_RIGHT, MOUTH_FUNNEL),
            (shape::LIP_FUNNEL_LOWER_LEFT, MOUTH_FUNNEL),
            (shape::LIP_PUCKER_UPPER_RIGHT, MOUTH_PUCKER),
            (shape::LIP_PUCKER_UPPER_LEFT, MOUTH_PUCKER),
            (shape::LIP_PUCKER_LOWER_RIGHT, MOUTH_PUCKER),
            (shape::LIP_PUCKER_LOWER_LEFT, MOUTH_PUCKER),
            (shape::NOSE_SNEER_RIGHT, NOSE_SNEER_R),
            (shape::NOSE_SNEER_LEFT, NOSE_SNEER_L),
            (shape::MOUTH_LOWER_DOWN_RIGHT, MOUTH_LOWER_DOWN_R),
            (shape::MOUTH_LOWER_DOWN_LEFT, MOUTH_LOWER_DOWN_L),
            (shape::MOUTH_UPPER_RIGHT, MOUTH_RIGHT),
            (shape::MOUTH_UPPER_LEFT, MOUTH_LEFT),
            (shape::MOUTH_LOWER_RIGHT, MOUTH_RIGHT),
            (shape::MOUTH_LOWER_LEFT, MOUTH_LEFT),
            (shape::MOUTH_CORNER_PULL_RIGHT, MOUTH_SMILE_R),
            (shape::MOUTH_CORNER_PULL_LEFT, MOUTH_SMILE_L),
            (shape::MOUTH_CORNER_SLANT_RIGHT, MOUTH_SMILE_R),
            (shape::MOUTH_CORNER_SLANT_LEFT, MOUTH_SMILE_L),
            (shape::MOUTH_FROWN_RIGHT, MOUTH_FROWN_R),
            (shape::MOUTH_FROWN_LEFT, MOUTH_FROWN_L),
            (shape::MOUTH_STRETCH_RIGHT, MOUTH_STRETCH_R),
            (shape::MOUTH_STRETCH_LEFT, MOUTH_STRETCH_L),
            (shape::MOUTH_DIMPLE_RIGHT, MOUTH_DIMPLE_R),
            (shape::MOUTH_DIMPLE_LEFT, MOUTH_DIMPLE_L),
            (shape::MOUTH_RAISER_UPPER, MOUTH_SHRUG_UPPER),
            (shape::MOUTH_RAISER_LOWER, MOUTH_SHRUG_LOWER),
            (shape::MOUTH_PRESS_RIGHT, MOUTH_PRESS_R),
            (shape::MOUTH_PRESS_LEFT, MOUTH_PRESS_L),
            (shape::TONGUE_OUT, TONGUE_OUT),
        ] {
            put(t, to, p[from]);
        }
        let up_r = (p[MOUTH_UPPER_UP_R] - p[NOSE_SNEER_R]).max(0.0);
        let up_l = (p[MOUTH_UPPER_UP_L] - p[NOSE_SNEER_L]).max(0.0);
        put(t, shape::MOUTH_UPPER_UP_RIGHT, up_r);
        put(t, shape::MOUTH_UPPER_DEEPEN_RIGHT, up_r);
        put(t, shape::MOUTH_UPPER_UP_LEFT, up_l);
        put(t, shape::MOUTH_UPPER_DEEPEN_LEFT, up_l);
    }

    /// VRCFT-ALVR `HtcFaceTracking.SetEyesHtcParams`. Gaze comes from
    /// the look weights here (no quaternion on these headsets): the
    /// difference of two 0..1 weights, not an angle.
    fn apply_htc_eyes(t: &mut Tracking, p: &[f32]) {
        const LEFT_BLINK: usize = 0;
        const LEFT_WIDE: usize = 1;
        const RIGHT_BLINK: usize = 2;
        const RIGHT_WIDE: usize = 3;
        const LEFT_SQUEEZE: usize = 4;
        const RIGHT_SQUEEZE: usize = 5;
        const LEFT_DOWN: usize = 6;
        const RIGHT_DOWN: usize = 7;
        const LEFT_OUT: usize = 8;
        const RIGHT_IN: usize = 9;
        const LEFT_IN: usize = 10;
        const RIGHT_OUT: usize = 11;
        const LEFT_UP: usize = 12;
        const RIGHT_UP: usize = 13;
        set_openness(
            t,
            openness(p[LEFT_BLINK], p[LEFT_SQUEEZE]),
            openness(p[RIGHT_BLINK], p[RIGHT_SQUEEZE]),
        );
        let g = |x: f32, y: f32| {
            (x.is_finite() && y.is_finite()).then(|| [x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)])
        };
        if let Some(r) = g(p[RIGHT_OUT] - p[RIGHT_IN], p[RIGHT_UP] - p[RIGHT_DOWN]) {
            t.right.gaze = r;
        }
        if let Some(l) = g(p[LEFT_IN] - p[LEFT_OUT], p[LEFT_UP] - p[LEFT_DOWN]) {
            t.left.gaze = l;
        }
        for (to, from) in [
            (shape::EYE_WIDE_LEFT, LEFT_WIDE),
            (shape::EYE_WIDE_RIGHT, RIGHT_WIDE),
            (shape::EYE_SQUINT_LEFT, LEFT_SQUEEZE),
            (shape::EYE_SQUINT_RIGHT, RIGHT_SQUEEZE),
            (shape::BROW_INNER_UP_LEFT, LEFT_WIDE),
            (shape::BROW_OUTER_UP_LEFT, LEFT_WIDE),
            (shape::BROW_INNER_UP_RIGHT, RIGHT_WIDE),
            (shape::BROW_OUTER_UP_RIGHT, RIGHT_WIDE),
            (shape::BROW_PINCH_LEFT, LEFT_SQUEEZE),
            (shape::BROW_LOWERER_LEFT, LEFT_SQUEEZE),
            (shape::BROW_PINCH_RIGHT, RIGHT_SQUEEZE),
            (shape::BROW_LOWERER_RIGHT, RIGHT_SQUEEZE),
        ] {
            put(t, to, p[from]);
        }
    }

    /// VRCFT-ALVR `HtcFaceTracking.SetLipHtcParams`. Several of its sums
    /// and differences leave 0..1 (VRCFaceTracking passes them on); they
    /// are clamped here.
    fn apply_htc_lips(t: &mut Tracking, p: &[f32]) {
        const JAW_RIGHT: usize = 0;
        const JAW_LEFT: usize = 1;
        const JAW_FORWARD: usize = 2;
        const JAW_OPEN: usize = 3;
        const MOUTH_APE: usize = 4;
        const MOUTH_UPPER_RIGHT: usize = 5;
        const MOUTH_UPPER_LEFT: usize = 6;
        const MOUTH_LOWER_RIGHT: usize = 7;
        const MOUTH_LOWER_LEFT: usize = 8;
        const MOUTH_UPPER_OVERTURN: usize = 9;
        const MOUTH_LOWER_OVERTURN: usize = 10;
        const MOUTH_POUT: usize = 11;
        const MOUTH_SMILE_RIGHT: usize = 12;
        const MOUTH_SMILE_LEFT: usize = 13;
        const MOUTH_SAD_RIGHT: usize = 14;
        const MOUTH_SAD_LEFT: usize = 15;
        const CHEEK_PUFF_RIGHT: usize = 16;
        const CHEEK_PUFF_LEFT: usize = 17;
        const CHEEK_SUCK: usize = 18;
        const MOUTH_UPPER_INSIDE: usize = 23;
        const MOUTH_LOWER_INSIDE: usize = 24;
        const MOUTH_LOWER_OVERLAY: usize = 25;
        const TONGUE_LONG1: usize = 26;
        const TONGUE_LEFT: usize = 27;
        const TONGUE_RIGHT: usize = 28;
        const TONGUE_UP: usize = 29;
        const TONGUE_DOWN: usize = 30;
        const TONGUE_ROLL: usize = 31;
        const TONGUE_LONG2: usize = 32;
        let upper_r = p[MOUTH_UPPER_RIGHT] - p[MOUTH_UPPER_OVERTURN];
        let upper_l = p[MOUTH_UPPER_LEFT] - p[MOUTH_UPPER_OVERTURN];
        for (to, v) in [
            (shape::JAW_OPEN, p[JAW_OPEN] + p[MOUTH_APE]),
            (shape::JAW_LEFT, p[JAW_LEFT]),
            (shape::JAW_RIGHT, p[JAW_RIGHT]),
            (shape::JAW_FORWARD, p[JAW_FORWARD]),
            (shape::MOUTH_CLOSED, p[MOUTH_APE]),
            (shape::MOUTH_UPPER_UP_RIGHT, upper_r),
            (shape::MOUTH_UPPER_DEEPEN_RIGHT, upper_r),
            (shape::MOUTH_UPPER_UP_LEFT, upper_l),
            (shape::MOUTH_UPPER_DEEPEN_LEFT, upper_l),
            (
                shape::MOUTH_LOWER_DOWN_LEFT,
                p[MOUTH_LOWER_LEFT] - p[MOUTH_LOWER_OVERTURN],
            ),
            (
                shape::MOUTH_LOWER_DOWN_RIGHT,
                p[MOUTH_LOWER_RIGHT] - p[MOUTH_LOWER_OVERTURN],
            ),
            (shape::LIP_PUCKER_UPPER_LEFT, p[MOUTH_POUT]),
            (shape::LIP_PUCKER_LOWER_LEFT, p[MOUTH_POUT]),
            (shape::LIP_PUCKER_UPPER_RIGHT, p[MOUTH_POUT]),
            (shape::LIP_PUCKER_LOWER_RIGHT, p[MOUTH_POUT]),
            // All four funnels from the upper overturn (VRCFT-ALVR does
            // this; the lower overturn only feeds MouthLowerDown).
            (shape::LIP_FUNNEL_UPPER_LEFT, p[MOUTH_UPPER_OVERTURN]),
            (shape::LIP_FUNNEL_UPPER_RIGHT, p[MOUTH_UPPER_OVERTURN]),
            (shape::LIP_FUNNEL_LOWER_LEFT, p[MOUTH_UPPER_OVERTURN]),
            (shape::LIP_FUNNEL_LOWER_RIGHT, p[MOUTH_UPPER_OVERTURN]),
            (shape::LIP_SUCK_UPPER_LEFT, p[MOUTH_UPPER_INSIDE]),
            (shape::LIP_SUCK_UPPER_RIGHT, p[MOUTH_UPPER_INSIDE]),
            (shape::LIP_SUCK_LOWER_LEFT, p[MOUTH_LOWER_INSIDE]),
            (shape::LIP_SUCK_LOWER_RIGHT, p[MOUTH_LOWER_INSIDE]),
            (shape::MOUTH_UPPER_LEFT, p[MOUTH_UPPER_LEFT]),
            (shape::MOUTH_UPPER_RIGHT, p[MOUTH_UPPER_RIGHT]),
            (shape::MOUTH_LOWER_LEFT, p[MOUTH_LOWER_LEFT]),
            (shape::MOUTH_LOWER_RIGHT, p[MOUTH_LOWER_RIGHT]),
            (shape::MOUTH_CORNER_PULL_LEFT, p[MOUTH_SMILE_LEFT]),
            (shape::MOUTH_CORNER_PULL_RIGHT, p[MOUTH_SMILE_RIGHT]),
            (shape::MOUTH_CORNER_SLANT_LEFT, p[MOUTH_SMILE_LEFT]),
            (shape::MOUTH_CORNER_SLANT_RIGHT, p[MOUTH_SMILE_RIGHT]),
            (shape::MOUTH_FROWN_LEFT, p[MOUTH_SAD_LEFT]),
            (shape::MOUTH_FROWN_RIGHT, p[MOUTH_SAD_RIGHT]),
            (
                shape::MOUTH_RAISER_UPPER,
                p[MOUTH_LOWER_OVERLAY] - p[MOUTH_UPPER_INSIDE],
            ),
            (shape::MOUTH_RAISER_LOWER, p[MOUTH_LOWER_OVERLAY]),
            (shape::CHEEK_PUFF_LEFT, p[CHEEK_PUFF_LEFT]),
            (shape::CHEEK_PUFF_RIGHT, p[CHEEK_PUFF_RIGHT]),
            (shape::CHEEK_SUCK_LEFT, p[CHEEK_SUCK]),
            (shape::CHEEK_SUCK_RIGHT, p[CHEEK_SUCK]),
            (shape::TONGUE_OUT, (p[TONGUE_LONG1] + p[TONGUE_LONG2]) / 2.0),
            (shape::TONGUE_UP, p[TONGUE_UP]),
            (shape::TONGUE_DOWN, p[TONGUE_DOWN]),
            (shape::TONGUE_LEFT, p[TONGUE_LEFT]),
            (shape::TONGUE_RIGHT, p[TONGUE_RIGHT]),
            (shape::TONGUE_ROLL, p[TONGUE_ROLL]),
            // "Emulated" shapes.
            (shape::CHEEK_SQUINT_LEFT, p[MOUTH_SMILE_LEFT]),
            (shape::CHEEK_SQUINT_RIGHT, p[MOUTH_SMILE_RIGHT]),
            (shape::MOUTH_DIMPLE_LEFT, p[MOUTH_SMILE_LEFT]),
            (shape::MOUTH_DIMPLE_RIGHT, p[MOUTH_SMILE_RIGHT]),
            // VRCFT-ALVR quirk kept: both stretches follow the *right*
            // sad shape.
            (shape::MOUTH_STRETCH_LEFT, p[MOUTH_SAD_RIGHT]),
            (shape::MOUTH_STRETCH_RIGHT, p[MOUTH_SAD_RIGHT]),
        ] {
            put(t, to, v);
        }
    }
}

// ── Steam Link ─────────────────────────────────────────────────────────

/// Steam Link's face and eye OSC (Quest Pro; "EXPERIMENTAL and may change
/// without notice" per LinkFT's reverse-engineered spec).
///
/// In the headset, Steam Link's settings: enable OSC, share eye tracking
/// data, share face tracking data, and an OSC output port (LinkFT uses
/// [`PORT`] on 127.0.0.1). Bundles of single-float messages:
///
/// - `/sl/xrfb/facew/<FBName>`: one FB v2 weight, names as [`fb::NAMES`]
/// - `/sl/xrfb/facec/LowerFace`, `/sl/xrfb/facec/UpperFace`: confidences
///   (unused, like LinkFT)
/// - `/sl/eyeTrackedGazePoint`: 3 floats, the point looked at (head
///   space, -z forward); one gaze for both eyes
/// - also VRChat-style `/avatar/parameters/LeftEyeX` …, `/tracking/eye/…`:
///   ignored, as LinkFT does
///
/// Messages are split over several bundles, so this keeps the latest
/// raw values and recomputes from them, like LinkFT's 10 ms update.
pub mod steamlink {
    use super::*;
    use rsf_osc::Message;

    /// LinkFT's default (`DEFAULT_PORT = 9015`).
    pub const PORT: u16 = 9015;

    const FACE: &str = "/sl/xrfb/facew/";
    const GAZE: &str = "/sl/eyeTrackedGazePoint";

    #[derive(Clone, Debug, Default)]
    pub struct SteamLink {
        w: Vec<f32>,
        gaze: Option<[f32; 2]>,
    }

    impl SteamLink {
        pub fn new() -> SteamLink {
            SteamLink {
                w: vec![0.0; fb::COUNT],
                gaze: None,
            }
        }

        /// Apply a batch of messages (one datagram, bundles unpacked).
        /// Only the eye or face group a message belongs to is rewritten.
        pub fn apply(&mut self, t: &mut Tracking, msgs: &[Message]) -> Touched {
            if self.w.len() != fb::COUNT {
                self.w = vec![0.0; fb::COUNT];
            }
            let mut out = Touched::default();
            for m in msgs {
                if m.addr == GAZE {
                    if let Some(g) = gaze_point(m) {
                        self.gaze = Some(g);
                        out.eyes = true;
                    }
                } else if let Some(name) = m.addr.strip_prefix(FACE) {
                    let Some(i) = fb::NAMES.iter().position(|n| *n == name) else {
                        continue;
                    };
                    let Some(v) = m.float().filter(|v| v.is_finite()) else {
                        continue;
                    };
                    self.w[i] = v;
                    if fb::is_eye(i) {
                        out.eyes = true;
                    } else {
                        out.face = true;
                    }
                }
            }
            let w = &self.w;
            if out.eyes {
                if let Some(g) = self.gaze {
                    t.left.gaze = g;
                    t.right.gaze = g;
                }
                // Openness and the eye shapes; LinkFT applies the brows
                // with the rest of the face.
                t.left.openness = openness(w[fb::EYES_CLOSED_L], w[fb::LID_TIGHTENER_L]);
                t.right.openness = openness(w[fb::EYES_CLOSED_R], w[fb::LID_TIGHTENER_R]);
                put(t, shape::EYE_WIDE_LEFT, w[fb::UPPER_LID_RAISER_L]);
                put(t, shape::EYE_WIDE_RIGHT, w[fb::UPPER_LID_RAISER_R]);
                put(t, shape::EYE_SQUINT_LEFT, w[fb::LID_TIGHTENER_L]);
                put(t, shape::EYE_SQUINT_RIGHT, w[fb::LID_TIGHTENER_R]);
            }
            if out.face {
                fb_brows(t, w);
                fb_mouth(t, w);
                // LinkFT's own post-processing differs from VD / ALVR:
                // - MouthUpperDeepen subtracts the nose wrinkler twice
                //   (from the already reduced MouthUpperUp);
                // - the upper lip suck is limited by MouthUpper{Left,
                //   Right}, which is FB MouthLeft / MouthRight, not the
                //   upper lip raiser.
                let up_l = (w[fb::UPPER_LIP_RAISER_L] - w[fb::NOSE_WRINKLER_L]).max(0.0);
                let up_r = (w[fb::UPPER_LIP_RAISER_R] - w[fb::NOSE_WRINKLER_R]).max(0.0);
                put(
                    t,
                    shape::MOUTH_UPPER_DEEPEN_LEFT,
                    (up_l - w[fb::NOSE_WRINKLER_L]).max(0.0),
                );
                put(
                    t,
                    shape::MOUTH_UPPER_DEEPEN_RIGHT,
                    (up_r - w[fb::NOSE_WRINKLER_R]).max(0.0),
                );
                put(
                    t,
                    shape::LIP_SUCK_UPPER_LEFT,
                    lip_suck(w[fb::MOUTH_LEFT], w[fb::LIP_SUCK_LT]),
                );
                put(
                    t,
                    shape::LIP_SUCK_UPPER_RIGHT,
                    lip_suck(w[fb::MOUTH_RIGHT], w[fb::LIP_SUCK_RT]),
                );
                put(t, shape::TONGUE_OUT, w[fb::TONGUE_OUT]);
                put(t, shape::TONGUE_CURL_UP, w[fb::TONGUE_TIP_ALVEOLAR]);
                put(t, shape::TONGUE_BEND_DOWN, w[fb::TONGUE_RETREAT]);
            }
            out
        }
    }

    /// LinkFT: `x = atan2(p.x, -p.z)`, `y = atan2(p.y, -p.z)`, radians
    /// (it also computes a normalised angle and then doesn't use it).
    /// Quirk not kept: before the first point LinkFT holds (0, 0, 0),
    /// which gives atan2(0, -0) = π, i.e. eyes hard right and up; we
    /// don't move the eyes until a point arrives. Points behind the head
    /// are rejected.
    fn gaze_point(m: &Message) -> Option<[f32; 2]> {
        let mut p = [0f32; 3];
        for (i, a) in m.args.iter().take(3).enumerate() {
            p[i] = match a {
                rsf_osc::Arg::Float(v) => *v,
                rsf_osc::Arg::Int(v) => *v as f32,
                _ => return None,
            };
        }
        if m.args.len() < 3 || !p.iter().all(|v| v.is_finite()) || p[2] >= 0.0 {
            return None;
        }
        let x = p[0].atan2(-p[2]);
        let y = p[1].atan2(-p[2]);
        Some([x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_osc::{Arg, Message};

    const EPS: f32 = 1e-5;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < EPS
    }

    fn yaw(theta: f32) -> [f32; 4] {
        [0.0, (theta / 2.0).sin(), 0.0, (theta / 2.0).cos()]
    }

    fn pitch(phi: f32) -> [f32; 4] {
        [(phi / 2.0).sin(), 0.0, 0.0, (phi / 2.0).cos()]
    }

    #[test]
    fn quaternion_gaze_is_radians_right_and_up_positive() {
        let g = quat_gaze(yaw(0.3)).unwrap();
        assert!(close(g[0], -0.3) && close(g[1], 0.0), "left = -x: {g:?}");
        let g = quat_gaze(pitch(0.2)).unwrap();
        assert!(close(g[0], 0.0) && close(g[1], 0.2), "up = +y: {g:?}");
        // Unnormalised input is normalised first.
        let q = yaw(-0.4).map(|v| v * 3.0);
        assert!(close(quat_gaze(q).unwrap()[0], 0.4));
        // Radians, not tangents (VRCFaceTracking's quirk): 30° is 0.524.
        let g = quat_gaze(yaw(-30f32.to_radians())).unwrap();
        assert!(close(g[0], std::f32::consts::FRAC_PI_6));
        // Big angles clamp; junk is rejected.
        assert_eq!(quat_gaze(yaw(-1.4)).unwrap()[0], 1.0);
        assert_eq!(quat_gaze([0.0; 4]), None);
        assert_eq!(quat_gaze([f32::NAN, 0.0, 0.0, 1.0]), None);
    }

    fn weights() -> [f32; fb::COUNT] {
        // Distinct values so a wrong index shows.
        let mut w = [0f32; fb::COUNT];
        for (i, v) in w.iter_mut().enumerate() {
            *v = (i as f32 + 1.0) / 100.0;
        }
        w
    }

    // ── Virtual Desktop

    fn vd_block(flags: u8, eye_shapes: bool, eyes: [bool; 2], w: &[f32; 70]) -> Vec<u8> {
        let mut b = vec![0u8; vd::LEN];
        b[vd::FLAGS] = flags;
        b[vd::EYE_SHAPES_VALID] = eye_shapes as u8;
        for (i, v) in w.iter().enumerate() {
            b[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        b[vd::LEFT_VALID] = eyes[0] as u8;
        b[vd::RIGHT_VALID] = eyes[1] as u8;
        let mut quat = |at: usize, q: [f32; 4]| {
            for (i, v) in q.iter().enumerate() {
                b[at + 4 * i..at + 4 + 4 * i].copy_from_slice(&v.to_le_bytes());
            }
        };
        quat(vd::LEFT_ORIENTATION, yaw(0.25)); // looking left
        quat(vd::RIGHT_ORIENTATION, pitch(-0.1)); // looking down
        b
    }

    #[test]
    fn vd_layout_offsets() {
        assert_eq!(vd::WEIGHTS + 4 * fb::COUNT, vd::CONFIDENCES);
        assert_eq!(vd::CONFIDENCES + 8, vd::LEFT_VALID);
        assert_eq!(vd::LEFT_ORIENTATION + 28, vd::RIGHT_ORIENTATION);
        assert_eq!(vd::RIGHT_ORIENTATION + 28 + 8, vd::LEN);
    }

    #[test]
    fn vd_reads_gaze_lids_and_face() {
        let mut w = weights();
        w[fb::EYES_CLOSED_L] = 0.5;
        w[fb::LID_TIGHTENER_L] = 0.4;
        w[fb::EYES_CLOSED_R] = 0.9;
        w[fb::LID_TIGHTENER_R] = 0.5;
        w[fb::UPPER_LIP_RAISER_L] = 0.7;
        w[fb::NOSE_WRINKLER_L] = 0.2;
        w[fb::LIP_SUCK_LT] = 0.9;
        let mut t = Tracking::default();
        let got = vd::apply(&mut t, &vd_block(vd::FACE_VALID, true, [true, true], &w));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert!(close(t.left.gaze[0], -0.25) && close(t.left.gaze[1], 0.0));
        assert!(close(t.right.gaze[1], -0.1));
        assert!(close(t.left.openness, 1.0 - 0.7), "1 - (EC + EC*LT)");
        assert!(close(t.right.openness, 0.0), "clamped: 0.9 + 0.45");
        assert_eq!(t.left.pupil_mm, 0.0, "no pupil data");
        let s = |i| t.shapes[i];
        assert_eq!(s(shape::JAW_OPEN), w[fb::JAW_DROP]);
        assert_eq!(s(shape::EYE_WIDE_RIGHT), w[fb::UPPER_LID_RAISER_R]);
        assert_eq!(s(shape::EYE_SQUINT_LEFT), 0.4);
        assert_eq!(s(shape::BROW_PINCH_LEFT), w[fb::BROW_LOWERER_L]);
        assert_eq!(s(shape::BROW_LOWERER_LEFT), w[fb::BROW_LOWERER_L]);
        assert_eq!(s(shape::LIP_FUNNEL_UPPER_RIGHT), w[fb::LIP_FUNNELER_RT]);
        assert_eq!(s(shape::LIP_FUNNEL_LOWER_LEFT), w[fb::LIP_FUNNELER_LB]);
        assert_eq!(s(shape::MOUTH_RAISER_UPPER), w[fb::CHIN_RAISER_T]);
        assert_eq!(
            s(shape::MOUTH_CORNER_SLANT_RIGHT),
            w[fb::LIP_CORNER_PULLER_R]
        );
        assert_eq!(s(shape::CHEEK_SQUINT_RIGHT), w[fb::CHEEK_RAISER_R]);
        assert!(close(s(shape::MOUTH_UPPER_UP_LEFT), 0.5));
        assert!(close(s(shape::MOUTH_UPPER_DEEPEN_LEFT), 0.5));
        assert!(close(
            s(shape::LIP_SUCK_UPPER_LEFT),
            1.0 - 0.7f32.powf(1.0 / 6.0)
        ));
        assert_eq!(s(shape::TONGUE_OUT), w[fb::TONGUE_OUT]);
        assert_eq!(s(shape::TONGUE_CURL_UP), w[fb::TONGUE_TIP_ALVEOLAR]);
        assert_eq!(s(shape::TONGUE_LEFT), 0.0);
        assert_eq!(s(shape::JAW_CLENCH), 0.0, "not driven by FB");
    }

    #[test]
    fn vd_validity_flags_gate_each_part() {
        let w = weights();
        // Nothing valid: nothing touched, nothing moves.
        let mut t = Tracking::default();
        let b = vd_block(0, false, [false, false], &w);
        assert!(!vd::tracking_active(&b));
        assert_eq!(vd::apply(&mut t, &b), Touched::default());
        assert_eq!(t, Tracking::default());
        // Right eye only: both eyes' gaze (VD's precedence slip).
        let got = vd::apply(&mut t, &vd_block(0, false, [false, true], &w));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert!(close(t.left.gaze[0], -0.25));
        assert_eq!(t.left.openness, 1.0, "lids need the blendshape flag");
        // Face only: mouth moves, lids and brows don't.
        let mut t = Tracking::default();
        let got = vd::apply(&mut t, &vd_block(vd::FACE_VALID, false, [false; 2], &w));
        assert_eq!(
            got,
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], w[fb::JAW_DROP]);
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.0);
        assert_eq!(t.left.gaze, [0.0, 0.0]);
        // Blendshapes only: lids and brows, no mouth.
        let mut t = Tracking::default();
        let got = vd::apply(&mut t, &vd_block(0, true, [false; 2], &w));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert_eq!(
            t.shapes[shape::BROW_INNER_UP_LEFT],
            w[fb::INNER_BROW_RAISER_L]
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.0);
    }

    #[test]
    fn vd_alternative_tongue_slots() {
        let w = weights();
        let mut t = Tracking::default();
        vd::apply(
            &mut t,
            &vd_block(vd::FACE_VALID | vd::ALT_TONGUE, false, [false; 2], &w),
        );
        assert_eq!(t.shapes[shape::TONGUE_OUT], w[63]);
        assert_eq!(t.shapes[shape::TONGUE_LEFT], w[64]);
        assert_eq!(t.shapes[shape::TONGUE_DOWN], w[67]);
        assert_eq!(t.shapes[shape::TONGUE_CURL_UP], 0.0);
    }

    #[test]
    fn vd_short_or_garbage_is_rejected() {
        let mut t = Tracking::default();
        let b = vd_block(1, true, [true, true], &weights());
        assert_eq!(vd::apply(&mut t, &b[..359]), Touched::default());
        assert_eq!(t, Tracking::default());
        // Longer is fine (the mapping may hold more after the struct).
        let mut long = b.clone();
        long.extend_from_slice(&[0xAB; 64]);
        assert!(vd::apply(&mut t, &long).any());
        // NaN weights and a zero quaternion keep the old values.
        let mut w = weights();
        w[fb::JAW_DROP] = f32::NAN;
        w[fb::EYES_CLOSED_L] = f32::NAN;
        let mut b = vd_block(1, true, [true, true], &w);
        b[vd::LEFT_ORIENTATION..vd::LEFT_ORIENTATION + 16].fill(0);
        let before = t.clone();
        vd::apply(&mut t, &b);
        assert_eq!(t.shapes[shape::JAW_OPEN], before.shapes[shape::JAW_OPEN]);
        assert_eq!(t.left.openness, before.left.openness);
        assert_eq!(t.left.gaze, before.left.gaze);
    }

    // ── ALVR

    fn seg(out: &mut Vec<u8>, tag: &[u8; 8], v: &[f32]) {
        out.extend_from_slice(tag);
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }

    #[test]
    fn alvr_eyes_and_face() {
        let mut d = Vec::new();
        let mut q = yaw(0.3).to_vec();
        q.extend_from_slice(&pitch(0.2));
        seg(&mut d, b"EyesQuat", &q);
        let mut w = weights();
        w[fb::EYES_CLOSED_R] = 0.5;
        w[fb::LID_TIGHTENER_R] = 0.2;
        seg(&mut d, b"Face2Fb\0", &w);
        assert_eq!(d.len(), 8 + 32 + 8 + 280);
        let mut t = Tracking::default();
        assert_eq!(
            alvr::apply(&mut t, &d),
            Touched {
                eyes: true,
                face: true
            }
        );
        assert!(close(t.left.gaze[0], -0.3));
        assert!(close(t.right.gaze[1], 0.2));
        assert!(close(t.right.openness, 1.0 - 0.6));
        assert_eq!(t.shapes[shape::JAW_OPEN], w[fb::JAW_DROP]);
        assert_eq!(t.shapes[shape::MOUTH_PRESS_RIGHT], w[fb::LIP_PRESSOR_R]);
        assert_eq!(t.shapes[shape::TONGUE_OUT], w[fb::TONGUE_OUT]);
        assert_eq!(t.shapes[shape::TONGUE_CURL_UP], 0.0, "VRCFT-ALVR has none");
        assert_eq!(t.left.pupil_mm, 0.0);
    }

    #[test]
    fn alvr_combined_gaze_and_empty_datagrams() {
        let mut t = Tracking::default();
        assert_eq!(alvr::apply(&mut t, &[]), Touched::default());
        let mut d = Vec::new();
        seg(&mut d, b"CombQuat", &yaw(-0.2));
        assert_eq!(
            alvr::apply(&mut t, &d),
            Touched {
                eyes: true,
                face: false
            }
        );
        assert!(close(t.left.gaze[0], 0.2) && close(t.right.gaze[0], 0.2));
    }

    #[test]
    fn alvr_malformed_datagrams_stop_cleanly() {
        let w = weights();
        // Truncated face segment after good eyes: eyes kept, face skipped.
        let mut d = Vec::new();
        seg(&mut d, b"CombQuat", &yaw(0.1));
        seg(&mut d, b"Face2Fb\0", &w[..40]);
        let mut t = Tracking::default();
        assert_eq!(
            alvr::apply(&mut t, &d),
            Touched {
                eyes: true,
                face: false
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.0);
        // Unknown tag first: nothing after it is trusted.
        let mut d = Vec::new();
        seg(&mut d, b"Mystery!", &[1.0; 4]);
        seg(&mut d, b"Face2Fb\0", &w);
        assert_eq!(alvr::apply(&mut t, &d), Touched::default());
        // Fewer than 8 bytes, random junk.
        assert_eq!(alvr::apply(&mut t, b"Eyes"), Touched::default());
        assert_eq!(alvr::apply(&mut t, &[0xFF; 300]), Touched::default());
        // OSC sent to the wrong port isn't mistaken for data.
        let osc = rsf_osc::encode_message(&Message::new("/x", vec![Arg::Float(1.0)]));
        assert_eq!(alvr::apply(&mut t, &osc), Touched::default());
    }

    #[test]
    fn alvr_legacy_pico_and_htc_segments() {
        let w = weights();
        let mut t = Tracking::default();
        let mut d = Vec::new();
        seg(&mut d, b"FaceFb\0\0", &w[..63]);
        assert!(alvr::apply(&mut t, &d).face);
        assert_eq!(t.shapes[shape::JAW_OPEN], w[fb::JAW_DROP]);
        assert_eq!(t.shapes[shape::TONGUE_OUT], 0.0, "v1 has no tongue");

        let mut p = [0f32; 52];
        p[7] = 0.6; // JawOpen
        p[28] = 0.5; // EyeBlinkL
        p[26] = 0.2; // EyeSquintL
        p[43] = 0.3; // CheekPuff (both sides)
        let mut t = Tracking::default();
        let mut d = Vec::new();
        seg(&mut d, b"FacePico", &p);
        assert_eq!(
            alvr::apply(&mut t, &d),
            Touched {
                eyes: true,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.6);
        assert!(close(t.left.openness, 0.4));
        assert_eq!(t.shapes[shape::CHEEK_PUFF_RIGHT], 0.3);

        let mut e = [0f32; 14];
        e[11] = 0.4; // RightOut
        e[8] = 0.3; // LeftOut
        e[12] = 0.2; // LeftUp
        let mut l = [0f32; 37];
        l[3] = 0.7; // JawOpen
        l[4] = 0.5; // ApeShape: JawOpen sums past 1, clamped
        l[14] = 0.6; // SadRight: both stretches
        let mut t = Tracking::default();
        let mut d = Vec::new();
        seg(&mut d, b"EyesHtc\0", &e);
        seg(&mut d, b"LipHtc\0\0", &l);
        assert_eq!(
            alvr::apply(&mut t, &d),
            Touched {
                eyes: true,
                face: true
            }
        );
        assert!(close(t.right.gaze[0], 0.4));
        assert!(close(t.left.gaze[0], -0.3) && close(t.left.gaze[1], 0.2));
        assert_eq!(t.shapes[shape::JAW_OPEN], 1.0);
        assert_eq!(t.shapes[shape::MOUTH_CLOSED], 0.5);
        assert_eq!(t.shapes[shape::MOUTH_STRETCH_LEFT], 0.6);
    }

    // ── Steam Link

    fn face(name: &str, v: f32) -> Message {
        Message::new(format!("/sl/xrfb/facew/{name}"), vec![Arg::Float(v)])
    }

    fn point(x: f32, y: f32, z: f32) -> Message {
        Message::new(
            "/sl/eyeTrackedGazePoint",
            vec![Arg::Float(x), Arg::Float(y), Arg::Float(z)],
        )
    }

    #[test]
    fn steamlink_names_are_the_fb_order() {
        assert_eq!(fb::NAMES[fb::JAW_DROP], "JawDrop");
        assert_eq!(fb::NAMES[fb::LIP_FUNNELER_LB], "LipFunnelerLB");
        assert_eq!(fb::NAMES[fb::UPPER_LIP_RAISER_R], "UpperLipRaiserR");
        assert_eq!(fb::NAMES[fb::TONGUE_RETREAT], "TongueRetreat");
        let mut seen = std::collections::HashSet::new();
        assert!(fb::NAMES.iter().all(|n| seen.insert(*n)));
    }

    #[test]
    fn steamlink_gaze_point_and_lids() {
        let mut sl = steamlink::SteamLink::new();
        let mut t = Tracking::default();
        // 1 m ahead, 0.5 right, 0.25 down.
        let got = sl.apply(&mut t, &[point(0.5, -0.25, -1.0)]);
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert!(close(t.left.gaze[0], 0.5f32.atan()));
        assert!(
            close(t.right.gaze[1], (-0.25f32).atan()),
            "one gaze, both eyes"
        );
        let got = sl.apply(
            &mut t,
            &[face("EyesClosedL", 0.5), face("LidTightenerL", 0.4)],
        );
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert!(close(t.left.openness, 0.3));
        assert_eq!(t.right.openness, 1.0);
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.4);
        // Gaze holds while lid-only bundles arrive.
        assert!(close(t.left.gaze[0], 0.5f32.atan()));
        // Behind the head, too few args, NaN: ignored.
        for m in [
            point(0.0, 0.0, 1.0),
            Message::new("/sl/eyeTrackedGazePoint", vec![Arg::Float(1.0)]),
            point(f32::NAN, 0.0, -1.0),
        ] {
            assert_eq!(sl.apply(&mut t, &[m]), Touched::default());
        }
    }

    #[test]
    fn steamlink_face_with_linkfts_quirks() {
        let mut sl = steamlink::SteamLink::new();
        let mut t = Tracking::default();
        t.left.openness = 0.8; // from an earlier eye bundle
        let got = sl.apply(
            &mut t,
            &[
                face("JawDrop", 0.6),
                face("BrowLowererR", 0.3),
                face("UpperLipRaiserL", 0.7),
                face("NoseWrinklerL", 0.2),
                face("MouthLeft", 0.4),
                face("LipSuckLT", 0.9),
                face("TongueRetreat", 0.5),
                face("TongueTipAlveolar", 0.25),
                Message::new("/sl/xrfb/facec/LowerFace", vec![Arg::Float(1.0)]),
                Message::new("/avatar/parameters/LeftEyeX", vec![Arg::Float(1.0)]),
                face("NotAShape", 1.0),
            ],
        );
        assert_eq!(
            got,
            Touched {
                eyes: false,
                face: true
            }
        );
        assert_eq!(t.left.openness, 0.8, "face bundles don't touch the lids");
        assert_eq!(t.left.gaze, [0.0, 0.0]);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.6);
        assert_eq!(t.shapes[shape::BROW_PINCH_RIGHT], 0.3);
        assert_eq!(t.shapes[shape::BROW_LOWERER_RIGHT], 0.3);
        assert!(close(t.shapes[shape::MOUTH_UPPER_UP_LEFT], 0.5));
        assert!(
            close(t.shapes[shape::MOUTH_UPPER_DEEPEN_LEFT], 0.3),
            "twice"
        );
        assert!(close(
            t.shapes[shape::LIP_SUCK_UPPER_LEFT],
            1.0 - 0.4f32.powf(1.0 / 6.0)
        ));
        assert_eq!(t.shapes[shape::TONGUE_BEND_DOWN], 0.5);
        assert_eq!(t.shapes[shape::TONGUE_CURL_UP], 0.25);
        assert_eq!(t.shapes[shape::MOUTH_UPPER_LEFT], 0.4);
    }
}
