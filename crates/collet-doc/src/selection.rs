//! How a feature definition refers to geometry.
//!
//! A [`Selection`] is either one named face, edge or vertex, or a query: a rule that yields a
//! set and keeps following the model when it changes ("the edges of this face"). There is no
//! third way: no indices, no coordinates that pick geometry.
//!
//! # JSON form
//!
//! ```json
//! {"face": "f_p03hz1vd/cap-end", "hint": [20, 10, 10]}
//! {"edge": {"between": ["f_x/cap-end", "f_x/side/e_a1"]}, "body": {"feature": "f_cut", "slot": 1}}
//! {"edge": {"between": ["f_p03hz1vd/side/e_a1", "f_p03hz1vd/side/e_a2"]}}
//! {"vertex": {"of": ["f_x/side/e_a1", "f_x/side/e_a2", "f_x/cap-end"]}}
//! {"query": {"edges_of": {"face": "f_p03hz1vd/cap-end"}}}
//! {"query": {"created_by": {"feature": "f_p03hz1vd", "kind": "face", "role": "side"}}}
//! {"query": {"filter": {"input": {"edges_of": {"face": "f_x/cap-end"}},
//!                       "where": {"parallel_to": "Z"}}}}
//! ```
//!
//! `body` says which body the entity was picked on (ADR-0022). A cut can leave two bodies with
//! the same face names; without `body` a reference means the entity on every body that has it.
//!
//! `hint` is a point near the picked entity. It explains a lost reference to the user and
//! breaks ties between split pieces; it never selects anything on its own.

use collet_core::FeatureId;
use serde_json::{Map, Value, json};

use crate::json::numbers;
use crate::names::{EdgeName, Role, TopoName, VertexName};

/// Deepest nesting of selections and queries that is accepted.
const MAX_DEPTH: usize = 32;

/// The name of one face, edge or vertex.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AnyName {
    /// A face.
    Face(TopoName),
    /// An edge.
    Edge(EdgeName),
    /// A vertex.
    Vertex(VertexName),
}

/// The body an entity was picked on: the feature that added the body to the part and which of
/// that feature's bodies it is (the key of ADR-0018, never a kernel index).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BodyPick {
    /// The feature that added the body.
    pub feature: FeatureId,
    /// Which of the feature's bodies, counted from 0.
    pub slot: u32,
}

/// A selection in a feature definition.
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    /// One specific entity.
    Ref {
        /// Its name.
        name: AnyName,
        /// A point near where it was picked, in millimetres.
        hint: Option<[f64; 3]>,
        /// The body it was picked on. `None`: on every body that has the name.
        body: Option<BodyPick>,
    },
    /// A rule that yields a set.
    Query(Query),
}

/// What kind of entity a query yields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityKind {
    /// Faces.
    Face,
    /// Edges.
    Edge,
    /// Vertices.
    Vertex,
}

/// A rule that yields a set of entities.
#[derive(Debug, Clone, PartialEq)]
pub enum Query {
    /// Everything of one kind a feature created, optionally only one role.
    CreatedBy {
        /// The feature.
        feature: FeatureId,
        /// Faces, edges or vertices.
        kind: EntityKind,
        /// Only faces with this role.
        role: Option<Role>,
    },
    /// The edges that bound the selected faces.
    EdgesOf(Box<Selection>),
    /// The faces that share an edge with the selection.
    FacesAdjacentTo(Box<Selection>),
    /// The edges shared by a face of the first selection and another face of the second.
    EdgesBetween(Box<Selection>, Box<Selection>),
    /// The selected edges plus every edge that continues them tangentially.
    TangentChain(Box<Selection>),
    /// The closed loops of edges the selected edges belong to.
    LoopOf(Box<Selection>),
    /// The members of `input` that pass `filter`.
    Filter {
        /// The set to filter.
        input: Box<Query>,
        /// The test, evaluated on exact geometry.
        filter: GeomFilter,
    },
    /// Members of any of the queries.
    Union(Vec<Query>),
    /// Members of all of the queries.
    Intersect(Vec<Query>),
    /// Members of the first query that are not in the second.
    Subtract(Box<Query>, Box<Query>),
}

/// A test on exact geometry.
#[derive(Debug, Clone, PartialEq)]
pub enum GeomFilter {
    /// Faces on this kind of surface.
    Surface(SurfaceKind),
    /// Straight edges along, or planes whose normal is along, the direction.
    ParallelTo(Direction),
    /// Straight edges across, or planes whose normal is across, the direction.
    PerpendicularTo(Direction),
    /// Circular edges and cylindrical or spherical faces with this radius (an expression).
    Radius(String),
    /// Edges where the material bends outward.
    Convex,
    /// Edges where the material bends inward.
    Concave,
}

/// A kind of surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// A plane.
    Plane,
    /// A cylinder.
    Cylinder,
    /// A cone.
    Cone,
    /// A sphere.
    Sphere,
    /// A torus.
    Torus,
    /// Any other surface.
    Other,
}

/// A direction in the part's coordinate system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    /// The X axis.
    X,
    /// The Y axis.
    Y,
    /// The Z axis.
    Z,
    /// Any direction; it need not have unit length.
    Vector([f64; 3]),
}

/// Why JSON is not a selection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{message}", if path.is_empty() { String::new() } else { format!("{path}: ") })]
pub struct SelectionError {
    /// Where in the value the problem is, such as `query.filter.where`.
    pub path: String,
    /// What is wrong.
    pub message: String,
}

type Parsed<T> = Result<T, SelectionError>;

fn bad<T>(path: &str, message: impl Into<String>) -> Parsed<T> {
    Err(SelectionError {
        path: path.to_owned(),
        message: message.into(),
    })
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn object<'a>(value: &'a Value, path: &str) -> Parsed<&'a Map<String, Value>> {
    value
        .as_object()
        .map_or_else(|| bad(path, "expected an object"), Ok)
}

/// The only key of an object and its value.
fn single<'a>(value: &'a Value, path: &str, what: &str) -> Parsed<(&'a str, &'a Value)> {
    let map = object(value, path)?;
    let mut entries = map.iter();
    match (entries.next(), entries.next()) {
        (Some((key, value)), None) => Ok((key.as_str(), value)),
        _ => bad(
            path,
            format!("expected an object with exactly one key: {what}"),
        ),
    }
}

/// Fails if `map` has a key outside `allowed`.
fn only(map: &Map<String, Value>, allowed: &[&str], path: &str) -> Parsed<()> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => bad(
            path,
            format!("unknown key `{key}`; allowed here: {}", allowed.join(", ")),
        ),
        None => Ok(()),
    }
}

fn text<'a>(value: &'a Value, path: &str) -> Parsed<&'a str> {
    value
        .as_str()
        .map_or_else(|| bad(path, "expected text"), Ok)
}

fn list<'a>(value: &'a Value, path: &str) -> Parsed<&'a Vec<Value>> {
    value
        .as_array()
        .map_or_else(|| bad(path, "expected a list"), Ok)
}

fn pair<'a>(value: &'a Value, path: &str) -> Parsed<(&'a Value, &'a Value)> {
    match list(value, path)?.as_slice() {
        [a, b] => Ok((a, b)),
        _ => bad(path, "expected a list of exactly two"),
    }
}

fn point(value: &Value, path: &str) -> Parsed<[f64; 3]> {
    let numbers: Option<Vec<f64>> = value
        .as_array()
        .and_then(|a| a.iter().map(Value::as_f64).collect());
    match numbers.as_deref() {
        Some([x, y, z]) => Ok([*x, *y, *z]),
        _ => bad(path, "expected three numbers"),
    }
}

fn body_pick(value: &Value, path: &str) -> Parsed<BodyPick> {
    let map = object(value, path)?;
    only(map, &["feature", "slot"], path)?;
    let Some(feature) = map.get("feature") else {
        return bad(path, "`feature` is missing");
    };
    let feature = FeatureId::parse(text(feature, &join(path, "feature"))?)
        .or_else(|e| bad(&join(path, "feature"), e.to_string()))?;
    let slot = map
        .get("slot")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    match slot {
        Some(slot) => Ok(BodyPick { feature, slot }),
        None => bad(&join(path, "slot"), "expected a whole number"),
    }
}

fn ordinal(map: &Map<String, Value>, path: &str) -> Parsed<Option<u32>> {
    match map.get("ordinal") {
        None => Ok(None),
        Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).map_or_else(
            || bad(&join(path, "ordinal"), "expected a whole number"),
            |n| Ok(Some(n)),
        ),
    }
}

fn faces(value: &Value, path: &str) -> Parsed<Vec<TopoName>> {
    list(value, path)?
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let path = format!("{path}[{i}]");
            text(v, &path)?
                .parse::<TopoName>()
                .or_else(|e| bad(&path, e.to_string()))
        })
        .collect()
}

fn face_texts(faces: &[TopoName]) -> Value {
    Value::Array(faces.iter().map(|f| Value::String(f.to_string())).collect())
}

fn with_ordinal(key: &str, faces: &[TopoName], ordinal: Option<u32>) -> Value {
    let mut map = Map::new();
    map.insert(key.to_owned(), face_texts(faces));
    if let Some(n) = ordinal {
        map.insert("ordinal".to_owned(), json!(n));
    }
    Value::Object(map)
}

impl Selection {
    /// A reference to one entity, without a hint.
    pub fn of(name: AnyName) -> Selection {
        Selection::Ref {
            name,
            hint: None,
            body: None,
        }
    }

    /// A reference to one entity of one body, without a hint.
    pub fn on_body(name: AnyName, body: BodyPick) -> Selection {
        Selection::Ref {
            name,
            hint: None,
            body: Some(body),
        }
    }

    /// The JSON form.
    pub fn to_json(&self) -> Value {
        match self {
            Selection::Query(query) => json!({ "query": query.to_json() }),
            Selection::Ref { name, hint, body } => {
                let mut map = Map::new();
                match name {
                    AnyName::Face(face) => map.insert("face".to_owned(), json!(face.to_string())),
                    AnyName::Edge(edge) => map.insert(
                        "edge".to_owned(),
                        with_ordinal("between", edge.faces(), edge.ordinal()),
                    ),
                    AnyName::Vertex(vertex) => map.insert(
                        "vertex".to_owned(),
                        with_ordinal("of", vertex.faces(), vertex.ordinal()),
                    ),
                };
                if let Some(hint) = hint {
                    map.insert("hint".to_owned(), numbers(hint));
                }
                if let Some(body) = body {
                    map.insert(
                        "body".to_owned(),
                        json!({ "feature": body.feature.as_str(), "slot": body.slot }),
                    );
                }
                Value::Object(map)
            }
        }
    }

    /// Reads the JSON form. The error says where the value is wrong and what is allowed.
    pub fn from_json(value: &Value) -> Result<Selection, SelectionError> {
        Self::parse(value, "", 0)
    }

    fn parse(value: &Value, path: &str, depth: usize) -> Parsed<Selection> {
        if depth >= MAX_DEPTH {
            return bad(path, "the selection is nested too deeply");
        }
        let map = object(value, path)?;
        only(
            map,
            &["face", "edge", "vertex", "query", "hint", "body"],
            path,
        )?;
        let kinds: Vec<&str> = ["face", "edge", "vertex", "query"]
            .into_iter()
            .filter(|k| map.contains_key(*k))
            .collect();
        let [kind] = kinds.as_slice() else {
            return bad(
                path,
                "expected exactly one of `face`, `edge`, `vertex`, `query`",
            );
        };
        let inner = &map[*kind];
        let inner_path = join(path, kind);
        let name = match *kind {
            "query" => {
                if map.contains_key("hint") {
                    return bad(path, "a query has no `hint`");
                }
                if map.contains_key("body") {
                    return bad(
                        path,
                        "a query has no `body`; put it on the references inside",
                    );
                }
                return Query::parse(inner, &inner_path, depth + 1).map(Selection::Query);
            }
            "face" => AnyName::Face(
                text(inner, &inner_path)?
                    .parse()
                    .or_else(|e: crate::names::NameError| bad(&inner_path, e.to_string()))?,
            ),
            "edge" => {
                let edge = object(inner, &inner_path)?;
                only(edge, &["between", "ordinal"], &inner_path)?;
                let between = join(&inner_path, "between");
                let Some(list) = edge.get("between") else {
                    return bad(&inner_path, "`between` is missing");
                };
                EdgeName::new(faces(list, &between)?, ordinal(edge, &inner_path)?)
                    .map(AnyName::Edge)
                    .or_else(|e| bad(&between, e.message))?
            }
            _ => {
                let vertex = object(inner, &inner_path)?;
                only(vertex, &["of", "ordinal"], &inner_path)?;
                let of = join(&inner_path, "of");
                let Some(list) = vertex.get("of") else {
                    return bad(&inner_path, "`of` is missing");
                };
                VertexName::new(faces(list, &of)?, ordinal(vertex, &inner_path)?)
                    .map(AnyName::Vertex)
                    .or_else(|e| bad(&of, e.message))?
            }
        };
        let hint = map
            .get("hint")
            .map(|h| point(h, &join(path, "hint")))
            .transpose()?;
        let body = map
            .get("body")
            .map(|b| body_pick(b, &join(path, "body")))
            .transpose()?;
        Ok(Selection::Ref { name, hint, body })
    }
}

impl EntityKind {
    fn as_str(self) -> &'static str {
        match self {
            EntityKind::Face => "face",
            EntityKind::Edge => "edge",
            EntityKind::Vertex => "vertex",
        }
    }
}

const QUERIES: &str = "created_by, edges_of, faces_adjacent_to, edges_between, tangent_chain, \
                       loop_of, filter, union, intersect, subtract";

impl Query {
    /// The JSON form.
    pub fn to_json(&self) -> Value {
        let queries = |list: &[Query]| Value::Array(list.iter().map(Query::to_json).collect());
        match self {
            Query::CreatedBy {
                feature,
                kind,
                role,
            } => {
                let mut map = Map::new();
                map.insert("feature".to_owned(), json!(feature.as_str()));
                map.insert("kind".to_owned(), json!(kind.as_str()));
                if let Some(role) = role {
                    map.insert("role".to_owned(), json!(role.to_string()));
                }
                json!({ "created_by": map })
            }
            Query::EdgesOf(s) => json!({ "edges_of": s.to_json() }),
            Query::FacesAdjacentTo(s) => json!({ "faces_adjacent_to": s.to_json() }),
            Query::EdgesBetween(a, b) => json!({ "edges_between": [a.to_json(), b.to_json()] }),
            Query::TangentChain(s) => json!({ "tangent_chain": s.to_json() }),
            Query::LoopOf(s) => json!({ "loop_of": s.to_json() }),
            Query::Filter { input, filter } => {
                let mut map = Map::new();
                map.insert("input".to_owned(), input.to_json());
                map.insert("where".to_owned(), filter.to_json());
                json!({ "filter": map })
            }
            Query::Union(list) => json!({ "union": queries(list) }),
            Query::Intersect(list) => json!({ "intersect": queries(list) }),
            Query::Subtract(a, b) => json!({ "subtract": [a.to_json(), b.to_json()] }),
        }
    }

    fn parse(value: &Value, path: &str, depth: usize) -> Parsed<Query> {
        if depth >= MAX_DEPTH {
            return bad(path, "the query is nested too deeply");
        }
        let (key, inner) = single(value, path, QUERIES)?;
        let at = join(path, key);
        let selection = |v: &Value, p: &str| Selection::parse(v, p, depth + 1).map(Box::new);
        let query = |v: &Value, p: &str| Query::parse(v, p, depth + 1);
        let queries = |v: &Value| -> Parsed<Vec<Query>> {
            list(v, &at)?
                .iter()
                .enumerate()
                .map(|(i, q)| query(q, &format!("{at}[{i}]")))
                .collect()
        };
        match key {
            "created_by" => {
                let map = object(inner, &at)?;
                only(map, &["feature", "kind", "role"], &at)?;
                let field = |name: &str| -> Parsed<&str> {
                    match map.get(name) {
                        Some(v) => text(v, &join(&at, name)),
                        None => bad(&at, format!("`{name}` is missing")),
                    }
                };
                let feature = FeatureId::parse(field("feature")?)
                    .or_else(|e| bad(&join(&at, "feature"), e.to_string()))?;
                let kind = match field("kind")? {
                    "face" => EntityKind::Face,
                    "edge" => EntityKind::Edge,
                    "vertex" => EntityKind::Vertex,
                    other => {
                        return bad(
                            &join(&at, "kind"),
                            format!("`{other}` is not one of face, edge, vertex"),
                        );
                    }
                };
                let role = match map.get("role") {
                    None => None,
                    Some(v) => {
                        let p = join(&at, "role");
                        Some(
                            text(v, &p)?
                                .parse::<Role>()
                                .or_else(|e| bad(&p, e.message))?,
                        )
                    }
                };
                Ok(Query::CreatedBy {
                    feature,
                    kind,
                    role,
                })
            }
            "edges_of" => selection(inner, &at).map(Query::EdgesOf),
            "faces_adjacent_to" => selection(inner, &at).map(Query::FacesAdjacentTo),
            "tangent_chain" => selection(inner, &at).map(Query::TangentChain),
            "loop_of" => selection(inner, &at).map(Query::LoopOf),
            "edges_between" => {
                let (a, b) = pair(inner, &at)?;
                Ok(Query::EdgesBetween(
                    selection(a, &format!("{at}[0]"))?,
                    selection(b, &format!("{at}[1]"))?,
                ))
            }
            "filter" => {
                let map = object(inner, &at)?;
                only(map, &["input", "where"], &at)?;
                let (Some(input), Some(filter)) = (map.get("input"), map.get("where")) else {
                    return bad(&at, "`input` and `where` are both needed");
                };
                Ok(Query::Filter {
                    input: Box::new(query(input, &join(&at, "input"))?),
                    filter: GeomFilter::parse(filter, &join(&at, "where"))?,
                })
            }
            "union" => queries(inner).map(Query::Union),
            "intersect" => queries(inner).map(Query::Intersect),
            "subtract" => {
                let (a, b) = pair(inner, &at)?;
                Ok(Query::Subtract(
                    Box::new(query(a, &format!("{at}[0]"))?),
                    Box::new(query(b, &format!("{at}[1]"))?),
                ))
            }
            other => bad(
                path,
                format!("`{other}` is not a query; use one of: {QUERIES}"),
            ),
        }
    }
}

const SURFACES: [(&str, SurfaceKind); 6] = [
    ("plane", SurfaceKind::Plane),
    ("cylinder", SurfaceKind::Cylinder),
    ("cone", SurfaceKind::Cone),
    ("sphere", SurfaceKind::Sphere),
    ("torus", SurfaceKind::Torus),
    ("other", SurfaceKind::Other),
];

const FILTERS: &str = "surface, parallel_to, perpendicular_to, radius, convexity";

impl Direction {
    fn to_json(self) -> Value {
        match self {
            Direction::X => json!("X"),
            Direction::Y => json!("Y"),
            Direction::Z => json!("Z"),
            Direction::Vector(v) => numbers(&v),
        }
    }

    fn parse(value: &Value, path: &str) -> Parsed<Direction> {
        match value.as_str() {
            Some("X") => Ok(Direction::X),
            Some("Y") => Ok(Direction::Y),
            Some("Z") => Ok(Direction::Z),
            Some(_) => bad(path, "expected \"X\", \"Y\", \"Z\" or three numbers"),
            None => point(value, path).map(Direction::Vector),
        }
    }
}

impl GeomFilter {
    /// The JSON form.
    pub fn to_json(&self) -> Value {
        match self {
            GeomFilter::Surface(kind) => {
                let name = SURFACES
                    .iter()
                    .find(|(_, k)| k == kind)
                    .map_or("other", |(n, _)| n);
                json!({ "surface": name })
            }
            GeomFilter::ParallelTo(d) => json!({ "parallel_to": d.to_json() }),
            GeomFilter::PerpendicularTo(d) => json!({ "perpendicular_to": d.to_json() }),
            GeomFilter::Radius(expr) => json!({ "radius": expr }),
            GeomFilter::Convex => json!({ "convexity": "convex" }),
            GeomFilter::Concave => json!({ "convexity": "concave" }),
        }
    }

    fn parse(value: &Value, path: &str) -> Parsed<GeomFilter> {
        let (key, inner) = single(value, path, FILTERS)?;
        let at = join(path, key);
        match key {
            "surface" => {
                let name = text(inner, &at)?;
                SURFACES.iter().find(|(n, _)| *n == name).map_or_else(
                    || bad(&at, format!("`{name}` is not a surface kind")),
                    |(_, kind)| Ok(GeomFilter::Surface(*kind)),
                )
            }
            "parallel_to" => Direction::parse(inner, &at).map(GeomFilter::ParallelTo),
            "perpendicular_to" => Direction::parse(inner, &at).map(GeomFilter::PerpendicularTo),
            "radius" => text(inner, &at).map(|expr| GeomFilter::Radius(expr.to_owned())),
            "convexity" => match text(inner, &at)? {
                "convex" => Ok(GeomFilter::Convex),
                "concave" => Ok(GeomFilter::Concave),
                other => bad(&at, format!("`{other}` is not convex or concave")),
            },
            other => bad(
                path,
                format!("`{other}` is not a filter; use one of: {FILTERS}"),
            ),
        }
    }
}
