//! Names of faces, edges and vertices, as data.
//!
//! A face is named by why it exists: the feature that made it, its role in that feature, and
//! what it was made from. Edges are named by the faces they separate, vertices by the faces
//! that meet there (architecture.md section 5). This module only defines the values and their
//! one text form; `collet-naming` produces and resolves them.
//!
//! # Text form
//!
//! ```text
//! face   := FEATURE "/" ROLE [ "/" source { "," source } ] [ "~" piece ]
//! ROLE   := "side" | "cap-start" | "cap-end" | "blend" | "offset" | "instance" | "imported"
//!         | "script:" NAME                 NAME is a-z, 0-9 and "-", starting with a letter
//! source := ENTITY                         a sketch entity id:      e_a1
//!         | "#" NUMBER                     a position in an import or pattern:  #3
//!         | "[" face "]"                   a face:                  [f_x/side/e_a1]
//!         | edge                           an edge
//! edge   := "(" face { "|" face } ")" [ "#" NUMBER ]
//! vertex := "<" face { "|" face } ">" [ "#" NUMBER ]
//! piece  := NUMBER | "[" face { "|" face } "]"
//! ```
//!
//! Examples: `f_p03hz1vd/side/e_a1`, `f_p03hz1vd/cap-end`,
//! `f_m4c8y2ne/blend/(f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2)`.
//!
//! Every token comes from a small alphabet, so the form needs no escaping. Nothing outside
//! this module may take name text apart: parse it and use the value.

use std::fmt;
use std::str::FromStr;

use collet_core::{EntityId, FeatureId};

/// Deepest nesting of names inside names that is accepted.
const MAX_DEPTH: usize = 16;

/// Why a face exists within its feature.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Swept from a profile entity (extrude and revolve walls).
    Side,
    /// The cap where a sweep starts.
    CapStart,
    /// The cap where a sweep ends.
    CapEnd,
    /// Replaces an edge (fillet, chamfer).
    Blend,
    /// An offset of an earlier face (shell, thicken).
    Offset,
    /// A copy made by a pattern or mirror.
    Instance,
    /// Geometry that came from a file and has no history.
    Imported,
    /// A role a scripted feature declares. Build it with [`Role::script`].
    Script(String),
}

impl Role {
    /// A script-defined role. The name is 1 to 32 characters of `a-z`, `0-9` and `-`,
    /// starting with a letter.
    pub fn script(name: &str) -> Result<Role, NameError> {
        let ok = (1..=32).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if ok {
            Ok(Role::Script(name.to_owned()))
        } else {
            Err(NameError::new(
                0,
                format!(
                    "`{name}` is not a role name: use 1 to 32 characters of a-z, 0-9 and `-`, \
                     starting with a letter"
                ),
            ))
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Role::Side => f.write_str("side"),
            Role::CapStart => f.write_str("cap-start"),
            Role::CapEnd => f.write_str("cap-end"),
            Role::Blend => f.write_str("blend"),
            Role::Offset => f.write_str("offset"),
            Role::Instance => f.write_str("instance"),
            Role::Imported => f.write_str("imported"),
            Role::Script(name) => write!(f, "script:{name}"),
        }
    }
}

impl FromStr for Role {
    type Err = NameError;
    fn from_str(text: &str) -> Result<Self, NameError> {
        match text {
            "side" => Ok(Role::Side),
            "cap-start" => Ok(Role::CapStart),
            "cap-end" => Ok(Role::CapEnd),
            "blend" => Ok(Role::Blend),
            "offset" => Ok(Role::Offset),
            "instance" => Ok(Role::Instance),
            "imported" => Ok(Role::Imported),
            other => match other.strip_prefix("script:") {
                Some(name) => Role::script(name),
                None => Err(NameError::new(0, format!("`{other}` is not a role"))),
            },
        }
    }
}

/// What a face was made from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// A sketch entity (the line an extrude wall was swept from).
    SketchEntity(EntityId),
    /// An earlier face (the face that was offset or copied).
    Face(Box<TopoName>),
    /// An earlier edge (the edge a fillet replaced).
    Edge(Box<EdgeName>),
    /// A position defined by the feature itself: the k-th copy of a pattern, the k-th face of
    /// an import. Never a kernel enumeration index.
    Index(u32),
}

/// Which piece of a face that was split into several.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Piece {
    /// The piece bounded by these faces, which the other pieces do not touch.
    Neighbours(Vec<TopoName>),
    /// The piece at this position in an order the feature's definition gives (along the
    /// sweep, along the generating entity). Never the kernel's order.
    Ordinal(u32),
}

impl Piece {
    /// A piece told apart by its neighbours. The set is kept sorted.
    pub fn neighbours(mut faces: Vec<TopoName>) -> Piece {
        faces.sort();
        faces.dedup();
        Piece::Neighbours(faces)
    }
}

/// The name of a face.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TopoName {
    /// The feature that created the face.
    pub feature: FeatureId,
    /// Why the face exists.
    pub role: Role,
    /// What it was made from, in the order the role defines.
    pub sources: Vec<Source>,
    /// Set only when the face was split into several pieces.
    pub piece: Option<Piece>,
}

impl TopoName {
    /// A name without sources, such as a cap.
    pub fn new(feature: FeatureId, role: Role) -> Self {
        Self {
            feature,
            role,
            sources: Vec::new(),
            piece: None,
        }
    }

    /// The same name with one more source.
    pub fn from(mut self, source: Source) -> Self {
        self.sources.push(source);
        self
    }
}

/// The name of an edge: the faces it separates. The set is kept sorted, so two names of the
/// same edge are equal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeName {
    faces: Vec<TopoName>,
    ordinal: Option<u32>,
}

/// The name of a vertex: the faces that meet there, kept sorted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VertexName {
    faces: Vec<TopoName>,
    ordinal: Option<u32>,
}

macro_rules! face_set {
    ($name:ident, $what:literal) => {
        impl $name {
            #[doc = concat!("The ", $what, " of these faces. `ordinal` tells apart several ")]
            #[doc = concat!($what, "s of the same faces, in an order the creating feature defines.")]
            pub fn new(mut faces: Vec<TopoName>, ordinal: Option<u32>) -> Result<Self, NameError> {
                faces.sort();
                faces.dedup();
                if faces.is_empty() {
                    return Err(NameError::new(0, concat!("an ", $what, " name needs a face")));
                }
                Ok(Self { faces, ordinal })
            }

            /// The faces, sorted.
            pub fn faces(&self) -> &[TopoName] {
                &self.faces
            }

            /// The ordinal, if the faces alone are not enough.
            pub fn ordinal(&self) -> Option<u32> {
                self.ordinal
            }
        }
    };
}
face_set!(EdgeName, "edge");
face_set!(VertexName, "vertex");

fn write_faces(f: &mut fmt::Formatter<'_>, faces: &[TopoName]) -> fmt::Result {
    for (i, face) in faces.iter().enumerate() {
        if i > 0 {
            f.write_str("|")?;
        }
        write!(f, "{face}")?;
    }
    Ok(())
}

impl fmt::Display for TopoName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.feature, self.role)?;
        for (i, source) in self.sources.iter().enumerate() {
            f.write_str(if i == 0 { "/" } else { "," })?;
            match source {
                Source::SketchEntity(id) => write!(f, "{id}")?,
                Source::Index(n) => write!(f, "#{n}")?,
                Source::Face(face) => write!(f, "[{face}]")?,
                Source::Edge(edge) => write!(f, "{edge}")?,
            }
        }
        match &self.piece {
            None => Ok(()),
            Some(Piece::Ordinal(n)) => write!(f, "~{n}"),
            Some(Piece::Neighbours(faces)) => {
                f.write_str("~[")?;
                write_faces(f, faces)?;
                f.write_str("]")
            }
        }
    }
}

impl fmt::Display for EdgeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(")?;
        write_faces(f, &self.faces)?;
        f.write_str(")")?;
        self.ordinal.map_or(Ok(()), |n| write!(f, "#{n}"))
    }
}

impl fmt::Display for VertexName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<")?;
        write_faces(f, &self.faces)?;
        f.write_str(">")?;
        self.ordinal.map_or(Ok(()), |n| write!(f, "#{n}"))
    }
}

/// Why text is not a name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} (at column {})", pos + 1)]
pub struct NameError {
    /// Byte offset of the problem.
    pub pos: usize,
    /// What is wrong.
    pub message: String,
}

impl NameError {
    fn new(pos: usize, message: impl Into<String>) -> Self {
        Self {
            pos,
            message: message.into(),
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.pos += 1;
        }
        found
    }

    fn expect(&mut self, byte: u8) -> Result<(), NameError> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(NameError::new(
                self.pos,
                format!("expected `{}`", byte as char),
            ))
        }
    }

    /// The longest run of bytes for which `keep` holds.
    fn word(&mut self, keep: impl Fn(u8) -> bool) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(&keep) {
            self.pos += 1;
        }
        &self.text[start..self.pos]
    }

    fn number(&mut self) -> Result<u32, NameError> {
        let start = self.pos;
        let digits = self.word(|b| b.is_ascii_digit());
        // No leading zeros, so that every number has one spelling.
        if digits.is_empty() || (digits.len() > 1 && digits.starts_with('0')) {
            return Err(NameError::new(start, "expected a number"));
        }
        digits
            .parse()
            .map_err(|_| NameError::new(start, "the number is too large"))
    }

    fn ordinal(&mut self) -> Result<Option<u32>, NameError> {
        if self.eat(b'#') {
            self.number().map(Some)
        } else {
            Ok(None)
        }
    }

    fn id_word(&mut self) -> &'a str {
        self.word(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }

    fn faces(&mut self, close: u8, depth: usize) -> Result<Vec<TopoName>, NameError> {
        let mut faces = vec![self.face(depth)?];
        while self.eat(b'|') {
            faces.push(self.face(depth)?);
        }
        self.expect(close)?;
        Ok(faces)
    }

    fn edge(&mut self, depth: usize) -> Result<EdgeName, NameError> {
        self.expect(b'(')?;
        let faces = self.faces(b')', depth)?;
        EdgeName::new(faces, self.ordinal()?)
    }

    fn vertex(&mut self, depth: usize) -> Result<VertexName, NameError> {
        self.expect(b'<')?;
        let faces = self.faces(b'>', depth)?;
        VertexName::new(faces, self.ordinal()?)
    }

    fn source(&mut self, depth: usize) -> Result<Source, NameError> {
        let start = self.pos;
        match self.peek() {
            Some(b'#') => {
                self.pos += 1;
                self.number().map(Source::Index)
            }
            Some(b'[') => {
                self.pos += 1;
                let face = self.face(depth)?;
                self.expect(b']')?;
                Ok(Source::Face(Box::new(face)))
            }
            Some(b'(') => self.edge(depth).map(|edge| Source::Edge(Box::new(edge))),
            _ => {
                let word = self.id_word();
                EntityId::parse(word)
                    .map(Source::SketchEntity)
                    .map_err(|_| NameError::new(start, "expected a sketch entity, `#`, `[` or `(`"))
            }
        }
    }

    fn face(&mut self, depth: usize) -> Result<TopoName, NameError> {
        if depth >= MAX_DEPTH {
            return Err(NameError::new(self.pos, "the name is nested too deeply"));
        }
        let start = self.pos;
        let feature = FeatureId::parse(self.id_word())
            .map_err(|_| NameError::new(start, "expected a feature id"))?;
        self.expect(b'/')?;
        let start = self.pos;
        let role = self
            .word(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b':')
            .parse::<Role>()
            .map_err(|e| NameError::new(start, e.message))?;
        let mut sources = Vec::new();
        if self.eat(b'/') {
            sources.push(self.source(depth + 1)?);
            while self.eat(b',') {
                sources.push(self.source(depth + 1)?);
            }
        }
        let piece = if self.eat(b'~') {
            Some(if self.eat(b'[') {
                Piece::neighbours(self.faces(b']', depth + 1)?)
            } else {
                Piece::Ordinal(self.number()?)
            })
        } else {
            None
        };
        Ok(TopoName {
            feature,
            role,
            sources,
            piece,
        })
    }

    fn finish<T>(self, value: T) -> Result<T, NameError> {
        if self.pos == self.text.len() {
            Ok(value)
        } else {
            Err(NameError::new(self.pos, "unexpected text after the name"))
        }
    }
}

macro_rules! from_str {
    ($name:ident, $method:ident) => {
        impl FromStr for $name {
            type Err = NameError;
            fn from_str(text: &str) -> Result<Self, NameError> {
                let mut parser = Parser { text, pos: 0 };
                let value = parser.$method(0)?;
                parser.finish(value)
            }
        }
    };
}
from_str!(TopoName, face);
from_str!(EdgeName, edge);
from_str!(VertexName, vertex);
