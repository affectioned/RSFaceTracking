//! Every avatar parameter RSFaceTracking can drive, with the value it
//! carries. Names, formulas and encodings are VRCFaceTracking's
//! (Apache-2.0, see docs/VRCFaceTracking-LICENSE.txt:
//! `Params/Expressions/UnifiedExpressionsParameters.cs`,
//! `Params/Expressions/UnifiedSimpleExpressions.cs`,
//! `Params/Expressions/Legacy/Eye/EyeTrackingParams.cs`,
//! `Params/Expressions/Legacy/Lip/{UnifiedSRanMapper,LipShapeMerger,
//! LipShapeConversion}.cs`, `Params/DataTypes/ParamContainers.cs`), so
//! avatars built for it look the same: the eyes, every face shape, the
//! combined v2 face params and the legacy SRanipal lip params. A source
//! that only fills the eye shapes leaves the face params at neutral.

use crate::tracking::{shape, Tracking, SHAPE_NAMES};
use std::sync::Arc;

/// What a value function sees for one tick.
pub struct View<'a> {
    pub t: &'a Tracking,
    /// Average pupil diameter normalised over the range seen (0..1).
    pub pupil_norm: f32,
}

pub type ValueFn = Arc<dyn Fn(&View) -> f32 + Send + Sync>;

#[derive(Clone)]
pub enum Kind {
    /// A float parameter.
    Float,
    /// A bool that is true while the value is below the threshold.
    BoolBelow(f32),
    /// A bool that is true while the value is non-zero.
    Bool,
    /// Bool bits `NAME1`, `NAME2`, `NAME4` … (+ `NAMENegative`).
    Binary,
}

#[derive(Clone)]
pub struct Def {
    pub name: String,
    pub kind: Kind,
    pub value: ValueFn,
    /// Not in the current (v2) naming: legacy avatars only.
    pub legacy: bool,
}

fn f(g: impl Fn(&View) -> f32 + Send + Sync + 'static) -> ValueFn {
    Arc::new(g)
}

/// VRCFaceTracking's `EParam`: a bool, a float and binary bits.
fn eparam(out: &mut Vec<Def>, name: &str, threshold: f32, binary: bool, value: ValueFn) {
    let legacy = !name.starts_with("v2/");
    out.push(Def {
        name: name.into(),
        kind: Kind::BoolBelow(threshold),
        value: value.clone(),
        legacy,
    });
    out.push(Def {
        name: name.into(),
        kind: Kind::Float,
        value: value.clone(),
        legacy,
    });
    if binary {
        out.push(Def {
            name: name.into(),
            kind: Kind::Binary,
            value,
            legacy,
        });
    }
}

/// `EParam` over a 2D value: `NAMEX` and `NAMEY`.
fn eparam2(
    out: &mut Vec<Def>,
    name: &str,
    value: impl Fn(&View) -> [f32; 2] + Send + Sync + Clone + 'static,
) {
    let (vx, vy) = (value.clone(), value);
    eparam(out, &format!("{name}X"), 0.5, true, f(move |v| vx(v)[0]));
    eparam(out, &format!("{name}Y"), 0.5, true, f(move |v| vy(v)[1]));
}

fn boolean(out: &mut Vec<Def>, name: &str, value: impl Fn(&View) -> bool + Send + Sync + 'static) {
    out.push(Def {
        name: name.into(),
        kind: Kind::Bool,
        value: f(move |v| value(v) as i32 as f32),
        legacy: true,
    });
}

fn binary(out: &mut Vec<Def>, name: &str, value: impl Fn(&View) -> f32 + Send + Sync + 'static) {
    out.push(Def {
        name: name.into(),
        kind: Kind::Binary,
        value: f(value),
        legacy: true,
    });
}

fn wide(t: &Tracking, left: bool) -> f32 {
    t.shape(if left {
        shape::EYE_WIDE_LEFT
    } else {
        shape::EYE_WIDE_RIGHT
    })
}

fn squint(t: &Tracking, left: bool) -> f32 {
    t.shape(if left {
        shape::EYE_SQUINT_LEFT
    } else {
        shape::EYE_SQUINT_RIGHT
    })
}

fn open(t: &Tracking, left: bool) -> f32 {
    if left {
        t.left.openness
    } else {
        t.right.openness
    }
}

/// Legacy "squeeze": squint that only shows as the lid closes.
fn squeeze(t: &Tracking, left: bool) -> f32 {
    (1.0 - open(t, left).powf(0.15)) * squint(t, left)
}

/// Widen-weighted lid, legacy formula.
fn lid_expanded(t: &Tracking, left: bool) -> f32 {
    wide(t, left) * 0.2 + open(t, left) * 0.8
}

/// The v2 (current) combined eye parameters (the per-shape
/// `v2/EyeWideLeft` … are in `v2_shapes`).
pub fn v2_eye() -> Vec<Def> {
    let mut o = Vec::new();
    eparam2(&mut o, "v2/Eye", |v| v.t.combined_gaze());
    eparam2(&mut o, "v2/EyeLeft", |v| v.t.left.gaze);
    eparam2(&mut o, "v2/EyeRight", |v| v.t.right.gaze);

    eparam(&mut o, "v2/PupilDilation", 0.5, true, f(|v| v.pupil_norm));
    eparam(
        &mut o,
        "v2/PupilDiameterLeft",
        0.5,
        true,
        f(|v| v.t.left.pupil_mm * 0.1),
    );
    eparam(
        &mut o,
        "v2/PupilDiameterRight",
        0.5,
        true,
        f(|v| v.t.right.pupil_mm * 0.1),
    );
    eparam(
        &mut o,
        "v2/PupilDiameter",
        0.5,
        true,
        f(|v| (v.t.left.pupil_mm + v.t.right.pupil_mm) * 0.05),
    );

    eparam(
        &mut o,
        "v2/EyeOpenLeft",
        0.5,
        true,
        f(|v| v.t.left.openness),
    );
    eparam(
        &mut o,
        "v2/EyeOpenRight",
        0.5,
        true,
        f(|v| v.t.right.openness),
    );
    eparam(
        &mut o,
        "v2/EyeOpen",
        0.5,
        true,
        f(|v| v.t.combined_openness()),
    );
    eparam(
        &mut o,
        "v2/EyeClosedLeft",
        0.5,
        true,
        f(|v| 1.0 - v.t.left.openness),
    );
    eparam(
        &mut o,
        "v2/EyeClosedRight",
        0.5,
        true,
        f(|v| 1.0 - v.t.right.openness),
    );
    eparam(
        &mut o,
        "v2/EyeClosed",
        0.5,
        true,
        f(|v| 1.0 - v.t.combined_openness()),
    );

    eparam(
        &mut o,
        "v2/EyeWide",
        0.5,
        true,
        f(|v| wide(v.t, true).max(wide(v.t, false))),
    );
    eparam(
        &mut o,
        "v2/EyeLidLeft",
        0.5,
        true,
        f(|v| v.t.left.openness * 0.75 + wide(v.t, true) * 0.25),
    );
    eparam(
        &mut o,
        "v2/EyeLidRight",
        0.5,
        true,
        f(|v| v.t.right.openness * 0.75 + wide(v.t, false) * 0.25),
    );
    eparam(
        &mut o,
        "v2/EyeLid",
        0.5,
        true,
        f(|v| v.t.combined_openness() * 0.75 + (wide(v.t, false) + wide(v.t, true)) / 2.0 * 0.25),
    );
    eparam(
        &mut o,
        "v2/EyeSquint",
        0.5,
        true,
        f(|v| squint(v.t, true).max(squint(v.t, false))),
    );
    eparam(
        &mut o,
        "v2/EyesSquint",
        0.5,
        true,
        f(|v| squint(v.t, true).max(squint(v.t, false))),
    );

    o
}

/// The legacy (v1) eye parameters older avatars use.
pub fn legacy_eye() -> Vec<Def> {
    let mut o = Vec::new();
    eparam2(&mut o, "Eyes", |v| v.t.combined_gaze());
    eparam2(&mut o, "LeftEye", |v| v.t.left.gaze);
    eparam2(&mut o, "RightEye", |v| v.t.right.gaze);

    eparam(&mut o, "LeftEyeWiden", 0.5, true, f(|v| wide(v.t, true)));
    eparam(&mut o, "RightEyeWiden", 0.5, true, f(|v| wide(v.t, false)));
    eparam(
        &mut o,
        "EyeWiden",
        0.5,
        true,
        f(|v| (wide(v.t, true) + wide(v.t, false)) / 2.0),
    );
    eparam(
        &mut o,
        "LeftEyeSqueeze",
        0.5,
        true,
        f(|v| squint(v.t, true)),
    );
    eparam(
        &mut o,
        "RightEyeSqueeze",
        0.5,
        true,
        f(|v| squint(v.t, false)),
    );
    eparam(
        &mut o,
        "EyesSqueeze",
        0.5,
        true,
        f(|v| (squint(v.t, true) + squint(v.t, false)) / 2.0),
    );

    eparam(&mut o, "EyesDilation", 0.5, true, f(|v| v.pupil_norm));
    eparam(
        &mut o,
        "EyesPupilDiameter",
        0.5,
        true,
        f(|v| (v.t.left.pupil_mm + v.t.right.pupil_mm) * 0.5),
    );

    eparam(&mut o, "LeftEyeLid", 0.5, true, f(|v| v.t.left.openness));
    eparam(&mut o, "RightEyeLid", 0.5, true, f(|v| v.t.right.openness));
    eparam(
        &mut o,
        "CombinedEyeLid",
        0.5,
        true,
        f(|v| v.t.combined_openness()),
    );

    eparam(
        &mut o,
        "LeftEyeLidExpanded",
        0.5,
        false,
        f(|v| lid_expanded(v.t, true)),
    );
    eparam(
        &mut o,
        "RightEyeLidExpanded",
        0.5,
        false,
        f(|v| lid_expanded(v.t, false)),
    );
    eparam(
        &mut o,
        "EyeLidExpanded",
        0.5,
        false,
        f(|v| {
            (wide(v.t, true) + wide(v.t, false)) * 0.1
                + (v.t.left.openness + v.t.right.openness) * 0.4
        }),
    );
    eparam(
        &mut o,
        "LeftEyeLidExpandedSqueeze",
        0.5,
        false,
        f(|v| lid_expanded(v.t, true) - squeeze(v.t, true)),
    );
    eparam(
        &mut o,
        "RightEyeLidExpandedSqueeze",
        0.5,
        false,
        f(|v| lid_expanded(v.t, false) - squeeze(v.t, false)),
    );
    eparam(
        &mut o,
        "EyeLidExpandedSqueeze",
        0.5,
        false,
        f(|v| {
            ((wide(v.t, true) + wide(v.t, false)) * 0.2
                + (v.t.left.openness + v.t.right.openness) * 0.8
                - squeeze(v.t, true)
                - squeeze(v.t, false))
                * 0.5
        }),
    );

    // Binary lids: widen above 0.8, else openness.
    for (name, left) in [("LeftEyeLidExpanded", true), ("RightEyeLidExpanded", false)] {
        binary(&mut o, name, move |v| {
            if lid_expanded(v.t, left) > 0.8 {
                wide(v.t, left)
            } else {
                open(v.t, left)
            }
        });
    }
    binary(&mut o, "CombinedEyeLidExpanded", |v| {
        let w = (wide(v.t, true) + wide(v.t, false)) / 2.0;
        if w > 0.0 {
            w
        } else {
            v.t.combined_openness()
        }
    });
    for (name, left) in [
        ("LeftEyeLidExpandedSqueeze", true),
        ("RightEyeLidExpandedSqueeze", false),
    ] {
        binary(&mut o, name, move |v| {
            let lid = lid_expanded(v.t, left) - squeeze(v.t, left);
            if lid > 0.8 {
                wide(v.t, left)
            } else if lid >= 0.0 {
                open(v.t, left)
            } else {
                squeeze(v.t, left)
            }
        });
    }
    binary(&mut o, "CombinedEyeLidExpandedSqueeze", |v| {
        let lid = ((wide(v.t, true) + wide(v.t, false)) * 0.2
            + (v.t.left.openness + v.t.right.openness) * 0.8
            - squeeze(v.t, true)
            - squeeze(v.t, false))
            * 0.5;
        if lid > 0.8 {
            (wide(v.t, false) + wide(v.t, true)) * 0.5
        } else if lid >= 0.0 {
            v.t.combined_openness()
        } else {
            (squeeze(v.t, true) + squeeze(v.t, false)) * 0.5
        }
    });

    // Which way EyeLidExpanded(Squeeze) is pointing (bool / binary helpers).
    boolean(&mut o, "LeftEyeWidenToggle", |v| {
        lid_expanded(v.t, true) > 0.8
    });
    boolean(&mut o, "RightEyeWidenToggle", |v| {
        lid_expanded(v.t, false) > 0.8
    });
    boolean(&mut o, "EyesWidenToggle", |v| {
        (lid_expanded(v.t, false) + lid_expanded(v.t, true)) / 2.0 > 0.8
    });
    boolean(&mut o, "LeftEyeSqueezeToggle", |v| {
        lid_expanded(v.t, true) - squeeze(v.t, true) < 0.0
    });
    boolean(&mut o, "RightEyeSqueezeToggle", |v| {
        lid_expanded(v.t, false) - squeeze(v.t, false) < 0.0
    });
    boolean(&mut o, "EyesSqueezeToggle", |v| {
        (lid_expanded(v.t, false) - squeeze(v.t, false) + lid_expanded(v.t, true)
            - squeeze(v.t, true))
            / 2.0
            < 0.0
    });
    o
}

/// Indices of VRCFaceTracking's `UnifiedSimpleExpressions`
/// (`Params/Expressions/UnifiedSimpleExpressions.cs`), in enum order.
pub mod simple {
    pub const BROW_UP_RIGHT: usize = 0;
    pub const BROW_UP_LEFT: usize = 1;
    pub const BROW_DOWN_RIGHT: usize = 2;
    pub const BROW_DOWN_LEFT: usize = 3;
    pub const MOUTH_SMILE_RIGHT: usize = 4;
    pub const MOUTH_SMILE_LEFT: usize = 5;
    pub const MOUTH_SAD_RIGHT: usize = 6;
    pub const MOUTH_SAD_LEFT: usize = 7;
}

/// `UnifiedSimpleExpressions` names, in enum order (`v2/<name>` params).
pub const SIMPLE_NAMES: [&str; 8] = [
    "BrowUpRight",
    "BrowUpLeft",
    "BrowDownRight",
    "BrowDownLeft",
    "MouthSmileRight",
    "MouthSmileLeft",
    "MouthSadRight",
    "MouthSadLeft",
];

/// `UnifiedSimplifier.ExpressionMap`: the simple shapes as mixes of base
/// shapes. Several combined v2 params and the SRanipal emulation build on
/// these, so they are shared.
pub fn simple_shape(t: &Tracking, i: usize) -> f32 {
    use shape::*;
    let s = |i| t.shape(i);
    match i {
        simple::BROW_UP_RIGHT => s(BROW_OUTER_UP_RIGHT) * 0.60 + s(BROW_INNER_UP_RIGHT) * 0.40,
        simple::BROW_UP_LEFT => s(BROW_OUTER_UP_LEFT) * 0.60 + s(BROW_INNER_UP_LEFT) * 0.40,
        simple::BROW_DOWN_RIGHT => s(BROW_LOWERER_RIGHT) * 0.75 + s(BROW_PINCH_RIGHT) * 0.25,
        simple::BROW_DOWN_LEFT => s(BROW_LOWERER_LEFT) * 0.75 + s(BROW_PINCH_LEFT) * 0.25,
        simple::MOUTH_SMILE_RIGHT => {
            s(MOUTH_CORNER_PULL_RIGHT) * 0.8 + s(MOUTH_CORNER_SLANT_RIGHT) * 0.2
        }
        simple::MOUTH_SMILE_LEFT => {
            s(MOUTH_CORNER_PULL_LEFT) * 0.8 + s(MOUTH_CORNER_SLANT_LEFT) * 0.2
        }
        // The stronger of frown and stretch.
        simple::MOUTH_SAD_RIGHT => greater(s(MOUTH_FROWN_RIGHT), s(MOUTH_STRETCH_RIGHT)),
        simple::MOUTH_SAD_LEFT => greater(s(MOUTH_FROWN_LEFT), s(MOUTH_STRETCH_LEFT)),
        _ => 0.0,
    }
}

/// VRCFaceTracking's `a > b ? a : b` (kept instead of `f32::max` so a NaN
/// picks the same side it does there).
fn greater(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// `EParam` with the default 0.5 threshold and binary bits, over the
/// tracking state only (all face params look at shapes alone).
fn ep(o: &mut Vec<Def>, name: &str, g: impl Fn(&Tracking) -> f32 + Send + Sync + 'static) {
    eparam(o, name, 0.5, true, f(move |v| g(v.t)));
}

/// One `v2/<name>` parameter per Unified Expressions shape, then one per
/// simple shape (`GetAllBaseExpressions` / `GetAllBaseSimpleExpressions`,
/// threshold 0 so their bools stay false). VRCFaceTracking also makes a
/// `v2/Max` from the enum's end marker; it is always 0 and not a shape,
/// so it is left out.
pub fn v2_shapes() -> Vec<Def> {
    let mut o = Vec::new();
    for (i, name) in SHAPE_NAMES.iter().enumerate() {
        eparam(
            &mut o,
            &format!("v2/{name}"),
            0.0,
            true,
            f(move |v| v.t.shape(i)),
        );
    }
    for (i, name) in SIMPLE_NAMES.iter().enumerate() {
        eparam(
            &mut o,
            &format!("v2/{name}"),
            0.0,
            true,
            f(move |v| simple_shape(v.t, i)),
        );
    }
    o
}

/// The combined and compacted v2 face parameters
/// (`UnifiedExpressionsParameters.UnifiedCombinedShapes`, after the eyes),
/// in VRCFaceTracking's order and with its exact operand order.
pub fn v2_face() -> Vec<Def> {
    use shape::*;
    use simple::*;
    let mut out = Vec::new();
    let o = &mut out;
    let ss = simple_shape;

    // Eyebrows, compacted.
    ep(o, "v2/BrowUp", move |t| {
        (ss(t, BROW_UP_RIGHT) + ss(t, BROW_UP_LEFT)) * 0.5
    });
    ep(o, "v2/BrowDown", move |t| {
        (ss(t, BROW_DOWN_RIGHT) + ss(t, BROW_DOWN_LEFT)) * 0.5
    });
    ep(o, "v2/BrowInnerUp", |t| {
        (t.shape(BROW_INNER_UP_LEFT) + t.shape(BROW_INNER_UP_RIGHT)) / 2.0
    });
    ep(o, "v2/BrowOuterUp", |t| {
        (t.shape(BROW_OUTER_UP_LEFT) + t.shape(BROW_OUTER_UP_RIGHT)) / 2.0
    });
    // -1 = angry, +1 = worried.
    ep(o, "v2/BrowExpressionRight", move |t| {
        (t.shape(BROW_INNER_UP_RIGHT) * 0.5 + t.shape(BROW_OUTER_UP_RIGHT) * 0.5).min(1.0)
            - ss(t, BROW_DOWN_RIGHT)
    });
    ep(o, "v2/BrowExpressionLeft", move |t| {
        (t.shape(BROW_INNER_UP_LEFT) * 0.5 + t.shape(BROW_OUTER_UP_LEFT) * 0.5).min(1.0)
            - ss(t, BROW_DOWN_LEFT)
    });
    ep(o, "v2/BrowExpression", move |t| {
        (((t.shape(BROW_INNER_UP_RIGHT) + t.shape(BROW_OUTER_UP_RIGHT)) * 0.5).min(1.0)
            - ss(t, BROW_DOWN_RIGHT)
            + ((t.shape(BROW_INNER_UP_LEFT) + t.shape(BROW_OUTER_UP_LEFT)) * 0.5).min(1.0)
            - ss(t, BROW_DOWN_LEFT))
            * 0.5
    });

    // Jaw.
    ep(o, "v2/JawX", |t| t.shape(JAW_RIGHT) - t.shape(JAW_LEFT));
    ep(o, "v2/JawZ", |t| {
        t.shape(JAW_FORWARD) - t.shape(JAW_BACKWARD)
    });

    // Cheeks.
    ep(o, "v2/CheekSquint", |t| {
        (t.shape(CHEEK_SQUINT_LEFT) + t.shape(CHEEK_SQUINT_RIGHT)) / 2.0
    });
    ep(o, "v2/CheekPuffSuckLeft", |t| {
        t.shape(CHEEK_PUFF_LEFT) - t.shape(CHEEK_SUCK_LEFT)
    });
    ep(o, "v2/CheekPuffSuckRight", |t| {
        t.shape(CHEEK_PUFF_RIGHT) - t.shape(CHEEK_SUCK_RIGHT)
    });
    ep(o, "v2/CheekPuffSuck", |t| {
        (t.shape(CHEEK_PUFF_RIGHT) + t.shape(CHEEK_PUFF_LEFT)) / 2.0
            - (t.shape(CHEEK_SUCK_RIGHT) + t.shape(CHEEK_SUCK_LEFT)) / 2.0
    });
    ep(o, "v2/CheekSuck", |t| {
        (t.shape(CHEEK_SUCK_LEFT) + t.shape(CHEEK_SUCK_RIGHT)) / 2.0
    });

    // Mouth direction.
    ep(o, "v2/MouthUpperX", |t| {
        t.shape(MOUTH_UPPER_RIGHT) - t.shape(MOUTH_UPPER_LEFT)
    });
    ep(o, "v2/MouthLowerX", |t| {
        t.shape(MOUTH_LOWER_RIGHT) - t.shape(MOUTH_LOWER_LEFT)
    });
    ep(o, "v2/MouthX", |t| {
        (t.shape(MOUTH_UPPER_RIGHT) + t.shape(MOUTH_LOWER_RIGHT)) / 2.0
            - (t.shape(MOUTH_UPPER_LEFT) + t.shape(MOUTH_LOWER_LEFT)) / 2.0
    });

    // Lips.
    ep(o, "v2/LipSuckUpper", |t| {
        (t.shape(LIP_SUCK_UPPER_RIGHT) + t.shape(LIP_SUCK_UPPER_LEFT)) / 2.0
    });
    ep(o, "v2/LipSuckLower", |t| {
        (t.shape(LIP_SUCK_LOWER_RIGHT) + t.shape(LIP_SUCK_LOWER_LEFT)) / 2.0
    });
    ep(o, "v2/LipSuck", |t| {
        (t.shape(LIP_SUCK_UPPER_RIGHT)
            + t.shape(LIP_SUCK_UPPER_LEFT)
            + t.shape(LIP_SUCK_LOWER_RIGHT)
            + t.shape(LIP_SUCK_LOWER_LEFT))
            / 4.0
    });
    ep(o, "v2/LipFunnelUpper", |t| {
        (t.shape(LIP_FUNNEL_UPPER_RIGHT) + t.shape(LIP_FUNNEL_UPPER_LEFT)) / 2.0
    });
    ep(o, "v2/LipFunnelLower", |t| {
        (t.shape(LIP_FUNNEL_LOWER_RIGHT) + t.shape(LIP_FUNNEL_LOWER_LEFT)) / 2.0
    });
    ep(o, "v2/LipFunnel", |t| {
        (t.shape(LIP_FUNNEL_UPPER_RIGHT)
            + t.shape(LIP_FUNNEL_UPPER_LEFT)
            + t.shape(LIP_FUNNEL_LOWER_RIGHT)
            + t.shape(LIP_FUNNEL_LOWER_LEFT))
            / 4.0
    });
    ep(o, "v2/LipPuckerUpper", |t| {
        (t.shape(LIP_PUCKER_UPPER_RIGHT) + t.shape(LIP_PUCKER_UPPER_LEFT)) / 2.0
    });
    ep(o, "v2/LipPuckerLower", |t| {
        (t.shape(LIP_PUCKER_LOWER_RIGHT) + t.shape(LIP_PUCKER_LOWER_LEFT)) / 2.0
    });
    ep(o, "v2/LipPuckerRight", |t| {
        (t.shape(LIP_PUCKER_UPPER_RIGHT) + t.shape(LIP_PUCKER_LOWER_RIGHT)) / 2.0
    });
    ep(o, "v2/LipPuckerLeft", |t| {
        (t.shape(LIP_PUCKER_UPPER_LEFT) + t.shape(LIP_PUCKER_LOWER_LEFT)) / 2.0
    });
    ep(o, "v2/LipPucker", |t| {
        (t.shape(LIP_PUCKER_UPPER_RIGHT)
            + t.shape(LIP_PUCKER_UPPER_LEFT)
            + t.shape(LIP_PUCKER_LOWER_RIGHT)
            + t.shape(LIP_PUCKER_LOWER_LEFT))
            / 4.0
    });
    // Compacted: suck positive, funnel negative.
    ep(o, "v2/LipSuckFunnelUpper", |t| {
        (t.shape(LIP_SUCK_UPPER_RIGHT) + t.shape(LIP_SUCK_UPPER_LEFT)) / 2.0
            - (t.shape(LIP_FUNNEL_UPPER_RIGHT) + t.shape(LIP_FUNNEL_UPPER_LEFT)) / 2.0
    });
    ep(o, "v2/LipSuckFunnelLower", |t| {
        (t.shape(LIP_SUCK_LOWER_RIGHT) + t.shape(LIP_SUCK_LOWER_LEFT)) / 2.0
            - (t.shape(LIP_FUNNEL_LOWER_RIGHT) + t.shape(LIP_FUNNEL_LOWER_LEFT)) / 2.0
    });
    ep(o, "v2/LipSuckFunnelLowerLeft", |t| {
        t.shape(LIP_SUCK_LOWER_LEFT) - t.shape(LIP_FUNNEL_LOWER_LEFT)
    });
    ep(o, "v2/LipSuckFunnelLowerRight", |t| {
        t.shape(LIP_SUCK_LOWER_RIGHT) - t.shape(LIP_FUNNEL_LOWER_RIGHT)
    });
    ep(o, "v2/LipSuckFunnelUpperLeft", |t| {
        t.shape(LIP_SUCK_UPPER_LEFT) - t.shape(LIP_FUNNEL_UPPER_LEFT)
    });
    ep(o, "v2/LipSuckFunnelUpperRight", |t| {
        t.shape(LIP_SUCK_UPPER_RIGHT) - t.shape(LIP_FUNNEL_UPPER_RIGHT)
    });

    // Mouth.
    ep(o, "v2/MouthUpperUp", |t| {
        t.shape(MOUTH_UPPER_UP_RIGHT) * 0.5 + t.shape(MOUTH_UPPER_UP_LEFT) * 0.5
    });
    ep(o, "v2/MouthLowerDown", |t| {
        t.shape(MOUTH_LOWER_DOWN_RIGHT) * 0.5 + t.shape(MOUTH_LOWER_DOWN_LEFT) * 0.5
    });
    ep(o, "v2/MouthOpen", |t| {
        t.shape(MOUTH_UPPER_UP_RIGHT) * 0.25
            + t.shape(MOUTH_UPPER_UP_LEFT) * 0.25
            + t.shape(MOUTH_LOWER_DOWN_RIGHT) * 0.25
            + t.shape(MOUTH_LOWER_DOWN_LEFT) * 0.25
    });
    ep(o, "v2/MouthStretch", |t| {
        (t.shape(MOUTH_STRETCH_RIGHT) + t.shape(MOUTH_STRETCH_LEFT)) / 2.0
    });
    ep(o, "v2/MouthTightener", |t| {
        (t.shape(MOUTH_TIGHTENER_RIGHT) + t.shape(MOUTH_TIGHTENER_LEFT)) / 2.0
    });
    ep(o, "v2/MouthPress", |t| {
        (t.shape(MOUTH_PRESS_RIGHT) + t.shape(MOUTH_PRESS_LEFT)) / 2.0
    });
    ep(o, "v2/MouthDimple", |t| {
        (t.shape(MOUTH_DIMPLE_RIGHT) + t.shape(MOUTH_DIMPLE_LEFT)) / 2.0
    });
    ep(o, "v2/NoseSneer", |t| {
        (t.shape(NOSE_SNEER_RIGHT) + t.shape(NOSE_SNEER_LEFT)) / 2.0
    });
    // Compacted: tightener positive, stretch negative.
    ep(o, "v2/MouthTightenerStretch", |t| {
        (t.shape(MOUTH_TIGHTENER_RIGHT) + t.shape(MOUTH_TIGHTENER_LEFT)) / 2.0
            - (t.shape(MOUTH_STRETCH_RIGHT) + t.shape(MOUTH_STRETCH_LEFT)) / 2.0
    });
    ep(o, "v2/MouthTightenerStretchLeft", |t| {
        t.shape(MOUTH_TIGHTENER_LEFT) - t.shape(MOUTH_STRETCH_LEFT)
    });
    ep(o, "v2/MouthTightenerStretchRight", |t| {
        t.shape(MOUTH_TIGHTENER_RIGHT) - t.shape(MOUTH_STRETCH_RIGHT)
    });

    // Lip corners.
    ep(o, "v2/MouthCornerYLeft", |t| {
        t.shape(MOUTH_CORNER_SLANT_LEFT) - t.shape(MOUTH_FROWN_LEFT)
    });
    ep(o, "v2/MouthCornerYRight", |t| {
        t.shape(MOUTH_CORNER_SLANT_RIGHT) - t.shape(MOUTH_FROWN_RIGHT)
    });
    ep(o, "v2/MouthCornerY", |t| {
        (t.shape(MOUTH_CORNER_SLANT_LEFT) - t.shape(MOUTH_FROWN_LEFT)
            + t.shape(MOUTH_CORNER_SLANT_RIGHT)
            - t.shape(MOUTH_FROWN_RIGHT))
            * 0.5
    });
    ep(o, "v2/SmileFrownRight", move |t| {
        ss(t, MOUTH_SMILE_RIGHT) - t.shape(MOUTH_FROWN_RIGHT)
    });
    ep(o, "v2/SmileFrownLeft", move |t| {
        ss(t, MOUTH_SMILE_LEFT) - t.shape(MOUTH_FROWN_LEFT)
    });
    ep(o, "v2/SmileFrown", move |t| {
        ss(t, MOUTH_SMILE_RIGHT) * 0.5 + ss(t, MOUTH_SMILE_LEFT) * 0.5
            - t.shape(MOUTH_FROWN_RIGHT) * 0.5
            - t.shape(MOUTH_FROWN_LEFT) * 0.5
    });
    // "Sad" here is frown or stretch, like SRanipal's.
    ep(o, "v2/SmileSadRight", move |t| {
        ss(t, MOUTH_SMILE_RIGHT) - ss(t, MOUTH_SAD_RIGHT)
    });
    ep(o, "v2/SmileSadLeft", move |t| {
        ss(t, MOUTH_SMILE_LEFT) - ss(t, MOUTH_SAD_LEFT)
    });
    ep(o, "v2/SmileSad", move |t| {
        (ss(t, MOUTH_SMILE_LEFT) + ss(t, MOUTH_SMILE_RIGHT)) / 2.0
            - (ss(t, MOUTH_SAD_LEFT) + ss(t, MOUTH_SAD_RIGHT)) / 2.0
    });

    // Tongue.
    ep(o, "v2/TongueX", |t| {
        t.shape(TONGUE_RIGHT) - t.shape(TONGUE_LEFT)
    });
    ep(o, "v2/TongueY", |t| {
        t.shape(TONGUE_UP) - t.shape(TONGUE_DOWN)
    });
    ep(o, "v2/TongueArchY", |t| {
        t.shape(TONGUE_CURL_UP) - t.shape(TONGUE_BEND_DOWN)
    });
    ep(o, "v2/TongueShape", |t| {
        t.shape(TONGUE_FLAT) - t.shape(TONGUE_SQUISH)
    });
    out
}

/// SRanipal lip shape indices (`SRanipal_LipShape_v2` in
/// `Params/Expressions/UnifiedExpressions.cs`), by enum value.
pub mod sr {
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
    pub const COUNT: usize = 37;
}

/// SRanipal lip shape names by enum value: the legacy per-shape avatar
/// parameters (`JawOpen`, `MouthSmileLeft`, `TongueLongStep1` …).
/// VRCFaceTracking also exposes the enum's `Max` marker as a parameter
/// (always 0); it is left out so an avatar's own `Max` isn't overwritten.
pub const SR_NAMES: [&str; sr::COUNT] = [
    "JawRight",
    "JawLeft",
    "JawForward",
    "JawOpen",
    "MouthApeShape",
    "MouthUpperRight",
    "MouthUpperLeft",
    "MouthLowerRight",
    "MouthLowerLeft",
    "MouthUpperOverturn",
    "MouthLowerOverturn",
    "MouthPout",
    "MouthSmileRight",
    "MouthSmileLeft",
    "MouthSadRight",
    "MouthSadLeft",
    "CheekPuffRight",
    "CheekPuffLeft",
    "CheekSuck",
    "MouthUpperUpRight",
    "MouthUpperUpLeft",
    "MouthLowerDownRight",
    "MouthLowerDownLeft",
    "MouthUpperInside",
    "MouthLowerInside",
    "MouthLowerOverlay",
    "TongueLongStep1",
    "TongueLeft",
    "TongueRight",
    "TongueUp",
    "TongueDown",
    "TongueRoll",
    "TongueLongStep2",
    "TongueUpRightMorph",
    "TongueUpLeftMorph",
    "TongueDownRightMorph",
    "TongueDownLeftMorph",
];

/// VRCFaceTracking's SRanipal emulation (`Legacy/Lip/UnifiedSRanMapper.cs`):
/// each SRanipal shape rebuilt from Unified Expressions, some gated by
/// others, so legacy lip avatars move as they did on SRanipal hardware.
pub fn sran(t: &Tracking, i: usize) -> f32 {
    use shape::*;
    let s = |i| t.shape(i);
    // C#'s Math.Max(0, x) / Math.Min(1, x).
    let pos = |x: f32| x.max(0.0);
    match i {
        sr::JAW_RIGHT => s(JAW_RIGHT),
        sr::JAW_LEFT => s(JAW_LEFT),
        sr::JAW_FORWARD => s(JAW_FORWARD),
        // Closing the lips over an open jaw cancels the open.
        sr::JAW_OPEN => pos(s(JAW_OPEN) - s(MOUTH_CLOSED)).min(1.0),
        sr::MOUTH_APE_SHAPE => s(MOUTH_CLOSED),
        sr::MOUTH_UPPER_RIGHT => s(MOUTH_UPPER_RIGHT),
        sr::MOUTH_UPPER_LEFT => s(MOUTH_UPPER_LEFT),
        sr::MOUTH_LOWER_RIGHT => s(MOUTH_LOWER_RIGHT),
        sr::MOUTH_LOWER_LEFT => s(MOUTH_LOWER_LEFT),
        sr::MOUTH_UPPER_OVERTURN => (s(LIP_FUNNEL_UPPER_LEFT) + s(LIP_FUNNEL_UPPER_RIGHT)) / 2.0,
        sr::MOUTH_LOWER_OVERTURN => (s(LIP_FUNNEL_LOWER_LEFT) + s(LIP_FUNNEL_LOWER_RIGHT)) / 2.0,
        sr::MOUTH_POUT => {
            (s(LIP_PUCKER_UPPER_LEFT)
                + s(LIP_PUCKER_UPPER_RIGHT)
                + s(LIP_PUCKER_LOWER_LEFT)
                + s(LIP_PUCKER_LOWER_RIGHT))
                / 4.0
        }
        // A dimple also reads as a smile.
        sr::MOUTH_SMILE_RIGHT => greater(
            simple_shape(t, simple::MOUTH_SMILE_RIGHT),
            s(MOUTH_DIMPLE_RIGHT),
        ),
        sr::MOUTH_SMILE_LEFT => greater(
            simple_shape(t, simple::MOUTH_SMILE_LEFT),
            s(MOUTH_DIMPLE_LEFT),
        ),
        // Sad: the average of *both* frowns (VRCFaceTracking uses both for
        // each side) or this side's stretch, minus this side's smile.
        sr::MOUTH_SAD_RIGHT => pos(greater(
            (s(MOUTH_FROWN_RIGHT) + s(MOUTH_FROWN_LEFT)) / 2.0,
            s(MOUTH_STRETCH_RIGHT),
        ) - sran(t, sr::MOUTH_SMILE_RIGHT)),
        sr::MOUTH_SAD_LEFT => pos(greater(
            (s(MOUTH_FROWN_RIGHT) + s(MOUTH_FROWN_LEFT)) / 2.0,
            s(MOUTH_STRETCH_LEFT),
        ) - sran(t, sr::MOUTH_SMILE_LEFT)),
        sr::CHEEK_PUFF_RIGHT => s(CHEEK_PUFF_RIGHT),
        sr::CHEEK_PUFF_LEFT => s(CHEEK_PUFF_LEFT),
        sr::CHEEK_SUCK => (s(CHEEK_SUCK_LEFT) + s(CHEEK_SUCK_RIGHT)) / 2.0,
        // A funnel that isn't a pucker opens the lips too.
        sr::MOUTH_UPPER_UP_RIGHT => {
            pos(s(MOUTH_UPPER_UP_RIGHT)
                + (1.0 - s(LIP_PUCKER_UPPER_RIGHT)) * s(LIP_FUNNEL_UPPER_RIGHT))
        }
        sr::MOUTH_UPPER_UP_LEFT => {
            pos(s(MOUTH_UPPER_UP_LEFT)
                + (1.0 - s(LIP_PUCKER_UPPER_LEFT)) * s(LIP_FUNNEL_UPPER_LEFT))
        }
        sr::MOUTH_LOWER_DOWN_RIGHT => pos(s(MOUTH_LOWER_DOWN_RIGHT)
            + (1.0 - s(LIP_PUCKER_LOWER_RIGHT)) * s(LIP_FUNNEL_LOWER_RIGHT)),
        sr::MOUTH_LOWER_DOWN_LEFT => {
            pos(s(MOUTH_LOWER_DOWN_LEFT)
                + (1.0 - s(LIP_PUCKER_LOWER_LEFT)) * s(LIP_FUNNEL_LOWER_LEFT))
        }
        sr::MOUTH_UPPER_INSIDE => pos((s(LIP_SUCK_UPPER_LEFT) + s(LIP_SUCK_UPPER_RIGHT)) / 2.0),
        sr::MOUTH_LOWER_INSIDE => pos((s(LIP_SUCK_LOWER_LEFT) + s(LIP_SUCK_LOWER_RIGHT)) / 2.0),
        sr::MOUTH_LOWER_OVERLAY => s(MOUTH_RAISER_LOWER),
        // TongueOut split into SRanipal's two steps.
        sr::TONGUE_LONG_STEP1 => (s(TONGUE_OUT) * 2.0).min(1.0),
        sr::TONGUE_LONG_STEP2 => pos(s(TONGUE_OUT) * 2.0 - 1.0).min(1.0),
        sr::TONGUE_DOWN => s(TONGUE_DOWN),
        sr::TONGUE_UP => s(TONGUE_UP),
        sr::TONGUE_RIGHT => s(TONGUE_RIGHT),
        sr::TONGUE_LEFT => s(TONGUE_LEFT),
        sr::TONGUE_ROLL => s(TONGUE_ROLL),
        // The diagonal tongue morphs have no Unified source: always 0.
        _ => 0.0,
    }
}

/// How a merged legacy lip parameter combines SRanipal shapes
/// (`Legacy/Lip/LipShapeConversion.cs`).
enum Merge {
    /// `PositiveNegativeShape`: positive - negative.
    Pn(usize, usize),
    /// `PositiveNegativeShape` with steps: positive + negative - 1.
    Steps(usize, usize),
    /// `PositiveNegativeAveragedShape`: mean(positives) - mean(negatives).
    Avg(&'static [usize], &'static [usize]),
    /// The same with `useMax`: max(positives) - max(negatives).
    Max(&'static [usize], &'static [usize]),
}

impl Merge {
    /// VRCFaceTracking negates the negative side (`* -1`) and adds; in
    /// IEEE floats that is exactly a subtraction, so the results match.
    fn value(&self, t: &Tracking) -> f32 {
        match *self {
            Merge::Pn(p, n) => sran(t, p) - sran(t, n),
            Merge::Steps(p, n) => sran(t, p) + sran(t, n) - 1.0,
            Merge::Avg(ps, ns) => {
                let sum =
                    |xs: &[usize], sign: f32| xs.iter().fold(0.0f32, |a, &x| a + sran(t, x) * sign);
                sum(ps, 1.0) / ps.len() as f32 + sum(ns, -1.0) / ns.len() as f32
            }
            Merge::Max(ps, ns) => {
                let max = |xs: &[usize]| {
                    xs.iter()
                        .map(|&x| sran(t, x))
                        .fold(f32::NEG_INFINITY, f32::max)
                };
                max(ps) - max(ns)
            }
        }
    }
}

/// `LipShapeMerger.MergedShapes`, in its order.
const MERGED: &[(&str, Merge)] = {
    use sr::*;
    use Merge::*;
    const SMILE: &[usize] = &[MOUTH_SMILE_LEFT, MOUTH_SMILE_RIGHT];
    const PUFF_LR: &[usize] = &[CHEEK_PUFF_LEFT, CHEEK_PUFF_RIGHT];
    const PUFF_RL: &[usize] = &[CHEEK_PUFF_RIGHT, CHEEK_PUFF_LEFT];
    const UPPER_UP: &[usize] = &[MOUTH_UPPER_UP_LEFT, MOUTH_UPPER_UP_RIGHT];
    const LOWER_DOWN: &[usize] = &[MOUTH_LOWER_DOWN_LEFT, MOUTH_LOWER_DOWN_RIGHT];
    const INSIDE: &[usize] = &[MOUTH_UPPER_INSIDE, MOUTH_LOWER_INSIDE];
    const OVERTURN: &[usize] = &[MOUTH_UPPER_OVERTURN, MOUTH_LOWER_OVERTURN];
    &[
        ("JawX", Pn(JAW_RIGHT, JAW_LEFT)),
        ("MouthUpper", Pn(MOUTH_UPPER_RIGHT, MOUTH_UPPER_LEFT)),
        ("MouthLower", Pn(MOUTH_LOWER_RIGHT, MOUTH_LOWER_LEFT)),
        (
            "MouthX",
            Max(
                &[MOUTH_UPPER_RIGHT, MOUTH_LOWER_RIGHT],
                &[MOUTH_UPPER_LEFT, MOUTH_LOWER_LEFT],
            ),
        ),
        ("SmileSadRight", Pn(MOUTH_SMILE_RIGHT, MOUTH_SAD_RIGHT)),
        ("SmileSadLeft", Pn(MOUTH_SMILE_LEFT, MOUTH_SAD_LEFT)),
        ("SmileSad", Avg(SMILE, &[MOUTH_SAD_LEFT, MOUTH_SAD_RIGHT])),
        ("TongueY", Pn(TONGUE_UP, TONGUE_DOWN)),
        ("TongueX", Pn(TONGUE_RIGHT, TONGUE_LEFT)),
        ("PuffSuckRight", Pn(CHEEK_PUFF_RIGHT, CHEEK_SUCK)),
        ("PuffSuckLeft", Pn(CHEEK_PUFF_LEFT, CHEEK_SUCK)),
        ("PuffSuck", Max(PUFF_LR, &[CHEEK_SUCK])),
        // JawOpen based.
        ("JawOpenApe", Pn(JAW_OPEN, MOUTH_APE_SHAPE)),
        ("JawOpenPuff", Avg(&[JAW_OPEN], PUFF_LR)),
        ("JawOpenPuffRight", Pn(JAW_OPEN, CHEEK_PUFF_RIGHT)),
        ("JawOpenPuffLeft", Pn(JAW_OPEN, CHEEK_PUFF_LEFT)),
        ("JawOpenSuck", Pn(JAW_OPEN, CHEEK_SUCK)),
        ("JawOpenForward", Pn(JAW_OPEN, JAW_FORWARD)),
        ("JawOpenOverlay", Pn(JAW_OPEN, MOUTH_LOWER_OVERLAY)),
        // MouthUpperUpRight based.
        (
            "MouthUpperUpRightUpperInside",
            Pn(MOUTH_UPPER_UP_RIGHT, MOUTH_UPPER_INSIDE),
        ),
        (
            "MouthUpperUpRightPuffRight",
            Pn(MOUTH_UPPER_UP_RIGHT, CHEEK_PUFF_RIGHT),
        ),
        (
            "MouthUpperUpRightApe",
            Pn(MOUTH_UPPER_UP_RIGHT, MOUTH_APE_SHAPE),
        ),
        (
            "MouthUpperUpRightPout",
            Pn(MOUTH_UPPER_UP_RIGHT, MOUTH_POUT),
        ),
        (
            "MouthUpperUpRightOverlay",
            Pn(MOUTH_UPPER_UP_RIGHT, MOUTH_LOWER_OVERLAY),
        ),
        (
            "MouthUpperUpRightSuck",
            Pn(MOUTH_UPPER_UP_RIGHT, CHEEK_SUCK),
        ),
        // MouthUpperUpLeft based.
        (
            "MouthUpperUpLeftUpperInside",
            Pn(MOUTH_UPPER_UP_LEFT, MOUTH_UPPER_INSIDE),
        ),
        (
            "MouthUpperUpLeftPuffLeft",
            Pn(MOUTH_UPPER_UP_LEFT, CHEEK_PUFF_LEFT),
        ),
        (
            "MouthUpperUpLeftApe",
            Pn(MOUTH_UPPER_UP_LEFT, MOUTH_APE_SHAPE),
        ),
        ("MouthUpperUpLeftPout", Pn(MOUTH_UPPER_UP_LEFT, MOUTH_POUT)),
        (
            "MouthUpperUpLeftOverlay",
            Pn(MOUTH_UPPER_UP_LEFT, MOUTH_LOWER_OVERLAY),
        ),
        ("MouthUpperUpLeftSuck", Pn(MOUTH_UPPER_UP_LEFT, CHEEK_SUCK)),
        // MouthUpperUp left + right.
        (
            "MouthUpperUpUpperInside",
            Avg(UPPER_UP, &[MOUTH_UPPER_INSIDE]),
        ),
        ("MouthUpperUpInside", Max(UPPER_UP, INSIDE)),
        ("MouthUpperUpPuff", Avg(UPPER_UP, PUFF_LR)),
        ("MouthUpperUpPuffLeft", Avg(UPPER_UP, &[CHEEK_PUFF_LEFT])),
        ("MouthUpperUpPuffRight", Avg(UPPER_UP, &[CHEEK_PUFF_RIGHT])),
        ("MouthUpperUpApe", Avg(UPPER_UP, &[MOUTH_APE_SHAPE])),
        ("MouthUpperUpPout", Avg(UPPER_UP, &[MOUTH_POUT])),
        ("MouthUpperUpOverlay", Avg(UPPER_UP, &[MOUTH_LOWER_OVERLAY])),
        ("MouthUpperUpSuck", Avg(UPPER_UP, &[CHEEK_SUCK])),
        // MouthLowerDownRight based.
        (
            "MouthLowerDownRightLowerInside",
            Pn(MOUTH_LOWER_DOWN_RIGHT, MOUTH_LOWER_INSIDE),
        ),
        (
            "MouthLowerDownRightPuffRight",
            Pn(MOUTH_LOWER_DOWN_RIGHT, CHEEK_PUFF_RIGHT),
        ),
        (
            "MouthLowerDownRightApe",
            Pn(MOUTH_LOWER_DOWN_RIGHT, MOUTH_APE_SHAPE),
        ),
        (
            "MouthLowerDownRightPout",
            Pn(MOUTH_LOWER_DOWN_RIGHT, MOUTH_POUT),
        ),
        (
            "MouthLowerDownRightOverlay",
            Pn(MOUTH_LOWER_DOWN_RIGHT, MOUTH_LOWER_OVERLAY),
        ),
        (
            "MouthLowerDownRightSuck",
            Pn(MOUTH_LOWER_DOWN_RIGHT, CHEEK_SUCK),
        ),
        // MouthLowerDownLeft based.
        (
            "MouthLowerDownLeftLowerInside",
            Pn(MOUTH_LOWER_DOWN_LEFT, MOUTH_LOWER_INSIDE),
        ),
        (
            "MouthLowerDownLeftPuffLeft",
            Pn(MOUTH_LOWER_DOWN_LEFT, CHEEK_PUFF_LEFT),
        ),
        (
            "MouthLowerDownLeftApe",
            Pn(MOUTH_LOWER_DOWN_LEFT, MOUTH_APE_SHAPE),
        ),
        (
            "MouthLowerDownLeftPout",
            Pn(MOUTH_LOWER_DOWN_LEFT, MOUTH_POUT),
        ),
        (
            "MouthLowerDownLeftOverlay",
            Pn(MOUTH_LOWER_DOWN_LEFT, MOUTH_LOWER_OVERLAY),
        ),
        (
            "MouthLowerDownLeftSuck",
            Pn(MOUTH_LOWER_DOWN_LEFT, CHEEK_SUCK),
        ),
        // MouthLowerDown left + right.
        (
            "MouthLowerDownLowerInside",
            Avg(LOWER_DOWN, &[MOUTH_LOWER_INSIDE]),
        ),
        ("MouthLowerDownInside", Max(LOWER_DOWN, INSIDE)),
        ("MouthLowerDownPuff", Avg(LOWER_DOWN, PUFF_LR)),
        (
            "MouthLowerDownPuffLeft",
            Avg(LOWER_DOWN, &[CHEEK_PUFF_LEFT]),
        ),
        (
            "MouthLowerDownPuffRight",
            Avg(LOWER_DOWN, &[CHEEK_PUFF_RIGHT]),
        ),
        ("MouthLowerDownApe", Avg(LOWER_DOWN, &[MOUTH_APE_SHAPE])),
        ("MouthLowerDownPout", Avg(LOWER_DOWN, &[MOUTH_POUT])),
        (
            "MouthLowerDownOverlay",
            Avg(LOWER_DOWN, &[MOUTH_LOWER_OVERLAY]),
        ),
        ("MouthLowerDownSuck", Avg(LOWER_DOWN, &[CHEEK_SUCK])),
        // Inside / overturn.
        (
            "MouthUpperInsideOverturn",
            Pn(MOUTH_UPPER_INSIDE, MOUTH_UPPER_OVERTURN),
        ),
        (
            "MouthLowerInsideOverturn",
            Pn(MOUTH_LOWER_INSIDE, MOUTH_LOWER_OVERTURN),
        ),
        // SmileRight based.
        (
            "SmileRightUpperOverturn",
            Pn(MOUTH_SMILE_RIGHT, MOUTH_UPPER_OVERTURN),
        ),
        (
            "SmileRightLowerOverturn",
            Pn(MOUTH_SMILE_RIGHT, MOUTH_LOWER_OVERTURN),
        ),
        ("SmileRightOverturn", Avg(&[MOUTH_SMILE_RIGHT], OVERTURN)),
        ("SmileRightApe", Pn(MOUTH_SMILE_RIGHT, MOUTH_APE_SHAPE)),
        (
            "SmileRightOverlay",
            Pn(MOUTH_SMILE_RIGHT, MOUTH_LOWER_OVERLAY),
        ),
        ("SmileRightPout", Pn(MOUTH_SMILE_RIGHT, MOUTH_POUT)),
        // SmileLeft based.
        (
            "SmileLeftUpperOverturn",
            Pn(MOUTH_SMILE_LEFT, MOUTH_UPPER_OVERTURN),
        ),
        (
            "SmileLeftLowerOverturn",
            Pn(MOUTH_SMILE_LEFT, MOUTH_LOWER_OVERTURN),
        ),
        ("SmileLeftOverturn", Avg(&[MOUTH_SMILE_LEFT], OVERTURN)),
        ("SmileLeftApe", Pn(MOUTH_SMILE_LEFT, MOUTH_APE_SHAPE)),
        (
            "SmileLeftOverlay",
            Pn(MOUTH_SMILE_LEFT, MOUTH_LOWER_OVERLAY),
        ),
        ("SmileLeftPout", Pn(MOUTH_SMILE_LEFT, MOUTH_POUT)),
        // Smile left + right.
        ("SmileUpperOverturn", Avg(SMILE, &[MOUTH_UPPER_OVERTURN])),
        ("SmileLowerOverturn", Avg(SMILE, &[MOUTH_LOWER_OVERTURN])),
        ("SmileOverturn", Avg(SMILE, OVERTURN)),
        ("SmileApe", Avg(SMILE, &[MOUTH_APE_SHAPE])),
        ("SmileOverlay", Avg(SMILE, &[MOUTH_LOWER_OVERLAY])),
        ("SmilePout", Avg(SMILE, &[MOUTH_POUT])),
        // CheekPuffRight based.
        (
            "PuffRightUpperOverturn",
            Pn(CHEEK_PUFF_RIGHT, MOUTH_UPPER_OVERTURN),
        ),
        (
            "PuffRightLowerOverturn",
            Pn(CHEEK_PUFF_RIGHT, MOUTH_LOWER_OVERTURN),
        ),
        ("PuffRightOverturn", Max(&[CHEEK_PUFF_RIGHT], OVERTURN)),
        // CheekPuffLeft based.
        (
            "PuffLeftUpperOverturn",
            Pn(CHEEK_PUFF_LEFT, MOUTH_UPPER_OVERTURN),
        ),
        (
            "PuffLeftLowerOverturn",
            Pn(CHEEK_PUFF_LEFT, MOUTH_LOWER_OVERTURN),
        ),
        ("PuffLeftOverturn", Max(&[CHEEK_PUFF_LEFT], OVERTURN)),
        // CheekPuff left + right.
        ("PuffUpperOverturn", Avg(PUFF_RL, &[MOUTH_UPPER_OVERTURN])),
        ("PuffLowerOverturn", Avg(PUFF_RL, &[MOUTH_LOWER_OVERTURN])),
        ("PuffOverturn", Max(PUFF_RL, OVERTURN)),
        // Both tongue steps: -1 fully in, 0 on the edge, 1 fully out.
        ("TongueSteps", Steps(TONGUE_LONG_STEP1, TONGUE_LONG_STEP2)),
    ]
};

/// The legacy (SRanipal) lip parameters
/// (`LipShapeMerger.AllLipParameters`): one per SRanipal shape, then the
/// merged ones. All are `EParam`s with threshold 0.
pub fn legacy_lip() -> Vec<Def> {
    let mut o = Vec::new();
    for (i, name) in SR_NAMES.iter().enumerate() {
        eparam(&mut o, name, 0.0, true, f(move |v| sran(v.t, i)));
    }
    for (i, (name, _)) in MERGED.iter().enumerate() {
        eparam(&mut o, name, 0.0, true, f(move |v| MERGED[i].1.value(v.t)));
    }
    o
}

/// Every v2 parameter, in VRCFaceTracking's order (`ExpressionParameters`:
/// per shape, simple, then combined).
pub fn v2() -> Vec<Def> {
    let mut v = v2_shapes();
    v.extend(v2_eye());
    v.extend(v2_face());
    v
}

/// Everything VRCFaceTracking matches against an avatar, in its order
/// (`AllParameters_v2`, then `AllParameters_v1`: lip, then eye).
pub fn all() -> Vec<Def> {
    let mut v = v2();
    v.extend(legacy_lip());
    v.extend(legacy_eye());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(defs: &[Def], name: &str, t: &Tracking) -> f32 {
        let d = defs
            .iter()
            .find(|d| d.name == name && matches!(d.kind, Kind::Float))
            .unwrap_or_else(|| panic!("{name}"));
        (d.value)(&View {
            t,
            pupil_norm: 0.25,
        })
    }

    #[test]
    fn eye_values_follow_vrcft_formulas() {
        let defs = all();
        let mut t = Tracking::default();
        t.left.gaze = [0.2, -0.4];
        t.right.gaze = [0.4, 0.0];
        t.left.openness = 0.5;
        t.right.openness = 1.0;
        t.left.pupil_mm = 4.0;
        t.right.pupil_mm = 6.0;
        t.shapes[shape::EYE_WIDE_LEFT] = 0.4;
        t.shapes[shape::EYE_SQUINT_RIGHT] = 0.6;
        let eq = |name: &str, want: f32| {
            let got = value(&defs, name, &t);
            assert!((got - want).abs() < 1e-5, "{name}: {got} vs {want}");
        };
        eq("v2/EyeX", 0.3);
        eq("v2/EyeY", -0.2);
        eq("v2/EyeLeftY", -0.4);
        eq("v2/EyeOpen", 0.75);
        eq("v2/EyeClosedLeft", 0.5);
        eq("v2/EyeLidLeft", 0.5 * 0.75 + 0.4 * 0.25);
        eq("v2/EyeWide", 0.4);
        eq("v2/EyeSquint", 0.6);
        eq("v2/PupilDilation", 0.25);
        eq("v2/PupilDiameterLeft", 0.4);
        eq("v2/PupilDiameter", 0.5);
        eq("v2/EyeWideLeft", 0.4);
        eq("LeftEyeLid", 0.5);
        eq("EyesPupilDiameter", 5.0);
        eq("LeftEyeLidExpanded", 0.4 * 0.2 + 0.5 * 0.8);
        // Squeeze needs a closing lid: the right eye is fully open.
        eq("RightEyeLidExpandedSqueeze", 0.8);
    }

    #[test]
    fn every_name_has_its_parameter_kinds() {
        let defs = all();
        let kinds = |name: &str| defs.iter().filter(|d| d.name == name).count();
        assert_eq!(kinds("v2/EyeLeftX"), 3, "bool, float, binary");
        assert_eq!(
            kinds("LeftEyeLidExpanded"),
            3,
            "bool, float (no binary) + the separate binary"
        );
        assert_eq!(kinds("LeftEyeWidenToggle"), 1);
        assert!(defs
            .iter()
            .filter(|d| d.name.starts_with("v2/"))
            .all(|d| !d.legacy));
        // Face params are full EParams too.
        assert_eq!(kinds("v2/JawOpen"), 3);
        assert_eq!(kinds("v2/MouthSmileLeft"), 3);
        assert_eq!(kinds("v2/CheekPuffSuck"), 3);
        assert_eq!(kinds("JawOpen"), 3);
        assert_eq!(kinds("TongueSteps"), 3);
        assert!(defs
            .iter()
            .filter(|d| d.name == "JawOpen" || d.name == "PuffSuck")
            .all(|d| d.legacy));
    }

    /// A face mid-expression, values picked so every formula below can be
    /// worked out by hand.
    fn face() -> Tracking {
        let mut t = Tracking::default();
        for (i, v) in [
            (shape::JAW_RIGHT, 0.7),
            (shape::JAW_LEFT, 0.2),
            (shape::JAW_OPEN, 0.8),
            (shape::MOUTH_CLOSED, 0.3),
            (shape::CHEEK_PUFF_RIGHT, 0.6),
            (shape::CHEEK_PUFF_LEFT, 0.4),
            (shape::CHEEK_SUCK_RIGHT, 0.1),
            (shape::CHEEK_SUCK_LEFT, 0.3),
            (shape::MOUTH_CORNER_PULL_LEFT, 0.5),
            (shape::MOUTH_CORNER_SLANT_LEFT, 1.0),
            (shape::MOUTH_DIMPLE_LEFT, 0.7),
            (shape::MOUTH_FROWN_LEFT, 0.3),
            (shape::MOUTH_FROWN_RIGHT, 0.1),
            (shape::MOUTH_STRETCH_LEFT, 0.2),
            (shape::BROW_INNER_UP_RIGHT, 0.4),
            (shape::BROW_OUTER_UP_RIGHT, 0.8),
            (shape::BROW_LOWERER_RIGHT, 0.2),
            (shape::BROW_PINCH_RIGHT, 0.4),
            (shape::MOUTH_UPPER_UP_RIGHT, 0.2),
            (shape::LIP_PUCKER_UPPER_RIGHT, 0.5),
            (shape::LIP_FUNNEL_UPPER_RIGHT, 0.4),
            (shape::TONGUE_OUT, 0.75),
        ] {
            t.shapes[i] = v;
        }
        t
    }

    #[test]
    fn face_values_follow_vrcft_formulas() {
        let defs = all();
        let t = face();
        let eq = |name: &str, want: f32| {
            let got = value(&defs, name, &t);
            assert!((got - want).abs() < 1e-5, "{name}: {got} vs {want}");
        };
        // Per shape and simple shapes.
        eq("v2/JawOpen", 0.8);
        eq("v2/MouthUpperUpRight", 0.2);
        eq("v2/NeckFlexLeft", 0.0);
        eq("v2/MouthSmileLeft", 0.5 * 0.8 + 1.0 * 0.2);
        eq("v2/MouthSadLeft", 0.3); // frown beats stretch
        eq("v2/BrowUpRight", 0.8 * 0.6 + 0.4 * 0.4);
        eq("v2/BrowDownRight", 0.2 * 0.75 + 0.4 * 0.25);
        // Combined.
        eq("v2/JawX", 0.5);
        eq("v2/CheekPuffSuck", 0.5 - 0.2);
        eq("v2/CheekPuffSuckLeft", 0.1);
        eq("v2/SmileFrownLeft", 0.6 - 0.3);
        eq("v2/SmileSadLeft", 0.6 - 0.3);
        eq("v2/BrowExpressionRight", 0.6 - 0.25);
        eq("v2/LipFunnelUpper", 0.2);
        eq("v2/MouthCornerYLeft", 1.0 - 0.3);
        // Legacy SRanipal shapes.
        eq("JawOpen", 0.5); // jaw open minus closed lips
        eq("MouthApeShape", 0.3);
        eq("MouthSmileLeft", 0.7); // the dimple wins
        eq("MouthSadLeft", 0.0); // the smile cancels it
        eq("CheekSuck", 0.2);
        eq("MouthUpperUpRight", 0.2 + (1.0 - 0.5) * 0.4); // + un-puckered funnel
        eq("TongueLongStep1", 1.0);
        eq("TongueLongStep2", 0.5);
        eq("TongueUpLeftMorph", 0.0);
        // Legacy merged.
        eq("JawX", 0.5);
        eq("PuffSuckRight", 0.6 - 0.2);
        eq("PuffSuck", 0.6 - 0.2); // useMax: the bigger puff
        eq("JawOpenApe", 0.5 - 0.3);
        eq("JawOpenPuff", 0.5 - 0.5); // averaged puffs
        eq("SmileSadLeft", 0.7);
        eq("TongueSteps", 1.0 + 0.5 - 1.0);
    }

    #[test]
    fn neutral_face_is_neutral() {
        let defs = all();
        let t = Tracking::default();
        for d in defs
            .iter()
            .filter(|d| matches!(d.kind, Kind::Float) && !d.name.contains("Eye"))
        {
            let v = (d.value)(&View {
                t: &t,
                pupil_norm: 0.5,
            });
            // The tongue steps sit at "fully in"; pupils are eye params
            // (not checked here) apart from the diameter/dilation names.
            let want = match d.name.as_str() {
                "TongueSteps" => -1.0,
                "v2/PupilDilation" => 0.5,
                _ => 0.0,
            };
            assert_eq!(v, want, "{}", d.name);
        }
    }

    #[test]
    fn names_are_vrcfts_and_unique() {
        let defs = all();
        let floats: Vec<&str> = defs
            .iter()
            .filter(|d| matches!(d.kind, Kind::Float))
            .map(|d| d.name.as_str())
            .collect();
        let mut seen = std::collections::HashSet::new();
        for n in &floats {
            assert!(seen.insert(*n), "{n} twice");
        }
        // 88 shapes + 8 simple, 58 combined face, 37 SRanipal + 91 merged,
        // each a bool, a float and binary bits.
        assert_eq!(v2_shapes().len(), (88 + 8) * 3);
        assert_eq!(v2_face().len(), 58 * 3);
        assert_eq!(legacy_lip().len(), (37 + 91) * 3);
        assert!(floats.contains(&"v2/TongueOut"));
        assert!(floats.contains(&"v2/MouthSadRight"));
        assert!(floats.contains(&"MouthLowerDownInside"));
        assert!(!floats.contains(&"v2/Max") && !floats.contains(&"Max"));
    }
}
