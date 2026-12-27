//! Home: what the window shows with no project open, from the owner's design (2026-12-26). New
//! and Open on the left, the recent files as cards in the middle, their folders on the right.

use std::path::{Path, PathBuf};

use collet_app_core::{is_assembly, is_drawing};
use eframe::egui;
use egui::{Align2, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, WidgetInfo};

use super::{NewKind, Next};
use crate::App;
use crate::property::theme::{self, CARD, CONTROL, Tokens};

const SIZE: Vec2 = Vec2::new(840.0, 560.0);
const LEFT: f32 = 200.0;
const RIGHT: f32 = 172.0;
const HEADER: f32 = 56.0;
const ICON: &[u8] = include_bytes!("../../../../assets/branding/collet-app-icon-512.png");

/// What was asked for on Home.
enum Chosen {
    New(NewKind),
    Open,
    OpenIn(PathBuf),
    Recent(PathBuf),
    Report,
    Options,
}

impl App {
    /// Draws Home in the middle of the window.
    pub(crate) fn welcome(&mut self, ui: &mut egui::Ui) {
        let room = ui.max_rect();
        ui.painter().rect_filled(room, 0.0, ui.visuals().panel_fill);
        let size = SIZE.min(room.size() - Vec2::splat(16.0));
        let rect = Rect::from_center_size(room.center(), size);
        let t = theme::tokens(ui);
        ui.painter().rect(
            rect,
            CARD,
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let mut chosen = None;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(1.0)));
        theme::set(&child, true);
        theme::apply(&mut child);
        self.home_contents(&mut child, &mut chosen);
        theme::set(&child, false);
        match chosen {
            Some(Chosen::New(kind)) => self.start_new_as(kind),
            Some(Chosen::Open) => self.open_project(),
            Some(Chosen::OpenIn(folder)) => self.open_project_from(Some(&folder)),
            Some(Chosen::Recent(path)) => self.request(Next::Open(path)),
            Some(Chosen::Report) => self.report_tool.open(ui.ctx(), None),
            Some(Chosen::Options) => self.options.open_dialog(),
            None => {}
        }
    }

    fn home_contents(&mut self, ui: &mut egui::Ui, chosen: &mut Option<Chosen>) {
        let t = theme::tokens(ui);
        let whole = ui.max_rect();
        header(
            ui,
            Rect::from_min_size(whole.min, egui::vec2(whole.width(), HEADER)),
        );
        let top = whole.top() + HEADER;
        ui.painter()
            .hline(whole.x_range(), top, Stroke::new(1.0, t.border));
        let body = Rect::from_min_max(Pos2::new(whole.left(), top), whole.max);
        let left = Rect::from_min_size(body.min, egui::vec2(LEFT, body.height()));
        let right = Rect::from_min_max(Pos2::new(body.right() - RIGHT, body.top()), body.max);
        let middle = Rect::from_min_max(left.right_top(), right.left_bottom());
        for x in [left.right(), right.left()] {
            ui.painter()
                .vline(x, body.y_range(), Stroke::new(1.0, t.border));
        }
        column(ui, left, |ui| start_column(ui, chosen));
        column(ui, middle, |ui| self.recent_files(ui, chosen));
        column(ui, right, |ui| self.recent_folders(ui, chosen));
    }

    fn recent_files(&mut self, ui: &mut egui::Ui, chosen: &mut Option<Chosen>) {
        let t = theme::tokens(ui);
        if let Some(problem) = &self.model.problem {
            crate::copy::error(ui, problem);
        }
        if self.files.recent.is_empty() {
            ui.add_space(ui.available_height() / 4.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("No recent files").strong().size(15.0));
                ui.add_space(4.0);
                ui.colored_label(
                    t.muted,
                    "Create a new part, assembly or drawing to get started, or open a file.",
                );
                ui.add_space(8.0);
                if filled(ui, "Create a new part") {
                    *chosen = Some(Chosen::New(NewKind::Part));
                }
            });
            return;
        }
        let id = egui::Id::unique("home search");
        let mut search: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let field = ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("Search recent")
                .desired_width(f32::INFINITY),
        );
        field.widget_info(|| WidgetInfo::labeled(egui::Role::TextInput, true, "Search recent"));
        ui.data_mut(|d| d.insert_temp(id, search.clone()));
        let search = search.to_lowercase();
        ui.add_space(6.0);
        ui.strong("Recent files");
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let gap = ui.spacing().item_spacing.x;
                let width = ((ui.available_width() - 2.0 * gap - 8.0) / 3.0).max(110.0);
                ui.horizontal_wrapped(|ui| {
                    for path in &self.files.recent {
                        if path.to_string_lossy().to_lowercase().contains(&search)
                            && file_card(ui, path, width)
                        {
                            *chosen = Some(Chosen::Recent(path.clone()));
                        }
                    }
                });
            });
    }

    fn recent_folders(&mut self, ui: &mut egui::Ui, chosen: &mut Option<Chosen>) {
        let t = theme::tokens(ui);
        heading(ui, "RECENT FOLDERS");
        let mut folders: Vec<&Path> = Vec::new();
        for parent in self.files.recent.iter().filter_map(|p| p.parent()) {
            if !folders.contains(&parent) && folders.len() < 6 {
                folders.push(parent);
            }
        }
        if folders.is_empty() {
            ui.colored_label(t.muted, "Folders show here once you have opened files.");
        }
        for folder in folders {
            let name = file_name(folder);
            let link = ui
                .add(egui::Label::new(name).truncate().sense(Sense::click()))
                .on_hover_text(folder.display().to_string());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(folder.display().to_string())
                        .color(t.muted)
                        .small(),
                )
                .truncate(),
            );
            if link.clicked() {
                *chosen = Some(Chosen::OpenIn(folder.to_owned()));
            }
            ui.add_space(4.0);
        }
    }
}

/// One of Home's columns.
fn column(ui: &mut egui::Ui, rect: Rect, body: impl FnOnce(&mut egui::Ui)) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(10.0)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    body(&mut child);
}

fn header(ui: &mut egui::Ui, rect: Rect) {
    let t = theme::tokens(ui);
    let id = egui::Id::unique("home icon");
    let texture: Option<egui::TextureHandle> = ui.data(|d| d.get_temp(id));
    let texture = texture.or_else(|| {
        let picture = image::load_from_memory(ICON).ok()?;
        let small = picture
            .resize(64, 64, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let size = [small.width() as usize, small.height() as usize];
        let pixels = egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw());
        let texture = ui
            .ctx()
            .load_texture("collet icon", pixels, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    let at = Rect::from_center_size(
        Pos2::new(rect.left() + 30.0, rect.center().y),
        Vec2::splat(32.0),
    );
    if let Some(texture) = texture {
        egui::Image::new(&texture).paint_at(ui, at);
    }
    let x = at.right() + 10.0;
    ui.painter().text(
        Pos2::new(x, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        "Collet",
        egui::FontId::proportional(18.0),
        t.text,
    );
    ui.painter().text(
        Pos2::new(x, rect.center().y + 11.0),
        Align2::LEFT_CENTER,
        crate::BUILD,
        egui::FontId::proportional(11.0),
        t.muted,
    );
}

fn heading(ui: &mut egui::Ui, words: &str) {
    let t = theme::tokens(ui);
    ui.label(
        egui::RichText::new(words)
            .color(t.muted)
            .strong()
            .size(11.0),
    );
}

fn start_column(ui: &mut egui::Ui, chosen: &mut Option<Chosen>) {
    heading(ui, "NEW");
    for (kind, name, words) in [
        (NewKind::Part, "Part", "A new 3D part"),
        (NewKind::Assembly, "Assembly", "A new 3D assembly"),
        (NewKind::Drawing, "Drawing", "A new 2D drawing"),
    ] {
        if tile(ui, name, words) {
            *chosen = Some(Chosen::New(kind));
        }
    }
    if wide(ui, "Open…") {
        *chosen = Some(Chosen::Open);
    }
    ui.separator();
    heading(ui, "RESOURCES");
    if ui.link("Report a bug").clicked() {
        *chosen = Some(Chosen::Report);
    }
    if ui.link("Options").clicked() {
        *chosen = Some(Chosen::Options);
    }
}

/// A box that lights up as it is pointed at or focused.
fn frame(
    ui: &mut egui::Ui,
    size: Vec2,
    name: &str,
    fill_of: fn(&Tokens) -> egui::Color32,
) -> (Rect, egui::Response, bool) {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
    let hot = response.hovered() || response.has_focus();
    let line = if hot { t.accent } else { t.border };
    let fill = if hot { t.input_hover } else { fill_of(&t) };
    let width = if response.has_focus() { 1.5 } else { 1.0 };
    ui.painter().rect(
        rect,
        CONTROL,
        fill,
        Stroke::new(width, line),
        StrokeKind::Inside,
    );
    (rect, response, hot)
}

fn tile(ui: &mut egui::Ui, name: &str, words: &str) -> bool {
    let t = theme::tokens(ui);
    let size = egui::vec2(ui.available_width(), 52.0);
    let (rect, response, hot) = frame(ui, size, name, |t| t.card);
    let ink = if hot { t.accent } else { t.text };
    let x = rect.left() + 12.0;
    ui.painter().text(
        Pos2::new(x, rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(14.0),
        ink,
    );
    ui.painter().text(
        Pos2::new(x, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        words,
        egui::FontId::proportional(11.0),
        t.muted,
    );
    response.clicked()
}

fn wide(ui: &mut egui::Ui, name: &str) -> bool {
    let t = theme::tokens(ui);
    let size = egui::vec2(ui.available_width(), 32.0);
    let (rect, response, _) = frame(ui, size, name, |t| t.card_header);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        name,
        egui::TextStyle::Button.resolve(ui.style()),
        t.text,
    );
    response.clicked()
}

fn filled(ui: &mut egui::Ui, name: &str) -> bool {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(160.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
    let fill = if response.hovered() || response.has_focus() {
        t.accent.gamma_multiply(0.85)
    } else {
        t.accent
    };
    ui.painter().rect_filled(rect, CONTROL, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        name,
        egui::TextStyle::Button.resolve(ui.style()),
        t.on_accent,
    );
    response.clicked()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// A recent file: its name, what it is and when it last changed.
fn file_card(ui: &mut egui::Ui, path: &Path, width: f32) -> bool {
    let t = theme::tokens(ui);
    let name = file_name(path);
    let kind = if is_assembly(path) {
        "Assembly"
    } else if is_drawing(path) {
        "Drawing"
    } else {
        "Part"
    };
    // After a crash: opening it asks whether to restore.
    let recover = collet_app_core::has_recovery(path);
    // Read out as the whole path: two files may share a name.
    let mut spoken = path.display().to_string();
    if recover {
        spoken.push_str("  (unsaved work to recover)");
    }
    let (rect, response, hot) = frame(ui, egui::vec2(width, 88.0), &spoken, |t| t.card);
    let painter = ui.painter().with_clip_rect(rect.shrink(6.0));
    let line = |y: f32, words: &str, size: f32, ink| {
        painter.text(
            Pos2::new(rect.left() + 8.0, rect.top() + y),
            Align2::LEFT_CENTER,
            words,
            egui::FontId::proportional(size),
            ink,
        );
    };
    // The kind is named below, so the extension is left off.
    let stem = path
        .file_stem()
        .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned());
    line(18.0, &stem, 13.0, if hot { t.accent } else { t.text });
    line(40.0, kind, 11.0, t.muted);
    let when = if recover {
        "Unsaved work to recover".to_owned()
    } else {
        changed(path)
    };
    line(66.0, &when, 11.0, if recover { t.error } else { t.muted });
    response.on_hover_text(path.display().to_string()).clicked()
}

/// How long ago `path` last changed.
fn changed(path: &Path) -> String {
    let Ok(age) = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|at| at.elapsed().unwrap_or_default().as_secs())
    else {
        return "Not found".to_owned();
    };
    match age {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", age / 60),
        3600..=86_399 => format!("{} h ago", age / 3600),
        _ => format!("{} d ago", age / 86_400),
    }
}
