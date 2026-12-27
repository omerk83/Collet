//! Evaluating a selection against one body state.
//!
//! A [`Selection`] is a reference to one named entity or a query (a rule that yields a set).
//! Both are evaluated against the name table and the exact topology of the body just before
//! the feature that uses them. Geometric filters read the kernel's exact surfaces and curves,
//! never a mesh.

use std::collections::BTreeSet;

use collet_core::FeatureId;
use collet_doc::{
    AnyName, BodyPick, Direction, EntityKind, GeomFilter, Query, Selection, SurfaceKind,
};
use collet_kernel_api::geom::{cross, dot, sub, unit};
use collet_kernel_api::{Convexity, Curve, EdgeId, FaceId, Surface, Topology, V3, VertexId};

use crate::resolve::{Outcome, Presence, resolve_edge, resolve_face, resolve_vertex};
use crate::table::NameTable;

/// Directions closer than this (as the sine of the angle between them) count as parallel.
const ANGLE_TOLERANCE: f64 = 1e-9;

/// One face, edge or vertex of the body the selection was evaluated against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Entity {
    /// A face.
    Face(FaceId),
    /// An edge.
    Edge(EdgeId),
    /// A vertex.
    Vertex(VertexId),
}

/// What became of one reference inside a selection.
#[derive(Debug, Clone, PartialEq)]
pub struct RefReport {
    /// The stored name.
    pub name: AnyName,
    /// The point stored with it, for showing where a lost reference used to be.
    pub hint: Option<[f64; 3]>,
    /// The outcome.
    pub outcome: Outcome<Entity>,
}

/// The result of evaluating a selection.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Evaluation {
    /// The entities selected, sorted, each once.
    pub entities: Vec<Entity>,
    /// One report per reference in the selection, in the order they appear.
    pub refs: Vec<RefReport>,
    /// Features a `created_by` query names that are suppressed or after the rollback bar.
    pub waiting_for: Vec<FeatureId>,
}

impl Evaluation {
    /// True if a reference or a queried feature is suspended: the consumer should wait
    /// rather than report an error.
    pub fn is_suspended(&self) -> bool {
        !self.waiting_for.is_empty() || self.refs.iter().any(|r| r.outcome == Outcome::Suspended)
    }

    /// The references that were lost.
    pub fn lost(&self) -> impl Iterator<Item = &RefReport> {
        self.refs.iter().filter(|r| r.outcome == Outcome::Lost)
    }

    /// The selected faces.
    pub fn faces(&self) -> Vec<FaceId> {
        self.entities
            .iter()
            .filter_map(|e| match e {
                Entity::Face(id) => Some(*id),
                _ => None,
            })
            .collect()
    }

    /// The selected edges.
    pub fn edges(&self) -> Vec<EdgeId> {
        self.entities
            .iter()
            .filter_map(|e| match e {
                Entity::Edge(id) => Some(*id),
                _ => None,
            })
            .collect()
    }
}

/// Why a selection cannot be evaluated at all. Unlike a lost reference this is a mistake in
/// the selection itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    /// A rule was given the wrong kind of entity.
    #[error("`{rule}` needs {needs}")]
    Kind {
        /// The rule's name in the JSON form.
        rule: &'static str,
        /// What it accepts.
        needs: &'static str,
    },
    /// The radius expression of a filter could not be evaluated.
    #[error("radius `{expr}`: {message}")]
    Radius {
        /// The expression.
        expr: String,
        /// What went wrong.
        message: String,
    },
    /// A direction of length zero.
    #[error("a direction needs a length")]
    Direction,
}

/// What evaluation needs from outside the body.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    /// The state of a feature at the point the selection is evaluated.
    pub presence: &'a dyn Fn(&FeatureId) -> Presence,
    /// Evaluates a length expression to millimetres (for `radius` filters).
    pub length: &'a dyn Fn(&str) -> Result<f64, String>,
    /// Which body the table belongs to, when the part has bodies to tell apart. A reference
    /// that names another body does not resolve here (ADR-0022); one that names none does.
    pub body: Option<&'a BodyPick>,
}

/// Evaluates `selection` against a body's name table and topology.
pub fn evaluate(
    selection: &Selection,
    table: &NameTable,
    topology: &Topology,
    env: &Env<'_>,
) -> Result<Evaluation, QueryError> {
    let mut run = Run {
        table,
        topology,
        env,
        refs: Vec::new(),
        waiting_for: BTreeSet::new(),
    };
    let entities = run.selection(selection)?;
    Ok(Evaluation {
        entities: entities.into_iter().collect(),
        refs: run.refs,
        waiting_for: run.waiting_for.into_iter().collect(),
    })
}

type Set = BTreeSet<Entity>;

/// A geometric test on one entity.
type Test = Box<dyn Fn(&Topology, &Entity) -> bool>;

struct Run<'a> {
    table: &'a NameTable,
    topology: &'a Topology,
    env: &'a Env<'a>,
    refs: Vec<RefReport>,
    waiting_for: BTreeSet<FeatureId>,
}

impl Run<'_> {
    fn selection(&mut self, selection: &Selection) -> Result<Set, QueryError> {
        match selection {
            Selection::Query(query) => self.query(query),
            Selection::Ref { name, hint, body } => {
                let presence = self.env.presence;
                let elsewhere =
                    matches!((body, self.env.body), (Some(want), Some(here)) if want != here);
                let outcome = match name {
                    _ if elsewhere => Outcome::Lost,
                    AnyName::Face(n) => resolve_face(self.table, n, presence).map(Entity::Face),
                    AnyName::Edge(n) => resolve_edge(self.table, n, presence).map(Entity::Edge),
                    AnyName::Vertex(n) => {
                        resolve_vertex(self.table, n, presence).map(Entity::Vertex)
                    }
                };
                let entities = outcome.entities().into_iter().collect();
                self.refs.push(RefReport {
                    name: name.clone(),
                    hint: *hint,
                    outcome,
                });
                Ok(entities)
            }
        }
    }

    fn query(&mut self, query: &Query) -> Result<Set, QueryError> {
        Ok(match query {
            Query::CreatedBy {
                feature,
                kind,
                role,
            } => {
                if (self.env.presence)(feature) == Presence::Suspended {
                    self.waiting_for.insert(feature.clone());
                }
                let made = |face: &FaceId| {
                    self.table.face_name(*face).is_some_and(|name| {
                        &name.feature == feature && role.as_ref().is_none_or(|r| r == &name.role)
                    })
                };
                match kind {
                    EntityKind::Face => self
                        .table
                        .face_ids()
                        .filter(|id| made(id))
                        .map(Entity::Face)
                        .collect(),
                    EntityKind::Edge => self
                        .table
                        .edge_ids()
                        .filter(|id| self.table.edge_faces(*id).iter().any(made))
                        .map(Entity::Edge)
                        .collect(),
                    EntityKind::Vertex => self
                        .table
                        .vertex_ids()
                        .filter(|id| self.table.vertex_faces(*id).iter().any(made))
                        .map(Entity::Vertex)
                        .collect(),
                }
            }
            Query::EdgesOf(of) => {
                let of = self.selection(of)?;
                let mut out = Set::new();
                for entity in of {
                    match entity {
                        Entity::Face(face) => {
                            out.extend(self.topology.edges_of(face).into_iter().map(Entity::Edge));
                        }
                        Entity::Edge(edge) => {
                            out.insert(Entity::Edge(edge));
                        }
                        Entity::Vertex(vertex) => {
                            out.extend(self.edges_at(vertex).into_iter().map(Entity::Edge));
                        }
                    }
                }
                out
            }
            Query::FacesAdjacentTo(to) => {
                let to = self.selection(to)?;
                let mut out = Set::new();
                for entity in &to {
                    let faces: Vec<FaceId> = match entity {
                        Entity::Face(face) => self
                            .topology
                            .edges_of(*face)
                            .into_iter()
                            .flat_map(|e| self.table.edge_faces(e).to_vec())
                            .collect(),
                        Entity::Edge(edge) => self.table.edge_faces(*edge).to_vec(),
                        Entity::Vertex(vertex) => self.table.vertex_faces(*vertex).to_vec(),
                    };
                    out.extend(faces.into_iter().map(Entity::Face));
                }
                out.retain(|e| !to.contains(e));
                out
            }
            Query::EdgesBetween(a, b) => {
                let a = faces_only(self.selection(a)?, "edges_between")?;
                let b = faces_only(self.selection(b)?, "edges_between")?;
                self.table
                    .edge_ids()
                    .filter(|id| {
                        let on = self.table.edge_faces(*id);
                        on.iter().any(|fa| {
                            a.contains(fa) && on.iter().any(|fb| fb != fa && b.contains(fb))
                        })
                    })
                    .map(Entity::Edge)
                    .collect()
            }
            Query::TangentChain(seed) => {
                let mut chain = edges_only(self.selection(seed)?, "tangent_chain")?;
                let mut todo: Vec<EdgeId> = chain.iter().copied().collect();
                while let Some(edge) = todo.pop() {
                    for next in self.tangent_continuations(edge) {
                        if chain.insert(next) {
                            todo.push(next);
                        }
                    }
                }
                chain.into_iter().map(Entity::Edge).collect()
            }
            Query::LoopOf(of) => {
                let of = edges_only(self.selection(of)?, "loop_of")?;
                self.topology
                    .faces
                    .iter()
                    .flat_map(|face| &face.loops)
                    .filter(|lp| lp.iter().any(|e| of.contains(e)))
                    .flatten()
                    .map(|e| Entity::Edge(*e))
                    .collect()
            }
            Query::Filter { input, filter } => {
                let input = self.query(input)?;
                let test = self.filter(filter)?;
                input
                    .into_iter()
                    .filter(|e| test(self.topology, e))
                    .collect()
            }
            Query::Union(queries) => {
                let mut out = Set::new();
                for q in queries {
                    out.extend(self.query(q)?);
                }
                out
            }
            Query::Intersect(queries) => {
                let mut sets = Vec::with_capacity(queries.len());
                for q in queries {
                    sets.push(self.query(q)?);
                }
                let mut sets = sets.into_iter();
                let first = sets.next().unwrap_or_default();
                sets.fold(first, |acc, set| acc.intersection(&set).copied().collect())
            }
            Query::Subtract(from, what) => {
                let from = self.query(from)?;
                let what = self.query(what)?;
                from.difference(&what).copied().collect()
            }
        })
    }

    fn edges_at(&self, vertex: VertexId) -> Vec<EdgeId> {
        self.topology
            .vertices
            .get(vertex.0 as usize)
            .map(|v| v.edges.clone())
            .unwrap_or_default()
    }

    /// The direction of `edge` at `vertex`, if its curve tells.
    fn tangent_at(&self, edge: EdgeId, vertex: VertexId) -> Option<V3> {
        let point = self.topology.vertices.get(vertex.0 as usize)?.point;
        match self.topology.edge(edge)?.curve {
            Curve::Line { dir } => unit(dir),
            Curve::Circle { center, axis, .. } => unit(cross(axis, sub(point, center))),
            Curve::Other => None,
        }
    }

    /// The edges that carry on from an end of `edge` without a corner.
    fn tangent_continuations(&self, edge: EdgeId) -> Vec<EdgeId> {
        let Some(this) = self.topology.edge(edge) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for vertex in &this.vertices {
            let Some(here) = self.tangent_at(edge, *vertex) else {
                continue;
            };
            for other in self.edges_at(*vertex) {
                if other == edge {
                    continue;
                }
                if let Some(there) = self.tangent_at(other, *vertex)
                    && norm_cross(here, there) <= ANGLE_TOLERANCE
                {
                    out.push(other);
                }
            }
        }
        out
    }

    fn filter(&self, filter: &GeomFilter) -> Result<Test, QueryError> {
        Ok(match filter {
            GeomFilter::Surface(kind) => {
                let class = match kind {
                    SurfaceKind::Plane => "plane",
                    SurfaceKind::Cylinder => "cylinder",
                    SurfaceKind::Cone => "cone",
                    SurfaceKind::Sphere => "sphere",
                    SurfaceKind::Torus => "torus",
                    SurfaceKind::Other => "other",
                };
                Box::new(move |t, e| match e {
                    Entity::Face(id) => t.face(*id).is_some_and(|f| f.surface.class() == class),
                    _ => false,
                })
            }
            GeomFilter::ParallelTo(direction) | GeomFilter::PerpendicularTo(direction) => {
                let along = direction_vector(direction)?;
                let parallel = matches!(filter, GeomFilter::ParallelTo(_));
                Box::new(move |t, e| {
                    let own = match e {
                        Entity::Face(id) => match t.face(*id).map(|f| f.surface) {
                            Some(Surface::Plane { normal, .. }) => unit(normal),
                            _ => None,
                        },
                        Entity::Edge(id) => match t.edge(*id).map(|e| e.curve) {
                            Some(Curve::Line { dir }) => unit(dir),
                            _ => None,
                        },
                        Entity::Vertex(_) => None,
                    };
                    own.is_some_and(|own| {
                        if parallel {
                            norm_cross(own, along) <= ANGLE_TOLERANCE
                        } else {
                            dot(own, along).abs() <= ANGLE_TOLERANCE
                        }
                    })
                })
            }
            GeomFilter::Radius(expr) => {
                let wanted = (self.env.length)(expr).map_err(|message| QueryError::Radius {
                    expr: expr.clone(),
                    message,
                })?;
                let tolerance = 1e-9 * wanted.abs().max(1.0);
                Box::new(move |t, e| {
                    let radius = match e {
                        Entity::Face(id) => match t.face(*id).map(|f| f.surface) {
                            Some(
                                Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. },
                            ) => Some(radius),
                            _ => None,
                        },
                        Entity::Edge(id) => match t.edge(*id).map(|e| e.curve) {
                            Some(Curve::Circle { radius, .. }) => Some(radius),
                            _ => None,
                        },
                        Entity::Vertex(_) => None,
                    };
                    radius.is_some_and(|r| (r - wanted).abs() <= tolerance)
                })
            }
            GeomFilter::Convex | GeomFilter::Concave => {
                let wanted = if matches!(filter, GeomFilter::Convex) {
                    Convexity::Convex
                } else {
                    Convexity::Concave
                };
                Box::new(move |t, e| match e {
                    Entity::Edge(id) => t.edge(*id).is_some_and(|e| e.convexity == Some(wanted)),
                    _ => false,
                })
            }
        })
    }
}

fn norm_cross(a: V3, b: V3) -> f64 {
    let c = cross(a, b);
    dot(c, c).sqrt()
}

fn direction_vector(direction: &Direction) -> Result<V3, QueryError> {
    unit(match direction {
        Direction::X => [1.0, 0.0, 0.0],
        Direction::Y => [0.0, 1.0, 0.0],
        Direction::Z => [0.0, 0.0, 1.0],
        Direction::Vector(v) => *v,
    })
    .ok_or(QueryError::Direction)
}

fn faces_only(set: Set, rule: &'static str) -> Result<BTreeSet<FaceId>, QueryError> {
    set.into_iter()
        .map(|e| match e {
            Entity::Face(id) => Ok(id),
            _ => Err(QueryError::Kind {
                rule,
                needs: "faces",
            }),
        })
        .collect()
}

fn edges_only(set: Set, rule: &'static str) -> Result<BTreeSet<EdgeId>, QueryError> {
    set.into_iter()
        .map(|e| match e {
            Entity::Edge(id) => Ok(id),
            _ => Err(QueryError::Kind {
                rule,
                needs: "edges",
            }),
        })
        .collect()
}
