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

/// Unified Expressions indices (enum order) of the eye shapes.
pub mod shape {
    pub const EYE_SQUINT_RIGHT: usize = 0;
    pub const EYE_SQUINT_LEFT: usize = 1;
    pub const EYE_WIDE_RIGHT: usize = 2;
    pub const EYE_WIDE_LEFT: usize = 3;
}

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
}

impl Default for Tracking {
    fn default() -> Tracking {
        Tracking {
            left: Eye::default(),
            right: Eye::default(),
            shapes: [0.0; SHAPES],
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
        let (l, r) = (&self.left, &self.right);
        let mut out = [0u8; 102];
        // Right eye: look out / in / up / down, closed.
        out[0] = b(r.gaze[0]);
        out[1] = b(-r.gaze[0]);
        out[2] = b(r.gaze[1]);
        out[3] = b(-r.gaze[1]);
        out[8] = b(1.0 - r.openness);
        // Left eye: mirrored horizontally.
        out[4] = b(-l.gaze[0]);
        out[5] = b(l.gaze[0]);
        out[6] = b(l.gaze[1]);
        out[7] = b(-l.gaze[1]);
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
