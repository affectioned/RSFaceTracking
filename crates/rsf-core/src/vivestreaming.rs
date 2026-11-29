//! HTC Focus 3 / XR Elite / Focus Vision through Vive Streaming (VIVE Hub
//! or VIVE Business Streaming).
//!
//! HTC's `VS_PC_SDK.dll` (the user's installed copy, loaded by the app)
//! hands eye and lip data to a status callback as comma-separated float
//! strings. This module parses those strings and maps them to Unified
//! Expressions; the app side is `rsf-app/src/vivestreaming_io.rs`.
//!
//! # Origin and licence
//!
//! The string layouts and the mapping are ported from HTC's
//! ViveStreamingFaceTrackingModule
//! (<https://github.com/ViveSoftware/ViveStreamingFaceTrackingModule>,
//! commit `b390c163e60c7f50794595255a655f3c0904d71c`, v1.7,
//! `FaceData.cs`), used under its licence:
//!
//! > © 2024 HTC Corporation. All Rights Reserved.
//! >
//! > HTC grants you the rights to use, distribute and modify (if provided
//! > in a source code form) the Work within the scope of the legitimate
//! > development of software. The usage of the Work, with or without
//! > modification, is permitted provided that the following conditions
//! > are met:
//! > * The Work is distributed in a source code form must retain the above
//! >   copyright notice, this list of conditions and the following
//! >   disclaimer.
//! > * The Work is distributed in binary form must reproduce the above
//! >   copyright notice, this list of conditions and the following
//! >   disclaimer in the documentation and/or other materials provided
//! >   with the distributions.
//! > * Neither HTC nor the names of its contributors may be used to
//! >   endorse or promote products derived from this software without
//! >   specific prior written permission.
//! >
//! > THE WORK IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! > OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! > MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
//! > NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR CONTRIBUTORS BE
//! > LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
//! > OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
//! > WITH THE WORK OR THE USE OR OTHER DEALINGS IN THE WORK. IN NO EVENT
//! > SHALL HTC OR ITS SUPPLIERS BE LIABLE FOR ANY SPECIAL, INCIDENTAL,
//! > INDIRECT, OR CONSEQUENTIAL DAMAGES WHATSOEVER (INCLUDING, WITHOUT
//! > LIMITATION, DAMAGES FOR LOSS OF BUSINESS PROFITS, BUSINESS
//! > INTERRUPTION, LOSS OF BUSINESS INFORMATION, OR ANY OTHER PECUNIARY
//! > LOSS) ARISING OUT OF THE USE OF INABILITY TO USE THE WORK, EVEN IF HTC
//! > HAS BEEN ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.
//!
//! The lip index order is also public in Khronos' `openxr.h`
//! (`XrLipExpressionHTC`, Apache-2.0 OR MIT), and the same table drives
//! SRanipal lip data (see [`crate::sranipal`]).
//!
//! Differences from the module (deliberate): every output is clamped to
//! its range (openness and shapes 0..1, gaze -1..1), non-finite values are
//! skipped like NaN, and short lists are bounds-checked instead of
//! throwing.
//!
//! # Eye string (status code `5001`, or `2498` on older servers)
//!
//! | index | value |
//! |---|---|
//! | 0-2 | combined gaze origin (unused) |
//! | 3-5 | combined gaze direction (unused) |
//! | 6-8 | left gaze origin (unused) |
//! | 9-11 | left gaze direction x, y, z |
//! | 12-14 | right gaze origin (unused) |
//! | 15-17 | right gaze direction x, y, z |
//! | 18, 19 | left, right openness 0..1 |
//! | 20-33 | eye expressions, `XrEyeExpressionHTC` order (37-long only) |
//! | 34 | timestamp (unused) |
//! | 35, 36 | left, right pupil diameter, mm |
//!
//! A 23-long string has gaze only: 0-19 as above, 20 timestamp, 21 / 22
//! pupils. A 21-long one is an older server without pupils. Gaze is taken
//! as `(dir.x, dir.y)` with no flip, as HTC's module does.
//!
//! # Lip string (status code `5002`, or `2499`)
//!
//! 37 weights 0..1 in [`lip`] order.

use crate::tracking::{shape, Touched, Tracking};

/// Eye expressions start here in the 37-long eye string.
const EYE_EXPRESSIONS_AT: usize = 20;

/// `XrEyeExpressionHTC` order (Khronos `openxr.h`), offset by
/// [`EYE_EXPRESSIONS_AT`] in the eye string.
mod eye_expr {
    pub const LEFT_WIDE: usize = 1;
    pub const RIGHT_WIDE: usize = 3;
    pub const LEFT_SQUEEZE: usize = 4;
    pub const RIGHT_SQUEEZE: usize = 5;
}

/// HTC lip shape order (SRanipal `LipShape_v2` = Khronos
/// `XrLipExpressionHTC`, `XR_FACIAL_EXPRESSION_LIP_COUNT_HTC` = 37).
pub mod lip {
    pub const COUNT: usize = 37;
    pub const JAW_RIGHT: usize = 0;
    pub const JAW_LEFT: usize = 1;
    pub const JAW_FORWARD: usize = 2;
    pub const JAW_OPEN: usize = 3;
    pub const MOUTH_APE_SHAPE: usize = 4;
    pub const MOUTH_UPPER_RIGHT: usize = 5;
    pub const MOUTH_UPPER_LEFT: usize = 6;
    pub const MOUTH_LOWER_RIGHT: usize = 7;
    pub const MOUTH_LOWER_LEFT: usize = 8;
    pub const MOUTH_UPPER_OVERTURN: usize = 9;
    pub const MOUTH_LOWER_OVERTURN: usize = 10;
    pub const MOUTH_POUT: usize = 11;
    pub const MOUTH_SMILE_RIGHT: usize = 12;
    pub const MOUTH_SMILE_LEFT: usize = 13;
    pub const MOUTH_SAD_RIGHT: usize = 14;
    pub const MOUTH_SAD_LEFT: usize = 15;
    pub const CHEEK_PUFF_RIGHT: usize = 16;
    pub const CHEEK_PUFF_LEFT: usize = 17;
    pub const CHEEK_SUCK: usize = 18;
    pub const MOUTH_UPPER_UP_RIGHT: usize = 19;
    pub const MOUTH_UPPER_UP_LEFT: usize = 20;
    pub const MOUTH_LOWER_DOWN_RIGHT: usize = 21;
    pub const MOUTH_LOWER_DOWN_LEFT: usize = 22;
    pub const MOUTH_UPPER_INSIDE: usize = 23;
    pub const MOUTH_LOWER_INSIDE: usize = 24;
    pub const MOUTH_LOWER_OVERLAY: usize = 25;
    pub const TONGUE_LONG_STEP1: usize = 26;
    pub const TONGUE_LEFT: usize = 27;
    pub const TONGUE_RIGHT: usize = 28;
    pub const TONGUE_UP: usize = 29;
    pub const TONGUE_DOWN: usize = 30;
    pub const TONGUE_ROLL: usize = 31;
    pub const TONGUE_LONG_STEP2: usize = 32;
    pub const TONGUE_UP_RIGHT_MORPH: usize = 33;
    pub const TONGUE_UP_LEFT_MORPH: usize = 34;
    pub const TONGUE_DOWN_RIGHT_MORPH: usize = 35;
    pub const TONGUE_DOWN_LEFT_MORPH: usize = 36;
}

/// One comma-separated list, as the module's `SafeParse` reads it: empty,
/// unparsable and non-finite fields are `None` (the old value is kept).
/// Rust's float parsing is locale-independent (always `.`).
pub fn parse(s: &str) -> Vec<Option<f32>> {
    s.split(',')
        .map(|f| f.trim().parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect()
}

fn at(f: &[Option<f32>], i: usize) -> Option<f32> {
    f.get(i).copied().flatten()
}

/// Apply one eye string's fields. Gaze, openness and pupils come from any
/// list long enough to hold them; eye expressions (and the brows they
/// emulate) only from the full 37-long list.
pub fn apply_eye(t: &mut Tracking, f: &[Option<f32>]) -> Touched {
    let mut touched = Touched::default();
    if f.len() >= 20 {
        for (eye, dx, open) in [(0, 9, 18), (1, 15, 19)] {
            let e = if eye == 0 { &mut t.left } else { &mut t.right };
            if let (Some(x), Some(y)) = (at(f, dx), at(f, dx + 1)) {
                e.gaze = [x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)];
                touched.eyes = true;
            }
            if let Some(o) = at(f, open) {
                e.openness = o.clamp(0.0, 1.0);
                touched.eyes = true;
            }
        }
    }
    // Pupils: 21 / 22 in the gaze-only list, else 35 / 36.
    let pupils = match f.len() {
        23 => Some((21, 22)),
        n if n >= 37 => Some((35, 36)),
        _ => None,
    };
    if let Some((l, r)) = pupils {
        for (e, i) in [(&mut t.left, l), (&mut t.right, r)] {
            if let Some(mm) = at(f, i).filter(|v| *v >= 0.0) {
                e.pupil_mm = mm;
                touched.eyes = true;
            }
        }
    }
    if f.len() == 37 {
        let x = |i: usize| at(f, EYE_EXPRESSIONS_AT + i);
        let mut set = |targets: &[usize], v: Option<f32>| {
            if let Some(v) = v {
                for &s in targets {
                    t.shapes[s] = v.clamp(0.0, 1.0);
                }
                touched.eyes = true;
                touched.face = true; // the emulated brows
            }
        };
        set(
            &[
                shape::EYE_WIDE_LEFT,
                shape::BROW_INNER_UP_LEFT,
                shape::BROW_OUTER_UP_LEFT,
            ],
            x(eye_expr::LEFT_WIDE),
        );
        set(
            &[
                shape::EYE_WIDE_RIGHT,
                shape::BROW_INNER_UP_RIGHT,
                shape::BROW_OUTER_UP_RIGHT,
            ],
            x(eye_expr::RIGHT_WIDE),
        );
        set(
            &[
                shape::EYE_SQUINT_LEFT,
                shape::BROW_PINCH_LEFT,
                shape::BROW_LOWERER_LEFT,
            ],
            x(eye_expr::LEFT_SQUEEZE),
        );
        set(
            &[
                shape::EYE_SQUINT_RIGHT,
                shape::BROW_PINCH_RIGHT,
                shape::BROW_LOWERER_RIGHT,
            ],
            x(eye_expr::RIGHT_SQUEEZE),
        );
    }
    touched
}

/// Apply 37 HTC lip weights ([`lip`] order) to the Unified Expressions
/// shapes, as HTC's module `UpdateLipExpression` does. `None` keeps the
/// old value; a sum or difference needs both inputs. Results are clamped
/// to 0..1.
///
/// `MouthStretchLeft` is `MouthSadLeft` (HTC's table). VRCFaceTracking's
/// own SRanipal module uses `MouthSadRight` for it, which looks like a
/// copy-paste slip; we use the corrected mapping for both HTC sources.
pub fn apply_lip(t: &mut Tracking, w: &[Option<f32>]) -> Touched {
    use lip::*;
    if w.len() < TONGUE_DOWN_LEFT_MORPH {
        return Touched::default();
    }
    let g = |i: usize| at(w, i);
    let both = |a: usize, b: usize| Some((g(a)?, g(b)?));
    let mut any = false;
    let mut set = |targets: &[usize], v: Option<f32>| {
        if let Some(v) = v {
            for &s in targets {
                t.shapes[s] = v.clamp(0.0, 1.0);
            }
            any = true;
        }
    };
    use crate::tracking::shape as u;
    set(
        &[u::JAW_OPEN],
        both(JAW_OPEN, MOUTH_APE_SHAPE).map(|(a, b)| a + b),
    );
    set(&[u::JAW_LEFT], g(JAW_LEFT));
    set(&[u::JAW_RIGHT], g(JAW_RIGHT));
    set(&[u::JAW_FORWARD], g(JAW_FORWARD));
    set(&[u::MOUTH_CLOSED], g(MOUTH_APE_SHAPE));
    set(
        &[u::MOUTH_UPPER_UP_RIGHT, u::MOUTH_UPPER_DEEPEN_RIGHT],
        both(MOUTH_UPPER_UP_RIGHT, MOUTH_UPPER_OVERTURN).map(|(a, b)| a - b),
    );
    set(
        &[u::MOUTH_UPPER_UP_LEFT, u::MOUTH_UPPER_DEEPEN_LEFT],
        both(MOUTH_UPPER_UP_LEFT, MOUTH_UPPER_OVERTURN).map(|(a, b)| a - b),
    );
    set(
        &[u::MOUTH_LOWER_DOWN_LEFT],
        both(MOUTH_LOWER_DOWN_LEFT, MOUTH_LOWER_OVERTURN).map(|(a, b)| a - b),
    );
    set(
        &[u::MOUTH_LOWER_DOWN_RIGHT],
        both(MOUTH_LOWER_DOWN_RIGHT, MOUTH_LOWER_OVERTURN).map(|(a, b)| a - b),
    );
    set(
        &[
            u::LIP_PUCKER_UPPER_LEFT,
            u::LIP_PUCKER_LOWER_LEFT,
            u::LIP_PUCKER_UPPER_RIGHT,
            u::LIP_PUCKER_LOWER_RIGHT,
        ],
        g(MOUTH_POUT),
    );
    set(
        &[
            u::LIP_FUNNEL_UPPER_LEFT,
            u::LIP_FUNNEL_UPPER_RIGHT,
            u::LIP_FUNNEL_LOWER_LEFT,
            u::LIP_FUNNEL_LOWER_RIGHT,
        ],
        g(MOUTH_UPPER_OVERTURN),
    );
    set(
        &[u::LIP_SUCK_UPPER_LEFT, u::LIP_SUCK_UPPER_RIGHT],
        g(MOUTH_UPPER_INSIDE),
    );
    set(
        &[u::LIP_SUCK_LOWER_LEFT, u::LIP_SUCK_LOWER_RIGHT],
        g(MOUTH_LOWER_INSIDE),
    );
    set(&[u::MOUTH_UPPER_LEFT], g(MOUTH_UPPER_LEFT));
    set(&[u::MOUTH_UPPER_RIGHT], g(MOUTH_UPPER_RIGHT));
    set(&[u::MOUTH_LOWER_LEFT], g(MOUTH_LOWER_LEFT));
    set(&[u::MOUTH_LOWER_RIGHT], g(MOUTH_LOWER_RIGHT));
    set(
        &[
            u::MOUTH_CORNER_PULL_LEFT,
            u::MOUTH_CORNER_SLANT_LEFT,
            u::CHEEK_SQUINT_LEFT,
            u::MOUTH_DIMPLE_LEFT,
        ],
        g(MOUTH_SMILE_LEFT),
    );
    set(
        &[
            u::MOUTH_CORNER_PULL_RIGHT,
            u::MOUTH_CORNER_SLANT_RIGHT,
            u::CHEEK_SQUINT_RIGHT,
            u::MOUTH_DIMPLE_RIGHT,
        ],
        g(MOUTH_SMILE_RIGHT),
    );
    set(
        &[u::MOUTH_FROWN_LEFT, u::MOUTH_STRETCH_LEFT],
        g(MOUTH_SAD_LEFT),
    );
    set(
        &[u::MOUTH_FROWN_RIGHT, u::MOUTH_STRETCH_RIGHT],
        g(MOUTH_SAD_RIGHT),
    );
    // Raiser upper only when lower overlay is present (as in the module).
    if g(MOUTH_LOWER_OVERLAY).is_some() {
        set(&[u::MOUTH_RAISER_LOWER], g(MOUTH_LOWER_OVERLAY));
        set(
            &[u::MOUTH_RAISER_UPPER],
            both(MOUTH_LOWER_OVERLAY, MOUTH_UPPER_INSIDE).map(|(a, b)| a - b),
        );
    }
    set(&[u::CHEEK_PUFF_LEFT], g(CHEEK_PUFF_LEFT));
    set(&[u::CHEEK_PUFF_RIGHT], g(CHEEK_PUFF_RIGHT));
    set(&[u::CHEEK_SUCK_LEFT, u::CHEEK_SUCK_RIGHT], g(CHEEK_SUCK));
    set(
        &[u::TONGUE_OUT],
        both(TONGUE_LONG_STEP1, TONGUE_LONG_STEP2).map(|(a, b)| (a + b) / 2.0),
    );
    set(&[u::TONGUE_UP], g(TONGUE_UP));
    set(&[u::TONGUE_DOWN], g(TONGUE_DOWN));
    set(&[u::TONGUE_LEFT], g(TONGUE_LEFT));
    set(&[u::TONGUE_RIGHT], g(TONGUE_RIGHT));
    set(&[u::TONGUE_ROLL], g(TONGUE_ROLL));
    Touched {
        eyes: false,
        face: any,
    }
}

/// What a Vive Streaming status callback carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Eye data string.
    Eye,
    /// Lip data string.
    Lip,
    /// Server state: `0` streaming, `1` no frames from SteamVR, `2`
    /// standby (no headset), `3` VIVE Streaming's SteamVR driver not
    /// found, `4` SteamVR not running.
    ServerState,
    /// Headset name.
    Hmd,
    /// Streaming server version.
    ServerVersion,
    Other,
}

impl Status {
    /// The status callback's first argument (a numeric code).
    pub fn from_code(code: &str) -> Status {
        match code {
            "5001" | "2498" => Status::Eye,
            "5002" | "2499" => Status::Lip,
            "2105" => Status::ServerState,
            "2004" => Status::Hmd,
            "2007" => Status::ServerVersion,
            _ => Status::Other,
        }
    }
}

/// What to tell the user about a server state, if anything.
pub fn server_state_problem(state: &str) -> Option<&'static str> {
    match state {
        "3" => Some("Vive Streaming: its SteamVR driver isn't installed"),
        "4" => Some("Vive Streaming: SteamVR isn't running"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(v: &[f32]) -> String {
        v.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    fn eye37() -> Vec<f32> {
        let mut v = vec![0.0; 37];
        v[9] = 0.3; // left dir x
        v[10] = -0.2;
        v[11] = 0.9;
        v[15] = -0.4; // right dir x
        v[16] = 0.1;
        v[18] = 0.8;
        v[19] = 0.6;
        v[20 + eye_expr::LEFT_WIDE] = 0.5;
        v[20 + eye_expr::RIGHT_WIDE] = 0.25;
        v[20 + eye_expr::LEFT_SQUEEZE] = 0.75;
        v[20 + eye_expr::RIGHT_SQUEEZE] = 1.5; // clamped
        v[35] = 3.5;
        v[36] = 4.0;
        v
    }

    #[test]
    fn parsing_skips_empty_nan_and_garbage() {
        let f = parse(" 1.5,,NaN,abc,-2e-1,inf,3");
        assert_eq!(
            f,
            vec![Some(1.5), None, None, None, Some(-0.2), None, Some(3.0)]
        );
        // A comma-decimal locale string just splits into more fields.
        assert_eq!(parse("0,5").len(), 2);
    }

    #[test]
    fn full_eye_string() {
        let mut t = Tracking::default();
        let touched = apply_eye(&mut t, &parse(&csv(&eye37())));
        assert!(touched.eyes && touched.face);
        assert_eq!(t.left.gaze, [0.3, -0.2], "no x flip (HTC module)");
        assert_eq!(t.right.gaze, [-0.4, 0.1]);
        assert_eq!((t.left.openness, t.right.openness), (0.8, 0.6));
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (3.5, 4.0));
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.5);
        assert_eq!(t.shapes[shape::BROW_INNER_UP_LEFT], 0.5);
        assert_eq!(t.shapes[shape::BROW_OUTER_UP_LEFT], 0.5);
        assert_eq!(t.shapes[shape::EYE_WIDE_RIGHT], 0.25);
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.75);
        assert_eq!(t.shapes[shape::BROW_PINCH_LEFT], 0.75);
        assert_eq!(t.shapes[shape::BROW_LOWERER_LEFT], 0.75);
        assert_eq!(t.shapes[shape::EYE_SQUINT_RIGHT], 1.0, "clamped");
    }

    #[test]
    fn gaze_only_and_old_server_strings() {
        // 23 long: 0-19, timestamp, pupils at 21 / 22; no expressions.
        let mut v = eye37()[..20].to_vec();
        v.extend([123.0, 2.5, 2.75]);
        let mut t = Tracking::default();
        let touched = apply_eye(&mut t, &parse(&csv(&v)));
        assert!(touched.eyes && !touched.face);
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (2.5, 2.75));
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.0);
        // 21 long: no pupils.
        let mut t = Tracking::default();
        apply_eye(&mut t, &parse(&csv(&eye37()[..21])));
        assert_eq!(t.left.gaze, [0.3, -0.2]);
        assert_eq!(t.left.pupil_mm, 0.0);
        // Too short: nothing.
        let mut t = Tracking::default();
        assert!(!apply_eye(&mut t, &parse(&csv(&eye37()[..19]))).any());
    }

    #[test]
    fn missing_fields_keep_the_old_value() {
        let mut t = Tracking::default();
        apply_eye(&mut t, &parse(&csv(&eye37())));
        let mut s: Vec<String> = eye37().iter().map(|x| x.to_string()).collect();
        s[9] = "NaN".into(); // left gaze x missing: left gaze holds
        s[18] = String::new(); // left openness missing
        s[19] = "0.1".into();
        apply_eye(&mut t, &parse(&s.join(",")));
        assert_eq!(t.left.gaze, [0.3, -0.2]);
        assert_eq!(t.left.openness, 0.8);
        assert_eq!(t.right.openness, 0.1);
    }

    fn lips() -> Vec<Option<f32>> {
        let mut w = vec![Some(0.0); lip::COUNT];
        w[lip::JAW_OPEN] = Some(0.7);
        w[lip::MOUTH_APE_SHAPE] = Some(0.6);
        w[lip::MOUTH_UPPER_UP_LEFT] = Some(0.5);
        w[lip::MOUTH_UPPER_OVERTURN] = Some(0.2);
        w[lip::MOUTH_LOWER_DOWN_RIGHT] = Some(0.1); // minus 0.4 → clamped to 0
        w[lip::MOUTH_LOWER_OVERTURN] = Some(0.4);
        w[lip::MOUTH_SAD_LEFT] = Some(0.9);
        w[lip::MOUTH_SAD_RIGHT] = Some(0.3);
        w[lip::MOUTH_SMILE_LEFT] = Some(0.45);
        w[lip::TONGUE_LONG_STEP1] = Some(0.2);
        w[lip::TONGUE_LONG_STEP2] = Some(0.6);
        w[lip::MOUTH_LOWER_OVERLAY] = Some(0.8);
        w[lip::MOUTH_UPPER_INSIDE] = Some(0.3);
        w[lip::CHEEK_SUCK] = Some(0.35);
        w[lip::TONGUE_ROLL] = Some(0.15);
        w
    }

    #[test]
    fn lip_mapping_matches_htcs_table() {
        let mut t = Tracking::default();
        let touched = apply_lip(&mut t, &lips());
        assert_eq!(
            touched,
            Touched {
                eyes: false,
                face: true
            }
        );
        let s = |i| t.shapes[i];
        assert_eq!(s(shape::JAW_OPEN), 1.0, "0.7 + 0.6 clamped");
        assert_eq!(s(shape::MOUTH_CLOSED), 0.6);
        assert!((s(shape::MOUTH_UPPER_UP_LEFT) - 0.3).abs() < 1e-6);
        assert!((s(shape::MOUTH_UPPER_DEEPEN_LEFT) - 0.3).abs() < 1e-6);
        assert_eq!(s(shape::MOUTH_LOWER_DOWN_RIGHT), 0.0, "negative clamped");
        assert_eq!(s(shape::LIP_FUNNEL_LOWER_RIGHT), 0.2, "all four funnels");
        assert_eq!(s(shape::MOUTH_FROWN_LEFT), 0.9);
        assert_eq!(s(shape::MOUTH_STRETCH_LEFT), 0.9, "SadLeft, not SadRight");
        assert_eq!(s(shape::MOUTH_STRETCH_RIGHT), 0.3);
        assert_eq!(s(shape::MOUTH_CORNER_PULL_LEFT), 0.45);
        assert_eq!(s(shape::CHEEK_SQUINT_LEFT), 0.45);
        assert_eq!(s(shape::MOUTH_DIMPLE_LEFT), 0.45);
        assert!((s(shape::TONGUE_OUT) - 0.4).abs() < 1e-6);
        assert_eq!(s(shape::MOUTH_RAISER_LOWER), 0.8);
        assert!((s(shape::MOUTH_RAISER_UPPER) - 0.5).abs() < 1e-6);
        assert_eq!(s(shape::CHEEK_SUCK_LEFT), 0.35);
        assert_eq!(s(shape::CHEEK_SUCK_RIGHT), 0.35);
        assert_eq!(s(shape::TONGUE_ROLL), 0.15);
        // Never driven.
        assert_eq!(s(shape::MOUTH_PRESS_LEFT), 0.0);
        assert_eq!(s(shape::EYE_WIDE_LEFT), 0.0);
    }

    #[test]
    fn lip_sums_need_both_inputs_and_short_lists_do_nothing() {
        let mut t = Tracking::default();
        t.shapes[shape::JAW_OPEN] = 0.42;
        let mut w = lips();
        w[lip::MOUTH_APE_SHAPE] = None;
        apply_lip(&mut t, &w);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.42, "kept");
        assert!(!apply_lip(&mut t, &lips()[..30]).any());
    }

    #[test]
    fn status_codes() {
        assert_eq!(Status::from_code("5001"), Status::Eye);
        assert_eq!(Status::from_code("2498"), Status::Eye);
        assert_eq!(Status::from_code("5002"), Status::Lip);
        assert_eq!(Status::from_code("2499"), Status::Lip);
        assert_eq!(Status::from_code("2105"), Status::ServerState);
        assert_eq!(Status::from_code("1"), Status::Other);
        assert!(server_state_problem("0").is_none());
        assert!(server_state_problem("3").is_some());
    }
}
