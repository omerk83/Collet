//! What the interface does to the project.
//!
//! Every edit is a command run through the session, the same path the command line, scripts
//! and the agent use. A panel never changes the document itself: it queues an [`Action`], and
//! the application applies the queue after the frame is drawn.

use collet_app_core::{Actor, CommandKind};
use serde_json::{Value, json};

use crate::Model;

/// Something the user asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Run a registered command with these parameters.
    Run {
        /// The command's name, such as `feature.rename`.
        command: String,
        /// Its parameters.
        params: Value,
    },
    /// Undo the last step.
    Undo,
    /// Redo the last undone step.
    Redo,
    /// Write the project to its folder.
    Save,
    /// Send the part to the slicer (`print.send_to_slicer`, then open OrcaSlicer). The window
    /// handles it, not the model: it needs the export detail from the settings.
    SendToSlicer,
    /// Open the Measure panel (Tools > Evaluate > Measure). The window handles it.
    OpenMeasure,
    /// Open Tools > Evaluate > Mass Properties.
    OpenMass,
    /// Open the Flat pattern window.
    OpenFlatten,
    /// Read a design table file into a part (the window picks the file).
    ImportTable {
        /// The part.
        part: String,
    },
    /// Write a part's design table to a file (the window picks it).
    ExportTable {
        /// The part.
        part: String,
        /// Columns to write besides those in use.
        columns: Vec<String>,
    },
    /// Export the drawing as `pdf` or `dxf` (the window picks the file).
    ExportDrawing(&'static str),
    /// Print the drawing (the window opens it as a PDF).
    PrintDrawing,
    /// Ask for the part or assembly a drawing is of (the window picks the file).
    ChooseDrawingModel,
    /// Ask for a PNG or JPEG file to put on the sheet format (the window picks it).
    ChoosePicture,
    /// Ask for a file and put it into the assembly (the window picks it).
    InsertComponent,
    /// Ask for a folder and copy the assembly and what it links into it.
    PackAndGo,
    /// Open this project or file in a tab (the window does).
    OpenFile(std::path::PathBuf),
    /// Open the part of this component to edit it where it sits (the window does).
    EditInContext(collet_core::ComponentId),
    /// Edit the layout of the assembly, making it first if it has none (the window does).
    EditLayout,
    /// Something the Versions panel asked for.
    Version(crate::versions::VersionOp),
    /// Commands a plugin proposed, run as one undo step by the actor `plugin`; all or none.
    Plugin {
        /// What the undo step is called.
        label: String,
        /// Command names with parameters, in order.
        commands: Vec<(String, Value)>,
    },
}

impl Action {
    /// A command with its parameters.
    pub fn run(command: &str, params: Value) -> Action {
        Action::Run {
            command: command.to_owned(),
            params,
        }
    }
}

/// The commands that read or write a file the user chose, with the name their failure goes by.
const FILE_COMMANDS: [(&str, &str); 3] = [
    ("part.export_step", "Export STEP"),
    ("part.import_step", "Import STEP"),
    ("part.export", "Export"),
];

/// The outcome of the last action, for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// What happened.
    pub text: String,
    /// True if it failed.
    pub error: bool,
}

/// One feature as the tree shows it, with what is needed to act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The id of its part.
    pub part: String,
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its type, such as `builtin/extrude`.
    pub feature_type: String,
    /// True if its type has a property panel.
    pub editable: bool,
    /// Its state in the last build.
    pub status: String,
    /// True if it is suppressed, also when the rollback bar hides that.
    pub suppressed: bool,
    /// The feature in front of it.
    pub previous: Option<String>,
    /// The features behind it, nearest first (at most two).
    pub next: Vec<String>,
    /// True if the part's rollback bar is not at the end.
    pub part_rolled_back: bool,
    /// True if the feature is above the part's freeze bar.
    pub frozen: bool,
    /// True if the part has a freeze bar.
    pub part_frozen: bool,
}

/// What an entry of a feature's menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Queue this action.
    Act(Action),
    /// Start typing a new name in the tree.
    Rename,
    /// Open the property panel on the feature.
    Edit,
    /// Open the script of a scripted feature in an outside editor.
    OpenScript,
}

/// An entry of a feature's menu and of the toolbar.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The words on it.
    pub label: &'static str,
    /// False if it cannot be done now.
    pub enabled: bool,
    /// What it does.
    pub what: Do,
    /// True if a new group starts here.
    pub group: bool,
}

impl Row {
    /// What can be done to this feature, in the order menus show it.
    pub fn items(&self) -> Vec<Item> {
        let target = |extra: Value| {
            let mut params = json!({"part": self.part, "id": self.id});
            if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
                params.extend(extra.clone());
            }
            params
        };
        let item = |label, enabled, action| Item {
            label,
            enabled,
            what: Do::Act(action),
            group: false,
        };
        let mut items = vec![
            Item {
                label: "Edit feature",
                enabled: self.editable && !self.frozen,
                what: Do::Edit,
                group: false,
            },
            Item {
                label: "Rename",
                enabled: true,
                what: Do::Rename,
                group: false,
            },
            item(
                if self.suppressed {
                    "Unsuppress"
                } else {
                    "Suppress"
                },
                !self.frozen,
                Action::run(
                    "feature.suppress",
                    target(json!({"suppressed": !self.suppressed})),
                ),
            ),
            item(
                "Move up",
                self.previous.is_some() && !self.frozen,
                Action::run("feature.reorder", target(json!({"before": self.previous}))),
            ),
            item(
                "Move down",
                !self.next.is_empty() && !self.frozen,
                // In front of the one after the next, or to the end.
                Action::run(
                    "feature.reorder",
                    target(json!({"before": self.next.get(1)})),
                ),
            ),
            item(
                "Roll back to here",
                self.status != "rolled_back" || self.previous.is_some(),
                Action::run(
                    "rollback.set",
                    json!({"part": self.part, "before": self.id}),
                ),
            ),
            item(
                "Roll to end",
                self.part_rolled_back,
                Action::run("rollback.set", json!({"part": self.part})),
            ),
            item(
                "Freeze to here",
                true,
                Action::run("freeze.set", json!({"part": self.part, "through": self.id})),
            ),
            item(
                "Unfreeze",
                self.part_frozen,
                Action::run("freeze.set", json!({"part": self.part})),
            ),
            item(
                "Delete",
                !self.frozen,
                Action::run("feature.delete", target(json!({}))),
            ),
        ];
        for index in [3, 5, 7, 9] {
            items[index].group = true;
        }
        if self.feature_type.starts_with("script/") && !self.feature_type.starts_with("script/std/")
        {
            items.push(Item {
                label: "Open script in editor",
                enabled: true,
                what: Do::OpenScript,
                group: true,
            });
        }
        items
    }
}

impl Model {
    /// Every feature of the last build, part by part, in order.
    pub fn rows(&self) -> Vec<Row> {
        let Some(display) = &self.display else {
            return Vec::new();
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let empty = Vec::new();
        let editable: Vec<String> = self.session.as_ref().map_or_else(Vec::new, |session| {
            let kinds = session.kinds().into_iter();
            kinds
                .filter(|kind| !kind.params.is_empty())
                .map(|kind| kind.type_name)
                .collect()
        });
        let mut rows = Vec::new();
        for part in display.report["parts"].as_array().unwrap_or(&empty) {
            let features = part["features"].as_array().unwrap_or(&empty);
            let ids: Vec<String> = features.iter().map(|f| text(&f["id"])).collect();
            let rolled = features.iter().any(|f| f["status"] == "rolled_back");
            let part_frozen = features.iter().any(|f| f["frozen"] == true);
            for (index, feature) in features.iter().enumerate() {
                rows.push(Row {
                    part: text(&part["id"]),
                    id: ids[index].clone(),
                    name: text(&feature["name"]),
                    feature_type: text(&feature["type"]),
                    editable: editable.contains(&text(&feature["type"])),
                    status: text(&feature["status"]),
                    suppressed: feature["suppressed"] == true,
                    previous: index.checked_sub(1).map(|i| ids[i].clone()),
                    next: ids.iter().skip(index + 1).take(2).cloned().collect(),
                    part_rolled_back: rolled,
                    frozen: feature["frozen"] == true,
                    part_frozen,
                });
            }
        }
        rows
    }

    /// The selected feature.
    pub fn selected_row(&self) -> Option<Row> {
        let id = self.selected.as_deref()?;
        self.rows().into_iter().find(|row| row.id == id)
    }

    /// The report of the part the selection is in: of the selected body, face, feature or
    /// plane, or the part named in the tree; else the first.
    pub fn current_part(&self) -> Option<Value> {
        let parts = self.display.as_ref()?.report["parts"].as_array()?;
        let chosen = self
            .selected_body
            .as_ref()
            .map(|(part, ..)| part.clone())
            .or_else(|| self.selection.items.last().map(|n| n.part.clone()))
            .or_else(|| self.selected_row().map(|row| row.part))
            .or_else(|| self.sketch.selected_plane.as_ref().map(|(p, _)| p.clone()))
            .or_else(|| self.picked_part.clone());
        let found = parts.iter().find(|p| chosen.as_deref() == p["id"].as_str());
        found.or_else(|| parts.first()).cloned()
    }

    /// Takes an entry of a feature's menu: queues its action, or starts the renaming.
    pub fn choose(&mut self, row: &Row, what: Do) {
        match what {
            Do::Act(action) => self.pending.push(action),
            Do::Rename => {
                self.selected = Some(row.id.clone());
                self.renaming = Some((row.id.clone(), row.name.clone()));
            }
            Do::Edit => self.start_edit(row),
            Do::OpenScript => self.open_script(&row.feature_type),
        }
    }

    /// Builds the geometry again and shows it. Unchanged features stay in the modeler's cache,
    /// so this is both Rebuild and Rebuild all until a separate force path exists.
    pub fn rebuild_shown(&mut self) {
        if self.session.is_none() {
            self.notice = Some(Notice {
                text: "No project is open.".to_owned(),
                error: true,
            });
            return;
        }
        self.show_document();
        self.revision += 1;
        self.notice = Some(Notice {
            text: "Rebuilt.".to_owned(),
            error: false,
        });
    }

    /// Does what `action` asks, builds the geometry again if the document changed, and
    /// leaves a notice for the status line. Returns the command's result.
    pub fn apply(&mut self, action: Action) -> Result<Value, String> {
        // Files the user asked for explain a failure in the problem dialog.
        let file_action = match &action {
            Action::Run { command, .. } => FILE_COMMANDS
                .iter()
                .find(|(id, _)| id == command)
                .map(|(_, title)| *title),
            _ => None,
        };
        let deleting = match &action {
            Action::Run { command, params } if command == "parameter.delete" => {
                Some(params.clone())
            }
            _ => None,
        };
        let outcome = self.act(action);
        if let (Some(params), Err(text)) = (deleting, &outcome)
            && text.contains("`keep_values`")
        {
            self.notice = None;
            self.keep_values = Some((params, text.clone()));
            return outcome.map(|(_, value)| value);
        }
        if let (Err(text), Some(title)) = (&outcome, file_action) {
            self.report(crate::problem::Problem::new(
                title,
                text.clone(),
                crate::problem::TRY_AGAIN,
            ));
            return outcome.map(|(_, value)| value);
        }
        self.notice = Some(match &outcome {
            Ok((text, _)) => Notice {
                text: text.clone(),
                error: false,
            },
            Err(text) => Notice {
                text: text.clone(),
                error: true,
            },
        });
        outcome.map(|(_, value)| value)
    }

    /// Why the model cannot be edited while the built-in agent has a change open.
    pub(crate) fn agent_holds(&self) -> Option<&'static str> {
        self.agent_open.as_ref()?;
        Some(if self.agent_running {
            "The agent is running: stop it to edit."
        } else {
            "The agent's change is waiting: accept or reject it first."
        })
    }

    fn act(&mut self, action: Action) -> Result<(String, Value), String> {
        if let Some(why) = self.agent_holds() {
            return Err(why.to_owned());
        }
        if let Some(editing) = &self.editing {
            return Err(format!("Finish or cancel \"{}\" first.", editing.title));
        }
        if let Action::Version(op) = action {
            return self.version_op(op);
        }
        let session = self.session.as_mut().ok_or("No project is open.")?;
        let (text, value, changed) = match action {
            Action::Run { command, params } => {
                // Mates and components are solved and built on this thread.
                if (command.starts_with("mate.") || command.starts_with("component."))
                    && session.kernel_busy()
                {
                    return Err(
                        "Still working on the last change. Try again in a moment.".to_owned()
                    );
                }
                let (label, kind) = session
                    .bus()
                    .registry()
                    .get(&command)
                    .map(|c| (c.label.clone(), c.kind))
                    .ok_or_else(|| format!("There is no command named {command}."))?;
                let before = session.bus().digest().to_owned();
                let value = session
                    .run(Actor::User, &command, params)
                    .map_err(|e| format!("{label}: {e}"))?;
                // Some commands the session runs (standard parts, fasteners) change the
                // document although they are not mutations of their own.
                let changed =
                    kind == CommandKind::Mutation || session.bus().digest() != before.as_str();
                (label, value, changed)
            }
            Action::Undo => {
                let label = session.undo().map_err(|e| e.to_string())?;
                (format!("Undone: {label}"), Value::Null, true)
            }
            Action::Redo => {
                let label = session.redo().map_err(|e| e.to_string())?;
                (format!("Redone: {label}"), Value::Null, true)
            }
            Action::Save => {
                session.save().map_err(|e| e.to_string())?;
                ("Saved".to_owned(), Value::Null, false)
            }
            Action::SendToSlicer
            | Action::OpenMeasure
            | Action::OpenMass
            | Action::OpenFlatten
            | Action::ImportTable { .. }
            | Action::ExportTable { .. }
            | Action::ChooseDrawingModel
            | Action::ChoosePicture
            | Action::ExportDrawing(_)
            | Action::PrintDrawing
            | Action::InsertComponent
            | Action::PackAndGo
            | Action::OpenFile(_)
            | Action::EditInContext(_)
            | Action::EditLayout => {
                return Err("this action is handled by the window.".to_owned());
            }
            Action::Plugin { label, commands } => {
                session
                    .begin(Actor::Plugin, &label)
                    .map_err(|e| format!("{label}: {e}"))?;
                for (command, params) in commands {
                    if let Err(e) = session.execute(&command, params) {
                        let _ = session.abort();
                        return Err(format!("{label}: {command}: {e}"));
                    }
                }
                session.commit().map_err(|e| format!("{label}: {e}"))?;
                (label, Value::Null, true)
            }
            Action::Version(_) => unreachable!("handled above"),
        };
        if changed {
            self.show_document();
            self.revision += 1;
            if self.selected_row().is_none() {
                self.selected = None;
            }
        }
        Ok((text, value))
    }
}
