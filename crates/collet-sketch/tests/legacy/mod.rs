//! The first version of `regions` (curves joined end to end only, no crossings), kept
//! verbatim apart from its error type, to check that the arrangement gives existing sketches
//! the same regions.
#![allow(dead_code, clippy::all)]

use std::f64::consts::TAU;

use collet_sketch::{Entity, Geom, Loop, P2, Path, Region, Segment};

/// The legacy function failed (open, branching, degenerate or empty).
#[derive(Debug)]
pub struct Branch(pub P2);

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

trait Legacy {
    fn reversed(self) -> Path;
    fn sample(self, per_turn: usize, out: &mut Vec<P2>);
}

impl Legacy for Path {
    /// The same path run the other way.
    fn reversed(self) -> Path {
        match self {
            Path::Line { from, to } => Path::Line { from: to, to: from },
            Path::Arc {
                center,
                from,
                to,
                ccw,
            } => Path::Arc {
                center,
                from: to,
                to: from,
                ccw: !ccw,
            },
            circle @ Path::Circle { .. } => circle,
            Path::Ellipse { .. } | Path::Spline { .. } => unreachable!("not in the old code"),
        }
    }

    /// Points along the path, without its end point. Arcs become chords.
    fn sample(self, per_turn: usize, out: &mut Vec<P2>) {
        match self {
            Path::Line { from, .. } => out.push(from),
            Path::Arc {
                center,
                from,
                to,
                ccw,
            } => {
                let radius = dist(from, center);
                let start = (from[1] - center[1]).atan2(from[0] - center[0]);
                let end = (to[1] - center[1]).atan2(to[0] - center[0]);
                let sweep = if ccw {
                    (end - start).rem_euclid(TAU)
                } else {
                    -(start - end).rem_euclid(TAU)
                };
                let steps = ((sweep.abs() / TAU * per_turn as f64).ceil() as usize).max(1);
                for i in 0..steps {
                    let a = start + sweep * i as f64 / steps as f64;
                    out.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
                }
            }
            Path::Circle { center, radius } => {
                for i in 0..per_turn {
                    let a = TAU * i as f64 / per_turn as f64;
                    out.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
                }
            }
            Path::Ellipse { .. } | Path::Spline { .. } => unreachable!("not in the old code"),
        }
    }
}

trait LegacyLoop {
    fn polygon(&self) -> Vec<P2>;
    fn reverse(&mut self);
}

impl LegacyLoop for Loop {
    fn polygon(&self) -> Vec<P2> {
        let mut out = Vec::new();
        for segment in &self.segments {
            segment.path.clone().sample(64, &mut out);
        }
        out
    }

    fn reverse(&mut self) {
        self.segments.reverse();
        for segment in &mut self.segments {
            segment.path = segment.path.clone().reversed();
        }
    }
}

/// Twice the signed area of a polygon; positive when it runs counter-clockwise.
fn area2(polygon: &[P2]) -> f64 {
    (0..polygon.len())
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

fn contains(polygon: &[P2], p: P2) -> bool {
    let mut inside = false;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

pub fn regions(entities: &[Entity], tolerance: f64) -> Result<Vec<Region>, Branch> {
    // Curves with two ends, and the points where they end.
    struct Curve<'a> {
        entity: &'a Entity,
        path: Path,
        nodes: [usize; 2],
    }
    let mut nodes: Vec<P2> = Vec::new();
    let mut node = |p: P2| match nodes.iter().position(|n| dist(*n, p) <= tolerance) {
        Some(i) => i,
        None => {
            nodes.push(p);
            nodes.len() - 1
        }
    };
    let mut curves: Vec<Curve<'_>> = Vec::new();
    let mut loops: Vec<Loop> = Vec::new();
    for entity in entities.iter().filter(|e| !e.construction) {
        let path = match entity.geom {
            Geom::Point { .. } | Geom::Ellipse { .. } | Geom::Spline { .. } | Geom::Text { .. } => {
                continue;
            }
            Geom::Circle { center, radius } => {
                loops.push(Loop {
                    segments: vec![Segment {
                        entity: entity.id.clone(),
                        path: Path::Circle { center, radius },
                    }],
                });
                continue;
            }
            Geom::Line { from, to } => Path::Line { from, to },
            Geom::Arc { center, from, to } => Path::Arc {
                center,
                from,
                to,
                ccw: true,
            },
        };
        let (Path::Line { from, to } | Path::Arc { from, to, .. }) = path else {
            continue;
        };
        if dist(from, to) <= tolerance {
            return Err(Branch(from));
        }
        curves.push(Curve {
            entity,
            path,
            nodes: [node(from), node(to)],
        });
    }

    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (i, curve) in curves.iter().enumerate() {
        for n in curve.nodes {
            at_node[n].push(i);
        }
    }
    for (n, meeting) in at_node.iter().enumerate() {
        match meeting[..] {
            [one] => {
                let _ = one;
                return Err(Branch(nodes[n]));
            }
            [_, _] => {}
            _ => return Err(Branch(nodes[n])),
        }
    }

    // Walk each chain from its first curve, in the direction that curve was drawn.
    let mut used = vec![false; curves.len()];
    for first in 0..curves.len() {
        if used[first] {
            continue;
        }
        let mut segments = Vec::new();
        let (mut current, mut forward) = (first, true);
        loop {
            used[current] = true;
            let curve = &curves[current];
            segments.push(Segment {
                entity: curve.entity.id.clone(),
                path: if forward {
                    curve.path.clone()
                } else {
                    curve.path.clone().reversed()
                },
            });
            let end = curve.nodes[usize::from(forward)];
            let Some(next) = at_node[end].iter().copied().find(|c| *c != current) else {
                break;
            };
            if next == first {
                break;
            }
            forward = curves[next].nodes[0] == end;
            current = next;
        }
        loops.push(Loop { segments });
    }
    if loops.is_empty() {
        return Err(Branch([0.0, 0.0]));
    }
    // Circles were collected before the chains; restore the order of `entities`.
    let order = |lp: &Loop| {
        entities
            .iter()
            .position(|e| e.id == lp.segments[0].entity)
            .unwrap_or(usize::MAX)
    };
    loops.sort_by_key(order);

    // Which loop lies inside which.
    let polygons: Vec<Vec<P2>> = loops.iter().map(Loop::polygon).collect();
    let inside: Vec<Vec<usize>> = (0..loops.len())
        .map(|i| {
            // A point of loop i that is not a corner of it.
            let probe = [
                (polygons[i][0][0] + polygons[i][1][0]) / 2.0,
                (polygons[i][0][1] + polygons[i][1][1]) / 2.0,
            ];
            (0..loops.len())
                .filter(|j| *j != i && contains(&polygons[*j], probe))
                .collect()
        })
        .collect();

    let mut regions: Vec<(usize, Region)> = Vec::new();
    for (i, lp) in loops.iter().enumerate() {
        if inside[i].len().is_multiple_of(2) {
            let mut outer = lp.clone();
            if area2(&polygons[i]) < 0.0 {
                outer.reverse();
            }
            regions.push((
                i,
                Region {
                    outer,
                    holes: Vec::new(),
                    depth: 0,
                },
            ));
        }
    }
    for (i, lp) in loops.iter().enumerate() {
        if inside[i].len() % 2 == 1 {
            // Its parent is the innermost loop around it.
            let parent = inside[i].iter().copied().max_by_key(|j| inside[*j].len());
            let mut hole = lp.clone();
            if area2(&polygons[i]) > 0.0 {
                hole.reverse();
            }
            if let Some((_, region)) = regions.iter_mut().find(|(j, _)| Some(*j) == parent) {
                region.holes.push(hole);
            }
        }
    }
    Ok(regions.into_iter().map(|(_, region)| region).collect())
}
