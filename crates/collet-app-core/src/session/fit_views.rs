//! `view.add_standard` keeps its views on the sheet and clear of the title block. A command
//! handler has no geometry, so the session runs the command, measures what it drew, and
//! moves or scales the views with further commands in the same undo step.

use collet_commands::BusError;
use collet_commands::builtin::drawing_view::ADD_STANDARD;
use collet_core::{DocId, SheetId, ViewId};
use collet_doc::Scale;
use serde_json::{Value, json};

use crate::Session;

/// `[left, bottom, right, top]` in sheet millimetres.
type Area = [f64; 4];

/// The scales tried when the views do not fit, largest first.
const SCALES: [(u32, u32); 17] = [
    (20, 1),
    (10, 1),
    (5, 1),
    (4, 1),
    (2, 1),
    (1, 1),
    (1, 2),
    (1, 4),
    (1, 5),
    (1, 8),
    (1, 10),
    (1, 20),
    (1, 25),
    (1, 50),
    (1, 100),
    (1, 200),
    (1, 500),
];
/// Room between a view and the sheet's edge or the title block: enough for a dimension,
/// else what still reads.
const ROOM: [f64; 2] = [10.0, 2.0];
/// Room between the views when they have to be moved together.
const GAP: f64 = 25.0;

/// One view: its box about its own position, and where it is from the front view.
#[derive(Debug, Clone, Copy)]
struct Placed {
    own: Area,
    off: [f64; 2],
}

fn boxed(view: &Placed, scale: f64) -> Area {
    let [x, y] = view.off;
    let [a, b, c, d] = view.own.map(|v| v * scale);
    [x + a, y + b, x + c, y + d]
}

fn overlaps(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Where the front view can go, nearest to `wanted`, so that every view is `room` inside
/// the sheet and clear of `taken`.
fn place(
    views: &[Placed],
    scale: f64,
    sheet: [f64; 2],
    taken: &[Area],
    wanted: [f64; 2],
    room: f64,
) -> Option<[f64; 2]> {
    let boxes: Vec<Area> = views.iter().map(|v| boxed(v, scale)).collect();
    for (i, a) in boxes.iter().enumerate() {
        if boxes[i + 1..].iter().any(|b| overlaps(a, b)) {
            return None;
        }
    }
    let mut low = [f64::MIN; 2];
    let mut high = [f64::MAX; 2];
    let mut barred: Vec<Area> = Vec::new();
    for b in &boxes {
        for axis in 0..2 {
            low[axis] = low[axis].max(room - b[axis]);
            high[axis] = high[axis].min(sheet[axis] - room - b[axis + 2]);
        }
        barred.extend(taken.iter().map(|t| {
            [
                t[0] - room - b[2],
                t[1] - room - b[3],
                t[2] + room - b[0],
                t[3] + room - b[1],
            ]
        }));
    }
    if low[0] > high[0] || low[1] > high[1] {
        return None;
    }
    // The nearest free place is at `wanted` or against a limit, on each axis.
    let along = |axis: usize| {
        let mut out = vec![
            wanted[axis].clamp(low[axis], high[axis]),
            low[axis],
            high[axis],
        ];
        out.extend(
            barred
                .iter()
                .flat_map(|b| [b[axis], b[axis + 2]])
                .filter(|v| (low[axis]..=high[axis]).contains(v)),
        );
        out
    };
    let ys = along(1);
    let mut best: Option<(f64, [f64; 2])> = None;
    for x in along(0) {
        for &y in &ys {
            if barred
                .iter()
                .any(|b| x > b[0] && x < b[2] && y > b[1] && y < b[3])
            {
                continue;
            }
            let far = (x - wanted[0]).hypot(y - wanted[1]);
            if best.is_none_or(|(d, _)| far < d) {
                best = Some((far, [x, y]));
            }
        }
    }
    best.map(|(_, at)| at)
}

/// The top and right views pulled in to `GAP` from the front view, on the sides they are on.
fn together(views: &[Placed; 3], scale: f64) -> [Placed; 3] {
    let [front, mut top, mut right] = *views;
    top.off[1] = if top.off[1] >= 0.0 {
        (front.own[3] - top.own[1]) * scale + GAP
    } else {
        (front.own[1] - top.own[3]) * scale - GAP
    };
    right.off[0] = if right.off[0] >= 0.0 {
        (front.own[2] - right.own[0]) * scale + GAP
    } else {
        (front.own[0] - right.own[2]) * scale - GAP
    };
    [front, top, right]
}

/// Where the views go and at which scale (`None` keeps the scale), or `None` if they are
/// fine as they are or nothing fits. The `own` boxes are at the scale the views have now,
/// `now` as a ratio.
fn fit(
    views: &[Placed; 3],
    now: f64,
    sheet: [f64; 2],
    taken: &[Area],
    front: [f64; 2],
) -> Option<([[f64; 2]; 3], Option<Scale>)> {
    if place(views, 1.0, sheet, taken, front, 0.0)
        .is_some_and(|at| (at[0] - front[0]).hypot(at[1] - front[1]) < 1e-6)
    {
        return None;
    }
    let scales = std::iter::once(None).chain(
        SCALES
            .iter()
            .filter(|(of, to)| f64::from(*of) / f64::from(*to) < now - 1e-12)
            .map(|&(of, to)| Some(Scale(of, to))),
    );
    for scale in scales {
        let factor = scale.map_or(1.0, |s| f64::from(s.0) / f64::from(s.1) / now);
        // The person's spacing shrinks with the views.
        let mut spread = *views;
        for v in &mut spread {
            v.off = v.off.map(|o| o * factor);
        }
        for room in ROOM {
            for layout in [spread, together(views, factor)] {
                if let Some(at) = place(&layout, factor, sheet, taken, front, room) {
                    let to = layout.map(|v| [at[0] + v.off[0], at[1] + v.off[1]]);
                    return Some((to, scale));
                }
            }
        }
    }
    None
}

impl Session {
    /// The box around what a view shows.
    fn shown_area(&mut self, drawing: &DocId, view: &ViewId) -> Option<Area> {
        let mut area: Option<Area> = None;
        for target in self.view_targets(drawing, view).ok()? {
            let r = target.radius.unwrap_or(0.0);
            for p in &target.points {
                let a = area.get_or_insert([p[0] - r, p[1] - r, p[0] + r, p[1] + r]);
                *a = [
                    a[0].min(p[0] - r),
                    a[1].min(p[1] - r),
                    a[2].max(p[0] + r),
                    a[3].max(p[1] + r),
                ];
            }
        }
        area
    }

    /// `view.add_standard` inside the open transaction, then the views fitted to the sheet.
    pub(super) fn add_standard_fitted(&mut self, params: Value) -> Result<Value, BusError> {
        let drawing = params["drawing"]
            .as_str()
            .and_then(|s| s.parse::<DocId>().ok());
        let sheet = params["sheet"]
            .as_str()
            .and_then(|s| s.parse::<SheetId>().ok());
        let done = self.bus.execute(ADD_STANDARD, params)?;
        if let (Some(drawing), Some(sheet)) = (drawing, sheet) {
            self.fit_standard(&drawing, &sheet, &done)?;
        }
        Ok(done)
    }

    /// Views that cannot be measured are left where they were put.
    fn fit_standard(
        &mut self,
        drawing: &DocId,
        sheet: &SheetId,
        done: &Value,
    ) -> Result<(), BusError> {
        let ids: Vec<ViewId> = ["front", "top", "right"]
            .iter()
            .filter_map(|k| done[*k].as_str()?.parse().ok())
            .collect();
        let Ok(found) = self.drawing_of(drawing) else {
            return Ok(());
        };
        let (Some(paper), [front_id, _, _]) = (found.sheet(sheet), ids.as_slice()) else {
            return Ok(());
        };
        let Some(front) = found.view(front_id).map(|v| v.position) else {
            return Ok(());
        };
        let mut views = Vec::new();
        for id in &ids {
            let (Some(view), Some(area)) = (found.view(id), self.shown_area(drawing, id)) else {
                return Ok(());
            };
            let [x, y] = view.position;
            views.push(Placed {
                own: [area[0] - x, area[1] - y, area[2] - x, area[3] - y],
                off: [x - front[0], y - front[1]],
            });
        }
        let Ok(views) = <[Placed; 3]>::try_from(views) else {
            return Ok(());
        };
        let mut taken: Vec<Area> = paper.title_area().into_iter().collect();
        let others: Vec<ViewId> = found
            .views
            .iter()
            .filter(|v| v.sheet == *sheet && !ids.contains(&v.id))
            .map(|v| v.id.clone())
            .collect();
        taken.extend(others.iter().filter_map(|v| self.shown_area(drawing, v)));
        let now = f64::from(paper.scale.0) / f64::from(paper.scale.1);
        let size = [paper.width, paper.height];
        let Some((to, scale)) = fit(&views, now, size, &taken, front) else {
            return Ok(());
        };
        // The sheet's own scale, which the title block states, while nothing else is on it.
        if let Some(scale) = scale {
            if others.is_empty() {
                self.bus.execute(
                    "sheet.set",
                    json!({"drawing": drawing, "sheet": sheet, "scale": scale}),
                )?;
            } else {
                for id in &ids {
                    self.bus.execute(
                        "view.set",
                        json!({"drawing": drawing, "view": id, "scale": scale}),
                    )?;
                }
            }
        }
        // The front view first: the others follow it, then take their own places.
        for (id, position) in ids.iter().zip(to) {
            self.bus.execute(
                "view.set",
                json!({"drawing": drawing, "view": id, "position": position}),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn views(w: f64, h: f64, across: f64, up: f64) -> [Placed; 3] {
        let own = [-w / 2.0, -h / 2.0, w / 2.0, h / 2.0];
        [[0.0, 0.0], [0.0, up], [across, 0.0]].map(|off| Placed { own, off })
    }

    const SHEET: [f64; 2] = [431.8, 279.4];
    const TITLE: Area = [260.0, 10.0, 420.0, 70.0];

    fn check(views: &[Placed; 3], to: [[f64; 2]; 3], factor: f64) {
        for (view, at) in views.iter().zip(to) {
            let [a, b, c, d] = view.own.map(|v| v * factor);
            let area = [at[0] + a, at[1] + b, at[0] + c, at[1] + d];
            assert!(area[0] >= 0.0 && area[1] >= 0.0, "{area:?}");
            assert!(area[2] <= SHEET[0] && area[3] <= SHEET[1], "{area:?}");
            assert!(!overlaps(&area, &TITLE), "{area:?}");
        }
    }

    #[test]
    fn views_that_fit_are_left_where_the_person_put_them() {
        let v = views(70.0, 30.0, 130.0, 84.0);
        assert_eq!(fit(&v, 1.0, SHEET, &[TITLE], [129.0, 98.0]), None);
    }

    #[test]
    fn views_on_the_title_block_move_off_it_at_the_same_scale() {
        let v = views(70.0, 30.0, 130.0, 84.0);
        let (to, scale) = fit(&v, 1.0, SHEET, &[TITLE], [200.0, 40.0]).expect("moves");
        assert_eq!(scale, None);
        check(&v, to, 1.0);
        // Still in line.
        assert!((to[1][0] - to[0][0]).abs() < 1e-9 && (to[2][1] - to[0][1]).abs() < 1e-9);
    }

    #[test]
    fn an_enlarged_sheet_steps_down_through_full_size() {
        // Views of 80 by 50 mm drawn at 4:1.
        let v = views(320.0, 200.0, 345.0, 225.0);
        let (to, scale) = fit(&v, 4.0, SHEET, &[TITLE], [129.0, 98.0]).expect("scales");
        assert_eq!(scale, Some(Scale(1, 1)));
        check(&v, to, 0.25);
    }

    #[test]
    fn views_too_large_for_the_sheet_take_a_smaller_scale() {
        let v = views(300.0, 200.0, 130.0, 84.0);
        let (to, scale) = fit(&v, 1.0, SHEET, &[TITLE], [129.0, 98.0]).expect("scales");
        assert_eq!(scale, Some(Scale(1, 4)));
        check(&v, to, 0.25);
    }
}
