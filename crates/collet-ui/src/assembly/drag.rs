//! The view on an assembly: picking, and moving components by hand. As SolidWorks does, the
//! left button drags a component as far as its mates allow and the right button turns it.

use collet_app_core::{Collisions, DisplayBody, Mechanism, Motion};
use collet_core::ComponentId;
use eframe::egui;
use glam::DVec3;
use serde_json::json;

use super::{copy_name, copy_path};
use crate::Model;
use crate::actions::Notice;
use crate::settings::Settings;
use crate::view3d::View3d;

/// Radians per point the pointer moves while turning a component.
const TURN: f64 = 0.01;

/// A component held by the pointer.
pub(super) struct Drag {
    mechanism: Mechanism,
    copy: Vec<ComponentId>,
    /// The held point in the copy's own coordinates.
    grabbed: [f64; 3],
    /// Where it was held, in the assembly: the drag moves in the plane through here that
    /// faces the viewer.
    held: DVec3,
    /// True for the right button.
    turning: bool,
    /// The last motion, to commit on release.
    motion: Motion,
    /// What the drag must not run into, when it stops at collisions.
    collisions: Option<Collisions>,
}

/// Where the ray from `origin` along `dir` first meets the triangles of `body`.
fn hit(body: &DisplayBody, origin: DVec3, dir: DVec3) -> Option<DVec3> {
    let point = |i: u32| {
        body.mesh
            .positions
            .get(i as usize)
            .map(|p| DVec3::from_array(*p))
    };
    body.mesh
        .triangles
        .iter()
        .filter_map(|t| {
            let (a, b, c) = (point(t[0])?, point(t[1])?, point(t[2])?);
            let (e1, e2) = (b - a, c - a);
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-12 {
                return None;
            }
            let s = origin - a;
            let u = s.dot(p) / det;
            let q = s.cross(e1);
            let v = dir.dot(q) / det;
            let along = e2.dot(q) / det;
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then_some(along)
        })
        .min_by(f64::total_cmp)
        .map(|along| origin + dir * along)
}

/// Draws the view of an assembly.
pub(crate) fn view(ui: &mut egui::Ui, model: &mut Model, view: &mut View3d, settings: Settings) {
    // Another program may have written a part while this window was in the background.
    let back = ui.input(|i| {
        let events = i.events.iter();
        events
            .into_iter()
            .any(|e| *e == egui::Event::WindowFocused(true))
    });
    if back {
        model.show_document();
    }
    let free = model.assembly.as_ref().is_some_and(|s| s.mate.is_none());
    let over = model.selection.hover.as_ref().map(|n| n.part.clone());
    // Over a component the buttons move it, not the view.
    view.hold = free && over.is_some();
    view.menus = false;
    view.face_menu = false;
    model.selection.additive = !free;
    let held_before = model.selection.hover.clone();
    let response = view.ui(ui, settings, &mut model.selection);
    if free {
        if response.secondary_clicked()
            && let Some(state) = &mut model.assembly
        {
            state.menu_on = model.selection.hover.clone();
        }
        response.context_menu(|ui| super::tree::view_menu(ui, model, view));
    }
    if !free {
        super::mate::follow_picks(model);
        return;
    }
    // A click picks the component too.
    if response.clicked() {
        let picked = model
            .selection
            .items
            .last()
            .and_then(|n| Model::component_of_copy(&n.part));
        if let Some(state) = &mut model.assembly {
            state.selected = picked;
            state.selected_mate = None;
        }
    }
    let left = response.drag_started_by(egui::PointerButton::Primary);
    let right = response.drag_started_by(egui::PointerButton::Secondary);
    if (left || right)
        && let Some(named) = held_before
        && let Some(press) = ui.input(|i| i.pointer.press_origin())
    {
        start(model, view, &response, &named.part, press, right);
    }
    let dragging = model.assembly.as_ref().is_some_and(|s| s.drag.is_some());
    if !dragging {
        return;
    }
    if response.dragged() {
        follow(model, view, &response);
    }
    if response.drag_stopped() {
        release(model);
    }
}

fn start(
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    part: &str,
    press: egui::Pos2,
    turning: bool,
) {
    let copy = copy_path(part);
    let (origin, dir) = view.ray_at(response.rect, press);
    let held = model.display.as_ref().and_then(|d| {
        d.bodies
            .iter()
            .filter(|b| !b.hidden && b.part == copy_name(&copy))
            .filter_map(|b| hit(b, origin, dir))
            .min_by(|a, b| a.distance(origin).total_cmp(&b.distance(origin)))
    });
    let Some(held) = held else {
        return;
    };
    if model.kernel_busy() || model.agent_holds().is_some() {
        model.notice = Some(Notice {
            text: "Still working on the last change. Try again in a moment.".to_owned(),
            error: true,
        });
        return;
    }
    let Some(doc) = model.assembly.as_ref().map(|s| s.doc.clone()) else {
        return;
    };
    let mechanism = model
        .session
        .as_mut()
        .and_then(|s| s.assembly_mechanism(&doc));
    let Some(mechanism) = mechanism else {
        return;
    };
    let Some(grabbed) = mechanism.grab(&copy, held.to_array()) else {
        return;
    };
    if !mechanism.movable(&copy) {
        model.notice = Some(Notice {
            text: "This component cannot move: it is fixed or fully mated.".to_owned(),
            error: false,
        });
        return;
    }
    let motion = mechanism.motion();
    let collisions = model
        .assembly
        .as_ref()
        .filter(|state| state.stop_at_collision)
        .map(|state| {
            let copies = state.display.state.instances.iter();
            let copies = copies
                .zip(&state.display.bodies)
                .map(|(i, bodies)| (i.path.clone(), bodies.as_slice()));
            Collisions::new(copies, &motion.copies)
        });
    if let Some(state) = &mut model.assembly {
        state.selected = copy.first().cloned();
        state.drag = Some(Drag {
            mechanism,
            copy,
            grabbed,
            held,
            turning,
            motion,
            collisions,
        });
    }
}

fn follow(model: &mut Model, view: &View3d, response: &egui::Response) {
    let Some(state) = &mut model.assembly else {
        return;
    };
    let Some(drag) = &mut state.drag else {
        return;
    };
    let mut stopped = None;
    let motion = if drag.turning {
        let delta = response.drag_delta();
        if delta == egui::Vec2::ZERO {
            return;
        }
        let camera = view.camera();
        let mut motion = drag.motion.clone();
        for (axis, angle) in [
            (camera.up(), f64::from(delta.x) * TURN),
            (camera.right(), f64::from(delta.y) * TURN),
        ] {
            if angle == 0.0 {
                continue;
            }
            let (copy, grabbed, axis) = (&drag.copy, drag.grabbed, axis.to_array());
            motion = match &drag.collisions {
                None => drag.mechanism.turn(copy, grabbed, axis, angle),
                Some(collisions) => {
                    let length = angle.abs() * collisions.size(copy);
                    let done = collisions.guard(&mut drag.mechanism, length, |m, from, to| {
                        m.turn(copy, grabbed, axis, angle * (to - from))
                    });
                    stopped = stopped.or(done.stopped);
                    done.motion
                }
            };
        }
        motion
    } else {
        let Some(pointer) = response.interact_pointer_pos() else {
            return;
        };
        let (origin, dir) = view.ray_at(response.rect, pointer);
        let normal = view.camera().forward();
        let across = dir.dot(normal);
        if across.abs() < 1e-9 {
            return;
        }
        let target = origin + dir * ((drag.held - origin).dot(normal) / across);
        let (copy, grabbed) = (&drag.copy, drag.grabbed);
        let held = drag.mechanism.at(copy, grabbed).map(DVec3::from_array);
        match (&drag.collisions, held) {
            (Some(collisions), Some(held)) => {
                let length = held.distance(target);
                let done = collisions.guard(&mut drag.mechanism, length, |m, _, to| {
                    m.drag(copy, grabbed, held.lerp(target, to).to_array())
                });
                stopped = done.stopped;
                done.motion
            }
            _ => drag.mechanism.drag(copy, grabbed, target.to_array()),
        }
    };
    state.moved = motion.copies.clone();
    drag.motion = motion;
    if let Some([a, b]) = stopped {
        let name = |path: &[ComponentId]| {
            let found = state
                .display
                .state
                .instances
                .iter()
                .find(|i| i.path == path);
            found.map_or_else(|| "a component".to_owned(), |i| i.name.clone())
        };
        model.notice = Some(Notice {
            text: format!("Stopped: {} meets {}.", name(&a), name(&b)),
            error: false,
        });
    }
    model.recompose();
}

fn release(model: &mut Model) {
    let Some(drag) = model.assembly.as_mut().and_then(|s| s.drag.take()) else {
        return;
    };
    if drag.motion.poses.is_empty() && drag.motion.inner.is_empty() {
        if let Some(state) = &mut model.assembly {
            state.moved.clear();
        }
        model.recompose();
        return;
    }
    // What is on screen stays until the command has run.
    model.assembly_command(
        "component.move",
        json!({"poses": drag.motion.poses, "inner": drag.motion.inner}),
    );
}
