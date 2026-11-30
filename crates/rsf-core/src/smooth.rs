//! Eye smoothing: the One Euro filter (Casiez, Roussel & Vogel, CHI
//! 2012). Slow motion gets a low cutoff (jitter disappears, the eyes
//! rest like real ones); fast motion raises the cutoff (a real glance
//! still lands quickly instead of drifting behind).
//!
//! Tester (Steam Frame): "the eyes are moving really fast and it looks
//! inhuman". Raw tracker samples twitch frame to frame; people's eyes
//! settle between movements.

use crate::tracking::Tracking;
use serde::{Deserialize, Serialize};

/// How much to smooth (a setting).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Smoothing {
    Off,
    Light,
    #[default]
    Natural,
    Heavy,
}

impl Smoothing {
    pub const ALL: [Smoothing; 4] = [
        Smoothing::Off,
        Smoothing::Light,
        Smoothing::Natural,
        Smoothing::Heavy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Smoothing::Off => "Off",
            Smoothing::Light => "Light",
            Smoothing::Natural => "Natural",
            Smoothing::Heavy => "Heavy",
        }
    }

    /// (gaze min cutoff Hz, gaze beta, lid min cutoff Hz, lid beta).
    /// Lids stay quicker than gaze: a blink must still read as a blink.
    fn params(self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Smoothing::Off => None,
            Smoothing::Light => Some((3.0, 0.5, 8.0, 1.0)),
            Smoothing::Natural => Some((1.2, 0.25, 5.0, 0.6)),
            Smoothing::Heavy => Some((0.5, 0.1, 3.0, 0.3)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct OneEuro {
    min_cutoff: f32,
    beta: f32,
    x: Option<f32>,
    dx: f32,
}

/// Cutoff for the speed estimate.
const D_CUTOFF: f32 = 1.0;

fn alpha(cutoff: f32, dt: f32) -> f32 {
    let tau = 1.0 / (std::f32::consts::TAU * cutoff);
    1.0 / (1.0 + tau / dt)
}

impl OneEuro {
    fn new(min_cutoff: f32, beta: f32) -> OneEuro {
        OneEuro {
            min_cutoff,
            beta,
            x: None,
            dx: 0.0,
        }
    }

    fn step(&mut self, v: f32, dt: f32) -> f32 {
        let Some(prev) = self.x else {
            self.x = Some(v);
            return v;
        };
        if dt <= 0.0 {
            return prev;
        }
        let d = (v - prev) / dt;
        self.dx += alpha(D_CUTOFF, dt) * (d - self.dx);
        let cutoff = self.min_cutoff + self.beta * self.dx.abs();
        let x = prev + alpha(cutoff, dt) * (v - prev);
        self.x = Some(x);
        x
    }
}

/// Smooths both eyes' gaze and openness.
#[derive(Clone, Debug, Default)]
pub struct EyeSmoother {
    /// left x, left y, right x, right y, left lid, right lid.
    f: Option<[OneEuro; 6]>,
    last: Option<f64>,
}

impl EyeSmoother {
    pub fn new(level: Smoothing) -> EyeSmoother {
        EyeSmoother {
            f: level.params().map(|(gc, gb, lc, lb)| {
                let g = OneEuro::new(gc, gb);
                let l = OneEuro::new(lc, lb);
                [g, g, g, g, l, l]
            }),
            last: None,
        }
    }

    /// The smoothed copy of `t` at time `now` (seconds).
    pub fn apply(&mut self, t: &Tracking, now: f64) -> Tracking {
        let Some(f) = self.f.as_mut() else {
            return t.clone();
        };
        // A long gap (tracker was off): start over, don't glide.
        let dt = match self.last {
            Some(l) if now - l < 0.5 => (now - l) as f32,
            _ => {
                for x in f.iter_mut() {
                    x.x = None;
                }
                0.0
            }
        };
        self.last = Some(now);
        let mut out = t.clone();
        out.left.gaze[0] = f[0].step(t.left.gaze[0], dt);
        out.left.gaze[1] = f[1].step(t.left.gaze[1], dt);
        out.right.gaze[0] = f[2].step(t.right.gaze[0], dt);
        out.right.gaze[1] = f[3].step(t.right.gaze[1], dt);
        out.left.openness = f[4].step(t.left.openness, dt);
        out.right.openness = f[5].step(t.right.openness, dt);
        out
    }
}

/// Face expression groups: the mouth (jaw, lips, mouth, tongue) has to
/// follow speech closely, the rest (brows, cheeks, nose, squint) can be
/// calmed more.
fn is_mouth(name: &str) -> bool {
    ["Jaw", "Mouth", "Lip", "Tongue"]
        .iter()
        .any(|p| name.starts_with(p))
}

impl Smoothing {
    /// One Euro (min cutoff Hz, beta) for the mouth and for the rest of
    /// the face. Higher betas than the eyes: talking moves the mouth
    /// fast, and fast movement must pass almost unfiltered (lip sync).
    fn face_params(self) -> Option<((f32, f32), (f32, f32))> {
        match self {
            Smoothing::Off => None,
            Smoothing::Light => Some(((8.0, 2.0), (4.0, 1.0))),
            Smoothing::Natural => Some(((5.0, 1.5), (2.5, 0.6))),
            Smoothing::Heavy => Some(((3.0, 1.0), (1.5, 0.4))),
        }
    }
}

/// Smooths the face expressions (all Unified Expressions shapes).
#[derive(Clone, Debug, Default)]
pub struct FaceSmoother {
    f: Option<Vec<OneEuro>>,
    last: Option<f64>,
}

impl FaceSmoother {
    pub fn new(level: Smoothing) -> FaceSmoother {
        FaceSmoother {
            f: level.face_params().map(|((mc, mb), (rc, rb))| {
                crate::tracking::SHAPE_NAMES
                    .iter()
                    .map(|n| {
                        if is_mouth(n) {
                            OneEuro::new(mc, mb)
                        } else {
                            OneEuro::new(rc, rb)
                        }
                    })
                    .collect()
            }),
            last: None,
        }
    }

    /// The smoothed copy of `t` at time `now` (seconds); eyes untouched.
    pub fn apply(&mut self, t: &Tracking, now: f64) -> Tracking {
        let Some(f) = self.f.as_mut() else {
            return t.clone();
        };
        let dt = match self.last {
            Some(l) if now - l < 0.5 => (now - l) as f32,
            _ => {
                for x in f.iter_mut() {
                    x.x = None;
                }
                0.0
            }
        };
        self.last = Some(now);
        let mut out = t.clone();
        for (i, x) in f.iter_mut().enumerate() {
            out.shapes[i] = x.step(t.shapes[i], dt);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(level: Smoothing, input: impl Fn(f64) -> f32, secs: f64) -> Vec<f32> {
        let mut s = EyeSmoother::new(level);
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < secs {
            let mut tr = Tracking::default();
            tr.left.gaze[0] = input(t);
            out.push(s.apply(&tr, t).left.gaze[0]);
            t += 0.01;
        }
        out
    }

    fn jitter(t: f64) -> f32 {
        // ±0.04 frame-to-frame noise around 0.2.
        0.2 + if ((t * 100.0).round() as i64) % 2 == 0 {
            0.04
        } else {
            -0.04
        }
    }

    #[test]
    fn jitter_is_calmed() {
        let raw = run(Smoothing::Off, jitter, 1.0);
        let calm = run(Smoothing::Natural, jitter, 1.0);
        let spread = |v: &[f32]| {
            let tail = &v[50..];
            tail.iter().cloned().fold(f32::MIN, f32::max)
                - tail.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(&raw) > 0.07);
        assert!(spread(&calm) < 0.02, "spread {}", spread(&calm));
    }

    #[test]
    fn a_real_glance_still_lands_quickly() {
        // A saccade: 0 → 0.6 at t = 0.2 s.
        let v = run(Smoothing::Natural, |t| if t < 0.2 { 0.0 } else { 0.6 }, 0.6);
        // 150 ms later it's most of the way there.
        assert!(v[35] > 0.45, "{}", v[35]);
        assert!(v[59] > 0.58);
    }

    #[test]
    fn blinks_stay_blinks() {
        let mut s = EyeSmoother::new(Smoothing::Natural);
        let mut lowest: f32 = 1.0;
        for i in 0..60 {
            let t = i as f64 * 0.01;
            let mut tr = Tracking::default();
            // Eyes shut for 120 ms.
            let shut = (0.2..0.32).contains(&t);
            tr.left.openness = if shut { 0.0 } else { 1.0 };
            lowest = lowest.min(s.apply(&tr, t).left.openness);
        }
        assert!(lowest < 0.2, "the blink reached {lowest}");
    }

    /// Runs one face shape through the face smoother at 100 Hz.
    fn run_face(level: Smoothing, shape: &str, input: impl Fn(f64) -> f32, secs: f64) -> Vec<f32> {
        let i = crate::tracking::SHAPE_NAMES
            .iter()
            .position(|n| *n == shape)
            .unwrap();
        let mut s = FaceSmoother::new(level);
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < secs {
            let mut tr = Tracking::default();
            tr.shapes[i] = input(t);
            out.push(s.apply(&tr, t).shapes[i]);
            t += 0.01;
        }
        out
    }

    fn spread(v: &[f32]) -> f32 {
        let tail = &v[50..];
        tail.iter().cloned().fold(f32::MIN, f32::max)
            - tail.iter().cloned().fold(f32::MAX, f32::min)
    }

    #[test]
    fn held_expressions_are_calmed() {
        // A held smile / brow with ±0.04 tracker noise.
        for level in [Smoothing::Light, Smoothing::Natural, Smoothing::Heavy] {
            let brow = run_face(level, "BrowInnerUpLeft", jitter, 1.0);
            let mouth = run_face(level, "MouthCornerPullRight", jitter, 1.0);
            assert!(spread(&brow) < 0.05, "{level:?} brow {}", spread(&brow));
            assert!(spread(&mouth) < 0.06, "{level:?} mouth {}", spread(&mouth));
        }
        // Natural calms it to well under half the raw noise.
        assert!(spread(&run_face(Smoothing::Natural, "CheekPuffLeft", jitter, 1.0)) < 0.03);
    }

    #[test]
    fn talking_keeps_up() {
        // The jaw opening for a syllable: 0 -> 0.7 at 0.2 s, closed again
        // at 0.35 s. Lip sync needs it there within a couple of frames.
        let v = run_face(
            Smoothing::Natural,
            "JawOpen",
            |t| if (0.2..0.35).contains(&t) { 0.7 } else { 0.0 },
            0.6,
        );
        assert!(v[23] > 0.5, "30 ms in: {}", v[23]);
        assert!(v[28] > 0.62, "80 ms in: {}", v[28]);
        assert!(v[40] < 0.2, "50 ms after closing: {}", v[40]);
        // Even Heavy gets most of the way within 50 ms.
        let h = run_face(
            Smoothing::Heavy,
            "JawOpen",
            |t| if t < 0.2 { 0.0 } else { 0.7 },
            0.4,
        );
        assert!(h[25] > 0.45, "heavy 50 ms in: {}", h[25]);
    }

    #[test]
    fn the_mouth_is_lighter_than_the_brows() {
        let step = |t: f64| if t < 0.2 { 0.0 } else { 0.6 };
        let mouth = run_face(Smoothing::Natural, "MouthStretchLeft", step, 0.4);
        let brow = run_face(Smoothing::Natural, "BrowLowererLeft", step, 0.4);
        assert!(
            mouth[23] > brow[23],
            "mouth {} brow {}",
            mouth[23],
            brow[23]
        );
    }

    #[test]
    fn face_off_is_untouched_and_eyes_are_left_alone() {
        let mut tr = Tracking::default();
        tr.shapes[5] = 0.42;
        tr.left.gaze = [0.3, 0.1];
        assert_eq!(
            FaceSmoother::new(Smoothing::Off).apply(&tr, 0.0).shapes[5],
            0.42
        );
        let mut s = FaceSmoother::new(Smoothing::Heavy);
        s.apply(&Tracking::default(), 0.0);
        assert_eq!(s.apply(&tr, 0.01).left.gaze, [0.3, 0.1]);
    }

    #[test]
    fn off_is_untouched() {
        let mut s = EyeSmoother::new(Smoothing::Off);
        let mut tr = Tracking::default();
        tr.right.gaze = [0.3, -0.2];
        assert_eq!(s.apply(&tr, 0.0).right.gaze, [0.3, -0.2]);
    }
}
