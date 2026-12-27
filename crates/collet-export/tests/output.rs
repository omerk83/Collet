//! The written files measure true and read back.

use std::io::Cursor;

use std::sync::Arc;

use collet_drawing::{Align, Item, Label, Pen, Raster};
use collet_export::{ExportError, Page, dxf, pdf};
use dxf::Drawing;
use dxf::entities::EntityType;

fn items() -> Vec<Item> {
    vec![
        Item::Line {
            from: [10.0, 20.0],
            to: [110.0, 20.0],
            pen: Pen::Visible,
        },
        Item::Arc {
            center: [50.0, 50.0],
            radius: 25.0,
            start: 1.5 * std::f64::consts::PI,
            sweep: std::f64::consts::PI,
            pen: Pen::Hidden,
        },
        Item::Arc {
            center: [80.0, 80.0],
            radius: 5.0,
            start: 0.0,
            sweep: std::f64::consts::TAU,
            pen: Pen::Visible,
        },
        Item::Fill {
            points: vec![[10.0, 10.0], [13.0, 11.0], [13.0, 9.0]],
        },
        Item::Text(Label {
            align: Align::Centre,
            ..Label::new([60.0, 30.0], 3.5, "⌀10 ±0.1 45°")
        }),
        Item::Text(Label::new([60.0, 40.0], 3.5, "⌴ ⌀8")),
    ]
}

fn page<'a>(items: &'a [Item]) -> Page<'a> {
    Page {
        name: "Sheet1",
        width: 420.0,
        height: 297.0,
        items,
    }
}

/// The stream of each page, inflated, as text.
fn streams(file: &[u8]) -> Vec<String> {
    let find = |from: usize, what: &[u8]| {
        file[from..]
            .windows(what.len())
            .position(|w| w == what)
            .map(|i| i + from)
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(start) = find(at, b"stream\n") {
        let Some(end) = find(start + 7, b"\nendstream") else {
            break;
        };
        if let Ok(data) = miniz_oxide::inflate::decompress_to_vec_zlib(&file[start + 7..end]) {
            out.push(String::from_utf8_lossy(&data).into_owned());
        }
        at = end + 10;
    }
    out
}

#[test]
fn a_pdf_page_is_the_paper_s_size_and_drawn_in_millimetres() {
    let items = items();
    let file = pdf(&[page(&items), page(&items)], "bracket").expect("pdf");
    assert!(file.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&file);
    // A3 in points.
    assert_eq!(
        text.matches("/MediaBox [0 0 1190.5511 841.8898]").count(),
        2
    );
    assert!(text.contains("/Count 2"));
    let streams = streams(&file);
    // 72 points to the inch.
    let drawn = streams.iter().find(|s| s.contains(" cm")).expect("a page");
    assert!(
        drawn.starts_with("2.8346457 0 0 2.8346457 0 0 cm"),
        "{drawn}"
    );
    assert!(drawn.contains("10 20 m\n110 20 l\nS"), "{drawn}");
    // Hidden lines are dashed.
    assert!(drawn.contains("[3 1.5] 0 d"), "{drawn}");
    // The same sheets give the same bytes.
    let again = pdf(&[page(&items), page(&items)], "bracket").expect("pdf");
    assert_eq!(file, again);
}

#[test]
fn a_dxf_reads_back_at_full_size() {
    let items = items();
    let file = dxf(&page(&items)).expect("dxf");
    let read = Drawing::load(&mut Cursor::new(&file)).expect("read back");
    let found: Vec<(String, EntityType)> = read
        .entities()
        .map(|e| (e.common.layer.clone(), e.specific.clone()))
        .collect();
    let line = found
        .iter()
        .find_map(|(layer, e)| match e {
            EntityType::Line(l) => Some((layer, l.p1.x, l.p1.y, l.p2.x, l.p2.y)),
            _ => None,
        })
        .expect("a line");
    assert_eq!(line, (&"VISIBLE".to_owned(), 10.0, 20.0, 110.0, 20.0));
    let arc = found
        .iter()
        .find_map(|(layer, e)| match e {
            EntityType::Arc(a) => Some((layer, a.radius, a.start_angle, a.end_angle)),
            _ => None,
        })
        .expect("an arc");
    assert_eq!(arc.0, "HIDDEN");
    assert!((arc.1 - 25.0).abs() < 1e-9);
    assert!(
        (arc.2 - 270.0).abs() < 1e-9 && (arc.3 - 90.0).abs() < 1e-9,
        "{arc:?}"
    );
    assert!(
        found
            .iter()
            .any(|(_, e)| matches!(e, EntityType::Circle(_)))
    );
    assert!(found.iter().any(|(_, e)| matches!(e, EntityType::Solid(_))));
    let texts: Vec<String> = found
        .iter()
        .filter_map(|(_, e)| match e {
            EntityType::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["%%c10 %%p0.1 45%%d", "8"]);
    let hidden = read
        .line_types()
        .find(|t| t.name == "HIDDEN")
        .expect("line type");
    assert_eq!(hidden.dash_dot_space_lengths, [3.0, -1.5]);
}

#[test]
fn no_sheet_and_a_sheet_of_no_size_are_refused() {
    assert!(matches!(pdf(&[], "x"), Err(ExportError::Empty)));
    let bad = Page {
        width: f64::NAN,
        ..page(&[])
    };
    assert!(matches!(dxf(&bad), Err(ExportError::Size(_))));
}

#[test]
fn a_picture_is_written_once_and_placed_at_its_size_in_a_pdf() {
    let image = Arc::new(Raster {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
    });
    let picture = |x| Item::Picture {
        at: [x, 20.0],
        width: 40.0,
        height: 20.0,
        image: Arc::clone(&image),
    };
    let items = vec![picture(10.0), picture(100.0)];
    let file = pdf(&[page(&items), page(&items)], "Logo").expect("writes");
    let text = String::from_utf8_lossy(&file);
    // The colour and, as one pixel is half clear, its mask: once for four placings.
    assert_eq!(text.matches("/Subtype /Image").count(), 2);
    assert_eq!(text.matches("/SMask").count(), 1);
    let pages = streams(&file);
    assert!(
        pages
            .iter()
            .any(|s| s.contains("40 0 0 20 100 20 cm") && s.contains("/P0 Do")),
        "{pages:?}"
    );
    let mut dxf_file = Cursor::new(dxf(&page(&items)).expect("writes"));
    let read = Drawing::load(&mut dxf_file).expect("reads");
    assert_eq!(read.entities().count(), 0);
}
