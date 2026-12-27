//! DXF (R2000, millimetres): one sheet to a file, one layer for each line type. Layers carry
//! the line type; the `dxf` crate cannot set a line weight.
//!
//! Text stays text, so that it can be read and changed. `⌀` is written as `%%c`; the symbols
//! DXF has no code for are lines.

use collet_drawing::{Align, Item, Label, Pen, Piece};
use dxf::Drawing;
use dxf::entities::{Arc, Circle, Entity, EntityType, Line, LwPolyline, Solid, Text};
use dxf::enums::{AcadVersion, HorizontalTextJustification, Units};
use dxf::tables::{Layer, LineType, Style};
use dxf::{LwPolylineVertex, Point};

use crate::{ExportError, Page, check};

const TEXT_LAYER: &str = "TEXT";
const TEXT_STYLE: &str = "COLLET";

fn layer(pen: Pen) -> &'static str {
    match pen {
        Pen::Border => "BORDER",
        Pen::Frame => "FRAME",
        Pen::Visible => "VISIBLE",
        Pen::Phantom => "PHANTOM",
        Pen::Hidden => "HIDDEN",
        Pen::Centre => "CENTER",
        Pen::Dimension => "DIMENSION",
        Pen::Hatch => "HATCH",
        Pen::Cutting => "CUTTING",
    }
}

/// The line type's name; continuous pens share one.
fn line_type(pen: Pen) -> &'static str {
    match pen {
        Pen::Phantom | Pen::Cutting => "PHANTOM",
        Pen::Hidden => "HIDDEN",
        Pen::Centre => "CENTER",
        _ => "CONTINUOUS",
    }
}

fn tables(out: &mut Drawing) {
    for pen in [Pen::Frame, Pen::Phantom, Pen::Hidden, Pen::Centre] {
        let dashes = pen.dashes();
        out.add_line_type(LineType {
            name: line_type(pen).to_owned(),
            element_count: dashes.len() as i32,
            total_pattern_length: dashes.iter().sum(),
            // Drawn lengths are positive, gaps negative.
            dash_dot_space_lengths: dashes
                .iter()
                .enumerate()
                .map(|(i, d)| if i % 2 == 0 { *d } else { -*d })
                .collect(),
            ..LineType::default()
        });
    }
    for pen in Pen::ALL {
        out.add_layer(Layer {
            name: layer(pen).to_owned(),
            line_type_name: line_type(pen).to_owned(),
            ..Layer::default()
        });
    }
    out.add_layer(Layer {
        name: TEXT_LAYER.to_owned(),
        ..Layer::default()
    });
    out.add_style(Style {
        name: TEXT_STYLE.to_owned(),
        // Metric-compatible with the Liberation Sans the sheet was laid out in.
        primary_font_file_name: "arial.ttf".to_owned(),
        ..Style::default()
    });
}

pub(crate) fn point(p: [f64; 2]) -> Point {
    Point::new(p[0], p[1], 0.0)
}

pub(crate) fn add(out: &mut Drawing, layer: &str, specific: EntityType) {
    let mut entity = Entity::new(specific);
    entity.common.layer = layer.to_owned();
    out.add_entity(entity);
}

pub(crate) fn polyline(out: &mut Drawing, layer: &str, points: &[[f64; 2]]) {
    if points.len() < 2 {
        return;
    }
    let vertices = points
        .iter()
        .map(|p| LwPolylineVertex {
            x: p[0],
            y: p[1],
            ..LwPolylineVertex::default()
        })
        .collect();
    let line = LwPolyline {
        vertices,
        ..LwPolyline::default()
    };
    add(out, layer, EntityType::LwPolyline(line));
}

/// Text as DXF spells it. `%%` starts a control code, so a literal pair is broken up.
fn coded(text: &str) -> String {
    text.replace("%%", "% %")
        .replace('⌀', "%%c")
        .replace('°', "%%d")
        .replace('±', "%%p")
}

fn text(out: &mut Drawing, label: &Label, value: String, at: [f64; 2], align: Align) {
    let mut entity = Text {
        location: point(at),
        text_height: label.height,
        value,
        rotation: label.angle.to_degrees(),
        relative_x_scale_factor: label.squeeze(),
        text_style_name: TEXT_STYLE.to_owned(),
        ..Text::default()
    };
    if align != Align::Left {
        entity.horizontal_text_justification = if align == Align::Centre {
            HorizontalTextJustification::Center
        } else {
            HorizontalTextJustification::Right
        };
        entity.second_alignment_point = point(at);
    }
    add(out, TEXT_LAYER, EntityType::Text(entity));
}

fn label(out: &mut Drawing, label: &Label) {
    // With nothing but `⌀` besides letters it is one text, justified as the label is.
    if !label.text.contains(['↧', '⌴', '⌵']) {
        text(out, label, coded(&label.text), label.at, label.align);
        return;
    }
    for piece in label.pieces() {
        match piece {
            Piece::Letters { at, text: letters } => {
                if !letters.trim().is_empty() {
                    text(out, label, coded(&letters), at, Align::Left);
                }
            }
            Piece::Stroke(points) => polyline(out, TEXT_LAYER, &points),
        }
    }
}

/// An arc as DXF holds it; a full turn is a circle. `sweep` is counter-clockwise if positive.
pub(crate) fn arc(center: [f64; 2], radius: f64, start: f64, sweep: f64) -> EntityType {
    if sweep.abs() >= std::f64::consts::TAU - 1e-9 {
        EntityType::Circle(Circle {
            center: point(center),
            radius,
            ..Circle::default()
        })
    } else {
        // DXF arcs go counter-clockwise from the first angle to the second.
        let begin = start.min(start + sweep).to_degrees().rem_euclid(360.0);
        EntityType::Arc(Arc {
            center: point(center),
            radius,
            start_angle: begin,
            end_angle: (begin + sweep.abs().to_degrees()).rem_euclid(360.0),
            ..Arc::default()
        })
    }
}

fn entity(out: &mut Drawing, item: &Item) {
    match item {
        Item::Line { from, to, pen } => add(
            out,
            layer(*pen),
            EntityType::Line(Line {
                p1: point(*from),
                p2: point(*to),
                ..Line::default()
            }),
        ),
        Item::Arc {
            center,
            radius,
            start,
            sweep,
            pen,
        } => {
            add(out, layer(*pen), arc(*center, *radius, *start, *sweep));
        }
        Item::Polyline { points, pen } => polyline(out, layer(*pen), points),
        Item::Fill { points } => {
            // Triangles from the first corner: arrowheads and other convex shapes.
            for pair in points.windows(2).skip(1) {
                let solid = Solid {
                    first_corner: point(points[0]),
                    second_corner: point(pair[0]),
                    third_corner: point(pair[1]),
                    fourth_corner: point(pair[1]),
                    ..Solid::default()
                };
                add(out, layer(Pen::Dimension), EntityType::Solid(solid));
            }
        }
        Item::Text(t) => label(out, t),
        // A DXF file holds no pictures, only links to files beside it; the export says so.
        Item::Picture { .. } => {}
    }
}

/// One sheet as a DXF file, full size in millimetres.
pub fn dxf(page: &Page<'_>) -> Result<Vec<u8>, ExportError> {
    check(std::slice::from_ref(page))?;
    let mut out = Drawing::new();
    out.header.version = AcadVersion::R2000;
    out.header.default_drawing_units = Units::Millimeters;
    out.header.minimum_drawing_extents = Point::origin();
    out.header.maximum_drawing_extents = Point::new(page.width, page.height, 0.0);
    out.header.minimum_drawing_limits = Point::origin();
    out.header.maximum_drawing_limits = Point::new(page.width, page.height, 0.0);
    tables(&mut out);
    for item in page.items {
        entity(&mut out, item);
    }
    let mut bytes = Vec::new();
    out.save(&mut bytes)?;
    Ok(bytes)
}
