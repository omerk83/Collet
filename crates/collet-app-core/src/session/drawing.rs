//! Drawings in a session: reading the model files a drawing links, which commands cannot do,
//! filling title blocks from them, and keeping the links right when the drawing is saved.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use collet_commands::builtin::drawing::{CREATE, LINK, SET, SheetTexts, TitleBlockOf, TitleBlocks};
use collet_commands::builtin::drawing_view::{ADD, ADD_STANDARD};
use collet_commands::{BusError, CommandError, Snapshot};
use collet_core::{ComponentId, ConfigId, DocId, SheetId};
use collet_doc::{Document, Drawing, Project, Sheet, ViewSource, configured_part};
use collet_drawing::{ModelFacts, fill, wants_mass};
use serde_json::{Value, json};

use super::assembly::{Source, relative, tidy};
use super::checks::{CheckJob, PendingCheck, gather, mass};
use super::{Session, SessionError};
use crate::modeling::{Modeler, part_properties};
use crate::package;

/// Commands that rewrite links, and the parameters that put them back.
type Relinks = (Vec<(&'static str, Value)>, Vec<Value>);

/// What is still to be weighed.
enum Weigh {
    Part {
        project: Arc<Project>,
        key: gather::Key,
    },
    Assembly(Box<mass::Job>),
}

struct TitleSheet {
    sheet: Arc<Sheet>,
    facts: Option<ModelFacts>,
    weigh: Option<Weigh>,
    problems: Vec<String>,
}

/// The title blocks of a drawing with everything read but the weights.
pub struct TitleJob {
    drawing: Arc<Drawing>,
    sheets: Vec<TitleSheet>,
}

fn filled(drawing: &Drawing, read: &TitleSheet, facts: Option<&ModelFacts>) -> SheetTexts {
    let fields = read
        .sheet
        .sheet_format
        .texts
        .iter()
        .filter(|t| !t.field.is_empty())
        .map(|t| (t.field.clone(), fill(&t.text, drawing, &read.sheet, facts)))
        .collect();
    SheetTexts {
        sheet: read.sheet.id.clone(),
        fields,
        problems: read.problems.clone(),
    }
}

impl Weigh {
    /// The mass in grams; `None` for a part with no body.
    fn run(&self, modeler: &mut Modeler, cancel: &AtomicBool) -> Result<Option<f64>, String> {
        let (project, key) = match self {
            Weigh::Part { project, key } => (project, key),
            Weigh::Assembly(job) => {
                let found = job.run(modeler, cancel)?;
                // A weight that leaves a part out would be read as the whole.
                return match found.skipped.first() {
                    Some(why) => Err(format!("the assembly cannot be weighed: {why}")),
                    None => Ok(Some(found.mass)),
                };
            }
        };
        let built = gather::build(modeler, project, key);
        let snapshot: &Snapshot = &built.0;
        let effective = snapshot.effective_project();
        let state = built.1.iter().find(|s| s.part == key.part);
        let Some((part, state)) = effective.part(&key.part).zip(state) else {
            return Ok(None);
        };
        let mass = modeler
            .mass_properties(part, state, None)
            .and_then(|found| found["mass"].as_f64());
        // A part with nothing in it yet weighs nothing worth saying so.
        if mass.is_none() && !state.bodies().is_empty() {
            return Err(format!("the weight of `{}` cannot be measured", part.name));
        }
        Ok(mass)
    }
}

impl TitleJob {
    /// The title blocks with the weight fields left empty.
    pub fn unweighed(&self) -> TitleBlocks {
        TitleBlocks {
            sheets: self
                .sheets
                .iter()
                .map(|s| filled(&self.drawing, s, s.facts.as_ref()))
                .collect(),
        }
    }

    /// The sheets whose weight is left for the kernel to work out.
    pub fn weighed_sheets(&self) -> Vec<SheetId> {
        let left = self.sheets.iter().filter(|s| s.weigh.is_some());
        left.map(|s| s.sheet.id.clone()).collect()
    }

    pub(super) fn run(
        &self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<TitleBlocks, String> {
        let mut sheets = Vec::with_capacity(self.sheets.len());
        for read in &self.sheets {
            gather::cancelled(cancel)?;
            let mut facts = read.facts.clone();
            let mut failed = None;
            if let (Some(facts), Some(weigh)) = (&mut facts, &read.weigh) {
                match weigh.run(modeler, cancel) {
                    Ok(mass) => facts.mass = mass,
                    Err(why) => failed = Some(why),
                }
            }
            let mut texts = filled(&self.drawing, read, facts.as_ref());
            texts.problems.extend(failed);
            sheets.push(texts);
        }
        Ok(TitleBlocks { sheets })
    }
}

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

/// The one part or assembly of the file at `path`, or what there is to choose from.
fn only_document(source: &Source, path: &str) -> Result<DocId, BusError> {
    let assemblies = Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(package::ASSEMBLY_EXTENSION));
    let found: Vec<&Document> = source
        .project
        .documents
        .iter()
        .filter(|d| match d {
            Document::Part(_) => !assemblies,
            Document::Assembly(_) => assemblies,
            Document::Drawing(_) | Document::Other(_) => false,
        })
        .collect();
    match found.as_slice() {
        [only] => Ok(only.id().clone()),
        _ => {
            let list: Vec<String> = found
                .iter()
                .map(|d| format!("{} ({})", d.name().unwrap_or("?"), d.id()))
                .collect();
            Err(rejected(format!(
                "say which `document` of `{path}`: {}",
                if list.is_empty() {
                    "it has none".to_owned()
                } else {
                    list.join(", ")
                }
            )))
        }
    }
}

/// True if the project is a drawing file whose drawing (the one `params` names, if it
/// names one) has no view yet, so that its units can still follow a model.
fn starts_fresh(project: &Project, params: &Value) -> bool {
    project.parts().next().is_none()
        && project.assemblies().next().is_none()
        && project
            .drawings()
            .filter(|d| {
                params["drawing"]
                    .as_str()
                    .is_none_or(|id| d.id.as_str() == id)
            })
            .all(|d| d.views.is_empty() && d.dimensions.is_empty())
}

impl Session {
    /// The configurations of the part a view or drawing shows, as (id, name), for a
    /// property panel. Empty for an assembly or a file that cannot be read.
    pub fn drawing_configurations(&mut self, model: &ViewSource) -> Vec<(ConfigId, String)> {
        let own = self.source_of(self.bus.working());
        let source = match &model.file {
            Some(file) => self.loader_for(&own).open(&own.dir.join(file)).ok(),
            None => Some(own),
        };
        let part = source.and_then(|s| s.project.part(&model.document).cloned());
        part.map_or_else(Vec::new, |part| {
            let all = part.configurations.iter();
            all.map(|c| (c.id.clone(), c.name.clone())).collect()
        })
    }

    /// The name of every component of the assembly a view shows, by its chain of ids, as
    /// `sub<1>/pin<2>`. Empty for a part or a file that cannot be read.
    pub fn drawing_components(&mut self, model: &ViewSource) -> Vec<(Vec<ComponentId>, String)> {
        let own = self.source_of(self.bus.working());
        let source = match &model.file {
            Some(file) => self.loader_for(&own).open(&own.dir.join(file)).ok(),
            None => Some(own),
        };
        let names = source.map_or_else(BTreeMap::new, |s| {
            self.component_names_in(&s, &model.document)
        });
        names
            .keys()
            .map(|path| {
                let chain = (1..=path.len())
                    .filter_map(|n| names.get(&path[..n]).map(String::as_str))
                    .collect::<Vec<_>>();
                (path.clone(), chain.join("/"))
            })
            .collect()
    }

    /// The links of `drawing` to files that are not there any more and that `picked` can
    /// stand in for (it holds the same document), as `drawing.link` takes them.
    pub fn drawing_relinks(&mut self, drawing: &DocId, picked: &Path) -> Vec<Value> {
        let own = self.source_of(self.bus.working());
        let Some(found) = own.project.drawing(drawing).cloned() else {
            return Vec::new();
        };
        let Ok(new) = self.loader_for(&own).open(picked) else {
            return Vec::new();
        };
        let Some(to) = relative(&own.dir, &new.key) else {
            return Vec::new();
        };
        let mut gone = std::collections::BTreeSet::new();
        for source in found
            .model
            .iter()
            .chain(found.views.iter().map(|v| &v.source))
        {
            let holds = new.project.part(&source.document).is_some()
                || new.project.assembly(&source.document).is_some();
            if let Some(file) = &source.file
                && holds
                && !own.dir.join(file).exists()
            {
                gone.insert(file.clone());
            }
        }
        gone.into_iter()
            .map(|from| json!({"from": from, "to": to}))
            .collect()
    }

    /// The drawing this project is, if it is one: the first drawing of a `.colletdrw`
    /// file, or of a project that has no parts or assemblies of its own.
    pub fn drawing_document(&self) -> Option<DocId> {
        let project = &self.bus.working().project;
        let first = project.drawings().next()?;
        let is_one = package::is_drawing(self.path())
            || (project.parts().next().is_none() && project.assemblies().next().is_none());
        is_one.then(|| first.id.clone())
    }

    /// `drawing.create` and `drawing.set` with a model `path`: reads the file and hands the
    /// command its document and relative file.
    pub(super) fn resolve_model(
        &mut self,
        command: &str,
        mut params: Value,
    ) -> Result<Value, BusError> {
        if !matches!(command, CREATE | SET | ADD | ADD_STANDARD) {
            return Ok(params);
        }
        let Some(model) = params.get_mut("model").and_then(Value::as_object_mut) else {
            return Ok(params);
        };
        let Some(path) = model.get("path").and_then(Value::as_str).map(str::to_owned) else {
            return Ok(params);
        };
        if model.contains_key("file") {
            return Err(rejected("give `path` or `file`, not both"));
        }
        let own = self.source_of(self.bus.working());
        let full = tidy(&own.dir.join(&path));
        let source = self.loader_for(&own).open(&full).map_err(rejected)?;
        let document = match model.get("document").and_then(Value::as_str) {
            Some(id) => DocId::parse(id).map_err(|e| rejected(e.to_string()))?,
            None => only_document(&source, &path)?,
        };
        let part = source.project.part(&document);
        if part.is_none() && source.project.assembly(&document).is_none() {
            return Err(rejected(format!(
                "`{path}` has no part or assembly `{document}`"
            )));
        }
        if let (Some(part), Some(configuration)) =
            (part, model.get("configuration").and_then(Value::as_str))
            && part
                .configurations
                .iter()
                .all(|c| c.id.as_str() != configuration)
        {
            return Err(rejected(format!(
                "part `{}` has no configuration `{configuration}`",
                part.name
            )));
        }
        model.remove("path");
        model.insert("document".to_owned(), json!(document));
        if source.key != own.key {
            let file = relative(&own.dir, &source.key).ok_or_else(|| {
                rejected(format!(
                    "`{path}` is on another drive than the drawing; a link must be relative"
                ))
            })?;
            model.insert("file".to_owned(), json!(file));
            // A drawing that shows nothing yet starts in its model's units.
            if matches!(command, CREATE | SET) && starts_fresh(&own.project, &params) {
                params["units"] = json!(source.project.units.length.symbol());
            }
        }
        Ok(params)
    }

    /// What `model` says about itself, read from the file it is in. No kernel: what
    /// weighs it is returned, when `mass` is asked for.
    fn model_facts(
        &mut self,
        own: &Source,
        model: &ViewSource,
        mass: bool,
    ) -> Result<(ModelFacts, Option<Weigh>, Vec<String>), String> {
        let source = match &model.file {
            Some(file) => self.loader_for(own).open(&own.dir.join(file))?,
            None => own.clone(),
        };
        let project: &Project = &source.project;
        let mut problems = Vec::new();
        // The drawing's units, not the model's: the title block must say what the dimensions
        // beside it are written in.
        let inch = own.project.units.length == collet_core::Unit::In;
        if let Some(assembly) = project.assembly(&model.document) {
            let weigh = match mass.then(|| self.part_copies_in(&source, &model.document)) {
                Some(Ok(copies)) => Some(Weigh::Assembly(Box::new(mass::Job::visible(copies)))),
                Some(Err(why)) => {
                    problems.push(format!("the weight cannot be worked out: {why}"));
                    None
                }
                None => None,
            };
            let facts = ModelFacts {
                name: assembly.name.clone(),
                inch,
                ..ModelFacts::default()
            };
            return Ok((facts, weigh, problems));
        }
        let part = project
            .part(&model.document)
            .ok_or_else(|| format!("`{}` is not in the model file", model.document))?;
        let configuration = model
            .configuration
            .as_ref()
            .map(|id| {
                part.configuration(id)
                    .ok_or_else(|| format!("part `{}` has no configuration `{id}`", part.name))
            })
            .transpose()?;
        let made = match configuration {
            Some(c) => configured_part(part, &project.parameters, c).0,
            None => (**part).clone(),
        };
        let properties: BTreeMap<String, String> = part_properties(project, &made)
            .into_iter()
            .filter_map(|row| {
                let name = row["name"].as_str()?.to_owned();
                if let Some(why) = row["error"].as_str() {
                    problems.push(format!("property `{name}`: {why}"));
                }
                Some((name, row["shown"].as_str()?.to_owned()))
            })
            .collect();
        let facts = ModelFacts {
            name: part.name.clone(),
            material: made.material.as_ref().map(|m| m.name.clone()),
            properties,
            mass: None,
            inch,
        };
        let weigh = mass.then(|| Weigh::Part {
            project: Arc::clone(&source.project),
            key: gather::Key {
                file: source.key.clone(),
                part: model.document.clone(),
                configuration: model.configuration.clone(),
            },
        });
        Ok((facts, weigh, problems))
    }

    /// Reads everything the title blocks of `drawing` say, without the kernel: run the job
    /// for the weights, or take [`TitleJob::unweighed`] to show the rest at once.
    pub fn prepare_title_blocks(&mut self, drawing: &DocId) -> Result<TitleJob, SessionError> {
        let own = self.source_of(self.bus.working());
        let found: Arc<Drawing> = own.project.drawing(drawing).cloned().ok_or_else(|| {
            SessionError::Bus(BusError::Command(CommandError::NotFound {
                what: "drawing",
                id: drawing.to_string(),
            }))
        })?;
        let mut sheets = Vec::with_capacity(found.sheets.len());
        for sheet in &found.sheets {
            let mut read = TitleSheet {
                sheet: Arc::clone(sheet),
                facts: None,
                weigh: None,
                problems: Vec::new(),
            };
            if let Some(model) = found.sheet_model(sheet) {
                match self.model_facts(&own, model, wants_mass(sheet)) {
                    Ok((facts, weigh, problems)) => {
                        read.facts = Some(facts);
                        read.weigh = weigh;
                        read.problems = problems;
                    }
                    Err(why) => read.problems.push(why),
                }
            }
            sheets.push(read);
        }
        Ok(TitleJob {
            drawing: found,
            sheets,
        })
    }

    /// What every title block of `drawing` says now, in the working copy.
    pub fn title_blocks(&mut self, drawing: &DocId) -> Result<TitleBlocks, SessionError> {
        let job = self.prepare_title_blocks(drawing)?;
        job.run(&mut self.modeler, &AtomicBool::new(false))
            .map_err(|e| SessionError::Bus(rejected(e)))
    }

    /// Fills the title blocks on a thread of their own, weights included; the answer is a
    /// [`TitleBlocks`]. `None` if this session's kernel was made elsewhere, in which case
    /// ask [`Session::title_blocks`].
    pub fn start_title_blocks(&mut self, job: TitleJob) -> Result<Option<PendingCheck>, BusError> {
        self.start_job(CheckJob::titles(job))
    }

    /// The `drawing.title_block` command.
    pub(super) fn read_title_blocks(&mut self, params: Value) -> Result<Value, BusError> {
        let params: TitleBlockOf = serde_json::from_value(params)
            .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?;
        let blocks = self.title_blocks(&params.drawing).map_err(|e| match e {
            SessionError::Bus(e) => e,
            other => rejected(other.to_string()),
        })?;
        serde_json::to_value(blocks).map_err(|e| rejected(e.to_string()))
    }

    /// The `drawing.link` parameters that make the model files of every drawing relative to
    /// `dir`, and those that put them back.
    pub(super) fn drawing_links(&self, dir: &Path) -> Result<Relinks, SessionError> {
        let own = self.source_of(self.bus.working());
        let mut commands = Vec::new();
        let mut undo = Vec::new();
        if dir == own.dir {
            return Ok((commands, undo));
        }
        for drawing in own.project.drawings() {
            let files: std::collections::BTreeSet<&String> = drawing
                .model
                .iter()
                .chain(drawing.views.iter().map(|v| &v.source))
                .filter_map(|s| s.file.as_ref())
                .collect();
            let mut moved = Vec::new();
            let mut back = Vec::new();
            for file in files {
                let target = tidy(&own.dir.join(file));
                let to = relative(dir, &target).ok_or_else(|| {
                    SessionError::Bus(rejected(format!(
                        "`{}` is on another drive than the new place of the drawing",
                        target.display()
                    )))
                })?;
                if &to != file {
                    moved.push(json!({"from": file, "to": to}));
                    back.push(json!({"from": to, "to": file}));
                }
            }
            if !moved.is_empty() {
                commands.push((LINK, json!({"drawing": drawing.id, "files": moved})));
                undo.push(json!({"drawing": drawing.id, "files": back}));
            }
        }
        Ok((commands, undo))
    }
}
