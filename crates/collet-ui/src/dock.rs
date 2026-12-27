//! The docked panels: which there are, where they start, and what each shows.

use eframe::egui;

use crate::agent::AgentPanel;
use crate::settings::Settings;
use crate::view3d::View3d;
use crate::{Model, agent, panels, parameters, property, sketch, tree};

/// A panel of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pane {
    /// The parts and their features.
    Features,
    /// The 3D view.
    View,
    /// Details of what is selected.
    Details,
    /// The parameters table.
    Parameters,
    /// The conversation with the agent.
    Agent,
    /// The history, named versions and branches.
    Versions,
}

impl Pane {
    /// The title on the panel's tab.
    pub fn title(self) -> &'static str {
        match self {
            Pane::Features => "Features",
            Pane::View => "3D view",
            Pane::Details => "Details",
            Pane::Parameters => "Parameters",
            Pane::Agent => "Agent",
            Pane::Versions => "Versions",
        }
    }
}

impl Pane {
    /// Whether its tab has a close button: the 3D view and the feature tree stay.
    pub fn closable(self) -> bool {
        !matches!(self, Pane::View | Pane::Features)
    }
}

/// The panels as the window first shows them.
pub(crate) fn dock() -> egui_tiles::Tree<Pane> {
    let mut tiles = egui_tiles::Tiles::default();
    let features = tiles.insert_pane(Pane::Features);
    let view = tiles.insert_pane(Pane::View);
    let details = tiles.insert_pane(Pane::Details);
    let parameters = tiles.insert_pane(Pane::Parameters);
    let agent = tiles.insert_pane(Pane::Agent);
    let versions = tiles.insert_pane(Pane::Versions);
    // Versions is a tab of the feature tree's column, which is tall: a list of entries needs
    // height, and hiding the Agent panel must still give its room to the view.
    let features = tiles.insert_tab_tile(vec![features, versions]);
    let details = tiles.insert_vertical_tile(vec![details, parameters]);
    // The agent is a column of its own at the right edge, as SolidWorks' task pane.
    let mut row = egui_tiles::Linear::new(
        egui_tiles::LinearDir::Horizontal,
        vec![features, view, details, agent],
    );
    // The tree's column also holds the property panel, which needs about 250 points in a
    // window of 1280.
    row.shares.set_share(features, 1.5);
    row.shares.set_share(view, 3.5);
    row.shares.set_share(details, 1.1);
    row.shares.set_share(agent, 1.5);
    let root = tiles.insert_container(row);
    egui_tiles::Tree::new(egui::Id::unique("collet dock"), root, tiles)
}

/// Shows or hides `pane`, with the tab group that holds only it.
pub(crate) fn set_shown(tree: &mut egui_tiles::Tree<Pane>, pane: Pane, shown: bool) {
    let Some(tile) = tree.tiles.find_pane(&pane) else {
        return;
    };
    tree.set_visible(tile, shown);
    if let Some(parent) = tree.tiles.parent_of(tile)
        && let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
            tree.tiles.get(parent)
        && tabs.children.len() == 1
    {
        tree.set_visible(parent, shown);
    }
}

/// Moving between panels with the keyboard (F6 and Shift+F6, as in Windows).
#[derive(Default)]
pub(crate) struct PanelKeys {
    /// Asked for this frame: the next panel (`false`) or the one before (`true`).
    pub(crate) step: Option<bool>,
    /// Where each panel was drawn last frame.
    drawn: Vec<(Pane, egui::Rect)>,
    /// The panel that takes the keyboard when it is drawn.
    target: Option<Pane>,
}

impl PanelKeys {
    /// Gives the panel the keyboard when it is next drawn.
    pub(crate) fn go(&mut self, pane: Pane) {
        self.target = Some(pane);
    }

    /// Before the panels are drawn: finds the panel to go to, from the one that holds the
    /// focused widget.
    pub(crate) fn begin(&mut self, ctx: &egui::Context) {
        let mut drawn = std::mem::take(&mut self.drawn);
        let Some(back) = self.step.take() else {
            return;
        };
        drawn.sort_by_key(|(pane, _)| *pane as u8);
        let focused = ctx.memory(|memory| memory.focused());
        let at = focused
            .and_then(|id| ctx.read_response(id))
            .and_then(|widget| {
                let center = widget.rect.center();
                drawn.iter().position(|(_, rect)| rect.contains(center))
            });
        let count = drawn.len();
        if count == 0 {
            return;
        }
        let next = match at {
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            None if back => count - 1,
            None => 0,
        };
        self.target = Some(drawn[next].0);
    }

    /// Gives the panel a stop of its own, which Tab also passes, and draws its outline while
    /// it has the keyboard.
    fn stop(&mut self, ui: &mut egui::Ui, pane: Pane) {
        let rect = ui.max_rect();
        self.drawn.push((pane, rect));
        let id = egui::Id::unique(("collet panel", pane));
        let stop = ui.interact(rect, id, egui::Sense::focusable_noninteractive());
        stop.widget_info(|| {
            let name = format!("{} pane", pane.title());
            egui::WidgetInfo::labeled(egui::Role::Group, true, name)
        });
        if self.target == Some(pane) {
            self.target = None;
            stop.request_focus();
        }
        if stop.has_focus() {
            let stroke = ui.visuals().selection.stroke;
            ui.ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Foreground, id))
                .rect_stroke(rect.shrink(1.0), 0.0, stroke, egui::StrokeKind::Inside);
        }
    }
}

/// Draws each panel of the dock.
pub(crate) struct Panes<'a> {
    pub(crate) model: &'a mut Model,
    pub(crate) settings: Settings,
    pub(crate) view: &'a mut View3d,
    pub(crate) agent: &'a mut AgentPanel,
    /// Panels whose tab's close button was pressed this frame.
    pub(crate) closed: Vec<Pane>,
    /// Which panel the keyboard goes to.
    pub(crate) keys: &'a mut PanelKeys,
}

impl egui_tiles::Behavior<Pane> for Panes<'_> {
    fn tab_bar_color(&self, visuals: &egui::Visuals) -> egui::Color32 {
        crate::property::theme::tokens_of(visuals).panel
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        match pane {
            Pane::Features if self.model.is_drawing() => "Drawing".into(),
            Pane::View if self.model.is_drawing() => "Sheet".into(),
            _ => pane.title().into(),
        }
    }

    fn is_tab_closable(
        &self,
        tiles: &egui_tiles::Tiles<Pane>,
        tile_id: egui_tiles::TileId,
    ) -> bool {
        matches!(
            tiles.get(tile_id),
            Some(egui_tiles::Tile::Pane(pane)) if pane.closable()
        )
    }

    fn on_tab_close(
        &mut self,
        tiles: &mut egui_tiles::Tiles<Pane>,
        tile_id: egui_tiles::TileId,
    ) -> bool {
        if let Some(egui_tiles::Tile::Pane(pane)) = tiles.get(tile_id) {
            self.closed.push(*pane);
        }
        // The panel is hidden, not removed: View > Panels brings it back.
        false
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        _tile: egui_tiles::TileId,
        pane: &mut Pane,
    ) -> egui_tiles::UiResponse {
        self.keys.stop(ui, *pane);
        if *pane != Pane::View {
            crate::property::theme::colors(ui.visuals_mut());
            let tint = crate::property::theme::tokens(ui).panel;
            ui.painter().rect_filled(ui.max_rect(), 0.0, tint);
        }
        match pane {
            // As the SolidWorks PropertyManager: the panel takes the place of the tree.
            Pane::Features if self.model.editing.is_some() => property::panel(ui, self.model),
            Pane::Features if self.model.sketch.active() => {
                sketch::panel(ui, self.model);
                sketch::external::panel(ui, self.model);
            }
            Pane::Features if self.model.is_drawing() => crate::drawing::panel(ui, self.model),
            Pane::Features if self.model.is_assembly() => crate::assembly::panel(ui, self.model),
            Pane::Features => tree::features(ui, self.model),
            Pane::View if self.model.is_drawing() => crate::drawing::view(ui, self.model),
            Pane::View => {
                // While an input of the property panel picks, only its kind can be picked.
                let mut settings = self.settings;
                let picking = self.model.editing.as_ref().and_then(|e| e.filter());
                if let Some(filter) = picking {
                    settings.filter = filter;
                }
                // A right click opens the view's menu only while nothing is being drawn or picked.
                self.view.menus = !(self.model.sketch.active() || self.model.editing.is_some());
                // While a panel picks edges, a face may be picked for all its edges.
                self.view.face_menu = self
                    .model
                    .editing
                    .as_ref()
                    .is_some_and(|editing| editing.picking_faces());
                // A row of the tree lights what it stands for: under the pointer, else picked.
                let light = match self.model.row_hover.take() {
                    Some(light) => Some((light, true)),
                    None => self.model.lit_by_selection().map(|light| (light, false)),
                };
                self.view.light(light);
                self.view.status = self.model.preview_status();
                if self.model.is_assembly() {
                    crate::assembly::view(ui, self.model, self.view, settings);
                } else {
                    self.view.hold = false;
                    sketch::view(ui, self.model, self.view, settings);
                }
                if !self.model.selection.items.is_empty() {
                    // A pick in the view takes over from a row.
                    self.model.selected_body = None;
                }
                // The tree stays reachable while it is hidden behind the panel (A3).
                if !self.model.is_assembly() {
                    tree::flyout(ui.ctx(), ui.max_rect(), self.model);
                }
                if let Some(choice) = self.view.take_choice() {
                    choice.apply(self.model);
                }
            }
            Pane::Details if self.model.is_drawing() => crate::drawing::details(ui, self.model),
            Pane::Details if self.model.is_assembly() => crate::assembly::details(ui, self.model),
            Pane::Details => panels::details(ui, self.model),
            Pane::Parameters => parameters::panel(ui, self.model),
            Pane::Agent => agent::panel(ui, self.agent, self.model),
            Pane::Versions => crate::versions::panel(ui, self.model),
        }
        egui_tiles::UiResponse::None
    }

    fn simplification_options(&self) -> egui_tiles::SimplificationOptions {
        // Every panel keeps its tab, so that it can always be dragged somewhere else.
        egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..egui_tiles::SimplificationOptions::default()
        }
    }
}
