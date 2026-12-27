//! The built-in features.
//!
//! Each is a [`FeatureKind`](collet_rebuild::FeatureKind) written against
//! [`ModelingApi`](collet_rebuild::ModelingApi) and nothing else: this crate cannot reach the
//! kernel, which the layer check enforces. Whatever a built-in can do, a script can do.

mod axis;
mod base_flange;
mod blend;
mod bodies;
mod closed_corner;
mod coil;
mod combine;
mod convert_to_sheet;
mod corner_relief;
mod csys;
mod delete_body;
mod direct_edit;
mod draft;
mod edge_flange;
mod edge_wall;
mod extrude;
mod face_fillet;
mod fields;
mod full_round;
mod hem;
mod hole;
mod import;
mod insert_part;
mod jog;
mod loft;
mod mirror;
mod miter_flange;
mod move_body;
mod pattern;
mod plane;
mod ref_point;
mod reference;
mod revolve;
mod rib;
mod sheet;
mod sheet_line;
mod shell;
mod sketch;
mod sketch3d;
mod sketched_bend;
mod split;
mod sweep;
mod thin;
mod thread;
mod weldment;

use std::sync::Arc;

use collet_rebuild::FeatureSet;

pub use axis::Axis;
pub use base_flange::BaseFlange;
pub use blend::{Chamfer, Fillet};
pub use closed_corner::ClosedCorner;
pub use coil::Coil;
pub use combine::Combine;
pub use convert_to_sheet::ConvertToSheet;
pub use corner_relief::CornerRelief;
pub use csys::Csys;
pub use delete_body::DeleteBody;
pub use direct_edit::{DeleteFace, MoveFace};
pub use draft::Draft;
pub use edge_flange::EdgeFlange;
pub use extrude::Extrude;
pub use face_fillet::FaceFillet;
pub use full_round::FullRound;
pub use hem::Hem;
pub use hole::{
    Hole, HoleDims, HoleFacts, TappedHole, TappedHoles, hole_dims, hole_facts, tapped_holes,
};
pub use import::Import;
pub use insert_part::InsertPart;
pub use jog::Jog;
pub use loft::Loft;
pub use mirror::Mirror;
pub use miter_flange::MiterFlange;
pub use move_body::MoveBody;
pub use pattern::Pattern;
pub use plane::RefPlane;
pub use ref_point::RefPoint;
pub use revolve::Revolve;
pub use rib::Rib;
pub use shell::Shell;
pub use sketch::SketchFeature;
pub use sketch3d::Sketch3dFeature;
pub use sketched_bend::SketchedBend;
pub use split::Split;
pub use sweep::Sweep;
pub use thread::{THREAD_DEPTH, Thread, coarse_pitch};
pub use weldment::{
    BEAD_TYPE, EndCap, FrameLoad, FramePlan, FrameSpec, Gusset, MEMBER_TYPE, MemberCheck,
    StructuralMember, TrimExtend, WeldBead, flat_sides, member_size, plan_frame, section_reach,
};

/// All built-in feature types.
pub fn builtin() -> FeatureSet {
    FeatureSet::new()
        .with(Arc::new(SketchFeature))
        .with(Arc::new(Sketch3dFeature))
        .with(Arc::new(Extrude))
        .with(Arc::new(Revolve))
        .with(Arc::new(Rib))
        .with(Arc::new(Fillet))
        .with(Arc::new(Chamfer))
        .with(Arc::new(Shell))
        .with(Arc::new(Draft))
        .with(Arc::new(MoveFace))
        .with(Arc::new(DeleteFace))
        .with(Arc::new(Pattern))
        .with(Arc::new(Mirror))
        .with(Arc::new(Sweep))
        .with(Arc::new(Coil))
        .with(Arc::new(Loft))
        .with(Arc::new(Thread))
        .with(Arc::new(Split))
        .with(Arc::new(Combine))
        .with(Arc::new(DeleteBody))
        .with(Arc::new(MoveBody))
        .with(Arc::new(InsertPart))
        .with(Arc::new(FullRound))
        .with(Arc::new(FaceFillet))
        .with(Arc::new(Hole))
        .with(Arc::new(Import))
        .with(Arc::new(RefPlane))
        .with(Arc::new(Axis))
        .with(Arc::new(RefPoint))
        .with(Arc::new(Csys))
        .with(Arc::new(BaseFlange))
        .with(Arc::new(EdgeFlange))
        .with(Arc::new(Hem))
        .with(Arc::new(MiterFlange))
        .with(Arc::new(CornerRelief))
        .with(Arc::new(ClosedCorner))
        .with(Arc::new(Jog))
        .with(Arc::new(SketchedBend))
        .with(Arc::new(ConvertToSheet))
        .with(Arc::new(StructuralMember))
        .with(Arc::new(TrimExtend))
        .with(Arc::new(EndCap))
        .with(Arc::new(Gusset))
        .with(Arc::new(WeldBead))
}
