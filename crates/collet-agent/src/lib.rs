//! The agent's side of Collet (architecture.md section 11, ADR-0011).
//!
//! For now this is the tool layer only: [`ToolLayer`] turns the command registry into tools a
//! model can call, and runs them on a [`Session`]. The MCP server (`collet-mcp`) serves the
//! same tools; the built-in agent will use them too, so an external chat and the window's
//! agent can do exactly the same things.
//!
//! Every registry command is a tool, named with `_` for `.` (`feature.create` becomes
//! `feature_create`). Besides them: `rebuild`, `undo`, `redo`, `save`, `feature_schema`,
//! `mass_properties`, `step_faces` and `step_compare` (rebuilding an import, [`step`]) and the
//! eyes, which are read-only: `view_picture`, `section_picture`, `selection` and `measure` (pictures reach the model as image blocks; ADR-0020).
//! For drawings, `drawing_check` and `design_review` report what is missing or hard to make.
//!
//! A tool that changes the document runs as one transaction (one undo step). On a project
//! of its own (the headless server) the project is saved after it, so the files on disk are
//! always what the model last did; in the window ([`ToolLayer::for_window`]) the person
//! saves, as after their own changes. Its result
//! ends with the rebuild status of every feature, so the model sees at once what its change
//! did. A failed call is a result marked as an error with the command's message; it changes
//! nothing.

pub mod claude;
pub mod compact;
mod dimension_part;
mod drawing;
mod drawing_review;
pub mod engineer;
mod extra;
mod eyes;
mod frame;
mod guide;
pub mod host;
pub mod ideate;
pub mod keys;
mod lenient;
mod lenient_assembly;
pub mod live;
pub mod ollama;
mod paths;
pub mod provider;
pub mod repair;
pub mod report_upload;
pub mod run;
mod shapes;
pub mod step;
pub mod team;
pub mod unattended;
pub mod update;
pub mod web;
pub use paths::{outside_read, write_target};

use std::collections::BTreeMap;

use collet_app_core::{CommandKind, KindInfo, Session};
use collet_commands::{Actor, BusError, Registry};
use collet_core::DocId;
use serde_json::{Map, Value, json};

pub mod assembly;
pub mod attach;
mod base64;

pub use guide::{
    AGENT_INSTRUCTIONS, DESIGNER_ADDENDUM, INSTRUCTIONS, TEST_INSTRUCTIONS, WINDOW_INSTRUCTIONS,
    designer_instructions,
};

/// A tool as a model sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// The name, such as `feature_create`.
    pub name: String,
    /// What it does and when to use it.
    pub description: String,
    /// JSON Schema of the arguments (always an object schema).
    pub input_schema: Value,
    /// True if it can change the document.
    pub mutating: bool,
}

/// A picture a tool gives the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// The media type, such as `image/png`.
    pub media_type: String,
    /// The encoded picture.
    pub data: Vec<u8>,
}

impl Image {
    /// The picture as base64 text, as the Messages API and MCP carry it.
    pub fn base64(&self) -> String {
        base64::encode(&self.data)
    }

    /// A picture from its media type and base64 text; `None` if the text is not base64.
    pub fn from_base64(media_type: &str, text: &str) -> Option<Image> {
        Some(Image {
            media_type: media_type.to_owned(),
            data: base64::decode(text)?,
        })
    }
}

/// What a tool call gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    /// Compact structured JSON for the model.
    pub value: Value,
    /// True if the call failed. The document is then unchanged.
    pub is_error: bool,
    /// Pictures that go with `value` (`view_picture`, `section_picture`).
    pub images: Vec<Image>,
}

impl ToolResult {
    /// A call that worked, with this result.
    pub fn ok(value: Value) -> Self {
        Self {
            value,
            is_error: false,
            images: Vec::new(),
        }
    }

    /// The same result with a picture attached.
    #[must_use]
    pub fn with_image(mut self, image: Image) -> Self {
        self.images.push(image);
        self
    }

    /// A failed call with `code` and a message for the model.
    pub fn error(code: &str, message: impl std::fmt::Display) -> Self {
        Self {
            value: json!({"error": message.to_string(), "code": code}),
            is_error: true,
            images: Vec::new(),
        }
    }

    fn from_bus(error: &BusError) -> Self {
        let code = match error {
            BusError::Command(e) => e.code(),
            BusError::UnknownCommand(_) => "unknown_tool",
            _ => "refused",
        };
        Self::error(code, error)
    }
}

/// How a tool is carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    /// A registry command, by its id.
    Command {
        id: String,
        mutation: bool,
    },
    Rebuild,
    Undo,
    Redo,
    Save,
    FeatureSchema,
    ScriptWrite,
    MassProperties,
    ViewPicture,
    SectionPicture,
    Selection,
    Measure,
    StepFaces,
    StepCompare,
    ComponentFaces,
    DrawingCheck,
    DesignReview,
    DimensionPart,
    FrameFromLoads,
    PartBranch,
    Shape,
    WebSearch,
    WebFetch,
}

/// The tools of one session, made from its command registry and feature types.
#[derive(Debug, Clone)]
pub struct ToolLayer {
    tools: Vec<Tool>,
    actions: BTreeMap<String, Action>,
    origin: String,
    /// True if the project is saved after every change (the headless server); false in the
    /// window, where the person saves.
    saves: bool,
    /// True while the person has seen the call being run and said yes to it: only then may
    /// it write outside the project's folder ([`paths`]).
    outside: bool,
    /// What the person has selected in the window, as the window last said; `None` where
    /// no window is attached.
    selection: Option<Vec<Value>>,
    /// Set when the person has switched the web tools on.
    web: Option<web::WebConfig>,
}

impl ToolLayer {
    /// The tools for `session`: one per command of its registry, then the extra ones.
    /// The project is saved after every change.
    pub fn new(session: &Session) -> Self {
        Self::from_parts(session.bus().registry(), session.kinds())
    }

    /// The tools for the session of a window: the same tools, but nothing is saved after a
    /// change. The person at the window saves, as after their own changes.
    pub fn for_window(session: &Session) -> Self {
        Self::build(session.bus().registry(), session.kinds(), false)
    }

    /// The tools for a registry and a list of feature types; the project is saved after
    /// every change.
    pub fn from_parts(registry: &Registry, kinds: Vec<KindInfo>) -> Self {
        Self::build(registry, kinds, true)
    }

    fn build(registry: &Registry, kinds: Vec<KindInfo>, saves: bool) -> Self {
        let mut tools = Vec::new();
        let mut actions = BTreeMap::new();
        for command in registry.commands() {
            let mutation = command.kind == CommandKind::Mutation;
            let name = tool_name(&command.id);
            let mut description = command.description.clone();
            if mutation && saves {
                description.push_str(
                    " One undo step; the project is saved after it and the result ends with \
                     the rebuild status of every feature.",
                );
            } else if mutation {
                description.push_str(
                    " One undo step in the window's history; the result ends with the \
                     rebuild status of every feature.",
                );
            }
            tools.push(Tool {
                name: name.clone(),
                description,
                input_schema: input_schema(&command.params),
                mutating: mutation || command.kind == CommandKind::Effect,
            });
            actions.insert(
                name,
                Action::Command {
                    id: command.id.clone(),
                    mutation,
                },
            );
        }
        for (tool, action) in extra::tools(&kinds, saves) {
            actions.insert(tool.name.clone(), action);
            tools.push(tool);
        }
        for (tool, action) in step::tools()
            .into_iter()
            .zip([Action::StepFaces, Action::StepCompare])
        {
            actions.insert(tool.name.clone(), action);
            tools.push(tool);
        }
        let faces = assembly::tool();
        actions.insert(faces.name.clone(), Action::ComponentFaces);
        tools.push(faces);
        for (tool, action) in [
            (drawing::tool(), Action::DrawingCheck),
            (drawing_review::tool(), Action::DesignReview),
            (dimension_part::tool(), Action::DimensionPart),
            (frame::tool(), Action::FrameFromLoads),
        ] {
            actions.insert(tool.name.clone(), action);
            tools.push(tool);
        }
        for tool in shapes::tools() {
            actions.insert(tool.name.clone(), Action::Shape);
            tools.push(tool);
        }
        // Only a team calls it, so it is not in the list a model is shown.
        actions.insert(team::PART_BRANCH.to_owned(), Action::PartBranch);
        Self {
            tools,
            actions,
            origin: "agent".to_owned(),
            saves,
            outside: false,
            selection: None,
            web: None,
        }
    }

    /// Adds `web_search` and `web_fetch`, which the person switches on in Agent settings
    /// (they are off otherwise: they send the search words to a search engine).
    #[must_use]
    pub fn with_web(mut self, config: web::WebConfig) -> Self {
        if self.web.is_none() {
            for tool in web::tools() {
                let action = if tool.name == "web_search" {
                    Action::WebSearch
                } else {
                    Action::WebFetch
                };
                self.actions.insert(tool.name.clone(), action);
                self.tools.push(tool);
            }
        }
        self.web = Some(config);
        self
    }

    /// Tells the layer what the person has selected in the window (one JSON object per
    /// face, edge or vertex), for the `selection` tool. The window calls it before it runs
    /// a tool.
    pub fn set_selection(&mut self, items: Vec<Value>) {
        self.selection = Some(items);
    }

    /// True if the project is saved after every change.
    pub fn saves(&self) -> bool {
        self.saves
    }

    /// Says whether the person has seen the calls that follow and allowed them.
    pub fn set_outside_allowed(&mut self, allowed: bool) {
        self.outside = allowed;
    }

    /// Says who is calling, such as `mcp/claude-ai`. It goes into the undo labels, so the
    /// history shows which changes came from where.
    pub fn set_origin(&mut self, origin: &str) {
        origin.clone_into(&mut self.origin);
    }

    /// Every tool, registry commands first (by name), then the extra ones.
    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    /// The tool called `name`.
    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Runs tool `name` with `arguments` on `session`. Never fails: a failure is a result
    /// marked as an error, and then the document is as it was.
    pub fn call(&self, session: &mut Session, name: &str, mut arguments: Value) -> ToolResult {
        let notes = self.tidy(session, name, &mut arguments);
        let sent = arguments.clone();
        let result = match self.refused(session, name, &sent) {
            Some(refused) => refused,
            None => self.run(session, name, arguments),
        };
        self.explain(session, name, &sent, notes, result)
    }

    /// Takes what a small model writes for what it means ([`lenient`]).
    fn tidy(&self, session: &Session, name: &str, arguments: &mut Value) -> Vec<String> {
        match self.actions.get(name) {
            Some(Action::Command { id, .. }) => lenient::normalize(session, id, arguments),
            // The other tools that take a part want its id too.
            Some(_) => lenient::part_by_name(session, arguments),
            None => Vec::new(),
        }
    }

    fn refused(&self, session: &Session, name: &str, arguments: &Value) -> Option<ToolResult> {
        if let Some(why) = paths::refusal(session, name, arguments, self.outside) {
            return Some(ToolResult::error("refused", why));
        }
        let Some(Action::Command { id, .. }) = self.actions.get(name) else {
            return None;
        };
        lenient::refusal(session, id, arguments).map(|why| ToolResult::error("invalid_params", why))
    }

    /// Adds to a result what was changed in the call and, for a feature that was refused,
    /// what to send instead.
    fn explain(
        &self,
        session: &mut Session,
        name: &str,
        sent: &Value,
        notes: Vec<String>,
        mut result: ToolResult,
    ) -> ToolResult {
        let command = match self.actions.get(name) {
            Some(Action::Command { id, .. }) => id.as_str(),
            _ => "",
        };
        // A change to an assembly says whether its mates hold.
        let mates = (!result.is_error
            && (command.starts_with("mate.") || command.starts_with("component.")))
        .then(|| sent["assembly"].as_str()?.parse::<DocId>().ok())
        .flatten()
        .and_then(|id| assembly::summary(session, &id));
        let Value::Object(value) = &mut result.value else {
            return result;
        };
        if let Some(mates) = mates {
            value.insert("assembly".into(), mates);
        }
        if !result.is_error && matches!(command, "assembly.create" | "assembly.get") {
            value.insert("how".into(), json!(assembly::GUIDE));
        }
        if !result.is_error && matches!(command, "drawing.create" | "drawing.get") {
            value.insert("how".into(), json!(drawing::GUIDE));
        }
        if !notes.is_empty() {
            value.insert("adjusted".into(), json!(notes));
        }
        if !result.is_error {
            let steps = lenient::next_steps(session, command, sent);
            if !steps.is_empty() {
                value.insert("next".into(), json!(steps));
            }
        }
        if result.is_error
            && value["error"]
                .as_str()
                .is_some_and(|e| e.contains("there is no entity"))
        {
            let entities = [&sent["definition"]["entities"], &sent["entities"]];
            let ids: Vec<&Value> = entities
                .iter()
                .filter_map(|list| list.as_array())
                .flatten()
                .map(|e| &e["id"])
                .collect();
            value.insert("entities_sent".into(), json!(ids));
        }
        // The planes are not in the tree, and a model that cannot see them guesses.
        if !result.is_error && matches!(command, "model.tree" | "part.create") {
            value.insert("planes".into(), json!(lenient::DATUM_PLANES));
        }
        if result.is_error
            && command.starts_with("sketch.")
            && let Some(sketches) = lenient::sketches(session, sent)
        {
            value.insert("sketches".into(), sketches);
        }
        if result.is_error && matches!(command, "feature.create" | "feature.edit" | "sketch.add") {
            let part = &session.bus().working().project;
            let feature_type = match (command, sent["type"].as_str()) {
                ("sketch.add", _) => Some("builtin/sketch".to_owned()),
                (_, Some(named)) => Some(named.to_owned()),
                _ => part
                    .parts()
                    .flat_map(|p| p.features.iter())
                    .find(|f| sent["id"] == f.id.to_string())
                    .map(|f| f.feature_type.as_str().to_owned()),
            };
            match feature_type.as_deref() {
                Some("builtin/sketch") => {
                    value.insert("send".into(), json!(lenient::SKETCH_EXAMPLE));
                }
                Some(other) => {
                    let schema = extra::feature_schema(&session.kinds(), &json!({"type": other}));
                    if !schema.is_error {
                        value.insert("send".into(), schema.value["definition"].clone());
                        if other == "builtin/plane" {
                            value.insert("planes".into(), json!(lenient::DATUM_PLANES));
                        }
                    }
                }
                None => {}
            }
        }
        result
    }

    /// [`ToolLayer::call`] as the arguments stand.
    fn run(&self, session: &mut Session, name: &str, arguments: Value) -> ToolResult {
        let Some(action) = self.actions.get(name) else {
            return ToolResult::error("unknown_tool", format!("there is no tool named `{name}`"));
        };
        // Clients send `{}` or leave the arguments out for a tool without parameters.
        let arguments = if arguments.is_null() {
            Value::Object(Map::new())
        } else {
            arguments
        };
        match action {
            Action::Command {
                id,
                mutation: false,
            } => match session.run(Actor::Agent, id, arguments) {
                Ok(value) => ToolResult::ok(value),
                Err(e) => ToolResult::from_bus(&e),
            },
            Action::Command { id, mutation: true } => self.mutate(session, id, arguments),
            Action::Rebuild => ToolResult::ok(compact_report(&session.rebuild())),
            Action::Undo => self.history(session, true),
            Action::Redo => self.history(session, false),
            Action::Save => match session.save() {
                Ok(report) => ToolResult::ok(json!({
                    "written": report.written,
                    "removed": report.removed,
                })),
                Err(e) => ToolResult::error("save_failed", e),
            },
            Action::FeatureSchema => extra::feature_schema(&session.kinds(), &arguments),
            Action::ScriptWrite => extra::script_write(session, &arguments),
            Action::MassProperties => extra::mass_properties(session, &arguments),
            Action::ViewPicture => eyes::view_picture(session, &arguments),
            Action::SectionPicture => eyes::section_picture(session, &arguments),
            Action::Selection => eyes::selection(self.selection.as_deref()),
            Action::Measure => {
                let mut arguments = arguments;
                lenient::measured(session, &mut arguments);
                eyes::measure(session, &arguments)
            }
            Action::StepFaces => step::faces(session, &arguments),
            Action::StepCompare => step::compare(session, &arguments),
            Action::ComponentFaces => assembly::faces(session, &arguments),
            Action::DrawingCheck => drawing::check(session, &arguments),
            Action::DesignReview => drawing_review::review(session, &arguments),
            Action::DimensionPart => {
                self.several(session, name, |s| dimension_part::run(s, &arguments))
            }
            Action::FrameFromLoads => self.several(session, name, |s| frame::run(s, &arguments)),
            Action::PartBranch => team::keep_part(session, &arguments),
            Action::Shape => self.several(session, name, |s| shapes::run(s, name, &arguments)),
            Action::WebSearch => {
                web::search_tool(&self.web.clone().unwrap_or_default(), &arguments)
            }
            Action::WebFetch => web::fetch_tool(&arguments),
        }
    }

    /// The tools the built-in agent may call: every command and the read-only extras, but not
    /// `undo`, `redo` and `save`. What the agent does is one proposal that the person accepts
    /// or rejects as a whole.
    pub fn agent_tools(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .filter(|t| !matches!(t.name.as_str(), "undo" | "redo" | "save"))
            .cloned()
            .collect()
    }

    /// Runs tool `name` inside the transaction the caller has open on `session`: a mutation
    /// changes the transaction's working copy and is neither committed nor saved, so that
    /// the whole request is one undo step the person accepts or rejects. The result ends
    /// with the rebuild status of the working copy.
    pub fn call_open(&self, session: &mut Session, name: &str, mut arguments: Value) -> ToolResult {
        let notes = self.tidy(session, name, &mut arguments);
        let sent = arguments.clone();
        let result = match self.refused(session, name, &sent) {
            Some(refused) => refused,
            None => self.run_open(session, name, arguments),
        };
        self.explain(session, name, &sent, notes, result)
    }

    fn run_open(&self, session: &mut Session, name: &str, arguments: Value) -> ToolResult {
        let arguments = if arguments.is_null() {
            Value::Object(Map::new())
        } else {
            arguments
        };
        match self.actions.get(name) {
            Some(Action::Command { id, mutation: true }) => match session.execute(id, arguments) {
                Ok(result) => ToolResult::ok(json!({
                    "result": result,
                    "rebuild": compact_report(&session.rebuild()),
                })),
                Err(e) => ToolResult::from_bus(&e),
            },
            Some(Action::Undo | Action::Redo | Action::Save) => ToolResult::error(
                "refused",
                "That tool is not available while a request is open: the person accepts or \
                 rejects everything you did as one step.",
            ),
            Some(Action::Shape) => match shapes::run(session, name, &arguments) {
                Ok(result) => ToolResult::ok(json!({
                    "result": result,
                    "rebuild": compact_report(&session.rebuild()),
                })),
                Err(why) => ToolResult::error("refused", why),
            },
            Some(Action::FrameFromLoads) => match frame::run(session, &arguments) {
                Ok(result) => ToolResult::ok(json!({
                    "result": result,
                    "rebuild": compact_report(&session.rebuild()),
                })),
                Err(why) => ToolResult::error("refused", why),
            },
            // Inside the person's transaction: what fails half way goes with their reject.
            Some(Action::DimensionPart) => match dimension_part::run(session, &arguments) {
                Ok(result) => ToolResult::ok(json!({"result": result})),
                Err(why) => ToolResult::error("refused", why),
            },
            _ => self.run(session, name, arguments),
        }
    }

    /// A tool of several commands as its own transaction, then save and rebuild.
    fn several(
        &self,
        session: &mut Session,
        name: &str,
        run: impl FnOnce(&mut Session) -> Result<Value, String>,
    ) -> ToolResult {
        let label = format!("{name} [{}]", self.origin);
        if let Err(e) = session.begin(Actor::Agent, &label) {
            return ToolResult::from_bus(&e);
        }
        let result = match run(session) {
            Ok(result) => result,
            Err(why) => {
                let _ = session.abort();
                return ToolResult::error("refused", why);
            }
        };
        if let Err(e) = session.commit() {
            let _ = session.abort();
            return ToolResult::from_bus(&e);
        }
        self.finish(session, json!({"result": result}))
    }

    /// One mutation as its own transaction, then save and rebuild.
    fn mutate(&self, session: &mut Session, id: &str, arguments: Value) -> ToolResult {
        let label = session
            .bus()
            .registry()
            .get(id)
            .map_or(id.to_owned(), |c| c.label.clone());
        if let Err(e) = session.begin(Actor::Agent, &format!("{label} [{}]", self.origin)) {
            return ToolResult::from_bus(&e);
        }
        let result = match session.execute(id, arguments) {
            Ok(result) => result,
            Err(e) => {
                let _ = session.abort();
                return ToolResult::from_bus(&e);
            }
        };
        if let Err(e) = session.commit() {
            let _ = session.abort();
            return ToolResult::from_bus(&e);
        }
        self.finish(session, json!({"result": result}))
    }

    /// Undo or redo, then save and rebuild.
    fn history(&self, session: &mut Session, undo: bool) -> ToolResult {
        let done = if undo { session.undo() } else { session.redo() };
        match done {
            Ok(label) => {
                let key = if undo { "undone" } else { "redone" };
                self.finish(session, json!({ key: label }))
            }
            Err(e) => ToolResult::error("refused", e),
        }
    }

    /// Saves after a change (if this layer saves) and appends the rebuild status to `value`.
    fn finish(&self, session: &mut Session, mut value: Value) -> ToolResult {
        let saved = self.saves.then(|| session.save());
        let report = session.rebuild();
        if let Value::Object(map) = &mut value {
            match saved {
                Some(Ok(_)) => map.insert("saved".into(), json!(true)),
                Some(Err(e)) => map.insert("saved".into(), json!(format!("not saved: {e}"))),
                None => map.insert("saved".into(), json!(false)),
            };
            map.insert("rebuild".into(), compact_report(&report));
        }
        ToolResult::ok(value)
    }
}

/// The tool name for a command id: `feature.create` becomes `feature_create`.
pub fn tool_name(command: &str) -> String {
    command.replace('.', "_")
}

/// A command's parameter schema as a tool's input schema: the same schema without the
/// keys that only say which dialect and type it was made from.
fn input_schema(params: &Value) -> Value {
    let mut schema = params.clone();
    if let Value::Object(map) = &mut schema {
        map.remove("$schema");
        map.remove("title");
        map.entry("type").or_insert_with(|| json!("object"));
    }
    schema
}

/// The rebuild report in the form a model reads after every change: per part whether it
/// is clean, per feature its status (with the message if it is not built), and per body its
/// volume, area, validity and face classes. Sketch geometry and references that resolved
/// exactly are left out; `feature_get` and `rebuild` give more.
pub fn compact_report(report: &Value) -> Value {
    let parts: Vec<Value> = report["parts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|part| {
            let features: Vec<Value> = list(&part["features"])
                .iter()
                .map(|feature| {
                    let mut out = Map::new();
                    for key in ["id", "name", "type", "status", "message", "warnings"] {
                        if let Some(value) = feature.get(key) {
                            out.insert(key.into(), value.clone());
                        }
                    }
                    if let Some(sketch) = feature.get("sketch") {
                        out.insert(
                            "sketch".into(),
                            json!({
                                "degrees_of_freedom": sketch["degrees_of_freedom"],
                                "free": sketch["free"],
                            }),
                        );
                    }
                    let unsure: Vec<&Value> = list(&feature["references"])
                        .iter()
                        .filter(|r| r["outcome"] != "exact")
                        .collect();
                    if !unsure.is_empty() {
                        out.insert("references".into(), json!(unsure));
                    }
                    Value::Object(out)
                })
                .collect();
            let bodies: Vec<Value> = list(&part["bodies"])
                .iter()
                .map(|body| {
                    let mut out = Map::new();
                    for key in ["feature", "volume", "area", "valid", "surfaces"] {
                        if let Some(value) = body.get(key) {
                            out.insert(key.into(), value.clone());
                        }
                    }
                    Value::Object(out)
                })
                .collect();
            let mut out = json!({
                "id": part["id"],
                "name": part["name"],
                "clean": part["clean"],
                "features": features,
                "bodies": bodies,
            });
            // What the part must meet, with the measured numbers (the designer reads these).
            if !list(&part["requirements"]).is_empty() {
                out["requirements"] = part["requirements"].clone();
            }
            out
        })
        .collect();
    json!({"clean": report["clean"], "parts": parts})
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
