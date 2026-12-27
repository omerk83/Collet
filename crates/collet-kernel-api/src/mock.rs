//! A tiny kernel for tests: straight prisms and nothing else.
//!
//! It extrudes one polygon of straight segments (convex or not, no holes) and can move, mesh,
//! measure and serialise the result, with exact history. That is enough to test naming,
//! rebuild and the conformance suite itself without a real kernel. It is not a fallback
//! kernel and never ships as one.

use std::collections::BTreeMap;

use crate::adapter::{
    BodyId, KResult, KernelAdapter, KernelError, KernelInfo, MassProps, OpOutput, ResultBody,
    TessTol, Validity,
};
use crate::caps::{Capabilities, HistoryLevel, Op, OpSupport, ProfileSupport, Threading};
use crate::geom::{P2, P3, Plane, Transform, cross, dot, norm, scale, sub, unit};
use crate::history::{CapEnd, Change, FaceHistory, History, Origin};
use crate::mesh::{Mesh, Polyline};
use crate::profile::{Curve2, EntityTag, Extent, Profile, is_simple, signed_area, turn};
use crate::topology::{
    Convexity, Curve, Edge, EdgeId, Face, FaceId, Surface, Topology, Vertex, VertexId,
};

const TOLERANCE: f64 = 1e-7;
const MAGIC: &str = "collet-mock-prism 1";

/// A mock prism deeper than this (millimetres) fails `check`.
const MOCK_INVALID_DEPTH: f64 = 100_000.0;

/// A straight prism: a counter-clockwise polygon in a plane, swept along the normal.
#[derive(Debug, Clone, PartialEq)]
struct Prism {
    plane: Plane,
    /// Counter-clockwise seen against the normal.
    points: Vec<P2>,
    /// `tags[i]` belongs to the segment from `points[i]` to `points[i + 1]`.
    tags: Vec<EntityTag>,
    from: f64,
    to: f64,
}

/// Triangles of a simple counter-clockwise polygon, as index triples, by ear clipping.
fn triangulate(points: &[P2]) -> Option<Vec<[usize; 3]>> {
    let mut ring: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::with_capacity(points.len().saturating_sub(2));
    while ring.len() > 3 {
        let n = ring.len();
        let ear = (0..n).find(|&k| {
            let (a, b, c) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
            let (pa, pb, pc) = (points[a], points[b], points[c]);
            turn(pa, pb, pc) > 1e-12
                && ring.iter().all(|&other| {
                    other == a
                        || other == b
                        || other == c
                        || !(turn(pa, pb, points[other]) >= 0.0
                            && turn(pb, pc, points[other]) >= 0.0
                            && turn(pc, pa, points[other]) >= 0.0)
                })
        })?;
        triangles.push([ring[(ear + n - 1) % n], ring[ear], ring[(ear + 1) % n]]);
        ring.remove(ear);
    }
    triangles.push([ring[0], ring[1], ring[2]]);
    Some(triangles)
}

impl Prism {
    fn n(&self) -> usize {
        self.points.len()
    }

    fn height(&self) -> f64 {
        self.to - self.from
    }

    fn bottom(&self, i: usize) -> P3 {
        self.plane.point(self.points[i % self.n()], self.from)
    }

    fn top(&self, i: usize) -> P3 {
        self.plane.point(self.points[i % self.n()], self.to)
    }

    fn side_length(&self, i: usize) -> f64 {
        norm(sub(self.bottom(i + 1), self.bottom(i)))
    }

    /// A point strictly inside the polygon: the centre of its first ear.
    fn inner_point(&self) -> P2 {
        match triangulate(&self.points).as_deref() {
            Some([[a, b, c], ..]) => {
                let (a, b, c) = (self.points[*a], self.points[*b], self.points[*c]);
                [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
            }
            _ => self.points[0],
        }
    }

    fn topology(&self) -> Topology {
        let n = self.n();
        let id = |i: usize| (i % n) as u32;
        let (bottom_edge, top_edge, vertical) = (
            |i: usize| EdgeId(id(i)),
            |i: usize| EdgeId(n as u32 + id(i)),
            |i: usize| EdgeId(2 * n as u32 + id(i)),
        );
        let (cap_start, cap_end) = (FaceId(n as u32), FaceId(n as u32 + 1));
        let normal = self.plane.normal;
        let mid = (self.from + self.to) / 2.0;
        let lerp = |a: P3, b: P3| scale([a[0] + b[0], a[1] + b[1], a[2] + b[2]], 0.5);
        let direction =
            |i: usize| unit(sub(self.bottom(i + 1), self.bottom(i))).unwrap_or([1.0, 0.0, 0.0]);

        let mut faces = Vec::with_capacity(n + 2);
        let mut edges = Vec::with_capacity(3 * n);
        let mut vertices = Vec::with_capacity(2 * n);
        for i in 0..n {
            faces.push(Face {
                surface: Surface::Plane {
                    origin: self.bottom(i),
                    normal: cross(direction(i), normal),
                },
                loops: vec![vec![
                    bottom_edge(i),
                    vertical(i + 1),
                    top_edge(i),
                    vertical(i),
                ]],
                area: self.side_length(i) * self.height(),
                point: lerp(self.bottom(i), self.top(i + 1)),
            });
        }
        let inner = self.inner_point();
        let area = signed_area(&self.points);
        faces.push(Face {
            surface: Surface::Plane {
                origin: self.bottom(0),
                normal: scale(normal, -1.0),
            },
            loops: vec![(0..n).map(bottom_edge).collect()],
            area,
            point: self.plane.point(inner, self.from),
        });
        faces.push(Face {
            surface: Surface::Plane {
                origin: self.top(0),
                normal,
            },
            loops: vec![(0..n).map(top_edge).collect()],
            area,
            point: self.plane.point(inner, self.to),
        });

        for (ring, cap, offset) in [(0, cap_start, 0), (1, cap_end, n)] {
            for i in 0..n {
                let (a, b) = if ring == 0 {
                    (self.bottom(i), self.bottom(i + 1))
                } else {
                    (self.top(i), self.top(i + 1))
                };
                edges.push(Edge {
                    curve: Curve::Line { dir: direction(i) },
                    faces: vec![FaceId(id(i)), cap],
                    vertices: vec![
                        VertexId((offset + i) as u32),
                        VertexId(offset as u32 + id(i + 1)),
                    ],
                    length: self.side_length(i),
                    midpoint: lerp(a, b),
                    convexity: Some(Convexity::Convex),
                });
            }
        }
        for i in 0..n {
            let (before, here, after) = (
                self.points[(i + n - 1) % n],
                self.points[i],
                self.points[(i + 1) % n],
            );
            let bend = turn(before, here, after);
            let convexity = if bend > 1e-12 {
                Convexity::Convex
            } else if bend < -1e-12 {
                Convexity::Concave
            } else {
                Convexity::Smooth
            };
            edges.push(Edge {
                curve: Curve::Line { dir: normal },
                faces: vec![FaceId(id(i + n - 1)), FaceId(id(i))],
                vertices: vec![VertexId(i as u32), VertexId((n + i) as u32)],
                length: self.height(),
                midpoint: self.plane.point(self.points[i], mid),
                convexity: Some(convexity),
            });
        }
        for (ring, offset) in [(0, 0), (1, n)] {
            for i in 0..n {
                let ring_edge = |k: usize| {
                    if ring == 0 {
                        bottom_edge(k)
                    } else {
                        top_edge(k)
                    }
                };
                vertices.push(Vertex {
                    point: if ring == 0 {
                        self.bottom(i)
                    } else {
                        self.top(i)
                    },
                    edges: vec![ring_edge(i), ring_edge(i + n - 1), vertical(i)],
                });
                debug_assert_eq!(vertices.len() - 1, offset + i);
            }
        }
        Topology {
            faces,
            edges,
            vertices,
        }
    }

    fn mesh(&self) -> KResult<Mesh> {
        let n = self.n();
        let triangulation = triangulate(&self.points).ok_or(KernelError::Failed {
            op: Op::Tessellate,
            message: "the cap polygon could not be triangulated".to_owned(),
        })?;
        let mut mesh = Mesh::default();
        mesh.positions.extend((0..n).map(|i| self.bottom(i)));
        mesh.positions.extend((0..n).map(|i| self.top(i)));
        let (b, t) = (|i: usize| (i % n) as u32, |i: usize| (n + i % n) as u32);
        for i in 0..n {
            mesh.triangles.push([b(i), b(i + 1), t(i + 1)]);
            mesh.triangles.push([b(i), t(i + 1), t(i)]);
            mesh.triangle_face.extend([FaceId(i as u32); 2]);
        }
        for [a, c, d] in &triangulation {
            mesh.triangles.push([b(*d), b(*c), b(*a)]);
            mesh.triangle_face.push(FaceId(n as u32));
        }
        for [a, c, d] in &triangulation {
            mesh.triangles.push([t(*a), t(*c), t(*d)]);
            mesh.triangle_face.push(FaceId(n as u32 + 1));
        }
        for i in 0..n {
            let line = |edge: usize, from: P3, to: P3| Polyline {
                edge: EdgeId(edge as u32),
                points: vec![from, to],
            };
            mesh.edges.push(line(i, self.bottom(i), self.bottom(i + 1)));
            mesh.edges.push(line(n + i, self.top(i), self.top(i + 1)));
            mesh.edges
                .push(line(2 * n + i, self.bottom(i), self.top(i)));
        }
        mesh.edges.sort_by_key(|p| p.edge);
        Ok(mesh)
    }

    fn mass(&self) -> MassProps {
        let n = self.n();
        let area = signed_area(&self.points);
        let (mut cx, mut cy) = (0.0, 0.0);
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let w = a[0] * b[1] - b[0] * a[1];
            cx += (a[0] + b[0]) * w;
            cy += (a[1] + b[1]) * w;
        }
        let centre = [cx / (6.0 * area), cy / (6.0 * area)];
        let perimeter: f64 = (0..n).map(|i| self.side_length(i)).sum();
        MassProps {
            volume: area * self.height(),
            area: 2.0 * area + perimeter * self.height(),
            centroid: self.plane.point(centre, (self.from + self.to) / 2.0),
        }
    }

    fn to_text(&self) -> String {
        let mut numbers: Vec<f64> = Vec::new();
        numbers.extend(self.plane.origin);
        numbers.extend(self.plane.x);
        numbers.extend(self.plane.normal);
        numbers.extend([self.from, self.to]);
        let points: Vec<String> = self
            .points
            .iter()
            .zip(&self.tags)
            .map(|(p, tag)| format!("{:?} {:?} {}", p[0], p[1], tag.0))
            .collect();
        // `{:?}` prints the shortest text that reads back to the same f64.
        let head: Vec<String> = numbers.iter().map(|x| format!("{x:?}")).collect();
        format!("{MAGIC}\n{}\n{}\n", head.join(" "), points.join("\n"))
    }

    fn from_text(text: &str) -> Option<Prism> {
        let mut lines = text.lines();
        if lines.next()? != MAGIC {
            return None;
        }
        let head: Vec<f64> = lines
            .next()?
            .split(' ')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [ox, oy, oz, xx, xy, xz, nx, ny, nz, from, to] = head.as_slice() else {
            return None;
        };
        let mut points = Vec::new();
        let mut tags = Vec::new();
        for line in lines {
            let mut parts = line.split(' ');
            points.push([parts.next()?.parse().ok()?, parts.next()?.parse().ok()?]);
            tags.push(EntityTag(parts.next()?.parse().ok()?));
        }
        let plane = Plane {
            origin: [*ox, *oy, *oz],
            x: [*xx, *xy, *xz],
            normal: [*nx, *ny, *nz],
        };
        let sane = points.len() >= 3
            && (norm(plane.x) - 1.0).abs() < 1e-9
            && (norm(plane.normal) - 1.0).abs() < 1e-9
            && dot(plane.x, plane.normal).abs() < 1e-9
            && to > from
            && signed_area(&points) > 0.0
            && is_simple(&points);
        sane.then_some(Prism {
            plane,
            points,
            tags,
            from: *from,
            to: *to,
        })
    }
}

/// The mock kernel.
#[derive(Debug, Clone)]
pub struct MockKernel {
    bodies: BTreeMap<u64, Prism>,
    next: u64,
    capabilities: Capabilities,
}

impl Default for MockKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl MockKernel {
    /// An empty mock kernel.
    pub fn new() -> Self {
        let exact = OpSupport::exact;
        let mut ops = BTreeMap::new();
        ops.insert(
            Op::Extrude,
            OpSupport {
                history: HistoryLevel::Exact,
                limits: "one polygon of straight segments per area, no holes".to_owned(),
            },
        );
        for op in [
            Op::Transform,
            Op::Tessellate,
            Op::MassProperties,
            Op::Check,
            Op::NativeSerialization,
        ] {
            ops.insert(op, exact());
        }
        Self {
            bodies: BTreeMap::new(),
            next: 1,
            capabilities: Capabilities {
                ops,
                profiles: ProfileSupport {
                    arcs: false,
                    curves: false,
                    holes: false,
                },
                import: Vec::new(),
                export: Vec::new(),
                analytic_surfaces: true,
                exact_mass_properties: true,
                mirror: false,
                threading: Threading::PerBody,
            },
        }
    }

    /// How many bodies are held; lets tests check that nothing leaks.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    fn get(&self, body: BodyId) -> KResult<&Prism> {
        self.bodies.get(&body.0).ok_or(KernelError::StaleHandle)
    }

    fn put(&mut self, prism: Prism) -> BodyId {
        let id = self.next;
        self.next += 1;
        self.bodies.insert(id, prism);
        BodyId(id)
    }
}

fn invalid<T>(message: &str) -> KResult<T> {
    Err(KernelError::InvalidInput(message.to_owned()))
}

impl KernelAdapter for MockKernel {
    fn info(&self) -> KernelInfo {
        KernelInfo {
            id: "mock".to_owned(),
            version: "1".to_owned(),
            tolerance: TOLERANCE,
        }
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput> {
        let finite = |x: f64| x.is_finite();
        if !(finite(extent.from) && finite(extent.to)) || extent.to - extent.from <= TOLERANCE {
            return invalid("the extent must have a positive height");
        }
        let plane = Plane::new(plane.origin, plane.x, plane.normal)
            .filter(|_| plane.origin.iter().all(|c| c.is_finite()))
            .ok_or_else(|| KernelError::InvalidInput("the plane is degenerate".to_owned()))?;
        if profile.regions.is_empty() {
            return invalid("the profile is empty");
        }
        // Check everything before creating anything, so a failure leaves no bodies behind.
        let mut prisms = Vec::with_capacity(profile.regions.len());
        for region in &profile.regions {
            if !region.holes.is_empty() {
                return Err(KernelError::Unsupported {
                    op: Op::Extrude,
                    reason: "profiles with holes".to_owned(),
                });
            }
            let mut points = Vec::with_capacity(region.outer.segments.len());
            let mut tags = Vec::with_capacity(region.outer.segments.len());
            for segment in &region.outer.segments {
                let Curve2::Line { from, .. } = segment.curve else {
                    return Err(KernelError::Unsupported {
                        op: Op::Extrude,
                        reason: "arcs and circles".to_owned(),
                    });
                };
                points.push(from);
                tags.push(segment.tag);
            }
            if points.len() < 3 || points.iter().flatten().any(|c| !c.is_finite()) {
                return invalid("a loop needs at least three finite points");
            }
            if !region.outer.is_closed(TOLERANCE) {
                return invalid("the loop is not closed");
            }
            let n = points.len();
            if (0..n).any(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                (a[0] - b[0]).hypot(a[1] - b[1]) <= TOLERANCE
            }) {
                return invalid("the loop has a segment of zero length");
            }
            if !is_simple(&points) {
                return invalid("the loop crosses itself");
            }
            let area = signed_area(&points);
            if area.abs() <= TOLERANCE * TOLERANCE {
                return invalid("the loop encloses no area");
            }
            if area < 0.0 {
                // Turn it counter-clockwise; segment j then is old segment n - 2 - j.
                points.reverse();
                tags = (0..n).map(|j| tags[(2 * n - 2 - j) % n]).collect();
            }
            prisms.push(Prism {
                plane,
                points,
                tags,
                from: extent.from,
                to: extent.to,
            });
        }
        let bodies = prisms
            .into_iter()
            .map(|prism| {
                let mut faces: Vec<FaceHistory> = prism
                    .tags
                    .iter()
                    .map(|tag| FaceHistory {
                        origins: vec![Origin::ProfileSegment { tag: *tag }],
                        change: Change::Generated,
                    })
                    .collect();
                for end in [CapEnd::Start, CapEnd::End] {
                    faces.push(FaceHistory {
                        origins: vec![Origin::Cap { end }],
                        change: Change::Generated,
                    });
                }
                ResultBody {
                    id: self.put(prism),
                    history: History {
                        faces,
                        level: HistoryLevel::Exact,
                    },
                }
            })
            .collect();
        Ok(OpOutput {
            bodies,
            warnings: Vec::new(),
        })
    }

    fn transform(&mut self, body: BodyId, motion: &Transform) -> KResult<OpOutput> {
        let mut prism = self.get(body)?.clone();
        if !motion.is_rigid() || motion.translation.iter().any(|c| !c.is_finite()) {
            return invalid("the motion is not rigid");
        }
        prism.plane = Plane {
            origin: motion.point(prism.plane.origin),
            x: motion.direction(prism.plane.x),
            normal: motion.direction(prism.plane.normal),
        };
        let faces = (0..prism.n() + 2)
            .map(|i| FaceHistory {
                origins: vec![Origin::InputFace {
                    operand: 0,
                    face: FaceId(i as u32),
                }],
                change: Change::Kept,
            })
            .collect();
        let id = self.put(prism);
        Ok(OpOutput {
            bodies: vec![ResultBody {
                id,
                history: History {
                    faces,
                    level: HistoryLevel::Exact,
                },
            }],
            warnings: Vec::new(),
        })
    }

    fn topology(&self, body: BodyId) -> KResult<Topology> {
        self.get(body).map(Prism::topology)
    }

    fn tessellate(&self, body: BodyId, tolerance: &TessTol) -> KResult<Mesh> {
        if tolerance.linear.is_nan() || tolerance.linear <= 0.0 {
            return invalid("the tolerance must be positive");
        }
        self.get(body)?.mesh()
    }

    fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
        self.get(body).map(Prism::mass)
    }

    fn check(&self, body: BodyId) -> KResult<Validity> {
        // A prism that exists passed every check when it was made, except that a prism more
        // than 100 m deep is called invalid, so that tests can reach what follows from an
        // invalid body (a real kernel gets there through a bad blend).
        self.get(body).map(|prism| {
            let deep = (prism.to - prism.from).abs() > MOCK_INVALID_DEPTH;
            Validity {
                valid: !deep,
                closed: true,
                issues: if deep {
                    vec!["the mock kernel's checker rejects a prism deeper than 100 m".to_owned()]
                } else {
                    Vec::new()
                },
            }
        })
    }

    fn save_native(&self, body: BodyId) -> KResult<Vec<u8>> {
        self.get(body).map(|prism| prism.to_text().into_bytes())
    }

    fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId> {
        let prism = std::str::from_utf8(bytes)
            .ok()
            .and_then(Prism::from_text)
            .ok_or_else(|| KernelError::InvalidInput("not a mock body".to_owned()))?;
        Ok(self.put(prism))
    }

    fn release(&mut self, body: BodyId) {
        self.bodies.remove(&body.0);
    }
}
