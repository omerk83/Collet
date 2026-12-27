//! Telling the silhouettes of a round face apart.
//!
//! A cylinder seen from the side shows two straight outlines. Both belong to the same face in
//! the same view, so the face name alone does not say which. What does is the direction from
//! the axis to the outline, kept with the dimension from when it was attached. It is compared,
//! never measured: an outline is taken only if it still lies within 60° of that direction.
//!
//! Silhouettes are offered only where the model says which is which: cylinders and cones (by
//! that direction), spheres (there is one) and tori seen along their axis (inner and outer).
//! Free-form silhouettes cannot be told apart, so nothing is attached to them.

use collet_kernel_api::geom::{P3, V3, dot, norm, scale, sub, unit};
use collet_kernel_api::{Surface, View};

/// Which outline of a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// A cylinder or cone: the direction from the axis to the outline, in thousandths.
    Flank([i16; 3]),
    /// A sphere's one outline.
    Round,
    /// A torus seen along its axis: true for the outer circle.
    Ring(bool),
}

/// The part of `v` square to the unit vector `n`.
fn across(v: V3, n: V3) -> V3 {
    sub(v, scale(n, dot(v, n)))
}

/// The direction from the axis of a cylinder or cone to the point `at` of its outline, as
/// seen in `view`: square to both the axis and the view.
fn radial(origin: P3, axis: V3, view: &View, at: P3) -> Option<V3> {
    let axis = unit(axis)?;
    let out = across(across(sub(at, origin), axis), view.toward);
    (norm(out) > 1e-7).then(|| unit(out)).flatten()
}

/// Which outline of `surface` the point `at` lies on, seen in `view`. `None` if the surface's
/// outlines cannot be told apart.
pub(crate) fn side_of(surface: &Surface, view: &View, at: P3) -> Option<Side> {
    match *surface {
        Surface::Cylinder { origin, axis, .. } => {
            radial(origin, axis, view, at).map(|n| Side::Flank(thousandths(n)))
        }
        Surface::Cone { apex, axis, .. } => {
            radial(apex, axis, view, at).map(|n| Side::Flank(thousandths(n)))
        }
        Surface::Sphere { .. } => Some(Side::Round),
        Surface::Torus {
            center,
            axis,
            major,
            ..
        } => {
            let axis = unit(axis)?;
            (dot(axis, view.toward).abs() > 1.0 - 1e-9)
                .then(|| Side::Ring(norm(across(sub(at, center), axis)) > major))
        }
        _ => None,
    }
}

fn thousandths(v: V3) -> [i16; 3] {
    v.map(|x| (x * 1000.0).round() as i16)
}

/// How an outline through `at` compares with the stored `side`.
pub(crate) enum Match {
    /// It is that outline.
    Same,
    /// It is another one.
    Other,
    /// The axis has turned so far that it could be either.
    Unclear,
}

pub(crate) fn matches(side: Side, surface: &Surface, view: &View, at: P3) -> Match {
    let same = |yes: bool| if yes { Match::Same } else { Match::Other };
    let (Some(now), Side::Flank(stored)) = (side_of(surface, view, at), side) else {
        return same(side_of(surface, view, at) == Some(side));
    };
    let Side::Flank(now) = now else {
        return Match::Other;
    };
    let vector = |v: [i16; 3]| v.map(|x| f64::from(x) / 1000.0);
    let cos = dot(vector(now), vector(stored));
    if cos > 0.5 {
        Match::Same
    } else if cos < -0.5 {
        Match::Other
    } else {
        Match::Unclear
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRONT: View = View {
        toward: [0.0, -1.0, 0.0],
        right: [1.0, 0.0, 0.0],
        faceted: false,
    };

    /// A cylinder of radius 2 whose axis is `degrees` from the sheet's right, and a point on
    /// its upper (`1.0`) or lower (`-1.0`) outline.
    fn cylinder(degrees: f64, which: f64, axis_sign: f64) -> (Surface, P3) {
        let (s, c) = degrees.to_radians().sin_cos();
        let axis = [c * axis_sign, 0.0, -s * axis_sign];
        let at = [5.0 * c + 2.0 * s * which, 0.0, -5.0 * s + 2.0 * c * which];
        let surface = Surface::Cylinder {
            origin: [0.0; 3],
            axis,
            radius: 2.0,
        };
        (surface, at)
    }

    #[test]
    fn an_outline_keeps_its_side_as_the_axis_tilts_and_whichever_way_the_kernel_points_it() {
        let (surface, at) = cylinder(50.0, 1.0, 1.0);
        let side = side_of(&surface, &FRONT, at).expect("a flank");
        for degrees in [45.0, 43.0, 40.0, 10.0, 80.0] {
            for sign in [1.0, -1.0] {
                let (surface, upper) = cylinder(degrees, 1.0, sign);
                assert!(matches!(
                    matches(side, &surface, &FRONT, upper),
                    Match::Same
                ));
                let (surface, lower) = cylinder(degrees, -1.0, sign);
                assert!(matches!(
                    matches(side, &surface, &FRONT, lower),
                    Match::Other
                ));
            }
        }
    }

    #[test]
    fn an_axis_turned_a_quarter_turn_is_not_guessed() {
        let (surface, at) = cylinder(0.0, 1.0, 1.0);
        let side = side_of(&surface, &FRONT, at).expect("a flank");
        let (surface, at) = cylinder(90.0, 1.0, 1.0);
        assert!(matches!(
            matches(side, &surface, &FRONT, at),
            Match::Unclear
        ));
    }
}
