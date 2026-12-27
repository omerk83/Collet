//! Drawing sheets written out: PDF (vectors and searchable text, at true size) and DXF.
//!
//! What is on a sheet comes as [`Item`](collet_drawing::Item)s in millimetres; this crate only
//! turns them into the two formats (ADR-0059).

mod dxf_out;
mod flat_out;
mod pdf;

pub use dxf_out::dxf;
pub use flat_out::{flat_bounds, flat_dxf};
pub use pdf::pdf;

use collet_drawing::Item;

/// One sheet to write.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    /// The sheet's name.
    pub name: &'a str,
    /// Paper width, millimetres.
    pub width: f64,
    /// Paper height.
    pub height: f64,
    /// What is on it.
    pub items: &'a [Item],
}

/// Why a file could not be made.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The built-in font could not be read or cut down.
    #[error("the built-in font: {0}")]
    Font(String),
    /// The DXF writer failed.
    #[error("writing DXF: {0}")]
    Dxf(#[from] dxf::DxfError),
    /// The unit is not a length.
    #[error("`{0}` is not a unit of length")]
    Unit(&'static str),
    /// There is nothing to write.
    #[error("there is nothing to write")]
    Empty,
    /// A sheet's size is not a size.
    #[error("sheet `{0}` has no usable size")]
    Size(String),
}

fn check(pages: &[Page<'_>]) -> Result<(), ExportError> {
    if pages.is_empty() {
        return Err(ExportError::Empty);
    }
    let fine = |x: f64| x.is_finite() && x > 0.0 && x <= 5000.0;
    match pages.iter().find(|p| !fine(p.width) || !fine(p.height)) {
        Some(p) => Err(ExportError::Size(p.name.to_owned())),
        None => Ok(()),
    }
}
