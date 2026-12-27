//! A picture on a sheet format, such as a company logo: a PNG or JPEG file kept whole inside
//! the format, so that a drawing and a saved format need no other file.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::Object;

/// The largest picture file a format holds, bytes.
pub const MAX_BYTES: usize = 1 << 20;
/// The most pixels along a side.
pub const MAX_SIDE: u32 = 4096;

/// A picture and where it goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SheetPicture {
    /// The lower-left corner.
    pub at: [f64; 2],
    /// Width on the paper, millimetres.
    pub width: f64,
    /// Height on the paper, millimetres.
    pub height: f64,
    /// The PNG or JPEG file, in base64.
    pub data: String,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// `file` as [`SheetPicture::data`] holds it.
pub fn encode(file: &[u8]) -> String {
    STANDARD.encode(file)
}

/// The file in `data`, and its width and height in pixels. Refuses what is not a PNG or a
/// JPEG, or is larger than a format holds. Only the header is read.
pub fn read(data: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let too_large = || {
        format!(
            "a picture holds at most {} KB and {MAX_SIDE} pixels a side; make it smaller",
            MAX_BYTES / 1024
        )
    };
    if data.len() > MAX_BYTES.div_ceil(3) * 4 {
        return Err(too_large());
    }
    let file = STANDARD
        .decode(data)
        .map_err(|e| format!("a picture's data is not base64: {e}"))?;
    let (width, height) = png_size(&file)
        .or_else(|| jpeg_size(&file))
        .ok_or("a picture must be a PNG or JPEG file")?;
    if file.len() > MAX_BYTES || width > MAX_SIDE || height > MAX_SIDE {
        return Err(too_large());
    }
    if width == 0 || height == 0 {
        return Err("the picture has no pixels".to_owned());
    }
    Ok((file, width, height))
}

fn png_size(file: &[u8]) -> Option<(u32, u32)> {
    let header = file.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    // The first chunk is IHDR: length, name, width, height.
    let number = |at: usize| Some(u32::from_be_bytes(header.get(at..at + 4)?.try_into().ok()?));
    (header.get(4..8)? == b"IHDR").then_some(())?;
    Some((number(8)?, number(12)?))
}

fn jpeg_size(file: &[u8]) -> Option<(u32, u32)> {
    let mut rest = file.strip_prefix(b"\xff\xd8")?;
    loop {
        while rest.first() == Some(&0xff) && rest.get(1) == Some(&0xff) {
            rest = &rest[1..];
        }
        let [0xff, marker, a, b] = *rest.first_chunk::<4>()? else {
            return None;
        };
        // A frame header: precision, height, width.
        if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
            let s = rest.get(5..9)?;
            let height = u16::from_be_bytes([s[0], s[1]]);
            let width = u16::from_be_bytes([s[2], s[3]]);
            return Some((width.into(), height.into()));
        }
        let length = usize::from(u16::from_be_bytes([a, b]));
        rest = rest.get(2 + length..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_read_from_the_header_and_other_files_are_refused() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 44, 0, 0, 0, 100]);
        assert_eq!(read(&encode(&png)).map(|r| (r.1, r.2)), Ok((300, 100)));
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2];
        jpeg.extend([0xff, 0xc0, 0, 11, 8, 0, 50, 0, 200]);
        assert_eq!(read(&encode(&jpeg)).map(|r| (r.1, r.2)), Ok((200, 50)));
        assert!(read(&encode(b"GIF89a")).is_err());
        assert!(read("not base64!").is_err());
        assert!(read(&"A".repeat(2 * MAX_BYTES)).is_err());
        png[18] = 0xff;
        assert!(read(&encode(&png)).is_err());
    }
}
