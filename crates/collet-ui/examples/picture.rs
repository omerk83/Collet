//! Draws the window with a project open into a PNG file, without a screen.
//!
//! ```text
//! cargo run -p collet-ui --example picture -- <project folder> <out.png> [width height] [label...]
//! ```
//!
//! A project folder of `-` draws the window with nothing open.
//!
//! Each label is clicked in turn before the picture is taken: a feature's name selects it,
//! `Commands` opens the palette, and so on.
//!
//! `COLLET_UI_SETTINGS=<settings.json>` draws with that settings file (layout, theme), such
//! as `{"layout": "onshape", "theme": "dark"}`.
//!
//! For looking at the interface from a machine that has no display (and for a model that
//! continues this project: read the PNG). Needs a graphics adapter; a software one will do.

use std::path::PathBuf;

use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [project, out, size @ ..] = args.as_slice() else {
        return Err(
            "usage: picture <project folder> <out.png> [width height] [label...]".to_owned(),
        );
    };
    let numbers: Vec<f32> = size.iter().map_while(|s| s.parse().ok()).take(2).collect();
    let labels = &size[numbers.len()..];
    let number = |i: usize, default: f32| numbers.get(i).copied().unwrap_or(default);
    let options = Options {
        project: (project != "-").then(|| PathBuf::from(project)),
        kernel: None,
        settings: std::env::var_os("COLLET_UI_SETTINGS").map(PathBuf::from),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(number(0, 1280.0), number(1, 800.0)))
        .wgpu()
        .build_eframe(|cc| App::new(cc, &options));
    harness.run();
    for label in labels {
        harness
            .query_by_label(label)
            .ok_or_else(|| format!("nothing is labelled `{label}`"))?
            .click();
        harness.run();
    }
    let picture = harness.render()?;
    picture.save(out).map_err(|e| format!("{out}: {e}"))
}
