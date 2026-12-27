//! The document model and its native file format.
//!
//! A [`Project`] is an immutable value: parts and features are shared through `Arc`, so making
//! a changed copy is cheap and an old copy stays valid (this is what undo and preview rely on).
//! Nothing here touches geometry, a kernel or the UI.
//!
//! On disk a project is a folder (architecture.md section 3):
//!
//! ```text
//! project.json                      manifest: name, units, global parameters, document list
//! parts/<dir>/part.json             parameters and the ordered list of feature ids
//! parts/<dir>/features/<id>.<kind>.json   one file per feature
//! parts/<dir>/imports/<sha256>.step         a STEP file a `builtin/import` feature reads
//! assemblies/<dir>/...                      an assembly (see [`assembly`])
//! drawings/<dir>/...                        a drawing (see [`drawing`])
//! ```
//!
//! Format rules, all tested:
//! - loading a project and saving it again writes byte-identical files;
//! - keys this version does not know, and feature types it does not know, are kept verbatim;
//! - every file carries an integer `format`; older formats are migrated forward one step at a
//!   time and newer ones are refused.

pub mod assembly;
pub mod configuration;
pub mod csv;
pub mod drawing;
pub mod equations;
pub mod eval;
pub mod external;
pub mod files;
pub mod json;
pub mod materials;
pub mod model;
pub mod names;
pub mod selection;
pub mod store;
pub mod units;

pub use assembly::{
    ALIGNMENTS, Assembly, Center, Component, ComponentSource, Element, ExplodeStep, LinearStep,
    MATE_KINDS, Mate, Pattern, PatternCopy, PatternShape, Pose, Seen,
};
pub use configuration::{
    BodyOverride, Configuration, DEFAULT_CONFIGURATION, FeatureOverride, apply as configured_part,
};
pub use drawing::annotation::{
    ANNOTATION_KINDS, DrawingAnnotation, FINISH_REMOVAL, Finish, Frame, GTOL_SYMBOLS, Revision,
    WELD_KINDS, WELD_SIDES, Weld,
};
pub use drawing::dimension::{
    DIMENSION_KINDS, DimensionText, DrawingDimension, FIT_SHOWS, TOLERANCE_KINDS, Tolerance,
    anchor_count,
};
pub use drawing::table::{Balloon, DrawingTable, LIST_TYPES, TABLE_KINDS};
pub use drawing::{
    AnchorBody, Break, BrokenOut, DIRECTIONS, Drawing, ORIENTATIONS, Outline, PROJECTIONS, Scale,
    Sheet, SheetFormat, SheetLine, SheetText, Tolerances, View, ViewAnchor, ViewDisplay, ViewKind,
    ViewProjection, ViewSource,
};
pub use equations::{
    Equation, EquationScope, Equations, Global, Place, Report, broken_by, check_dimension_name,
    dimension_names, dimension_users, equations, freeze_dimension_uses, is_sketch,
    materialize_dimension_names, next_dimension_name, rename_dimension_uses, rename_parameter,
    rename_sketch_uses, report,
};
pub use eval::{ParameterValues, parameter_values, values_of};
pub use files::{DiskFiles, Files, MemFiles};
pub use model::{
    BodyLook, DATUMS, DEFAULT_DENSITY, DatumLook, DocEntry, Document, Feature, FeatureType, Freeze,
    Material, Object, PROPERTY_KINDS, Parameter, Part, Project, Property, REQUIREMENT_KINDS,
    Requirement, SketchLook, Units, body_key, is_import_hash,
};
pub use names::{EdgeName, NameError, Piece, Role, Source, TopoName, VertexName};
pub use selection::{
    AnyName, BodyPick, Direction, EntityKind, GeomFilter, Query, Selection, SelectionError,
    SurfaceKind,
};
pub use store::{
    FORMAT, LoadError, Loaded, PROJECT_FILE, SaveError, SaveReport, check_path, is_relative_link,
    load, save, schemas,
};
pub use units::convert_units;
