//! The open project as the panels show it.

use std::path::{Path, PathBuf};

use collet_app_core::{Display, KernelChoice, Session};

use crate::actions::{Action, Notice};
use crate::view3d::Selection;
use crate::{parameters, property};

/// The open project as the panels show it.
#[derive(Default)]
pub struct Model {
    /// The session, if a project is open.
    pub session: Option<Session>,
    /// The folder of the open project.
    pub folder: Option<PathBuf>,
    /// What [`Model::folder`] was before Save As, until the endpoint has followed.
    pub(crate) saved_from: Option<PathBuf>,
    /// The last build of its geometry.
    pub display: Option<Display>,
    /// Why there is nothing to show, if something went wrong.
    pub problem: Option<String>,
    /// The id of the selected feature.
    pub selected: Option<String>,
    /// The part whose name was clicked in the tree, while nothing else is selected.
    pub picked_part: Option<String>,
    /// The build of the document still on its way (see `builds.rs`).
    pub building: Option<u64>,
    /// The question a panel asked as it opened, still unanswered.
    pub opening: Option<u64>,
    /// The body selected by its row in Solid Bodies: part, feature that added it, slot.
    pub selected_body: Option<(String, String, u32)>,
    /// What the row under the pointer lights in the 3D view; set by the tree each frame and
    /// taken by the view.
    pub row_hover: Option<crate::view3d::Light>,
    /// A tool started by a click or a menu, which Enter then repeats.
    pub(crate) repeat_asked: Option<String>,
    /// The faces, edges and vertices under the pointer and selected in the 3D view.
    pub selection: Selection,
    /// What the panels asked for during this frame; applied after it.
    pub pending: Vec<Action>,
    /// How the last action went.
    pub notice: Option<Notice>,
    /// Session warnings the person has read ([`crate::warnings`]).
    pub warnings_seen: std::collections::BTreeSet<String>,
    /// The last action that failed, as the problem dialog tells it.
    pub report: Option<crate::problem::Problem>,
    /// True while the problem dialog is open.
    pub report_open: bool,
    /// The feature being renamed in the tree, and the name as typed so far.
    pub renaming: Option<(String, String)>,
    /// The body being renamed in the Solid Bodies folder.
    pub renaming_body: Option<crate::bodies::Renaming>,
    /// Counts the builds, so that the 3D view knows when to take the new bodies.
    pub revision: u64,
    /// The `model.tree` query as of build `tree_of`.
    tree: Option<serde_json::Value>,
    tree_of: Option<u64>,
    /// What is being typed in the parameters table.
    pub typing: parameters::Typing,
    /// The equations manager window.
    pub equations: parameters::manager::Manager,
    /// The configuration list in the tree and the design table window.
    pub configurations: crate::configurations::State,
    /// The feature being created or edited in the property panel.
    pub editing: Option<property::Editing>,
    /// Set when the view is about to show the bodies an input picks from: the kind of
    /// entity whose entries become the view's selection.
    pub adopt: Option<collet_viewport::Kind>,
    /// The Preview switch of the property panel; the application keeps it in the settings.
    pub preview: crate::settings::Preview,
    /// When the panel builds its preview.
    pub preview_timing: crate::property::PreviewTiming,
    /// How long the last preview took to build, in milliseconds.
    pub preview_ms: Option<u64>,
    /// The sketch being edited, and the datum planes picked for one.
    pub sketch: crate::sketch::Sketching,
    /// The label of the agent's open transaction: its proposal waits for Accept or Reject
    /// and nothing else may change the document meanwhile.
    pub agent_open: Option<String>,
    /// True while the built-in agent is still working on that change.
    pub(crate) agent_running: bool,
    /// The Versions panel: what it read and what is typed in it.
    pub versions: crate::versions::Versions,
    /// The comparison of two versions the 3D view shows instead of the build, if one is open.
    pub compare: Option<collet_app_core::compare::Comparison>,
    /// "Ask the agent" was pressed on this feature (part id, feature id); the agent panel
    /// takes it up between frames and sends the agent to repair it (R6-7).
    pub repair: Option<(String, String)>,
    /// "Report kernel limit" was pressed: the title and text the report starts with.
    pub limit: Option<(String, String)>,
    /// A hole whose points are being drawn on a face.
    pub(crate) placing: Option<crate::property::Placing>,
    /// "Delete and keep the values?" for a parameter in use: the delete to run again, and
    /// what uses it. `None` when the question is not open.
    pub(crate) keep_values: Option<(serde_json::Value, String)>,
    /// How the window follows the project's `scripts/` folder (R7-2).
    pub script_watch: crate::scripts::ScriptWatch,
    /// The assembly shown, when the document is one.
    pub assembly: Option<Box<crate::assembly::State>>,
    /// The drawing shown, when the document is one.
    pub(crate) drawing: Option<Box<crate::drawing::State>>,
    /// The assembly this part is being edited in.
    pub(crate) context: Option<Box<crate::in_context::InContext>>,
    /// A click on a neighbour that waits to be looked up there.
    pub(crate) context_pick: Option<crate::in_context::Pick>,
    /// The user's configuration folder, where the drawing presets and saved sheet formats
    /// are; `None` in a window that keeps no settings.
    pub(crate) config: Option<std::path::PathBuf>,
}

impl Model {
    /// The unit of length of the open document; millimetres when none is open.
    pub fn length_unit(&self) -> collet_core::Unit {
        self.session.as_ref().map_or(collet_core::Unit::Mm, |s| {
            s.working_snapshot().project.units.length
        })
    }

    /// What the selected row of the tree lights in the 3D view: a body picked in Solid
    /// Bodies, else the faces the selected feature made.
    pub fn lit_by_selection(&self) -> Option<crate::view3d::Light> {
        use crate::view3d::Light;
        if let Some((part, feature, slot)) = &self.selected_body {
            return Some(Light::Body {
                part: part.clone(),
                feature: feature.clone(),
                slot: *slot,
            });
        }
        let feature = self.selected.as_deref()?;
        let part = crate::panels::parts(self).iter().find(|part| {
            crate::panels::list(&part["features"])
                .iter()
                .any(|f| f["id"] == feature)
        })?;
        Some(Light::Made {
            part: crate::panels::text(&part["id"]).to_owned(),
            feature: feature.to_owned(),
        })
    }

    /// The project as the `model.tree` query describes it: parameters with their values,
    /// parts and features. Asked again after every build.
    pub fn tree(&mut self) -> Option<serde_json::Value> {
        let session = self.session.as_mut()?;
        if self.tree_of != Some(self.revision) {
            let asked = session.run(
                collet_app_core::Actor::User,
                "model.tree",
                serde_json::json!({}),
            );
            // While a transaction is open the last answer stands.
            if let Ok(tree) = asked {
                self.tree = Some(tree);
                self.tree_of = Some(self.revision);
            }
        }
        self.tree.clone()
    }

    /// Keeps drawing presets and sheet formats in `config`.
    pub(crate) fn use_config(&mut self, config: Option<std::path::PathBuf>) {
        if let Some(session) = &mut self.session {
            session.set_presets(config.clone());
        }
        self.config = config;
    }

    pub(crate) fn open(folder: &Path, kernel: Option<KernelChoice>) -> Model {
        // The window is the project's only writer while it has it open (collet_app_core::lock).
        let opened = Session::open_exclusive(folder).and_then(|mut session| {
            if let Some(kernel) = kernel {
                session.use_kernel(kernel)?;
            }
            Ok(session)
        });
        match opened {
            Ok(session) => {
                let mut model = Model {
                    session: Some(session),
                    folder: Some(folder.to_owned()),
                    ..Model::default()
                };
                model.show_document();
                model
            }
            Err(e) => Model {
                problem: Some(format!("{}: {e}", folder.display())),
                ..Model::default()
            },
        }
    }
}
