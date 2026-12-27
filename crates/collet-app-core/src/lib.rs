//! The application without a window.
//!
//! Everything a front end needs sits behind [`Session`]: the UI, the command-line runner, the
//! agent and the MCP server all drive the same object, so none of them can do something the
//! others cannot.

mod beads;
pub mod bend_presets;
pub mod compare;
mod delta;
mod drawer;
mod drawing;
pub mod export;
pub mod library;
pub mod lock;
pub mod measure;
pub mod merge_view;
pub mod modeling;
pub mod package;
mod placed;
pub mod presets;
pub mod preview;
pub mod printcheck;
pub mod readable;
pub mod scripts;
mod section;
pub mod session;
mod sheet_checks;
pub mod slicer;
pub mod table_file;
mod threads;
mod versions;
mod view_spec;

pub use beads::weld_bead_edges;
pub use collet_commands::builtin::drawing::{SheetTexts, TitleBlocks};
pub use collet_commands::{Actor, Kind as CommandKind, UndoEntry};
pub use collet_doc::drawing::formats;
pub use collet_doc::drawing::picture::{self, SheetPicture};
/// Who runs a command: the person, the command line, the agent.
pub use collet_doc::materials;
pub use collet_doc::{Assembly, Component, ExplodeStep, LinearStep, Mate, Pattern, PatternShape};
pub use collet_doc::{
    Drawing, ORIENTATIONS, PROJECTIONS, Scale, Sheet, SheetFormat, SheetLine, SheetText,
    Tolerances, View, ViewDisplay, ViewSource,
};
pub use collet_drawing::raster;
pub use collet_features::{
    FrameLoad, FramePlan, FrameSpec, HoleDims, MemberCheck, hole_dims, plan_frame,
};
pub use collet_kernel_api::Mesh;
pub use collet_mate::BodyState;
pub use session::checks::PendingCheck;
/// The history's types, for the layers above that may not depend on `collet-vcs`.
pub mod vcs {
    pub use collet_vcs::{
        Branch, Conflict, Entry, EntryId, Resolution, Side, Version, VersionStore,
    };
}
pub use collet_commands::Snapshot;
pub use collet_commands::builtin::flat::BendTableRow;
pub use collet_doc::{EntityKind, PROJECT_FILE, Pose};
pub use collet_drawing::{Align, Angle, Item as SheetItem, Label, Pen, Piece, section_side};
pub use collet_drawing::{Arrow, CentreLine, CentreMark, Drawn, Options, Stroke, Style};
pub use collet_export::flat_bounds;
pub use collet_kernel_api::{BendRule, FlatBend, FlatBoundary, FlatCurve, FlatEdge, FlatPattern};
pub use collet_kernel_api::{EdgeId, FaceId, Item, VertexId};
pub use collet_rebuild::{Body, Param, ParamKind, Status};
pub use delta::Delta;
pub use drawer::DrawnView;
pub use drawing::{DrawingJob, DrawingModel, ModelBody, ProjectedView, ViewSubject};
pub use lock::{LockError, ProjectLock};
pub use modeling::{
    DisplayBody, Entity, KernelChoice, KindInfo, Modeler, Picked, body_name, feature_set,
    parse_colour, registry, registry_with,
};
pub use package::{
    ASSEMBLY_EXTENSION, DRAWING_EXTENSION, EXTENSION, PackageError, is_assembly, is_drawing,
    is_package,
};
pub use preview::{Built, PreviewJob, Previewer};
pub use scripts::{
    Available, PackageInfo, PackageState, ScriptInfo, SharedKinds, open_with_system,
    registry_packages,
};
pub use section::CutFace;
pub use session::assembly::{AssemblyDisplay, AssemblyState, Instance, Problem, ProblemKind};
pub use session::collision::{Collisions, Guarded};
pub use session::context::{external_planes, external_references};
pub use session::dimensions::{
    DimensionJob, DimensionView, SheetAnnotation, SheetDimension, SheetPart, ViewTarget, extent,
    items_of, read_annotations, read_dimensions, view_targets,
};
pub use session::drag::{MatePreview, Mechanism, Motion};
pub use session::drawing::TitleJob;
pub use session::flat_pattern::FlatSheet;
pub use session::recovery::{Recovery, has_recovery};
pub use session::sheet_views::{CutLine, SheetViewInfo, view_options};
pub use session::solve::{MateOutcome, Solved, pose_of, transform_of};
pub use session::tables::{SheetBalloon, SheetTable, SheetTables, Suggestions, TableJob};
pub use session::{Display, MergeReport, Session, SessionError};
pub use view_spec::ViewSpec;
