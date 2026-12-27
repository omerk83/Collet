//! The 3D view.
//!
//! This crate draws and forwards input; it holds no model logic (architecture §2).
//!
//! - [`camera`]: where the eye is and how it moves.
//! - [`navigation`]: which mouse gesture does what, per preset (SolidWorks, Onshape, Blender).
//! - [`scene`]: a kernel mesh turned into what the renderer draws.
//! - [`renderer`]: bodies drawn shaded with their edges into a texture, with wgpu.

pub mod camera;
pub mod navigation;
pub mod renderer;
pub mod scene;

/// The mesh a kernel gives for a body; [`BodyGeometry::of`] takes it.
pub use collet_kernel_api::Mesh;

pub use camera::{Bounds, Camera, Projection, StandardView};
pub use navigation::{Action, Button, Modifiers, OrbitStyle, Pointer, Preset};
pub use renderer::{Filter, Kind, Mark, Pick, Renderer, Style};
pub use scene::{BodyGeometry, LineVertex, PointVertex, Vertex};
