//! Sketch tools: trim, extend, offset, mirror, fillet, slot and polygon.
//!
//! Each tool is a pure function from a [`Sketch`] (entities, constraints, dimensions) and its
//! inputs to an [`Edited`] sketch that says what was added, changed and removed. New ids come
//! from the [`IdSource`] passed in, so a replayed command mints the same ones.
//!
//! The tools work on the positions they are given. Pass solved positions (the commands solve
//! the sketch first), or the result will not line up with what is drawn.
//!
//! **Ids survive.** Faces swept from an entity are named after its id (HANDOFF section 3), so
//! a tool that shortens, lengthens or rounds an entity keeps its id. The rules:
//!
//! - Trim: an entity that keeps one piece keeps its id. An entity cut in two keeps its id on
//!   the piece nearer its start; the far piece gets a new id. A circle trimmed between two
//!   crossings becomes an arc with the circle's id. An entity with no crossing goes.
//! - Extend and fillet: the lines keep their ids.
//! - Offset, mirror, slot, polygon: everything they make is new.
//!
//! **Relations follow.** A relation on an end that is cut off goes; a relation that the new
//! length would break (the length dimension, `equal` between lines, `midpoint`) goes; the
//! rest stay. The new ends get `coincident` (at the end of another entity) or `on` relations
//! with the entities that cut them. Every tool's output solves without moving anything:
//! the tests check it.

mod cross;
mod fillet;
mod geom;
mod mirror;
mod offset;
mod offset_curve;
mod shapes;
mod trim;
mod trim_curve;

pub use fillet::fillet;
pub use mirror::mirror;
pub use offset::{offset, offset_paths};
pub(crate) use offset_curve::offset_points;
pub use shapes::{arc_slot, center_slot, polygon, slot};
pub use trim::{extend, trim};

use collet_core::{ConstraintId, EntityId, IdSource};

use crate::constraint::{Constraint, Ref, Rule, Which};
use crate::entity::{Entity, Follows, Geom, P2};

/// Two positions closer than this (millimetres) are the same point.
pub const TOLERANCE: f64 = 1e-6;

/// A sketch's three lists, as a definition stores them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sketch {
    /// The entities.
    pub entities: Vec<Entity>,
    /// The geometric constraints.
    pub constraints: Vec<Constraint>,
    /// The driving dimensions.
    pub dimensions: Vec<Constraint>,
}

impl Sketch {
    /// The entity `id`.
    pub fn entity(&self, id: &EntityId) -> Option<&Entity> {
        self.entities.iter().find(|e| &e.id == id)
    }
}

/// A length or angle a tool writes into a dimension: its value for the geometry and the
/// expression the dimension keeps (`"wall"`, `"3 mm"`), so that a parameter keeps driving it.
#[derive(Debug, Clone, PartialEq)]
pub struct Amount {
    /// The value: millimetres, or radians for an angle.
    pub value: f64,
    /// The expression written into the dimension.
    pub text: String,
}

impl Amount {
    /// A plain length in millimetres, written with its unit.
    pub fn mm(value: f64) -> Amount {
        Amount {
            value,
            text: format!("{value} mm"),
        }
    }
}

/// What a tool did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edited {
    /// The sketch after the edit.
    pub sketch: Sketch,
    /// Ids of new entities, constraints and dimensions, in the order made.
    pub added: Vec<String>,
    /// Ids of entities whose geometry changed and of constraints that now refer to something
    /// else.
    pub changed: Vec<String>,
    /// Ids of everything removed.
    pub removed: Vec<String>,
    /// What the user should know: relations dropped because the edit broke them, relations
    /// the solver cannot express.
    pub notes: Vec<String>,
}

/// Why a tool cannot do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ToolError(pub String);

pub(crate) fn fail<T>(message: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError(message.into()))
}

/// A sketch being edited, with the bookkeeping of what changed.
pub(crate) struct Work<'a> {
    pub sketch: Sketch,
    ids: &'a mut dyn IdSource,
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
    notes: Vec<String>,
}

impl<'a> Work<'a> {
    pub fn new(sketch: &Sketch, ids: &'a mut dyn IdSource) -> Self {
        Work {
            sketch: sketch.clone(),
            ids,
            added: Vec::new(),
            changed: Vec::new(),
            removed: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn finish(self) -> Edited {
        Edited {
            sketch: self.sketch,
            added: self.added,
            changed: self.changed,
            removed: self.removed,
            notes: self.notes,
        }
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    /// The geometry of entity `id`.
    pub fn geom(&self, id: &EntityId) -> Result<Geom, ToolError> {
        match self.sketch.entity(id) {
            Some(e) => Ok(e.geom.clone()),
            None => fail(format!("there is no entity `{id}` in the sketch")),
        }
    }

    pub fn add_entity(&mut self, geom: Geom, construction: bool) -> Result<EntityId, ToolError> {
        let id = EntityId::mint_from(self.ids).map_err(|e| ToolError(e.to_string()))?;
        self.sketch.entities.push(Entity {
            id: id.clone(),
            geom,
            construction,
            reference: None,
            follows: None,
        });
        self.added.push(id.to_string());
        Ok(id)
    }

    pub fn set_geom(&mut self, id: &EntityId, geom: Geom) {
        if let Some(e) = self.sketch.entities.iter_mut().find(|e| &e.id == id) {
            e.geom = geom;
            self.mark_changed(id.to_string());
        }
    }

    pub fn mark_changed(&mut self, id: String) {
        if !self.changed.contains(&id) && !self.added.contains(&id) {
            self.changed.push(id);
        }
    }

    fn new_constraint(&mut self, rule: Rule, of: Vec<Ref>) -> Result<Constraint, ToolError> {
        let id = ConstraintId::mint_from(self.ids).map_err(|e| ToolError(e.to_string()))?;
        self.added.push(id.to_string());
        Ok(Constraint {
            id,
            rule,
            of,
            at: None,
            along: None,
            value: None,
            driven: false,
            place: None,
            name: None,
        })
    }

    /// Adds a geometric relation.
    pub fn relate(&mut self, rule: Rule, of: Vec<Ref>) -> Result<(), ToolError> {
        let c = self.new_constraint(rule, of)?;
        self.sketch.constraints.push(c);
        Ok(())
    }

    /// Adds a driving dimension.
    pub fn dimension(&mut self, rule: Rule, of: Vec<Ref>, value: &str) -> Result<(), ToolError> {
        let mut c = self.new_constraint(rule, of)?;
        c.value = Some(value.to_owned());
        // A new dimension gets the first `D<n>` nothing else in the sketch is called.
        let taken: Vec<String> = self
            .sketch
            .dimensions
            .iter()
            .enumerate()
            .map(|(i, d)| d.name.clone().unwrap_or_else(|| format!("D{}", i + 1)))
            .collect();
        c.name = (1..)
            .map(|n| format!("D{n}"))
            .find(|name| !taken.contains(name));
        self.sketch.dimensions.push(c);
        Ok(())
    }

    /// Makes `copy` the offset of `of`, `distance` to its left.
    pub fn follow(&mut self, copy: &EntityId, of: &EntityId, distance: f64) {
        if let Some(e) = self.sketch.entities.iter_mut().find(|e| &e.id == copy) {
            e.follows = Some(Follows {
                of: of.clone(),
                distance,
            });
        }
    }

    /// Makes an offset curve that is about to be edited an ordinary spline: it stops
    /// following its source, and its distance dimension goes.
    pub fn unlink(&mut self, id: &EntityId) {
        let Some(e) = self.sketch.entities.iter_mut().find(|e| &e.id == id) else {
            return;
        };
        if e.follows.take().is_none() {
            return;
        }
        self.mark_changed(id.to_string());
        self.drop_where("the offset no longer follows its source", |c| {
            c.rule == Rule::Distance && c.of == [Ref::Entity(id.clone())]
        });
        self.note(format!(
            "`{id}` no longer follows the curve it was offset from"
        ));
    }

    /// Removes the constraints and dimensions `drop` picks, with a note for each kind of
    /// dimension or relation the user may miss.
    pub fn drop_where(&mut self, why: &str, drop: impl Fn(&Constraint) -> bool) {
        let mut gone = Vec::new();
        for list in [&mut self.sketch.constraints, &mut self.sketch.dimensions] {
            list.retain(|c| {
                let goes = drop(c);
                if goes {
                    gone.push(c.id.to_string());
                }
                !goes
            });
        }
        if !gone.is_empty() && !why.is_empty() {
            self.notes
                .push(format!("removed {} ({why})", gone.join(", ")));
        }
        self.removed.extend(gone);
    }

    /// Rewrites references for which `map` returns a replacement; marks those constraints
    /// changed.
    pub fn repoint(&mut self, map: impl Fn(&Ref) -> Option<Ref>) {
        let mut touched = Vec::new();
        for list in [&mut self.sketch.constraints, &mut self.sketch.dimensions] {
            for c in list.iter_mut() {
                let mut hit = false;
                for r in c.of.iter_mut() {
                    if let Some(new) = map(r) {
                        *r = new;
                        hit = true;
                    }
                }
                if hit {
                    touched.push(c.id.to_string());
                }
            }
        }
        for id in touched {
            self.mark_changed(id);
        }
    }

    /// Removes entity `id` and everything that refers to it.
    pub fn remove_entity(&mut self, id: &EntityId) {
        self.sketch.entities.retain(|e| &e.id != id);
        self.removed.push(id.to_string());
        self.drop_where("", |c| c.of.iter().any(|r| r.entity() == Some(id)));
    }

    /// Joins the end `end` of an entity to `other`, which passes through `at`: `coincident`
    /// with an end of `other` that is there, otherwise `on` it. An existing `on` that put
    /// that end of `other` on the edited entity is now implied and goes.
    pub fn join(&mut self, end: Ref, other: &EntityId, at: P2) -> Result<(), ToolError> {
        let other_geom = self.geom(other)?;
        let near_end = geom::ends(&other_geom)
            .into_iter()
            .find(|(_, p)| geom::dist(*p, at) <= 1e3 * TOLERANCE)
            .map(|(which, _)| which);
        match near_end {
            Some(which) => {
                let theirs = Ref::Point(other.clone(), which);
                if let Some(mine) = end.entity().cloned() {
                    let implied = theirs.clone();
                    self.drop_where("", move |c| {
                        c.rule == Rule::On && c.of == [implied.clone(), Ref::Entity(mine.clone())]
                    });
                }
                self.relate(Rule::Coincident, vec![end, theirs])
            }
            None => self.relate(Rule::On, vec![end, Ref::Entity(other.clone())]),
        }
    }
}

/// True if `c` refers to entity `id` as a whole.
pub(crate) fn whole(c: &Constraint, id: &EntityId) -> bool {
    c.of.iter().any(|r| matches!(r, Ref::Entity(e) if e == id))
}

/// True if `c` refers to point `which` of entity `id`.
pub(crate) fn at_point(c: &Constraint, id: &EntityId, which: Which) -> bool {
    c.of.iter()
        .any(|r| matches!(r, Ref::Point(e, w) if e == id && *w == which))
}

/// True if a relation on a line depends on its length: the length dimension, `equal`
/// between lines, `midpoint`.
pub(crate) fn needs_length(c: &Constraint, id: &EntityId) -> bool {
    whole(c, id)
        && (c.rule == Rule::Equal
            || c.rule == Rule::Midpoint
            || (c.rule == Rule::Distance && c.of.len() == 1))
}
