//! What a dimension holds on to, and its one text form.

use std::fmt;
use std::str::FromStr;

use collet_doc::{EdgeName, TopoName, VertexName};

use crate::side::Side;

/// Something on a view that a dimension can be attached to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Anchor {
    /// A line that is a model edge.
    Edge(EdgeName),
    /// A silhouette of a curved face.
    Outline {
        /// The face.
        face: TopoName,
        /// Which of its outlines.
        side: Side,
    },
    /// The centre line of a cylinder or cone, whether or not it is drawn.
    Axis(TopoName),
    /// A corner.
    Vertex(VertexName),
    /// The centre of a circular edge.
    Centre(EdgeName),
}

/// The text is not an anchor.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a drawing anchor: {0}")]
pub struct AnchorError(pub String);

// Text form: a word, a space, then the name. Names have no spaces.
impl fmt::Display for Anchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Anchor::Edge(name) => write!(f, "edge {name}"),
            Anchor::Outline { face, side } => {
                write!(f, "outline {face} ")?;
                match side {
                    Side::Flank([x, y, z]) => write!(f, "{x},{y},{z}"),
                    Side::Round => write!(f, "round"),
                    Side::Ring(true) => write!(f, "outer"),
                    Side::Ring(false) => write!(f, "inner"),
                }
            }
            Anchor::Axis(name) => write!(f, "axis {name}"),
            Anchor::Vertex(name) => write!(f, "vertex {name}"),
            Anchor::Centre(name) => write!(f, "centre {name}"),
        }
    }
}

impl FromStr for Anchor {
    type Err = AnchorError;

    fn from_str(text: &str) -> Result<Self, AnchorError> {
        let bad = || AnchorError(text.to_owned());
        let mut words = text.split(' ');
        let (Some(kind), Some(name)) = (words.next(), words.next()) else {
            return Err(bad());
        };
        let anchor = match kind {
            "edge" => Anchor::Edge(name.parse().map_err(|_| bad())?),
            "centre" => Anchor::Centre(name.parse().map_err(|_| bad())?),
            "vertex" => Anchor::Vertex(name.parse().map_err(|_| bad())?),
            "axis" => Anchor::Axis(name.parse().map_err(|_| bad())?),
            "outline" => {
                let side = match words.next() {
                    Some("round") => Side::Round,
                    Some("outer") => Side::Ring(true),
                    Some("inner") => Side::Ring(false),
                    Some(flank) => {
                        let numbers: Result<Vec<i16>, _> =
                            flank.split(',').map(str::parse).collect();
                        let numbers = numbers.map_err(|_| bad())?;
                        Side::Flank(numbers.try_into().map_err(|_| bad())?)
                    }
                    None => return Err(bad()),
                };
                Anchor::Outline {
                    face: name.parse().map_err(|_| bad())?,
                    side,
                }
            }
            _ => return Err(bad()),
        };
        if words.next().is_some() {
            return Err(bad());
        }
        Ok(anchor)
    }
}
