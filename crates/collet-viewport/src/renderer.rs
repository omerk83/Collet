//! The wgpu renderer: bodies shaded with their edges, into a texture.
//!
//! The renderer draws into a texture of its own and hands out the view of it. The interface
//! shows that texture in a panel; tests and thumbnails read it back with [`Renderer::read`].
//! Nothing here knows about windows or about egui.

use glam::{DMat4, DVec3};

use crate::camera::{Bounds, Camera};
use crate::scene::BodyGeometry;

/// The format of the picture: 8 bits per channel holding sRGB encoded values, in a texture
/// that does not convert them. That is what egui expects of a texture it is handed, and what
/// an image file holds.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
/// Samples per pixel (anti-aliasing).
const SAMPLES: u32 = 4;
const SHADED_VERTEX: u64 = 32;
const LINE_VERTEX: u64 = 16;
/// How many faces can be marked at once.
pub const MARKS: usize = 16;
const VIEW_SIZE: u64 = 64 + 8 * 16 + 16 * MARKS as u64;
/// The bit of a face's tag that says it is drawn as a preview. Picking leaves it out.
const PREVIEW_BIT: u32 = 1 << 31;
/// A tag is 30 bits: the body above, the face, edge or vertex below. An assembly has many
/// bodies (500 components and more), no body has a quarter of a million faces.
const ID_BITS: u32 = 18;
const IDS: u32 = (1 << ID_BITS) - 1;
const BODIES: u32 = (1 << (30 - ID_BITS)) - 1;
const PICK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
const NOTHING: u32 = u32::MAX;
/// How far from the pointer, in pixels, a vertex or an edge is still picked. Lines and
/// points are one pixel wide; nobody can point that exactly.
const REACH: i32 = 5;

/// What kind of thing was picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A face.
    Face,
    /// An edge.
    Edge,
    /// A vertex.
    Vertex,
}

/// A face, edge or vertex of one of the bodies drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pick {
    /// The index of the body in what [`Renderer::set_bodies`] was given.
    pub body: u32,
    /// What it is.
    pub kind: Kind,
    /// Its number in the body: a `FaceId`, `EdgeId` or `VertexId`.
    pub id: u32,
}

impl Pick {
    fn tag(body: u32, id: u32) -> u32 {
        (body & BODIES) << ID_BITS | (id & IDS)
    }

    fn of(value: u32) -> Option<Pick> {
        let kind = match value >> 30 {
            0 => Kind::Face,
            1 => Kind::Edge,
            2 => Kind::Vertex,
            _ => return None,
        };
        Some(Pick {
            body: (value >> ID_BITS) & BODIES,
            kind,
            id: value & IDS,
        })
    }
}

/// Which kinds of things can be picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filter {
    /// Faces.
    pub faces: bool,
    /// Edges.
    pub edges: bool,
    /// Vertices.
    pub vertices: bool,
    /// Datum and reference planes.
    pub planes: bool,
    /// Axes (and coordinate-system axes drawn as lines).
    pub axes: bool,
    /// Sketch entities in the view and in the sketch editor.
    pub sketches: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Filter {
            faces: true,
            edges: true,
            vertices: true,
            planes: true,
            axes: true,
            sketches: true,
        }
    }
}

impl Filter {
    fn allows(self, kind: Kind) -> bool {
        match kind {
            Kind::Face => self.faces,
            Kind::Edge => self.edges,
            Kind::Vertex => self.vertices,
        }
    }
}

/// How a marked face is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Under the pointer.
    Hover,
    /// Selected.
    Selected,
}

/// The colours of the view, as sRGB encoded values from 0 to 1 (a colour picker's numbers
/// divided by 255).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Behind everything.
    pub background: [f32; 3],
    /// Faces.
    pub face: [f32; 3],
    /// Edges.
    pub edge: [f32; 3],
    /// The share of the light that reaches a face whatever way it is turned, 0 to 1.
    pub ambient: f32,
    /// The tint of what is under the pointer.
    pub hover: [f32; 3],
    /// The tint of what is selected.
    pub selected: [f32; 3],
    /// The tint of faces drawn as a preview ([`BodyGeometry::with_preview`]).
    pub preview: [f32; 3],
    /// A section: the model is cut away where `dot(point, normal) > distance`, and the cut
    /// shows as a flat colour. Display only (R10-6).
    pub section: Option<([f32; 3], f32)>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            background: [0.91, 0.92, 0.94],
            face: [0.66, 0.72, 0.78],
            edge: [0.08, 0.09, 0.11],
            ambient: 0.3,
            hover: [1.0, 0.78, 0.35],
            selected: [1.0, 0.55, 0.1],
            preview: [1.0, 0.86, 0.0],
            section: None,
        }
    }
}

struct Target {
    size: [u32; 2],
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    samples_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    pick: wgpu::Texture,
    pick_view: wgpu::TextureView,
    pick_depth_view: wgpu::TextureView,
    /// True if the pick texture shows what the picture shows.
    pick_current: bool,
}

struct Body {
    triangles: Option<Vertices>,
    lines: Option<Vertices>,
    points: Option<Vertices>,
}

/// A vertex buffer and the number of vertices in it.
type Vertices = (wgpu::Buffer, u32);

/// Draws bodies into a texture.
pub struct Renderer {
    faces: wgpu::RenderPipeline,
    /// Faces drawn see-through over the others; never picked.
    ghost: wgpu::RenderPipeline,
    /// Like `ghost`, but seen through the bodies in front of it.
    x_ray: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    pick_faces: wgpu::RenderPipeline,
    pick_edges: wgpu::RenderPipeline,
    pick_vertices: wgpu::RenderPipeline,
    view: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    target: Option<Target>,
    bodies: Vec<Body>,
    /// What is drawn see-through over the bodies (a preview while picking).
    overlay: Vec<Body>,
    /// What is drawn over everything, whatever is in front (material a preview removes).
    through: Vec<Body>,
    bounds: Option<Bounds>,
}

fn floats(values: impl IntoIterator<Item = f32>, out: &mut Vec<u8>) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn buffer(device: &wgpu::Device, label: &str, bytes: &[u8]) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: true,
    });
    if let Ok(mut mapped) = buffer.get_mapped_range_mut(..) {
        mapped.copy_from_slice(bytes);
    }
    buffer.unmap();
    buffer
}

/// Puts the geometry of `bodies` into vertex buffers, tagged with the body's index.
fn upload(device: &wgpu::Device, bodies: &[BodyGeometry]) -> Vec<Body> {
    bodies
        .iter()
        .zip(0..)
        .map(|(body, index)| upload_one(device, body, index))
        .collect()
}

/// [`upload`] for the body at `index`.
fn upload_one(device: &wgpu::Device, body: &BodyGeometry, index: u32) -> Body {
    let mut bytes = Vec::with_capacity(body.triangles.len() * SHADED_VERTEX as usize);
    for v in &body.triangles {
        floats(v.position.into_iter().chain(v.normal), &mut bytes);
        let mut tag = Pick::tag(index, v.face);
        if body.preview.binary_search(&v.face).is_ok() {
            tag |= PREVIEW_BIT;
        }
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&body.packed_colour(v.face).to_le_bytes());
    }
    let made = |label: &str, bytes: &[u8], count: usize| {
        (!bytes.is_empty()).then(|| (buffer(device, label, bytes), count as u32))
    };
    let triangles = made("collet faces", &bytes, body.triangles.len());
    bytes.clear();
    for v in &body.lines {
        floats(v.position, &mut bytes);
        bytes.extend_from_slice(&Pick::tag(index, v.edge).to_le_bytes());
    }
    let lines = made("collet edges", &bytes, body.lines.len());
    bytes.clear();
    for v in &body.points {
        floats(v.position, &mut bytes);
        bytes.extend_from_slice(&Pick::tag(index, v.vertex).to_le_bytes());
    }
    let points = made("collet vertices", &bytes, body.points.len());
    Body {
        triangles,
        lines,
        points,
    }
}

impl Renderer {
    /// A renderer on `device`, with nothing to draw yet.
    pub fn new(device: &wgpu::Device) -> Renderer {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("collet viewport"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("collet view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(VIEW_SIZE),
                },
                count: None,
            }],
        });
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("collet view"),
            size: VIEW_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("collet view"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("collet viewport"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str,
                        vertex: &str,
                        fragment: &str,
                        topology: wgpu::PrimitiveTopology,
                        picking: bool,
                        see_through: bool,
                        x_ray: bool| {
            let shaded = topology == wgpu::PrimitiveTopology::TriangleList;
            let attributes: &[wgpu::VertexAttribute] = if shaded {
                &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Uint32, 3 => Uint32]
            } else {
                &wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32]
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: if shaded { SHADED_VERTEX } else { LINE_VERTEX },
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    // Both sides: an open or inside-out mesh should still be visible.
                    cull_mode: None,
                    ..wgpu::PrimitiveState::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(!see_through),
                    depth_compare: Some(if x_ray {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: wgpu::StencilState::default(),
                    // Faces sit a little behind their own edges and vertices, so that
                    // those are not half hidden.
                    bias: if shaded && see_through {
                        // The preview overlay lies on the same faces as the body it
                        // previews. Pull it clearly toward the camera so the two do not
                        // z-fight into stripes.
                        wgpu::DepthBiasState {
                            constant: -64,
                            slope_scale: -4.0,
                            clamp: 0.0,
                        }
                    } else if shaded {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 1.0,
                            clamp: 0.0,
                        }
                    } else {
                        wgpu::DepthBiasState::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if picking { 1 } else { SAMPLES },
                    ..wgpu::MultisampleState::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: if picking { PICK_FORMAT } else { COLOR_FORMAT },
                        blend: see_through.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::PrimitiveTopology::{LineList, PointList, TriangleList};
        let faces = pipeline(
            "collet faces",
            "face_vertex",
            "face_fragment",
            TriangleList,
            false,
            false,
            false,
        );
        let edges = pipeline(
            "collet edges",
            "tagged_vertex",
            "edge_fragment",
            LineList,
            false,
            false,
            false,
        );
        let ghost = pipeline(
            "collet preview overlay",
            "face_vertex",
            "ghost_fragment",
            TriangleList,
            false,
            true,
            false,
        );
        let x_ray = pipeline(
            "collet preview x-ray",
            "face_vertex",
            "ghost_fragment",
            TriangleList,
            false,
            true,
            true,
        );
        let pick_faces = pipeline(
            "collet pick faces",
            "face_vertex",
            "pick_face",
            TriangleList,
            true,
            false,
            false,
        );
        let pick_edges = pipeline(
            "collet pick edges",
            "tagged_vertex",
            "pick_edge",
            LineList,
            true,
            false,
            false,
        );
        let pick_vertices = pipeline(
            "collet pick vertices",
            "point_vertex",
            "pick_vertex",
            PointList,
            true,
            false,
            false,
        );
        Renderer {
            faces,
            ghost,
            x_ray,
            through: Vec::new(),
            edges,
            pick_faces,
            pick_edges,
            pick_vertices,
            view,
            bind_group,
            target: None,
            bodies: Vec::new(),
            overlay: Vec::new(),
            bounds: None,
        }
    }

    /// Replaces what is drawn.
    pub fn set_bodies(&mut self, device: &wgpu::Device, bodies: &[BodyGeometry]) {
        self.bounds = bodies.iter().filter_map(|b| b.bounds).reduce(Bounds::union);
        self.bodies = upload(device, bodies);
        if let Some(target) = &mut self.target {
            target.pick_current = false;
        }
    }

    /// [`Renderer::set_bodies`] when most bodies are as they were: only those marked in
    /// `changed` are sent to the graphics device again. With another number of bodies all are.
    pub fn update_bodies(
        &mut self,
        device: &wgpu::Device,
        bodies: &[&BodyGeometry],
        changed: &[bool],
    ) {
        self.bounds = bodies.iter().filter_map(|b| b.bounds).reduce(Bounds::union);
        let all = bodies.len() != self.bodies.len();
        self.bodies.truncate(bodies.len());
        for ((body, changed), index) in bodies.iter().zip(changed).zip(0..) {
            let slot = index as usize;
            if slot >= self.bodies.len() {
                self.bodies.push(upload_one(device, body, index));
            } else if all || *changed {
                self.bodies[slot] = upload_one(device, body, index);
            }
        }
        if let Some(target) = &mut self.target {
            target.pick_current = false;
        }
    }

    /// Replaces what is drawn see-through over the bodies. It is not picked and does not
    /// count for the bounds.
    pub fn set_overlay(&mut self, device: &wgpu::Device, bodies: &[BodyGeometry]) {
        self.overlay = upload(device, bodies);
    }

    /// Replaces what is drawn see-through over everything, hidden or not.
    pub fn set_overlay_through(&mut self, device: &wgpu::Device, bodies: &[BodyGeometry]) {
        self.through = upload(device, bodies);
    }

    /// The box around everything drawn; `None` if nothing is.
    pub fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    fn target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> &Target {
        let size = [size[0].max(1), size[1].max(1)];
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = |label: &str, format, samples, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let shown =
                attachment | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
            let color = texture("collet picture", COLOR_FORMAT, 1, shown);
            let samples = texture("collet samples", COLOR_FORMAT, SAMPLES, attachment);
            let depth = texture("collet depth", DEPTH_FORMAT, SAMPLES, attachment);
            let pick = texture(
                "collet pick",
                PICK_FORMAT,
                1,
                attachment | wgpu::TextureUsages::COPY_SRC,
            );
            let pick_depth = texture("collet pick depth", DEPTH_FORMAT, 1, attachment);
            let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
            self.target = Some(Target {
                size,
                color_view: view(&color),
                samples_view: view(&samples),
                depth_view: view(&depth),
                pick_view: view(&pick),
                pick_depth_view: view(&pick_depth),
                pick,
                pick_current: false,
                color,
            });
        }
        // Just made if it was missing.
        self.target.as_ref().unwrap_or_else(|| unreachable!())
    }

    /// Draws the bodies as `camera` sees them into a picture of `size` pixels and returns
    /// the view of that picture. The view stays valid until the size changes. The faces in
    /// `marked` (at most [`MARKS`]; edges and vertices in it are ignored, the interface draws
    /// those itself) are tinted.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        camera: &Camera,
        style: &Style,
        marked: &[(Pick, Mark)],
    ) -> &wgpu::TextureView {
        let aspect = f64::from(size[0].max(1)) / f64::from(size[1].max(1));
        let matrix: DMat4 = camera.view_projection(aspect, self.bounds);
        // The light comes from over the viewer's left shoulder.
        let to_light: DVec3 =
            (-camera.forward() + camera.up() * 0.5 - camera.right() * 0.35).normalize();
        let mut bytes = Vec::with_capacity(VIEW_SIZE as usize);
        floats(matrix.to_cols_array().map(|v| v as f32), &mut bytes);
        floats(
            to_light
                .to_array()
                .map(|v| v as f32)
                .into_iter()
                .chain([0.0]),
            &mut bytes,
        );
        floats(style.face.into_iter().chain([style.ambient]), &mut bytes);
        floats(style.edge.into_iter().chain([1.0]), &mut bytes);
        floats(style.hover.into_iter().chain([0.55]), &mut bytes);
        floats(style.selected.into_iter().chain([0.7]), &mut bytes);
        floats(style.preview.into_iter().chain([0.75]), &mut bytes);
        let (plane, on) = match style.section {
            Some(([x, y, z], d)) => ([x, y, z, d], 1),
            None => ([0.0; 4], 0),
        };
        floats(plane, &mut bytes);
        let faces = marked.iter().filter(|(pick, _)| pick.kind == Kind::Face);
        let faces: Vec<_> = faces.take(MARKS).collect();
        for word in [faces.len() as u32, on, 0, 0] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for slot in 0..MARKS {
            let (tag, state) = faces.get(slot).map_or((NOTHING, 0), |(pick, mark)| {
                let state = if *mark == Mark::Hover { 1 } else { 2 };
                (Pick::tag(pick.body, pick.id), state)
            });
            for word in [tag, state, 0, 0] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        queue.write_buffer(&self.view, 0, &bytes);

        self.target(device, size);
        if let Some(target) = &mut self.target {
            target.pick_current = false;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("collet viewport"),
        });
        if let Some(target) = &self.target {
            let [r, g, b] = style.background.map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("collet viewport"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.samples_view,
                    depth_slice: None,
                    resolve_target: Some(&target.color_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.faces);
            for (vertices, count) in self.bodies.iter().filter_map(|b| b.triangles.as_ref()) {
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
            pass.set_pipeline(&self.edges);
            for (vertices, count) in self.bodies.iter().filter_map(|b| b.lines.as_ref()) {
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
            // Last, so that what is behind shows through.
            pass.set_pipeline(&self.ghost);
            for (vertices, count) in self.overlay.iter().filter_map(|b| b.triangles.as_ref()) {
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
            pass.set_pipeline(&self.x_ray);
            for (vertices, count) in self.through.iter().filter_map(|b| b.triangles.as_ref()) {
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
        &self.target(device, size).color_view
    }

    /// Draws the numbers of what the last picture shows, if that has not been done yet.
    fn draw_numbers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(target) = &mut self.target else {
            return;
        };
        if target.pick_current {
            return;
        }
        target.pick_current = true;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("collet pick"),
        });
        {
            let nothing = f64::from(NOTHING);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("collet pick"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.pick_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: nothing,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.pick_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            // Vertices last: where a vertex, its edges and its faces meet, the vertex wins.
            let passes = [
                (&self.pick_faces, 0),
                (&self.pick_edges, 1),
                (&self.pick_vertices, 2),
            ];
            for (pipeline, part) in passes {
                pass.set_pipeline(pipeline);
                let parts = self
                    .bodies
                    .iter()
                    .filter_map(|b| [&b.triangles, &b.lines, &b.points][part].as_ref());
                for (vertices, count) in parts {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
        }
        queue.submit([encoder.finish()]);
    }

    /// What the last picture shows at `pixel` (x from the left, y from the top). A vertex
    /// within a few pixels wins over an edge within a few pixels, which wins over the face
    /// exactly under the pixel; kinds that `filter` leaves out are passed over. Blocks until
    /// the graphics device has answered. `None` for the background, outside the picture, or
    /// before the first [`Renderer::render`].
    pub fn pick(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixel: [u32; 2],
        filter: Filter,
    ) -> Option<Pick> {
        self.draw_numbers(device, queue);
        let target = self.target.as_ref()?;
        let [width, height] = target.size;
        if pixel[0] >= width || pixel[1] >= height {
            return None;
        }
        // The window around the pixel, clipped to the picture.
        let reach = REACH as u32;
        let (left, top) = (
            pixel[0].saturating_sub(reach),
            pixel[1].saturating_sub(reach),
        );
        let (right, bottom) = (
            (pixel[0] + reach).min(width - 1),
            (pixel[1] + reach).min(height - 1),
        );
        let (columns, rows) = (right - left + 1, bottom - top + 1);
        let row = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("collet pick read"),
            size: u64::from(row) * u64::from(rows),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("collet pick read"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.pick,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: left,
                    y: top,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(rows),
                },
            },
            wgpu::Extent3d {
                width: columns,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        map_for_reading(device, &staging)?;
        let mapped = staging.get_mapped_range(..).ok()?;

        // The nearest vertex, else the nearest edge, else the face under the pixel.
        let mut best: Option<(u8, i32, Pick)> = None;
        for (y, line) in (top..=bottom).zip(mapped.chunks(row as usize)) {
            for (x, word) in (left..=right).zip(line.chunks(4)) {
                let value = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
                let Some(pick) = Pick::of(value).filter(|p| filter.allows(p.kind)) else {
                    continue;
                };
                let (dx, dy) = (x as i32 - pixel[0] as i32, y as i32 - pixel[1] as i32);
                let distance = dx * dx + dy * dy;
                let rank = match pick.kind {
                    Kind::Vertex if distance <= REACH * REACH => 0,
                    Kind::Edge if distance <= (REACH - 1) * (REACH - 1) => 1,
                    Kind::Face if distance == 0 => 2,
                    _ => continue,
                };
                if best.is_none_or(|(r, d, _)| (rank, distance) < (r, d)) {
                    best = Some((rank, distance, pick));
                }
            }
        }
        best.map(|(_, _, pick)| pick)
    }

    /// The last picture as rows of RGBA bytes, top row first, and its size. Blocks until the
    /// graphics device has finished drawing. `None` before the first [`Renderer::render`]
    /// or if the device fails.
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<(Vec<u8>, [u32; 2])> {
        let target = self.target.as_ref()?;
        let [width, height] = target.size;
        // Rows in a copy are padded to a multiple of 256 bytes.
        let row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("collet read"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("collet read"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        map_for_reading(device, &staging)?;
        let mapped = staging.get_mapped_range(..).ok()?;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for line in mapped.chunks(row as usize) {
            pixels.extend_from_slice(&line[..(width * 4) as usize]);
        }
        Some((pixels, [width, height]))
    }
}

/// How long a read back from the graphics card may take before it is given up. A frame takes
/// milliseconds; this is a safeguard against a wait that never ends (a lost device or a driver
/// that stops answering), which would otherwise freeze the whole window.
const READ_BACK_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Maps `staging` for reading and waits for it, for at most [`READ_BACK_LIMIT`]. `None` when it
/// fails or runs out of time; the reason goes to standard error, and the caller shows no result
/// for this frame.
fn map_for_reading(device: &wgpu::Device, staging: &wgpu::Buffer) -> Option<()> {
    let (sender, receiver) = std::sync::mpsc::channel();
    staging.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = sender.send(result);
    });
    let polled = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(READ_BACK_LIMIT),
    });
    if let Err(error) = polled {
        eprintln!("viewport: reading back from the graphics card failed: {error}");
        return None;
    }
    match receiver.recv_timeout(READ_BACK_LIMIT) {
        Ok(Ok(())) => Some(()),
        Ok(Err(error)) => {
            eprintln!("viewport: mapping the read back buffer failed: {error}");
            None
        }
        Err(error) => {
            eprintln!("viewport: the read back buffer was not ready: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_carries_thousands_of_bodies() {
        for (body, id) in [(0, 0), (1500, 7), (4095, 262_143)] {
            let pick = Pick::of(Pick::tag(body, id) | 1 << 30);
            let expected = Pick {
                body,
                kind: Kind::Edge,
                id,
            };
            assert_eq!(pick, Some(expected));
        }
    }
}
