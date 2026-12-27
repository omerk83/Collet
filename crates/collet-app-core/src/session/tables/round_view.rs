//! Where auto balloon puts its circles: round the view, inside the sheet's border and clear
//! of the tables and balloons already there.

use std::f64::consts::{PI, TAU};

use collet_doc::ViewAnchor;
use collet_kernel_api::geom::P2;

/// Half the room a balloon takes.
const HALF: f64 = 6.0;
/// How far the first ring stands outside the view.
const STAND_OFF: f64 = super::STAND_OFF;
/// The turn between places tried.
const STEP: f64 = PI / 36.0;

type Area = (P2, P2);

/// The room a balloon centred at `at` takes.
pub(super) fn balloon_box(at: P2) -> Area {
    ([at[0] - HALF, at[1] - HALF], [at[0] + HALF, at[1] + HALF])
}

fn free(at: P2, frame: Area, taken: &[Area]) -> bool {
    let (low, high) = balloon_box(at);
    let inside = (0..2).all(|k| low[k] >= frame.0[k] && high[k] <= frame.1[k]);
    inside
        && taken
            .iter()
            .all(|(a, b)| (0..2).any(|k| high[k] <= a[k] || low[k] >= b[k]))
}

/// A place for the balloon of each anchor, as its centre on the sheet. Each goes out from the
/// middle of `view` towards what it points at, turned or moved in or out if that is taken.
pub(super) fn place(
    tips: Vec<(ViewAnchor, P2)>,
    view: Area,
    frame: Area,
    mut taken: Vec<Area>,
) -> Vec<(ViewAnchor, P2)> {
    let (low, high) = view;
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let half = [(high[0] - low[0]) / 2.0, (high[1] - low[1]) / 2.0];
    let ring = half[0].hypot(half[1]) + STAND_OFF;
    let mut round: Vec<(f64, ViewAnchor)> = tips
        .into_iter()
        .map(|(anchor, tip)| ((tip[1] - middle[1]).atan2(tip[0] - middle[0]), anchor))
        .collect();
    round.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.anchor.cmp(&b.1.anchor))
    });
    round
        .into_iter()
        .map(|(wanted, anchor)| {
            let at = |angle: f64, radius: f64| {
                [
                    middle[0] + radius * angle.cos(),
                    middle[1] + radius * angle.sin(),
                ]
            };
            // Just outside the view's box that way, for a view with no room round its ring.
            let near = |angle: f64| {
                let (sin, cos) = angle.sin_cos();
                let to_x = half[0] / cos.abs().max(1e-9);
                let to_y = half[1] / sin.abs().max(1e-9);
                to_x.min(to_y) + STAND_OFF
            };
            let turns = (TAU / STEP).round() as i32 / 2;
            let found = (0..=turns)
                .flat_map(|n| [f64::from(n), -f64::from(n)])
                .map(|n| wanted + n * STEP)
                .flat_map(|angle| {
                    [ring, near(angle), ring + 2.0 * HALF, ring + 4.0 * HALF]
                        .map(|radius| at(angle, radius))
                })
                .find(|p| free(*p, frame, &taken));
            // Nowhere is free: where it was wanted, but on the sheet.
            let p = found.unwrap_or_else(|| {
                let p = at(wanted, ring);
                std::array::from_fn(|k| p[k].max(frame.0[k] + HALF).min(frame.1[k] - HALF))
            });
            taken.push(balloon_box(p));
            (anchor, p)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn anchor(name: &str) -> ViewAnchor {
        serde_json::from_value(serde_json::json!({
            "body": {"feature": "f_a", "slot": 0},
            "anchor": name,
        }))
        .unwrap()
    }

    const VIEW: Area = ([100.0, 150.0], [200.0, 190.0]);
    const FRAME: Area = ([10.0, 10.0], [270.0, 200.0]);

    fn overlap(a: P2, b: P2) -> bool {
        (0..2).all(|k| (a[k] - b[k]).abs() < 2.0 * HALF)
    }

    #[test]
    fn balloons_keep_off_each_other_tables_and_the_border() {
        // Two things to the same side, a balloon already there, a table below, and the
        // border 10 mm above the view.
        let old = [150.0, 115.0];
        let table: Area = ([90.0, 40.0], [220.0, 120.0]);
        let tips = vec![
            (anchor("edge a"), [150.0, 190.0]),
            (anchor("edge b"), [150.0, 190.0]),
            (anchor("edge c"), [150.0, 150.0]),
        ];
        let placed = place(tips, VIEW, FRAME, vec![balloon_box(old), table]);
        assert_eq!(placed.len(), 3);
        for (i, (_, p)) in placed.iter().enumerate() {
            assert!(free(*p, FRAME, &[table]), "{p:?}");
            assert!(!overlap(*p, old), "{p:?}");
            for (_, q) in &placed[i + 1..] {
                assert!(!overlap(*p, *q), "{p:?} {q:?}");
            }
        }
    }
}
