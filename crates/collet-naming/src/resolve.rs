//! From a stored name to the entities of the current body.
//!
//! There are exactly five outcomes ([`Outcome`]); adding one needs an ADR. In particular there
//! is no "nearest entity" outcome: every entity returned continues the stored name according
//! to the history the kernel reported (invariant N2).
//!
//! A name with a piece qualifier (`f_a/cap-end~[f_b/side/e_1]`) means "the piece of that face
//! which touches these neighbours". For such a name, N2 is about the face: what is returned
//! always continues the face the piece belongs to, and the qualifier chooses among its
//! pieces.

use std::collections::BTreeSet;

use collet_core::FeatureId;
use collet_doc::{EdgeName, Piece, Source, TopoName, VertexName};
use collet_kernel_api::{EdgeId, FaceId, VertexId};

use crate::table::NameTable;

/// The state of a feature that a name mentions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// It ran before the point the reference is resolved at.
    Built,
    /// It exists but did not run: suppressed, or after the rollback bar.
    Suspended,
    /// The part has no such feature.
    Missing,
}

/// What became of a stored name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<T> {
    /// The name exists.
    Exact(T),
    /// The entity was merged into another, or renamed by a later split; this is what
    /// continues it.
    Alias(T),
    /// The name now stands for several entities: the pieces of a split face, or entities
    /// nothing in the model can tell apart. Consumers that take sets use all of them; a
    /// consumer that needs exactly one picks the piece containing the stored hint and warns.
    Split(Vec<T>),
    /// A feature the name depends on is suppressed or after the rollback bar. The reference
    /// waits; it is not an error.
    Suspended,
    /// Nothing in the body continues the name.
    Lost,
}

impl<T: Clone> Outcome<T> {
    /// Every entity the name stands for now.
    pub fn entities(&self) -> Vec<T> {
        match self {
            Outcome::Exact(e) | Outcome::Alias(e) => vec![e.clone()],
            Outcome::Split(pieces) => pieces.clone(),
            Outcome::Suspended | Outcome::Lost => Vec::new(),
        }
    }

    /// The same outcome over another entity type.
    pub fn map<U>(self, f: impl Fn(T) -> U) -> Outcome<U> {
        match self {
            Outcome::Exact(e) => Outcome::Exact(f(e)),
            Outcome::Alias(e) => Outcome::Alias(f(e)),
            Outcome::Split(pieces) => Outcome::Split(pieces.into_iter().map(&f).collect()),
            Outcome::Suspended => Outcome::Suspended,
            Outcome::Lost => Outcome::Lost,
        }
    }
}

/// Every feature a face name mentions, at any depth.
fn mentioned(name: &TopoName, out: &mut BTreeSet<FeatureId>) {
    out.insert(name.feature.clone());
    for source in &name.sources {
        match source {
            Source::Face(face) => mentioned(face, out),
            Source::Edge(edge) => edge.faces().iter().for_each(|f| mentioned(f, out)),
            Source::SketchEntity(_) | Source::Index(_) => {}
        }
    }
    if let Some(Piece::Neighbours(faces)) = &name.piece {
        faces.iter().for_each(|f| mentioned(f, out));
    }
}

/// `Suspended` or `Lost` for a name nothing continues, depending on the features it mentions.
fn absent<T>(names: &[TopoName], presence: &dyn Fn(&FeatureId) -> Presence) -> Outcome<T> {
    let mut features = BTreeSet::new();
    names.iter().for_each(|n| mentioned(n, &mut features));
    let states: Vec<Presence> = features.iter().map(presence).collect();
    // A deleted feature never comes back, so waiting for the others is pointless.
    if states.contains(&Presence::Missing) || !states.contains(&Presence::Suspended) {
        Outcome::Lost
    } else {
        Outcome::Suspended
    }
}

/// Resolves a face name.
pub fn resolve_face(
    table: &NameTable,
    name: &TopoName,
    presence: &dyn Fn(&FeatureId) -> Presence,
) -> Outcome<FaceId> {
    // The name stands for every face that has it and every face that continues one that
    // had it. Looking at both matters when two faces shared the name and only one of them
    // was merged away: the reference must not quietly narrow to the other.
    let exact = table.faces_named(name);
    let continued = table.continued_by(name);
    match (exact, continued) {
        ([], []) => {}
        ([one], []) => return Outcome::Exact(*one),
        ([], [one]) => return Outcome::Alias(*one),
        _ => {
            let mut all: Vec<FaceId> = exact.iter().chain(continued).copied().collect();
            all.sort();
            all.dedup();
            return Outcome::Split(all);
        }
    }
    let gone = absent(std::slice::from_ref(name), presence);
    if gone == Outcome::Suspended {
        return gone;
    }
    // A piece whose qualifier no longer matches exactly (its neighbours changed upstream).
    // A piece is identified among the pieces of its face by the neighbours it was stored
    // with, so the pieces that still have one of those neighbours continue it. The whole,
    // unsplit face is never offered: it is what the piece came from, not what continues it.
    if let Some(stored) = &name.piece {
        let whole = TopoName {
            piece: None,
            ..name.clone()
        };
        let matching: Vec<FaceId> = table
            .continued_by(&whole)
            .iter()
            .copied()
            .filter(|id| {
                let Some(now) = table.face_name(*id) else {
                    return false;
                };
                let same_face = TopoName {
                    piece: None,
                    ..now.clone()
                } == whole;
                same_face
                    && match (stored, &now.piece) {
                        (Piece::Neighbours(a), Some(Piece::Neighbours(b))) => {
                            a.iter().any(|n| b.contains(n))
                        }
                        (a, Some(b)) => a == b,
                        (_, None) => false,
                    }
            })
            .collect();
        match matching[..] {
            [] => {}
            [one] => return Outcome::Alias(one),
            _ => return Outcome::Split(matching),
        }
    }
    Outcome::Lost
}

/// Resolves the name of an edge or vertex, which is a set of face names: first exactly, then
/// as the entities that lie on what continues each of those faces and on nothing else.
fn resolve_on_faces<T: Copy + Ord>(
    table: &NameTable,
    faces: &[TopoName],
    exact: &[T],
    all: impl Iterator<Item = T>,
    faces_of: impl Fn(T) -> Vec<FaceId>,
    presence: &dyn Fn(&FeatureId) -> Presence,
) -> Outcome<T> {
    match exact {
        [] => {}
        [one] => return Outcome::Exact(*one),
        many => return Outcome::Split(many.to_vec()),
    }
    let mut now: Vec<Vec<FaceId>> = Vec::with_capacity(faces.len());
    let mut waiting = false;
    for face in faces {
        match resolve_face(table, face, presence) {
            Outcome::Lost => return Outcome::Lost,
            Outcome::Suspended => waiting = true,
            found => now.push(found.entities()),
        }
    }
    if waiting {
        return Outcome::Suspended;
    }
    let pieces: Vec<T> = all
        .filter(|entity| {
            let on = faces_of(*entity);
            on.iter().all(|f| now.iter().any(|set| set.contains(f)))
                && now.iter().all(|set| set.iter().any(|f| on.contains(f)))
        })
        .collect();
    match pieces[..] {
        [] => absent(faces, presence),
        [one] => Outcome::Alias(one),
        _ => Outcome::Split(pieces),
    }
}

/// Resolves an edge name.
pub fn resolve_edge(
    table: &NameTable,
    name: &EdgeName,
    presence: &dyn Fn(&FeatureId) -> Presence,
) -> Outcome<EdgeId> {
    resolve_on_faces(
        table,
        name.faces(),
        table.edges_named(name),
        table.edge_ids(),
        |id| table.edge_faces(id).to_vec(),
        presence,
    )
}

/// Resolves a vertex name.
pub fn resolve_vertex(
    table: &NameTable,
    name: &VertexName,
    presence: &dyn Fn(&FeatureId) -> Presence,
) -> Outcome<VertexId> {
    resolve_on_faces(
        table,
        name.faces(),
        table.vertices_named(name),
        table.vertex_ids(),
        |id| table.vertex_faces(id).to_vec(),
        presence,
    )
}
