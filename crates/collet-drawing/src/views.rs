//! Where each kind of view looks from. Z is up in the model.
//!
//! Third angle (ASME, the default): a view placed to the right of another shows what is seen
//! from the right. First angle: it shows what is seen from the left.

use collet_kernel_api::View;
use collet_kernel_api::geom::{P2, V3, add, cross, scale, unit};

/// The named orientations a view can start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// Seen from -Y.
    Front,
    /// Seen from +Y.
    Back,
    /// Seen from above.
    Top,
    /// Seen from below.
    Bottom,
    /// Seen from -X.
    Left,
    /// Seen from +X.
    Right,
    /// Seen from +X, -Y, +Z at equal angles.
    Isometric,
}

/// Which side of its parent a projected view is placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Above.
    Up,
    /// Below.
    Down,
    /// Diagonally: a pictorial view from that corner.
    UpLeft,
    /// Diagonally up and right.
    UpRight,
    /// Diagonally down and left.
    DownLeft,
    /// Diagonally down and right.
    DownRight,
}

/// How projected views are arranged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Angle {
    /// ASME.
    #[default]
    Third,
    /// ISO.
    First,
}

/// The sheet's up direction of a view, in the model.
pub fn up(view: &View) -> V3 {
    cross(view.toward, view.right)
}

/// A view from `toward` with `upward` (not parallel to it) as near to straight up as it goes.
fn looking(toward: V3, upward: V3) -> Option<View> {
    let toward = unit(toward)?;
    let right = unit(cross(upward, toward))?;
    Some(View {
        toward,
        right,
        faceted: false,
    })
}

/// A named orientation.
pub fn named(orientation: Orientation) -> View {
    let (toward, right) = match orientation {
        Orientation::Front => ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
        Orientation::Back => ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
        Orientation::Top => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        Orientation::Bottom => ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0]),
        Orientation::Left => ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        Orientation::Right => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        Orientation::Isometric => {
            let third = 1.0 / 3.0_f64.sqrt();
            let half = std::f64::consts::FRAC_1_SQRT_2;
            ([third, -third, third], [half, half, 0.0])
        }
    };
    View {
        toward,
        right,
        faceted: false,
    }
}

/// The view unfolded from `parent` across the fold square to `aside`, a unit direction on the
/// parent's sheet: what is placed there.
fn unfolded(parent: &View, aside: P2, angle: Angle) -> View {
    let u = up(parent);
    let on_sheet = |d: P2| add(scale(parent.right, d[0]), scale(u, d[1]));
    let along = [aside[1], -aside[0]];
    let sense = match angle {
        Angle::Third => 1.0,
        Angle::First => -1.0,
    };
    let depth = scale(parent.toward, -sense);
    let fold = on_sheet(along);
    let axis = |k: usize| add(scale(fold, along[k]), scale(depth, aside[k]));
    View {
        toward: scale(on_sheet(aside), sense),
        right: axis(0),
        faceted: parent.faceted,
    }
}

/// The view projected from `parent` to the side it is placed on.
pub fn projected(parent: &View, placement: Placement, angle: Angle) -> View {
    let (x, y) = match placement {
        Placement::Left => (-1.0, 0.0),
        Placement::Right => (1.0, 0.0),
        Placement::Up => (0.0, 1.0),
        Placement::Down => (0.0, -1.0),
        Placement::UpLeft => (-1.0, 1.0),
        Placement::UpRight => (1.0, 1.0),
        Placement::DownLeft => (-1.0, -1.0),
        Placement::DownRight => (1.0, -1.0),
    };
    if x == 0.0 || y == 0.0 {
        return unfolded(parent, [x, y], angle);
    }
    let sense = match angle {
        Angle::Third => 1.0,
        Angle::First => -1.0,
    };
    let u = up(parent);
    let corner = add(scale(parent.right, x * sense), scale(u, y * sense));
    let toward = add(corner, parent.toward);
    let mut view = looking(toward, u).unwrap_or(*parent);
    view.faceted = parent.faceted;
    view
}

/// The side of an edge or cutting line, drawn from `from` to `to`, on which the view square
/// to it is taken: a unit direction on the sheet. `None` if the two points are one.
pub fn section_side(from: P2, to: P2, flip: bool, angle: Angle) -> Option<P2> {
    let aside = beside(from, to, flip)?;
    Some(match angle {
        Angle::Third => aside,
        Angle::First => [-aside[0], -aside[1]],
    })
}

/// Where the view square to a line is placed: above it (right of an upright one), or on the
/// other side with `flip`.
fn beside(from: P2, to: P2, flip: bool) -> Option<P2> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy);
    if length < 1e-9 {
        return None;
    }
    let mut aside = [-dy / length, dx / length];
    if aside[1] < -1e-9 || (aside[1].abs() <= 1e-9 && aside[0] < 0.0) {
        aside = [-aside[0], -aside[1]];
    }
    if flip {
        aside = [-aside[0], -aside[1]];
    }
    Some(aside)
}

/// The view square to a straight edge that `parent` draws from `from` to `to`. It is placed
/// above the edge (to the right of an upright one), or on the other side with `flip`. `None`
/// if the two points are one.
pub fn auxiliary(parent: &View, from: P2, to: P2, flip: bool, angle: Angle) -> Option<View> {
    Some(unfolded(parent, beside(from, to, flip)?, angle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: View, b: View) {
        let near = |x: V3, y: V3| x.iter().zip(y).all(|(x, y)| (x - y).abs() < 1e-12);
        assert!(
            near(a.toward, b.toward) && near(a.right, b.right),
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn third_and_first_angle_give_the_standard_views() {
        use Orientation::{Back, Bottom, Front, Left, Right, Top};
        let front = named(Front);
        let third = [
            (Placement::Up, Top),
            (Placement::Down, Bottom),
            (Placement::Right, Right),
            (Placement::Left, Left),
        ];
        for (placement, seen) in third {
            same(projected(&front, placement, Angle::Third), named(seen));
        }
        let first = [
            (Placement::Up, Bottom),
            (Placement::Down, Top),
            (Placement::Right, Left),
            (Placement::Left, Right),
        ];
        for (placement, seen) in first {
            same(projected(&front, placement, Angle::First), named(seen));
        }
        // Twice to the right is the back.
        let side = projected(&front, Placement::Right, Angle::Third);
        same(
            projected(&side, Placement::Right, Angle::Third),
            named(Back),
        );
    }

    #[test]
    fn a_diagonal_from_the_front_is_the_isometric_view() {
        let iso = projected(&named(Orientation::Front), Placement::UpRight, Angle::Third);
        same(iso, named(Orientation::Isometric));
    }

    #[test]
    fn an_auxiliary_view_keeps_the_edge_direction_and_looks_square_to_it() {
        let front = named(Orientation::Front);
        // An upright edge: the view is placed to the right, as the right view is.
        let upright = auxiliary(&front, [0.0, 0.0], [0.0, 5.0], false, Angle::Third);
        same(upright.expect("a view"), named(Orientation::Right));
        let slope = auxiliary(&front, [0.0, 0.0], [3.0, 4.0], false, Angle::Third);
        let slope = slope.expect("a view");
        // The edge runs (3, 0, 4)/5 in the model and keeps that direction on the sheet.
        let edge = [0.6, 0.0, 0.8];
        let dot = |a: V3, b: V3| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        assert!(dot(slope.toward, edge).abs() < 1e-12);
        assert!((dot(edge, slope.right) - 0.6).abs() < 1e-12);
        assert!((dot(edge, up(&slope)) - 0.8).abs() < 1e-12);
        assert!(auxiliary(&front, [1.0, 1.0], [1.0, 1.0], false, Angle::Third).is_none());
    }
}
