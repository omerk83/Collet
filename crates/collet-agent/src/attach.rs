//! Files the person attaches to a request: photos, hand sketches and drawing PDFs.
//!
//! An [`Attachment`] is read once, when it is attached, and goes to the model as an `image` or
//! `document` content block. A picture is turned upright (phone photos say how in their EXIF
//! data, which the model does not read) and scaled to what the model can use. The kind of a
//! file is told by its first bytes, not its name.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use serde_json::{Value, json};

use crate::provider::{Message, Role};

/// The most files one request may carry.
pub const MAX_FILES: usize = 8;

/// The most bytes of attachments one request to the model carries, earlier ones included.
/// Base64 makes a third more, under the service's limit for a request with a PDF (32 MB).
pub const MAX_TOTAL: usize = 20 << 20;

/// The longest side a picture is sent with, in pixels: what Claude can use.
pub const LONG_EDGE: u32 = 2576;

/// The most bytes a picture is sent with.
const MAX_PICTURE: usize = 3 << 20;

/// The largest file that is read at all.
const MAX_FILE: u64 = 40 << 20;

/// What a dropped block of an earlier request is replaced by.
const DROPPED: &str = "(An earlier attachment is no longer included.)";

/// One attached file, ready to be sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The file's name, without its folder.
    pub name: String,
    media: &'static str,
    data: Arc<[u8]>,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Attachment({}, {}, {} bytes)",
            self.name,
            self.media,
            self.data.len()
        )
    }
}

impl Attachment {
    /// Reads the file at `path`. `Err` is a sentence for the person.
    pub fn load(path: &Path) -> Result<Attachment, String> {
        let name = path
            .file_name()
            .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        let cannot = |e: std::io::Error| format!("{name} cannot be read: {e}");
        if std::fs::metadata(path).map_err(cannot)?.len() > MAX_FILE {
            return Err(format!("{name} is larger than {} MB.", MAX_FILE >> 20));
        }
        let bytes = std::fs::read(path).map_err(cannot)?;
        Attachment::from_bytes(&name, bytes)
    }

    /// As [`Attachment::load`] for bytes already read.
    pub fn from_bytes(name: &str, bytes: Vec<u8>) -> Result<Attachment, String> {
        let (media, data) = if bytes.starts_with(b"%PDF-") {
            if bytes.len() > MAX_TOTAL {
                return Err(format!(
                    "{name} is larger than {} MB. Attach fewer pages.",
                    MAX_TOTAL >> 20
                ));
            }
            ("application/pdf", bytes)
        } else {
            let format = match image::guess_format(&bytes) {
                Ok(f @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) => f,
                _ => {
                    return Err(format!(
                        "{name} is not a PNG, JPEG or WebP picture or a PDF. Save a HEIC \
                         photo as JPEG first."
                    ));
                }
            };
            picture(bytes, format).map_err(|e| format!("{name} cannot be read: {e}"))?
        };
        Ok(Attachment {
            name: name.to_owned(),
            media,
            data: data.into(),
        })
    }

    /// The media type it is sent as.
    pub fn media_type(&self) -> &'static str {
        self.media
    }

    /// The bytes that are sent.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// True for a PDF.
    pub fn is_pdf(&self) -> bool {
        self.media == "application/pdf"
    }

    /// The content block for the model.
    pub fn block(&self) -> Value {
        let source = json!({"type": "base64", "media_type": self.media,
                            "data": crate::base64::encode(&self.data)});
        if self.is_pdf() {
            json!({"type": "document", "source": source, "title": self.name})
        } else {
            json!({"type": "image", "source": source})
        }
    }
}

/// A picture turned upright and no larger than the model can use: its media type and bytes.
fn picture(bytes: Vec<u8>, format: ImageFormat) -> image::ImageResult<(&'static str, Vec<u8>)> {
    let mut decoder = ImageReader::with_format(Cursor::new(&bytes), format).into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    let small = picture.width().max(picture.height()) <= LONG_EDGE;
    if small && orientation == Orientation::NoTransforms && bytes.len() <= MAX_PICTURE {
        let media = match format {
            ImageFormat::Png => "image/png",
            ImageFormat::WebP => "image/webp",
            _ => "image/jpeg",
        };
        return Ok((media, bytes));
    }
    picture.apply_orientation(orientation);
    if !small {
        picture = picture.resize(LONG_EDGE, LONG_EDGE, FilterType::CatmullRom);
    }
    // A drawing or a screenshot stays sharp as PNG, if that is not too large.
    if format == ImageFormat::Png {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, ImageFormat::Png)?;
        if out.get_ref().len() <= MAX_PICTURE {
            return Ok(("image/png", out.into_inner()));
        }
    }
    // JPEG has no transparency: what was clear becomes white, as on paper.
    let mut rgba = picture.into_rgba8();
    for pixel in rgba.pixels_mut() {
        let alpha = u32::from(pixel.0[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
    }
    let rgb = DynamicImage::ImageRgba8(rgba).into_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 88).encode_image(&rgb)?;
    Ok(("image/jpeg", out))
}

/// True for a block that carries an attached file.
pub(crate) fn is_attachment(block: &Value) -> bool {
    matches!(block["type"].as_str(), Some("image" | "document"))
}

/// Keeps the attachments of `history` within [`MAX_TOTAL`], `reserved` bytes of which the new
/// request takes: the oldest ones become a line that says they are gone.
pub fn trim_history(history: &mut [Message], reserved: usize) {
    let mut left = MAX_TOTAL.saturating_sub(reserved);
    for message in history.iter_mut().rev() {
        if message.role != Role::User {
            continue;
        }
        for block in message.content.iter_mut().rev() {
            if !is_attachment(block) {
                continue;
            }
            let size = block["source"]["data"].as_str().map_or(0, str::len) / 4 * 3;
            match left.checked_sub(size) {
                Some(rest) => left = rest,
                None => {
                    left = 0;
                    *block = json!({"type": "text", "text": DROPPED});
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(width, height)
            .write_to(&mut out, ImageFormat::Png)
            .expect("writes");
        out.into_inner()
    }

    fn size(a: &Attachment) -> (u32, u32) {
        let picture = image::load_from_memory(a.bytes()).expect("a picture");
        (picture.width(), picture.height())
    }

    #[test]
    fn a_small_picture_is_sent_as_it_is_and_a_large_one_scaled() {
        let bytes = png(40, 20);
        let small = Attachment::from_bytes("a.png", bytes.clone()).expect("loads");
        assert_eq!(small.bytes(), bytes);
        assert_eq!(small.block()["type"], "image");
        assert_eq!(small.block()["source"]["media_type"], "image/png");

        let large = Attachment::from_bytes("b.png", png(5152, 1000)).expect("loads");
        assert_eq!(size(&large), (LONG_EDGE, 500));
    }

    #[test]
    fn a_photo_is_turned_upright() {
        // A 40 x 20 JPEG whose EXIF data says it is to be turned a quarter.
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&DynamicImage::new_rgb8(40, 20))
            .expect("writes");
        let exif: &[u8] = &[
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42, 0, 0, 0, 8, 0,
            1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
        ];
        jpeg.splice(2..2, exif.iter().copied());
        let photo = Attachment::from_bytes("p.jpg", jpeg).expect("loads");
        assert_eq!(size(&photo), (20, 40));
        assert_eq!(photo.media_type(), "image/jpeg");
    }

    #[test]
    fn a_pdf_is_a_document_and_other_files_are_refused() {
        let pdf = Attachment::from_bytes("d.pdf", b"%PDF-1.7 x".to_vec()).expect("loads");
        assert!(pdf.is_pdf());
        assert_eq!(pdf.block()["type"], "document");
        assert_eq!(pdf.block()["title"], "d.pdf");
        let error = Attachment::from_bytes("x.step", b"ISO-10303-21;".to_vec()).expect_err("no");
        assert!(error.contains("x.step"), "{error}");
    }

    #[test]
    fn the_oldest_attachments_give_way() {
        let block = |megabytes: usize| json!({"type": "image", "source": {"data": "A".repeat((megabytes << 20) / 3 * 4)}});
        let user = |b: Value| Message {
            role: Role::User,
            content: vec![b],
        };
        let mut history = vec![user(block(8)), user(block(8)), user(block(8))];
        trim_history(&mut history, 0);
        assert_eq!(history[0].content[0]["text"], DROPPED);
        assert_eq!(history[1].content[0]["type"], "image");
        assert_eq!(history[2].content[0]["type"], "image");
        trim_history(&mut history, 10 << 20);
        assert_eq!(history[1].content[0]["type"], "text");
        assert_eq!(history[2].content[0]["type"], "image");
    }
}
