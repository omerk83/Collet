//! The picture that stands for a feature type or a tool.
//!
//! One place decides it, so that the feature list and the ribbon always show the same
//! picture for the same thing. A key is a feature type (`builtin/extrude`), a feature type
//! with its operation (`builtin/extrude:cut`, [`feature_key`]), or the name of a tool
//! (`undo`, [`crate::ribbon::Tool::icon`], [`item`]). Every key has a picture: one this file
//! does not know (a script, a plugin) gets the generic one.
//!
//! The pictures are SVG files in `crates/collet-ui/icons/`, built into the binary and drawn
//! by `egui_extras`' SVG loader (resvg). Their outline is `currentColor`, which is replaced by
//! the theme's text colour before loading, so each picture is loaded once per theme. See
//! `docs/icons.md` for the grid and the colours.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use eframe::egui;
use serde_json::Value;

use crate::actions::{Do, Item};

/// The side of an icon in the feature list and on a small button, in points.
pub const SMALL: f32 = 16.0;
/// The side of an icon on a large ribbon button, in points.
pub const LARGE: f32 = 24.0;

/// The name of the picture a key gets when nothing else fits.
pub const GENERIC: &str = "generic";

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        /// Every picture, by name, with its SVG source.
        pub const ALL: &[(&str, &str)] = &[
            $(($name, include_str!(concat!("../icons/", $name, ".svg")))),*
        ];
    };
}

icons!(
    // Drawings.
    "folder",
    "sheet",
    "view",
    "table",
    "standard-views",
    "model-view",
    "projected-view",
    "auxiliary-view",
    "flat-pattern",
    "section-view",
    "half-section",
    "aligned-section",
    "detail-view",
    "broken-out",
    "break-view",
    "crop-view",
    "more-dimensions",
    "model-items",
    "note",
    "datum",
    "gtol",
    "surface-finish",
    "weld-symbol",
    "balloon",
    "auto-balloon",
    "revision-table",
    "parts-list",
    "hole-table",
    "bend-table",
    "cut-list",
    "add-sheet",
    "choose-model",
    "export-pdf",
    "export-dxf",
    "picture",
    // Features.
    "base-flange",
    "miter-flange",
    "corner-relief",
    "closed-corner",
    "edge-flange",
    "flatten",
    "hem",
    "jog",
    "sketched-bend",
    "sketch",
    "extrude-boss",
    "extrude-cut",
    "fillet",
    "chamfer",
    "revolve",
    "revolve-cut",
    "shell",
    "draft",
    "move_face",
    "delete_face",
    "sweep",
    "coil",
    "loft",
    "split",
    "combine",
    "move_body",
    "delete_body",
    "insert_part",
    "full_round",
    "hole",
    "thread",
    "rib",
    "pattern",
    "circular-pattern",
    "mirror",
    "plane",
    "axis",
    "ref-point",
    "csys",
    "import",
    "part",
    "generic",
    // The feature list.
    "rollback-bar",
    "rollback",
    "roll-to-end",
    "move-up",
    "move-down",
    "edit",
    "rename",
    "suppress",
    "unsuppress",
    "delete",
    "freeze",
    "unfreeze",
    // Standard tools.
    "undo",
    "redo",
    "save",
    "print",
    "commands",
    // Evaluate.
    "measure",
    "mass",
    // Sketching.
    "line",
    "circle",
    "arc",
    "ellipse",
    "spline",
    "text",
    "rectangle",
    "dimension",
    "relation",
    "add-relation",
    "exit-sketch",
    "point",
    "construction",
    "trim",
    "extend",
    "offset",
    "convert",
    "sketch-fillet",
    "slot",
    "polygon",
    // The agent.
    "agent",
);

/// The name of the picture for `key` (one of [`ALL`]); [`GENERIC`] if none fits.
///
/// A built-in feature type is looked up without its `builtin/` prefix; a feature type with
/// an operation (`builtin/extrude:cut`) by the pair first and then by the type alone.
pub fn name(key: &str) -> &'static str {
    let known = |name: &str| ALL.iter().find(|(n, _)| *n == name).map(|(n, _)| *n);
    let short = key.strip_prefix("builtin/").unwrap_or(key);
    let alias = |short: &str| match short {
        // Join, new body and intersect all add a body or keep what they share with one.
        "extrude" | "extrude:join" | "extrude:new" | "extrude:intersect" => Some("extrude-boss"),
        "extrude:cut" => Some("extrude-cut"),
        "revolve:cut" => Some("revolve-cut"),
        "linear_pattern" | "pattern:linear" => Some("pattern"),
        "circular_pattern" | "pattern:circular" => Some("circular-pattern"),
        "face_fillet" => Some("fillet"),
        "base_flange" => Some("base-flange"),
        "edge_flange" => Some("edge-flange"),
        "sketched_bend" => Some("sketched-bend"),
        "sketch3d" => Some("sketch"),
        "miter_flange" => Some("miter-flange"),
        "corner_relief" => Some("corner-relief"),
        "closed_corner" => Some("closed-corner"),
        "convert_to_sheet" => Some("base-flange"),
        "structural_member" => Some("sweep"),
        "trim_member" => Some("split"),
        "gusset" => Some("rib"),
        "end_cap" => Some("extrude-boss"),
        "weld_bead" => Some("fillet"),
        "point" if key.starts_with("builtin/") => Some("ref-point"),
        _ => None,
    };
    let lookup = |short: &str| alias(short).or_else(|| known(short));
    // Only built-in types and tool names match the pictures by name: `acme/fillet` is a
    // plugin's feature and gets the generic picture, not ours.
    if key.contains('/') && !key.starts_with("builtin/") {
        return GENERIC;
    }
    lookup(short)
        .or_else(|| short.split_once(':').and_then(|(base, _)| lookup(base)))
        .unwrap_or(GENERIC)
}

/// The key of a feature's picture: its type, with its operation (a pattern: its kind) if its
/// definition has one.
pub fn feature_key(feature_type: &str, definition: &Value) -> String {
    let variant = definition["operation"].as_str().or_else(|| {
        definition["kind"]
            .as_str()
            .filter(|_| feature_type == "builtin/pattern")
    });
    match variant {
        Some(variant) => format!("{feature_type}:{variant}"),
        None => feature_type.to_owned(),
    }
}

/// The key of the picture for an entry of a feature's menu or of the ribbon's group for the
/// selected feature.
pub fn item(item: &Item) -> &'static str {
    match (&item.what, item.label) {
        (Do::Edit, _) => "edit",
        (Do::Rename, _) => "rename",
        (_, "Suppress") => "suppress",
        (_, "Unsuppress") => "unsuppress",
        (_, "Move up") => "move-up",
        (_, "Move down") => "move-down",
        (_, "Roll back to here") => "rollback",
        (_, "Roll to end") => "roll-to-end",
        (_, "Freeze to here") => "freeze",
        (_, "Unfreeze") => "unfreeze",
        (_, "Delete") => "delete",
        _ => GENERIC,
    }
}

/// The accent the SVG files are drawn with; the theme's takes its place on screen.
const ACCENT: &str = "#2fa86b";
const ADDED: &str = "#3d8bd9";

/// The SVG bytes of each picture with its outline in one colour, by URI.
static LOADED: LazyLock<Mutex<HashMap<String, Arc<[u8]>>>> = LazyLock::new(Mutex::default);

/// The URI under which picture `name` in outline colour `ink` is loaded.
pub fn uri(name: &str, ink: egui::Color32) -> String {
    let [r, g, b, _] = ink.to_srgba_unmultiplied();
    format!("bytes://collet-icons/{name}-{r:02x}{g:02x}{b:02x}.svg")
}

/// The picture for `key`, its outline in the text colour of `ui`'s theme.
pub fn of(key: &str, ui: &egui::Ui) -> egui::Image<'static> {
    // Idempotent: installs the SVG loader the first time only.
    egui_extras::install_image_loaders(ui.ctx());
    let name = name(key);
    let ink = ui.visuals().text_color();
    let uri = uri(name, ink);
    let [ar, ag, ab, _] = crate::property::theme::tokens(ui)
        .accent
        .to_srgba_unmultiplied();
    let bytes = {
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        loaded
            .entry(uri.clone())
            .or_insert_with(|| {
                let [r, g, b, _] = ink.to_srgba_unmultiplied();
                let svg = ALL
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map_or("", |(_, svg)| svg)
                    .replace("currentColor", &format!("#{r:02x}{g:02x}{b:02x}"))
                    .replace(ACCENT, &format!("#{ar:02x}{ag:02x}{ab:02x}"));
                // Added material is the same teal; only the rollback bar stays blue.
                let svg = if name == "rollback-bar" {
                    svg
                } else {
                    svg.replace(ADDED, &format!("#{ar:02x}{ag:02x}{ab:02x}"))
                };
                Arc::from(svg.into_bytes())
            })
            .clone()
    };
    egui::Image::new(egui::ImageSource::Bytes {
        uri: uri.into(),
        bytes: egui::load::Bytes::Shared(bytes),
    })
}
