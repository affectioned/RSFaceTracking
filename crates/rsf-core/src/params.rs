//! Every avatar parameter RSFaceTracking can drive, with the value it
//! carries. Names, formulas and encodings are VRCFaceTracking's
//! (Apache-2.0, see docs/VRCFaceTracking-LICENSE.txt:
//! `Params/Expressions/UnifiedExpressionsParameters.cs`,
//! `Params/Expressions/Legacy/Eye/EyeTrackingParams.cs`,
//! `Params/DataTypes/ParamContainers.cs`), so avatars built for it look
//! the same. Phase 1 covers the eyes; mouth and brows come with a face
//! source.

use crate::tracking::{shape, Tracking};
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

/// The v2 (current) eye parameters.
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

    // One parameter per eye shape (threshold 0: their bools stay false).
    for (name, i) in [
        ("v2/EyeSquintRight", shape::EYE_SQUINT_RIGHT),
        ("v2/EyeSquintLeft", shape::EYE_SQUINT_LEFT),
        ("v2/EyeWideRight", shape::EYE_WIDE_RIGHT),
        ("v2/EyeWideLeft", shape::EYE_WIDE_LEFT),
    ] {
        eparam(&mut o, name, 0.0, true, f(move |v| v.t.shape(i)));
    }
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

/// Everything, v2 first.
pub fn all() -> Vec<Def> {
    let mut v = v2_eye();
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
    }
}
