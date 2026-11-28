//! Bigscreen Beyond 2e eye tracking.
//!
//! Bigscreen's eye-tracking client (with its "VRCFT" output on) keeps a
//! session-local shared-memory block named `VRCFTMemmapData` up to date.
//! Read from its layout (interoperability; Bigscreen's module has no
//! licence and isn't used). Little-endian, C layout, 8-byte packing:
//!
//! | offset | type    | field                              |
//! |--------|---------|------------------------------------|
//! | 0      | f32 × 3 | left gaze direction (head space)   |
//! | 12     | f32 × 3 | right gaze direction               |
//! | 24     | f32 × 3 | combined gaze direction (unused)   |
//! | 36     | f32     | confidence (unused)                |
//! | 40     | i64     | timestamp (unused, units unknown)  |
//! | 48     | i32     | valid (1 = valid; not during blinks)|
//! | 52     | f32 × 2 | left / right closed amount 0..1    | (Oct 2025+)
//! | 60     | f32 × 2 | left / right pupil diameter, mm    | (Nov 2026+)
//!
//! Head space is +x right, +y up, forward -z. Gaze is turned into the
//! tangents the rest of the app uses (1.0 = 45°), which is what
//! VRCFaceTracking's gaze means.

use crate::tracking::{Eye, Tracking};

/// Smallest block worth reading (gaze + valid flag).
pub const MIN_LEN: usize = 52;
/// No change in the block for this long: the tracker isn't running.
pub const STALE_S: f64 = 0.75;

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn vec_at(b: &[u8], at: usize) -> Option<[f32; 3]> {
    Some([f32_at(b, at)?, f32_at(b, at + 4)?, f32_at(b, at + 8)?])
}

/// Direction → gaze tangents (x right, y up), each clamped to ±1.
fn gaze(d: [f32; 3]) -> Option<[f32; 2]> {
    let [x, y, z] = d;
    if !(x.is_finite() && y.is_finite() && z.is_finite()) || z >= -1e-4 {
        return None; // behind or sideways: not a real gaze
    }
    let flat = (x * x + z * z).sqrt();
    Some([(x / -z).clamp(-1.0, 1.0), (y / flat).clamp(-1.0, 1.0)])
}

/// Apply one snapshot of the block. Returns false if it isn't usable.
/// During blinks (valid != 1) only the lids move; gaze holds.
pub fn apply(t: &mut Tracking, b: &[u8]) -> bool {
    if b.len() < MIN_LEN {
        return false;
    }
    let valid = i32::from_le_bytes([b[48], b[49], b[50], b[51]]) == 1;
    let openness = |at: usize| {
        f32_at(b, at)
            .filter(|v| v.is_finite())
            .map(|c| (1.0 - c).clamp(0.0, 1.0))
    };
    let pupil = |at: usize| f32_at(b, at).filter(|v| v.is_finite() && *v > 0.0);
    let mut touched = false;
    for (eye, dir_at, closed_at, pupil_at) in [(0usize, 0usize, 52usize, 60usize), (1, 12, 56, 64)]
    {
        let e: &mut Eye = if eye == 0 { &mut t.left } else { &mut t.right };
        if valid {
            if let Some(g) = vec_at(b, dir_at).and_then(gaze) {
                e.gaze = g;
                touched = true;
            }
            if let Some(mm) = pupil(pupil_at) {
                e.pupil_mm = mm;
            }
        }
        if let Some(o) = openness(closed_at) {
            e.openness = o;
            touched = true;
        } else if !valid {
            // Old block without lids: a blink reads as closed.
            e.openness = 0.0;
            touched = true;
        }
    }
    touched
}

/// Is the block still being written? Compares raw bytes between reads
/// (tracker noise changes them every sample).
#[derive(Debug, Default)]
pub struct Freshness {
    last: Vec<u8>,
    changed_at: f64,
}

impl Freshness {
    pub fn update(&mut self, b: &[u8], now: f64) -> bool {
        if b != self.last.as_slice() {
            self.last = b.to_vec();
            self.changed_at = now;
        }
        now - self.changed_at <= STALE_S
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(
        left: [f32; 3],
        right: [f32; 3],
        valid: i32,
        closed: Option<[f32; 2]>,
        pupils: Option<[f32; 2]>,
    ) -> Vec<u8> {
        let mut b = Vec::new();
        for v in left.iter().chain(&right).chain(&[0.0, 0.0, -1.0]) {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&0.9f32.to_le_bytes()); // confidence
        b.extend_from_slice(&123i64.to_le_bytes()); // timestamp
        b.extend_from_slice(&valid.to_le_bytes());
        if let Some(c) = closed {
            for v in c {
                b.extend_from_slice(&v.to_le_bytes());
            }
            if let Some(p) = pupils {
                for v in p {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(&[0; 4]); // padding to 72
            }
        }
        b
    }

    #[test]
    fn layout_sizes_match_the_three_versions() {
        assert_eq!(block([0.0; 3], [0.0; 3], 1, None, None).len(), 52);
        assert_eq!(block([0.0; 3], [0.0; 3], 1, Some([0.0; 2]), None).len(), 60);
        assert_eq!(
            block([0.0; 3], [0.0; 3], 1, Some([0.0; 2]), Some([0.0; 2])).len(),
            72
        );
    }

    #[test]
    fn gaze_lids_and_pupils_are_read() {
        let mut t = Tracking::default();
        // Left eye 45° right and level; right eye straight up 45°.
        let r2 = std::f32::consts::FRAC_1_SQRT_2;
        let b = block(
            [r2, 0.0, -r2],
            [0.0, r2, -r2],
            1,
            Some([0.25, 1.0]),
            Some([4.0, 4.5]),
        );
        assert!(apply(&mut t, &b));
        assert!(
            (t.left.gaze[0] - 1.0).abs() < 1e-5 && t.left.gaze[1].abs() < 1e-5,
            "{:?}",
            t.left.gaze
        );
        assert!(
            t.right.gaze[0].abs() < 1e-5 && (t.right.gaze[1] - 1.0).abs() < 1e-5,
            "{:?}",
            t.right.gaze
        );
        assert_eq!(t.left.openness, 0.75);
        assert_eq!(t.right.openness, 0.0);
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (4.0, 4.5));
    }

    #[test]
    fn blinks_hold_the_gaze() {
        let mut t = Tracking::default();
        apply(
            &mut t,
            &block(
                [0.1, 0.0, -1.0],
                [0.1, 0.0, -1.0],
                1,
                Some([0.0, 0.0]),
                None,
            ),
        );
        let before = t.left.gaze;
        apply(
            &mut t,
            &block(
                [0.9, 0.9, -0.1],
                [0.9, 0.9, -0.1],
                0,
                Some([1.0, 1.0]),
                None,
            ),
        );
        assert_eq!(t.left.gaze, before, "gaze holds through a blink");
        assert_eq!(t.left.openness, 0.0, "lids still move");
        // The oldest layout has no lids: an invalid sample reads as closed.
        let mut t = Tracking::default();
        apply(
            &mut t,
            &block([0.0, 0.0, -1.0], [0.0, 0.0, -1.0], 0, None, None),
        );
        assert_eq!(t.left.openness, 0.0);
    }

    #[test]
    fn short_or_garbage_blocks_are_rejected() {
        let mut t = Tracking::default();
        assert!(!apply(&mut t, &[0u8; 20]));
        apply(
            &mut t,
            &block([f32::NAN, 0.0, -1.0], [0.0, 0.0, 1.0], 1, None, None),
        );
        assert_eq!(t.left.gaze, [0.0, 0.0], "NaN and backward gaze ignored");
    }

    #[test]
    fn a_block_that_stops_changing_goes_stale() {
        let mut f = Freshness::default();
        assert!(f.update(b"aaaa", 0.0));
        assert!(f.update(b"aaaa", 0.5));
        assert!(!f.update(b"aaaa", 1.0));
        assert!(f.update(b"aaab", 1.1));
    }
}
