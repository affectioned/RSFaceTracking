//! Face preview: a simple drawn face driven by the Unified Expressions
//! shapes (brows, eyes, cheeks, mouth, jaw, tongue), and the most active
//! shapes as bars. Mirror view like the eyes: your right on the left.
//!
//! The mixes follow VRCFaceTracking's simplified expressions (brows up =
//! 0.6 outer + 0.4 inner, smile = 0.8 corner pull + 0.2 slant, sad = the
//! larger of frown and stretch), so what you see matches what avatars get.

use crate::theme::*;
use egui::{pos2, vec2, Color32, Pos2, Stroke};
use rsf_core::tracking::{Tracking, SHAPE_NAMES};

/// A shape's weight by its VRCFaceTracking name (0 if unknown).
pub fn w(t: &Tracking, name: &str) -> f32 {
    SHAPE_NAMES
        .iter()
        .position(|n| *n == name)
        .map_or(0.0, |i| t.shapes[i].clamp(0.0, 1.0))
}

/// Per side: `side("Brow", "InnerUp")` → BrowInnerUpRight / Left.
fn lr(t: &Tracking, name: &str) -> [f32; 2] {
    [w(t, &format!("{name}Right")), w(t, &format!("{name}Left"))]
}

/// The first four shapes are the eyes' squint / wide, drawn with the eyes.
const EYE_SHAPES: usize = 4;

/// Any face shape (not the eyes) moving?
pub fn has_face(t: &Tracking) -> bool {
    t.shapes[EYE_SHAPES..].iter().any(|v| *v > 0.01)
}

/// The `n` strongest face shapes (eyes excluded), strongest first.
pub fn top_shapes(t: &Tracking, n: usize) -> Vec<(&'static str, f32)> {
    let mut v: Vec<(&'static str, f32)> = SHAPE_NAMES
        .iter()
        .zip(t.shapes.iter())
        .skip(EYE_SHAPES)
        .filter(|(_, w)| **w > 0.01)
        .map(|(n, w)| (*n, w.clamp(0.0, 1.0)))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(n);
    v
}

/// "MouthCornerPullLeft" → "Mouth corner pull left".
pub fn pretty(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn quad(a: Pos2, c: Pos2, b: Pos2, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            pos2(
                u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
            )
        })
        .collect()
}

/// Draw the face filling `area`: a soft, emoji-like face (filled disc,
/// pill eyes, short brows, a mouth curve, blush), not a realistic one
/// (tester: the outlined face with almond eyes "looks creepy").
pub fn draw(p: &egui::Painter, area: egui::Rect, t: &Tracking, live: bool) {
    let ink = if live { ACCENT } else { FG_FAINT };
    let c = area.center();
    let r = area.width().min(area.height()) * 0.48;

    // The face: one soft disc, no outline.
    p.circle_filled(c, r, BG_HOVER);

    // Mirror view: screen-left is your right. Index 0 = right, 1 = left.
    let side_x = |i: usize| if i == 0 { -1.0 } else { 1.0 };

    // Brows: up = 0.6 outer + 0.4 inner; down = 0.75 lowerer + 0.25 pinch.
    let inner_up = lr(t, "BrowInnerUp");
    let outer_up = lr(t, "BrowOuterUp");
    let lower = lr(t, "BrowLowerer");
    let pinch = lr(t, "BrowPinch");
    for i in 0..2 {
        let sx = side_x(i);
        let up = outer_up[i] * 0.6 + inner_up[i] * 0.4;
        let down = lower[i] * 0.75 + pinch[i] * 0.25;
        let y = c.y - r * 0.40 - up * r * 0.12 + down * r * 0.08;
        // Worried: inner end up; angry: inner end down.
        let tilt = (inner_up[i] - down) * r * 0.08;
        let inner = pos2(c.x + sx * r * 0.14, y - tilt);
        let outer = pos2(c.x + sx * r * 0.42, y);
        p.line_segment([inner, outer], Stroke::new(r * 0.07, ink));
    }

    // Eyes: pills that squash as you close them; the dot inside follows
    // the gaze a little.
    for (i, e) in [&t.right, &t.left].into_iter().enumerate() {
        let sx = side_x(i);
        let wide = if i == 0 {
            w(t, "EyeWideRight")
        } else {
            w(t, "EyeWideLeft")
        };
        let open = (e.openness + wide * 0.25).clamp(0.0, 1.25);
        let ec = pos2(c.x + sx * r * 0.30, c.y - r * 0.14);
        let half_w = r * 0.085;
        let half_h = (r * 0.16 * open).max(r * 0.025);
        if open < 0.15 {
            // Closed: a gentle downward arc, like a sleeping emoji.
            let arc = quad(
                pos2(ec.x - r * 0.11, ec.y),
                pos2(ec.x, ec.y + r * 0.07),
                pos2(ec.x + r * 0.11, ec.y),
                10,
            );
            p.add(egui::Shape::line(arc, Stroke::new(r * 0.05, ink)));
            continue;
        }
        let gx = e.gaze[0].clamp(-1.0, 1.0) * r * 0.05;
        let gy = -e.gaze[1].clamp(-1.0, 1.0) * r * 0.04;
        let rect =
            egui::Rect::from_center_size(ec + vec2(gx, gy), vec2(half_w * 2.0, half_h * 2.0));
        p.rect_filled(rect, half_w, ink);
    }

    // Blush: cheek squint and puff warm the cheeks; puff also widens them.
    let squint = lr(t, "CheekSquint");
    let puff = lr(t, "CheekPuff");
    for i in 0..2 {
        let a = (squint[i] * 0.7 + puff[i]).clamp(0.0, 1.0);
        if a > 0.03 {
            let sx = side_x(i);
            let cc = pos2(c.x + sx * r * (0.52 + puff[i] * 0.06), c.y + r * 0.14);
            let blush = Color32::from_rgba_unmultiplied(0xE8, 0x8F, 0xA2, (40.0 + 110.0 * a) as u8);
            p.circle_filled(cc, r * (0.10 + 0.06 * puff[i]), blush);
        }
    }

    // Mouth: corners lift with a smile and drop when sad; the jaw opens it.
    let jaw = w(t, "JawOpen");
    let closed = w(t, "MouthClosed");
    let open = (jaw - closed * 0.8).clamp(0.0, 1.0);
    let smile = {
        let pull = lr(t, "MouthCornerPull");
        let slant = lr(t, "MouthCornerSlant");
        [
            pull[0] * 0.8 + slant[0] * 0.2,
            pull[1] * 0.8 + slant[1] * 0.2,
        ]
    };
    let sad = {
        let frown = lr(t, "MouthFrown");
        let stretch = lr(t, "MouthStretch");
        [frown[0].max(stretch[0]), frown[1].max(stretch[1])]
    };
    let pucker = (lr(t, "LipPuckerUpper").iter().sum::<f32>()
        + lr(t, "LipPuckerLower").iter().sum::<f32>())
        / 4.0;
    let funnel = (lr(t, "LipFunnelUpper").iter().sum::<f32>()
        + lr(t, "LipFunnelLower").iter().sum::<f32>())
        / 4.0;
    let mx = {
        let right = (w(t, "MouthUpperRight") + w(t, "MouthLowerRight")) / 2.0;
        let left = (w(t, "MouthUpperLeft") + w(t, "MouthLowerLeft")) / 2.0;
        (left - right) * r * 0.10 + (w(t, "JawLeft") - w(t, "JawRight")) * r * 0.06
    };
    let my = c.y + r * 0.38;
    let half = r * 0.26 * (1.0 - pucker * 0.55 - funnel * 0.35);
    let corner = |i: usize| {
        pos2(
            c.x + mx + side_x(i) * half,
            my - (smile[i] - sad[i]) * r * 0.10,
        )
    };
    let (cr, cl) = (corner(0), corner(1));
    // Resting mouth is a soft smile; sad flips the curve.
    let mood = (smile[0] + smile[1]) / 2.0 - (sad[0] + sad[1]) / 2.0;
    let curve = r * (0.05 + 0.08 * mood);
    let mid_top = pos2(c.x + mx, my + curve - r * 0.02);
    let stroke = Stroke::new(r * 0.06, ink);
    if open > 0.06 || funnel > 0.15 {
        // Open: a filled rounded mouth.
        let depth = r * (0.06 + 0.30 * open + 0.10 * funnel);
        let mut pts = quad(cr, mid_top, cl, 14);
        pts.extend(quad(cl, pos2(c.x + mx, my + curve + depth), cr, 14));
        p.add(egui::Shape::convex_polygon(
            pts,
            Color32::from_rgb(0x3A, 0x1C, 0x26),
            stroke,
        ));
        // Tongue.
        let tongue = w(t, "TongueOut");
        if tongue > 0.05 {
            let tc = pos2(
                c.x + mx + (w(t, "TongueLeft") - w(t, "TongueRight")) * r * 0.06,
                my + curve + depth * 0.75,
            );
            let tr = vec2(r * 0.11, r * (0.05 + 0.07 * tongue));
            let pts: Vec<Pos2> = (0..20)
                .map(|k| {
                    let a = k as f32 / 20.0 * std::f32::consts::TAU;
                    tc + vec2(a.cos() * tr.x, a.sin() * tr.y)
                })
                .collect();
            p.add(egui::Shape::convex_polygon(
                pts,
                Color32::from_rgb(0xD9, 0x6A, 0x80),
                Stroke::NONE,
            ));
        }
    } else {
        p.add(egui::Shape::line(quad(cr, mid_top, cl, 14), stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_weights_and_tops_skip_the_eyes() {
        let mut t = Tracking::default();
        let jaw = SHAPE_NAMES.iter().position(|n| *n == "JawOpen").unwrap();
        let smile = SHAPE_NAMES
            .iter()
            .position(|n| *n == "MouthCornerPullLeft")
            .unwrap();
        t.shapes[jaw] = 0.7;
        t.shapes[smile] = 0.4;
        t.shapes[0] = 0.9; // an eye squint: shown with the eyes, not here
        assert_eq!(w(&t, "JawOpen"), 0.7);
        assert_eq!(w(&t, "NoSuchShape"), 0.0);
        assert!(has_face(&t));
        let top = top_shapes(&t, 6);
        assert_eq!(top, vec![("JawOpen", 0.7), ("MouthCornerPullLeft", 0.4)]);
        assert_eq!(pretty("MouthCornerPullLeft"), "Mouth corner pull left");
        assert!(!has_face(&Tracking::default()));
    }
}
