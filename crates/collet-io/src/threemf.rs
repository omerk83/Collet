//! 3MF: a zip with one `3dmodel.model` XML file, one object per body, named after the body.
//!
//! Written by hand on the `zip` crate already in the tree (docs/research/block-3-checks.md
//! §4): stored entries, a fixed time stamp and a fixed entry order, so the same bodies always
//! give the same bytes.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::{Body, IoError, triangles};

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\
</Types>";

const RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" \
Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\
</Relationships>";

/// Text for an XML attribute value: the five special characters escaped, characters XML 1.0
/// cannot hold at all (control characters) replaced by a space.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Writes `bodies` as a 3MF file with one object per body, in the order given, and one build
/// item per object. Units are millimetres. Vertices at the same position are shared, as the
/// format wants for a closed mesh; triangles that collapse to a line are dropped.
pub fn write_3mf(title: &str, bodies: &[Body<'_>]) -> Result<Vec<u8>, IoError> {
    if bodies.is_empty() {
        return Err(IoError::Empty);
    }
    let mut model = String::new();
    model.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    model.push_str(
        "<model unit=\"millimeter\" xml:lang=\"en-US\" \
         xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
    );
    let _ = writeln!(model, "<metadata name=\"Application\">Collet</metadata>");
    let _ = writeln!(
        model,
        "<metadata name=\"Title\">{}</metadata>",
        escape(title)
    );
    model.push_str("<resources>\n");
    for (i, body) in bodies.iter().enumerate() {
        let id = i + 1;
        let _ = writeln!(
            model,
            "<object id=\"{id}\" name=\"{}\" type=\"model\"><mesh>",
            escape(body.name)
        );
        // Weld by position to a millionth of a millimetre.
        let key = |p: [f64; 3]| p.map(|c| (c * 1e6).round() as i64);
        let mut index: BTreeMap<[i64; 3], usize> = BTreeMap::new();
        let mut vertices: Vec<[f64; 3]> = Vec::new();
        let mut faces: Vec<[usize; 3]> = Vec::new();
        for corners in triangles(body.name, body.mesh)? {
            let mut ids = [0usize; 3];
            for (slot, p) in ids.iter_mut().zip(corners) {
                *slot = *index.entry(key(p)).or_insert_with(|| {
                    vertices.push(p);
                    vertices.len() - 1
                });
            }
            if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
                faces.push(ids);
            }
        }
        model.push_str("<vertices>\n");
        for [x, y, z] in &vertices {
            let _ = writeln!(model, "<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>");
        }
        model.push_str("</vertices>\n<triangles>\n");
        for [a, b, c] in &faces {
            let _ = writeln!(model, "<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>");
        }
        model.push_str("</triangles>\n</mesh></object>\n");
    }
    model.push_str("</resources>\n<build>\n");
    for i in 0..bodies.len() {
        let _ = writeln!(model, "<item objectid=\"{}\"/>", i + 1);
    }
    model.push_str("</build>\n</model>\n");

    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let failed = |e: &dyn std::fmt::Display| IoError::Zip(e.to_string());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELS),
        ("3D/3dmodel.model", model.as_str()),
    ] {
        zip.start_file(name, options).map_err(|e| failed(&e))?;
        zip.write_all(text.as_bytes()).map_err(|e| failed(&e))?;
    }
    Ok(zip.finish().map_err(|e| failed(&e))?.into_inner())
}
