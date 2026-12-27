//! Help > Report a problem: a screenshot of the window, the person's arrows and pins on it, a
//! few words, and one zip with all of it (and, if they allow, the project files) that they
//! can read before they send it.
//!
//! The window is captured with egui's screenshot command, so it holds the 3D view as the
//! person saw it. The marks are kept in the screenshot's own pixels: [`bake`] draws them into
//! the PNG, and this module draws the same marks live with egui.
//!
//! Every report goes privately to the developer: the screenshot and the zip (with the project
//! files, if allowed), through the relay (`services/report-relay`), or with a GitHub token from
//! the keychain where there is no relay ([`collet_agent::report_upload`]). The person's choice
//! ([`ReportTo`], in Tools > Options and on the window itself; public is the default) says
//! whether the relay also opens a public issue. That one holds only the words the window showed,
//! with the person's name, home folder and computer name taken out
//! ([`bundle::public_words`]), and the screenshot only if they say nothing in it is private.
//!
//! **Save zip only** keeps a copy on disk and sends nothing.
//!
//! Without a connection, **Save for later** (or a send that cannot reach the server) puts the
//! report in the outbox ([`outbox`]); the person sends it from Help > Waiting reports
//! ([`waiting`]).

pub mod bake;
pub mod bundle;
pub mod outbox;
pub mod waiting;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use collet_agent::keys::{ApiKey, KeyStore, Keychain};
use collet_agent::report_upload::GITHUB_API;

use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use image::RgbaImage;

use self::bake::Mark;
use self::bundle::{Environment, Identity, Kind, Report};
use self::waiting::Kept;
use crate::Model;
use crate::settings::ReportTo;

/// The drawing tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    /// Arrows: a line with a head.
    Arrow,
    /// Boxes: a rectangle outline.
    Box,
    /// Pen: a freehand line.
    Pen,
    /// Pins: a numbered point with a text.
    Pin,
}

impl Tool {
    const ALL: [Tool; 4] = [Tool::Arrow, Tool::Box, Tool::Pen, Tool::Pin];

    fn name(self) -> &'static str {
        match self {
            Tool::Arrow => "Arrow",
            Tool::Box => "Box",
            Tool::Pen => "Pen",
            Tool::Pin => "Pin",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Closed,
    /// Frames to wait for the menu to close before the window is captured.
    Waiting(u8),
    /// The screenshot was asked for and has not arrived.
    Capturing,
    Editing,
}

/// Where the report was saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The zip.
    pub path: PathBuf,
    /// The number of project files in the zip.
    pub project_files: usize,
}

/// The private repository reports go to, unless `COLLET_REPORTS_REPO` names another.
pub const REPORTS_REPO: &str = "omerk83/collet-reports";

/// The address of the report relay (`services/report-relay`), once it is deployed;
/// `COLLET_REPORT_RELAY` overrides it. Empty: private reports use the person's own token.
pub const RELAY_URL: &str = "https://collet-report-relay.collet-report-relay.workers.dev/report";

/// Where reports go and where the token is kept.
#[derive(Clone)]
struct Destination {
    keys: Arc<dyn KeyStore>,
    api: String,
    repo: String,
    /// The relay that files private reports without a token, if there is one.
    relay: Option<String>,
}

impl Default for Destination {
    fn default() -> Destination {
        Destination {
            keys: Arc::new(Keychain::reports()),
            api: GITHUB_API.to_owned(),
            repo: std::env::var("COLLET_REPORTS_REPO").unwrap_or_else(|_| REPORTS_REPO.to_owned()),
            relay: std::env::var("COLLET_REPORT_RELAY")
                .ok()
                .or_else(|| Some(RELAY_URL.to_owned()))
                .filter(|url| !url.is_empty()),
        }
    }
}

/// The report window and what is in it.
#[derive(Default)]
pub struct ReportTool {
    /// What outlives the window: where reports go and what waits to be sent.
    kept: Kept,
    /// Counts the reports started, so that an answer finds the window that asked.
    generation: u64,
    /// True once this report was put by to be sent later.
    pub queued: bool,
    /// The outbox entry holding this report, with what the report looked like then.
    kept_copy: Option<(String, String)>,
    /// The token as typed, until it is kept.
    token_input: String,
    /// Whether a token is in the keychain; read when a report opens.
    has_token: bool,
    /// The address of the issue a sent report made.
    pub sent: Option<String>,
    /// True to show the screenshot on the public issue too; off until the person says that
    /// nothing in it is private.
    pub public_picture: bool,
    /// The id of the last upload and what the report looked like then.
    last_id: Option<(String, String)>,
    stage: Stage,
    slot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    original: Option<RgbaImage>,
    texture: Option<egui::TextureHandle>,
    /// What is drawn on the screenshot.
    pub marks: Vec<Mark>,
    /// The tool the next drag uses.
    pub tool: Tool,
    drawing: Option<Mark>,
    /// What the report is about.
    pub kind: Kind,
    /// The title of the issue.
    pub title: String,
    /// What the person wrote.
    pub description: String,
    /// True to put the project files in the zip.
    pub include_project: bool,
    /// Set once the zip is written.
    pub saved: Option<Saved>,
    /// Why the last save or send failed.
    pub error: Option<String>,
}

const MARK: Color32 = Color32::from_rgb(230, 40, 40);

impl ReportTool {
    /// Starts a report: the window is captured in a moment, then the editor opens.
    /// `description` is what the description starts with (the problem dialog passes its text).
    pub fn open(&mut self, ctx: &egui::Context, description: Option<String>) {
        self.request(description);
        ctx.request_repaint();
    }

    /// As [`ReportTool::open`] where there is no context at hand (a key press); the window's
    /// next frames do the rest.
    pub fn request(&mut self, description: Option<String>) {
        self.reset();
        self.stage = Stage::Waiting(2);
        self.include_project = true;
        self.description = description.unwrap_or_default();
        self.has_token = matches!(self.kept.destination.keys.get(), Ok(Some(_)));
    }

    /// Empties the window; what is waiting or on its way stays.
    fn reset(&mut self) {
        *self = ReportTool {
            kept: std::mem::take(&mut self.kept),
            generation: self.generation + 1,
            ..ReportTool::default()
        };
    }

    /// True while the capture or the editor is on.
    pub fn is_open(&self) -> bool {
        self.stage != Stage::Closed
    }

    /// True while the editor is showing.
    pub fn is_editing(&self) -> bool {
        self.stage == Stage::Editing
    }

    /// Takes `image` as the screenshot and opens the editor on it.
    pub fn load(&mut self, ctx: &egui::Context, image: &egui::ColorImage) {
        let [w, h] = image.size;
        let rgba: Vec<u8> = image
            .pixels
            .iter()
            .flat_map(|p| p.to_srgba_unmultiplied())
            .collect();
        self.original = RgbaImage::from_raw(w as u32, h as u32, rgba);
        self.texture = Some(ctx.load_texture(
            "report screenshot",
            image.clone(),
            egui::TextureOptions::LINEAR,
        ));
        self.stage = if self.original.is_some() {
            Stage::Editing
        } else {
            Stage::Closed
        };
    }

    fn tick(&mut self, ctx: &egui::Context) {
        match self.stage {
            Stage::Waiting(0) => {
                let slot = Arc::clone(&self.slot);
                let wake = ctx.clone();
                ctx.request_screenshot(move |image| {
                    if let Ok(mut slot) = slot.lock() {
                        *slot = Some(image);
                    }
                    wake.request_repaint();
                });
                self.stage = Stage::Capturing;
            }
            Stage::Waiting(n) => {
                self.stage = Stage::Waiting(n - 1);
                ctx.request_repaint();
            }
            Stage::Capturing => {
                let arrived = self.slot.lock().ok().and_then(|mut slot| slot.take());
                match arrived {
                    Some(image) => self.load(ctx, &image),
                    None => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
                }
            }
            Stage::Editing | Stage::Closed => {}
        }
    }

    /// The screenshot with the marks drawn in.
    fn marked(&self) -> Option<RgbaImage> {
        let mut marked = self.original.clone()?;
        bake::draw(&mut marked, &self.marks);
        Some(marked)
    }

    /// The report as it would be saved now: the screenshot with the marks drawn in.
    pub fn report(&self, model: &Model) -> Result<Report, String> {
        let original = self
            .original
            .as_ref()
            .ok_or("There is no screenshot yet.")?;
        let marked = self.marked().ok_or("There is no screenshot yet.")?;
        Ok(Report {
            annotated: png(&marked)?,
            original: png(original)?,
            project: project_folder(model),
            ..self.words(model)
        })
    }

    /// The report without its pictures and files: what the person wrote and where they were.
    fn words(&self, model: &Model) -> Report {
        let mut env = Environment::here();
        env.kernel = model
            .session
            .as_ref()
            .and_then(|s| s.kernel_name())
            .map(str::to_owned);
        env.project = model
            .folder
            .as_ref()
            .and_then(|f| f.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        env.last_problem = model.report.as_ref().map(|p| p.text());
        Report {
            kind: self.kind,
            title: self.title.clone(),
            description: self.description.clone(),
            pins: self
                .marks
                .iter()
                .filter_map(|m| match m {
                    Mark::Pin { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            annotated: Vec::new(),
            original: Vec::new(),
            project: None,
            environment: env,
        }
    }

    /// Sends the report somewhere else than the real reports repository: a test's token store
    /// and local server.
    pub fn use_destination(&mut self, keys: Arc<dyn KeyStore>, api: &str, repo: &str) {
        self.kept.destination = Destination {
            keys,
            api: api.to_owned(),
            repo: repo.to_owned(),
            relay: None,
        };
        self.has_token = matches!(self.kept.destination.keys.get(), Ok(Some(_)));
    }

    /// Sends private reports through the relay at `url` (a test's local server).
    pub fn use_relay(&mut self, url: &str) {
        self.kept.destination.relay = Some(url.to_owned());
    }

    /// Keeps the typed token in the keychain.
    pub fn keep_token(&mut self) {
        self.error = None;
        let key = ApiKey::new(&std::mem::take(&mut self.token_input));
        if key.expose().is_empty() {
            return;
        }
        match self.kept.destination.keys.set(&key) {
            Ok(()) => self.has_token = true,
            Err(e) => self.error = Some(e),
        }
    }

    /// Writes the zip to `path`.
    pub fn save_to(&mut self, model: &Model, path: &Path) {
        self.error = None;
        let result = self
            .report(model)
            .and_then(|report| bundle::write_zip(path, &report, self.include_project));
        match result {
            Ok(files) => {
                self.saved = Some(Saved {
                    path: path.to_owned(),
                    project_files: files.kept.len(),
                });
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Shows the window while a report is open.
    pub fn show(&mut self, ctx: &egui::Context, model: &Model, to: &mut ReportTo) {
        self.tick(ctx);
        self.poll_send(ctx);
        self.show_waiting(ctx);
        if self.stage != Stage::Editing {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        egui::Window::new("Report a problem")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                cancel = self.editor(ui, ctx, model, to)
            });
        if !open || cancel {
            self.reset();
        }
    }

    /// The editor's contents; true when the person cancelled.
    fn editor(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        model: &Model,
        to: &mut ReportTo,
    ) -> bool {
        ui.horizontal(|ui| {
            for tool in Tool::ALL {
                ui.selectable_value(&mut self.tool, tool, tool.name());
            }
            ui.separator();
            if ui
                .add_enabled(!self.marks.is_empty(), egui::Button::new("Undo mark"))
                .clicked()
            {
                self.marks.pop();
            }
            if ui
                .add_enabled(!self.marks.is_empty(), egui::Button::new("Clear marks"))
                .clicked()
            {
                self.marks.clear();
            }
        });
        self.canvas(
            ui,
            if *to == ReportTo::Public {
                500.0
            } else {
                360.0
            },
        );
        ui.horizontal(|ui| {
            let combo = egui::ComboBox::from_id_salt("report kind")
                .selected_text(self.kind.name())
                .show_ui(ui, |ui| {
                    for kind in Kind::ALL {
                        ui.selectable_value(&mut self.kind, kind, kind.name());
                    }
                });
            combo.response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Kind of report")
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.title)
                    .hint_text("Title")
                    .desired_width(f32::INFINITY),
            );
        });
        ui.add(
            egui::TextEdit::multiline(&mut self.description)
                .hint_text("What happened, and what did you expect?")
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );
        let mut number = 0;
        for mark in &mut self.marks {
            if let Mark::Pin { text, .. } = mark {
                number += 1;
                ui.horizontal(|ui| {
                    ui.label(format!("{number}."));
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("What this pin points at")
                            .desired_width(f32::INFINITY),
                    );
                });
            }
        }
        ui.horizontal(|ui| {
            ui.label("Send to:");
            for choice in ReportTo::ALL {
                ui.radio_value(to, choice, choice.name());
            }
        });
        let private = *to == ReportTo::Private;
        let no_server = !private && self.kept.destination.relay.is_none();
        if !private {
            self.public_preview(ui, model);
        }
        if let Some(folder) = project_folder(model) {
            let files = bundle::project_files(&folder);
            ui.checkbox(
                &mut self.include_project,
                format!(
                    "Include the project files ({} files, {} KB)",
                    files.kept.len(),
                    files.bytes() / 1024
                ),
            );
        }
        self.notice_edits(*to);
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if private && !self.has_token && self.kept.destination.relay.is_none() {
            ui.label(format!(
                "To send reports, paste a GitHub token with write access to {} (kept in your keychain, asked once).",
                self.kept.destination.repo
            ));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.token_input)
                        .password(true)
                        .hint_text("GitHub token")
                        .desired_width(300.0),
                );
                if ui.button("Keep token").clicked() {
                    self.keep_token();
                }
            });
        }
        if self.queued && self.error.is_none() {
            ui.label("Saved. Send it from Help > Waiting reports when you are online.");
        }
        if let Some(url) = &self.sent {
            ui.label(match (private, url.is_empty()) {
                (false, true) => "Sent privately. The server made no public issue.",
                _ => "Sent. Thank you.",
            });
            if !url.is_empty() && ui.button("Open the issue").clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
        }
        if let Some(saved) = &self.saved {
            ui.label(format!(
                "Saved {} ({} project files).",
                saved.path.display(),
                saved.project_files
            ));
            if let Some(parent) = saved.path.parent()
                && ui.button("Show the zip").clicked()
            {
                let path = parent.display().to_string().replace('\\', "/");
                ctx.open_url(egui::OpenUrl::new_tab(format!(
                    "file:///{}",
                    path.trim_start_matches('/')
                )));
            }
        }
        let mut cancel = false;
        ui.horizontal(|ui| {
            let sending = self.is_sending();
            let send = egui::Button::new(if sending { "Sending…" } else { "Send report" });
            let can = if private {
                self.has_token || self.kept.destination.relay.is_some()
            } else {
                !no_server
            };
            if ui
                .add_enabled(can && !sending && !self.queued && self.sent.is_none(), send)
                .clicked()
            {
                self.send(ctx, model, *to);
            }
            if ui
                .add_enabled(
                    !self.queued && self.sent.is_none(),
                    egui::Button::new("Save for later"),
                )
                .on_hover_text(
                    "No connection? Keep the report and send it from Help > Waiting reports.",
                )
                .clicked()
                && let Err(e) = self.save_for_later(model, *to)
            {
                self.error = Some(e);
            }
            if ui.button("Save zip only").clicked() {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Save the report")
                    .set_file_name(format!("collet-report-{stamp}.zip"))
                    .add_filter("Zip", &["zip"])
                    .save_file()
                {
                    self.save_to(model, &path);
                }
            }
            if ui.button("Close").clicked() {
                cancel = true;
            }
        });
        cancel
    }

    /// The screenshot with its marks, and the drawing on it.
    /// Shows exactly what anyone will be able to read, and asks about the picture.
    fn public_preview(&mut self, ui: &mut egui::Ui, model: &Model) {
        if self.kept.destination.relay.is_none() {
            ui.label("A public issue needs the report server. Choose Private.");
            return;
        }
        ui.label("Everything goes privately to the developer. Anyone can read this much:");
        let (title, body) =
            bundle::public_words(&self.words(model), &Identity::here(), self.public_picture);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("public preview")
                .max_height(90.0)
                .show(ui, |ui| {
                    ui.strong(title);
                    ui.label(body);
                });
        });
        ui.checkbox(
            &mut self.public_picture,
            "Nothing in the picture is private: show it on the public issue too",
        );
    }

    fn canvas(&mut self, ui: &mut egui::Ui, below: f32) {
        let (Some(texture), Some(original)) = (&self.texture, &self.original) else {
            return;
        };
        let size = original.dimensions();
        let (w, h) = (size.0 as f32, size.1 as f32);
        let screen = ui.ctx().content_rect();
        let shown_w = (screen.width() * 0.7).clamp(320.0, 820.0);
        // The rows below the picture must stay on screen in a low window.
        let shown_h = (screen.height() - below).max(120.0);
        let scale = (shown_w / w).min(shown_h / h);
        let (response, painter) = ui.allocate_painter(
            egui::vec2(w * scale, h * scale),
            egui::Sense::click_and_drag(),
        );
        let rect = response.rect;
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let to_image = |p: Pos2| [(p.x - rect.min.x) / scale, (p.y - rect.min.y) / scale];
        if let Some(pointer) = response.interact_pointer_pos() {
            let at = to_image(pointer);
            match self.tool {
                Tool::Arrow | Tool::Box | Tool::Pen => {
                    if response.drag_started() {
                        self.drawing = Some(match self.tool {
                            Tool::Arrow => Mark::Arrow { from: at, to: at },
                            Tool::Box => Mark::Box { a: at, b: at },
                            _ => Mark::Pen(vec![at]),
                        });
                    } else if response.dragged() {
                        match &mut self.drawing {
                            Some(Mark::Arrow { to, .. }) => *to = at,
                            Some(Mark::Box { b, .. }) => *b = at,
                            Some(Mark::Pen(points)) => points.push(at),
                            _ => {}
                        }
                    }
                }
                Tool::Pin => {
                    if response.clicked() {
                        self.marks.push(Mark::Pin {
                            at,
                            text: String::new(),
                        });
                    }
                }
            }
        }
        if response.drag_stopped()
            && let Some(mark) = self.drawing.take()
        {
            self.marks.push(mark);
        }
        let width = (bake::line_width(original) * scale).max(1.5);
        let radius = bake::pin_radius(original) * scale;
        let to_screen =
            |p: bake::Pos| Pos2::new(rect.min.x + p[0] * scale, rect.min.y + p[1] * scale);
        let stroke = Stroke::new(width, MARK);
        let mut pins = 0;
        for mark in self.marks.iter().chain(self.drawing.iter()) {
            match mark {
                Mark::Arrow { from, to } => {
                    painter.line_segment([to_screen(*from), to_screen(*to)], stroke);
                    for barb in bake::arrow_head(*from, *to, bake::line_width(original) * 6.0) {
                        painter.line_segment([to_screen(*to), to_screen(barb)], stroke);
                    }
                }
                Mark::Box { a, b } => {
                    painter.rect_stroke(
                        Rect::from_two_pos(to_screen(*a), to_screen(*b)),
                        0.0,
                        stroke,
                        egui::StrokeKind::Middle,
                    );
                }
                Mark::Pen(points) => {
                    let line: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
                    painter.add(egui::Shape::line(line, stroke));
                }
                Mark::Pin { at, .. } => {
                    pins += 1;
                    painter.circle_filled(to_screen(*at), radius, MARK);
                    painter.text(
                        to_screen(*at),
                        egui::Align2::CENTER_CENTER,
                        pins.to_string(),
                        egui::FontId::proportional(radius * 1.3),
                        Color32::WHITE,
                    );
                }
            }
        }
    }
}

/// The folder whose files a report carries: the session's working folder (for a `.colletprt`
/// that is the unpacked copy, not the file the person opened), else the folder opened.
fn project_folder(model: &Model) -> Option<PathBuf> {
    match &model.session {
        Some(session) => Some(session.folder().to_owned()),
        None => model.folder.clone(),
    }
}

/// Eight hex digits that tell one report from another; not a secret.
fn random_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    format!("{:08x}", hasher.finish() as u32)
}

fn png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| format!("encoding the screenshot: {e}"))?;
    Ok(bytes)
}
