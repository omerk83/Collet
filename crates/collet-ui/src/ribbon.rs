//! The tools above the panels.
//!
//! Two layouts ([`Layout`]): the SolidWorks CommandManager (large buttons under SolidWorks'
//! names, a strip of tabs below them) and Onshape's single row. Both show the same things:
//! undo, redo and save; a button for every feature type that has a property panel; what can
//! be done to the selected feature (SolidWorks shows that in a context toolbar next to the
//! feature; here it is a group on the ribbon); and the command palette.
//!
//! Which feature tools there are and how they are grouped is the table in
//! [`crate::feature_menu`], shared with the Insert menu.

use std::collections::BTreeMap;

use collet_app_core::KindInfo;
use eframe::egui;
use serde_json::Value;

use crate::Model;
use crate::actions::Action;
use crate::feature_menu::{SHEET_METAL, Slot, WELDMENTS, grouped, slots};
pub use crate::feature_menu::{Section, Tool, insert_menu, tools};
use crate::icons;
use crate::palette::Palette;
use crate::property::theme;
use crate::settings::Layout;

/// A tab of the SolidWorks layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Tab {
    /// Features made from sketches and applied to bodies.
    #[default]
    Features,
    /// Sketching.
    Sketch,
    /// Sheet metal walls.
    SheetMetal,
    /// Welded frames.
    Weldments,
    /// Looking at the model rather than changing it.
    Evaluate,
}

impl Tab {
    /// Every tab, in order.
    pub const ALL: [Tab; 5] = [
        Tab::Features,
        Tab::Sketch,
        Tab::SheetMetal,
        Tab::Weldments,
        Tab::Evaluate,
    ];

    /// The words on the tab.
    pub fn name(self) -> &'static str {
        match self {
            Tab::Features => "Features",
            Tab::Sketch => "Sketch",
            Tab::SheetMetal => "Sheet Metal",
            Tab::Weldments => "Weldments",
            Tab::Evaluate => "Evaluate",
        }
    }
}

/// What the ribbon keeps between frames.
#[derive(Debug, Clone, Default)]
pub struct Ribbon {
    /// The tab that is open in the SolidWorks layout.
    pub tab: Tab,
    /// The last tool used of each group (its name, then the tool's command id): the face
    /// of the group's button, as SolidWorks' flyouts have it.
    last: LastUsed,
    /// The width the large buttons of a row took, by (tab, inside a sketch): a row
    /// that does not fit the window shows pictures only, as SolidWorks does, rather than
    /// wrap and push the 3D view down.
    needed: BTreeMap<(Tab, bool), f32>,
}

/// The settings-file form of the last used tool of each group.
pub type LastUsed = BTreeMap<String, String>;

impl Ribbon {
    /// A ribbon that remembers `last`, as read from the settings file (anything else
    /// there is ignored).
    pub fn with_last(value: &Value) -> Ribbon {
        let entries = value.as_object().into_iter().flatten();
        Ribbon {
            tab: Tab::default(),
            last: entries
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            needed: BTreeMap::new(),
        }
    }

    /// The last used tool of each group.
    pub fn last_used(&self) -> &LastUsed {
        &self.last
    }
}

/// A button with its picture ([`icons::of`]) for `icon`. `large` ones are as on the
/// SolidWorks CommandManager: the picture above the words, which wrap onto a second line.
/// Small ones (the Onshape layout, the standard tools) show the picture and the words in a
/// row.
fn button(
    ui: &mut egui::Ui,
    label: &str,
    icon: &str,
    enabled: bool,
    large: bool,
    key: (&crate::shortcuts::Bindings, &str, &str),
) -> bool {
    let hint = if key.1.is_empty() {
        key.2.to_owned()
    } else {
        key.0.hint(key.1, key.2)
    };
    tool_button(ui, label, icon, &hint, false, enabled, large)
}

/// A ribbon button as [`button`], shown pressed in while `on` (a tool that is in use).
pub(crate) fn tool_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: &str,
    hint: &str,
    on: bool,
    enabled: bool,
    large: bool,
) -> bool {
    let words = words_of(label);
    let response = if large {
        large_button_as(ui, label, words, icon, on, enabled)
    } else if compact(ui) {
        let response = icon_button(ui, label, icon, on, enabled);
        // The words the picture stands for.
        if hint.is_empty() {
            return response.on_hover_text(label).clicked();
        }
        return response.on_hover_text(titled(label, hint)).clicked();
    } else {
        let image = icons::of(icon, ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
        ui.add_enabled(
            enabled,
            egui::Button::image_and_text(image, label).selected(on),
        )
    };
    if hint.is_empty() {
        response.clicked()
    } else {
        response.on_hover_text(titled(label, hint)).clicked()
    }
}

/// The words under a button's picture, where the owner's design has shorter ones than the
/// tool's name.
fn words_of(label: &str) -> &str {
    match label {
        "Corner Rectangle" | "Center Rectangle" => "Rect",
        "Centerpoint Arc" => "Arc",
        "Sketch Text" => "Text",
        "Trim Entities" => "Trim",
        "Extend Entities" => "Extend",
        "Offset Entities" => "Offset",
        "Mirror Entities" => "Mirror",
        "Sketch Fillet" => "Fillet",
        "Straight Slot" | "Centerpoint Straight Slot" | "Centerpoint Arc Slot" => "Slot",
        "Convert Entities" | "Intersection Curve" => "Convert",
        "Construction Geometry" => "Construction",
        "Smart Dimension" => "Smart Dim",
        "Add Relation" => "Add Rel",
        "Show Relations" => "Relations",
        "Helical Boss/Base" => "Coil",
        _ => label,
    }
}

/// A tooltip that starts with the tool's name, as SolidWorks' do.
fn titled(label: &str, hint: &str) -> String {
    if hint.is_empty() || hint.starts_with(label) {
        format!("{label}{}", hint.strip_prefix(label).unwrap_or_default())
    } else {
        format!("{label}\n{hint}")
    }
}

fn compact_id() -> egui::Id {
    egui::Id::unique("ribbon buttons show pictures only")
}

/// Whether [`tool_button`]'s small buttons show only their picture just now.
fn compact(ui: &egui::Ui) -> bool {
    ui.data(|data| data.get_temp(compact_id()).unwrap_or(false))
}

fn set_compact(ui: &egui::Ui, on: bool) {
    ui.data_mut(|data| data.insert_temp(compact_id(), on));
}

/// The widest a large button's words run before they wrap, in points.
const LARGE_WRAP: f32 = 76.0;
/// The height of the group names under the Features tab's buttons.
const CAPTION: f32 = 14.0;
/// The height of a large button: room for the picture and two lines of words.
const LARGE_HEIGHT: f32 = 58.0;

/// The words of a large button, wrapped and centred.
fn large_words(ui: &egui::Ui, label: &str) -> std::sync::Arc<egui::Galley> {
    // Small and dense, so that a full tab fits a 1280 point window.
    let font = egui::FontId::proportional(12.0);
    let mut job = egui::text::LayoutJob::simple(
        label.to_owned(),
        font,
        ui.visuals().text_color(),
        LARGE_WRAP,
    );
    job.halign = egui::Align::Center;
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn sense(enabled: bool) -> egui::Sense {
    if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    }
}

/// The frame a hovered, pressed or in-use button of the ribbon has.
fn frame(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, on: bool) {
    let t = theme::tokens(ui);
    let radius = egui::CornerRadius::same(theme::CONTROL);
    let (fill, line) = if on {
        (t.accent_light, t.accent)
    } else if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
        (t.input_hover, t.border_strong)
    } else {
        return;
    };
    ui.painter().rect(
        rect,
        radius,
        fill,
        egui::Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );
}

/// The picture above the words of a large button, inside `rect`.
fn paint_large(
    ui: &egui::Ui,
    rect: egui::Rect,
    response: &egui::Response,
    galley: std::sync::Arc<egui::Galley>,
    icon: &str,
    on: bool,
) {
    let colour = if on {
        theme::tokens(ui).focus
    } else {
        ui.style().interact(response).text_color()
    };
    let padding = ui.spacing().button_padding;
    let picture = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + padding.y + icons::LARGE / 2.0),
        egui::Vec2::splat(icons::LARGE),
    );
    icons::of(icon, ui).paint_at(ui, picture);
    let words = egui::pos2(rect.center().x, picture.bottom() + padding.y);
    ui.painter()
        .galley_with_override_text_color(words, galley, colour);
}

/// A large button: the picture centred above `words`, known by `label` to screen readers,
/// tests and the tooltip. Its place is taken in `ui` itself (not in a child, as
/// `add_enabled_ui` would), so that a wrapping row wraps it like any other button; a
/// disabled one is drawn greyed in a child that only paints.
pub(crate) fn large_button_as(
    ui: &mut egui::Ui,
    label: &str,
    words: &str,
    icon: &str,
    on: bool,
    enabled: bool,
) -> egui::Response {
    let galley = large_words(ui, words);
    let padding = ui.spacing().button_padding;
    let width = galley.size().x.max(icons::LARGE) + 2.0 * padding.x;
    let enabled = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, LARGE_HEIGHT), sense(enabled));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if !enabled {
        child.disable();
    }
    if child.is_rect_visible(rect) {
        frame(&child, rect, &response, on);
        paint_large(&child, rect, &response, galley, icon, on);
    }
    response
}

/// A tab of the ribbon: its name, on the accent with a line under it while it is open.
pub(crate) fn tab_button(ui: &mut egui::Ui, name: &str, open: bool) -> egui::Response {
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let ink = if open { t.focus } else { t.muted };
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, ink);
    let size = egui::vec2(galley.size().x + 20.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let lit = response.hovered() || response.has_focus();
    let top = egui::CornerRadius {
        nw: theme::CONTROL,
        ne: theme::CONTROL,
        sw: 0,
        se: 0,
    };
    if open {
        ui.painter().rect_filled(rect, top, t.accent_light);
        let y = rect.bottom() - 1.0;
        ui.painter()
            .hline(rect.x_range(), y, egui::Stroke::new(1.5, t.focus));
    } else if lit {
        ui.painter().rect_filled(rect, top, t.input_hover);
    }
    let at = rect.center() - galley.size() / 2.0;
    ui.painter().galley(at, galley, ink);
    response
}

/// The size of a button that shows only a picture (the Onshape layout).
fn icon_size(ui: &egui::Ui) -> egui::Vec2 {
    let padding = ui.spacing().button_padding;
    egui::vec2(
        icons::SMALL + 2.0 * padding.x,
        ui.spacing()
            .interact_size
            .y
            .max(icons::SMALL + 2.0 * padding.y),
    )
}

fn paint_icon(ui: &egui::Ui, rect: egui::Rect, icon: &str) {
    let picture = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(icons::SMALL));
    icons::of(icon, ui).paint_at(ui, picture);
}

/// A button showing only the picture of `icon`, named `label` for screen readers.
fn icon_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: &str,
    on: bool,
    enabled: bool,
) -> egui::Response {
    let enabled = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(icon_size(ui), sense(enabled));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        frame(ui, rect, &response, on);
        if enabled {
            paint_icon(ui, rect, icon);
        } else {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.disable();
            paint_icon(&child, rect, icon);
        }
    }
    response
}

/// The width of the arrow that opens a group's flyout.
const ARROW: f32 = 12.0;

/// The name of the arrow of the group `name`, for screen readers and tests.
pub fn flyout_name(name: &str) -> String {
    format!("{name} flyout")
}

/// The tools of a dropdown, one a line; the one clicked.
pub(crate) fn menu_entries(
    ui: &mut egui::Ui,
    tools: &[Tool],
    keys: &crate::shortcuts::Bindings,
) -> Option<Tool> {
    let mut chosen = None;
    for tool in tools {
        let icon = icons::of(&tool.icon, ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
        let id = crate::shortcuts::feature_id(&tool.type_name, &tool.seed);
        let mut button = egui::Button::image_and_text(icon, &tool.label);
        let shortcut = keys.primary_text(&id);
        if !shortcut.is_empty() {
            button = button.shortcut_text(shortcut);
        }
        if ui
            .add(button)
            .on_hover_text(titled(&tool.label, &tool.hint))
            .clicked()
        {
            chosen = Some(tool.clone());
            ui.close();
        }
    }
    chosen
}

/// A SolidWorks flyout button: the face starts `face`, the arrow beside it lists `tools`.
/// Returns the tool to start. Both are taken as one place, so a wrapping row keeps them
/// together.
fn group_button(
    ui: &mut egui::Ui,
    name: &str,
    face: &Tool,
    tools: &[Tool],
    large: bool,
    keys: &crate::shortcuts::Bindings,
) -> Option<Tool> {
    let galley = large.then(|| large_words(ui, words_of(&face.label)));
    let size = match &galley {
        Some(galley) => {
            let padding = ui.spacing().button_padding;
            egui::vec2(
                galley.size().x.max(icons::LARGE) + 2.0 * padding.x,
                LARGE_HEIGHT,
            )
        }
        None => icon_size(ui),
    };
    let enabled = ui.is_enabled();
    let (all, _) = ui.allocate_exact_size(size + egui::vec2(ARROW, 0.0), egui::Sense::hover());
    let main = egui::Rect::from_min_size(all.min, size);
    let arrow = egui::Rect::from_min_max(egui::pos2(main.right(), all.top()), all.max);
    let id = ui.make_persistent_id(("flyout", name));
    let main_response = ui.interact(main, id.with("face"), sense(enabled));
    main_response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &face.label));
    let arrow_response = ui.interact(arrow, id.with("arrow"), sense(enabled));
    arrow_response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, flyout_name(name)));
    if ui.is_rect_visible(all) {
        frame(ui, main, &main_response, false);
        frame(ui, arrow, &arrow_response, false);
        match galley {
            Some(galley) => paint_large(ui, main, &main_response, galley, &face.icon, false),
            None => paint_icon(ui, main, &face.icon),
        }
        // A downward triangle.
        let c = arrow.center();
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(-3.5, -2.0),
                c + egui::vec2(3.5, -2.0),
                c + egui::vec2(0.0, 2.5),
            ],
            ui.style().interact(&arrow_response).text_color(),
            egui::Stroke::NONE,
        ));
    }
    let face_id = crate::shortcuts::feature_id(&face.type_name, &face.seed);
    let mut chosen = None;
    if main_response
        .on_hover_text(titled(&face.label, &keys.hint(&face_id, &face.hint)))
        .clicked()
    {
        chosen = Some(face.clone());
    }
    let arrow_response = arrow_response.on_hover_text(format!("More {name} tools"));
    egui::Popup::menu(&arrow_response).show(|ui| {
        if let Some(tool) = menu_entries(ui, tools, keys) {
            chosen = Some(tool);
        }
    });
    chosen
}

/// One button for a tool and its variants, as SolidWorks' flyouts: the face is `face` of
/// `tools` (name, picture, hint, in use), the arrow beside it lists them all. Returns the
/// one clicked.
pub(crate) fn variants_button(
    ui: &mut egui::Ui,
    tools: &[(&str, &str, String, bool)],
    enabled: bool,
    large: bool,
) -> Option<usize> {
    let face = tools.iter().position(|t| t.3).unwrap_or(0);
    let (label, icon, hint, on) = &tools[face];
    let mut chosen = None;
    let name = words_of(label);
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;
    if tool_button(ui, label, icon, hint, *on, enabled, large) {
        chosen = Some(face);
    }
    ui.spacing_mut().item_spacing.x = spacing;
    let height = if large { LARGE_HEIGHT } else { icon_size(ui).y };
    let enabled = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ARROW, height), sense(enabled));
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, flyout_name(name)));
    if ui.is_rect_visible(rect) {
        frame(ui, rect, &response, false);
        let c = rect.center();
        let ink = ui.visuals().text_color();
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(-3.5, -2.0),
                c + egui::vec2(3.5, -2.0),
                c + egui::vec2(0.0, 2.5),
            ],
            if enabled {
                ink
            } else {
                ink.gamma_multiply(0.4)
            },
            egui::Stroke::NONE,
        ));
    }
    let response = response.on_hover_text(format!("More {name} tools"));
    egui::Popup::menu(&response).show(|ui| {
        for (i, (label, icon, hint, on)) in tools.iter().enumerate() {
            let image = icons::of(icon, ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
            let button = egui::Button::image_and_text(image, *label).selected(*on);
            if ui.add(button).on_hover_text(titled(label, hint)).clicked() {
                chosen = Some(i);
                ui.close();
            }
        }
    });
    chosen
}

/// Draws one place of the ribbon; the tool to start, if it was clicked.
fn draw(
    ui: &mut egui::Ui,
    slot: Slot,
    last: &mut LastUsed,
    large: bool,
    keys: &crate::shortcuts::Bindings,
) -> Option<Tool> {
    match slot {
        Slot::One(tool) => {
            let id = crate::shortcuts::feature_id(&tool.type_name, &tool.seed);
            let hint = titled(&tool.label, &keys.hint(&id, &tool.hint));
            let clicked = if large {
                let words = words_of(&tool.label);
                large_button_as(ui, &tool.label, words, &tool.icon, false, true)
            } else {
                icon_button(ui, &tool.label, &tool.icon, false, true)
            };
            clicked.on_hover_text(hint).clicked().then_some(tool)
        }
        Slot::Group { name, tools } => {
            let face = tools
                .iter()
                .find(|tool| {
                    let id = crate::shortcuts::feature_id(&tool.type_name, &tool.seed);
                    last.get(name) == Some(&id)
                })
                .unwrap_or(&tools[0]);
            let tool = group_button(ui, name, face, &tools, large, keys)?;
            let id = crate::shortcuts::feature_id(&tool.type_name, &tool.seed);
            last.insert(name.to_owned(), id);
            Some(tool)
        }
        Slot::Reference(tools) => {
            let mut chosen = None;
            let name = "Reference Geometry";
            let button = if large {
                large_button_as(ui, name, name, "plane", false, true)
            } else {
                icon_button(ui, name, "plane", false, true)
            };
            egui::Popup::menu(&button.on_hover_text(name)).show(|ui| {
                chosen = menu_entries(ui, &tools, keys);
            });
            chosen
        }
    }
}

impl Ribbon {
    /// Undo, redo, save and the palette.
    fn standard(
        ui: &mut egui::Ui,
        model: &mut Model,
        palette: &mut Palette,
        keys: &crate::shortcuts::Bindings,
    ) {
        let (undo, redo) = model.session.as_ref().map_or((None, None), |session| {
            let last = |stack: &[collet_app_core::UndoEntry]| {
                stack.last().map(|entry| entry.label.clone())
            };
            (
                last(session.bus().undo_stack()),
                last(session.bus().redo_stack()),
            )
        });
        let open = model.session.is_some();
        let step = |word: &str, label: &Option<String>| {
            let label = label.as_ref();
            label.map_or_else(String::new, |label| format!("{word}: {label}"))
        };
        if button(
            ui,
            "Undo",
            "undo",
            undo.is_some(),
            false,
            (keys, "edit.undo", &step("Undo", &undo)),
        ) {
            model.pending.push(Action::Undo);
        }
        if button(
            ui,
            "Redo",
            "redo",
            redo.is_some(),
            false,
            (keys, "edit.redo", &step("Redo", &redo)),
        ) {
            model.pending.push(Action::Redo);
        }
        if button(ui, "Save", "save", open, false, (keys, "file.save", "")) {
            model.pending.push(Action::Save);
        }
        if model.is_drawing() {
            let free = open && !model.exporting();
            if button(
                ui,
                "Print",
                "print",
                free,
                false,
                (keys, "", "Print the drawing"),
            ) {
                model.pending.push(Action::PrintDrawing);
            }
        } else if button(
            ui,
            "Print",
            "print",
            open && !model.is_assembly(),
            false,
            (keys, "file.slicer", "Send the part to OrcaSlicer"),
        ) {
            model.pending.push(Action::SendToSlicer);
        }
        if button(
            ui,
            "Commands",
            "commands",
            open,
            false,
            (keys, "edit.commands", "Every command, by name"),
        ) {
            palette.open();
        }
    }

    /// The buttons that start a feature.
    fn features(
        ui: &mut egui::Ui,
        model: &mut Model,
        last: &mut LastUsed,
        layout: Layout,
        large: bool,
        keys: &crate::shortcuts::Bindings,
        tab: Tab,
    ) {
        let kinds: Vec<KindInfo> = model.session.as_ref().map_or_else(Vec::new, |s| s.kinds());
        let mut start = None;
        if layout == Layout::SolidWorks && tab == Tab::Features {
            // A full tab: its buttons sit close, pictures only as well, so that they
            // still fit a narrow window.
            ui.spacing_mut().button_padding.x = 3.0;
            ui.spacing_mut().item_spacing.x = 2.0;
            for (at, (caption, slots)) in grouped(&kinds).into_iter().enumerate() {
                if at > 0 {
                    ui.separator();
                }
                let row = ui.horizontal(|ui| {
                    for slot in slots {
                        start = draw(ui, slot, last, large, keys).or(start.take());
                    }
                });
                if large {
                    let under = row.response.rect.center_bottom() + egui::vec2(0.0, CAPTION / 2.0);
                    ui.painter().text(
                        under,
                        egui::Align2::CENTER_CENTER,
                        caption,
                        egui::FontId::proportional(11.0),
                        theme::tokens(ui).muted,
                    );
                }
            }
        } else {
            // SolidWorks keeps sheet metal and weldments on their own tabs; the Onshape
            // toolbar has them all.
            let mine = |slot: &Slot| {
                let type_name = slot.tools()[0].type_name.as_str();
                layout == Layout::Onshape
                    || match tab {
                        Tab::SheetMetal => SHEET_METAL.contains(&type_name),
                        Tab::Weldments => WELDMENTS.contains(&type_name),
                        _ => false,
                    }
            };
            for slot in slots(layout, &kinds).into_iter().filter(mine) {
                start = draw(ui, slot, last, large, keys).or(start.take());
            }
        }
        if let Some(tool) = start {
            model.start_create(&tool.type_name, &tool.seed);
        }
    }

    /// What can be done to the selected feature.
    fn selected(
        ui: &mut egui::Ui,
        model: &mut Model,
        large: bool,
        keys: &crate::shortcuts::Bindings,
    ) {
        let Some(row) = model.selected_row() else {
            return;
        };
        ui.separator();
        let mut chosen = None;
        for item in row.items() {
            if item.group {
                ui.separator();
            }
            let id = crate::shortcuts::row_id(item.label).unwrap_or("");
            if button(
                ui,
                item.label,
                icons::item(&item),
                item.enabled,
                large,
                (keys, id, ""),
            ) {
                chosen = Some(item.what);
            }
        }
        if let Some(what) = chosen {
            model.choose(&row, what);
        }
    }

    /// Shows the ribbon.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        palette: &mut Palette,
        layout: Layout,
        keys: &crate::shortcuts::Bindings,
    ) {
        if let Some(editing) = &model.editing {
            // Everything else waits until the panel is closed. The ribbon folds to this one
            // row (layout A), which gives the view the room.
            ui.label(format!(
                "{}: OK or Cancel in the panel on the left",
                editing.title
            ));
            return;
        }
        if model.is_drawing() {
            ui.horizontal(|ui| Self::standard(ui, model, palette, keys));
            crate::drawing::ribbon(ui, model, layout == Layout::SolidWorks);
            return;
        }
        if model.is_assembly() {
            ui.horizontal(|ui| Self::standard(ui, model, palette, keys));
            ui.horizontal(|ui| {
                ui.set_min_height(LARGE_HEIGHT);
                crate::assembly::ribbon(ui, model, layout == Layout::SolidWorks);
            });
            return;
        }
        if model.sketch.take_tab() {
            self.tab = Tab::Sketch;
        }
        match layout {
            // Two rows of pictures, as Onshape's toolbar. Both keep their place whatever
            // is selected, so the 3D view below does not move.
            Layout::Onshape => {
                set_compact(ui, true);
                ui.horizontal_wrapped(|ui| {
                    Self::standard(ui, model, palette, keys);
                    ui.separator();
                    crate::sketch::ribbon(ui, model, false, keys);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.set_min_height(icon_size(ui).y);
                    // While sketching only the sketch tools show, as in SolidWorks.
                    if !model.sketch.open() {
                        Self::features(
                            ui,
                            model,
                            &mut self.last,
                            layout,
                            false,
                            keys,
                            Tab::Features,
                        );
                        Self::selected(ui, model, false, keys);
                    }
                });
                set_compact(ui, false);
            }
            Layout::SolidWorks => {
                ui.horizontal(|ui| {
                    set_compact(ui, true);
                    Self::standard(ui, model, palette, keys);
                    set_compact(ui, false);
                });
                ui.horizontal(|ui| {
                    ui.set_min_height(icon_size(ui).y);
                    for tab in Tab::ALL {
                        let response = tab_button(ui, tab.name(), self.tab == tab);
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Tab,
                                true,
                                self.tab == tab,
                                tab.name(),
                            )
                        });
                        if response.clicked() {
                            self.tab = tab;
                        }
                    }
                    // The selected feature's tools sit beside the tabs, where they take
                    // no room from the feature tools.
                    if !model.sketch.open() {
                        set_compact(ui, true);
                        Self::selected(ui, model, false, keys);
                        set_compact(ui, false);
                    }
                });
                let sketching = model.sketch.open();
                let slot = (self.tab, sketching);
                // Outside a sketch the Sketch tab is one live button and the rest greyed,
                // so what runs off the window there is left to run off.
                let fixed = self.tab == Tab::Sketch && !sketching;
                let room = ui.available_width();
                let narrow = self.needed.get(&slot).is_some_and(|width| *width > room);
                let tools = ui.horizontal_top(|ui| {
                    // The same height on every tab: the buttons and their group's name.
                    ui.set_min_height(LARGE_HEIGHT + CAPTION);
                    set_compact(ui, narrow);
                    match self.tab {
                        Tab::Features => {
                            Self::features(
                                ui,
                                model,
                                &mut self.last,
                                layout,
                                !narrow,
                                keys,
                                Tab::Features,
                            );
                        }
                        Tab::Sketch => crate::sketch::ribbon(ui, model, !narrow, keys),
                        Tab::SheetMetal => {
                            Self::features(
                                ui,
                                model,
                                &mut self.last,
                                layout,
                                !narrow,
                                keys,
                                Tab::SheetMetal,
                            );
                            let tip = ("Flatten", "flatten", "Lay the sheet out flat");
                            if tool_button(ui, tip.0, tip.1, tip.2, false, true, !narrow) {
                                model.pending.push(Action::OpenFlatten);
                            }
                        }
                        Tab::Weldments => {
                            Self::features(
                                ui,
                                model,
                                &mut self.last,
                                layout,
                                !narrow,
                                keys,
                                Tab::Weldments,
                            );
                        }
                        Tab::Evaluate => {
                            if button(
                                ui,
                                "Measure",
                                "measure",
                                true,
                                true,
                                (
                                    keys,
                                    "tools.measure",
                                    "Measure distance, angle, area and length",
                                ),
                            ) {
                                // The ribbon cannot reach the Measure tool; the app opens it
                                // through a pending action.
                                model.pending.push(Action::OpenMeasure);
                            }
                            if button(
                                ui,
                                "Mass Properties",
                                "mass",
                                true,
                                true,
                                (keys, "tools.mass", "What the part weighs, and where"),
                            ) {
                                model.pending.push(Action::OpenMass);
                            }
                        }
                    }
                    set_compact(ui, false);
                });
                if !narrow && !fixed && self.tab != Tab::Evaluate {
                    let width = tools.response.rect.width();
                    self.needed.insert(slot, width);
                    if width > room {
                        ui.ctx().request_discard("the ribbon does not fit");
                    }
                }
            }
        }
    }
}
