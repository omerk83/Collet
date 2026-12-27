//! Assemblies in a session: reading the linked part files, which commands cannot do, and
//! keeping the links right when the assembly is saved (ADR-0048, ADR-0050, ADR-0051).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component as Step, Path, PathBuf};
use std::sync::Arc;

use collet_commands::builtin::{COMPONENT_INSERT, COMPONENT_LINK, COMPONENT_REPLACE};
use collet_commands::{Actor, BusError, CommandError, Snapshot};
use collet_core::{ComponentId, ConfigId, DocId, IdSource, MateId, RandomIds};
use collet_doc::{
    Assembly, Component, DiskFiles, Document, MemFiles, Part, Pose, Project, Seen, load,
};
use collet_vcs::{Git2Store, VersionStore};
use serde_json::{Value, json};

use super::shown::Bodies;
use super::{Session, SessionError, real_path};
use crate::modeling::DisplayBody;
use crate::package;

/// A project that components are copies from: its document, where it is, and the folder its
/// own links are relative to.
#[derive(Debug, Clone)]
pub(super) struct Source {
    pub(super) project: Arc<Project>,
    pub(super) dir: PathBuf,
    /// Which file or folder this is, to tell two of them apart.
    pub(super) key: PathBuf,
}

/// Why a component cannot be shown as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// Its file or document is not there; its mates are suspended.
    Missing,
    /// The part is not as it was when the assembly was last saved; a notice, not an error.
    Changed,
}

/// Something to tell the person about a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The chain of component ids from the assembly down.
    pub component: Vec<ComponentId>,
    /// What kind.
    pub kind: ProblemKind,
    /// A sentence that says what and why.
    pub message: String,
}

/// One copy of a part, placed in the assembly that was asked about.
#[derive(Debug, Clone)]
pub struct Instance {
    /// The chain of component ids from the assembly down to this copy.
    pub path: Vec<ComponentId>,
    /// The component's own name.
    pub name: String,
    /// Where it sits in the assembly.
    pub pose: Pose,
    /// True if it, or a sub-assembly it is in, is hidden.
    pub hidden: bool,
    /// The project the part is in.
    pub project: Arc<Project>,
    /// The part.
    pub part: DocId,
    /// Its configuration; `None` is Default.
    pub configuration: Option<ConfigId>,
    /// Which file or folder the project is, so equal parts can be built once.
    pub(super) source: PathBuf,
}

impl Instance {
    /// The `.colletprt`, `.colletasm` or project folder the part is in.
    pub fn file(&self) -> &Path {
        &self.source
    }
}

/// One copy of a sub-assembly, placed in the assembly that was asked about.
#[derive(Debug, Clone)]
pub struct SubAssembly {
    /// The chain of component ids from the top assembly down to this copy.
    pub path: Vec<ComponentId>,
    /// The component's own name.
    pub name: String,
    /// The assembly document's name.
    pub assembly: String,
    /// Where it sits in the top assembly.
    pub pose: Pose,
    /// True if it, or a sub-assembly it is in, is hidden.
    pub hidden: bool,
}

/// An assembly with its links followed.
#[derive(Debug, Clone, Default)]
pub struct AssemblyState {
    /// Every part copy that is there and not suppressed.
    pub instances: Vec<Instance>,
    /// The sub-assemblies those sit in, parents before their children.
    pub subassemblies: Vec<SubAssembly>,
    /// Missing and changed components.
    pub problems: Vec<Problem>,
    /// Mates that do not hold: suppressed, on a suppressed component or on a missing one.
    pub suspended: Vec<MateId>,
}

/// An assembly as it is drawn: the state and the bodies of every part copy, in part
/// coordinates (the instance's pose places them).
#[derive(Debug, Clone, Default)]
pub struct AssemblyDisplay {
    /// What the links gave.
    pub state: AssemblyState,
    /// The bodies of `state.instances[i]`; copies of one part share them.
    pub bodies: Vec<Arc<Vec<DisplayBody>>>,
}

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

/// `path` with `.` and `..` worked out, and made as real as the file system allows.
pub(super) fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for step in path.components() {
        match step {
            Step::CurDir => {}
            Step::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    real_path(&out)
}

/// The way from folder `from` to `to`, with `/`. `None` if there is none (another drive).
pub(super) fn relative(from: &Path, to: &Path) -> Option<String> {
    let from: Vec<Step> = from.components().collect();
    let to: Vec<Step> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return None;
    }
    let mut parts: Vec<String> = vec!["..".to_owned(); from.len() - shared];
    for step in &to[shared..] {
        parts.push(step.as_os_str().to_str()?.to_owned());
    }
    Some(parts.join("/"))
}

/// Reads the project at `path` (a `.colletprt`, a `.colletasm` or a project folder) without
/// writing or locking anything.
fn read_source(path: &Path) -> Result<Source, String> {
    let shown = path.display();
    let (project, dir) = if package::is_package(path) && path.is_file() {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
        let files = MemFiles {
            files: package::texts(&bytes, path).map_err(|e| e.to_string())?,
        };
        let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
        (
            load(&files).map_err(|e| format!("`{shown}`: {e}"))?.project,
            dir,
        )
    } else if path.is_dir() {
        let loaded = load(&DiskFiles::new(path)).map_err(|e| format!("`{shown}`: {e}"))?;
        (loaded.project, path.to_owned())
    } else {
        return Err(format!("`{shown}` is not there"));
    };
    Ok(Source {
        project: Arc::new(project),
        dir,
        key: tidy(path),
    })
}

/// The parts `part` builds from (Insert Part), and theirs.
fn with_sources(project: &Project, part: &DocId, found: &mut BTreeMap<DocId, Arc<Part>>) {
    let Some(doc) = project.part(part) else {
        return;
    };
    if found.insert(part.clone(), Arc::clone(doc)).is_some() {
        return;
    }
    for feature in &doc.features {
        let text = Value::Object(feature.definition.clone()).to_string();
        for other in project.parts() {
            if text.contains(&format!("\"{}\"", other.id)) {
                with_sources(project, &other.id, found);
            }
        }
    }
}

/// A project that holds only these documents and what they need to be built.
fn pruned(project: &Project, documents: Vec<Document>) -> Project {
    Project {
        name: String::new(),
        units: project.units,
        parameters: project.parameters.clone(),
        documents,
        extra: Default::default(),
    }
}

pub(crate) fn pruned_part(project: &Project, part: &DocId) -> Project {
    let mut found = BTreeMap::new();
    with_sources(project, part, &mut found);
    pruned(project, found.into_values().map(Document::Part).collect())
}

/// Loads the sources components name, each file once.
#[derive(Default)]
pub(super) struct Loader {
    files: HashMap<PathBuf, Result<Source, String>>,
    /// The session's own project, so it is read from memory.
    own: Option<Source>,
    /// What each linked document is built from: many components are copies of one.
    contents: HashMap<(PathBuf, DocId), String>,
}

impl Loader {
    pub(super) fn open(&mut self, path: &Path) -> Result<Source, String> {
        let key = tidy(path);
        if let Some(own) = &self.own
            && own.key == key
        {
            return Ok(own.clone());
        }
        self.files
            .entry(key)
            .or_insert_with(|| read_source(path))
            .clone()
    }

    /// The source of `component`, which is in an assembly of `owner`.
    pub(super) fn source(
        &mut self,
        owner: &Source,
        component: &Component,
    ) -> Result<Source, String> {
        let source = match &component.source.file {
            Some(file) => self.open(&owner.dir.join(file))?,
            None => owner.clone(),
        };
        if source
            .project
            .documents
            .iter()
            .all(|d| d.id() != &component.source.document)
        {
            return Err(format!(
                "document `{}` is not in `{}`",
                component.source.document,
                source.key.display()
            ));
        }
        Ok(source)
    }

    /// SHA-256 of what `document` of `source` is built from, without history.
    fn content(
        &mut self,
        source: &Source,
        document: &DocId,
        chain: &mut BTreeSet<(PathBuf, DocId)>,
    ) -> Result<String, String> {
        let key = (source.key.clone(), document.clone());
        if let Some(found) = self.contents.get(&key) {
            return Ok(found.clone());
        }
        let content = self.digest_content(source, document, chain)?;
        self.contents.insert(key, content.clone());
        Ok(content)
    }

    fn digest_content(
        &mut self,
        source: &Source,
        document: &DocId,
        chain: &mut BTreeSet<(PathBuf, DocId)>,
    ) -> Result<String, String> {
        let digest = |project: Project| Snapshot::new(project).digest().map_err(|e| e.to_string());
        if source.project.part(document).is_some() {
            return digest(pruned_part(&source.project, document));
        }
        let Some(assembly) = source.project.assembly(document) else {
            return Err(format!("document `{document}` is not a part or assembly"));
        };
        if !chain.insert((source.key.clone(), document.clone())) {
            return Err("an assembly contains itself".to_owned());
        }
        let mut own = (**assembly).clone();
        let mut parts = Vec::new();
        for component in &mut own.components {
            let component = Arc::make_mut(component);
            component.seen = None;
            let inner = self.source(source, component)?;
            parts.push(self.content(&inner, &component.source.document, chain)?);
        }
        chain.remove(&(source.key.clone(), document.clone()));
        let mut own = pruned(&source.project, vec![Document::Assembly(Arc::new(own))]);
        own.extra
            .insert("components_content".to_owned(), json!(parts));
        digest(own)
    }

    /// The names from `assembly` of `source` down to `target`, if it contains it.
    fn chain_to(
        &mut self,
        source: &Source,
        assembly: &DocId,
        target: &(PathBuf, DocId),
        visited: &mut BTreeSet<(PathBuf, DocId)>,
    ) -> Option<Vec<String>> {
        let found = source.project.assembly(assembly)?;
        let here = (source.key.clone(), assembly.clone());
        if &here == target {
            return Some(vec![found.name.clone()]);
        }
        if !visited.insert(here) {
            return None;
        }
        for component in &found.components {
            let Ok(inner) = self.source(source, component) else {
                continue;
            };
            if let Some(mut chain) =
                self.chain_to(&inner, &component.source.document, target, visited)
            {
                chain.insert(0, found.name.clone());
                return Some(chain);
            }
        }
        None
    }
}

/// Where the walk of an assembly tree stands.
struct Walk {
    path: Vec<ComponentId>,
    pose: Pose,
    hidden: bool,
    /// Poses that a flexible parent gives to components below, by `/`-joined ids.
    inner: BTreeMap<String, Pose>,
    chain: BTreeSet<(PathBuf, DocId)>,
}

fn walk(
    loader: &mut Loader,
    source: &Source,
    assembly: &Assembly,
    at: &Walk,
    out: &mut AssemblyState,
) {
    for component in &assembly.components {
        if component.suppressed {
            continue;
        }
        let mut path = at.path.clone();
        path.push(component.id.clone());
        let pose = at
            .inner
            .get(component.id.as_str())
            .copied()
            .unwrap_or(component.pose);
        let pose = at.pose.then_inside(&pose);
        let hidden = at.hidden || component.hidden;
        let inner = match loader.source(source, component) {
            Ok(inner) => inner,
            Err(why) => {
                out.problems.push(Problem {
                    component: path,
                    kind: ProblemKind::Missing,
                    message: format!("`{}` is missing: {why}", component.name),
                });
                continue;
            }
        };
        let document = &component.source.document;
        if let Some(seen) = &component.seen {
            let now = loader.content(&inner, document, &mut BTreeSet::new());
            if now.is_ok_and(|now| now != seen.content) {
                out.problems.push(Problem {
                    component: path.clone(),
                    kind: ProblemKind::Changed,
                    message: format!("`{}` changed since this assembly was saved", component.name),
                });
            }
        }
        if inner.project.part(document).is_some() {
            out.instances.push(Instance {
                path,
                name: component.name.clone(),
                pose,
                hidden,
                project: Arc::clone(&inner.project),
                part: document.clone(),
                configuration: component.configuration.clone(),
                source: inner.key.clone(),
            });
            continue;
        }
        let Some(sub) = inner.project.assembly(document) else {
            continue;
        };
        let here = (inner.key.clone(), document.clone());
        let mut chain = at.chain.clone();
        if !chain.insert(here) {
            out.problems.push(Problem {
                component: path,
                kind: ProblemKind::Missing,
                message: format!("`{}` contains itself", component.name),
            });
            continue;
        }
        let mut below = BTreeMap::new();
        if component.flexible {
            below.clone_from(&component.inner);
        }
        // What a flexible parent says about deeper components wins.
        let prefix = format!("{}/", component.id);
        for (key, pose) in &at.inner {
            if let Some(rest) = key.strip_prefix(&prefix) {
                below.insert(rest.to_owned(), *pose);
            }
        }
        out.subassemblies.push(SubAssembly {
            path: path.clone(),
            name: component.name.clone(),
            assembly: sub.name.clone(),
            pose,
            hidden,
        });
        let next = Walk {
            path,
            pose,
            hidden,
            inner: below,
            chain,
        };
        walk(loader, &inner, sub, &next, out);
    }
}

impl Session {
    /// The folder that the links of this project's assemblies are relative to.
    pub(super) fn link_base(&self) -> PathBuf {
        let folder = match &self.package {
            Some(file) => file.parent().unwrap_or(Path::new(".")),
            None => &self.folder,
        };
        tidy(&std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned()))
    }

    pub(super) fn source_of(&self, snapshot: &Snapshot) -> Source {
        let file = std::path::absolute(self.path()).unwrap_or_else(|_| self.path().to_owned());
        Source {
            project: Arc::new(snapshot.project.clone()),
            dir: self.link_base(),
            key: tidy(&file),
        }
    }

    fn own_source(&self) -> Source {
        self.source_of(self.bus.working())
    }

    fn loader(&self) -> Loader {
        self.loader_for(&self.own_source())
    }

    pub(super) fn loader_for(&self, own: &Source) -> Loader {
        Loader {
            own: Some(own.clone()),
            ..Loader::default()
        }
    }

    /// The assembly shown: the one chosen with [`Session::view_assembly`] while the
    /// document has it, else the one this project is.
    pub fn assembly_document(&self) -> Option<DocId> {
        let project = &self.bus.working().project;
        self.viewed
            .clone()
            .filter(|id| project.assembly(id).is_some())
            .or_else(|| self.own_assembly())
    }

    /// Chooses the assembly to look at; `None` goes back to what the project is.
    pub fn view_assembly(&mut self, id: Option<DocId>) {
        self.viewed = id;
    }

    /// The assembly this project is, if it is one: the first assembly of a `.colletasm`
    /// file, or of a project that has no parts of its own.
    pub fn own_assembly(&self) -> Option<DocId> {
        let project = &self.bus.working().project;
        let first = project.assemblies().next()?;
        let is_one = package::is_assembly(self.path()) || project.parts().next().is_none();
        is_one.then(|| first.id.clone())
    }

    /// Follows the links of an assembly of the working copy: every part copy with its pose,
    /// what is missing or changed, and which mates are suspended.
    pub fn assembly_state(&self, assembly: &DocId) -> Result<AssemblyState, SessionError> {
        self.assembly_state_in(&self.own_source(), assembly)
    }

    /// [`Session::assembly_state`] of an assembly of `own`: the working copy or a linked file.
    pub(super) fn assembly_state_in(
        &self,
        own: &Source,
        assembly: &DocId,
    ) -> Result<AssemblyState, SessionError> {
        let Some(found) = own.project.assembly(assembly) else {
            return Err(SessionError::Bus(BusError::Command(
                CommandError::NotFound {
                    what: "assembly",
                    id: assembly.to_string(),
                },
            )));
        };
        let mut out = AssemblyState::default();
        let start = Walk {
            path: Vec::new(),
            pose: Pose::default(),
            hidden: false,
            inner: BTreeMap::new(),
            chain: BTreeSet::from([(own.key.clone(), assembly.clone())]),
        };
        walk(&mut self.loader_for(own), own, found, &start, &mut out);
        let missing: BTreeSet<&ComponentId> = out
            .problems
            .iter()
            .filter(|p| p.kind == ProblemKind::Missing)
            .filter_map(|p| p.component.first())
            .collect();
        out.suspended = found
            .mates
            .iter()
            .filter(|m| {
                found.mate_suspended(m)
                    || m.elements()
                        .any(|s| s.component.first().is_some_and(|id| missing.contains(id)))
            })
            .map(|m| m.id.clone())
            .collect();
        Ok(out)
    }

    /// Builds the parts of an assembly of the working copy, each part and configuration once.
    pub fn assembly_display(&mut self, assembly: &DocId) -> Result<AssemblyDisplay, SessionError> {
        let mut state = self.assembly_state(assembly)?;
        let mut shown: HashMap<(PathBuf, DocId, Option<ConfigId>), Bodies> = HashMap::new();
        let mut bodies = Vec::with_capacity(state.instances.len());
        for instance in &state.instances {
            let key = (
                instance.source.clone(),
                instance.part.clone(),
                instance.configuration.clone(),
            );
            let made = shown.entry(key).or_insert_with(|| {
                self.shown_part(
                    &instance.project,
                    &instance.part,
                    instance.configuration.as_ref(),
                )
            });
            bodies.push(Arc::clone(made));
        }
        // A part may have changed since its component's pose was stored: show each copy where
        // the mates put it now.
        if let Some(mechanism) = self.assembly_mechanism(assembly) {
            let solved = mechanism.motion().copies;
            for instance in &mut state.instances {
                if let Some(pose) = solved.get(&instance.path) {
                    instance.pose = *pose;
                }
            }
        }
        Ok(AssemblyDisplay { state, bodies })
    }

    /// The newest history entry of `source`, if it keeps a history (ADR-0051). Nothing is
    /// written to it: a package is unpacked aside to be read.
    fn newest_entry(&self, source: &Source) -> Option<String> {
        if source.key == self.own_source().key {
            return self.log(1).ok()?.pop().map(|e| e.id.0);
        }
        let newest = |store: Result<Git2Store, _>| -> Option<String> {
            store.ok()?.log(1).ok()?.pop().map(|e| e.id.0)
        };
        if source.key.is_dir() {
            return newest(Git2Store::open_project(&source.key));
        }
        let bytes = std::fs::read(&source.key).ok()?;
        let aside = std::env::temp_dir().join(format!("collet-history-{}", RandomIds.suffix()));
        let entry = package::unpack(&bytes, &source.key, &aside)
            .ok()
            .and_then(|()| newest(Git2Store::open_history(&aside.join(package::HISTORY))));
        // Left over at worst in the system's temporary folder.
        let _ = std::fs::remove_dir_all(&aside);
        entry
    }

    /// `component.insert` and `component.replace`: reads what is to be inserted and hands the
    /// command its document, relative file, name and what it looks like.
    pub(super) fn resolve_component(
        &mut self,
        command: &str,
        mut params: Value,
    ) -> Result<Value, BusError> {
        if command != COMPONENT_INSERT && command != COMPONENT_REPLACE {
            return Ok(params);
        }
        let own = self.own_source();
        let mut loader = self.loader();
        let Some(object) = params.as_object_mut() else {
            return Ok(params);
        };
        let text = |object: &serde_json::Map<String, Value>, key: &str| {
            object.get(key).and_then(Value::as_str).map(str::to_owned)
        };
        let owner: Option<DocId> = text(object, "assembly").and_then(|s| s.parse().ok());
        let mut document: Option<DocId> = text(object, "document").and_then(|s| s.parse().ok());
        let source = match text(object, "path") {
            None if object.contains_key("file") || document.is_none() => return Ok(params),
            None => own.clone(),
            Some(path) => {
                if object.contains_key("file") {
                    return Err(rejected("give `path` or `file`, not both"));
                }
                let full = tidy(&own.dir.join(&path));
                let source = loader.open(&full).map_err(rejected)?;
                if document.is_none() {
                    let assemblies = full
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
                    let [only] = found.as_slice() else {
                        let list: Vec<String> = found
                            .iter()
                            .map(|d| format!("{} ({})", d.name().unwrap_or("?"), d.id()))
                            .collect();
                        return Err(rejected(format!(
                            "say which `document` of `{path}`: {}",
                            if list.is_empty() {
                                "it has none".to_owned()
                            } else {
                                list.join(", ")
                            }
                        )));
                    };
                    document = Some(only.id().clone());
                }
                object.remove("path");
                if let Some(id) = &document {
                    object.insert("document".to_owned(), json!(id));
                }
                if source.key != own.key {
                    let file = relative(&own.dir, &source.key).ok_or_else(|| {
                        rejected(format!(
                            "`{path}` is on another drive than the assembly; a link must be \
                             relative"
                        ))
                    })?;
                    object.insert("file".to_owned(), json!(file));
                }
                source
            }
        };
        let Some(document) = document else {
            return Ok(params);
        };
        let found = source
            .project
            .documents
            .iter()
            .find(|d| d.id() == &document);
        let Some(found) = found else {
            // The command says so for a document of this project.
            if object.contains_key("file") {
                return Err(rejected(format!("there is no document `{document}` there")));
            }
            return Ok(params);
        };
        if let Some(owner) = &owner
            && let Some(mut chain) = loader.chain_to(
                &source,
                &document,
                &(own.key.clone(), owner.clone()),
                &mut BTreeSet::new(),
            )
        {
            let top = own.project.assembly(owner).map(|a| a.name.clone());
            chain.insert(0, top.unwrap_or_default());
            return Err(rejected(format!(
                "an assembly cannot contain itself: {}",
                chain.join(" contains ")
            )));
        }
        if let (Document::Part(part), Some(configuration)) = (found, text(object, "configuration"))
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
        if !object.contains_key("name")
            && let Some(name) = found.name()
        {
            object.insert("name".to_owned(), json!(name));
        }
        if !object.contains_key("seen")
            && let Ok(content) = loader.content(&source, &document, &mut BTreeSet::new())
        {
            let seen = Seen {
                content,
                entry: self.newest_entry(&source),
                ..Seen::default()
            };
            object.insert("seen".to_owned(), json!(seen));
        }
        Ok(params)
    }

    /// Before a save: stores where the mates put the components now, which is not where they
    /// were if a part has changed. Left out while a worker holds the kernel: the next look
    /// at the assembly solves them again.
    fn record_poses(&mut self) -> Result<(), SessionError> {
        if self.kernel_busy() {
            return Ok(());
        }
        let ids: Vec<DocId> = self
            .bus
            .committed()
            .project
            .assemblies()
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let Some(solved) = self.assembly_solve(&id) else {
                continue;
            };
            if solved.poses.is_empty() && solved.inner.is_empty() {
                continue;
            }
            let before = self.bus.undo_stack().last().map(|e| e.label.clone());
            let params = json!({"assembly": id, "poses": solved.poses, "inner": solved.inner});
            self.run(Actor::User, "component.move", params)?;
            if let Some(label) = before {
                self.fold(2, &label)?;
            }
        }
        Ok(())
    }

    /// Before a save: records in every assembly what its components look like now (ADR-0051),
    /// and, if the project is about to be saved in `dir`, the way to their files from there.
    /// The change joins the last undo step. Returns the `component.link` parameters that put
    /// rewritten paths back, for a save that then fails.
    pub(super) fn record_links(&mut self, dir: Option<&Path>) -> Result<Vec<Value>, SessionError> {
        let project = &self.bus.committed().project;
        if self.bus.open_label().is_some()
            || (project.assemblies().next().is_none() && project.drawings().next().is_none())
        {
            return Ok(Vec::new());
        }
        let mut loader = self.loader();
        let own = self.own_source();
        let dir = dir.map(|d| tidy(&std::path::absolute(d).unwrap_or_else(|_| d.to_owned())));
        let mut commands = Vec::new();
        let mut undo = Vec::new();
        for assembly in own.project.assemblies() {
            let mut links = Vec::new();
            let mut back = Vec::new();
            for component in &assembly.components {
                let mut link = serde_json::Map::new();
                if let (Some(dir), Some(file)) = (&dir, &component.source.file)
                    && *dir != own.dir
                {
                    let target = tidy(&own.dir.join(file));
                    let moved = relative(dir, &target).ok_or_else(|| {
                        SessionError::Bus(rejected(format!(
                            "`{}` is on another drive than the new place of the assembly",
                            target.display()
                        )))
                    })?;
                    if &moved != file {
                        back.push(json!({"component": component.id, "file": file}));
                        link.insert("file".to_owned(), json!(moved));
                    }
                }
                if let Ok(source) = loader.source(&own, component)
                    && let Ok(content) =
                        loader.content(&source, &component.source.document, &mut BTreeSet::new())
                    && component.seen.as_ref().map(|s| &s.content) != Some(&content)
                {
                    let seen = Seen {
                        content,
                        entry: self.newest_entry(&source),
                        ..Seen::default()
                    };
                    link.insert("seen".to_owned(), json!(seen));
                }
                if !link.is_empty() {
                    link.insert("component".to_owned(), json!(component.id));
                    links.push(Value::Object(link));
                }
            }
            if !back.is_empty() {
                undo.push(json!({"assembly": assembly.id, "links": back}));
            }
            if !links.is_empty() {
                commands.push(json!({"assembly": assembly.id, "links": links}));
            }
        }
        let mut commands: Vec<(&str, Value)> =
            commands.into_iter().map(|p| (COMPONENT_LINK, p)).collect();
        // A part that changed may have a new middle, which mirrored copies turn about.
        commands.extend(
            self.stale_mirrors()
                .into_iter()
                .map(|p| ("component.pattern_edit", p)),
        );
        if let Some(dir) = &dir {
            let (moved, back) = self.drawing_links(dir)?;
            commands.extend(moved);
            undo.extend(back);
        }
        for (command, params) in commands {
            let before = self.bus.undo_stack().last().map(|e| e.label.clone());
            self.run(Actor::User, command, params)?;
            if let Some(label) = before {
                self.fold(2, &label)?;
            }
        }
        self.record_poses()?;
        Ok(undo)
    }
}
