//! Drawings (Block 8). Also fills title blocks ([`fill`]).
//!
//! A dimension on a drawing view is stored as the *name* of what it is attached to, never as a
//! line number or a place on the sheet (ADR-0058). This crate holds those references
//! ([`Anchor`]), finds them in a freshly projected view ([`ViewLines::find`]) and reads the
//! value of a dimension from the model ([`ViewLines::measure`]).
//!
//! What goes on a sheet, ready to be drawn or written out, is a list of [`Item`]s.

mod anchor;
mod annotate;
mod draw;
mod fits;
mod flat;
mod hatch;
mod lines;
mod measure;
mod place;
mod raster;
mod region;
mod sheet;
mod side;
mod symbols;
mod table;
mod text;
mod thread;
mod title;
mod views;

pub use anchor::{Anchor, AnchorError};
pub use annotate::{Layout, corner, dimension_items};
pub use draw::{Arrow, CentreLine, CentreMark, Drawn, Options, Stroke, Style, Tangent, draw};
pub use fits::{Limits, limits};
pub use flat::{BendEntry, bend_entries, bend_label, flat_drawn, flat_geometry, turned_over};
pub use hatch::{Pattern, hatch, lining};
pub use lines::{Found, Shape, ViewLines};
pub use measure::{Dimension, Of, Reading, Unreadable, read};
pub use place::{Bounds, Taken, clear_place, place};
pub use raster::{Raster, raster};
pub use region::{Gap, Region, broken_point};
pub use sheet::{Align, FONT, Item, Label, Pen, Piece, ViewFrame, format_items, view_items};
pub use side::Side;
pub use symbols::{FrameRow, Mark, WeldSign, mark_items};
pub use table::{Tip, balloon_items, balloon_radius, grid_items};
pub use text::{
    Figure, HoleNote, ThreadNote, Written, angle, default_precision, hole_note, length, write,
};
pub use thread::Thread;
pub use title::{ModelFacts, fill, wants_mass};
pub use views::{Angle, Orientation, Placement, auxiliary, named, projected, section_side, up};
