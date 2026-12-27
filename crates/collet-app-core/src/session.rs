//! One open project.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use collet_commands::builtin::assembly_report::MATE_STATUS;
use collet_commands::builtin::drawing::TITLE_BLOCK;
use collet_commands::builtin::drawing_annotation::ANNOTATION_LIST;
use collet_commands::builtin::drawing_dimension::{
    DIMENSION_ANCHORS, DIMENSION_LIST, DIMENSION_MODEL,
};
use collet_commands::builtin::drawing_table::{BALLOON_SUGGEST, TABLE_LIST};
use collet_commands::builtin::drawing_view::ADD_STANDARD;
use collet_commands::builtin::{
    COMPONENT_LINK, EXPORT_ASSEMBLY, ExportStep, Exported, FASTEN, INSERT_STANDARD, MAX_STEP_BYTES,
    PACK_AND_GO,
};
use collet_commands::{
    Actor, Bus, BusError, CommandError, Committed, FileSink, Registry, Snapshot,
};
use collet_core::{DocId, FeatureId, IdSource, RandomIds};
use collet_doc::{
    DiskFiles, Files, LoadError, PROJECT_FILE, Project, SaveError, SaveReport, load, save,
};
use serde_json::Value;

use crate::lock::{LockError, ProjectLock};
use crate::modeling::{DisplayBody, KernelChoice, KindInfo, Modeler};
use crate::package::{self, PackageError};
use crate::scripts::LaterEdits;
use crate::versions::SessionHistory;
use recovery::Recovery;

/// Working data inside the project folder. Never committed to version history.
const WORK_DIR: &str = ".collet";

/// Why a session operation failed.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The project could not be loaded.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// The project could not be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
    /// A command or history operation failed.
    #[error(transparent)]
    Bus(#[from] BusError),
    /// A file operation outside the document failed.
    #[error("{what}: {source}")]
    Io {
        /// What was being done.
        what: String,
        /// The cause.
        source: std::io::Error,
    },
    /// The version history refused an operation.
    #[error(transparent)]
    Version(#[from] collet_vcs::VersionError),
    /// The kernel asked for is not part of this build.
    #[error("this build does not include the `{0}` kernel")]
    NoKernel(&'static str),
    /// The folder already holds a project.
    #[error("`{0}` already contains a project")]
    Exists(PathBuf),
    /// A `.colletprt` file could not be read or written.
    #[error(transparent)]
    Package(#[from] PackageError),
    /// The project folder holds a link that leads out of it ([`package::link_out`]).
    #[error(
        "`{0}` is a link that leads outside the project folder, so the project was not opened. \
         Remove the link, or replace it with the files themselves"
    )]
    LinkOut(PathBuf),
    /// Another program has the project open (see [`Session::open_exclusive`]).
    #[error(transparent)]
    Lock(#[from] LockError),
}

pub mod assembly;
mod cell_check;
pub mod checks;
pub mod collision;
pub mod context;
pub mod dimensions;
pub mod drag;
pub mod drawing;
mod drawing_export;
mod fit_views;
pub(crate) mod flat_pattern;
mod layout;
mod mate_status;
mod mirror;
mod ops;
mod pack_and_go;
pub mod recovery;
mod save;
mod shared;
pub(crate) mod sheet_views;
mod shown;
pub mod solve;
mod standard;
mod step;
mod step_export;
pub mod tables;
mod working;
pub use ops::MergeReport;
use save::{part_paths, real_path};

const IMPORT_STEP: &str = "part.import_step";
const EXPORT_STEP: &str = "part.export_step";

/// Writes `bytes` to `target` through a temporary file in the same folder, so a crash never
/// leaves half a file.
fn write_atomically(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = target.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    let temporary = folder.join(format!(".{name}.tmp"));
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, target)
}

/// The sheet a new `.colletdrw` file starts with.
fn first_sheet() -> collet_doc::Sheet {
    use collet_doc::drawing::formats;
    let paper = collet_commands::builtin::drawing::DEFAULT_PAPER;
    let (width, height) = formats::paper_named(paper).map_or((279.4, 215.9), |p| (p.long, p.short));
    collet_doc::Sheet {
        id: collet_core::SheetId::mint(),
        name: "Sheet1".to_owned(),
        paper: paper.to_owned(),
        width,
        height,
        scale: collet_doc::Scale::FULL,
        sheet_format: formats::built_in(paper, width, height),
        properties_view: None,
        projection: None,
        extra: Default::default(),
    }
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> SessionError {
    let what = what.into();
    move |source| SessionError::Io { what, source }
}

/// The built geometry of a project, as a view shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// The rebuild report: the status of every feature and the measurements of every body.
    pub report: Value,
    /// Every body with its mesh and names, in the order of the report's bodies.
    pub bodies: Vec<DisplayBody>,
}

/// An open project: the command bus, its journal and the folder it is saved in.
pub struct Session {
    /// The assembly the person chose to look at, in a project that also has parts, or
    /// besides its first one. A view setting: it is not in the document.
    viewed: Option<DocId>,
    /// The sketch open for editing: what is shown is rolled back to just after it, as
    /// SolidWorks does. A view setting: it is not in the document.
    sketching: Option<(DocId, FeatureId)>,
    bus: Bus,
    files: DiskFiles,
    folder: PathBuf,
    journal: PathBuf,
    saved: String,
    /// Digest of the document in the project's files ([`recovery::disk_digest`]).
    on_disk: String,
    /// Digest of the document in the recovery copy, if this session has one.
    autosaved: Option<String>,
    /// Why the last auto-save failed, until one works or nothing is unsaved.
    autosave_error: Option<String>,
    warnings: Vec<String>,
    modeler: Modeler,
    /// What assembly parts look like, so that they are not built to be drawn.
    meshes: shown::Meshes,
    /// The kernel and builds that checks run on their own thread keep for the next one.
    checker: checks::Checker,
    /// The `.colletprt` file this session saves to; `folder` is then its working copy.
    package: Option<PathBuf>,
    /// The kernel the modeler was made with; `None` for one made elsewhere.
    kernel: Option<KernelChoice>,
    /// The worker that builds previews; started by the first preview.
    previewer: Option<crate::preview::Previewer>,
    /// Builds what the window shows of the document, off its thread.
    builder: Option<crate::preview::Previewer>,
    /// Answers what the window asks about the model (a panel's input, a distance).
    asker: Option<crate::preview::Previewer>,
    /// Makes drawing views off the calling thread.
    pub(crate) drawer: Option<crate::drawer::Drawer>,
    /// How many checks of an assembly run off the calling thread (a stopped one may still
    /// be finishing its step when the next starts).
    checking: Arc<std::sync::atomic::AtomicUsize>,
    /// Whether previews work out the material a feature adds and removes (costs booleans).
    preview_material: bool,
    /// The hold on the folder, for a session opened with [`Session::open_exclusive`].
    lock: Option<ProjectLock>,
    /// The version history (ADR-0021); `None` if it could not be opened (a warning says why).
    history: Option<SessionHistory>,
    /// The scripts in the project's `scripts/` folder (R7-2).
    scripts: crate::scripts::Scripts,
    /// The feature types the command catalog checks against, kept in step with the scripts.
    shared_kinds: Option<crate::scripts::SharedKinds>,
    /// Part folders this session may remove on save: those present at open, and any this
    /// session has saved. A folder is removed only when its part is gone, and only inside
    /// the project folder.
    part_folders: BTreeSet<String>,
    /// Unsaved work left by a session that stopped before it saved.
    recovery: Option<Recovery>,
    /// The configuration folder whose drawing presets new drawings start from.
    presets: Option<PathBuf>,
}

impl Session {
    /// New drawings start from the presets kept in this configuration folder
    /// ([`crate::presets`]); `None` for the built-in ones.
    pub fn set_presets(&mut self, folder: Option<PathBuf>) {
        self.presets = folder;
    }

    /// Creates a project in `folder` (which may exist but must not hold a project) and opens
    /// it.
    pub fn create(folder: &Path, name: &str) -> Result<Self, SessionError> {
        if package::is_package(folder) {
            return Self::create_package(folder, name);
        }
        let mut files = DiskFiles::new(folder);
        if files
            .read(PROJECT_FILE)
            .map_err(io("checking the folder"))?
            .is_some()
        {
            return Err(SessionError::Exists(folder.to_owned()));
        }
        save(&Project::new(name), &mut files)?;
        if files
            .read(".gitignore")
            .map_err(io("reading .gitignore"))?
            .is_none()
        {
            files
                .write(".gitignore", &format!("/{WORK_DIR}/\n"))
                .map_err(io("writing .gitignore"))?;
        }
        Self::open(folder)
    }

    /// Creates the package `file` (which must not exist) holding an empty project, and opens
    /// it.
    fn create_package(file: &Path, name: &str) -> Result<Self, SessionError> {
        if file.exists() {
            return Err(SessionError::Exists(file.to_owned()));
        }
        if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(io("making the file's folder"))?;
        }
        let work = package::work_folder(file);
        {
            // Nobody else may be working on this path's copy while it is rebuilt.
            let _lock = ProjectLock::acquire(&work)?;
            package::clear(&work)?;
            let mut project = Project::new(name);
            if package::is_assembly(file) {
                let assembly = collet_doc::Assembly::new(name, "assemblies/main");
                project
                    .documents
                    .push(collet_doc::Document::Assembly(Arc::new(assembly)));
            }
            if package::is_drawing(file) {
                let mut drawing = collet_doc::Drawing::new(name, "drawings/main");
                drawing.sheets.push(Arc::new(first_sheet()));
                project
                    .documents
                    .push(collet_doc::Document::Drawing(Arc::new(drawing)));
            }
            save(&project, &mut DiskFiles::new(&work))?;
            let bytes = package::pack(&work)?;
            package::write_atomic(file, &bytes)?;
            package::mark(&work, &bytes)?;
        }
        Self::open(file)
    }

    /// Opens the project in `folder` (or the `.colletprt` file) with the built-in commands.
    pub fn open(folder: &Path) -> Result<Self, SessionError> {
        let (registry, kinds) = Self::scripted_registry();
        Self::open_inner(folder, registry, kinds, false)
    }

    /// Opens the project in `folder` as its only writer: takes the folder's lock first
    /// ([`crate::lock`]) and keeps it until the session ends. Fails with
    /// [`SessionError::Lock`] while another program has the project open this way. The
    /// window and the headless MCP server open projects like this.
    pub fn open_exclusive(folder: &Path) -> Result<Self, SessionError> {
        let (registry, kinds) = Self::scripted_registry();
        Self::open_inner(folder, registry, kinds, true)
    }

    /// True if the project files in the folder are the committed document of this session:
    /// nobody else has written them since this session loaded or saved them.
    pub fn matches_disk(&self) -> Result<bool, SessionError> {
        let disk = match &self.package {
            Some(file) => {
                let bytes =
                    std::fs::read(file).map_err(io(format!("reading `{}`", file.display())))?;
                let files = collet_doc::MemFiles {
                    files: package::texts(&bytes, file)?,
                };
                Snapshot::new(load(&files)?.project).canonical()?
            }
            None => Snapshot::new(load(&self.files)?.project).canonical()?,
        };
        let mine = self.bus.committed().canonical()?;
        let files = |map: &std::collections::BTreeMap<String, String>| {
            map.iter()
                .filter(|(path, _)| !path.starts_with('<'))
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect::<Vec<_>>()
        };
        Ok(files(&disk) == files(&mine))
    }

    /// True if this session holds its folder's lock.
    pub fn is_exclusive(&self) -> bool {
        self.lock.is_some()
    }

    /// Opens the project in `folder` (or the `.colletprt` file) with a given registry.
    pub fn open_with(folder: &Path, registry: Arc<Registry>) -> Result<Self, SessionError> {
        Self::open_inner(folder, registry, None, false)
    }

    /// The built-in commands with a catalog that follows the project's scripts.
    fn scripted_registry() -> (Arc<Registry>, Option<crate::scripts::SharedKinds>) {
        let kinds = crate::scripts::SharedKinds::new(crate::modeling::feature_set());
        let registry = Arc::new(crate::modeling::registry_with(kinds.clone()));
        (registry, Some(kinds))
    }

    /// Opens `location`: a project folder, or a `.colletprt` file, which is unpacked into its
    /// working copy first. A package is always opened as its only writer, since opening it
    /// rewrites the working copy.
    fn open_inner(
        location: &Path,
        registry: Arc<Registry>,
        kinds: Option<crate::scripts::SharedKinds>,
        exclusive: bool,
    ) -> Result<Self, SessionError> {
        let package = package::is_package(location).then(|| location.to_owned());
        let folder = match &package {
            Some(file) => package::work_folder(file),
            None => location.to_owned(),
        };
        // Before anything is written there, the lock included.
        if package.is_none()
            && let Some(link) = package::link_out(&folder)
        {
            return Err(SessionError::LinkOut(link));
        }
        let lock = (exclusive || package.is_some())
            .then(|| ProjectLock::acquire(&folder))
            .transpose()?;
        let mut recovered = false;
        if let Some(file) = &package {
            let bytes = std::fs::read(file).map_err(io(format!("reading `{}`", file.display())))?;
            recovered = package::has_unsaved_work(&folder, &bytes);
            if !recovered {
                package::clear(&folder)?;
                package::unpack(&bytes, file, &folder)?;
                package::mark(&folder, &bytes)?;
            }
        }
        let mut session = Self::open_folder(&folder, registry, kinds)?;
        session.package = package;
        // Answers about later edits are kept for the file the person knows.
        session.scripts.set_project(location);
        session.reload_scripts();
        session.lock = lock;
        session.attach_history();
        // The copy also differs from the file when a session stopped after adding history
        // entries only. The document is then as saved.
        if recovered {
            let bytes =
                std::fs::read(location).map_err(io(format!("reading `{}`", location.display())))?;
            let files = collet_doc::MemFiles {
                files: package::texts(&bytes, location)?,
            };
            let in_file = recovery::disk_digest(&Snapshot::new(load(&files)?.project))?;
            recovered = in_file != session.on_disk;
        }
        if recovered {
            // The working copy holds a save that never reached the file: keep it, and leave
            // the session unsaved so that the next Save writes it out.
            session.saved = String::new();
            session.warnings.push(
                "Changes saved by an earlier session that stopped before the file was written \
                 were recovered; save to keep them."
                    .to_owned(),
            );
        }
        session.find_recovery();
        Ok(session)
    }

    fn open_folder(
        folder: &Path,
        registry: Arc<Registry>,
        kinds: Option<crate::scripts::SharedKinds>,
    ) -> Result<Self, SessionError> {
        let files = DiskFiles::new(folder);
        let loaded = load(&files)?;
        let part_folders = part_paths(&loaded.project);
        // One journal per session; the name only has to be unique within the folder.
        let journal = folder
            .join(WORK_DIR)
            .join("journal")
            .join(format!("{}.jsonl", RandomIds.suffix()));
        let sink = FileSink::create(&journal).map_err(io("creating the journal"))?;
        let mut document = Snapshot::new(loaded.project);
        working::read(folder, &mut document);
        let bus = Bus::new(registry, document)?.with_journal(Box::new(sink));
        let saved = bus.digest().to_owned();
        let on_disk = recovery::disk_digest(bus.committed())?;
        let mut session = Self {
            bus,
            files,
            folder: folder.to_owned(),
            journal,
            saved,
            on_disk,
            autosaved: None,
            autosave_error: None,
            warnings: loaded.warnings,
            meshes: Default::default(),
            checker: Default::default(),
            modeler: Modeler::new(KernelChoice::default())
                .ok_or(SessionError::NoKernel("default"))?,
            package: None,
            viewed: None,
            sketching: None,
            kernel: Some(KernelChoice::default()),
            previewer: None,
            builder: None,
            asker: None,
            drawer: None,
            checking: Default::default(),
            preview_material: true,
            lock: None,
            history: None,
            scripts: crate::scripts::Scripts::new(folder),
            shared_kinds: kinds,
            part_folders,
            recovery: None,
            presets: None,
        };
        session.reload_scripts();
        Ok(session)
    }

    /// Builds the geometry of every part as the project stands now (inside an open
    /// transaction: the working copy) and returns the report: the status of every feature
    /// and the measurements of every body. Unchanged features come from the cache.
    pub fn rebuild(&mut self) -> Value {
        let snapshot = self.bus.working().clone();
        let states = self.modeler.rebuild(&snapshot);
        self.modeler.report(&snapshot, &states)
    }

    /// Shows the project rolled back to just after `sketch` (a part and a feature id)
    /// until this is called with `None`, for display, previews and measuring. The
    /// document, [`Session::rebuild`] and what is exported are not touched. True if that
    /// changes what is shown.
    pub fn view_sketch(&mut self, sketch: Option<(&str, &str)>) -> bool {
        let sketching = sketch.and_then(|(part, id)| Some((part.parse().ok()?, id.parse().ok()?)));
        if self.sketching == sketching {
            return false;
        }
        let before = self.shown_snapshot().rollback;
        self.sketching = sketching;
        before != self.shown_snapshot().rollback
    }

    /// The working copy as the window shows it ([`Session::view_sketch`]).
    fn shown_snapshot(&self) -> Snapshot {
        let mut snapshot = self.bus.working().clone();
        if let Some((part, sketch)) = &self.sketching
            && let Some(found) = snapshot.project.part(part)
            && let Some(at) = found.position(sketch)
            && let Some(next) = found.features.get(at + 1)
            && snapshot
                .rollback
                .get(part)
                .and_then(|bar| found.position(bar))
                .is_none_or(|bar| bar > at + 1)
        {
            let next = next.id.clone();
            snapshot.rollback.insert(part.clone(), next);
        }
        snapshot
    }

    /// [`Session::rebuild`] together with what a 3D view draws.
    pub fn display(&mut self) -> Display {
        let snapshot = self.shown_snapshot();
        let states = self.modeler.rebuild(&snapshot);
        let mut bodies = self.modeler.display(&states);
        Modeler::apply_looks(&mut bodies, &snapshot.effective_project());
        Display {
            report: self.modeler.report(&snapshot, &states),
            bodies,
        }
    }

    /// The least distance between two picks of the working copy, from the kernel.
    pub fn distance(
        &mut self,
        a: &crate::modeling::Picked,
        b: &crate::modeling::Picked,
    ) -> Option<crate::measure::Reading> {
        let snapshot = self.shown_snapshot();
        let states = self.modeler.rebuild(&snapshot);
        self.modeler.distance(&states, a, b)
    }

    /// The working copy as it stands: what a preview builds.
    pub fn working_snapshot(&self) -> Snapshot {
        self.bus.working().clone()
    }

    /// Starts building the working copy as a preview off the calling thread and returns the
    /// number of the job; a newer job supersedes it. `after` names the part and feature
    /// whose "bodies after it" are wanted as well. `None` if there is no worker: a session
    /// that builds with a kernel made elsewhere builds with [`Session::preview_now`].
    pub fn submit_preview(&mut self, after: Option<(String, String)>) -> Option<u64> {
        if self.previewer.is_none() {
            self.previewer = crate::preview::Previewer::start(self.kernel?);
        }
        let job = crate::preview::PreviewJob {
            snapshot: self.shown_snapshot(),
            kinds: self.scripts.kinds(),
            after,
            material: self.preview_material,
            before: None,
            distance: None,
        };
        Some(self.previewer.as_mut()?.submit(job))
    }

    /// The kernel this session builds with; `None` if it was handed a modeler.
    pub(crate) fn kernel_choice(&self) -> Option<KernelChoice> {
        self.kernel
    }

    /// The feature types of this session: the built-ins and the project's scripts.
    pub(crate) fn feature_set(&self) -> Arc<collet_rebuild::FeatureSet> {
        self.scripts.kinds()
    }

    /// True while a worker is inside the kernel: a kernel call on this thread could wait
    /// for minutes.
    pub fn kernel_busy(&self) -> bool {
        [&self.previewer, &self.builder, &self.asker]
            .into_iter()
            .flatten()
            .any(crate::preview::Previewer::busy)
            || self
                .drawer
                .as_ref()
                .is_some_and(crate::drawer::Drawer::busy)
            || self.checking.load(std::sync::atomic::Ordering::Relaxed) > 0
    }

    /// Builds the working copy off the calling thread, as [`Session::display`] would.
    /// `None` if there is no worker. A newer job supersedes it.
    pub fn submit_build(&mut self) -> Option<u64> {
        let job = self.question(None, None, None);
        if self.builder.is_none() {
            self.builder = crate::preview::Previewer::start(self.kernel?);
        }
        Some(self.builder.as_mut()?.submit(job))
    }

    /// The build of `job`, if it is done within `limit`.
    pub fn wait_build(&mut self, job: u64, limit: Duration) -> Option<crate::preview::Built> {
        self.builder.as_mut()?.wait_for(job, limit)
    }

    /// The newest finished build since the last call, if it is still the wanted one.
    pub fn poll_build(&mut self) -> Option<crate::preview::Built> {
        self.builder.as_mut()?.poll()
    }

    /// Asks a worker about the working copy: what the feature `feature` of `part` works on
    /// and what is just after it, or the distance between two picks.
    pub fn submit_question(
        &mut self,
        feature: Option<(String, String)>,
        distance: Option<(crate::modeling::Picked, crate::modeling::Picked)>,
    ) -> Option<u64> {
        let job = self.question(feature.clone(), feature, distance);
        if self.asker.is_none() {
            self.asker = crate::preview::Previewer::start(self.kernel?);
        }
        Some(self.asker.as_mut()?.submit(job))
    }

    /// The answer to question `job`, if there within `limit`.
    pub fn wait_answer(&mut self, job: u64, limit: Duration) -> Option<crate::preview::Built> {
        self.asker.as_mut()?.wait_for(job, limit)
    }

    /// The newest answer since the last call, if it is still the wanted one.
    pub fn poll_answer(&mut self) -> Option<crate::preview::Built> {
        self.asker.as_mut()?.poll()
    }

    fn question(
        &self,
        after: Option<(String, String)>,
        before: Option<(String, String)>,
        distance: Option<(crate::modeling::Picked, crate::modeling::Picked)>,
    ) -> crate::preview::PreviewJob {
        crate::preview::PreviewJob {
            snapshot: self.shown_snapshot(),
            kinds: self.scripts.kinds(),
            after,
            material: false,
            before,
            distance,
        }
    }

    /// [`Previewer::wait_for`](crate::preview::Previewer::wait_for) on the preview worker.
    pub fn wait_preview_for(&mut self, job: u64, limit: Duration) -> Option<crate::preview::Built> {
        self.previewer.as_mut()?.wait_for(job, limit)
    }

    /// The newest finished preview since the last call, if it is still the wanted one.
    pub fn poll_preview(&mut self) -> Option<crate::preview::Built> {
        self.previewer.as_mut()?.poll()
    }

    /// Waits for preview `job`; `None` if it was superseded or cancelled.
    pub fn wait_preview(&mut self, job: u64) -> Option<crate::preview::Built> {
        self.previewer.as_mut()?.wait(job)
    }

    /// Whether previews work out the material a feature adds and removes. Off is faster on
    /// large parts; what is built is the same.
    pub fn set_preview_material(&mut self, on: bool) {
        self.preview_material = on;
    }

    /// Drops the preview being built, if any: its answer is never delivered.
    pub fn cancel_preview(&mut self) {
        if let Some(previewer) = &mut self.previewer {
            previewer.cancel();
        }
    }

    /// Builds the working copy as a preview now, on this thread.
    pub fn preview_now(&mut self, after: Option<(String, String)>) -> crate::preview::Built {
        let started = std::time::Instant::now();
        let display = self.display();
        let delta = after
            .as_ref()
            .filter(|_| self.preview_material)
            .and_then(|(part, id)| {
                let snapshot = self.shown_snapshot();
                let states = self.modeler.rebuild(&snapshot);
                self.modeler
                    .delta(&states, &part.parse().ok()?, &id.parse().ok()?)
            });
        let through = after.and_then(|(part, id)| {
            let next = crate::preview::after_feature(&display.report, &part, &id)?;
            Some(self.display_before(&part, &next))
        });
        crate::preview::Built {
            job: 0,
            display,
            through,
            delta,
            before: None,
            distance: None,
            millis: started.elapsed().as_millis() as u64,
        }
    }

    /// Reads the project's `scripts/` folder again and takes new, changed and removed scripts
    /// into the feature types (R7-2). Returns true if anything changed; the caller then
    /// builds again. A script that does not load keeps the type it last had and fails the
    /// build of its features with the error.
    pub fn reload_scripts(&mut self) -> bool {
        if !self.scripts.reload() {
            return false;
        }
        self.take_scripts();
        true
    }

    /// Hands the scripts' feature types to the rebuild and the command catalog.
    fn take_scripts(&mut self) {
        let kinds = self.scripts.kinds();
        self.modeler.set_kinds(kinds.clone());
        if let Some(shared) = &self.shared_kinds {
            shared.set(kinds);
        }
    }

    /// The feature types of this project as the rebuild knows them: the built-ins and the
    /// scripts as they loaded.
    pub fn feature_types(&self) -> Arc<collet_rebuild::FeatureSet> {
        self.scripts.kinds()
    }

    /// One row per script file in the project, with the type it declares or why it does not
    /// load.
    pub fn scripts(&self) -> Vec<crate::scripts::ScriptInfo> {
        self.scripts.infos()
    }

    /// The script packages installed in this project, and whether each runs.
    pub fn packages(&self) -> Vec<crate::scripts::PackageInfo> {
        self.scripts.packages()
    }

    /// Installs or updates a script package from the registry (`registry`, or the person's
    /// setting). Its files go into the project's `scripts/`: like a script, not an undo step.
    /// Nothing of it runs before [`Session::allow_package`]. A `.colletprt` file is written at
    /// once, since installing does not make the document differ from what is saved.
    pub fn install_package(
        &mut self,
        registry: Option<&str>,
        name: &str,
        version: Option<&str>,
    ) -> Result<crate::scripts::PackageInfo, String> {
        let installed = self.scripts.install_package(registry, name, version)?;
        self.take_scripts();
        self.keep_packages()?;
        Ok(installed)
    }

    /// [`Session::install_package`] in two halves, for a window that must not wait: run the
    /// job on another thread, then call [`Session::packages_changed`]. With `plugin` the
    /// package goes into the person's `plugins/` folder.
    pub fn install_job(
        &self,
        registry: Option<&str>,
        name: &str,
        version: Option<&str>,
        plugin: bool,
    ) -> Result<impl FnOnce() -> Result<(), String> + Send + use<>, String> {
        self.scripts.install_job(registry, name, version, plugin)
    }

    /// Reads the installed packages again after an [`Session::install_job`].
    pub fn packages_changed(&mut self) -> Result<(), String> {
        self.reload_scripts();
        self.keep_packages()
    }

    /// Removes an installed package. Features made with it stay, and report it missing.
    pub fn remove_package(&mut self, name: &str) -> Result<(), String> {
        self.scripts.remove_package(name)?;
        self.take_scripts();
        self.keep_packages()?;
        Ok(())
    }

    fn keep_packages(&mut self) -> Result<(), String> {
        self.flush_history();
        self.write_package().map_err(|e| e.to_string())
    }

    /// The person's yes to running a package, for the content whose `digest` they were shown.
    /// Never call this for an agent or a script: it is the warning's answer.
    pub fn allow_package(
        &mut self,
        name: &str,
        digest: &str,
    ) -> Result<crate::scripts::PackageInfo, String> {
        let allowed = self.scripts.allow_package(name, digest)?;
        self.take_scripts();
        Ok(allowed)
    }

    /// The project's own script files that wait for the person's yes.
    pub fn held_scripts(&self) -> Vec<crate::scripts::HeldScript> {
        self.scripts.held()
    }

    /// The person's yes to a script, see [`crate::scripts::Scripts::allow_script`]. Like
    /// [`Session::allow_package`], never for an agent or a script.
    pub fn allow_script(
        &mut self,
        file: &str,
        digest: &str,
        later: LaterEdits,
    ) -> Result<(), String> {
        let allowed = self.scripts.allow_script(file, digest, later);
        self.take_scripts();
        allowed
    }

    /// Runs every script of this project without asking, for this session. For projects that
    /// come with the program (the test corpus) and for tests, never for a person's project.
    pub fn trust_scripts(&mut self) {
        self.scripts.trust_all();
        self.reload_scripts();
    }

    /// Uses `config` as the user's configuration folder, for tests and portable installs.
    pub fn set_config_folder(&mut self, config: Option<PathBuf>) {
        self.scripts.set_config_folder(config);
        self.scripts.reload();
        self.take_scripts();
    }

    /// The path of the script that declares feature type `type_name`, if there is one.
    pub fn script_path_of(&self, type_name: &str) -> Option<PathBuf> {
        let file = self.scripts.file_of(type_name)?;
        Some(self.scripts.path(&file))
    }

    /// Writes script `file` (such as `hex-nut.ts`) into the project's `scripts/` folder and
    /// loads it. Scripts are files, not document content: this is not an undo step. Returns
    /// the script's row, with its error if it does not load.
    pub fn script_write(
        &mut self,
        file: &str,
        source: &str,
    ) -> Result<crate::scripts::ScriptInfo, String> {
        self.scripts.write(file, source)?;
        self.reload_scripts();
        self.scripts()
            .into_iter()
            .find(|info| info.file == file)
            .ok_or_else(|| format!("`{file}` was written but not found again"))
    }

    /// The feature types of this build and this project's scripts.
    pub fn kinds(&self) -> Vec<KindInfo> {
        self.modeler.kinds()
    }

    /// The bodies as they are in front of `feature` of `part`: what that feature works on.
    /// Empty if the ids are not ids.
    pub fn display_before(&mut self, part: &str, feature: &str) -> Vec<DisplayBody> {
        let (Ok(part), Ok(feature)) = (part.parse(), feature.parse()) else {
            return Vec::new();
        };
        let snapshot = self.shown_snapshot();
        let states = self.modeler.rebuild(&snapshot);
        let mut bodies = self
            .modeler
            .display_before(&states, Some((&part, &feature)));
        Modeler::apply_looks(&mut bodies, &snapshot.effective_project());
        bodies
    }

    /// Builds with another kernel from now on. Nothing in the document changes.
    pub fn use_kernel(&mut self, kernel: KernelChoice) -> Result<(), SessionError> {
        self.checker = Default::default();
        self.meshes = Default::default();
        self.modeler = Modeler::new(kernel).ok_or(SessionError::NoKernel(kernel.name()))?;
        self.modeler.set_kinds(self.scripts.kinds());
        self.kernel = Some(kernel);
        self.previewer = None;
        self.builder = None;
        self.asker = None;
        self.drawer = None;
        Ok(())
    }

    /// Builds with `modeler` from now on.
    pub fn use_modeler(&mut self, modeler: Modeler) {
        self.checker = Default::default();
        self.meshes = Default::default();
        self.modeler = modeler;
        self.modeler.set_kinds(self.scripts.kinds());
        self.kernel = None;
        self.previewer = None;
        self.builder = None;
        self.asker = None;
    }

    /// Takes new ids from `ids` from now on. For runs that have to give the same document
    /// every time (the naming corpus); everything else keeps the random source.
    pub fn use_ids(&mut self, ids: Box<dyn IdSource + Send>) {
        self.bus.set_ids(ids);
    }

    /// The modeler, for front ends that need more than the report.
    pub fn modeler(&mut self) -> &mut Modeler {
        &mut self.modeler
    }

    /// What the loader had to say: detached features, ignored files, migrated files.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The command bus, for reading state.
    pub fn bus(&self) -> &Bus {
        &self.bus
    }

    /// True if the committed document differs from what is on disk.
    pub fn is_dirty(&self) -> bool {
        self.bus.digest() != self.saved
    }

    /// The document as it would be after mutation `command`, without doing it.
    pub fn preview_command(&self, command: &str, params: Value) -> Option<Snapshot> {
        self.bus.preview(command, params).ok()
    }

    /// Runs one command as its own undo step (or directly, if it is a query).
    pub fn run(&mut self, actor: Actor, command: &str, params: Value) -> Result<Value, BusError> {
        // Effects act outside the document; the bus leaves them to the session.
        if command == crate::export::COMMAND {
            return crate::export::run(self, params).map_err(BusError::from);
        }
        if command == drawing_export::COMMAND {
            return drawing_export::run(self, params).map_err(BusError::from);
        }
        if command == flat_pattern::COMMAND {
            return self.export_flat(params);
        }
        if command == crate::slicer::COMMAND {
            return crate::slicer::run(self, params).map_err(BusError::from);
        }
        if [
            crate::printcheck::CHECK,
            crate::printcheck::MASS,
            crate::printcheck::ESTIMATE,
        ]
        .contains(&command)
        {
            return crate::printcheck::run(self, command, params).map_err(BusError::from);
        }
        if command == INSERT_STANDARD {
            return self.insert_standard(actor, params);
        }
        if command == FASTEN {
            return self.fasten(actor, params);
        }
        if command == DIMENSION_LIST {
            return self.list_dimensions(params);
        }
        if command == ANNOTATION_LIST {
            return self.list_annotations(params);
        }
        if command == DIMENSION_MODEL {
            return self.list_model_dimensions(params);
        }
        if command == DIMENSION_ANCHORS {
            return self.list_view_targets(params);
        }
        if command == TABLE_LIST {
            return self.list_tables(params);
        }
        if command == BALLOON_SUGGEST {
            return self.list_suggested_balloons(params);
        }
        if command == TITLE_BLOCK {
            return self.read_title_blocks(params);
        }
        if command == PACK_AND_GO {
            return self.pack_and_go(params).map_err(BusError::Command);
        }
        if command == EXPORT_ASSEMBLY {
            return self.export_assembly(params);
        }
        if command == EXPORT_STEP {
            return self.export_step(params);
        }
        if checks::is_check(command) {
            return self.run_check(command, params);
        }
        if command == MATE_STATUS {
            return self.mate_status(params);
        }
        let params = self.resolve_import(command, params)?;
        let params = self.resolve_component(command, params)?;
        let mut params = self.resolve_model(command, params)?;
        if command == collet_commands::builtin::drawing::CREATE
            && let Some(folder) = &self.presets
        {
            crate::presets::fill_create(folder, &mut params);
        }
        let params = self.mirror_params(command, params);
        let params = self.solve_params(command, params)?;
        let params = self.measured_params(command, params);
        if command == ADD_STANDARD {
            return self.add_standard_as_one_step(actor, params);
        }
        let steps = self.bus.undo_stack().len();
        let result = self.bus.run(actor, command, params);
        if self.bus.undo_stack().len() > steps {
            self.record_history();
        }
        self.autosave();
        result
    }

    fn add_standard_as_one_step(&mut self, actor: Actor, params: Value) -> Result<Value, BusError> {
        self.bus.begin(actor, "Standard views")?;
        match self.add_standard_fitted(params) {
            Ok(done) => {
                self.commit()?;
                self.autosave();
                Ok(done)
            }
            Err(e) => {
                let _ = self.bus.abort();
                Err(e)
            }
        }
    }

    /// `part.import_step` with a `path`: reads the file and hands the command its text and
    /// the order of its solids, so that the command stays a function of the document and its
    /// parameters, and a journal replays without the file.
    fn resolve_import(&mut self, command: &str, mut params: Value) -> Result<Value, BusError> {
        if command != IMPORT_STEP {
            return Ok(params);
        }
        let rejected = |message: String| BusError::Command(CommandError::Rejected(message));
        let Some(object) = params.as_object_mut() else {
            return Ok(params);
        };
        let Some(path) = object
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return Ok(params);
        };
        if object.contains_key("content") {
            return Err(rejected("give `path` or `content`, not both".to_owned()));
        }
        let full = self.folder().join(&path);
        let metadata = std::fs::metadata(&full)
            .map_err(|e| rejected(format!("cannot read `{}`: {e}", full.display())))?;
        if metadata.len() > MAX_STEP_BYTES as u64 {
            return Err(rejected(format!(
                "`{}` is {} MB; a part takes at most {} MB",
                full.display(),
                metadata.len() / (1024 * 1024),
                MAX_STEP_BYTES / (1024 * 1024)
            )));
        }
        let bytes = std::fs::read(&full)
            .map_err(|e| rejected(format!("cannot read `{}`: {e}", full.display())))?;
        // STEP is ASCII text. Files with stray bytes (a degree sign in a name, written in a
        // legacy code page) are kept readable rather than refused.
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let bodies = self
            .modeler
            .step_fingerprints(&text)
            .map_err(|message| rejected(format!("`{}`: {message}", full.display())))?;
        object.remove("path");
        object.insert("content".to_owned(), Value::String(text));
        object.insert("bodies".to_owned(), serde_json::json!(bodies));
        if !object.contains_key("name")
            && let Some(stem) = full.file_stem().and_then(|s| s.to_str())
        {
            object.insert("name".to_owned(), Value::String(stem.to_owned()));
        }
        Ok(params)
    }

    /// `part.export_step`: builds the part as the working copy stands and writes its visible
    /// bodies to a STEP file. The document is not changed.
    fn export_step(&mut self, params: Value) -> Result<Value, BusError> {
        let rejected = |message: String| BusError::Command(CommandError::Rejected(message));
        let params: ExportStep = serde_json::from_value(params)
            .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?;
        let target = self.folder().join(&params.path);
        let snapshot = self.bus.working().clone();
        let bytes = self
            .modeler
            .export_step(&snapshot, &params.part)
            .map_err(rejected)?;
        write_atomically(&target, &bytes)
            .map_err(|e| rejected(format!("cannot write `{}`: {e}", target.display())))?;
        serde_json::to_value(Exported {
            path: target.display().to_string(),
            bytes: bytes.len() as u64,
        })
        .map_err(|e| rejected(e.to_string()))
    }

    /// Opens a transaction; see [`Bus::begin`].
    pub fn begin(&mut self, actor: Actor, label: &str) -> Result<(), BusError> {
        self.bus.begin(actor, label)
    }

    /// Runs a command inside the open transaction; see [`Bus::execute`].
    pub fn execute(&mut self, command: &str, params: Value) -> Result<Value, BusError> {
        if command == EXPORT_STEP {
            return self.export_step(params);
        }
        if command == flat_pattern::COMMAND {
            return self.export_flat(params);
        }
        if checks::is_check(command) {
            return self.run_check(command, params);
        }
        // Their steps join the open transaction, so whose it is stays as it was begun.
        if command == INSERT_STANDARD {
            return self.insert_standard(Actor::Agent, params);
        }
        if command == FASTEN {
            return self.fasten(Actor::Agent, params);
        }
        if command == MATE_STATUS {
            return self.mate_status(params);
        }
        if command == ADD_STANDARD {
            return self.add_standard_fitted(params);
        }
        let params = self.resolve_import(command, params)?;
        let params = self.resolve_component(command, params)?;
        let params = self.solve_params(command, params)?;
        self.bus.execute(command, params)
    }

    /// Commits the open transaction as one undo step.
    pub fn commit(&mut self) -> Result<Committed, BusError> {
        let result = self.bus.commit();
        if result.as_ref().is_ok_and(|c| c.changed) {
            self.record_history();
        }
        self.autosave();
        result
    }

    /// Drops the open transaction.
    pub fn abort(&mut self) -> Result<(), BusError> {
        self.bus.abort()
    }

    /// Undoes the last step. The project's files are not touched.
    pub fn undo(&mut self) -> Result<String, SessionError> {
        let label = self.bus.undo()?;
        self.follow_undo();
        self.autosave();
        Ok(label)
    }

    /// Redoes the last undone step.
    pub fn redo(&mut self) -> Result<String, SessionError> {
        let label = self.bus.redo()?;
        self.follow_undo();
        self.autosave();
        Ok(label)
    }

    /// Tells the history that undo or redo happened.
    fn follow_undo(&mut self) {
        let depth = self.bus.undo_stack().len();
        if let Some(history) = &mut self.history {
            history.rewound();
            if let Err(e) = history.follow_undo(depth) {
                self.warnings.push(e.to_string());
            }
        }
    }

    /// Folds the last `count` undo steps into one step called `label` (see [`Bus::fold`]).
    pub fn fold(&mut self, count: usize, label: &str) -> Result<bool, SessionError> {
        let folded = self.bus.fold(count, label)?;
        if folded {
            let actor = self
                .bus
                .undo_stack()
                .last()
                .map_or(Actor::User, |e| e.actor);
            let after = self.bus.committed().clone();
            if let Some(history) = &mut self.history
                && let Err(e) = history.folded(count, label, actor, &after)
            {
                self.warnings.push(e.to_string());
            }
        }
        self.autosave();
        Ok(folded)
    }

    /// Opens the version history of the project where it lives: `history/` of a package's
    /// working copy, the folder's own git repository otherwise. Nothing is written yet.
    fn attach_history(&mut self) {
        let start = self.bus.committed().clone();
        match SessionHistory::open(&self.folder, self.package.is_some(), &start) {
            Ok(history) => self.history = Some(history),
            Err(e) => {
                self.history = None;
                self.warnings
                    .push(format!("The version history could not be opened: {e}"));
            }
        }
    }

    /// Queues the entry for the step the bus just committed.
    fn record_history(&mut self) {
        let Some(entry) = self.bus.undo_stack().last() else {
            return;
        };
        let (label, actor) = (entry.label.clone(), entry.actor);
        let after = self.bus.committed().clone();
        if let Some(history) = &mut self.history
            && let Err(e) = history.recorded(&label, actor, &after)
        {
            self.warnings.push(e.to_string());
        }
    }

    /// Waits until every queued entry is written; a failed write becomes a warning.
    fn flush_history(&mut self) {
        if let Some(history) = &self.history
            && let Err(e) = history.store.flush()
        {
            self.warnings.push(e.to_string());
        }
    }

    /// The project's version history, for the Versions panel: entries, named versions,
    /// restore, branches and merge. Reads wait for the entries still being written.
    pub fn history(&self) -> Option<&collet_vcs::History<collet_vcs::Git2Store>> {
        self.history.as_ref().map(|h| &h.store)
    }

    /// Names the agent behind `Actor::Agent` entries, as `provider/model`, for the history.
    pub fn set_agent_name(&mut self, name: Option<String>) {
        if let Some(history) = &mut self.history {
            history.agent = name;
        }
    }

    /// Packs the working copy into the `.colletprt` file, if the session has one.
    fn write_package(&self) -> Result<(), SessionError> {
        if let Some(file) = &self.package {
            let bytes = package::pack(&self.folder)?;
            package::write_atomic(file, &bytes)?;
            package::mark(&self.folder, &bytes)?;
        }
        Ok(())
    }

    /// Where the project is saved: the `.colletprt` file, or the project folder.
    pub fn path(&self) -> &Path {
        self.package.as_deref().unwrap_or(&self.folder)
    }

    /// The name of the kernel the project builds with; `None` for a modeler made elsewhere.
    pub fn kernel_name(&self) -> Option<&'static str> {
        self.kernel.map(|k| k.name())
    }

    /// The folder the session works in: the project folder, or for a `.colletprt` file its
    /// unpacked working copy.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Ends the session. If everything is saved the journal has nothing left to recover and
    /// is removed; otherwise it stays for recovery.
    pub fn close(self) -> Result<(), SessionError> {
        if self.is_dirty() {
            Ok(())
        } else {
            self.discard()
        }
    }

    /// Ends the session and throws away what was not saved, journal included.
    pub fn discard(self) -> Result<(), SessionError> {
        let journal = self.journal.clone();
        let copy = self.recovery_path();
        // The working copy of a package also holds what other sessions left to recover.
        let work =
            (self.package.is_some() && !self.others_left_work()).then(|| self.folder.clone());
        drop(self);
        recovery::remove_if_there(&copy).map_err(io("removing the recovery copy"))?;
        let removed = std::fs::remove_file(&journal).map_err(io("removing the journal"));
        if let Some(work) = work {
            // The file is the truth: its working copy is unpacked again on the next open.
            let _ = std::fs::remove_dir_all(work);
        }
        removed
    }
}

#[cfg(test)]
mod tests;
