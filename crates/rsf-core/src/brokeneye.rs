//! BrokenEye (Pimax Crystal / Crystal Super and other Tobii headsets): its
//! "RAW API" over TCP.
//!
//! Wire format from BrokenEye's README (<https://github.com/ghostiam/BrokenEye>
//! @ 038d5260; the program is binary-only, nothing of it is used). Mapping
//! ported from its VRCFaceTracking module, VRCFTTobiiAdvanced
//! (<https://github.com/ghostiam/VRCFTTobiiAdvanced> @ a7516833, MIT,
//! Copyright (c) 2023 Vladislav Fursov (GhostIAm)): `TobiiAdvanced.cs`,
//! `EyeData.cs`, `LowPassFilter.cs`.
//!
//! ## Protocol (TCP 127.0.0.1:5555)
//!
//! The client sends one byte: `0x00` = eye data as JSON (`0x01` / `0x02`
//! would be left / right camera images). The server then streams frames:
//!
//! | off | size | type   | field                         |
//! |-----|------|--------|-------------------------------|
//! | 0   | 1    | u8     | id (echoes the request, 0)    |
//! | 1   | 4    | u32 LE | payload length                |
//! | 5   | len  | bytes  | UTF-8 JSON                    |
//!
//! JSON: `{"left": {...}, "right": {...}}`, each eye with
//! `gaze_direction_is_valid` (bool), `gaze_direction` ([x, y, z], unit;
//! Tobii's +x is the user's **left**), `pupil_diameter_is_valid`,
//! `pupil_diameter_mm` (-1 when invalid), `openness_is_valid`, `openness`
//! (0..1), and, from newer builds, `wide`, `squeeze`, `frown` (0..1).
//!
//! ## Mapping (as the module does)
//!
//! - gaze = (−x, y) of the direction (the module's `FlipXCoordinates`),
//!   only when valid;
//! - openness through a 15-sample moving average (which averages the last
//!   14 samples, starting from zeros: the module's `LowPassFilter`), only
//!   when valid;
//! - pupil mm passed through when valid;
//! - `wide` → EyeWide, BrowInnerUp, BrowOuterUp; `squeeze` → EyeSquint,
//!   BrowPinch, BrowLowerer (missing keys read 0, as in the module);
//!   `frown` is unused.
//!
//! Not ported: the module re-asserting VRCFaceTracking's minimum pupil size
//! (an internal of VRCFT's pupil normalisation).

use crate::tracking::{shape, Touched, Tracking};
use serde::Deserialize;

pub const PORT: u16 = 5555;
/// The request byte for eye data.
pub const REQUEST_EYES: u8 = 0x00;
/// A frame longer than this is garbage (eye JSON is well under 1 kB).
pub const MAX_FRAME: usize = 64 * 1024;
/// The module's default `noise_filter_samples`.
pub const FILTER_SAMPLES: usize = 15;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct EyeData {
    pub gaze_direction_is_valid: bool,
    pub gaze_direction: Vec<f32>,
    pub pupil_diameter_is_valid: bool,
    pub pupil_diameter_mm: f32,
    pub openness_is_valid: bool,
    pub openness: f32,
    pub wide: Option<f32>,
    pub squeeze: Option<f32>,
    pub frown: Option<f32>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Frame {
    pub left: EyeData,
    pub right: EyeData,
}

/// Parse one JSON payload.
pub fn parse(json: &[u8]) -> Option<Frame> {
    serde_json::from_slice(json).ok()
}

/// Splits the TCP byte stream into frames.
#[derive(Debug, Default)]
pub struct Framer {
    buf: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The server answered with another id.
    WrongId(u8),
    /// A length no eye frame would have.
    TooLong(usize),
}

impl Framer {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next complete payload, if one has arrived.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        if self.buf[0] != REQUEST_EYES {
            return Err(FrameError::WrongId(self.buf[0]));
        }
        let len = u32::from_le_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > MAX_FRAME {
            return Err(FrameError::TooLong(len));
        }
        if self.buf.len() < 5 + len {
            return Ok(None);
        }
        let payload = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        Ok(Some(payload))
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// The module's openness `LowPassFilter`: a ring of `samples - 1` values,
/// starting at 0, averaged.
#[derive(Clone, Debug)]
pub struct LowPass {
    ring: Vec<f32>,
    at: usize,
}

impl LowPass {
    pub fn new(samples: usize) -> LowPass {
        LowPass {
            ring: vec![0.0; samples.saturating_sub(1).max(1)],
            at: 0,
        }
    }

    pub fn filter(&mut self, v: f32) -> f32 {
        self.at = (self.at + 1) % self.ring.len();
        self.ring[self.at] = v;
        self.ring.iter().sum::<f32>() / self.ring.len() as f32
    }
}

/// Apply one frame without openness filtering.
pub fn apply(t: &mut Tracking, f: &Frame) -> Touched {
    apply_with(t, f, None)
}

/// Apply one frame the way the module does, openness filtered.
#[derive(Clone, Debug)]
pub struct Filtered {
    left: LowPass,
    right: LowPass,
}

impl Default for Filtered {
    fn default() -> Filtered {
        Filtered {
            left: LowPass::new(FILTER_SAMPLES),
            right: LowPass::new(FILTER_SAMPLES),
        }
    }
}

impl Filtered {
    pub fn apply(&mut self, t: &mut Tracking, f: &Frame) -> Touched {
        apply_with(t, f, Some((&mut self.left, &mut self.right)))
    }
}

fn apply_with(
    t: &mut Tracking,
    f: &Frame,
    mut filters: Option<(&mut LowPass, &mut LowPass)>,
) -> Touched {
    let mut touched = Touched {
        eyes: true,
        face: false,
    };
    for (left, d) in [(true, &f.left), (false, &f.right)] {
        let eye = if left { &mut t.left } else { &mut t.right };
        if d.gaze_direction_is_valid && d.gaze_direction.len() >= 2 {
            let (x, y) = (d.gaze_direction[0], d.gaze_direction[1]);
            if x.is_finite() && y.is_finite() {
                eye.gaze = [(-x).clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)];
            }
        }
        // The module filters every frame's openness, valid or not, and
        // uses the result only when valid.
        let open = if d.openness.is_finite() {
            d.openness
        } else {
            0.0
        };
        let open = match filters.as_mut() {
            Some((l, r)) => {
                if left {
                    l.filter(open)
                } else {
                    r.filter(open)
                }
            }
            None => open,
        };
        if d.openness_is_valid && d.openness.is_finite() {
            eye.openness = open.clamp(0.0, 1.0);
        }
        if d.pupil_diameter_is_valid && d.pupil_diameter_mm.is_finite() {
            eye.pupil_mm = d.pupil_diameter_mm.max(0.0);
        }
        let w = d
            .wide
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let s = d
            .squeeze
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let (wide, inner, outer, squint, pinch, lower) = if left {
            (
                shape::EYE_WIDE_LEFT,
                shape::BROW_INNER_UP_LEFT,
                shape::BROW_OUTER_UP_LEFT,
                shape::EYE_SQUINT_LEFT,
                shape::BROW_PINCH_LEFT,
                shape::BROW_LOWERER_LEFT,
            )
        } else {
            (
                shape::EYE_WIDE_RIGHT,
                shape::BROW_INNER_UP_RIGHT,
                shape::BROW_OUTER_UP_RIGHT,
                shape::EYE_SQUINT_RIGHT,
                shape::BROW_PINCH_RIGHT,
                shape::BROW_LOWERER_RIGHT,
            )
        };
        for i in [wide, inner, outer] {
            t.shapes[i] = w;
        }
        for i in [squint, pinch, lower] {
            t.shapes[i] = s;
        }
        if d.wide.is_some() || d.squeeze.is_some() {
            touched.face = true;
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = r#"{
      "left": {"gaze_direction_is_valid": true, "gaze_direction": [0.2, -0.1, 0.97],
               "pupil_diameter_is_valid": true, "pupil_diameter_mm": 3.5,
               "pupil_position_on_image_is_valid": false, "pupil_position_on_image": [-1, -1],
               "openness_is_valid": true, "openness": 1},
      "right": {"gaze_direction_is_valid": false, "gaze_direction": [0, 0, 0],
                "pupil_diameter_is_valid": false, "pupil_diameter_mm": -1,
                "pupil_position_on_image_is_valid": false, "pupil_position_on_image": [-1, -1],
                "openness_is_valid": true, "openness": 0.25}
    }"#;

    fn framed(json: &str) -> Vec<u8> {
        let mut b = vec![0u8];
        b.extend_from_slice(&(json.len() as u32).to_le_bytes());
        b.extend_from_slice(json.as_bytes());
        b
    }

    #[test]
    fn readme_frame_maps_like_the_module() {
        let f = parse(README.as_bytes()).expect("parses");
        let mut t = Tracking::default();
        t.right.gaze = [0.3, 0.3];
        let tch = apply(&mut t, &f);
        assert_eq!(
            tch,
            Touched {
                eyes: true,
                face: false
            }
        );
        assert_eq!(t.left.gaze, [-0.2, -0.1], "x flipped");
        assert_eq!(t.right.gaze, [0.3, 0.3], "invalid gaze holds");
        assert_eq!(t.left.pupil_mm, 3.5);
        assert_eq!(t.right.pupil_mm, 0.0, "invalid pupil not used");
        assert_eq!(t.left.openness, 1.0);
        assert_eq!(t.right.openness, 0.25);
    }

    #[test]
    fn wide_and_squeeze_drive_eye_and_brow_shapes() {
        let json = r#"{"left": {"openness_is_valid": true, "openness": 1, "wide": 0.6, "squeeze": 0.1},
                       "right": {"openness_is_valid": true, "openness": 1, "squeeze": 0.4, "frown": 1}}"#;
        let mut t = Tracking::default();
        let tch = apply(&mut t, &parse(json.as_bytes()).unwrap());
        assert!(tch.eyes && tch.face);
        for i in [
            shape::EYE_WIDE_LEFT,
            shape::BROW_INNER_UP_LEFT,
            shape::BROW_OUTER_UP_LEFT,
        ] {
            assert_eq!(t.shapes[i], 0.6);
        }
        assert_eq!(t.shapes[shape::EYE_SQUINT_LEFT], 0.1);
        for i in [
            shape::EYE_SQUINT_RIGHT,
            shape::BROW_PINCH_RIGHT,
            shape::BROW_LOWERER_RIGHT,
        ] {
            assert_eq!(t.shapes[i], 0.4);
        }
        assert_eq!(t.shapes[shape::EYE_WIDE_RIGHT], 0.0);
    }

    #[test]
    fn openness_filter_is_a_14_sample_average_from_zero() {
        let mut lp = LowPass::new(15);
        assert!((lp.filter(1.0) - 1.0 / 14.0).abs() < 1e-6);
        for _ in 0..13 {
            lp.filter(1.0);
        }
        assert!((lp.filter(1.0) - 1.0).abs() < 1e-6);
        assert!((lp.filter(0.0) - 13.0 / 14.0).abs() < 1e-6);

        let f = parse(README.as_bytes()).unwrap();
        let mut filt = Filtered::default();
        let mut t = Tracking::default();
        filt.apply(&mut t, &f);
        assert!((t.left.openness - 1.0 / 14.0).abs() < 1e-6);
        for _ in 0..20 {
            filt.apply(&mut t, &f);
        }
        assert!((t.left.openness - 1.0).abs() < 1e-5);
        assert!((t.right.openness - 0.25).abs() < 1e-5);
    }

    #[test]
    fn frames_are_split_from_the_stream() {
        let mut fr = Framer::default();
        let a = framed(README);
        let b = framed(r#"{"left":{},"right":{}}"#);
        let mut all = a.clone();
        all.extend(&b);
        // Byte by byte: nothing until a frame is complete.
        for (i, byte) in all.iter().enumerate() {
            fr.push(&[*byte]);
            let got = fr.next_frame().unwrap();
            if i + 1 == a.len() {
                assert_eq!(got.as_deref(), Some(README.as_bytes()));
            } else if i + 1 == all.len() {
                let f = parse(&got.unwrap()).unwrap();
                assert_eq!(f.left, EyeData::default());
            } else {
                assert_eq!(got, None, "at {i}");
            }
        }
    }

    #[test]
    fn bad_streams_and_json_are_rejected() {
        let mut fr = Framer::default();
        fr.push(&[1, 0, 0, 0, 0]);
        assert_eq!(fr.next_frame(), Err(FrameError::WrongId(1)));
        let mut fr = Framer::default();
        fr.push(&[0, 0xFF, 0xFF, 0xFF, 0x7F]);
        assert!(matches!(fr.next_frame(), Err(FrameError::TooLong(_))));
        assert!(parse(b"not json").is_none());
        assert!(parse(br#"{"left":{}}"#).is_none(), "both eyes required");
        assert!(parse(br#"{"left":{"openness":"x"},"right":{}}"#).is_none());
        // Short or NaN-free garbage values don't move anything.
        let mut t = Tracking::default();
        let f = parse(
            br#"{"left":{"gaze_direction_is_valid":true,"gaze_direction":[0.5]},"right":{}}"#,
        )
        .unwrap();
        apply(&mut t, &f);
        assert_eq!(t.left.gaze, [0.0, 0.0], "a one-element gaze is ignored");
    }
}
