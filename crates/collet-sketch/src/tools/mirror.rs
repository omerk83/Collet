//! Mirror.

use collet_core::{EntityId, IdSource};

use super::geom::{add, dot, scale, sub, unit};
use super::{Edited, Sketch, ToolError, Work, fail};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::{Geom, P2};

/// Copies `entities` mirrored in the line `about`. The copies get new ids and are held by
/// `symmetric` relations: both ends of a line; both ends of an arc, with `equal` radius;
/// the centre of a circle, with `equal` radius; a point. An arc's start becomes its copy's
/// end, because mirroring turns its direction round.
pub fn mirror(
    sketch: &Sketch,
    entities: &[EntityId],
    about: &EntityId,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    let Geom::Line { from: a, to: b } = work.geom(about)? else {
        return fail(format!("`{about}` is not a line; mirror in a line"));
    };
    if entities.is_empty() {
        return fail("name the entities to mirror");
    }
    if entities.contains(about) {
        return fail(format!(
            "`{about}` is the mirror line; it cannot also be mirrored"
        ));
    }
    let dir = unit(sub(b, a));
    let reflect = |p: P2| {
        let along = add(a, scale(dir, dot(sub(p, a), dir)));
        sub(scale(along, 2.0), p)
    };
    let axis = Ref::Entity(about.clone());
    for (i, id) in entities.iter().enumerate() {
        if entities[..i].contains(id) {
            return fail(format!("`{id}` is named twice"));
        }
        let original = work
            .sketch
            .entity(id)
            .cloned()
            .ok_or_else(|| ToolError(format!("there is no entity `{id}` in the sketch")))?;
        let (geom, equal) = match original.geom.clone() {
            Geom::Point { at } => (Geom::Point { at: reflect(at) }, false),
            // A mirrored letter is not a letter of the font.
            Geom::Text { .. } => return fail(format!("`{id}` is text, which cannot be mirrored")),
            Geom::Line { from, to } => (
                Geom::Line {
                    from: reflect(from),
                    to: reflect(to),
                },
                false,
            ),
            Geom::Arc { center, from, to } => (
                Geom::Arc {
                    center: reflect(center),
                    from: reflect(to),
                    to: reflect(from),
                },
                true,
            ),
            Geom::Circle { center, radius } => (
                Geom::Circle {
                    center: reflect(center),
                    radius,
                },
                true,
            ),
            Geom::Ellipse {
                center,
                major,
                minor,
                trim,
            } => (
                // Mirroring is affine, so the same parameters give the mirrored arc.
                Geom::Ellipse {
                    center: reflect(center),
                    major: reflect(major),
                    minor: reflect(minor),
                    trim,
                },
                false,
            ),
            Geom::Spline {
                points,
                closed,
                trim,
            } => (
                Geom::Spline {
                    points: points.into_iter().map(reflect).collect(),
                    closed,
                    trim,
                },
                false,
            ),
        };
        if original.geom.trimmed_ends().is_some() {
            work.note(format!(
                "the ends of the copy of `{id}` are not tied to the original's"
            ));
        }
        let copy = work.add_entity(geom, original.construction)?;
        let point = |e: &EntityId, w: Which| Ref::Point(e.clone(), w);
        let symmetric: Vec<(Ref, Ref)> = match &original.geom {
            Geom::Point { .. } | Geom::Text { .. } => {
                vec![(Ref::Entity(id.clone()), Ref::Entity(copy.clone()))]
            }
            Geom::Line { .. } => vec![
                (point(id, Which::Start), point(&copy, Which::Start)),
                (point(id, Which::End), point(&copy, Which::End)),
            ],
            Geom::Arc { .. } => vec![
                (point(id, Which::Start), point(&copy, Which::End)),
                (point(id, Which::End), point(&copy, Which::Start)),
            ],
            Geom::Circle { .. } => {
                vec![(point(id, Which::Center), point(&copy, Which::Center))]
            }
            Geom::Ellipse { .. } => [Which::Center, Which::Major, Which::Minor]
                .into_iter()
                .map(|w| (point(id, w), point(&copy, w)))
                .collect(),
            Geom::Spline { points, .. } => (1..=points.len() as u16)
                .map(|n| (point(id, Which::Fit(n)), point(&copy, Which::Fit(n))))
                .collect(),
        };
        for (mine, theirs) in symmetric {
            work.relate(Rule::Symmetric, vec![mine, theirs, axis.clone()])?;
        }
        if equal {
            work.relate(
                Rule::Equal,
                vec![Ref::Entity(id.clone()), Ref::Entity(copy.clone())],
            )?;
        }
    }
    Ok(work.finish())
}
