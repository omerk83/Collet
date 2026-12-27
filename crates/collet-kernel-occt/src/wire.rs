//! Reading what the shim answers: flat arrays of numbers, in the layouts shim.cpp writes.

use collet_kernel_api::{
    CapEnd, Change, Convexity, Curve, Edge, EdgeId, EntityTag, Face, FaceHistory, FaceId, FlatBend,
    FlatBoundary, FlatCurve, FlatEdge, FlatPattern, History, HistoryLevel, LineSource, Mesh,
    Origin, Polyline, ProjectedCurve, Projection, SectionCurve, Surface, Topology, Vertex,
    VertexId,
};

/// A reply that does not have the agreed layout: a bug in the shim or in this file.
#[derive(Debug)]
pub(crate) struct Malformed;

pub(crate) struct Cursor<'a> {
    nums: &'a [f64],
    at: usize,
}

type Read<T> = Result<T, Malformed>;

impl<'a> Cursor<'a> {
    pub fn new(nums: &'a [f64]) -> Self {
        Cursor { nums, at: 0 }
    }

    pub fn num(&mut self) -> Read<f64> {
        let value = self.nums.get(self.at).copied().ok_or(Malformed)?;
        self.at += 1;
        Ok(value)
    }

    /// A count or an index.
    pub fn index(&mut self) -> Read<u32> {
        let value = self.num()?;
        if (0.0..=f64::from(u32::MAX)).contains(&value) && value.fract() == 0.0 {
            Ok(value as u32)
        } else {
            Err(Malformed)
        }
    }

    pub fn id(&mut self) -> Read<u64> {
        let value = self.num()?;
        if (1.0..9.0e15).contains(&value) && value.fract() == 0.0 {
            Ok(value as u64)
        } else {
            Err(Malformed)
        }
    }

    fn p2(&mut self) -> Read<[f64; 2]> {
        Ok([self.num()?, self.num()?])
    }

    fn p3(&mut self) -> Read<[f64; 3]> {
        Ok([self.num()?, self.num()?, self.num()?])
    }

    fn indices(&mut self) -> Read<Vec<u32>> {
        let n = self.index()?;
        (0..n).map(|_| self.index()).collect()
    }

    pub fn done(&self) -> Read<()> {
        if self.at == self.nums.len() {
            Ok(())
        } else {
            Err(Malformed)
        }
    }
}

/// One body of an operation's result: its number in the shim, and per face the origins and
/// the shim's change code (0 kept, 1 modified, 2 generated).
pub(crate) struct RawBody {
    pub id: u64,
    pub faces: Vec<(u32, Vec<Origin>)>,
}

pub(crate) fn bodies(cursor: &mut Cursor<'_>) -> Read<Vec<RawBody>> {
    let count = cursor.index()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let id = cursor.id()?;
        let faces = cursor.index()?;
        let mut list = Vec::new();
        for _ in 0..faces {
            let change = cursor.index()?;
            let origins = cursor.index()?;
            let mut from = Vec::new();
            for _ in 0..origins {
                let (kind, a, b) = (cursor.index()?, cursor.index()?, cursor.index()?);
                from.push(match kind {
                    0 => Origin::InputFace {
                        operand: a,
                        face: FaceId(b),
                    },
                    1 => Origin::ProfileSegment { tag: EntityTag(a) },
                    2 => Origin::Cap {
                        end: if a == 0 { CapEnd::Start } else { CapEnd::End },
                    },
                    3 => Origin::InputEdge {
                        operand: a,
                        edge: EdgeId(b),
                    },
                    4 => Origin::InputVertex {
                        operand: a,
                        vertex: VertexId(b),
                    },
                    5 => Origin::OffsetOf {
                        operand: a,
                        face: FaceId(b),
                    },
                    _ => return Err(Malformed),
                });
            }
            from.sort();
            list.push((change, from));
        }
        out.push(RawBody { id, faces: list });
    }
    Ok(out)
}

/// The histories of the bodies of one result. A face from one input face is `Split` if
/// other faces of the result come from the same one, and a face with several origins is
/// `Merged`. `None` if a face has no origin: the kernel did not say where it came from.
pub(crate) fn histories(bodies: &[RawBody]) -> Option<Vec<History>> {
    let mut uses = std::collections::BTreeMap::new();
    for (_, origins) in bodies.iter().flat_map(|b| &b.faces) {
        for origin in origins {
            *uses.entry(*origin).or_insert(0u32) += 1;
        }
    }
    bodies
        .iter()
        .map(|body| {
            let faces = body
                .faces
                .iter()
                .map(|(code, origins)| {
                    let change = match origins.as_slice() {
                        [] => return None,
                        [one] if matches!(one, Origin::InputFace { .. }) => {
                            if uses.get(one).copied().unwrap_or(0) > 1 {
                                Change::Split
                            } else if *code == 0 {
                                Change::Kept
                            } else {
                                Change::Modified
                            }
                        }
                        [_] => Change::Generated,
                        _ => Change::Merged,
                    };
                    Some(FaceHistory {
                        origins: origins.clone(),
                        change,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(History {
                faces,
                level: HistoryLevel::Exact,
            })
        })
        .collect()
}

pub(crate) fn section(cursor: &mut Cursor<'_>) -> Read<Vec<SectionCurve>> {
    (0..cursor.index()?)
        .map(|_| {
            Ok(match cursor.index()? {
                0 => SectionCurve::Line {
                    from: cursor.p3()?,
                    to: cursor.p3()?,
                },
                1 => SectionCurve::Circle {
                    center: cursor.p3()?,
                    axis: cursor.p3()?,
                    radius: cursor.num()?,
                },
                2 => SectionCurve::Arc {
                    center: cursor.p3()?,
                    axis: cursor.p3()?,
                    from: cursor.p3()?,
                    to: cursor.p3()?,
                },
                3 => SectionCurve::Other,
                _ => return Err(Malformed),
            })
        })
        .collect()
}

pub(crate) fn topology(cursor: &mut Cursor<'_>) -> Read<Topology> {
    let mut topology = Topology::default();
    for _ in 0..cursor.index()? {
        let kind = cursor.index()?;
        let (a, b) = (cursor.p3()?, cursor.p3()?);
        let (c, d) = (cursor.num()?, cursor.num()?);
        let surface = match kind {
            0 => Surface::Plane {
                origin: a,
                normal: b,
            },
            1 => Surface::Cylinder {
                origin: a,
                axis: b,
                radius: c,
            },
            2 => Surface::Cone {
                apex: a,
                axis: b,
                half_angle: c,
            },
            3 => Surface::Sphere {
                center: a,
                radius: c,
            },
            4 => Surface::Torus {
                center: a,
                axis: b,
                major: c,
                minor: d,
            },
            _ => Surface::Other,
        };
        let area = cursor.num()?;
        let point = cursor.p3()?;
        let loops = (0..cursor.index()?)
            .map(|_| Ok(cursor.indices()?.into_iter().map(EdgeId).collect()))
            .collect::<Read<Vec<Vec<EdgeId>>>>()?;
        topology.faces.push(Face {
            surface,
            loops,
            area,
            point,
        });
    }
    for _ in 0..cursor.index()? {
        let kind = cursor.index()?;
        let (a, b) = (cursor.p3()?, cursor.p3()?);
        let radius = cursor.num()?;
        let curve = match kind {
            0 => Curve::Line { dir: a },
            1 => Curve::Circle {
                center: a,
                axis: b,
                radius,
            },
            _ => Curve::Other,
        };
        let length = cursor.num()?;
        let midpoint = cursor.p3()?;
        let convexity = match cursor.index()? {
            1 => Some(Convexity::Convex),
            2 => Some(Convexity::Concave),
            3 => Some(Convexity::Smooth),
            _ => None,
        };
        let faces = cursor.indices()?.into_iter().map(FaceId).collect();
        let vertices = cursor.indices()?.into_iter().map(VertexId).collect();
        topology.edges.push(Edge {
            curve,
            faces,
            vertices,
            length,
            midpoint,
            convexity,
        });
    }
    for _ in 0..cursor.index()? {
        let point = cursor.p3()?;
        let edges = cursor.indices()?.into_iter().map(EdgeId).collect();
        topology.vertices.push(Vertex { point, edges });
    }
    cursor.done()?;
    Ok(topology)
}

pub(crate) fn mesh(cursor: &mut Cursor<'_>) -> Read<Mesh> {
    let mut mesh = Mesh::default();
    for _ in 0..cursor.index()? {
        mesh.positions.push(cursor.p3()?);
    }
    for _ in 0..cursor.index()? {
        mesh.triangles
            .push([cursor.index()?, cursor.index()?, cursor.index()?]);
        mesh.triangle_face.push(FaceId(cursor.index()?));
    }
    for _ in 0..cursor.index()? {
        let edge = EdgeId(cursor.index()?);
        let points = (0..cursor.index()?)
            .map(|_| cursor.p3())
            .collect::<Read<Vec<_>>>()?;
        mesh.edges.push(Polyline { edge, points });
    }
    cursor.done()?;
    Ok(mesh)
}

/// The hidden-line view, as hlr.hpp writes it.
pub(crate) fn projection(cursor: &mut Cursor<'_>) -> Read<Projection> {
    let untraced = cursor.index()? as usize;
    let count = cursor.index()?;
    let mut curves = Vec::new();
    for _ in 0..count {
        let part = cursor.index()? as usize;
        let source = match (cursor.index()?, cursor.index()?) {
            (0, e) => LineSource::Edge(EdgeId(e)),
            (1, f) => LineSource::Outline(FaceId(f)),
            _ => return Err(Malformed),
        };
        let visible = cursor.index()? == 1;
        let middle = cursor.p3()?;
        let curve = flat_curve(cursor)?;
        curves.push(ProjectedCurve {
            part,
            source,
            visible,
            middle,
            curve,
        });
    }
    cursor.done()?;
    Ok(Projection { curves, untraced })
}

fn flat_curve(cursor: &mut Cursor<'_>) -> Read<FlatCurve> {
    Ok(match cursor.index()? {
        0 => FlatCurve::Line {
            from: cursor.p2()?,
            to: cursor.p2()?,
        },
        1 => FlatCurve::Arc {
            center: cursor.p2()?,
            radius: cursor.num()?,
            start: cursor.num()?,
            sweep: cursor.num()?,
        },
        2 => {
            let n = cursor.index()?;
            FlatCurve::Polyline((0..n).map(|_| cursor.p2()).collect::<Read<_>>()?)
        }
        _ => return Err(Malformed),
    })
}

/// A bend as the survey in unfold.hpp answers it, before its flat length is known.
pub(crate) struct SurveyedBend {
    pub face: u32,
    pub radius: f64,
    pub angle: f64,
}

/// The thickness and bends of a sheet.
pub(crate) fn survey(cursor: &mut Cursor<'_>) -> Read<(f64, Vec<SurveyedBend>)> {
    let thickness = cursor.num()?;
    let count = cursor.index()?;
    let bends = (0..count)
        .map(|_| {
            Ok(SurveyedBend {
                face: cursor.index()?,
                radius: cursor.num()?,
                angle: cursor.num()?,
            })
        })
        .collect::<Read<_>>()?;
    cursor.done()?;
    Ok((thickness, bends))
}

/// A flat pattern, as unfold.hpp writes it.
pub(crate) fn flat_pattern(cursor: &mut Cursor<'_>) -> Read<FlatPattern> {
    let thickness = cursor.num()?;
    let count = cursor.index()?;
    let edges = (0..count)
        .map(|_| {
            let source = EdgeId(cursor.index()?);
            let boundary = match cursor.index()? {
                0 => FlatBoundary::Outline,
                1 => FlatBoundary::Hole,
                _ => return Err(Malformed),
            };
            Ok(FlatEdge {
                source,
                boundary,
                curve: flat_curve(cursor)?,
            })
        })
        .collect::<Read<_>>()?;
    let count = cursor.index()?;
    let bends = (0..count)
        .map(|_| {
            Ok(FlatBend {
                face: FaceId(cursor.index()?),
                angle: cursor.num()?,
                radius: cursor.num()?,
                allowance: cursor.num()?,
                line: [cursor.p2()?, cursor.p2()?],
            })
        })
        .collect::<Read<_>>()?;
    cursor.done()?;
    Ok(FlatPattern {
        thickness,
        edges,
        bends,
    })
}
