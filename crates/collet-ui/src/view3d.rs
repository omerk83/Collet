//! The 3D view panel.
//!
//! The picture comes from [`collet_viewport::Renderer`], which draws into a texture on the
//! same graphics device the interface uses; the panel shows that texture and turns mouse
//! input into camera moves according to the navigation preset.

use std::collections::HashMap;

use collet_app_core::{Delta, DisplayBody, Entity, Mesh};
use collet_viewport::navigation::{self, Pointer};
use collet_viewport::{
    BodyGeometry, Bounds, Button, Camera, Kind, Mark, Modifiers, Pick, Projection, Renderer,
    StandardView, Style,
};
use eframe::egui_wgpu::RenderState;
use eframe::{egui, wgpu};
use glam::{DVec2, DVec3};

use crate::Model;
use crate::Settings;
use crate::actions::Action;
use crate::icons;

pub mod datums;
pub mod filters;
mod light;
pub mod sketches;

pub use light::Light;

/// The feature type of a fillet and of a chamfer, as the menus of the view start them.
const FILLET: &str = "builtin/fillet";
const CHAMFER: &str = "builtin/chamfer";

/// What an entry of the menu of a right click does.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuDo {
    /// Sketch on the face that is selected.
    Sketch,
    /// Start a new feature of this type with the selection taken over.
    Feature(&'static str),
    /// Look at the model from a standard view.
    Look(StandardView),
    /// Fit the model to the view.
    Fit,
    /// While a property panel picks edges: select all the edges of the face.
    AllEdges,
}

/// An entry of the menu of a right click in the view.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    /// The words on it.
    pub label: &'static str,
    /// The key of its picture ([`icons::of`]).
    pub icon: &'static str,
    /// What it does.
    pub what: MenuDo,
    /// True if a separator comes before it.
    pub group: bool,
}

/// What the menu of a right click on a face or an edge offers, or the view menu for anything
/// else (empty space, a vertex). As SolidWorks orders them: the sketch first.
pub fn menu_for(over: Option<&Named>) -> Vec<MenuItem> {
    let item = |label, icon, what, group| MenuItem {
        label,
        icon,
        what,
        group,
    };
    match over.map(|named| named.kind) {
        Some(Kind::Face) => vec![
            item("Sketch", "sketch", MenuDo::Sketch, false),
            item("Fillet", "fillet", MenuDo::Feature(FILLET), false),
            item("Chamfer", "chamfer", MenuDo::Feature(CHAMFER), false),
        ],
        Some(Kind::Edge) => vec![
            item("Fillet", "fillet", MenuDo::Feature(FILLET), false),
            item("Chamfer", "chamfer", MenuDo::Feature(CHAMFER), false),
        ],
        _ => {
            let mut items: Vec<MenuItem> = StandardView::ALL
                .into_iter()
                .map(|view| item(view.name(), "generic", MenuDo::Look(view), false))
                .collect();
            items.push(item("Zoom to fit", "generic", MenuDo::Fit, true));
            items
        }
    }
}

/// What a menu in the view asked the window to do, for the window to do: the view cannot
/// change the model itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Sketch" on the selected face.
    Sketch,
    /// A new feature of this type, with the selected entities taken over.
    Feature(&'static str),
    /// While a property panel picks edges: all the edges of the face under the menu.
    AllEdges,
    /// A colour for the selected faces; `None` removes it.
    Appearance(Option<&'static str>),
}

impl Choice {
    /// Does what the choice asks, on the model the window shows.
    pub(crate) fn apply(self, model: &mut Model) {
        match self {
            Choice::Sketch => model.start_sketch(),
            Choice::Feature(type_name) => {
                model.start_create(type_name, &serde_json::Map::new());
            }
            // Taken by the view itself, which holds the selection.
            Choice::AllEdges => {}
            Choice::Appearance(colour) => {
                let faces = model
                    .selection
                    .items
                    .iter()
                    .filter(|n| n.kind == Kind::Face);
                let actions: Vec<Action> = faces
                    .map(|face| {
                        let mut params = serde_json::json!({"part": face.part, "face": face.name});
                        if let Some(colour) = colour {
                            params["color"] = colour.into();
                        }
                        Action::run("appearance.set", params)
                    })
                    .collect();
                model.pending.extend(actions);
            }
        }
    }
}

/// The triangles of the faces of `body` whose names start with `prefix`, or `None` if it
/// has none.
fn faces_of(body: &DisplayBody, prefix: &str) -> Option<Mesh> {
    let own: Vec<bool> = body
        .faces
        .iter()
        .map(|face| face.name.starts_with(prefix))
        .collect();
    let mut mesh = Mesh {
        positions: body.mesh.positions.clone(),
        ..Mesh::default()
    };
    for (triangle, face) in body.mesh.triangles.iter().zip(&body.mesh.triangle_face) {
        if own.get(face.0 as usize) == Some(&true) {
            mesh.triangles.push(*triangle);
            mesh.triangle_face.push(*face);
        }
    }
    (!mesh.triangles.is_empty()).then_some(mesh)
}

/// The tint of what a property panel previews (SolidWorks draws a preview in yellow), as
/// sRGB values from 0 to 1: on a light theme, and on a dark one. The one place these are
/// chosen.
pub const PREVIEW_TINT: [[f32; 3]; 2] = [[1.0, 0.84, 0.0], [1.0, 0.76, 0.05]];

/// The colour of a cosmetic weld bead.
const BEAD: egui::Color32 = egui::Color32::from_rgb(230, 126, 34);

/// The preview tint for a theme.
pub fn preview_tint(dark: bool) -> [f32; 3] {
    PREVIEW_TINT[usize::from(dark)]
}

/// The tint of material a preview adds and of material it removes (SolidWorks and Fusion
/// draw added material yellow and removed material red), as sRGB values from 0 to 1, on a
/// light theme and on a dark one. The one place these are chosen; WP1 of the tool-previews
/// plan.
pub const ADDED_TINT: [[f32; 3]; 2] = PREVIEW_TINT;
/// See [`ADDED_TINT`].
pub const REMOVED_TINT: [[f32; 3]; 2] = [[0.90, 0.12, 0.12], [1.0, 0.30, 0.28]];

/// A face, edge or vertex of a body, by its name: what a click in the view selects.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    /// The index of the body among the bodies shown.
    pub body: usize,
    /// The id of the body's part.
    pub part: String,
    /// What it is.
    pub kind: Kind,
    /// Its persistent name, as text.
    pub name: String,
    /// The selection that refers to it, as a feature definition stores it.
    pub reference: serde_json::Value,
}

/// What is under the pointer and what is selected in the view.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Selection {
    /// Under the pointer.
    pub hover: Option<Named>,
    /// Selected, in the order it was selected.
    pub items: Vec<Named>,
    /// True while a property panel collects picks: a click adds or removes without Ctrl,
    /// and a click on nothing changes nothing.
    pub additive: bool,
}

impl Selection {
    /// What is selected, as the agent's `selection` tool tells it: one object per face,
    /// edge or vertex, in the order they were selected.
    pub fn to_json(&self) -> Vec<serde_json::Value> {
        self.items
            .iter()
            .map(|item| {
                let kind = match item.kind {
                    Kind::Face => "face",
                    Kind::Edge => "edge",
                    Kind::Vertex => "vertex",
                };
                serde_json::json!({
                    "kind": kind,
                    "part": item.part,
                    "name": item.name,
                    "reference": item.reference,
                })
            })
            .collect()
    }
}

/// One body as the view keeps it: what the renderer was given, and the names.
struct Shown {
    part: String,
    /// The feature that added the body, and which of its bodies this is.
    feature: String,
    slot: u32,
    /// The faces a property panel previews (before a row of the tree lights any).
    previewed: Vec<u32>,
    geometry: BodyGeometry,
    /// What `geometry` was made of, to tell a body that is as it was.
    mesh: Mesh,
    faces: Vec<Entity>,
    edges: Vec<Entity>,
    vertices: Vec<(Entity, [f64; 3])>,
}

impl Shown {
    /// True if this was made from `body` as it is now.
    fn shows(&self, body: &DisplayBody) -> bool {
        self.mesh == body.mesh
            && self.geometry.colour == body.colour
            && self.geometry.face_colours == body.face_colours
            && self.vertices == body.vertices
            && self.edges == body.edges
            && self.faces == body.faces
    }

    fn entity(&self, kind: Kind, id: u32) -> Option<&Entity> {
        let entity = match kind {
            Kind::Face => self.faces.get(id as usize),
            Kind::Edge => self.edges.get(id as usize),
            Kind::Vertex => self.vertices.get(id as usize).map(|(entity, _)| entity),
        };
        // Something without a name cannot be referred to, so it cannot be selected.
        entity.filter(|entity| !entity.name.is_empty())
    }

    fn id(&self, kind: Kind, name: &str) -> Option<u32> {
        let position = match kind {
            Kind::Face => self.faces.iter().position(|e| e.name == name),
            Kind::Edge => self.edges.iter().position(|e| e.name == name),
            Kind::Vertex => self.vertices.iter().position(|(e, _)| e.name == name),
        };
        position.map(|i| i as u32)
    }
}

/// The section view: one plane through the model that cuts the near side away. Display only,
/// never part of the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Whether the section is shown.
    pub on: bool,
    /// 0 = XY (normal Z), 1 = XZ (normal Y), 2 = YZ (normal X).
    pub plane: usize,
    /// Distance of the plane from the origin, in millimetres.
    pub offset: f64,
    /// Keep the other side.
    pub flip: bool,
}

impl Default for Section {
    fn default() -> Self {
        Section {
            on: false,
            plane: 0,
            offset: 0.0,
            flip: false,
        }
    }
}

impl Section {
    /// The plane as the renderer takes it: unit normal and distance; what lies beyond is cut.
    fn plane(self) -> Option<([f32; 3], f32)> {
        if !self.on {
            return None;
        }
        let mut normal = [0.0_f32; 3];
        normal[[2, 1, 0][self.plane.min(2)]] = 1.0;
        let sign = if self.flip { -1.0 } else { 1.0 };
        Some((normal.map(|n| n * sign), self.offset as f32 * sign))
    }
}

/// The 3D view.
pub struct View3d {
    /// The section view, set from View > Section View.
    pub section: Section,
    gpu: Option<RenderState>,
    renderer: Option<Renderer>,
    texture: Option<(egui::TextureId, [u32; 2])>,
    camera: Camera,
    style: Style,
    bounds: Option<Bounds>,
    shown: Vec<Shown>,
    /// Fit the camera to the bodies when the size of the panel is known.
    fit: bool,
    /// The box around the sketches shown, which a fit takes in along with the bodies. Set
    /// by the sketch view while a fit is pending.
    pub(crate) sketch_bounds: Option<Bounds>,
    aspect: f64,
    /// True if a right click opens a menu. The window turns it off while a sketch is drawn
    /// or a property panel picks, where the clicks mean something else.
    pub menus: bool,
    /// True while the left and right buttons belong to something in the view (a component
    /// of an assembly), so that dragging them does not move the view.
    pub(crate) hold: bool,
    /// True while a property panel collects edges and a face may stand for all its edges:
    /// a right click on a face then offers "Select all its edges", and nothing else.
    pub face_menu: bool,
    /// The entries of the menu the last right click opened.
    menu: Vec<MenuItem>,
    /// The face that menu was opened on, while it is that of a panel.
    menu_target: Option<Named>,
    /// What the menu chose, until the window takes it.
    choice: Option<Choice>,
    /// Draw the preview tint faded: what is shown is the last preview that built.
    pub dim_preview: bool,
    /// The overlay as the model gave it, and the material a preview adds and removes.
    overlay_plain: Vec<BodyGeometry>,
    /// The faces the previewed feature made, drawn through.
    overlay_made: Vec<BodyGeometry>,
    delta: Option<Delta>,
    /// True on a dark theme; the tint of added and removed material follows it.
    dark: bool,
    /// What a row of the tree lights in the view, and whether it is only under the pointer.
    lit: Option<(Light, bool)>,
    /// The edges of the weld beads, as selections.
    beads: Vec<serde_json::Value>,
    /// True while a property panel previews something: it keeps the preview tint.
    previewing: bool,
    /// What the view says about the preview now: building, or why there is none.
    pub status: Option<PreviewStatus>,
    /// True while a failure's whole message is open (Show details).
    details: bool,
}

/// Where one document's view stands: each open document keeps its own (document tabs).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Standpoint {
    camera: Camera,
    section: Section,
    fit: bool,
}

impl Default for Standpoint {
    /// A document not looked at yet: its bodies are fitted into the view.
    fn default() -> Standpoint {
        Standpoint {
            camera: Camera::default(),
            section: Section::default(),
            fit: true,
        }
    }
}

/// What the view says about the preview of a property panel (WP3 of the tool-preview plan).
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewStatus {
    /// The preview is on its way: a typed value rests or the kernel is building.
    Building,
    /// There is no preview of the inputs as they stand; the last good one stays, dimmed.
    Failed {
        /// Why, as the build said it.
        message: String,
        /// The pick the failure is most likely about, which the message is drawn at.
        anchor: Option<Named>,
    },
}

impl View3d {
    /// A view drawing on `gpu`; without one the panel says so instead of drawing.
    pub fn new(gpu: Option<RenderState>) -> View3d {
        let renderer = gpu.as_ref().map(|gpu| Renderer::new(&gpu.device));
        View3d {
            section: Section::default(),
            gpu,
            renderer,
            texture: None,
            camera: Camera::default(),
            style: Style::default(),
            bounds: None,
            shown: Vec::new(),
            fit: false,
            sketch_bounds: None,
            aspect: 1.0,
            menus: true,
            hold: false,
            face_menu: false,
            menu: Vec::new(),
            menu_target: None,
            choice: None,
            dim_preview: false,
            overlay_plain: Vec::new(),
            overlay_made: Vec::new(),
            delta: None,
            dark: false,
            lit: None,
            beads: Vec::new(),
            previewing: false,
            status: None,
            details: false,
        }
    }

    /// Where the view stands now.
    pub(crate) fn standpoint(&self) -> Standpoint {
        Standpoint {
            camera: self.camera,
            section: self.section,
            fit: self.fit,
        }
    }

    /// Stands at `at`, and forgets what belonged to the document shown before (a menu, a
    /// lit row, a preview's message). The bodies are shown again by the caller, first.
    pub(crate) fn stand(&mut self, at: Standpoint) {
        self.camera = at.camera;
        self.section = at.section;
        self.fit = at.fit;
        self.menu.clear();
        self.menu_target = None;
        self.choice = None;
        self.lit = None;
        self.status = None;
        self.details = false;
    }

    /// Replaces the bodies shown. The first bodies shown are fitted into the view; later
    /// ones leave the camera alone, so that an edit does not make the picture jump.
    pub fn show(&mut self, bodies: &[DisplayBody]) {
        self.show_preview(bodies, None);
    }

    /// Like [`View3d::show`], with the faces that feature `previewed` made (their names
    /// start with its id) drawn as a preview.
    pub fn show_preview(&mut self, bodies: &[DisplayBody], previewed: Option<&str>) {
        self.previewing = previewed.is_some();
        let prefix = previewed.map(|id| format!("{id}/"));
        let made = |body: &DisplayBody| -> Vec<u32> {
            let Some(prefix) = &prefix else {
                return Vec::new();
            };
            let faces = body.faces.iter().zip(0..);
            faces
                .filter(|(face, _)| face.name.starts_with(prefix.as_str()))
                .map(|(_, number)| number)
                .collect()
        };
        // A hidden body is left out here: it is not drawn, and with no entry it cannot be
        // picked either.
        // Turning a body into geometry takes much longer than seeing that it is as it was,
        // and a drag in an assembly of hundreds of parts moves only a few of them.
        let mut old: HashMap<(String, String, u32), (usize, Shown)> =
            std::mem::take(&mut self.shown)
                .into_iter()
                .enumerate()
                .map(|(at, s)| ((s.part.clone(), s.feature.clone(), s.slot), (at, s)))
                .collect();
        let mut changed = Vec::new();
        for body in bodies.iter().filter(|body| !body.hidden) {
            let key = (body.part.clone(), body.feature.clone(), body.slot);
            let kept = old.remove(&key).filter(|(_, shown)| shown.shows(body));
            // Its number is in what the graphics device holds of it.
            changed.push(kept.as_ref().is_none_or(|(at, _)| *at != self.shown.len()));
            let mut shown = match kept {
                Some((_, shown)) => shown,
                None => Shown {
                    part: key.0,
                    feature: key.1,
                    slot: key.2,
                    previewed: Vec::new(),
                    geometry: BodyGeometry::of(&body.mesh)
                        .with_vertices(body.vertices.iter().map(|(_, point)| *point))
                        .with_colour(body.colour)
                        .with_face_colours(body.face_colours.clone()),
                    mesh: body.mesh.clone(),
                    faces: body.faces.clone(),
                    edges: body.edges.clone(),
                    vertices: body.vertices.clone(),
                },
            };
            shown.previewed = made(body);
            self.shown.push(shown);
        }
        self.upload_bodies(changed);
        let had = self.bounds.is_some();
        self.bounds = self
            .shown
            .iter()
            .filter_map(|s| s.geometry.bounds)
            .reduce(Bounds::union);
        self.fit |= !had && self.bounds.is_some();
    }

    /// Draws `bodies` over the model, see-through and in the preview tint. They cannot be
    /// picked and do not move the camera. Empty takes the overlay away.
    pub fn show_overlay(&mut self, bodies: &[DisplayBody]) {
        self.show_overlay_delta(bodies, None, None);
    }

    /// Like [`View3d::show_overlay`], and the material a preview `delta` adds (in
    /// [`ADDED_TINT`]) and removes (in [`REMOVED_TINT`]) drawn the same way.
    ///
    /// With `made`, the feature the bodies preview, only the faces it made are drawn (in
    /// [`PREVIEW_TINT`], through what is in front), so that the part keeps its own colour and
    /// the change is what stands out. Bodies with none of its faces are drawn whole.
    pub fn show_overlay_delta(
        &mut self,
        bodies: &[DisplayBody],
        delta: Option<&Delta>,
        made: Option<&str>,
    ) {
        let prefix = made.map(|id| format!("{id}/"));
        self.overlay_plain.clear();
        self.overlay_made.clear();
        for body in bodies.iter().filter(|body| !body.hidden) {
            let own = prefix.as_deref().and_then(|prefix| faces_of(body, prefix));
            match own {
                Some(mesh) => self.overlay_made.push(BodyGeometry::of(&mesh)),
                None => self.overlay_plain.push(BodyGeometry::of(&body.mesh)),
            }
        }
        self.delta = delta.cloned();
        self.upload_overlay();
    }

    /// Sends the overlay to the renderer, the material of the delta tinted for the theme.
    fn upload_overlay(&mut self) {
        let mut geometry = self.overlay_plain.clone();
        let at = usize::from(self.dark);
        let mut through: Vec<BodyGeometry> = self
            .overlay_made
            .iter()
            .map(|g| g.clone().with_colour(Some(PREVIEW_TINT[at])))
            .collect();
        if let Some(delta) = &self.delta {
            // Added material lies on the body; removed material lies inside it, so it is
            // drawn through the faces in front (a shell's cavity, a hole's bore).
            geometry.extend(
                delta
                    .added
                    .iter()
                    .map(|mesh| BodyGeometry::of(mesh).with_colour(Some(ADDED_TINT[at]))),
            );
            through.extend(
                delta
                    .removed
                    .iter()
                    .map(|mesh| BodyGeometry::of(mesh).with_colour(Some(REMOVED_TINT[at]))),
            );
        }
        if let (Some(gpu), Some(renderer)) = (&self.gpu, &mut self.renderer) {
            renderer.set_overlay(&gpu.device, &geometry);
            renderer.set_overlay_through(&gpu.device, &through);
        }
    }

    /// How many bodies the overlay draws only the previewed feature's faces of.
    pub fn overlay_made_drawn(&self) -> usize {
        self.overlay_made.len()
    }

    /// How many meshes of added and of removed material the preview overlay draws.
    pub fn delta_drawn(&self) -> (usize, usize) {
        self.delta
            .as_ref()
            .map_or((0, 0), |d| (d.added.len(), d.removed.len()))
    }

    /// How many bodies are drawn and can be picked (hidden ones are not).
    pub fn drawn_bodies(&self) -> usize {
        self.shown.len()
    }

    /// The corners and edges of part `part` as shown: what each is, and the points it runs
    /// through (one for a corner).
    pub(crate) fn model_elements(&self, part: &str) -> Vec<(&Entity, Vec<[f64; 3]>)> {
        let shown = self.shown.iter().filter(|s| s.part == part);
        let mut elements = Vec::new();
        for body in shown {
            for (entity, at) in &body.vertices {
                elements.push((entity, vec![*at]));
            }
            for line in &body.mesh.edges {
                if let Some(entity) = body.edges.get(line.edge.0 as usize) {
                    elements.push((entity, line.points.clone()));
                }
            }
        }
        elements
    }

    /// The thing `named` names in what is shown now, if it is still there.
    fn find(&self, named: &Named) -> Option<Pick> {
        let id = self.shown.get(named.body)?.id(named.kind, &named.name)?;
        Some(Pick {
            body: named.body as u32,
            kind: named.kind,
            id,
        })
    }

    /// What a picked edge or vertex becomes in a sketch: `line`, `arc`, `circle` or `point`;
    /// `None` for anything a sketch cannot follow (a face, a spline, an ellipse).
    pub fn sketch_kind(&self, named: &Named) -> Option<&'static str> {
        use collet_app_core::measure::{Curve, Shape, Surface};
        let pick = self.find(named)?;
        let entity = self.shown.get(named.body)?.entity(pick.kind, pick.id)?;
        match entity.shape {
            Shape::Point(_) => Some("point"),
            // For Intersection Curve: what a face gives where it crosses the sketch.
            Shape::Face {
                surface: Surface::Plane { .. },
                ..
            } => Some("line"),
            Shape::Face {
                surface: Surface::Cylinder { .. },
                ..
            } => Some("circle"),
            Shape::Edge {
                curve: Curve::Line { .. },
                ..
            } => Some("line"),
            Shape::Edge {
                curve: Curve::Circle { radius, .. },
                length,
                ..
            } => {
                let whole = std::f64::consts::TAU * radius;
                Some(if (length - whole).abs() <= 1e-6 * whole {
                    "circle"
                } else {
                    "arc"
                })
            }
            _ => None,
        }
    }

    /// What measuring the selected things gives (the status bar shows it).
    pub fn reading(&self, selection: &Selection) -> Option<collet_app_core::measure::Reading> {
        self.reading_with(selection, collet_app_core::measure::DistanceMode::Normal)
    }

    /// What measuring the selected things gives under a distance mode (the Measure tool).
    pub fn reading_with(
        &self,
        selection: &Selection,
        mode: collet_app_core::measure::DistanceMode,
    ) -> Option<collet_app_core::measure::Reading> {
        let shapes: Option<Vec<_>> = selection
            .items
            .iter()
            .map(|named| {
                let pick = self.find(named)?;
                Some(
                    self.shown
                        .get(named.body)?
                        .entity(pick.kind, pick.id)?
                        .shape,
                )
            })
            .collect();
        collet_app_core::measure::measure_with(&shapes?, mode)
    }

    /// The selected things by their body and place on it, as the kernel is asked about them.
    pub fn picked(&self, selection: &Selection) -> Option<Vec<collet_app_core::Picked>> {
        use collet_app_core::{EdgeId, FaceId, Item, VertexId};
        let each = selection.items.iter().map(|named| {
            let pick = self.find(named)?;
            let body = self.shown.get(named.body)?;
            let item = match pick.kind {
                collet_viewport::Kind::Face => Item::Face(FaceId(pick.id)),
                collet_viewport::Kind::Edge => Item::Edge(EdgeId(pick.id)),
                collet_viewport::Kind::Vertex => Item::Vertex(VertexId(pick.id)),
            };
            Some(collet_app_core::Picked {
                part: body.part.clone(),
                feature: body.feature.clone(),
                slot: body.slot,
                item,
            })
        });
        each.collect()
    }

    /// The name of what was picked.
    fn named(&self, pick: Pick) -> Option<Named> {
        let shown = self.shown.get(pick.body as usize)?;
        let entity = shown.entity(pick.kind, pick.id)?;
        Some(Named {
            body: pick.body as usize,
            part: shown.part.clone(),
            kind: pick.kind,
            name: entity.name.clone(),
            reference: entity.reference.clone(),
        })
    }

    /// What is shown that `reference` refers to, if anything: the way from a stored
    /// selection back to something that can be highlighted.
    pub fn resolve(&self, kind: Kind, reference: &serde_json::Value) -> Option<Named> {
        self.shown.iter().enumerate().find_map(|(body, shown)| {
            let entities: Vec<&Entity> = match kind {
                Kind::Face => shown.faces.iter().collect(),
                Kind::Edge => shown.edges.iter().collect(),
                Kind::Vertex => shown.vertices.iter().map(|(e, _)| e).collect(),
            };
            let entity = entities
                .into_iter()
                .find(|e| e.is_referred_to_by(reference))?;
            Some(Named {
                body,
                part: shown.part.clone(),
                kind,
                name: entity.name.clone(),
                reference: entity.reference.clone(),
            })
        })
    }

    /// The camera.
    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    /// The camera, to turn it (normal to a sketch plane, for one).
    pub fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// True if the picture's background is dark: what is drawn over it picks its colours by
    /// this, not by the theme of the panels.
    pub fn dark_background(&self) -> bool {
        let [r, g, b] = self.style.background;
        0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5
    }

    /// The picture's background colour, for what is drawn over it (the text of a dimension).
    pub fn background_colour(&self) -> egui::Color32 {
        let [r, g, b] = self
            .style
            .background
            .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        egui::Color32::from_rgb(r, g, b)
    }

    /// The box around what is shown.
    pub fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    /// Turns to a standard view and fits the bodies into it.
    pub fn look(&mut self, view: StandardView) {
        self.camera.look(view);
        self.fit = true;
    }

    /// Fits the bodies into the view.
    pub fn fit(&mut self) {
        self.fit = true;
    }

    /// True while a fit waits for the view to be drawn.
    pub(crate) fn fit_pending(&self) -> bool {
        self.fit
    }

    /// Changes the projection.
    pub fn set_projection(&mut self, projection: Projection) {
        self.camera.projection = projection;
    }

    fn navigate(&mut self, ui: &egui::Ui, response: &egui::Response, settings: Settings) {
        let rect = response.rect;
        let size = DVec2::new(f64::from(rect.width()), f64::from(rect.height()));
        let position = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .map_or(size / 2.0, |p| {
                DVec2::new(f64::from(p.x - rect.left()), f64::from(p.y - rect.top()))
            });
        let pointer = Pointer { size, position };
        let preset = settings.navigation;
        let modifiers = ui.input(|input| Modifiers {
            ctrl: input.modifiers.command || input.modifiers.ctrl,
            shift: input.modifiers.shift,
            alt: input.modifiers.alt,
        });
        let buttons = [
            (egui::PointerButton::Primary, Button::Left),
            (egui::PointerButton::Middle, Button::Middle),
            (egui::PointerButton::Secondary, Button::Right),
        ];
        for (held, button) in buttons {
            if !response.dragged_by(held) || (self.hold && held != egui::PointerButton::Middle) {
                continue;
            }
            if let Some(action) = preset.drag(button, modifiers) {
                let delta = response.drag_delta();
                let delta = DVec2::new(f64::from(delta.x), f64::from(delta.y));
                navigation::drag(&mut self.camera, preset, action, delta, pointer);
            }
        }
        if response.contains_pointer() {
            // One notch of a wheel is one line; touchpads report points.
            let notches: f64 = ui.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                            egui::MouseWheelUnit::Line => f64::from(delta.y),
                            egui::MouseWheelUnit::Point => f64::from(delta.y) / 50.0,
                            egui::MouseWheelUnit::Page => f64::from(delta.y) * 10.0,
                        }),
                        _ => None,
                    })
                    .sum()
            });
            if notches != 0.0 {
                navigation::wheel(
                    &mut self.camera,
                    preset,
                    settings.reverse_wheel,
                    notches,
                    pointer,
                );
            }
        }
    }

    /// The view cube in the top right corner of `rect`: every face that is turned towards
    /// the viewer, with the standard view it stands for and its corners on screen. The face
    /// marked Front is the one the Front view looks at, and so on.
    pub fn cube(&self, rect: egui::Rect) -> Vec<(StandardView, [egui::Pos2; 4])> {
        const HALF: f32 = 26.0;
        const MARGIN: f32 = 22.0;
        // Far enough from the corner that the turned cube stays inside the view.
        let reach = HALF * 1.75;
        let centre = rect.right_top() + egui::vec2(-(reach + MARGIN), reach + MARGIN);
        let (right, up, forward) = (self.camera.right(), self.camera.up(), self.camera.forward());
        let faces = [
            (StandardView::Front, DVec3::NEG_Y, DVec3::X, DVec3::Z),
            (StandardView::Back, DVec3::Y, DVec3::NEG_X, DVec3::Z),
            (StandardView::Right, DVec3::X, DVec3::Y, DVec3::Z),
            (StandardView::Left, DVec3::NEG_X, DVec3::NEG_Y, DVec3::Z),
            (StandardView::Top, DVec3::Z, DVec3::X, DVec3::Y),
            (StandardView::Bottom, DVec3::NEG_Z, DVec3::X, DVec3::NEG_Y),
        ];
        faces
            .into_iter()
            // A face seen from behind or exactly edge-on is not shown.
            .filter(|(_, normal, _, _)| normal.dot(forward) < -1e-6)
            .map(|(view, normal, across, upward)| {
                let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| {
                    let point = normal + across * a + upward * b;
                    centre + egui::vec2(point.dot(right) as f32, -(point.dot(up) as f32)) * HALF
                });
                (view, corners)
            })
            .collect()
    }

    /// The face of the view cube at `pos`.
    pub(crate) fn cube_face_at(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<StandardView> {
        let inside = |corners: &[egui::Pos2; 4]| {
            // On the same side of all four edges.
            let turns = (0..4).map(|i| {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                (b.x - a.x) * (pos.y - a.y) - (b.y - a.y) * (pos.x - a.x)
            });
            let turns: Vec<f32> = turns.collect();
            turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
        };
        let faces = self.cube(rect);
        faces.iter().find(|(_, c)| inside(c)).map(|(view, _)| *view)
    }

    /// Draws the view cube; the face under the pointer is lit.
    fn draw_cube(&self, ui: &egui::Ui, rect: egui::Rect, lit: Option<StandardView>) {
        let painter = ui.painter_at(rect);
        let visuals = ui.visuals();
        let outline = egui::Stroke::new(1.0, visuals.widgets.noninteractive.fg_stroke.color);
        for (view, corners) in self.cube(rect) {
            let fill = if lit == Some(view) {
                visuals.selection.bg_fill
            } else {
                visuals.widgets.inactive.bg_fill
            };
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), fill, outline));
            let middle = corners[0] + (corners[2] - corners[0]) / 2.0;
            // A face seen nearly edge-on has no room for its name.
            let area = ((corners[1] - corners[0]).x * (corners[3] - corners[0]).y
                - (corners[1] - corners[0]).y * (corners[3] - corners[0]).x)
                .abs();
            if area > 900.0 {
                painter.text(
                    middle,
                    egui::Align2::CENTER_CENTER,
                    view.name(),
                    egui::FontId::proportional(10.0),
                    visuals.strong_text_color(),
                );
            }
        }
    }

    /// The axis trident in the bottom left corner, as SolidWorks draws it: X red, Y green, Z
    /// blue, turning with the view. The axes nearest the viewer are drawn last.
    fn draw_trident(&self, ui: &egui::Ui, rect: egui::Rect) {
        const LENGTH: f32 = 32.0;
        let painter = ui.painter_at(rect);
        let centre = rect.left_bottom() + egui::vec2(LENGTH + 24.0, -(LENGTH + 24.0));
        let (right, up, forward) = (self.camera.right(), self.camera.up(), self.camera.forward());
        let mut axes = [
            ("X", DVec3::X, egui::Color32::from_rgb(214, 62, 62)),
            ("Y", DVec3::Y, egui::Color32::from_rgb(60, 168, 76)),
            ("Z", DVec3::Z, egui::Color32::from_rgb(66, 110, 224)),
        ];
        // Farthest from the viewer first: depth grows along the line of sight.
        axes.sort_by(|a, b| b.1.dot(forward).total_cmp(&a.1.dot(forward)));
        for (name, dir, colour) in axes {
            let end = centre + egui::vec2(dir.dot(right) as f32, -(dir.dot(up) as f32)) * LENGTH;
            painter.line_segment([centre, end], egui::Stroke::new(2.0, colour));
            let beyond = centre + (end - centre) * ((LENGTH + 9.0) / LENGTH);
            painter.text(
                beyond,
                egui::Align2::CENTER_CENTER,
                name,
                egui::FontId::proportional(12.0),
                colour,
            );
        }
    }

    /// The line of sight through `pos` in `rect` (the view as last shown): a point on it and
    /// its direction. Sketching turns the pointer into a point of the sketch plane with it.
    pub fn ray_at(&self, rect: egui::Rect, pos: egui::Pos2) -> (DVec3, DVec3) {
        let pointer = DVec2::new(
            f64::from((pos.x - rect.left()) / rect.width()) * 2.0 - 1.0,
            1.0 - f64::from((pos.y - rect.top()) / rect.height()) * 2.0,
        );
        self.camera.ray(pointer, self.aspect)
    }

    /// Where a model point is in `rect` (the view as last shown).
    pub fn on_screen(&self, rect: egui::Rect, point: DVec3) -> egui::Pos2 {
        let p = self.camera.project(point, self.aspect);
        egui::pos2(
            rect.left() + ((p.x + 1.0) / 2.0) as f32 * rect.width(),
            rect.top() + ((1.0 - p.y) / 2.0) as f32 * rect.height(),
        )
    }

    /// Where `named` is in `rect`: the middle of an edge's first segment, or a vertex. Faces
    /// have no single point, so they give none.
    fn anchor_point(&self, rect: egui::Rect, named: &Named) -> Option<egui::Pos2> {
        let pick = self.find(named)?;
        let shown = self.shown.get(pick.body as usize)?;
        let wide = |p: [f32; 3]| DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        match pick.kind {
            Kind::Face => None,
            Kind::Edge => {
                let segment = shown
                    .geometry
                    .lines
                    .chunks_exact(2)
                    .find(|segment| segment[0].edge == pick.id)?;
                let middle = (wide(segment[0].position) + wide(segment[1].position)) / 2.0;
                Some(self.on_screen(rect, middle))
            }
            Kind::Vertex => {
                let (_, point) = shown.vertices.get(pick.id as usize)?;
                Some(self.on_screen(rect, DVec3::from_array(*point)))
            }
        }
    }

    /// The status chip: a spinner while the preview builds; on failure the reason in red,
    /// at the pick it is probably about, with a link to the whole message.
    fn draw_status(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let Some(status) = self.status.clone() else {
            self.details = false;
            return;
        };
        let top = rect.center_top() + egui::vec2(0.0, 10.0);
        let (at, pivot, anchor) = match &status {
            PreviewStatus::Failed {
                anchor: Some(named),
                ..
            } => match self.anchor_point(rect, named) {
                Some(point) if rect.shrink(8.0).contains(point) => (
                    point + egui::vec2(14.0, -14.0),
                    egui::Align2::LEFT_BOTTOM,
                    Some(point),
                ),
                _ => (top, egui::Align2::CENTER_TOP, None),
            },
            _ => (top, egui::Align2::CENTER_TOP, None),
        };
        let red = ui.visuals().error_fg_color;
        if let Some(point) = anchor {
            let painter = ui.painter_at(rect);
            painter.circle_stroke(point, 7.0, egui::Stroke::new(2.0, red));
        }
        let mut details = self.details;
        static CHIP: std::sync::LazyLock<egui::Id> =
            std::sync::LazyLock::new(|| egui::Id::unique("collet preview status"));
        static MORE: std::sync::LazyLock<egui::Id> =
            std::sync::LazyLock::new(|| egui::Id::unique("collet preview status details"));
        // The message does not take clicks (it sits beside the pick it is about, and that
        // pick must stay clickable); only the small "Show details" button does.
        let mut more = false;
        let shown = egui::Area::new(*CHIP)
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(pivot)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(300.0);
                    match &status {
                        PreviewStatus::Building => {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new());
                                ui.label("Building preview");
                            });
                        }
                        PreviewStatus::Failed { message, .. } => {
                            let first = message.lines().next().unwrap_or_default();
                            let text = if details { message.as_str() } else { first };
                            ui.colored_label(red, format!("Cannot build: {text}"));
                            more = message.lines().count() > 1 || first.chars().count() > 60;
                            ui.weak("The last preview that built stays, dimmed.");
                        }
                    }
                });
            });
        if more {
            let corner = shown.response.rect.left_top() - egui::vec2(0.0, 24.0);
            egui::Area::new(*MORE)
                .order(egui::Order::Foreground)
                .fixed_pos(corner)
                .show(ui.ctx(), |ui| {
                    let label = if details {
                        "Hide details"
                    } else {
                        "Show details"
                    };
                    if ui.small_button(label).clicked() {
                        details = !details;
                    }
                });
        }
        self.details = details;
    }

    /// Marks the edges of the cosmetic weld beads, `references` as a selection stores them.
    pub(crate) fn weld_beads(&mut self, references: Vec<serde_json::Value>) {
        self.beads = references;
    }

    fn mark_beads(&self, painter: &egui::Painter, rect: egui::Rect) {
        if self.beads.is_empty() {
            return;
        }
        for (body, shown) in self.shown.iter().enumerate() {
            for (id, edge) in shown.edges.iter().enumerate() {
                if self.beads.iter().any(|b| edge.is_referred_to_by(b)) {
                    let pick = Pick {
                        body: body as u32,
                        kind: Kind::Edge,
                        id: id as u32,
                    };
                    self.overlay(painter, rect, pick, BEAD);
                }
            }
        }
    }

    /// Draws a marked edge or vertex over the picture, wide enough to see. Faces are tinted
    /// by the renderer instead.
    fn overlay(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        pick: Pick,
        colour: egui::Color32,
    ) {
        let Some(shown) = self.shown.get(pick.body as usize) else {
            return;
        };
        let wide = |p: [f32; 3]| DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        match pick.kind {
            Kind::Face => {}
            Kind::Edge => {
                let stroke = egui::Stroke::new(3.0, colour);
                for segment in shown.geometry.lines.chunks_exact(2) {
                    if segment[0].edge == pick.id {
                        let ends = [segment[0].position, segment[1].position]
                            .map(|p| self.on_screen(rect, wide(p)));
                        painter.line_segment(ends, stroke);
                    }
                }
            }
            Kind::Vertex => {
                if let Some((_, point)) = shown.vertices.get(pick.id as usize) {
                    let at = self.on_screen(rect, DVec3::from_array(*point));
                    painter.circle_filled(at, 4.5, colour);
                }
            }
        }
    }

    /// Shows the view in all the space `ui` has left. `selection` is updated from the
    /// pointer: what it is over, and what a click selects (Ctrl adds or removes). Returns the
    /// view's response, for what is drawn over it (the sketch editor).
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: Settings,
        selection: &mut Selection,
    ) -> egui::Response {
        let (_, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "3D view"));
        self.picture(ui, settings, selection, &response);
        response
    }

    fn picture(
        &mut self,
        ui: &mut egui::Ui,
        settings: Settings,
        selection: &mut Selection,
        response: &egui::Response,
    ) {
        let rect = response.rect;
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        self.aspect = f64::from(rect.width()) / f64::from(rect.height());
        self.style.preview = preview_tint(ui.visuals().dark_mode);
        if self.dark != ui.visuals().dark_mode {
            self.dark = ui.visuals().dark_mode;
            if self.delta.is_some() {
                self.upload_overlay();
            }
        }
        self.style.section = self.section.plane();
        if let (Some((_, hover)), false) = (&self.lit, self.previewing) {
            // A row of the tree lights faces with the colour of the pointer or of a pick.
            self.style.preview = if *hover {
                self.style.hover
            } else {
                self.style.selected
            };
        }
        if self.dim_preview {
            // The last preview that built: the tint faded towards grey.
            self.style.preview = self.style.preview.map(|c| c * 0.45 + 0.55 * 0.5);
        }
        if self.fit {
            let both = [self.bounds, self.sketch_bounds].into_iter().flatten();
            if let Some(bounds) = both.reduce(Bounds::union) {
                self.camera.fit(bounds, self.aspect);
            }
            self.fit = false;
        }
        self.navigate(ui, response, settings);
        // The view cube takes the pointer before the model does.
        let on_cube = response
            .hover_pos()
            .filter(|_| !response.dragged())
            .and_then(|pos| self.cube_face_at(rect, pos));
        if let (Some(view), true) = (on_cube, response.clicked()) {
            self.look(view);
        }
        // Names that a rebuild took away are not selected any more.
        selection.items.retain(|named| self.find(named).is_some());

        if self.gpu.is_none() || self.renderer.is_none() {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "No graphics device: the 3D view cannot be drawn.",
                egui::FontId::default(),
                ui.visuals().weak_text_color(),
            );
            return;
        }
        let scale = ui.ctx().pixels_per_point();
        let size = [
            (rect.width() * scale).round().max(1.0) as u32,
            (rect.height() * scale).round().max(1.0) as u32,
        ];
        let mut marked: Vec<(Pick, Mark)> = selection
            .items
            .iter()
            .filter_map(|named| Some((self.find(named)?, Mark::Selected)))
            .collect();
        let draw = |this: &mut View3d, marked: &[(Pick, Mark)]| {
            let (Some(gpu), Some(renderer)) = (&this.gpu, &mut this.renderer) else {
                return;
            };
            let picture = renderer.render(
                &gpu.device,
                &gpu.queue,
                size,
                &this.camera,
                &this.style,
                marked,
            );
            let filter = wgpu::FilterMode::Linear;
            let id = match this.texture {
                Some((id, shown)) if shown == size => id,
                Some((id, _)) => {
                    // A new size is a new texture behind the same id.
                    gpu.renderer.write().update_egui_texture_from_wgpu_texture(
                        &gpu.device,
                        picture,
                        filter,
                        id,
                    );
                    id
                }
                None => gpu
                    .renderer
                    .write()
                    .register_native_texture(&gpu.device, picture, filter),
            };
            this.texture = Some((id, size));
        };
        draw(self, &marked);

        // What is under the pointer, unless the pointer is busy moving the view.
        let pointer = response
            .hover_pos()
            .filter(|_| !response.dragged() && on_cube.is_none());
        let under = pointer.and_then(|pos| {
            let pixel = [
                ((pos.x - rect.left()) * scale) as u32,
                ((pos.y - rect.top()) * scale) as u32,
            ];
            let (gpu, renderer) = (self.gpu.as_ref()?, self.renderer.as_mut()?);
            renderer.pick(&gpu.device, &gpu.queue, pixel, settings.filter)
        });
        let under = under.and_then(|pick| Some((pick, self.named(pick)?)));
        selection.hover = under.as_ref().map(|(_, named)| named.clone());
        // A right click picks what it is over, as SolidWorks does, and opens the menu for it.
        let panel_right =
            response.secondary_clicked() && on_cube.is_none() && !self.menus && self.face_menu;
        if panel_right {
            // The picks stay as they are; the menu works on the face under the pointer.
            let face = under
                .as_ref()
                .map(|(_, named)| named)
                .filter(|named| named.kind == Kind::Face);
            self.menu = face
                .map(|_| {
                    vec![MenuItem {
                        label: "Select all its edges",
                        icon: "fillet",
                        what: MenuDo::AllEdges,
                        group: false,
                    }]
                })
                .unwrap_or_default();
            self.menu_target = face.cloned();
        }
        let right = response.secondary_clicked() && on_cube.is_none() && self.menus;
        if right {
            let over = under.as_ref().map(|(_, named)| named);
            if let Some(named) = over
                && !selection.items.contains(named)
            {
                selection.items = vec![named.clone()];
            }
            self.menu = menu_for(over);
            marked = selection
                .items
                .iter()
                .filter_map(|named| Some((self.find(named)?, Mark::Selected)))
                .collect();
        }
        if response.clicked() && on_cube.is_none() {
            let add = selection.additive
                || ui.input(|input| input.modifiers.command || input.modifiers.ctrl);
            let clicked = under.as_ref().map(|(_, named)| named.clone());
            match (clicked, add) {
                (Some(named), true) => match selection.items.iter().position(|n| *n == named) {
                    Some(index) => {
                        selection.items.remove(index);
                    }
                    None => selection.items.push(named),
                },
                (Some(named), false) => selection.items = vec![named],
                (None, false) => selection.items.clear(),
                (None, true) => {}
            }
            marked = selection
                .items
                .iter()
                .filter_map(|named| Some((self.find(named)?, Mark::Selected)))
                .collect();
        }
        if let Some((pick, _)) = &under
            && !marked.iter().any(|(p, _)| p == pick)
        {
            marked.push((*pick, Mark::Hover));
        }
        if marked.iter().any(|(_, mark)| *mark == Mark::Hover)
            || (response.clicked() && on_cube.is_none())
            || right
        {
            // The picture was drawn before the pointer was looked up; draw it again with
            // what the pointer changed.
            draw(self, &marked);
        }

        let Some((id, _)) = self.texture else {
            return;
        };
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.image(id, rect, whole, egui::Color32::WHITE);
        let colour = |rgb: [f32; 3]| {
            let [r, g, b] = rgb.map(|c| (c * 255.0).round() as u8);
            egui::Color32::from_rgb(r, g, b)
        };
        self.mark_beads(&painter, rect);
        for (pick, mark) in &marked {
            let tint = match mark {
                Mark::Hover => self.style.hover,
                Mark::Selected => self.style.selected,
            };
            self.overlay(&painter, rect, *pick, colour(tint));
        }
        self.draw_cube(ui, rect, on_cube);
        self.draw_trident(ui, rect);
        self.draw_status(ui, rect);
        self.context_menu(response);
        if self.choice == Some(Choice::AllEdges) {
            self.choice = None;
            if let Some(face) = self.menu_target.take()
                && !selection.items.contains(&face)
            {
                selection.items.push(face);
            }
        }
    }

    /// The menu of the last right click, while it is open; what it chose is kept for the
    /// window to take.
    fn context_menu(&mut self, response: &egui::Response) {
        let mut picked = None;
        let mut colour = None;
        let items = &self.menu;
        if items.is_empty() {
            return;
        }
        response.context_menu(|ui| {
            for item in items {
                if item.group {
                    ui.separator();
                }
                let image =
                    icons::of(item.icon, ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
                if ui
                    .add(egui::Button::image_and_text(image, item.label))
                    .clicked()
                {
                    picked = Some(item.what.clone());
                    ui.close();
                }
            }
            // The menu of a face, which starts with "Sketch".
            if items.iter().any(|item| item.what == MenuDo::Sketch) {
                ui.menu_button("Appearance", |ui| {
                    colour = crate::appearance::colour_menu(ui, true);
                });
            }
        });
        if let Some(colour) = colour {
            self.choice = Some(Choice::Appearance(colour));
        }
        match picked {
            Some(MenuDo::Sketch) => self.choice = Some(Choice::Sketch),
            Some(MenuDo::Feature(type_name)) => self.choice = Some(Choice::Feature(type_name)),
            Some(MenuDo::Look(view)) => self.look(view),
            Some(MenuDo::Fit) => self.fit(),
            Some(MenuDo::AllEdges) => self.choice = Some(Choice::AllEdges),
            None => {}
        }
    }

    /// Forgets the menu of the last right click, so that a menu of the window's own (a
    /// plane's) takes the click.
    pub fn forget_menu(&mut self) {
        self.menu.clear();
        self.menu_target = None;
    }

    /// The choice a menu made since the last call, for the window to apply.
    pub fn take_choice(&mut self) -> Option<Choice> {
        self.choice.take()
    }
}

#[cfg(test)]
mod section_tests {
    use super::Section;

    #[test]
    fn a_section_is_a_plane_only_while_it_is_on() {
        let mut section = Section::default();
        assert_eq!(section.plane(), None);
        section.on = true;
        section.offset = 5.0;
        assert_eq!(section.plane(), Some(([0.0, 0.0, 1.0], 5.0)));
        section.plane = 2;
        section.flip = true;
        assert_eq!(section.plane(), Some(([-1.0, 0.0, 0.0], -5.0)));
    }
}
