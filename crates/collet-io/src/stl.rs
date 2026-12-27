//! STL: a soup of triangles with no names, so all bodies share one solid.

use collet_kernel_api::{P3, V3};

use crate::{Body, IoError, triangles};

/// The unit normal of a triangle (zero for a degenerate one).
fn normal([a, b, c]: [P3; 3]) -> V3 {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if length > 0.0 {
        [n[0] / length, n[1] / length, n[2] / length]
    } else {
        [0.0; 3]
    }
}

fn all(bodies: &[Body<'_>]) -> Result<Vec<[P3; 3]>, IoError> {
    if bodies.is_empty() {
        return Err(IoError::Empty);
    }
    let mut out = Vec::new();
    for body in bodies {
        out.extend(triangles(body.name, body.mesh)?);
    }
    Ok(out)
}

/// Binary STL: an 80-byte header carrying `label`, the triangle count, then 50 bytes per
/// triangle. Units are the document's (millimetres).
pub fn write_stl_binary(label: &str, bodies: &[Body<'_>]) -> Result<Vec<u8>, IoError> {
    let triangles = all(bodies)?;
    let mut out = Vec::with_capacity(84 + 50 * triangles.len());
    let mut header = [b' '; 80];
    // A binary file must not start with "solid": some readers would take it for ASCII.
    let text: String = format!("Collet {label}")
        .chars()
        .filter(char::is_ascii)
        .collect();
    let bytes = text.as_bytes();
    let n = bytes.len().min(80);
    header[..n].copy_from_slice(&bytes[..n]);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    for triangle in &triangles {
        for c in normal(*triangle) {
            out.extend_from_slice(&(c as f32).to_le_bytes());
        }
        for point in triangle {
            for c in point {
                out.extend_from_slice(&(*c as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    Ok(out)
}

/// ASCII STL: one `solid` named `label`.
pub fn write_stl_ascii(label: &str, bodies: &[Body<'_>]) -> Result<Vec<u8>, IoError> {
    use std::fmt::Write as _;
    let triangles = all(bodies)?;
    // The name is one line: newlines would end it early.
    let label: String = label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = String::new();
    let _ = writeln!(out, "solid {label}");
    for triangle in &triangles {
        let n = normal(*triangle);
        let _ = writeln!(out, "  facet normal {:e} {:e} {:e}", n[0], n[1], n[2]);
        let _ = writeln!(out, "    outer loop");
        for p in triangle {
            // Shortest text that reads back as the same f32, as a binary file would hold.
            let _ = writeln!(
                out,
                "      vertex {:e} {:e} {:e}",
                p[0] as f32, p[1] as f32, p[2] as f32
            );
        }
        let _ = writeln!(out, "    endloop");
        let _ = writeln!(out, "  endfacet");
    }
    let _ = writeln!(out, "endsolid {label}");
    Ok(out.into_bytes())
}

/// Reads a binary or ASCII STL back into triangles (for tests and for checking a file).
pub fn parse_stl(bytes: &[u8]) -> Result<Vec<[P3; 3]>, IoError> {
    let bad = |m: &str| IoError::Parse(m.to_owned());
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if bytes.len() == 84 + 50 * count {
            let f = |at: usize| {
                f64::from(f32::from_le_bytes([
                    bytes[at],
                    bytes[at + 1],
                    bytes[at + 2],
                    bytes[at + 3],
                ]))
            };
            return Ok((0..count)
                .map(|i| {
                    let base = 84 + 50 * i + 12;
                    let p =
                        |k: usize| [f(base + 12 * k), f(base + 12 * k + 4), f(base + 12 * k + 8)];
                    [p(0), p(1), p(2)]
                })
                .collect());
        }
    }
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not a binary STL and not text"))?;
    if !text.trim_start().starts_with("solid") {
        return Err(bad("not an STL file"));
    }
    let mut points = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("vertex") {
            let mut c = [0.0; 3];
            for slot in &mut c {
                *slot = words
                    .next()
                    .and_then(|w| w.parse().ok())
                    .ok_or_else(|| bad("a vertex line has no three numbers"))?;
            }
            points.push(c);
        }
    }
    if points.len() % 3 != 0 {
        return Err(bad("the vertices do not make whole triangles"));
    }
    Ok(points.chunks(3).map(|t| [t[0], t[1], t[2]]).collect())
}
