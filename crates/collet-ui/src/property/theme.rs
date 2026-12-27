//! The colours and sizes of the feature panels, from the owner's design (2026-12-26): cards on a
//! tinted panel, one accent from the brand palette, 24 point controls. They hold inside a
//! panel only; the rest of the window keeps its theme.

use eframe::egui;
use egui::{Color32, CornerRadius, Stroke};

/// The corner radius of a control, and of a card.
pub(crate) const CONTROL: u8 = 4;
pub(crate) const CARD: u8 = 6;
/// The height of a button or a field.
pub(crate) const HEIGHT: f32 = 24.0;

/// The colours of one theme.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tokens {
    pub panel: Color32,
    pub card: Color32,
    pub card_header: Color32,
    pub input: Color32,
    pub input_hover: Color32,
    pub pick: Color32,
    pub accent: Color32,
    /// Words and marks on the accent.
    pub on_accent: Color32,
    pub accent_light: Color32,
    pub focus: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub error_fill: Color32,
    pub error_border: Color32,
    pub error: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

const LIGHT: Tokens = Tokens {
    panel: hex(0x00F1_F3F5),
    card: hex(0x00FF_FFFF),
    card_header: hex(0x00E9_ECEF),
    input: hex(0x00FF_FFFF),
    input_hover: hex(0x00EC_F6F6),
    pick: hex(0x00E8_F4F8),
    accent: hex(0x0024_9D9B),
    on_accent: hex(0x00FF_FFFF),
    accent_light: hex(0x00E6_F7F7),
    focus: hex(0x0024_9D9B),
    text: hex(0x001A_1F2C),
    muted: hex(0x005C_677D),
    border: hex(0x00D5_DAE0),
    border_strong: hex(0x00A9_B1BA),
    error_fill: hex(0x00FF_F0F0),
    error_border: hex(0x00E0_3131),
    error: hex(0x00C9_2A2A),
};

const DARK: Tokens = Tokens {
    panel: hex(0x0014_1A29),
    card: hex(0x001C_2438),
    card_header: hex(0x0022_2D46),
    input: hex(0x0018_1F30),
    input_hover: hex(0x0024_2E47),
    pick: hex(0x0017_2A3A),
    accent: hex(0x002B_B3B1),
    on_accent: hex(0x00FF_FFFF),
    accent_light: hex(0x0017_3C3E),
    focus: hex(0x0076_E5E3),
    text: hex(0x00E2_E8F0),
    muted: hex(0x0094_A3B8),
    border: hex(0x002A_354E),
    border_strong: hex(0x0039_4766),
    error_fill: hex(0x0033_1416),
    error_border: hex(0x00E5_3E3E),
    error: hex(0x00F8_7171),
};

/// The colours that go with the theme `ui` is drawn in.
pub(crate) fn tokens(ui: &egui::Ui) -> Tokens {
    tokens_of(ui.visuals())
}

/// The colours that go with `visuals`.
pub(crate) fn tokens_of(visuals: &egui::Visuals) -> Tokens {
    if visuals.dark_mode { DARK } else { LIGHT }
}

/// Whether the panel being drawn has the new design. Only the Hole panel has it until the owner
/// approves it for the others.
pub(crate) fn on(ui: &egui::Ui) -> bool {
    ui.data(|data| data.get_temp(switch()).unwrap_or(false))
}

/// Says whether what is drawn from here has the new design.
pub(crate) fn set(ui: &egui::Ui, on: bool) {
    ui.data_mut(|data| data.insert_temp(switch(), on));
}

fn switch() -> egui::Id {
    egui::Id::unique("panel design")
}

/// Gives everything drawn in `ui` from here the panel's look.
pub(crate) fn apply(ui: &mut egui::Ui) {
    let spacing = ui.spacing_mut();
    spacing.interact_size.y = HEIGHT;
    spacing.button_padding = egui::vec2(8.0, 3.0);
    spacing.item_spacing = egui::vec2(6.0, 6.0);
    spacing.icon_width = 16.0;
    let visuals = ui.visuals_mut();
    colors(visuals);
    // The panel's own ink; panes and dialogs keep the theme's, which the icons are drawn in.
    let text = tokens_of(visuals).text;
    let widgets = &mut visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.fg_stroke.color = text;
    }
}

/// The design's colours and corners without its sizes: for the side panes and the dialogs,
/// which keep their own layout.
pub(crate) fn colors(visuals: &mut egui::Visuals) {
    let t = tokens_of(visuals);
    let radius = CornerRadius::same(CONTROL);
    let widgets = &mut visuals.widgets;
    let states = [
        (&mut widgets.inactive, t.input, t.border, 1.0),
        (&mut widgets.hovered, t.input_hover, t.border_strong, 1.0),
        (&mut widgets.active, t.input, t.focus, 1.5),
        (&mut widgets.open, t.input, t.border_strong, 1.0),
    ];
    for (state, fill, line, width) in states {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::new(width, line);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    widgets.noninteractive.corner_radius = radius;
    visuals.selection.bg_fill = t.accent_light;
    visuals.selection.stroke = Stroke::new(1.0, t.accent);
    visuals.extreme_bg_color = t.input;
    visuals.error_fg_color = t.error;
}

/// Every window, dialog and menu gets the design's ground, edge and corners.
pub(crate) fn windows(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        let t = tokens_of(visuals);
        visuals.window_fill = t.panel;
        visuals.window_stroke = Stroke::new(1.0, t.border);
        visuals.window_corner_radius = CornerRadius::same(CARD);
    });
}

/// Draws a side pane other than a feature's own panel in the same look as one: the tint
/// behind it, the controls, and the room around them.
pub(crate) fn pane(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    set(ui, true);
    let tint = tokens(ui).panel;
    ui.painter().rect_filled(ui.max_rect(), 0.0, tint);
    ui.scope(|ui| {
        apply(ui);
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            let room = ui.clip_rect().right() - ui.cursor().left() - 8.0;
            ui.set_max_width(room.min(360.0));
            body(ui);
        });
    });
    // The rest of the window keeps its look.
    set(ui, false);
}
