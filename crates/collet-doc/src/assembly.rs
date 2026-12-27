//! The assembly document (ADR-0048 to ADR-0051): copies of parts and sub-assemblies, placed,
//! and the mates between them.
//!
//! On disk:
//!
//! ```text
//! assemblies/<name>/assembly.json         id, name, order of components and mates
//! assemblies/<name>/components/<id>.json  one file per component
//! assemblies/<name>/mates/<id>.json       one file per mate
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::{ComponentId, ConfigId, DocId, MateId, PatternId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::Object;

/// The kinds of [`Mate`] (ADR-0047).
pub const MATE_KINDS: [&str; 17] = [
    "coincident",
    "parallel",
    "perpendicular",
    "tangent",
    "concentric",
    "distance",
    "angle",
    "lock",
    "width",
    "symmetric",
    "hinge",
    "slot",
    "gear",
    "rack_pinion",
    "screw",
    "cam",
    "path",
];

/// The two alignments of a mate.
pub const ALIGNMENTS: [&str; 2] = ["aligned", "anti_aligned"];

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// Where a component sits: a rotation (unit quaternion `w, x, y, z`) about the origin, then a
/// translation in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pose {
    /// Translation.
    pub position: [f64; 3],
    /// Unit quaternion `w, x, y, z`.
    pub rotation: [f64; 4],
}

// Poses are checked to be finite before they get into a document.
impl Eq for Pose {}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

fn mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let ([aw, ax, ay, az], [bw, bx, by, bz]) = (a, b);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

fn conjugate(q: [f64; 4]) -> [f64; 4] {
    [q[0], -q[1], -q[2], -q[3]]
}

impl Pose {
    /// Refuses numbers that are not finite and rotations that are not of unit length.
    pub fn check(&self) -> Result<(), String> {
        if !self
            .position
            .iter()
            .chain(&self.rotation)
            .all(|v| v.is_finite())
        {
            return Err("a pose must hold finite numbers".to_owned());
        }
        let length = self.rotation.iter().map(|v| v * v).sum::<f64>().sqrt();
        if (length - 1.0).abs() > 1e-6 {
            return Err(format!(
                "the rotation must be a unit quaternion; its length is {length}"
            ));
        }
        Ok(())
    }

    /// The point `p` of the component, in the frame the pose is given in.
    pub fn point(&self, p: [f64; 3]) -> [f64; 3] {
        let q = self.rotation;
        let r = mul(mul(q, [0.0, p[0], p[1], p[2]]), conjugate(q));
        [
            r[1] + self.position[0],
            r[2] + self.position[1],
            r[3] + self.position[2],
        ]
    }

    /// The pose of something placed by `inner` inside a component placed by `self`.
    pub fn then_inside(&self, inner: &Pose) -> Pose {
        Pose {
            position: self.point(inner.position),
            rotation: mul(self.rotation, inner.rotation),
        }
    }

    /// The pose of `other` in the frame of `self`.
    pub fn relative(&self, other: &Pose) -> Pose {
        let back = conjugate(self.rotation);
        let d = [
            other.position[0] - self.position[0],
            other.position[1] - self.position[1],
            other.position[2] - self.position[2],
        ];
        let turn = Pose {
            position: [0.0; 3],
            rotation: back,
        };
        Pose {
            position: turn.point(d),
            rotation: mul(back, other.rotation),
        }
    }
}

/// What a component is a copy of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentSource {
    /// The file, relative to the folder of the assembly, with `/`; `None` for a document of
    /// the assembly's own project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Which document of that file.
    #[schemars(with = "String")]
    pub document: DocId,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// What the source looked like when the assembly was last saved (ADR-0051).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    /// SHA-256 of the model files.
    pub content: String,
    /// The newest history entry of the source, if it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// One copy of a part or sub-assembly in an assembly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Component {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: ComponentId,
    /// The label in the tree, such as `bracket<1>`.
    pub name: String,
    /// What it is a copy of.
    pub source: ComponentSource,
    /// The configuration of the source; `None` is Default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub configuration: Option<ConfigId>,
    /// A fixed component does not move.
    #[serde(default)]
    pub fixed: bool,
    /// A suppressed component is left out, and so are its mates.
    #[serde(default)]
    pub suppressed: bool,
    /// A hidden component is not drawn; its mates still hold.
    #[serde(default)]
    pub hidden: bool,
    /// A flexible sub-assembly: its components move under the parent's mates (ADR-0050).
    #[serde(default, skip_serializing_if = "is_false")]
    pub flexible: bool,
    /// Where it sits.
    pub pose: Pose,
    /// The inner poses of a flexible instance, by the id (or `/`-joined ids) of the
    /// components inside it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inner: BTreeMap<String, Pose>,
    /// What the source looked like at the last save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    /// Set on a copy made by a pattern; its pose and source follow the seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<PatternCopy>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// One side of a mate: the geometry of one copy of a part (ADR-0049). Exactly one of
/// `face`, `edge`, `vertex`, `datum` and `feature` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Element {
    /// The chain of component ids from the assembly down to the part; empty for a datum of the
    /// assembly itself.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub component: Vec<ComponentId>,
    /// A face name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Value>,
    /// An edge name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<Value>,
    /// A vertex name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertex: Option<Value>,
    /// `XY`, `XZ`, `YZ` or `origin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<String>,
    /// A reference plane, axis or point feature of the part, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// The body a face, edge or vertex was picked on (ADR-0022).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Mate {
    /// Every element the mate names: `a`, `b` and the further ones.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        [&self.a, &self.b].into_iter().chain(&self.more)
    }
}

/// A relation between the geometry of components.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mate {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: MateId,
    /// The label in the tree, such as `Concentric1`.
    pub name: String,
    /// One of [`MATE_KINDS`].
    pub kind: String,
    /// The first element.
    pub a: Element,
    /// The second element.
    pub b: Element,
    /// Further elements of the kinds that join more than two things: the other wall of the
    /// groove and the other face of the tab (`width`), the plane of symmetry (`symmetric`),
    /// the two faces in contact and then the two limit faces (`hinge`), the other end of the
    /// slot (`slot`), the further edges of the outline (`cam`, `path`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<Element>,
    /// One of [`ALIGNMENTS`]; kept so that a solve never flips a part by chance.
    pub alignment: String,
    /// The distance or angle, as an expression with a unit; for a `slot`, where the pin sits
    /// in percent of the slot; for a `gear`, the turns of `b` for one turn of `a`; for a
    /// `rack_pinion`, the pinion's pitch diameter; for a `screw`, the travel per turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The smallest distance or angle of a limit mate, or the start of a hinge's swing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<String>,
    /// The largest, given with `min`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<String>,
    /// For a lock mate, the pose of `b` in the frame of `a` when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Pose>,
    /// A suppressed mate does not hold.
    #[serde(default)]
    pub suppressed: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

pub use pattern::{Center, LinearStep, Pattern, PatternCopy, PatternShape};

mod pattern;

/// One step of an exploded view: components drawn away from where they sit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExplodeStep {
    /// The components it moves.
    #[schemars(with = "Vec<String>")]
    pub components: Vec<ComponentId>,
    /// How far, in the assembly, in millimetres.
    pub offset: [f64; 3],
}

// Offsets are checked to be finite before they get into a document.
impl Eq for ExplodeStep {}

/// An assembly document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembly {
    /// Stable identity.
    pub id: DocId,
    /// The label in the project tree.
    pub name: String,
    /// The assembly's folder inside the project, such as `assemblies/gearbox`.
    pub path: String,
    /// The components, in tree order.
    pub components: Vec<Arc<Component>>,
    /// The mates, in the order they are solved.
    pub mates: Vec<Arc<Mate>>,
    /// The component patterns and mirrors, in tree order.
    pub patterns: Vec<Arc<Pattern>>,
    /// The exploded view, in the order its steps play.
    pub explode: Vec<ExplodeStep>,
    /// Keys of `assembly.json` this version does not know.
    pub extra: Object,
    /// Keys of this assembly's entry in `project.json` this version does not know.
    pub manifest_extra: Object,
}

impl Assembly {
    /// An empty assembly with a fresh id.
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: DocId::mint(),
            name: name.into(),
            path: path.into(),
            components: Vec::new(),
            mates: Vec::new(),
            patterns: Vec::new(),
            explode: Vec::new(),
            extra: Object::new(),
            manifest_extra: Object::new(),
        }
    }

    /// The component with this id.
    pub fn component(&self, id: &ComponentId) -> Option<&Arc<Component>> {
        self.components.iter().find(|c| &c.id == id)
    }

    /// The pattern with this id.
    pub fn pattern(&self, id: &PatternId) -> Option<&Arc<Pattern>> {
        self.patterns.iter().find(|p| &p.id == id)
    }

    /// Puts every pattern copy where its seed and pattern say, as a copy of what the seed is.
    pub fn follow_patterns(&mut self) {
        for i in 0..self.components.len() {
            let Some(copy) = &self.components[i].pattern else {
                continue;
            };
            let (Some(pattern), Some(seed)) =
                (self.pattern(&copy.pattern), self.component(&copy.seed))
            else {
                continue;
            };
            let mut next = Component::clone(&self.components[i]);
            next.pose = pattern.copy_pose(&copy.seed, &seed.pose, copy.index);
            next.source = seed.source.clone();
            next.configuration = seed.configuration.clone();
            next.flexible = seed.flexible;
            next.inner = seed.inner.clone();
            next.seen = seed.seen.clone();
            next.fixed = true;
            if *self.components[i] != next {
                self.components[i] = Arc::new(next);
            }
        }
    }

    /// How far the exploded view draws `component` from where it sits.
    pub fn explode_offset(&self, component: &ComponentId) -> [f64; 3] {
        self.explode
            .iter()
            .filter(|s| s.components.contains(component))
            .fold([0.0; 3], |sum, s| [0, 1, 2].map(|k| sum[k] + s.offset[k]))
    }

    /// The mate with this id.
    pub fn mate(&self, id: &MateId) -> Option<&Arc<Mate>> {
        self.mates.iter().find(|m| &m.id == id)
    }

    /// True if the mate cannot hold because it, or a component it joins, is suppressed.
    pub fn mate_suspended(&self, mate: &Mate) -> bool {
        mate.suppressed
            || mate.elements().any(|side| {
                side.component
                    .first()
                    .is_some_and(|id| self.component(id).is_none_or(|c| c.suppressed))
            })
    }
}
