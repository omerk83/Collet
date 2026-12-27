//! PDF: one page per sheet, the size of its paper, drawn in millimetres.

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use collet_drawing::{FONT, Item, Label, Pen, Piece, Raster};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};
use subsetter::GlyphRemapper;

use crate::{ExportError, Page, check};

/// PDF points in a millimetre.
const POINTS: f64 = 72.0 / 25.4;
const FONT_NAME: Name<'static> = Name(b"F1");
const BASE_NAME: Name<'static> = Name(b"CLLTAA+LiberationSans");

/// The glyphs used so far, numbered as they will be in the embedded subset.
struct Font<'a> {
    font: FontRef<'a>,
    glyphs: GlyphRemapper,
    /// New glyph number to the character it shows and its advance in thousandths of the size.
    used: BTreeMap<u16, (char, f32)>,
    units: f64,
    cap: f64,
}

impl Font<'_> {
    fn new() -> Result<Font<'static>, ExportError> {
        let font = FontRef::new(FONT).map_err(|e| ExportError::Font(e.to_string()))?;
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let units = f64::from(metrics.units_per_em);
        let cap = metrics.cap_height.map_or(0.7 * units, f64::from);
        Ok(Font {
            font,
            glyphs: GlyphRemapper::new(),
            used: BTreeMap::new(),
            units,
            cap,
        })
    }

    fn thousandths(&self, value: f64) -> f32 {
        (value * 1000.0 / self.units) as f32
    }

    /// The two-byte codes that show `text`.
    fn encode(&mut self, text: &str) -> Vec<u8> {
        let map = self.font.charmap();
        let advances = self
            .font
            .glyph_metrics(Size::unscaled(), LocationRef::default());
        let mut out = Vec::with_capacity(text.len() * 2);
        for c in text.chars() {
            let old = map.map(c).unwrap_or_default();
            let new = self.glyphs.remap(old.to_u32() as u16);
            let advance = f64::from(advances.advance_width(old).unwrap_or(0.0));
            let width = self.thousandths(advance);
            self.used.entry(new).or_insert((c, width));
            out.extend_from_slice(&new.to_be_bytes());
        }
        out
    }

    /// The font size whose capitals are `height` tall.
    fn size(&self, height: f64) -> f64 {
        height * self.units / self.cap
    }
}

fn f(x: f64) -> f32 {
    x as f32
}

/// Sets the line type if it is not the one in use.
fn use_pen(content: &mut Content, current: &mut Option<Pen>, pen: Pen) {
    if *current != Some(pen) {
        *current = Some(pen);
        content.set_line_width(f(pen.width()));
        content.set_dash_pattern(pen.dashes().iter().map(|d| f(*d)), 0.0);
    }
}

/// An arc as cubic curves of at most a quarter turn each.
fn arc(content: &mut Content, center: [f64; 2], radius: f64, start: f64, sweep: f64) {
    let sweep = sweep.clamp(-TAU, TAU);
    let pieces = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0) as u32;
    let step = sweep / f64::from(pieces);
    let handle = 4.0 / 3.0 * (step / 4.0).tan() * radius;
    let at = |a: f64| [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
    let first = at(start);
    content.move_to(f(first[0]), f(first[1]));
    for i in 0..pieces {
        let a = start + step * f64::from(i);
        let b = a + step;
        let (from, to) = (at(a), at(b));
        content.cubic_to(
            f(from[0] - handle * a.sin()),
            f(from[1] + handle * a.cos()),
            f(to[0] + handle * b.sin()),
            f(to[1] - handle * b.cos()),
            f(to[0]),
            f(to[1]),
        );
    }
    content.stroke();
}

fn path(content: &mut Content, points: &[[f64; 2]]) -> bool {
    let Some((first, rest)) = points.split_first() else {
        return false;
    };
    content.move_to(f(first[0]), f(first[1]));
    for p in rest {
        content.line_to(f(p[0]), f(p[1]));
    }
    true
}

fn label(content: &mut Content, current: &mut Option<Pen>, font: &mut Font<'_>, label: &Label) {
    let squeeze = label.squeeze();
    let size = f(font.size(label.height));
    let (sin, cos) = label.angle.sin_cos();
    for piece in label.pieces() {
        match piece {
            Piece::Letters { at, text } => {
                let codes = font.encode(&text);
                content.begin_text();
                content.set_font(FONT_NAME, size);
                content.set_text_matrix([
                    f(cos * squeeze),
                    f(sin * squeeze),
                    f(-sin),
                    f(cos),
                    f(at[0]),
                    f(at[1]),
                ]);
                content.show(Str(&codes));
                content.end_text();
            }
            Piece::Stroke(points) => {
                use_pen(content, current, Pen::Dimension);
                if path(content, &points) {
                    content.stroke();
                }
            }
        }
    }
}

/// The pictures of the file, each written once.
#[derive(Default)]
struct Pictures(Vec<Arc<Raster>>);

impl Pictures {
    /// The number of `image` among them, added if it is new.
    fn number(&mut self, image: &Arc<Raster>) -> usize {
        self.0.iter().position(|i| i == image).unwrap_or_else(|| {
            self.0.push(Arc::clone(image));
            self.0.len() - 1
        })
    }
}

fn picture_name(number: usize) -> String {
    format!("P{number}")
}

/// Writes `image` as the object `id`, its opacity as the object `mask`.
fn write_picture(out: &mut Pdf, id: Ref, mask: Ref, image: &Raster) {
    let pixels = image.rgba.chunks_exact(4);
    let colour: Vec<u8> = pixels.clone().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let opacity: Vec<u8> = pixels.map(|p| p[3]).collect();
    let (width, height) = (image.width as i32, image.height as i32);
    let clear = opacity.iter().any(|a| *a != u8::MAX);
    let data = pack(&colour);
    let mut writer = out.image_xobject(id, &data);
    writer.filter(Filter::FlateDecode);
    writer.width(width).height(height).bits_per_component(8);
    writer.color_space().device_rgb();
    if clear {
        writer.s_mask(mask);
    }
    writer.finish();
    if clear {
        let data = pack(&opacity);
        let mut writer = out.image_xobject(mask, &data);
        writer.filter(Filter::FlateDecode);
        writer.width(width).height(height).bits_per_component(8);
        writer.color_space().device_gray();
    }
}

fn draw(page: &Page<'_>, font: &mut Font<'_>, pictures: &mut Pictures) -> Vec<u8> {
    let mut content = Content::new();
    let k = f(POINTS);
    content.transform([k, 0.0, 0.0, k, 0.0, 0.0]);
    let mut current = None;
    for item in page.items {
        match item {
            Item::Line { from, to, pen } => {
                use_pen(&mut content, &mut current, *pen);
                // A chain line is fitted to its own length.
                if pen.is_chain() {
                    let dashes = pen.fitted((to[0] - from[0]).hypot(to[1] - from[1]));
                    content.set_dash_pattern(dashes.into_iter().map(f), 0.0);
                    current = None;
                }
                content.move_to(f(from[0]), f(from[1]));
                content.line_to(f(to[0]), f(to[1]));
                content.stroke();
            }
            Item::Arc {
                center,
                radius,
                start,
                sweep,
                pen,
            } => {
                use_pen(&mut content, &mut current, *pen);
                arc(&mut content, *center, *radius, *start, *sweep);
            }
            Item::Polyline { points, pen } => {
                use_pen(&mut content, &mut current, *pen);
                if path(&mut content, points) {
                    content.stroke();
                }
            }
            Item::Fill { points } => {
                if path(&mut content, points) {
                    content.close_path();
                    content.fill_nonzero();
                }
            }
            Item::Text(text) => label(&mut content, &mut current, font, text),
            Item::Picture {
                at,
                width,
                height,
                image,
            } => {
                let name = picture_name(pictures.number(image));
                content.save_state();
                content.transform([f(*width), 0.0, 0.0, f(*height), f(at[0]), f(at[1])]);
                content.x_object(Name(name.as_bytes()));
                content.restore_state();
            }
        }
    }
    content.finish().to_vec()
}

fn pack(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// The sheets as one PDF file. The same sheets give the same bytes.
pub fn pdf(pages: &[Page<'_>], title: &str) -> Result<Vec<u8>, ExportError> {
    check(pages)?;
    let mut font = Font::new()?;
    let mut next = 0;
    let mut id = move || {
        next += 1;
        Ref::new(next)
    };
    let (catalog, tree, info) = (id(), id(), id());
    let (type0, cid, descriptor, file, cmap) = (id(), id(), id(), id(), id());
    let kids: Vec<(Ref, Ref)> = pages.iter().map(|_| (id(), id())).collect();

    let mut out = Pdf::new();
    {
        let mut writer = out.catalog(catalog);
        writer.pages(tree);
        // So that a viewer's print dialog starts at actual size.
        writer
            .viewer_preferences()
            .pair(Name(b"PrintScaling"), Name(b"None"));
    }
    out.pages(tree)
        .kids(kids.iter().map(|k| k.0))
        .count(kids.len() as i32);
    // Drawn before the pages are written, which list the pictures they show.
    let mut pictures = Pictures::default();
    let drawn: Vec<(Vec<u8>, Vec<usize>)> = pages
        .iter()
        .map(|page| {
            let data = draw(page, &mut font, &mut pictures);
            let shown = page.items.iter().filter_map(|item| match item {
                Item::Picture { image, .. } => Some(pictures.number(image)),
                _ => None,
            });
            (data, shown.collect())
        })
        .collect();
    let objects: Vec<(Ref, Ref)> = pictures.0.iter().map(|_| (id(), id())).collect();
    for ((object, mask), image) in objects.iter().zip(&pictures.0) {
        write_picture(&mut out, *object, *mask, image);
    }
    out.document_info(info)
        .title(TextStr(title))
        .producer(TextStr("Collet"));

    for ((page, (page_id, contents)), (data, shown)) in pages.iter().zip(&kids).zip(&drawn) {
        let mut writer = out.page(*page_id);
        writer
            .parent(tree)
            .media_box(Rect::new(
                0.0,
                0.0,
                f(page.width * POINTS),
                f(page.height * POINTS),
            ))
            .contents(*contents);
        let mut resources = writer.resources();
        resources.fonts().pair(FONT_NAME, type0);
        if !shown.is_empty() {
            let mut objects_of = resources.x_objects();
            let mut listed = std::collections::BTreeSet::new();
            for &number in shown.iter().filter(|n| listed.insert(**n)) {
                let name = picture_name(number);
                objects_of.pair(Name(name.as_bytes()), objects[number].0);
            }
        }
        resources.finish();
        writer.finish();
        let data = pack(data);
        out.stream(*contents, &data).filter(Filter::FlateDecode);
    }

    let system = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };
    out.type0_font(type0)
        .base_font(BASE_NAME)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(cmap);
    {
        let mut writer = out.cid_font(cid);
        writer
            .subtype(CidFontType::Type2)
            .base_font(BASE_NAME)
            .system_info(system)
            .font_descriptor(descriptor)
            .cid_to_gid_map_predefined(Name(b"Identity"));
        let mut widths = writer.widths();
        for (glyph, (_, width)) in &font.used {
            widths.consecutive(*glyph, [*width]);
        }
    }

    let metrics = font.font.metrics(Size::unscaled(), LocationRef::default());
    let bounds = metrics.bounds.unwrap_or_default();
    let scaled = |v: f32| font.thousandths(f64::from(v));
    out.font_descriptor(descriptor)
        .name(BASE_NAME)
        .flags(FontFlags::NON_SYMBOLIC)
        .bbox(Rect::new(
            scaled(bounds.x_min),
            scaled(bounds.y_min),
            scaled(bounds.x_max),
            scaled(bounds.y_max),
        ))
        .italic_angle(0.0)
        .ascent(scaled(metrics.ascent))
        .descent(scaled(metrics.descent))
        .cap_height(font.thousandths(font.cap))
        .stem_v(80.0)
        .font_file2(file);

    let subset =
        subsetter::subset(FONT, 0, &font.glyphs).map_err(|e| ExportError::Font(e.to_string()))?;
    let packed = pack(&subset);
    out.stream(file, &packed)
        .filter(Filter::FlateDecode)
        .pair(Name(b"Length1"), subset.len() as i32);

    let mut unicode = UnicodeCmap::new(Name(b"Custom"), system);
    for (glyph, (c, _)) in &font.used {
        unicode.pair(*glyph, *c);
    }
    let unicode = unicode.finish();
    out.cmap(cmap, &unicode);

    Ok(out.finish())
}
