//! Foundation types shared by every crate: stable ids, unit-aware quantities and the
//! expression language used by every dimension-like field.
//!
//! This crate depends on nothing else in the workspace and knows nothing about documents,
//! geometry or UI.

pub mod expr;
pub mod id;
pub mod params;
pub mod process;
pub mod shown;
pub mod units;

pub use expr::{EvalError, Expr, ParseError, Scope};
pub use id::{
    AnnotationId, BalloonId, ComponentId, ConfigId, ConstraintId, DimensionId, DocId, EntityId,
    FeatureId, IdError, IdSource, MateId, ParamId, PatternId, PropId, RandomIds, ReqId, SheetId,
    TableId, ViewId,
};
pub use params::{ParamError, evaluate_table, evaluate_table_with};
pub use units::{Dim, Quantity, Unit};
