//! Face preview: a simple drawn face driven by the Unified Expressions
//! shapes (brows, eyes, cheeks, mouth, jaw, tongue), and the most active
//! shapes as bars. Mirror view like the eyes: your right on the left.
//!
//! The mixes follow VRCFaceTracking's simplified expressions (brows up =
//! 0.6 outer + 0.4 inner, smile = 0.8 corner pull + 0.2 slant, sad = the
//! larger of frown and stretch), so what you see matches what avatars get.

use crate::theme::*;
use egui::{pos2, vec2, Color32, Pos2, Stroke};
use rsf_core::tracking::{Eye, Tracking, SHAPE_NAMES};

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

/// Draw the face filling `area`.
pub fn draw(p: &egui::Painter, area: egui::Rect, t: &Tracking, live: bool) {
    let color = if live { ACCENT } else { FG_FAINT };
    let thin = Stroke::new(2.0_f32, FG_FAINT);
    let line = Stroke::new(3.0_f32, color);
    let c = area.center();
    let s = area.height().min(area.width() * 1.25) / 2.0; // half the face height
    let hw = s * 0.74; // half width

    // Head.
    let head: Vec<Pos2> = (0..64)
        .map(|i| {
            let a = i as f32 / 64.0 * std::f32::consts::TAU;
            // Narrower towards the chin.
            let squeeze = if a.sin() > 0.0 {
                1.0 - 0.18 * a.sin()
            } else {
                1.0
            };
            c + vec2(a.cos() * hw * squeeze, a.sin() * s * 0.97)
        })
        .collect();
    p.add(egui::Shape::closed_line(head, thin));

    // Mirror view: screen-left is your right. Index 0 = right, 1 = left.
    let side_x = |i: usize| if i == 0 { -1.0 } else { 1.0 };

    // Brows: up = 0.6 outer + 0.4 inner; down = 0.75 lowerer + 0.25 pinch.
    let inner_up = lr(t, "BrowInnerUp");
    let outer_up = lr(t, "BrowOuterUp");
    let lower = lr(t, "BrowLowerer");
    let pinch = lr(t, "BrowPinch");
    for i in 0..2 {
        let sx = side_x(i);
        let base_y = c.y - s * 0.42;
        let down = lower[i] * 0.75 + pinch[i] * 0.25;
        let inner = pos2(
            c.x + sx * hw * 0.16 + -sx * pinch[i] * hw * 0.05,
            base_y - inner_up[i] * s * 0.14 + down * s * 0.10,
        );
        let outer = pos2(
            c.x + sx * hw * 0.62,
            base_y - outer_up[i] * s * 0.14 + down * s * 0.04,
        );
        let mid = pos2(
            (inner.x + outer.x) / 2.0,
            (inner.y + outer.y) / 2.0 - s * 0.04,
        );
        p.add(egui::Shape::line(quad(inner, mid, outer, 12), line));
    }

    // Eyes (smaller copies of the eye card's).
    let eye_w = hw * 0.62;
    for (i, e) in [&t.right, &t.left].into_iter().enumerate() {
        let sx = side_x(i);
        let wide = if i == 0 {
            w(t, "EyeWideRight")
        } else {
            w(t, "EyeWideLeft")
        };
        let ec = pos2(c.x + sx * hw * 0.39, c.y - s * 0.22);
        eye(p, ec, eye_w / 2.0, e, wide, color);
    }

    // Nose, with a sneer lift.
    let sneer = lr(t, "NoseSneer");
    let ny = c.y + s * 0.08 - (sneer[0] + sneer[1]) * s * 0.03;
    p.add(egui::Shape::line(
        vec![
            pos2(c.x, c.y - s * 0.08),
            pos2(c.x - hw * 0.06, ny),
            pos2(c.x + hw * 0.04, ny),
        ],
        thin,
    ));

    // Cheeks: puff out as circles, suck in as a short inward line.
    let puff = lr(t, "CheekPuff");
    let suck = lr(t, "CheekSuck");
    for i in 0..2 {
        let sx = side_x(i);
        let cc = pos2(c.x + sx * hw * 0.66, c.y + s * 0.18);
        if puff[i] > 0.02 {
            p.circle_stroke(cc, s * (0.06 + 0.12 * puff[i]), Stroke::new(2.0_f32, color));
        }
        if suck[i] > 0.02 {
            let d = sx * suck[i] * hw * 0.08;
            p.add(egui::Shape::line(
                vec![
                    pos2(cc.x, cc.y - s * 0.08),
                    pos2(cc.x - d, cc.y),
                    pos2(cc.x, cc.y + s * 0.08),
                ],
                Stroke::new(2.0_f32, color),
            ));
        }
    }

    // Mouth.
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
    let stretch = lr(t, "MouthStretch");
    let pucker = (lr(t, "LipPuckerUpper").iter().sum::<f32>()
        + lr(t, "LipPuckerLower").iter().sum::<f32>())
        / 4.0;
    let funnel = (lr(t, "LipFunnelUpper").iter().sum::<f32>()
        + lr(t, "LipFunnelLower").iter().sum::<f32>())
        / 4.0;
    let upper_up = lr(t, "MouthUpperUp");
    let lower_down = lr(t, "MouthLowerDown");
    // Whole mouth sideways (your right = screen left).
    let mx = {
        let r = (w(t, "MouthUpperRight") + w(t, "MouthLowerRight")) / 2.0;
        let l = (w(t, "MouthUpperLeft") + w(t, "MouthLowerLeft")) / 2.0;
        (l - r) * hw * 0.18
    };
    let jaw_x = (w(t, "JawLeft") - w(t, "JawRight")) * hw * 0.12;
    let mouth_y = c.y + s * 0.42;
    let half = hw * 0.36 * (1.0 + (stretch[0] + stretch[1]) * 0.1 - pucker * 0.45 - funnel * 0.25);
    let corner = |i: usize| {
        let sx = side_x(i);
        pos2(
            c.x + mx + sx * half,
            mouth_y - smile[i] * s * 0.12 + sad[i] * s * 0.10,
        )
    };
    let (cr, cl) = (corner(0), corner(1));
    let top = pos2(
        c.x + mx,
        mouth_y - s * 0.03 - (upper_up[0] + upper_up[1]) * s * 0.05 - funnel * s * 0.04,
    );
    let bottom = pos2(
        c.x + mx + jaw_x,
        mouth_y
            + s * 0.03
            + open * s * 0.30
            + (lower_down[0] + lower_down[1]) * s * 0.04
            + funnel * s * 0.05,
    );
    let upper = quad(cr, top, cl, 16);
    let mut lower = quad(cl, bottom, cr, 16);
    let mut mouth = upper.clone();
    mouth.append(&mut lower);
    if open > 0.05 || funnel > 0.1 {
        p.add(egui::Shape::convex_polygon(
            mouth.clone(),
            Color32::from_rgba_unmultiplied(0x10, 0x08, 0x0C, 220),
            Stroke::NONE,
        ));
    }
    p.add(egui::Shape::closed_line(mouth, line));

    // Tongue.
    let tongue = w(t, "TongueOut");
    if tongue > 0.05 {
        let tx = (w(t, "TongueLeft") - w(t, "TongueRight")) * hw * 0.1;
        let tc = pos2(c.x + mx + tx, bottom.y + s * 0.02 + tongue * s * 0.08);
        let r = vec2(hw * 0.14, s * (0.04 + 0.08 * tongue));
        let pts: Vec<Pos2> = (0..24)
            .map(|i| {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                tc + vec2(a.cos() * r.x, a.sin() * r.y)
            })
            .collect();
        p.add(egui::Shape::convex_polygon(
            pts,
            Color32::from_rgb(0xD9, 0x6A, 0x80),
            Stroke::NONE,
        ));
    }
}

/// A small almond eye (the eye card's look, scaled down).
fn eye(p: &egui::Painter, c: Pos2, half_w: f32, e: &Eye, widen: f32, color: Color32) {
    let open = (e.openness + widen * 0.3).clamp(0.0, 1.3);
    let half_h = half_w * 0.5 * open;
    let stroke = Stroke::new(2.5_f32, color);
    let n = 16;
    if open < 0.12 {
        let lid = quad(
            pos2(c.x - half_w * 0.85, c.y),
            pos2(c.x, c.y + half_w * 0.3),
            pos2(c.x + half_w * 0.85, c.y),
            n,
        );
        p.add(egui::Shape::line(lid, stroke));
        return;
    }
    let mut pts = quad(
        pos2(c.x - half_w, c.y),
        pos2(c.x, c.y - half_h * 2.0),
        pos2(c.x + half_w, c.y),
        n,
    );
    pts.extend(quad(
        pos2(c.x + half_w, c.y),
        pos2(c.x, c.y + half_h * 2.0),
        pos2(c.x - half_w, c.y),
        n,
    ));
    p.add(egui::Shape::closed_line(pts, stroke));
    if open > 0.15 {
        let pc = c + vec2(
            e.gaze[0] * half_w * 0.5,
            (-e.gaze[1] * half_h * 0.5).clamp(-half_h * 0.5, half_h * 0.5),
        );
        p.circle_filled(pc, (half_w * 0.2).min(half_h * 0.8), color);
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
