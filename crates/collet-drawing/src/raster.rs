//! The pixels of a sheet format's picture.

use collet_doc::drawing::picture;
use image::ImageReader;

/// A picture's pixels, rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Red, green, blue and opacity of each.
    pub rgba: Vec<u8>,
}

/// The pixels of [`collet_doc::drawing::picture::SheetPicture::data`].
pub fn raster(data: &str) -> Result<Raster, String> {
    // The size is checked from the header first, so that nothing huge is decoded.
    let (file, _, _) = picture::read(data)?;
    let image = ImageReader::new(std::io::Cursor::new(file))
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| format!("a picture cannot be read: {e}"))?
        .into_rgba8();
    Ok(Raster {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}
