//! From an operation's history to the name table of its result.
//!
//! The rules (architecture.md section 5, "Where names come from"):
//!
//! | The history says | The face is named |
//! |---|---|
//! | swept from profile segment *e* | `feature/side/e` |
//! | a cap of the sweep | `feature/cap-start`, `feature/cap-end` |
//! | continues a face of an input body | the name that face had |
//! | replaces input edge *E* | `feature/blend/E` |
//! | replaces an input vertex | `feature/blend/[F1],[F2],...`, the faces that met there |
//! | offset of input face *F* | `feature/offset/[F]` |
//! | copy *i* of input face *F* (pattern, mirror) | `feature/instance/[F],#i` |
//! | copy (*i*, *j*) of a two-direction pattern, *j* > 0 | `feature/instance/[F],#i,#j` |
//! | nothing (an import) | `feature/imported/#k`, from the face's geometry; unverified only for a tie |
//!
//! A face with several origins (faces merged into one) takes the name that the earliest
//! feature in the part's order gave; the other names are remembered as former names, so
//! references to them still find the face. Faces that end up with the same name (one face
//! split into pieces) are told apart by the neighbours each piece has and the others lack.
//! If neighbours cannot tell them apart they keep the shared name, and a reference to it
//! yields all of them. The order in which the kernel lists faces is never used.

use std::collections::{BTreeMap, BTreeSet};

use collet_core::{EntityId, FeatureId};
use collet_doc::{Piece, Role, Source, TopoName};
use collet_kernel_api::{
    CapEnd, Change, EntityTag, FaceHistory, FaceId, History, HistoryLevel, Origin, Topology,
};

use crate::table::{FaceEntry, NameTable, TableError};

/// What `compose` needs to know about the feature whose operation is being named.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// The feature that ran the operation.
    pub feature: &'a FeatureId,
    /// The part's features in rebuild order, up to and including this one. Used only to
    /// decide which name a merged face keeps (the oldest).
    pub order: &'a [FeatureId],
    /// The sketch entity behind each profile tag the feature passed to the kernel.
    pub entities: &'a BTreeMap<EntityTag, EntityId>,
    /// Set when the result is copy `k` of the input made by a pattern or mirror: every face
    /// is then named as an instance of the face it copies.
    pub instance: Option<[u32; 2]>,
    /// Set when the sweep ran towards the sketch plane (its far end came first), so that
    /// `cap-start` is always the cap nearer the sketch plane and flipping a feature's
    /// direction does not rename its caps.
    pub swap_caps: bool,
    /// Set when the result came from a file. Its faces are named from their geometry
    /// ([`crate::imported_names`]) and marked unverified only where two faces tie.
    pub imported: bool,
}

/// Why a history could not be turned into names. Every case is a bug in an adapter or in the
/// feature that called it, never something a user's model can cause.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComposeError {
    /// The history and the topology disagree about how many faces the result has.
    #[error("the history describes {history} faces but the result has {topology}")]
    FaceCount {
        /// Faces in the history.
        history: usize,
        /// Faces in the topology.
        topology: usize,
    },
    /// The history names an input body that was not given.
    #[error("the history names operand {operand}, but only {given} input tables were given")]
    Operand {
        /// The operand index.
        operand: u32,
        /// How many tables were passed.
        given: usize,
    },
    /// The history names something the input body does not have.
    #[error("the history names {what} {index} of operand {operand}, which does not exist")]
    Missing {
        /// `face`, `edge` or `vertex`.
        what: &'static str,
        /// The operand index.
        operand: u32,
        /// The index in that body.
        index: u32,
    },
    /// A profile tag the feature did not declare.
    #[error("the history names profile tag {0}, which the feature did not map to an entity")]
    Tag(u32),
    /// A face without origins in a result that is not an import.
    #[error("result face {0} has no history")]
    NoHistory(u32),
    /// The table could not be built.
    #[error(transparent)]
    Table(#[from] TableError),
}

/// A name a result face could take, with what it brings along.
struct Candidate {
    name: TopoName,
    /// Earlier names of the same face.
    former: Vec<TopoName>,
    verified: bool,
}

/// Builds the name table of one result body.
///
/// `history` and `topology` describe the result; `inputs` are the tables of the operation's
/// input bodies in operand order (for a boolean: the target, then the tools).
pub fn compose(
    ctx: &Context<'_>,
    history: &History,
    topology: &Topology,
    inputs: &[&NameTable],
) -> Result<NameTable, ComposeError> {
    if history.faces.len() != topology.faces.len() {
        return Err(ComposeError::FaceCount {
            history: history.faces.len(),
            topology: topology.faces.len(),
        });
    }
    let position: BTreeMap<&FeatureId, usize> = ctx
        .order
        .iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let exact = history.level == HistoryLevel::Exact;

    // 1. One name per face, from its origins.
    let mut names: Vec<TopoName> = Vec::with_capacity(history.faces.len());
    let mut verified: Vec<bool> = Vec::with_capacity(history.faces.len());
    let mut former: BTreeMap<TopoName, BTreeSet<FaceId>> = BTreeMap::new();
    let imported = ctx
        .imported
        .then(|| crate::imported_names(ctx.feature, topology));
    for (i, face) in history.faces.iter().enumerate() {
        let id = FaceId(i as u32);
        if let Some(imported) = &imported {
            names.push(imported.names[i].clone());
            verified.push(imported.verified[i]);
            continue;
        }
        // A face generated between two faces (a face fillet) is a blend of both, named
        // from them in an order that depends only on their names.
        if let Some(blend) = between_faces(ctx, face, inputs)? {
            verified.push(exact && blend.verified);
            names.push(blend.name);
            continue;
        }
        let mut candidates = face
            .origins
            .iter()
            .map(|origin| candidate(ctx, origin, inputs))
            .collect::<Result<Vec<_>, _>>()?;
        if candidates.is_empty() {
            return Err(ComposeError::NoHistory(i as u32));
        }
        // The oldest feature's name wins; among names of one feature, the smaller name. Both
        // depend only on the model, not on the order of `origins`.
        candidates.sort_by(|a, b| {
            let key = |c: &Candidate| position.get(&c.name.feature).copied().unwrap_or(usize::MAX);
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        });
        verified.push(exact && candidates.iter().all(|c| c.verified));
        let mut candidates = candidates.into_iter();
        let Some(chosen) = candidates.next() else {
            return Err(ComposeError::NoHistory(i as u32));
        };
        for old in chosen
            .former
            .into_iter()
            .chain(candidates.flat_map(|c| std::iter::once(c.name).chain(c.former)))
        {
            former.entry(old).or_default().insert(id);
        }
        names.push(chosen.name);
    }

    // 2. Faces that share a name are pieces of one face: tell them apart by neighbours.
    let mut groups: BTreeMap<&TopoName, Vec<usize>> = BTreeMap::new();
    for (i, name) in names.iter().enumerate() {
        groups.entry(name).or_default().push(i);
    }
    let neighbours = neighbour_faces(topology)?;
    let mut qualified: Vec<(usize, Piece)> = Vec::new();
    for (name, pieces) in &groups {
        if pieces.len() < 2 {
            continue;
        }
        let around: Vec<BTreeSet<&TopoName>> = pieces
            .iter()
            .map(|piece| {
                neighbours[*piece]
                    .iter()
                    .map(|n| &names[n.0 as usize])
                    .filter(|n| n != name)
                    .collect()
            })
            .collect();
        let only: Vec<Vec<TopoName>> = (0..pieces.len())
            .map(|p| {
                around[p]
                    .iter()
                    .filter(|n| (0..pieces.len()).all(|q| q == p || !around[q].contains(*n)))
                    .map(|n| (*n).clone())
                    .collect()
            })
            .collect();
        // All or nothing: if one piece had no neighbour of its own it would keep the plain
        // name and a reference to the whole face would silently mean that piece.
        if only.iter().all(|set| !set.is_empty()) {
            for (piece, set) in pieces.iter().zip(only) {
                qualified.push((*piece, Piece::neighbours(set)));
            }
        }
    }
    for (i, piece) in qualified {
        let whole = names[i].clone();
        names[i].piece = Some(piece);
        former.entry(whole).or_default().insert(FaceId(i as u32));
    }

    // A former name must not point at a face that still has exactly that name.
    for (old, now) in &mut former {
        now.retain(|id| &names[id.0 as usize] != old);
    }

    let faces = names
        .into_iter()
        .zip(verified)
        .map(|(name, verified)| FaceEntry { name, verified })
        .collect();
    Ok(NameTable::build(faces, former, topology)?)
}

fn between_faces(
    ctx: &Context<'_>,
    face: &FaceHistory,
    inputs: &[&NameTable],
) -> Result<Option<Candidate>, ComposeError> {
    let all_faces = face
        .origins
        .iter()
        .all(|o| matches!(o, Origin::InputFace { .. }));
    if face.change != Change::Generated || face.origins.len() < 2 || !all_faces {
        return Ok(None);
    }
    let mut from = face
        .origins
        .iter()
        .map(|origin| candidate(ctx, origin, inputs))
        .collect::<Result<Vec<_>, _>>()?;
    from.sort_by(|a, b| a.name.cmp(&b.name));
    let verified = from.iter().all(|c| c.verified);
    let mut name = TopoName::new(ctx.feature.clone(), Role::Blend);
    for one in from {
        name = name.from(Source::Face(Box::new(one.name)));
    }
    Ok(Some(Candidate {
        name,
        former: Vec::new(),
        verified,
    }))
}

fn candidate(
    ctx: &Context<'_>,
    origin: &Origin,
    inputs: &[&NameTable],
) -> Result<Candidate, ComposeError> {
    let table = |operand: u32| {
        inputs
            .get(operand as usize)
            .copied()
            .ok_or(ComposeError::Operand {
                operand,
                given: inputs.len(),
            })
    };
    let new = |role: Role| TopoName::new(ctx.feature.clone(), role);
    let face_of = |operand: u32, face: FaceId| {
        table(operand)?.face(face).ok_or(ComposeError::Missing {
            what: "face",
            operand,
            index: face.0,
        })
    };
    Ok(match *origin {
        Origin::InputFace { operand, face } => {
            let entry = face_of(operand, face)?;
            match ctx.instance {
                // A copy is a new face, not a continuation of the one it copies.
                Some([i, j]) => Candidate {
                    name: {
                        let name = new(Role::Instance)
                            .from(Source::Face(Box::new(entry.name.clone())))
                            .from(Source::Index(i));
                        // The first row of a grid is named as a one-direction pattern, so
                        // adding a second direction keeps references to it (ADR-0032).
                        if j == 0 {
                            name
                        } else {
                            name.from(Source::Index(j))
                        }
                    },
                    former: Vec::new(),
                    verified: entry.verified,
                },
                None => Candidate {
                    name: entry.name.clone(),
                    former: table(operand)?
                        .former_names_of(face)
                        .into_iter()
                        .cloned()
                        .collect(),
                    verified: entry.verified,
                },
            }
        }
        Origin::ProfileSegment { tag } => Candidate {
            name: new(Role::Side).from(Source::SketchEntity(
                ctx.entities
                    .get(&tag)
                    .cloned()
                    .ok_or(ComposeError::Tag(tag.0))?,
            )),
            former: Vec::new(),
            verified: true,
        },
        Origin::Cap { end } => Candidate {
            name: new(match (end, ctx.swap_caps) {
                (CapEnd::Start, false) | (CapEnd::End, true) => Role::CapStart,
                (CapEnd::End, false) | (CapEnd::Start, true) => Role::CapEnd,
            }),
            former: Vec::new(),
            verified: true,
        },
        Origin::InputEdge { operand, edge } => {
            let input = table(operand)?;
            let name = input.edge_name(edge).ok_or(ComposeError::Missing {
                what: "edge",
                operand,
                index: edge.0,
            })?;
            Candidate {
                name: new(Role::Blend).from(Source::Edge(Box::new(name.clone()))),
                former: Vec::new(),
                verified: all_verified(input, input.edge_faces(edge)),
            }
        }
        Origin::InputVertex { operand, vertex } => {
            let input = table(operand)?;
            let name = input.vertex_name(vertex).ok_or(ComposeError::Missing {
                what: "vertex",
                operand,
                index: vertex.0,
            })?;
            let mut patch = new(Role::Blend);
            for face in name.faces() {
                patch = patch.from(Source::Face(Box::new(face.clone())));
            }
            Candidate {
                name: patch,
                former: Vec::new(),
                verified: all_verified(input, input.vertex_faces(vertex)),
            }
        }
        Origin::OffsetOf { operand, face } => {
            let entry = face_of(operand, face)?;
            Candidate {
                name: new(Role::Offset).from(Source::Face(Box::new(entry.name.clone()))),
                former: Vec::new(),
                verified: entry.verified,
            }
        }
    })
}

fn all_verified(table: &NameTable, faces: &[FaceId]) -> bool {
    faces
        .iter()
        .all(|id| table.face(*id).is_some_and(|entry| entry.verified))
}

/// For each face, the faces it shares an edge with.
fn neighbour_faces(topology: &Topology) -> Result<Vec<BTreeSet<FaceId>>, ComposeError> {
    let mut out = vec![BTreeSet::new(); topology.faces.len()];
    for (i, edge) in topology.edges.iter().enumerate() {
        for a in &edge.faces {
            let Some(set) = out.get_mut(a.0 as usize) else {
                return Err(TableError::Topology(format!(
                    "edge {i} names face {}, which does not exist",
                    a.0
                ))
                .into());
            };
            set.extend(edge.faces.iter().filter(|b| *b != a).copied());
        }
    }
    Ok(out)
}
