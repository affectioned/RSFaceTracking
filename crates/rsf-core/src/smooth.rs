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

    #[test]
    fn off_is_untouched() {
        let mut s = EyeSmoother::new(Smoothing::Off);
        let mut tr = Tracking::default();
        tr.right.gaze = [0.3, -0.2];
        assert_eq!(s.apply(&tr, 0.0).right.gaze, [0.3, -0.2]);
    }
}
