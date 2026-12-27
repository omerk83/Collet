//! The hook between a session's assemblies and the mate solver (ADR-0047, ADR-0049): mate
//! names become shapes in part coordinates, the solver places the bodies, and the poses go
//! into the command that asked, so one command stays one undo step.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use collet_commands::{BusError, Snapshot};
use collet_core::{ComponentId, DocId, Expr, MateId, units::Dim};
use collet_doc::{Assembly, Element, Mate, Pose, parameter_values};
use collet_kernel_api::geom::{Transform, cross, dot, norm, sub, unit};
use collet_kernel_api::{Curve, Surface};
use collet_mate::{
    Alignment, Body, BodyState, Element as Side, Kind, MAX_PIECES, MateStatus, Piece, Problem,
    Shape, Solution, Swing, solve,
};
use collet_rebuild::PartState;
use serde_json::{Value, json};

use super::Session;
use super::assembly::{Loader, Source, pruned_part};
use super::shown::Bodies;
use crate::measure::Shape as Measured;
use crate::modeling::DisplayBody;

/// What became of a mate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MateOutcome {
    /// It holds.
    Satisfied,
    /// It holds and adds nothing to the mates before it.
    Redundant,
    /// It cannot hold together with the mates named.
    Conflicting(Vec<MateId>),
    /// The kind cannot join these shapes.
    Unsupported(String),
    /// Its geometry is lost; it waits for repair and is never moved to another face.
    Dangling(String),
    /// It, or a component it joins, is suppressed or missing.
    Suspended,
}

/// What solving an assembly gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Solved {
    /// Every mate of the assembly, in order.
    pub mates: Vec<(MateId, MateOutcome)>,
    /// The degrees of freedom left.
    pub dof: usize,
    /// The components that moved, and where to.
    pub poses: BTreeMap<ComponentId, Pose>,
    /// Components inside flexible sub-assemblies that moved.
    pub inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
    /// How free each component of the assembly is.
    pub states: BTreeMap<ComponentId, BodyState>,
}

/// What the solver is given for one assembly, and what is already known about its mates.
pub(super) struct Prepared {
    pub(super) built: Built,
    pub(super) assembly: Arc<Assembly>,
    /// Which of the problem's mates belongs to which mate of the assembly.
    pub(super) solved_mates: Vec<(usize, MateId)>,
    /// Mates that are not in the problem: suspended or dangling.
    pub(super) outcomes: BTreeMap<MateId, MateOutcome>,
}

/// Component poses, and the poses inside flexible sub-assemblies, that a solution moves.
pub(super) type Changes = (
    BTreeMap<ComponentId, Pose>,
    BTreeMap<ComponentId, BTreeMap<String, Pose>>,
);

/// The rigid motion of a pose.
pub fn transform_of(pose: &Pose) -> Transform {
    let [w, x, y, z] = pose.rotation;
    Transform {
        rotation: [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ],
        translation: pose.position,
    }
}

/// The pose of a rigid motion.
pub fn pose_of(t: &Transform) -> Pose {
    let r = &t.rotation;
    let trace = r[0][0] + r[1][1] + r[2][2];
    let mut q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            s / 4.0,
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [
            (r[2][1] - r[1][2]) / s,
            s / 4.0,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [
            (r[0][2] - r[2][0]) / s,
            (r[0][1] + r[1][0]) / s,
            s / 4.0,
            (r[1][2] + r[2][1]) / s,
        ]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [
            (r[1][0] - r[0][1]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            s / 4.0,
        ]
    };
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let sign = if q[0] < 0.0 { -1.0 } else { 1.0 };
    for v in &mut q {
        *v = *v * sign / length;
    }
    Pose {
        position: t.translation,
        rotation: q,
    }
}

/// A shape carried by a motion (from part coordinates into a body's).
fn moved(shape: Shape, t: &Transform) -> Shape {
    let p = |p| t.point(p);
    let d = |d| t.direction(d);
    match shape {
        Shape::Point { p: at } => Shape::Point { p: p(at) },
        Shape::Line { p: at, dir } => Shape::Line {
            p: p(at),
            dir: d(dir),
        },
        Shape::Plane { p: at, normal } => Shape::Plane {
            p: p(at),
            normal: d(normal),
        },
        Shape::Circle {
            center,
            axis,
            radius,
        } => Shape::Circle {
            center: p(center),
            axis: d(axis),
            radius,
        },
        Shape::Cylinder { p: at, dir, radius } => Shape::Cylinder {
            p: p(at),
            dir: d(dir),
            radius,
        },
        Shape::Sphere { center, radius } => Shape::Sphere {
            center: p(center),
            radius,
        },
    }
}

fn of_surface(surface: &Surface) -> Result<Shape, String> {
    Ok(match *surface {
        Surface::Plane { origin, normal } => Shape::Plane { p: origin, normal },
        Surface::Cylinder {
            origin,
            axis,
            radius,
        } => Shape::Cylinder {
            p: origin,
            dir: axis,
            radius,
        },
        Surface::Sphere { center, radius } => Shape::Sphere { center, radius },
        Surface::Cone { apex, axis, .. } => Shape::Line { p: apex, dir: axis },
        Surface::Torus { center, axis, .. } => Shape::Line {
            p: center,
            dir: axis,
        },
        Surface::Other => return Err("a freeform face cannot be mated".to_owned()),
    })
}

fn of_measured(shape: &Measured) -> Result<Shape, String> {
    Ok(match shape {
        Measured::Face { surface, .. } => of_surface(surface)?,
        Measured::Edge { curve, point, .. } => match *curve {
            Curve::Line { dir } => Shape::Line { p: *point, dir },
            Curve::Circle {
                center,
                axis,
                radius,
            } => Shape::Circle {
                center,
                axis,
                radius,
            },
            Curve::Other => return Err("a freeform edge cannot be mated".to_owned()),
        },
        Measured::Point(p) => Shape::Point { p: *p },
        Measured::Other => return Err("this cannot be mated".to_owned()),
    })
}

/// True if two shapes are the same plane, cylinder or line, so that either will do.
fn same_support(a: &Shape, b: &Shape) -> bool {
    const TINY: f64 = 1e-6;
    let sub = |u: [f64; 3], v: [f64; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let across = |u: [f64; 3], v: [f64; 3]| {
        let along = dot(u, v);
        dot(u, u) - along * along
    };
    match (a, b) {
        (Shape::Plane { p, normal }, Shape::Plane { p: q, normal: m }) => {
            dot(*normal, *m) > 1.0 - TINY && dot(sub(*q, *p), *normal).abs() < TINY
        }
        (
            Shape::Cylinder { p, dir, radius },
            Shape::Cylinder {
                p: q,
                dir: e,
                radius: s,
            },
        ) => {
            (radius - s).abs() < TINY
                && dot(*dir, *e).abs() > 1.0 - TINY
                && across(sub(*q, *p), *dir) < TINY
        }
        (Shape::Line { p, dir }, Shape::Line { p: q, dir: e }) => {
            dot(*dir, *e).abs() > 1.0 - TINY && across(sub(*q, *p), *dir) < TINY
        }
        _ => false,
    }
}

/// One leaf part: which body it moves with and where it sits in that body.
pub(super) struct Leaf {
    pub(super) body: usize,
    pub(super) local: Transform,
    source: Source,
    part: DocId,
    configuration: Option<collet_core::ConfigId>,
}

/// A body of the problem and the component it writes its pose back to.
struct Owner {
    /// The top component and, inside flexible sub-assemblies, the inner path.
    top: ComponentId,
    inner: Vec<ComponentId>,
    /// The body of the flexible sub-assembly this one is inside, if any.
    parent: Option<usize>,
}

/// The problem as it is built from an assembly.
pub(super) struct Built {
    pub(super) problem: Problem,
    /// Owner of body `i + 1`; body 0 is the assembly's own datums, fixed.
    owners: Vec<Owner>,
    pub(super) leaves: HashMap<Vec<ComponentId>, Leaf>,
    /// Mates of the assembly and of flexible sub-assemblies, with the path that precedes
    /// their component chains.
    inner_mates: Vec<(Vec<ComponentId>, Arc<Mate>)>,
}

impl Built {
    /// The poses that `solution` moved, as `component.move` takes them.
    pub(super) fn changes(&self, solution: &Solution) -> Changes {
        let (mut poses, mut inner) = (BTreeMap::new(), BTreeMap::new());
        for (i, owner) in self.owners.iter().enumerate() {
            let body = i + 1;
            if !solution.moved[body] {
                continue;
            }
            let world = pose_of(&solution.poses[body]);
            match owner.parent {
                None => {
                    poses.insert(owner.top.clone(), world);
                }
                Some(parent) => {
                    let frame = pose_of(&solution.poses[parent]);
                    let key = owner
                        .inner
                        .iter()
                        .map(ComponentId::as_str)
                        .collect::<Vec<_>>()
                        .join("/");
                    inner
                        .entry(owner.top.clone())
                        .or_insert_with(BTreeMap::new)
                        .insert(key, frame.relative(&world));
                }
            }
        }
        (poses, inner)
    }
}

/// Where the walk of a sub-assembly stands.
struct At<'a> {
    path: Vec<ComponentId>,
    /// World pose of the frame the components are placed in.
    frame: Pose,
    /// The body that frame belongs to, and whether its components get bodies of their own.
    body: Option<usize>,
    flexible: bool,
    overrides: &'a BTreeMap<String, Pose>,
    /// The pose of the frame within the body it belongs to (rigid sub-assemblies).
    local: Pose,
}

fn build(loader: &mut Loader, source: &Source, assembly: &Assembly) -> Built {
    let mut built = Built {
        problem: Problem {
            bodies: vec![Body {
                pose: Transform::IDENTITY,
                fixed: true,
            }],
            mates: Vec::new(),
        },
        owners: Vec::new(),
        leaves: HashMap::new(),
        inner_mates: Vec::new(),
    };
    let none = BTreeMap::new();
    let at = At {
        path: Vec::new(),
        frame: Pose::default(),
        body: None,
        flexible: true,
        overrides: &none,
        local: Pose::default(),
    };
    descend(loader, source, assembly, &at, &mut built, 0);
    built
}

fn descend(
    loader: &mut Loader,
    source: &Source,
    assembly: &Assembly,
    at: &At<'_>,
    built: &mut Built,
    depth: usize,
) {
    // A cycle is refused on insert; a hand-edited file must still not recurse for ever.
    if depth > 16 {
        return;
    }
    for component in &assembly.components {
        if component.suppressed {
            continue;
        }
        let Ok(inner) = loader.source(source, component) else {
            continue;
        };
        let mut path = at.path.clone();
        path.push(component.id.clone());
        let key: String = path
            .iter()
            .skip(1)
            .map(ComponentId::as_str)
            .collect::<Vec<_>>()
            .join("/");
        let pose = if at.path.is_empty() {
            component.pose
        } else {
            at.overrides.get(&key).copied().unwrap_or(component.pose)
        };
        let world = at.frame.then_inside(&pose);
        // Its own body, or part of the rigid body it is inside.
        let (body, local) = match at.body {
            Some(body) if !at.flexible => (body, at.local.then_inside(&pose)),
            _ => {
                let index = built.problem.bodies.len();
                let fixed_inside = at.body.is_some() && component.fixed;
                built.problem.bodies.push(Body {
                    pose: transform_of(&world),
                    fixed: at.body.is_none() && component.fixed,
                });
                if let (true, Some(parent)) = (fixed_inside, at.body) {
                    let whole = Side {
                        body: parent,
                        shape: Shape::Point { p: [0.0; 3] },
                    };
                    built.problem.mates.push(collet_mate::Mate {
                        kind: Kind::Lock(transform_of(&pose)),
                        a: whole,
                        b: Side {
                            body: index,
                            ..whole
                        },
                        alignment: Alignment::Aligned,
                    });
                }
                built.owners.push(Owner {
                    top: path[0].clone(),
                    inner: path[1..].to_vec(),
                    parent: at.body,
                });
                (index, Pose::default())
            }
        };
        let document = &component.source.document;
        if inner.project.part(document).is_some() {
            built.leaves.insert(
                path,
                Leaf {
                    body,
                    local: transform_of(&local),
                    source: inner.clone(),
                    part: document.clone(),
                    configuration: component.configuration.clone(),
                },
            );
            continue;
        }
        let Some(sub) = inner.project.assembly(document) else {
            continue;
        };
        let flexible = component.flexible && (at.body.is_none() || at.flexible);
        let overrides = if at.path.is_empty() {
            &component.inner
        } else {
            at.overrides
        };
        let next = At {
            path: path.clone(),
            frame: world,
            body: Some(body),
            flexible,
            overrides,
            local,
        };
        if flexible {
            built
                .inner_mates
                .extend(sub.mates.iter().map(|m| (path.clone(), Arc::clone(m))));
        }
        descend(loader, &inner, sub, &next, built, depth + 1);
    }
}

impl Session {
    /// The bodies of one part copy, looked up once per call.
    fn bodies_of(&mut self, leaf: &Leaf, cache: &mut HashMap<String, Bodies>) -> Bodies {
        let key = format!(
            "{}|{}|{:?}",
            leaf.source.key.display(),
            leaf.part,
            leaf.configuration
        );
        let made = cache.entry(key).or_insert_with(|| {
            self.shown_part(
                &leaf.source.project,
                &leaf.part,
                leaf.configuration.as_ref(),
            )
        });
        Arc::clone(made)
    }

    /// The shape of `element` of a mate, in its body's coordinates, or why there is none.
    fn shape_of(
        &mut self,
        built: &Built,
        prefix: &[ComponentId],
        element: &Element,
        cache: &mut HashMap<String, Bodies>,
    ) -> Result<Found, String> {
        let mut path = prefix.to_vec();
        path.extend(element.component.iter().cloned());
        if path.is_empty() {
            let datum = element.datum.as_deref().unwrap_or("origin");
            return Ok((0, datum_shape(datum)?, None));
        }
        let leaf = built
            .leaves
            .get(&path)
            .ok_or_else(|| "its component is not there".to_owned())?;
        if let Some(datum) = &element.datum {
            return Ok((leaf.body, moved(datum_shape(datum)?, &leaf.local), None));
        }
        if let Some(id) = &element.feature {
            // A reference feature has no mesh: the part has to be built.
            let mut snapshot = Snapshot::new(pruned_part(&leaf.source.project, &leaf.part));
            if let Some(configuration) = &leaf.configuration {
                snapshot
                    .active
                    .insert(leaf.part.clone(), configuration.clone());
            }
            let built = self.modeler.build_kept(snapshot);
            let shape = reference_shape(&built.1, &built.0, &leaf.part, id)?;
            return Ok((leaf.body, moved(shape, &leaf.local), None));
        }
        let bodies = self.bodies_of(leaf, cache);
        let (kind, wanted) = [
            ("face", &element.face),
            ("edge", &element.edge),
            ("vertex", &element.vertex),
        ]
        .into_iter()
        .find_map(|(k, v)| v.as_ref().map(|v| (k, v)))
        .ok_or_else(|| "it names no geometry".to_owned())?;
        let picked_body = |b: &DisplayBody| {
            element
                .body
                .as_ref()
                .is_none_or(|pick| pick == &json!({"feature": b.feature, "slot": b.slot}))
        };
        let mut found: Vec<Shape> = Vec::new();
        let mut stretches: Vec<Option<Piece>> = Vec::new();
        for body in bodies.iter().filter(|b| picked_body(b)) {
            let entities: Box<dyn Iterator<Item = &crate::modeling::Entity>> = match kind {
                "face" => Box::new(body.faces.iter()),
                "edge" => Box::new(body.edges.iter()),
                _ => Box::new(body.vertices.iter().map(|(e, _)| e)),
            };
            for entity in entities {
                if entity.reference.get(kind) == Some(wanted) {
                    found.push(of_measured(&entity.shape)?);
                    stretches.push(piece_of(&entity.shape));
                }
            }
        }
        let (first, rest) = found
            .split_first()
            .ok_or_else(|| format!("the {kind} is no longer in the part"))?;
        if !rest.iter().all(|other| same_support(first, other)) {
            return Err(format!("the {kind} was split into pieces that differ"));
        }
        // An edge in pieces has no one stretch.
        let piece = match stretches.as_slice() {
            [one] => one.map(|p| moved_piece(p, &leaf.local)),
            _ => None,
        };
        Ok((leaf.body, moved(*first, &leaf.local), piece))
    }

    /// The mates of `assembly` as `snapshot` has it, as the solver's problem.
    pub(super) fn problem_of(&mut self, snapshot: &Snapshot, assembly: &DocId) -> Option<Prepared> {
        let own = self.source_of(snapshot);
        let found = own.project.assembly(assembly)?.clone();
        let mut loader = self.loader_for(&own);
        let mut built = build(&mut loader, &own, &found);
        let mut cache = HashMap::new();
        let values = parameter_values(&own.project, None);
        let mut outcomes: BTreeMap<MateId, MateOutcome> = BTreeMap::new();
        // Which of the problem's mates belongs to which mate of the assembly.
        let mut solved_mates: Vec<(usize, MateId)> = Vec::new();
        let listed: Vec<(Vec<ComponentId>, Arc<Mate>, bool)> = found
            .mates
            .iter()
            .map(|m| (Vec::new(), Arc::clone(m), true))
            .chain(
                built
                    .inner_mates
                    .clone()
                    .into_iter()
                    .map(|(p, m)| (p, m, false)),
            )
            .collect();
        for (prefix, mate, own_mate) in listed {
            let missing = mate.elements().any(|side| {
                !side.component.is_empty() && {
                    let mut path = prefix.clone();
                    path.extend(side.component.iter().cloned());
                    !built.leaves.contains_key(&path)
                }
            });
            if mate.suppressed || missing {
                if own_mate {
                    outcomes.insert(mate.id.clone(), MateOutcome::Suspended);
                }
                continue;
            }
            let made = mate
                .elements()
                .map(|e| self.shape_of(&built, &prefix, e, &mut cache))
                .collect::<Result<Vec<_>, _>>()
                .and_then(|sides| solver_mate(&mate, &sides, &values, own.project.units));
            match made {
                Ok(made) => {
                    if own_mate {
                        solved_mates.push((built.problem.mates.len(), mate.id.clone()));
                    }
                    built.problem.mates.push(made);
                }
                Err(why) if own_mate => {
                    outcomes.insert(mate.id.clone(), MateOutcome::Dangling(why));
                }
                Err(_) => {}
            }
        }
        Some(Prepared {
            built,
            assembly: found,
            solved_mates,
            outcomes,
        })
    }

    /// Solves the mates of `assembly` as `snapshot` has it.
    fn solve_in(&mut self, snapshot: &Snapshot, assembly: &DocId) -> Option<Solved> {
        let Prepared {
            built,
            assembly: found,
            solved_mates,
            mut outcomes,
        } = self.problem_of(snapshot, assembly)?;
        let solution = solve(&built.problem);
        for (index, id) in &solved_mates {
            let outcome = match &solution.mates[*index] {
                MateStatus::Satisfied => MateOutcome::Satisfied,
                MateStatus::Redundant => MateOutcome::Redundant,
                MateStatus::Unsupported(why) => MateOutcome::Unsupported(why.clone()),
                MateStatus::Conflicting { with } => MateOutcome::Conflicting(
                    solved_mates
                        .iter()
                        .filter(|(i, _)| with.contains(i))
                        .map(|(_, id)| id.clone())
                        .collect(),
                ),
            };
            outcomes.insert(id.clone(), outcome);
        }
        let (poses, inner) = built.changes(&solution);
        let mut states = BTreeMap::new();
        for (i, owner) in built.owners.iter().enumerate() {
            if owner.parent.is_none() {
                states.insert(owner.top.clone(), solution.bodies[i + 1]);
            }
        }
        let out = Solved {
            mates: found
                .mates
                .iter()
                .map(|m| {
                    let outcome = outcomes.remove(&m.id).unwrap_or(MateOutcome::Suspended);
                    (m.id.clone(), outcome)
                })
                .collect(),
            dof: solution.dof,
            poses,
            inner,
            states,
        };
        Some(out)
    }

    /// Solves the working copy of `assembly`: what each mate does, the freedom left, and the
    /// components that are not where the mates put them.
    pub fn assembly_solve(&mut self, assembly: &DocId) -> Option<Solved> {
        let snapshot = self.bus.working().clone();
        self.solve_in(&snapshot, assembly)
    }

    /// For the commands that change what is solved: works out a new mate's signs, then where
    /// the components go, and adds both to the parameters. Parameters that already give
    /// `poses` are left alone (a replay, or a drag that solved itself).
    pub(super) fn solve_params(
        &mut self,
        command: &str,
        mut params: Value,
    ) -> Result<Value, BusError> {
        const SOLVED: [&str; 5] = [
            "mate.add",
            "mate.edit",
            "mate.suppress",
            "component.suppress",
            "component.replace",
        ];
        if !(SOLVED.contains(&command) || command == "component.move")
            || params.get("poses").is_some() && command != "component.move"
        {
            return Ok(params);
        }
        let Some(assembly) = params
            .get("assembly")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<DocId>().ok())
        else {
            return Ok(params);
        };
        if command == "mate.add" {
            params = self.with_signs(&assembly, params);
        }
        // A command that fails is left to say so itself.
        let Ok(next) = self.bus.preview(command, params.clone()) else {
            return Ok(params);
        };
        let Some(solved) = self.solve_in(&next, &assembly) else {
            return Ok(params);
        };
        let Some(object) = params.as_object_mut() else {
            return Ok(params);
        };
        if !solved.poses.is_empty() {
            // For a move, what the mates say wins over what was asked for.
            let mut poses = object.get("poses").cloned().unwrap_or_else(|| json!({}));
            for (id, pose) in &solved.poses {
                poses[id.as_str()] = json!(pose);
            }
            object.insert("poses".to_owned(), poses);
        }
        if !solved.inner.is_empty() {
            let mut inner = object.get("inner").cloned().unwrap_or_else(|| json!({}));
            for (top, poses) in &solved.inner {
                for (key, pose) in poses {
                    inner[top.as_str()][key.as_str()] = json!(pose);
                }
            }
            object.insert("inner".to_owned(), inner);
        }
        Ok(params)
    }

    /// The alignment, side and offset of a new mate that move the components least, for
    /// whatever the caller did not say.
    fn with_signs(&mut self, assembly: &DocId, mut params: Value) -> Value {
        // The mate as the command would record it, with what it leaves out filled in.
        let field = |key: &str| params.get(key).cloned();
        let element = |key: &str| -> Option<Element> { serde_json::from_value(field(key)?).ok() };
        let text = |key: &str| field(key).and_then(|v| v.as_str().map(str::to_owned));
        let (Some(a), Some(b), Some(kind)) = (element("a"), element("b"), text("kind")) else {
            return params;
        };
        let draft = Mate {
            id: MateId::mint(),
            name: String::new(),
            kind,
            a,
            b,
            more: field("more")
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
            alignment: "aligned".to_owned(),
            value: text("value"),
            min: text("min"),
            max: text("max"),
            offset: Some(Pose::default()),
            suppressed: false,
            extra: Default::default(),
        };
        let own = self.source_of(&self.bus.working().clone());
        let Some(found) = own.project.assembly(assembly).cloned() else {
            return params;
        };
        let mut loader = self.loader_for(&own);
        let built = build(&mut loader, &own, &found);
        let mut cache = HashMap::new();
        let Ok(sides) = draft
            .elements()
            .map(|e| self.shape_of(&built, &[], e, &mut cache))
            .collect::<Result<Vec<_>, _>>()
        else {
            return params;
        };
        let values = parameter_values(&own.project, None);
        let Ok(mate) = solver_mate(&draft, &sides, &values, own.project.units) else {
            return params;
        };
        let Some(nearest) = built.problem.nearest(&mate) else {
            return params;
        };
        let Some(object) = params.as_object_mut() else {
            return params;
        };
        let given = object.contains_key("alignment");
        if !given {
            let text = match nearest.alignment {
                Alignment::Aligned => "aligned",
                Alignment::Anti => "anti_aligned",
            };
            object.insert("alignment".to_owned(), json!(text));
        }
        if let (Kind::Distance(near), Kind::Distance(asked), Some(value)) =
            (nearest.kind, mate.kind, &draft.value)
            && !given
            && near.is_sign_negative()
            && asked > 0.0
        {
            object.insert("value".to_owned(), json!(format!("-({value})")));
        }
        // A range on the far side is the same range, negated and turned round.
        let turned = match (nearest.kind, mate.kind) {
            (Kind::DistanceRange { min: near, .. }, Kind::DistanceRange { min, .. }) => {
                !given && near != min
            }
            (
                Kind::Hinge {
                    swing: Some(near), ..
                },
                Kind::Hinge {
                    swing: Some(asked), ..
                },
            ) => near.min != asked.min,
            _ => false,
        };
        if let (true, Some(min), Some(max)) = (turned, &draft.min, &draft.max) {
            object.insert("min".to_owned(), json!(format!("-({max})")));
            object.insert("max".to_owned(), json!(format!("-({min})")));
        }
        if let Kind::Lock(offset) = nearest.kind
            && !object.contains_key("offset")
        {
            object.insert("offset".to_owned(), json!(pose_of(&offset)));
        }
        params
    }
}

fn datum_shape(datum: &str) -> Result<Shape, String> {
    let plane = |normal| Shape::Plane {
        p: [0.0; 3],
        normal,
    };
    Ok(match datum {
        "XY" => plane([0.0, 0.0, 1.0]),
        "XZ" => plane([0.0, -1.0, 0.0]),
        "YZ" => plane([1.0, 0.0, 0.0]),
        "origin" => Shape::Point { p: [0.0; 3] },
        other => return Err(format!("there is no datum `{other}`")),
    })
}

/// A reference plane, axis or point of a part.
fn reference_shape(
    states: &[PartState],
    snapshot: &Snapshot,
    part: &DocId,
    feature: &str,
) -> Result<Shape, String> {
    let lost = || "the reference feature is no longer in the part".to_owned();
    let id = feature.parse().map_err(|_| lost())?;
    let kind = snapshot
        .project
        .part(part)
        .and_then(|p| p.feature(&id))
        .map(|f| f.feature_type.as_str().to_owned())
        .ok_or_else(lost)?;
    let plane = states
        .iter()
        .find(|s| &s.part == part)
        .and_then(|s| s.features.iter().find(|f| f.id == id))
        .and_then(|f| f.sketch.as_ref())
        .map(|s| s.plane)
        .ok_or_else(lost)?;
    match kind.as_str() {
        "builtin/plane" => Ok(Shape::Plane {
            p: plane.origin,
            normal: plane.normal,
        }),
        "builtin/axis" => Ok(Shape::Line {
            p: plane.origin,
            dir: plane.normal,
        }),
        "builtin/point" => Ok(Shape::Point { p: plane.origin }),
        _ => Err("only reference planes, axes and points can be mated".to_owned()),
    }
}

/// What an element of a mate was found to be: its body, its shape in the body's coordinates
/// and, for an edge with ends, the stretch of it.
type Found = (usize, Shape, Option<Piece>);

/// The edge `shape` is, from one end to the other.
fn piece_of(shape: &Measured) -> Option<Piece> {
    let Measured::Edge {
        curve,
        length,
        point,
        ..
    } = *shape
    else {
        return None;
    };
    match curve {
        Curve::Line { dir } => {
            let dir = unit(dir)?;
            let end = |s: f64| [0, 1, 2].map(|k| point[k] + s * length / 2.0 * dir[k]);
            Some(Piece::Line {
                from: end(-1.0),
                to: end(1.0),
            })
        }
        Curve::Circle {
            center,
            axis,
            radius,
        } => {
            let axis = unit(axis)?;
            let sweep = (length / radius).min(std::f64::consts::TAU);
            let full = sweep > std::f64::consts::TAU - 1e-6;
            let mut arm = sub(point, center);
            if norm(arm) < radius / 2.0 {
                // No point on the edge: only a full circle is still known.
                if !full {
                    return None;
                }
                let helper = if axis[0].abs() < 0.6 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                arm = unit(cross(axis, helper))?.map(|x| x * radius);
            }
            // Turned back from the middle by half the sweep.
            let (s, c) = (-sweep / 2.0).sin_cos();
            let across = cross(axis, arm);
            let along = dot(axis, arm);
            let from = [0, 1, 2]
                .map(|k| center[k] + arm[k] * c + across[k] * s + axis[k] * along * (1.0 - c));
            Some(Piece::Arc {
                center,
                axis,
                from,
                sweep,
            })
        }
        Curve::Other => None,
    }
}

/// A piece carried by a motion.
fn moved_piece(piece: Piece, t: &Transform) -> Piece {
    match piece {
        Piece::Line { from, to } => Piece::Line {
            from: t.point(from),
            to: t.point(to),
        },
        Piece::Arc {
            center,
            axis,
            from,
            sweep,
        } => Piece::Arc {
            center: t.point(center),
            axis: t.direction(axis),
            from: t.point(from),
            sweep,
        },
    }
}

/// The solver's mate for `mate`, whose elements have the shapes `sides`, in order.
fn solver_mate(
    mate: &Mate,
    sides: &[Found],
    values: &collet_doc::ParameterValues,
    units: collet_doc::Units,
) -> Result<collet_mate::Mate, String> {
    let side = |i: usize| -> Result<Side, String> {
        sides
            .get(i)
            .map(|&(body, shape, _)| Side { body, shape })
            .ok_or_else(|| format!("a {} mate is missing an element", mate.kind))
    };
    let number = |text: &str, wanted: Dim, unit: f64| -> Result<f64, String> {
        let quantity = Expr::parse(text)
            .map_err(|e| e.to_string())?
            .eval(values)
            .map_err(|e| e.to_string())?;
        if quantity.dim == Dim::NONE {
            Ok(quantity.value * unit)
        } else if quantity.dim == wanted {
            Ok(quantity.value)
        } else {
            Err(format!("`{text}` has the wrong unit"))
        }
    };
    let measure = match mate.kind.as_str() {
        "angle" | "hinge" => (Dim::ANGLE, units.angle.scale()),
        _ => (Dim::LENGTH, units.length.scale()),
    };
    let value = |text: &Option<String>| {
        number(
            text.as_deref().ok_or("the mate has no value")?,
            measure.0,
            measure.1,
        )
    };
    let limits = || -> Result<Option<(f64, f64)>, String> {
        Ok(match (&mate.min, &mate.max) {
            (None, None) => None,
            (min, max) => Some((value(min)?, value(max)?)),
        })
    };
    let kind = match mate.kind.as_str() {
        "coincident" => Kind::Coincident,
        "parallel" => Kind::Parallel,
        "perpendicular" => Kind::Perpendicular,
        "tangent" => Kind::Tangent,
        "concentric" => Kind::Concentric,
        "distance" => match limits()? {
            Some((min, max)) => Kind::DistanceRange { min, max },
            None => Kind::Distance(value(&mate.value)?),
        },
        "angle" => match limits()? {
            Some((min, max)) => Kind::AngleRange { min, max },
            None => Kind::Angle(value(&mate.value)?),
        },
        "lock" => Kind::Lock(transform_of(
            &mate.offset.ok_or("the lock mate has no offset")?,
        )),
        "width" => Kind::Width {
            a2: side(2)?.shape,
            b2: side(3).ok().map(|s| s.shape),
        },
        "symmetric" => Kind::Symmetric { plane: side(2)? },
        "hinge" => Kind::Hinge {
            face_a: side(2)?.shape,
            face_b: side(3)?.shape,
            swing: match limits()? {
                Some((min, max)) => Some(Swing {
                    from: side(4)?.shape,
                    to: side(5)?.shape,
                    min,
                    max,
                }),
                None => None,
            },
        },
        "slot" => Kind::Slot {
            end: side(2)?.shape,
            at: match &mate.value {
                Some(text) => Some(number(text, Dim::NONE, 1.0)? / 100.0),
                None => None,
            },
        },
        "gear" => Kind::Gear {
            ratio: number(
                mate.value.as_deref().ok_or("the mate has no value")?,
                Dim::NONE,
                1.0,
            )?,
        },
        "rack_pinion" => Kind::RackPinion {
            diameter: value(&mate.value)?,
        },
        "screw" => Kind::Screw {
            lead: value(&mate.value)?,
        },
        "cam" | "path" => {
            let mut pieces = [None; MAX_PIECES];
            // `b` and the further edges; the follower is first.
            for (i, found) in sides.iter().skip(1).enumerate() {
                let piece = found
                    .2
                    .ok_or("an outline is made of straight or round edges")?;
                *pieces.get_mut(i).ok_or("the outline has too many edges")? = Some(piece);
            }
            if mate.kind == "cam" {
                Kind::Cam { pieces }
            } else {
                Kind::Path { pieces }
            }
        }
        other => return Err(format!("`{other}` mates are not solved by this version")),
    };
    Ok(collet_mate::Mate {
        kind,
        a: side(0)?,
        b: side(1)?,
        alignment: if mate.alignment == "aligned" {
            Alignment::Aligned
        } else {
            Alignment::Anti
        },
    })
}
