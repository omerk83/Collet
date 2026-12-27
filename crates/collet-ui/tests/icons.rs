//! Every feature type and every tool has a picture, the same in the feature list and on the
//! ribbon, and the window draws them in both layouts and both themes.

mod common;

use collet_app_core::{KernelChoice, Session};
use collet_ui::actions::Row;
use collet_ui::icons::{self, GENERIC};
use collet_ui::ribbon;
use collet_ui::settings::Layout;
use collet_ui::{App, Options};
use common::{can_draw, project};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn every_feature_type_and_tool_has_a_picture() {
    let folder = project("icons-kinds");
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    assert!(!kinds.is_empty());
    // Standard parts are not tools of a part, so they have no button.
    for kind in kinds
        .iter()
        .filter(|kind| !kind.type_name.starts_with("script/std/"))
    {
        assert_ne!(icons::name(&kind.type_name), GENERIC, "{}", kind.type_name);
    }
    for layout in Layout::ALL {
        for tool in ribbon::tools(layout, &kinds) {
            assert_ne!(icons::name(&tool.icon), GENERIC, "{}", tool.label);
        }
    }
    for tool in collet_ui::sketch::edit::Edit::ALL {
        assert_ne!(icons::name(tool.icon()), GENERIC, "{}", tool.label());
    }
    for tool in ["undo", "redo", "save", "commands", "agent", "rollback-bar"] {
        assert_eq!(icons::name(tool), tool);
    }
    // Boss and cut are both an extrude and look different, in the tree as on the ribbon.
    let cut = icons::feature_key("builtin/extrude", &json!({"operation": "cut"}));
    assert_eq!(icons::name(&cut), "extrude-cut");
    let join = icons::feature_key("builtin/extrude", &json!({"operation": "join"}));
    assert_eq!(icons::name(&join), "extrude-boss");
    assert_eq!(icons::name("builtin/extrude"), "extrude-boss");
    // The features the next tasks add already have theirs.
    for (key, name) in [
        ("builtin/revolve", "revolve"),
        ("builtin/shell", "shell"),
        ("builtin/hole", "hole"),
        ("builtin/mirror", "mirror"),
        ("builtin/linear_pattern", "pattern"),
        ("builtin/pattern", "pattern"),
        ("builtin/pattern:circular", "circular-pattern"),
        ("builtin/plane", "plane"),
        ("builtin/axis", "axis"),
        ("builtin/point", "ref-point"),
        ("builtin/csys", "csys"),
    ] {
        assert_eq!(icons::name(key), name);
    }
    // What the pictures do not know gets the generic one, never a gap; a plugin's type is
    // not taken for ours because its last word matches.
    for unknown in [
        "",
        "script/gear",
        "acme/fillet",
        "builtin/no-such-thing",
        "nonsense",
    ] {
        assert_eq!(icons::name(unknown), GENERIC, "{unknown}");
    }
    // Every entry of a feature's menu has its own.
    for suppressed in [false, true] {
        let row = Row {
            part: "p".into(),
            id: "f".into(),
            name: "F".into(),
            feature_type: "builtin/fillet".into(),
            editable: true,
            status: "built".into(),
            suppressed,
            previous: Some("e".into()),
            next: vec!["g".into()],
            part_rolled_back: true,
            frozen: false,
            part_frozen: true,
        };
        for item in row.items() {
            assert_ne!(icons::item(&item), GENERIC, "{}", item.label);
        }
    }
    // Each picture is listed once and is a 24 × 24 SVG that follows the theme.
    for (i, (name, svg)) in icons::ALL.iter().enumerate() {
        assert!(
            !icons::ALL[..i].iter().any(|(n, _)| n == name),
            "{name} twice"
        );
        assert!(svg.contains(r#"viewBox="0 0 24 24""#), "{name}");
        assert!(svg.contains("currentColor"), "{name}");
    }
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn every_picture_loads_in_both_themes() {
    for dark in [false, true] {
        let mut harness = Harness::new_ui(move |ui| {
            ui.ctx().set_theme(if dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            ui.horizontal_wrapped(|ui| {
                for (name, _) in icons::ALL {
                    ui.add(icons::of(name, ui).fit_to_exact_size(egui::Vec2::splat(24.0)));
                }
            });
        });
        harness.run();
        let ink = harness
            .ctx
            .style_of(harness.ctx.theme())
            .visuals
            .text_color();
        for (name, _) in icons::ALL {
            let uri = icons::uri(name, ink);
            let loaded = harness.ctx.try_load_image(
                &uri,
                egui::SizeHint::Size {
                    width: 24,
                    height: 24,
                    maintain_aspect_ratio: true,
                },
            );
            assert!(
                matches!(loaded, Ok(egui::load::ImagePoll::Ready { .. })),
                "{name} (dark: {dark}): {:?}",
                loaded.err()
            );
        }
    }
}

/// Opens `folder` in `layout` and `theme` (`light` or `dark`).
fn window(folder: &std::path::Path, layout: &str, theme: &str) -> Harness<'static, App> {
    let file = folder
        .join("ui")
        .join(format!("icons-{layout}-{theme}.json"));
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("creates");
    let settings = json!({"layout": layout, "theme": theme});
    std::fs::write(&file, settings.to_string()).expect("writes");
    let options = Options {
        project: Some(folder.to_owned()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(file),
    };
    Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .wgpu()
        .build_eframe(move |cc| App::new(cc, &options))
}

#[test]
fn the_tree_and_the_ribbon_draw_their_pictures() {
    if !can_draw() {
        return;
    }
    let folder = project("icons-window");
    // An extrude that cuts, so that the tree has to tell it from the boss.
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(collet_app_core::Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = &tree["parts"][0];
    let outline = part["features"][0]["id"].clone();
    session
        .run(
            collet_app_core::Actor::Cli,
            "feature.create",
            json!({"part": part["id"], "type": "builtin/extrude", "name": "Pocket",
                   "definition": {"profile": {"sketch": outline}, "depth": "2 mm",
                                  "operation": "cut"}}),
        )
        .expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");

    for layout in ["solidworks", "onshape"] {
        for theme in ["light", "dark"] {
            let mut harness = window(&folder, layout, theme);
            harness.run();
            harness.get_by_label_contains("Pocket");
            // Select a feature, so that its group of tools shows too.
            harness.get_by_label("Outline").click();
            harness.run();
            harness.get_by_label("Rename");
            harness.render().expect("draws");
            let ink = harness
                .ctx
                .style_of(harness.ctx.theme())
                .visuals
                .text_color();
            let shown = |name: &str| {
                matches!(
                    harness.ctx.try_load_bytes(&icons::uri(name, ink)),
                    Ok(egui::load::BytesPoll::Ready { .. })
                )
            };
            for name in [
                "sketch",
                "extrude-boss",
                "fillet",
                "undo",
                "save",
                "rename",
                "delete",
            ] {
                assert!(shown(name), "{name} in {layout}, {theme}");
            }
            // The Onshape row has no cut tool: the cut picture comes from the tree.
            assert!(shown("extrude-cut"), "the pocket in {layout}, {theme}");
        }
    }
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
