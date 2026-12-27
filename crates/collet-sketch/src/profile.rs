//! The closed areas a sketch encloses.
//!
//! The curves are split wherever they cross or touch (lines, arcs and circles, in closed
//! form; see `arrangement.rs`), and every bounded face of the resulting drawing is a
//! [`Region`]. Each segment of a region's boundary still names the entity it comes from, so
//! that faces swept from it are named after that entity; a curve split into pieces gives a
//! segment per piece, all with the entity's id.
//!
//! A face that lies inside another face's hole is nested one level deeper ([`Region::depth`]).
//! For outlines that do not cross, the faces at even depth are exactly the areas of the
//! even-odd rule (a loop inside a loop is a hole, a loop inside that an area again), which is
//! what a feature sweeps when it is not told which regions to use.
//!
//! Pieces that hang free (a line that sticks out of an outline) bound nothing and are ignored.
//! Lines that overlap along a stretch are not split against each other.

use std::f64::consts::TAU;

use collet_core::EntityId;

use crate::arrangement::{Curve, Half, Piece, arrange, cycle_area2, cycle_contains};
use crate::entity::{Entity, Geom, P2};
use crate::freeform::Free;
use crate::text::{Piece as Side, TextSpec};

/// An oriented piece of a loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Path {
    /// A straight segment from `from` to `to`.
    Line {
        /// Start.
        from: P2,
        /// End.
        to: P2,
    },
    /// An arc from `from` to `to` about `center`.
    Arc {
        /// Centre.
        center: P2,
        /// Start.
        from: P2,
        /// End.
        to: P2,
        /// True if it runs counter-clockwise.
        ccw: bool,
    },
    /// A full circle.
    Circle {
        /// Centre.
        center: P2,
        /// Radius.
        radius: f64,
    },
    /// A full ellipse. It is a closed loop on its own.
    Ellipse {
        /// Centre.
        center: P2,
        /// End of one axis.
        major: P2,
        /// End of the other axis, at a right angle to the first.
        minor: P2,
    },
    /// A spline as its cubic Bézier spans, in the direction the loop runs.
    Spline {
        /// The spans: each starts where the one before ended.
        spans: Vec<[P2; 4]>,
    },
}

/// One entity's part in a loop.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// The sketch entity.
    pub entity: EntityId,
    /// Its geometry in the direction the loop runs.
    pub path: Path,
}

/// A closed chain: each segment starts where the one before ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Loop {
    /// The segments in order.
    pub segments: Vec<Segment>,
}

/// One connected area: a bounded face of the drawing. The outer loop runs counter-clockwise,
/// holes clockwise (a circle has no direction).
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    /// The outer boundary.
    pub outer: Loop,
    /// The holes.
    pub holes: Vec<Loop>,
    /// How many faces it is nested in: 0 for a face in no other face's hole. Faces at even
    /// depth are the ones swept when no region is chosen.
    pub depth: usize,
}

/// Why a sketch has no usable profile.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProfileError {
    /// Nothing but points and construction geometry.
    #[error("the sketch has no closed outline")]
    Empty,
    /// Curves that enclose nothing; the first free end.
    #[error("the outline is open at ({}, {}), the end of `{entity}`", at[0], at[1])]
    Open {
        /// The entity whose end is free.
        entity: EntityId,
        /// The free end.
        at: P2,
    },
    /// An ellipse or a spline that crosses or touches another curve (or itself) away from
    /// its ends. They are not split, so they may meet others only end to end.
    #[error(
        "`{entity}` crosses or touches `{other}`: ellipses and splines may meet other curves \
         only at their ends"
    )]
    Crossing {
        /// The ellipse or spline.
        entity: EntityId,
        /// The curve it meets (itself for a self-crossing).
        other: EntityId,
    },
    /// A text entity whose id is too long to take the suffix that names its outline pieces.
    #[error("`{entity}` is too long an id for text used in a feature")]
    TextId {
        /// The entity.
        entity: EntityId,
    },
    /// A curve without length, or an arc whose ends coincide.
    #[error("`{entity}` has no length")]
    Degenerate {
        /// The entity.
        entity: EntityId,
    },
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Path {
    /// Twice the signed area this path adds to a loop (exact, arcs included).
    fn area2(&self) -> f64 {
        match *self {
            Path::Line { from, to } => from[0] * to[1] - from[1] * to[0],
            Path::Arc {
                center,
                from,
                to,
                ccw,
            } => {
                let r = dist(center, from);
                let (a0, a1) = (
                    (from[1] - center[1]).atan2(from[0] - center[0]),
                    (to[1] - center[1]).atan2(to[0] - center[0]),
                );
                let mut phi = (a1 - a0).rem_euclid(TAU);
                if phi == 0.0 {
                    phi = TAU;
                }
                if !ccw {
                    phi -= TAU;
                }
                from[0] * to[1] - from[1] * to[0] + r * r * (phi - phi.sin())
            }
            Path::Circle { radius, .. } => TAU * radius * radius,
            Path::Ellipse {
                center,
                major,
                minor,
            } => TAU * dist(center, major) * dist(center, minor),
            Path::Spline { ref spans } => spans.iter().map(crate::freeform::bezier_area2).sum(),
        }
    }
}

impl Loop {
    /// The area it encloses, positive when it runs counter-clockwise (a lone circle counts as
    /// counter-clockwise).
    pub fn area(&self) -> f64 {
        self.segments.iter().map(|s| s.path.area2()).sum::<f64>() / 2.0
    }
}

impl Region {
    /// The area: the outer loop's less the holes'.
    pub fn area(&self) -> f64 {
        self.outer.area().abs() - self.holes.iter().map(|h| h.area().abs()).sum::<f64>()
    }

    /// The entities on the outer loop, each once, in loop order. A feature identifies the
    /// region it sweeps by this set.
    pub fn outer_entities(&self) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = Vec::new();
        for s in &self.outer.segments {
            if !out.contains(&s.entity) {
                out.push(s.entity.clone());
            }
        }
        out
    }
}

/// The pieces of one cycle merged back where consecutive pieces continue one entity, as a
/// loop that starts where the entity order says.
fn to_loop(pieces: &[Piece], cycle: &[Half], ids: &[&EntityId], order: &[usize]) -> (Loop, Key) {
    // Does half `b` continue half `a` along the same curve?
    let continues = |a: Half, b: Half| {
        let (p, q) = (&pieces[a / 2], &pieces[b / 2]);
        if p.curve != q.curve || a % 2 != b % 2 {
            return false;
        }
        let step = |k: usize, d: isize| -> Option<usize> {
            let k = k as isize + d;
            if p.closed {
                Some(k.rem_euclid(p.count as isize) as usize)
            } else {
                usize::try_from(k).ok().filter(|k| *k < p.count)
            }
        };
        step(p.index, if a.is_multiple_of(2) { 1 } else { -1 }) == Some(q.index)
    };
    let n = cycle.len();
    // Start the merging at a half that does not continue the one before it.
    let first = (0..n)
        .find(|i| !continues(cycle[(i + n - 1) % n], cycle[*i]))
        .unwrap_or(0);
    let mut runs: Vec<Vec<Half>> = Vec::new();
    for i in 0..n {
        let h = cycle[(first + i) % n];
        match runs.last_mut() {
            Some(run) if continues(*run.last().expect("non-empty"), h) => run.push(h),
            _ => runs.push(vec![h]),
        }
    }
    // (segment, curve, smallest parameter on the curve, as drawn)
    let mut segments: Vec<(Segment, usize, f64, bool)> = runs
        .iter()
        .map(|run| {
            let (h0, h1) = (run[0], run[run.len() - 1]);
            let piece = &pieces[h0 / 2];
            let forward = h0 % 2 == 0;
            let from = pieces[h0 / 2].ends(forward).0;
            let to = pieces[h1 / 2].ends(forward).1;
            let path = match piece.round {
                _ if piece.free.is_some() => piece.free.expect("checked").path(forward),
                None => Path::Line { from, to },
                Some((center, radius)) if piece.closed && run.len() == piece.count => {
                    Path::Circle { center, radius }
                }
                Some((center, _)) => Path::Arc {
                    center,
                    from,
                    to,
                    ccw: forward,
                },
            };
            let low = run
                .iter()
                .map(|h| pieces[h / 2].u0)
                .fold(f64::INFINITY, f64::min);
            (
                Segment {
                    entity: ids[piece.curve].clone(),
                    path,
                },
                piece.curve,
                low,
                forward,
            )
        })
        .collect();
    // Start at the first entity in sketch order (where it starts along its curve). A loop
    // that runs the way that entity was drawn starts with it; one that runs against it ends
    // with it. This is the order the first version of this module gave, kept so that
    // existing sketches give the same loops.
    let key = |s: &(Segment, usize, f64, bool)| (order[s.1], s.2);
    let m = (0..segments.len())
        .min_by(|a, b| {
            key(&segments[*a])
                .partial_cmp(&key(&segments[*b]))
                .expect("finite")
        })
        .expect("a cycle has pieces");
    let first = Key(order[segments[m].1], segments[m].2, !segments[m].3);
    let len = segments.len();
    let shift = if segments[m].3 { m } else { (m + 1) % len };
    segments.rotate_left(shift);
    let lp = Loop {
        segments: segments.into_iter().map(|s| s.0).collect(),
    };
    (lp, first)
}

/// Where a loop comes in the list: its first entity in sketch order, where along that entity
/// it starts, and the way it runs (as drawn first). Regions and holes are listed by it.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
struct Key(usize, f64, bool);

/// One curve of the drawing as the arrangement takes it: an entity, or one side of a letter.
struct Drawn {
    id: EntityId,
    geom: Option<Geom>,
    free: Option<Free>,
}

/// The sides of a text's letters, each under the text's id with the letter, loop and side
/// added (`e_abc` gives `e_abct3c0s5`), so that every face has its own name.
fn letters(entity: &Entity, at: P2, spec: &TextSpec) -> Result<Vec<Drawn>, ProfileError> {
    let mut out = Vec::new();
    for (letter, contours) in crate::text::by_letter(at, spec) {
        for (c, contour) in contours.iter().enumerate() {
            for (s, piece) in contour.iter().enumerate() {
                let id =
                    EntityId::parse(&format!("{}t{letter}c{c}s{s}", entity.id)).map_err(|_| {
                        ProfileError::TextId {
                            entity: entity.id.clone(),
                        }
                    })?;
                let (geom, free) = match *piece {
                    Side::Line(from, to) => (Some(Geom::Line { from, to }), None),
                    Side::Bezier(span) => (None, Some(Free::bezier(span))),
                };
                out.push(Drawn { id, geom, free });
            }
        }
    }
    Ok(out)
}

/// The closed areas enclosed by the non-construction curves of `entities`:
/// every bounded face of the drawing they make, curves split where they cross. Points closer
/// than `tolerance` are the same point.
///
/// The result does not depend on the direction in which each entity was drawn. Its order
/// follows the order of `entities`: regions by the first entity on their outer loop, holes
/// likewise.
pub fn regions(entities: &[Entity], tolerance: f64) -> Result<Vec<Region>, ProfileError> {
    let mut drawn = Vec::new();
    for entity in entities
        .iter()
        .filter(|e| !e.construction && !matches!(e.geom, Geom::Point { .. }))
    {
        match &entity.geom {
            Geom::Text { at, spec } => drawn.extend(letters(entity, *at, spec)?),
            geom => drawn.push(Drawn {
                id: entity.id.clone(),
                geom: Some(geom.clone()),
                // Ellipses and splines first: the curves refer to them.
                free: Free::of(entity, tolerance)?,
            }),
        }
    }
    let mut curves = Vec::new();
    let mut ids: Vec<&EntityId> = Vec::new();
    let mut order = Vec::new();
    for (i, item) in drawn.iter().enumerate() {
        let degenerate = || ProfileError::Degenerate {
            entity: item.id.clone(),
        };
        let curve = match (&item.geom, &item.free) {
            (_, Some(free)) => Curve::Free(free),
            (&Some(Geom::Line { from, to }), _) if dist(from, to) > tolerance => {
                Curve::Line { from, to }
            }
            (&Some(Geom::Arc { center, from, to }), _)
                if dist(from, to) > tolerance && dist(center, from) > tolerance =>
            {
                Curve::arc(center, from, to)
            }
            (&Some(Geom::Circle { center, radius }), _) if radius > tolerance => {
                Curve::circle(center, radius)
            }
            _ => return Err(degenerate()),
        };
        curves.push(curve);
        ids.push(&item.id);
        order.push(i);
    }
    if curves.is_empty() {
        return Err(ProfileError::Empty);
    }
    if let Some((a, b)) = crate::freeform::crossing(&curves, tolerance) {
        return Err(ProfileError::Crossing {
            entity: ids[a].clone(),
            other: ids[b].clone(),
        });
    }
    let found = arrange(&curves, tolerance);
    let pieces = &found.pieces;
    let areas: Vec<f64> = found
        .cycles
        .iter()
        .map(|c| cycle_area2(pieces, c))
        .collect();
    let faces: Vec<usize> = (0..found.cycles.len())
        .filter(|c| areas[*c] > 0.0)
        .collect();
    if faces.is_empty() {
        return Err(match found.free_end {
            Some((curve, at)) => ProfileError::Open {
                entity: ids[curve].clone(),
                at,
            },
            None => ProfileError::Empty,
        });
    }
    // Each connected part has one outline seen from outside; it is a hole of the smallest
    // face of another part that holds it.
    let outlines: Vec<usize> = (0..found.cycles.len())
        .filter(|c| areas[*c] <= 0.0)
        .collect();
    let parent_of = |outline: usize| -> Option<usize> {
        let probe = pieces[found.cycles[outline][0] / 2].middle();
        faces
            .iter()
            .copied()
            .filter(|f| found.part[*f] != found.part[outline])
            .filter(|f| cycle_contains(pieces, &found.cycles[*f], probe))
            .min_by(|a, b| areas[*a].total_cmp(&areas[*b]))
    };
    let parents: Vec<Option<usize>> = outlines.iter().map(|o| parent_of(*o)).collect();
    // A face's depth: one more than the face its part's outline is a hole of.
    let mut depth = vec![usize::MAX; found.cycles.len()];
    fn depth_of(
        f: usize,
        part: &[usize],
        outlines: &[usize],
        parents: &[Option<usize>],
        depth: &mut [usize],
    ) -> usize {
        if depth[f] == usize::MAX {
            let outline = outlines.iter().position(|o| part[*o] == part[f]);
            depth[f] = match outline.and_then(|o| parents[o]) {
                Some(p) => depth_of(p, part, outlines, parents, depth) + 1,
                None => 0,
            };
        }
        depth[f]
    }

    let loop_of = |c: usize| to_loop(pieces, &found.cycles[c], &ids, &order);
    let mut out: Vec<(Key, Region)> = faces
        .iter()
        .map(|f| {
            let mut holes: Vec<(Key, Loop)> = outlines
                .iter()
                .zip(&parents)
                .filter(|(_, p)| **p == Some(*f))
                .map(|(o, _)| {
                    let (lp, key) = loop_of(*o);
                    (key, lp)
                })
                .collect();
            holes.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite"));
            let (outer, key) = loop_of(*f);
            (
                key,
                Region {
                    outer,
                    holes: holes.into_iter().map(|(_, h)| h).collect(),
                    depth: depth_of(*f, &found.part, &outlines, &parents, &mut depth),
                },
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite"));
    Ok(out.into_iter().map(|(_, r)| r).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> EntityId {
        EntityId::parse(text).expect("valid id")
    }

    fn line(name: &str, from: P2, to: P2) -> Entity {
        Entity {
            id: id(name),
            geom: Geom::Line { from, to },
            construction: false,
            reference: None,
            follows: None,
        }
    }

    fn circle(name: &str, center: P2, radius: f64) -> Entity {
        Entity {
            id: id(name),
            geom: Geom::Circle { center, radius },
            construction: false,
            reference: None,
            follows: None,
        }
    }

    fn rectangle(prefix: &str, x: f64, y: f64, w: f64, h: f64) -> Vec<Entity> {
        let p = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        (0..4)
            .map(|i| line(&format!("e_{prefix}{}", i + 1), p[i], p[(i + 1) % 4]))
            .collect()
    }

    fn ids(lp: &Loop) -> Vec<String> {
        lp.segments.iter().map(|s| s.entity.to_string()).collect()
    }

    fn area(region: &Region) -> f64 {
        region.area()
    }

    #[test]
    fn a_rectangle_is_one_region_in_entity_order() {
        let found = regions(&rectangle("a", 0.0, 0.0, 40.0, 20.0), 1e-9).expect("closed");
        assert_eq!(found.len(), 1);
        assert_eq!(ids(&found[0].outer), ["e_a1", "e_a2", "e_a3", "e_a4"]);
        assert!(found[0].holes.is_empty());
        assert_eq!(area(&found[0]), 800.0);
    }

    #[test]
    fn the_direction_entities_were_drawn_in_does_not_matter() {
        let mut entities = rectangle("a", 0.0, 0.0, 40.0, 20.0);
        // Flip two of the lines and shuffle the list.
        for i in [1, 3] {
            if let Geom::Line { from, to } = entities[i].geom {
                entities[i].geom = Geom::Line { from: to, to: from };
            }
        }
        entities.swap(0, 2);
        let found = regions(&entities, 1e-9).expect("closed");
        assert_eq!(found.len(), 1);
        assert_eq!(
            area(&found[0]),
            800.0,
            "the outer loop runs counter-clockwise"
        );
        let mut on_loop = ids(&found[0].outer);
        on_loop.sort();
        assert_eq!(on_loop, ["e_a1", "e_a2", "e_a3", "e_a4"]);
        // Each segment starts where the one before ended.
        let segments = &found[0].outer.segments;
        for (a, b) in segments.iter().zip(segments.iter().cycle().skip(1)) {
            let (Path::Line { to, .. }, Path::Line { from, .. }) = (&a.path, &b.path) else {
                panic!("lines only");
            };
            assert_eq!(to, from);
        }
    }

    #[test]
    fn loops_inside_loops_alternate_between_holes_and_areas() {
        let mut entities = rectangle("a", 0.0, 0.0, 40.0, 20.0);
        entities.push(circle("e_h1", [20.0, 10.0], 5.0));
        entities.extend(rectangle("b", 19.0, 9.0, 2.0, 2.0));
        entities.extend(rectangle("d", 100.0, 0.0, 10.0, 10.0));
        entities.push(Entity {
            construction: true,
            reference: None,
            ..line("e_x1", [0.0, 0.0], [40.0, 20.0])
        });
        entities.push(Entity {
            id: id("e_x2"),
            geom: Geom::Point { at: [1.0, 1.0] },
            construction: false,
            reference: None,
            follows: None,
        });
        let all = regions(&entities, 1e-9).expect("closed");
        // Four faces: the plate less the hole, the ring between the hole and the small
        // square, the square, and the separate square.
        assert_eq!(all.len(), 4);
        let ring = &all[1];
        assert_eq!((ids(&ring.outer), ring.depth), (vec!["e_h1".to_owned()], 1));
        // A hole runs clockwise: the square, drawn counter-clockwise, is walked backwards.
        assert_eq!(ids(&ring.holes[0]), ["e_b4", "e_b3", "e_b2", "e_b1"]);
        let exact = std::f64::consts::PI * 25.0 - 4.0;
        assert!((ring.area() - exact).abs() < 1e-9, "{}", ring.area());
        // The even-depth faces are what the even-odd rule gives, as before.
        let found: Vec<Region> = all.into_iter().filter(|r| r.depth % 2 == 0).collect();
        assert_eq!(found.len(), 3);
        assert_eq!(ids(&found[0].outer)[0], "e_a1");
        assert_eq!(found[0].holes.len(), 1);
        assert_eq!(ids(&found[0].holes[0]), ["e_h1"]);
        assert_eq!(
            (ids(&found[1].outer)[0].as_str(), found[1].depth),
            ("e_b1", 2)
        );
        assert_eq!(area(&found[1]), 4.0);
        assert_eq!(ids(&found[2].outer)[0], "e_d1");
        assert_eq!(area(&found[2]), 100.0);
        // The plate minus the hole, exactly.
        let exact = 800.0 - std::f64::consts::PI * 25.0;
        assert!(
            (area(&found[0]) - exact).abs() < 1e-9,
            "{}",
            area(&found[0])
        );
    }

    #[test]
    fn a_slot_made_of_lines_and_arcs_closes() {
        let arc = |name: &str, center: P2, from: P2, to: P2| Entity {
            id: id(name),
            geom: Geom::Arc { center, from, to },
            construction: false,
            reference: None,
            follows: None,
        };
        let entities = vec![
            line("e_s1", [0.0, -2.0], [10.0, -2.0]),
            arc("e_s2", [10.0, 0.0], [10.0, -2.0], [10.0, 2.0]),
            line("e_s3", [0.0, 2.0], [10.0, 2.0]),
            arc("e_s4", [0.0, 0.0], [0.0, 2.0], [0.0, -2.0]),
        ];
        let found = regions(&entities, 1e-9).expect("closed");
        assert_eq!(found.len(), 1);
        assert_eq!(ids(&found[0].outer), ["e_s1", "e_s2", "e_s3", "e_s4"]);
        // The third line is walked against the direction it was drawn in.
        assert_eq!(
            found[0].outer.segments[2].path,
            Path::Line {
                from: [10.0, 2.0],
                to: [0.0, 2.0]
            }
        );
        let exact = 40.0 + std::f64::consts::PI * 4.0;
        assert!(
            (area(&found[0]) - exact).abs() < 1e-9,
            "{}",
            area(&found[0])
        );
    }

    #[test]
    fn outlines_that_do_not_close_say_where() {
        let mut open = rectangle("a", 0.0, 0.0, 40.0, 20.0);
        open.pop();
        assert_eq!(
            regions(&open, 1e-9),
            Err(ProfileError::Open {
                entity: id("e_a1"),
                at: [0.0, 0.0]
            })
        );
        // A line that sticks out of an outline bounds nothing and is left out.
        let mut stub = rectangle("a", 0.0, 0.0, 40.0, 20.0);
        stub.push(line("e_t1", [0.0, 0.0], [-5.0, 0.0]));
        let found = regions(&stub, 1e-9).expect("the rectangle closes");
        assert_eq!(found.len(), 1);
        assert_eq!(ids(&found[0].outer), ["e_a1", "e_a2", "e_a3", "e_a4"]);
        assert_eq!(
            regions(&[line("e_z1", [1.0, 1.0], [1.0, 1.0])], 1e-9),
            Err(ProfileError::Degenerate { entity: id("e_z1") })
        );
        assert_eq!(regions(&[], 1e-9), Err(ProfileError::Empty));
    }
}
#[cfg(test)]
mod text_tests {
    use super::*;
    use crate::text::TextSpec;

    fn words(string: &str) -> Entity {
        Entity {
            id: EntityId::parse("e_t1").expect("an id"),
            geom: Geom::Text {
                at: [0.0, 0.0],
                spec: TextSpec::new(string, 10.0),
            },
            construction: false,
            reference: None,
            follows: None,
        }
    }

    #[test]
    fn letters_are_areas_with_their_counters_as_holes() {
        let found = regions(&[words("O i")], 1e-6).expect("closed outlines");
        let solid: Vec<&Region> = found.iter().filter(|r| r.depth % 2 == 0).collect();
        // The ring of the O, and the stem and dot of the i.
        assert_eq!(solid.len(), 3);
        assert_eq!(solid[0].holes.len(), 1);
        let mut names: Vec<String> = found
            .iter()
            .flat_map(|r| r.outer.segments.iter().map(|s| s.entity.to_string()))
            .collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all, "every side has its own name");
        assert!(names[0].starts_with("e_t1t0c"), "{names:?}");
    }

    #[test]
    fn a_whole_alphabet_has_outlines_that_do_not_cross() {
        let found = regions(
            &[words(
                "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz\n0123456789 @&%$#?!{}[]()",
            )],
            1e-6,
        );
        assert!(found.is_ok(), "{found:?}");
    }
}
