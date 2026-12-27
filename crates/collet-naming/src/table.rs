//! The names of one body state.

use std::collections::{BTreeMap, BTreeSet};

use collet_doc::{EdgeName, TopoName, VertexName};
use collet_kernel_api::{EdgeId, FaceId, Topology, VertexId};

/// The name of one face and whether it can be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceEntry {
    /// The name.
    pub name: TopoName,
    /// False if any step on the way to this face had no exact history from the kernel
    /// (imports, operations whose history was derived from geometry).
    pub verified: bool,
}

/// Why a table could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TableError {
    /// The topology and the face names disagree about how many faces there are.
    #[error("{names} face names for a body with {faces} faces")]
    FaceCount {
        /// Names given.
        names: usize,
        /// Faces in the topology.
        faces: usize,
    },
    /// The topology names a face that does not exist, or an edge or vertex touches no face.
    #[error("the topology is inconsistent: {0}")]
    Topology(String),
}

/// The names of every face, edge and vertex of one body state.
///
/// Usually each name belongs to one entity. Several entities share a name only when nothing
/// the model defines can tell them apart; a reference to that name then yields all of them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NameTable {
    faces: Vec<FaceEntry>,
    edges: Vec<(EdgeName, Vec<FaceId>)>,
    vertices: Vec<(VertexName, Vec<FaceId>)>,
    face_index: BTreeMap<TopoName, Vec<FaceId>>,
    edge_index: BTreeMap<EdgeName, Vec<EdgeId>>,
    vertex_index: BTreeMap<VertexName, Vec<VertexId>>,
    former: BTreeMap<TopoName, Vec<FaceId>>,
}

impl NameTable {
    /// Builds a table from the face names (indexed by [`FaceId`]) and the body's topology.
    /// Edge and vertex names follow from the faces. `former` maps names that faces of earlier
    /// states had to the faces that continue them now (merged faces, pieces of a split face).
    pub fn build(
        faces: Vec<FaceEntry>,
        former: BTreeMap<TopoName, BTreeSet<FaceId>>,
        topology: &Topology,
    ) -> Result<NameTable, TableError> {
        if faces.len() != topology.faces.len() {
            return Err(TableError::FaceCount {
                names: faces.len(),
                faces: topology.faces.len(),
            });
        }
        let name_of = |id: &FaceId| {
            faces
                .get(id.0 as usize)
                .map(|entry| entry.name.clone())
                .ok_or_else(|| TableError::Topology(format!("face {} does not exist", id.0)))
        };

        let mut face_index: BTreeMap<TopoName, Vec<FaceId>> = BTreeMap::new();
        for (i, entry) in faces.iter().enumerate() {
            face_index
                .entry(entry.name.clone())
                .or_default()
                .push(FaceId(i as u32));
        }

        let mut edges = Vec::with_capacity(topology.edges.len());
        let mut edge_index: BTreeMap<EdgeName, Vec<EdgeId>> = BTreeMap::new();
        for (i, edge) in topology.edges.iter().enumerate() {
            let names = edge.faces.iter().map(name_of).collect::<Result<_, _>>()?;
            let name = EdgeName::new(names, None)
                .map_err(|_| TableError::Topology(format!("edge {i} bounds no face")))?;
            let mut on: Vec<FaceId> = edge.faces.clone();
            on.sort();
            on.dedup();
            edge_index
                .entry(name.clone())
                .or_default()
                .push(EdgeId(i as u32));
            edges.push((name, on));
        }

        let mut vertices = Vec::with_capacity(topology.vertices.len());
        let mut vertex_index: BTreeMap<VertexName, Vec<VertexId>> = BTreeMap::new();
        for (i, vertex) in topology.vertices.iter().enumerate() {
            let mut on = BTreeSet::new();
            for edge in &vertex.edges {
                let (_, edge_faces) = edges.get(edge.0 as usize).ok_or_else(|| {
                    TableError::Topology(format!("vertex {i} names edge {}", edge.0))
                })?;
                on.extend(edge_faces.iter().copied());
            }
            let names = on.iter().map(name_of).collect::<Result<_, _>>()?;
            let name = VertexName::new(names, None)
                .map_err(|_| TableError::Topology(format!("vertex {i} touches no face")))?;
            vertex_index
                .entry(name.clone())
                .or_default()
                .push(VertexId(i as u32));
            vertices.push((name, on.into_iter().collect()));
        }

        let former = former
            .into_iter()
            .filter(|(_, now)| !now.is_empty())
            .map(|(name, now)| (name, now.into_iter().collect()))
            .collect();

        Ok(NameTable {
            faces,
            edges,
            vertices,
            face_index,
            edge_index,
            vertex_index,
            former,
        })
    }

    /// How many faces the body has.
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// How many edges the body has.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// How many vertices the body has.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// The entry of a face.
    pub fn face(&self, id: FaceId) -> Option<&FaceEntry> {
        self.faces.get(id.0 as usize)
    }

    /// The name of a face.
    pub fn face_name(&self, id: FaceId) -> Option<&TopoName> {
        self.face(id).map(|entry| &entry.name)
    }

    /// The name of an edge.
    pub fn edge_name(&self, id: EdgeId) -> Option<&EdgeName> {
        self.edges.get(id.0 as usize).map(|(name, _)| name)
    }

    /// The name of a vertex.
    pub fn vertex_name(&self, id: VertexId) -> Option<&VertexName> {
        self.vertices.get(id.0 as usize).map(|(name, _)| name)
    }

    /// The faces an edge bounds, sorted.
    pub fn edge_faces(&self, id: EdgeId) -> &[FaceId] {
        self.edges.get(id.0 as usize).map_or(&[], |(_, on)| on)
    }

    /// The faces that meet at a vertex, sorted.
    pub fn vertex_faces(&self, id: VertexId) -> &[FaceId] {
        self.vertices.get(id.0 as usize).map_or(&[], |(_, on)| on)
    }

    /// The faces that have exactly this name now. More than one only if they cannot be told
    /// apart.
    pub fn faces_named(&self, name: &TopoName) -> &[FaceId] {
        self.face_index.get(name).map_or(&[], Vec::as_slice)
    }

    /// The edges that have exactly this name now.
    pub fn edges_named(&self, name: &EdgeName) -> &[EdgeId] {
        self.edge_index.get(name).map_or(&[], Vec::as_slice)
    }

    /// The vertices that have exactly this name now.
    pub fn vertices_named(&self, name: &VertexName) -> &[VertexId] {
        self.vertex_index.get(name).map_or(&[], Vec::as_slice)
    }

    /// The faces that continue a face which had this name in an earlier state and has
    /// another name now: the face it was merged into, or the pieces it was split into.
    pub fn continued_by(&self, name: &TopoName) -> &[FaceId] {
        self.former.get(name).map_or(&[], Vec::as_slice)
    }

    /// The earlier names that `face` continues, apart from its own.
    pub fn former_names_of(&self, face: FaceId) -> Vec<&TopoName> {
        self.former
            .iter()
            .filter(|(_, now)| now.contains(&face))
            .map(|(name, _)| name)
            .collect()
    }

    /// Every face id, in the body's order. Use it to visit faces; never to identify one.
    pub fn face_ids(&self) -> impl Iterator<Item = FaceId> + use<> {
        (0..self.faces.len() as u32).map(FaceId)
    }

    /// Every edge id.
    pub fn edge_ids(&self) -> impl Iterator<Item = EdgeId> + use<> {
        (0..self.edges.len() as u32).map(EdgeId)
    }

    /// Every vertex id.
    pub fn vertex_ids(&self) -> impl Iterator<Item = VertexId> + use<> {
        (0..self.vertices.len() as u32).map(VertexId)
    }

    /// How many faces have a name that is not verified.
    pub fn unverified_faces(&self) -> usize {
        self.faces.iter().filter(|entry| !entry.verified).count()
    }

    /// The table as sorted lines of text, one per face, edge, vertex and former name. Two
    /// body states that differ only in the order the kernel lists things give the same lines,
    /// which is what the naming tests compare.
    pub fn listing(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (name, ids) in &self.face_index {
            let unverified = ids
                .iter()
                .any(|id| self.face(*id).is_some_and(|entry| !entry.verified));
            lines.push(format!(
                "face {name}{}{}",
                count_suffix(ids.len()),
                if unverified { " unverified" } else { "" }
            ));
        }
        for (name, ids) in &self.edge_index {
            lines.push(format!("edge {name}{}", count_suffix(ids.len())));
        }
        for (name, ids) in &self.vertex_index {
            lines.push(format!("vertex {name}{}", count_suffix(ids.len())));
        }
        for (name, now) in &self.former {
            let mut names: Vec<String> = now
                .iter()
                .filter_map(|id| self.face_name(*id))
                .map(ToString::to_string)
                .collect();
            names.sort();
            names.dedup();
            lines.push(format!("former {name} -> {}", names.join(" + ")));
        }
        lines
    }
}

fn count_suffix(count: usize) -> String {
    if count == 1 {
        String::new()
    } else {
        format!(" x{count}")
    }
}
