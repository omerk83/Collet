//! Loading and saving a project folder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

use collet_core::{DocId, FeatureId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::configuration::Configuration;
use crate::files::Files;
use crate::json::to_canonical;
use crate::model::{
    BodyLook, DatumLook, DocEntry, Document, Feature, Freeze, Material, Object, Parameter, Part,
    Project, Property, Requirement, SketchLook, Units, is_import_hash,
};

/// The file format this build writes. Each file carries it as `"format"`.
pub const FORMAT: u32 = 1;

/// The manifest's name.
pub const PROJECT_FILE: &str = "project.json";

const PART_KIND: &str = "part";
const ASSEMBLY_KIND: &str = "assembly";
const DRAWING_KIND: &str = "drawing";

mod assembly;
mod drawing;

/// `project.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct ProjectFile {
    format: u32,
    name: String,
    #[serde(default)]
    units: Units,
    #[serde(default)]
    parameters: Vec<Parameter>,
    #[serde(default)]
    documents: Vec<DocEntry>,
    #[serde(flatten)]
    extra: Object,
}

/// `<part>/part.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct PartFile {
    format: u32,
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    #[serde(default)]
    parameters: Vec<Parameter>,
    /// Feature ids in rebuild order, one per line in the file.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    features: Vec<FeatureId>,
    /// How bodies look, by `<feature id>/<slot>`; left out when no body differs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bodies: BTreeMap<String, BodyLook>,
    /// How the planes and the origin are drawn, by `XY`, `XZ`, `YZ`, `origin`; left out when
    /// none differs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    datums: BTreeMap<String, DatumLook>,
    /// Which sketches a person showed or hid, by feature id; left out when none was.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sketches: BTreeMap<String, SketchLook>,
    /// The part's requirements (ADR-0031); left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    requirements: Vec<Requirement>,
    /// What the part is made of (ADR-0040).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material: Option<Material>,
    /// The colour of the whole part, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    /// The colour of a feature's faces, by feature id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    feature_colors: BTreeMap<String, String>,
    /// The colour of single faces, by face name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    face_colors: BTreeMap<String, String>,
    /// Custom properties (ADR-0041).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<Property>,
    /// Variants of the part (ADR-0039); left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    configurations: Vec<Configuration>,
    /// The freeze bar (ADR-0046); left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    freeze: Option<Freeze>,
    #[serde(flatten)]
    extra: Object,
}

/// `<part>/features/<id>.<kind>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct FeatureFile {
    format: u32,
    #[serde(flatten)]
    feature: Feature,
}

/// The JSON Schema of each kind of file, as `(name, schema)`.
pub fn schemas() -> Vec<(&'static str, Value)> {
    fn schema<T: JsonSchema>() -> Value {
        schemars::schema_for!(T).to_value()
    }
    vec![
        ("project", schema::<ProjectFile>()),
        ("part", schema::<PartFile>()),
        ("feature", schema::<FeatureFile>()),
        ("assembly", schema::<assembly::AssemblyFile>()),
        ("component", schema::<assembly::ComponentFile>()),
        ("mate", schema::<assembly::MateFile>()),
        ("pattern", schema::<assembly::PatternFile>()),
        ("drawing", schema::<drawing::DrawingFile>()),
        ("sheet", schema::<drawing::SheetFile>()),
        ("view", schema::<drawing::ViewFile>()),
        ("dimension", schema::<drawing::DimensionFile>()),
        ("table", schema::<drawing::TableFile>()),
        ("balloon", schema::<drawing::BalloonFile>()),
        ("annotation", schema::<drawing::AnnotationFile>()),
    ]
}

/// Why a project could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// A file could not be read.
    #[error("could not read `{path}`: {source}")]
    Io {
        /// The file.
        path: String,
        /// The cause.
        source: io::Error,
    },
    /// A file the project needs is not there.
    #[error("`{path}` is missing")]
    Missing {
        /// The file.
        path: String,
    },
    /// A file was written by a newer version of the program.
    #[error(
        "`{path}` has format {found}, but this version reads up to format {supported}; \
         open the project with a newer version"
    )]
    Newer {
        /// The file.
        path: String,
        /// The format the file declares.
        found: u64,
        /// The newest format this build reads.
        supported: u32,
    },
    /// A file is not valid.
    #[error("`{path}`: {message}")]
    Invalid {
        /// The file.
        path: String,
        /// What is wrong.
        message: String,
    },
}

fn invalid(path: &str, message: impl Into<String>) -> LoadError {
    LoadError::Invalid {
        path: path.to_owned(),
        message: message.into(),
    }
}

/// Why a project could not be saved.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// A file could not be read, written or removed.
    #[error("could not write `{path}`: {source}")]
    Io {
        /// The file.
        path: String,
        /// The cause.
        source: io::Error,
    },
    /// The project cannot be stored as it is.
    #[error("the project cannot be saved: {0}")]
    Invalid(String),
}

/// A loaded project.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The project.
    pub project: Project,
    /// Things that loaded but need attention: detached features, ignored files, migrated files.
    pub warnings: Vec<String>,
}

/// What a save did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveReport {
    /// Files created or changed, sorted.
    pub written: Vec<String>,
    /// Feature files removed because their feature is gone or its file name changed, sorted.
    pub removed: Vec<String>,
    /// Files that already had the right content and were left alone.
    pub unchanged: usize,
}

/// Which file a migration step is looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// `project.json`.
    Project,
    /// `part.json`.
    Part,
    /// A feature file.
    Feature,
    /// `assembly.json`.
    Assembly,
    /// A component file of an assembly.
    Component,
    /// A mate file of an assembly.
    Mate,
    /// A pattern file of an assembly.
    Pattern,
    /// `drawing.json`.
    Drawing,
    /// A sheet file of a drawing.
    Sheet,
    /// A view file of a drawing.
    View,
    /// A dimension file of a drawing.
    Dimension,
    /// A table file of a drawing.
    Table,
    /// A balloon file of a drawing.
    Balloon,
    /// An annotation file of a drawing.
    Annotation,
}

/// One migration: changes a file's top-level object from one format to the next.
pub type Step = fn(FileKind, &mut Object);

/// `STEPS[i]` migrates format `i + 1` to format `i + 2`. Append only: a released step is never
/// edited, because files in that format exist. `FORMAT` is `STEPS.len() + 1`.
const STEPS: &[Step] = &[];

/// Brings `object` to the newest format of `steps`. Returns whether anything changed.
fn migrate_with(
    steps: &[Step],
    kind: FileKind,
    path: &str,
    object: &mut Object,
) -> Result<bool, LoadError> {
    let newest = u32::try_from(steps.len() + 1).unwrap_or(u32::MAX);
    let found = match object.get("format").and_then(Value::as_u64) {
        Some(n) if n >= 1 => n,
        _ => return Err(invalid(path, "`format` must be a positive integer")),
    };
    if found > u64::from(newest) {
        return Err(LoadError::Newer {
            path: path.to_owned(),
            found,
            supported: newest,
        });
    }
    // `found` is at most `newest`, so it fits.
    let first = usize::try_from(found - 1).unwrap_or(usize::MAX);
    for step in steps.iter().skip(first) {
        step(kind, object);
    }
    object.insert("format".to_owned(), Value::from(newest));
    Ok(u64::from(newest) != found)
}

/// True if `file` can be recorded as a link to another file: a relative path written with `/`.
/// The same on every system, because a document moves between them: Windows does not call
/// `/a` absolute, and nothing else knows `C:/a`.
pub fn is_relative_link(file: &str) -> bool {
    let drive = matches!(file.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    !file.is_empty() && !file.contains('\\') && !file.starts_with('/') && !drive
}

/// The first `"file"` anywhere in `value` that is not a relative link. Components of an
/// assembly and the views, tables and model of a drawing name their source this way.
fn bad_link(value: &Value) -> Option<&str> {
    match value {
        Value::Object(object) => object.iter().find_map(|(key, value)| match value {
            Value::String(file) if key == "file" && !is_relative_link(file) => Some(file.as_str()),
            _ => bad_link(value),
        }),
        Value::Array(items) => items.iter().find_map(bad_link),
        _ => None,
    }
}

fn read_with<T: DeserializeOwned>(
    steps: &[Step],
    files: &dyn Files,
    kind: FileKind,
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<T, LoadError> {
    let text = files
        .read(path)
        .map_err(|source| LoadError::Io {
            path: path.to_owned(),
            source,
        })?
        .ok_or_else(|| LoadError::Missing {
            path: path.to_owned(),
        })?;
    let value: Value = serde_json::from_str(&text).map_err(|e| invalid(path, e.to_string()))?;
    // Before anything follows a link: an absolute or network path in a file from a stranger
    // must never be opened, or even looked at (Windows signs in to the server it names).
    if let Some(bad) = bad_link(&value) {
        return Err(invalid(
            path,
            format!("`{bad}` is not a link: a linked file is named by a relative path with `/`"),
        ));
    }
    let Value::Object(mut object) = value else {
        return Err(invalid(path, "the file must hold a JSON object"));
    };
    if migrate_with(steps, kind, path, &mut object)? {
        warnings.push(format!(
            "`{path}` was in an older format and will be rewritten on save"
        ));
    }
    serde_json::from_value(Value::Object(object)).map_err(|e| invalid(path, e.to_string()))
}

/// Checks a document folder path: relative, `/`-separated, and safe on every platform, so a
/// project file can never make the program write outside the project folder.
pub fn check_path(path: &str) -> Result<(), String> {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    if path.is_empty() || path.len() > 200 {
        return Err(format!("path `{path}` must have 1 to 200 characters"));
    }
    for segment in path.split('/') {
        let ok_chars = segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        let stem = segment
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let device = RESERVED.contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        if segment.is_empty()
            || segment.len() > 64
            || !ok_chars
            || segment.starts_with('.')
            || segment.ends_with('.')
            || device
        {
            return Err(format!(
                "path `{path}`: `{segment}` is not allowed (use letters, digits, `-`, `_`, `.`; \
                 not starting or ending with `.`; no device names)"
            ));
        }
    }
    Ok(())
}

/// The feature id of a feature file name (`f_7kq2m9xa.extrude.json`), if it is one.
fn feature_file_id(name: &str) -> Option<FeatureId> {
    let stem = name.strip_suffix(".json")?;
    let (id, kind) = stem.split_once('.')?;
    if kind.is_empty() || kind.contains('.') {
        return None;
    }
    FeatureId::parse(id).ok()
}

/// Loads the project in `files`.
pub fn load(files: &dyn Files) -> Result<Loaded, LoadError> {
    load_with(STEPS, files)
}

fn load_with(steps: &[Step], files: &dyn Files) -> Result<Loaded, LoadError> {
    let mut warnings = Vec::new();
    let manifest: ProjectFile =
        read_with(steps, files, FileKind::Project, PROJECT_FILE, &mut warnings)?;

    let mut documents = Vec::with_capacity(manifest.documents.len());
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for entry in manifest.documents {
        check_path(&entry.path).map_err(|m| invalid(PROJECT_FILE, m))?;
        if !ids.insert(entry.id.clone()) {
            return Err(invalid(
                PROJECT_FILE,
                format!("document `{}` is listed twice", entry.id),
            ));
        }
        if !paths.insert(entry.path.to_ascii_lowercase()) {
            return Err(invalid(
                PROJECT_FILE,
                format!("path `{}` is used twice", entry.path),
            ));
        }
        if entry.kind == PART_KIND {
            documents.push(Document::Part(Arc::new(load_part(
                steps,
                files,
                entry,
                &mut warnings,
            )?)));
        } else if entry.kind == ASSEMBLY_KIND {
            documents.push(Document::Assembly(Arc::new(assembly::load(
                steps,
                files,
                entry,
                &mut warnings,
            )?)));
        } else if entry.kind == DRAWING_KIND {
            documents.push(Document::Drawing(Arc::new(drawing::load(
                steps,
                files,
                entry,
                &mut warnings,
            )?)));
        } else {
            documents.push(Document::Other(entry));
        }
    }

    let project = Project {
        name: manifest.name,
        units: manifest.units,
        parameters: manifest.parameters,
        documents,
        extra: manifest.extra,
    };
    Ok(Loaded { project, warnings })
}

fn load_part(
    steps: &[Step],
    files: &dyn Files,
    entry: DocEntry,
    warnings: &mut Vec<String>,
) -> Result<Part, LoadError> {
    let part_path = format!("{}/part.json", entry.path);
    let file: PartFile = read_with(steps, files, FileKind::Part, &part_path, warnings)?;
    if file.id != entry.id {
        return Err(invalid(
            &part_path,
            format!(
                "the id is `{}`, but {PROJECT_FILE} lists this folder as `{}`",
                file.id, entry.id
            ),
        ));
    }

    let folder = format!("{}/features", entry.path);
    let names = files.list(&folder).map_err(|source| LoadError::Io {
        path: folder.clone(),
        source,
    })?;
    let mut by_id: BTreeMap<FeatureId, String> = BTreeMap::new();
    for name in names {
        let path = format!("{folder}/{name}");
        match feature_file_id(&name) {
            Some(id) => {
                if let Some(other) = by_id.insert(id.clone(), path.clone()) {
                    return Err(invalid(
                        &path,
                        format!("`{other}` holds the same feature `{id}`"),
                    ));
                }
            }
            None => warnings.push(format!("`{path}` is not a feature file and was ignored")),
        }
    }

    let mut read_feature = |id: &FeatureId, path: &str| -> Result<Arc<Feature>, LoadError> {
        let file: FeatureFile = read_with(steps, files, FileKind::Feature, path, warnings)?;
        if &file.feature.id != id {
            return Err(invalid(
                path,
                format!(
                    "the id inside is `{}`, which does not match the file name",
                    file.feature.id
                ),
            ));
        }
        Ok(Arc::new(file.feature))
    };

    let mut features = Vec::with_capacity(file.features.len());
    for id in &file.features {
        let Some(path) = by_id.remove(id) else {
            let message = if features.iter().any(|f: &Arc<Feature>| &f.id == id) {
                format!("feature `{id}` is listed twice")
            } else {
                format!("feature `{id}` is listed but has no file in `{folder}`")
            };
            return Err(invalid(&part_path, message));
        };
        features.push(read_feature(id, &path)?);
    }
    let mut detached = Vec::with_capacity(by_id.len());
    for (id, path) in &by_id {
        detached.push(read_feature(id, path)?);
    }
    for (id, path) in &by_id {
        warnings.push(format!(
            "feature `{id}` (`{path}`) is not in the feature order of `{part_path}`; \
             it is kept as a detached feature"
        ));
    }

    let imports = load_imports(files, &entry.path, warnings)?;

    Ok(Part {
        id: file.id,
        name: file.name,
        path: entry.path,
        parameters: file.parameters,
        features,
        detached,
        bodies: file.bodies,
        datums: file.datums,
        sketches: file.sketches,
        requirements: file.requirements,
        material: file.material,
        color: file.color,
        feature_colors: file.feature_colors,
        face_colors: file.face_colors,
        properties: file.properties,
        configurations: file.configurations,
        freeze: file.freeze,
        imports,
        extra: file.extra,
        manifest_extra: entry.extra,
    })
}

/// The feature type whose `file` key names a file of [`Part::imports`].
const IMPORT_TYPE: &str = "builtin/import";

/// The file name of an import: `<sha256>.step`.
fn import_file_hash(name: &str) -> Option<&str> {
    name.strip_suffix(".step").filter(|h| is_import_hash(h))
}

fn load_imports(
    files: &dyn Files,
    part_path: &str,
    warnings: &mut Vec<String>,
) -> Result<BTreeMap<String, Arc<str>>, LoadError> {
    let folder = format!("{part_path}/imports");
    let names = files.list(&folder).map_err(|source| LoadError::Io {
        path: folder.clone(),
        source,
    })?;
    let mut imports = BTreeMap::new();
    for name in names {
        let path = format!("{folder}/{name}");
        let Some(hash) = import_file_hash(&name) else {
            warnings.push(format!("`{path}` is not an import file and was ignored"));
            continue;
        };
        let text = files
            .read(&path)
            .map_err(|source| LoadError::Io {
                path: path.clone(),
                source,
            })?
            .ok_or_else(|| LoadError::Missing { path: path.clone() })?;
        imports.insert(hash.to_owned(), Arc::from(text));
    }
    Ok(imports)
}

fn text_of<T: Serialize>(file: &T) -> Result<String, SaveError> {
    serde_json::to_value(file)
        .map(|v| to_canonical(&v))
        .map_err(|e| SaveError::Invalid(e.to_string()))
}

/// Saves `project` into `files`.
///
/// Only files whose content differs are written, so saving an unchanged project touches
/// nothing. Feature files of features that no longer exist are removed. The folder of a part
/// that was removed from the project is left alone; deleting it is the caller's decision.
pub fn save(project: &Project, files: &mut dyn Files) -> Result<SaveReport, SaveError> {
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut feature_folders: Vec<(String, BTreeSet<String>)> = Vec::new();
    let mut import_folders: Vec<(String, BTreeSet<String>)> = Vec::new();
    let mut assembly_folders: assembly::Folders = Vec::new();
    let mut entries = Vec::with_capacity(project.documents.len());
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();

    for document in &project.documents {
        let entry = match document {
            Document::Other(entry) => entry.clone(),
            Document::Part(part) => DocEntry {
                id: part.id.clone(),
                kind: PART_KIND.to_owned(),
                path: part.path.clone(),
                extra: part.manifest_extra.clone(),
            },
            Document::Assembly(a) => DocEntry {
                id: a.id.clone(),
                kind: ASSEMBLY_KIND.to_owned(),
                path: a.path.clone(),
                extra: a.manifest_extra.clone(),
            },
            Document::Drawing(d) => DocEntry {
                id: d.id.clone(),
                kind: DRAWING_KIND.to_owned(),
                path: d.path.clone(),
                extra: d.manifest_extra.clone(),
            },
        };
        check_path(&entry.path).map_err(SaveError::Invalid)?;
        if !ids.insert(entry.id.clone()) {
            return Err(SaveError::Invalid(format!(
                "document `{}` appears twice",
                entry.id
            )));
        }
        if !paths.insert(entry.path.to_ascii_lowercase()) {
            return Err(SaveError::Invalid(format!(
                "path `{}` is used twice",
                entry.path
            )));
        }
        if let Document::Assembly(a) = document {
            assembly::save(a, &mut texts, &mut assembly_folders)?;
        }
        if let Document::Drawing(d) = document {
            drawing::save(d, &mut texts, &mut assembly_folders)?;
        }
        if let Document::Part(part) = document {
            let folder = format!("{}/features", part.path);
            let mut names = BTreeSet::new();
            for feature in part.features.iter().chain(&part.detached) {
                let name = feature.file_name();
                let file = FeatureFile {
                    format: FORMAT,
                    feature: Feature::clone(feature),
                };
                if texts
                    .insert(format!("{folder}/{name}"), text_of(&file)?)
                    .is_some()
                {
                    return Err(SaveError::Invalid(format!(
                        "feature `{}` appears twice in part `{}`",
                        feature.id, part.name
                    )));
                }
                names.insert(name);
            }
            // Two features with one id but different types would otherwise slip through.
            let distinct: BTreeSet<&FeatureId> = part
                .features
                .iter()
                .chain(&part.detached)
                .map(|f| &f.id)
                .collect();
            if distinct.len() != names.len() {
                return Err(SaveError::Invalid(format!(
                    "a feature id appears twice in part `{}`",
                    part.name
                )));
            }
            let file = PartFile {
                format: FORMAT,
                id: part.id.clone(),
                name: part.name.clone(),
                parameters: part.parameters.clone(),
                features: part.features.iter().map(|f| f.id.clone()).collect(),
                bodies: part.bodies.clone(),
                datums: part.datums.clone(),
                sketches: part.sketches.clone(),
                requirements: part.requirements.clone(),
                material: part.material.clone(),
                color: part.color.clone(),
                feature_colors: part.feature_colors.clone(),
                face_colors: part.face_colors.clone(),
                properties: part.properties.clone(),
                configurations: part.configurations.clone(),
                freeze: part.freeze.clone(),
                extra: part.extra.clone(),
            };
            texts.insert(format!("{}/part.json", part.path), text_of(&file)?);
            feature_folders.push((folder, names));
            let imports = format!("{}/imports", part.path);
            let mut kept = BTreeSet::new();
            // A file no feature reads any more (its feature was deleted) is not saved.
            let used: BTreeSet<&str> = part
                .features
                .iter()
                .chain(&part.detached)
                .filter(|f| f.feature_type.as_str() == IMPORT_TYPE)
                .filter_map(|f| f.definition.get("file")?.as_str())
                .collect();
            for (hash, text) in part
                .imports
                .iter()
                .filter(|(h, _)| used.contains(h.as_str()))
            {
                if !is_import_hash(hash) {
                    return Err(SaveError::Invalid(format!(
                        "`{hash}` is not an import hash in part `{}`",
                        part.name
                    )));
                }
                let name = format!("{hash}.step");
                texts.insert(format!("{imports}/{name}"), text.to_string());
                kept.insert(name);
            }
            import_folders.push((imports, kept));
        }
        entries.push(entry);
    }

    let manifest = ProjectFile {
        format: FORMAT,
        name: project.name.clone(),
        units: project.units,
        parameters: project.parameters.clone(),
        documents: entries,
        extra: project.extra.clone(),
    };
    texts.insert(PROJECT_FILE.to_owned(), text_of(&manifest)?);

    let io_error = |path: &str| {
        let path = path.to_owned();
        move |source| SaveError::Io { path, source }
    };
    let mut report = SaveReport::default();
    for (path, text) in &texts {
        if files.read(path).map_err(io_error(path))?.as_deref() == Some(text.as_str()) {
            report.unchanged += 1;
        } else {
            files.write(path, text).map_err(io_error(path))?;
            report.written.push(path.clone());
        }
    }
    for (folder, keep) in &feature_folders {
        for name in files.list(folder).map_err(io_error(folder))? {
            if feature_file_id(&name).is_some() && !keep.contains(&name) {
                let path = format!("{folder}/{name}");
                files.remove(&path).map_err(io_error(&path))?;
                report.removed.push(path);
            }
        }
    }
    for (folder, keep) in &import_folders {
        for name in files.list(folder).map_err(io_error(folder))? {
            if import_file_hash(&name).is_some() && !keep.contains(&name) {
                let path = format!("{folder}/{name}");
                files.remove(&path).map_err(io_error(&path))?;
                report.removed.push(path);
            }
        }
    }
    for (folder, keep) in &assembly_folders {
        for name in files.list(folder).map_err(io_error(folder))? {
            if assembly::is_item_file(&name) && !keep.contains(&name) {
                let path = format!("{folder}/{name}");
                files.remove(&path).map_err(io_error(&path))?;
                report.removed.push(path);
            }
        }
    }
    report.removed.sort();
    Ok(report)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_linked_file_outside_relative_paths_is_refused_before_it_is_looked_at() {
        let check = |file: &str| {
            let value = serde_json::json!({"components": [{"source": {"file": file}}]});
            super::bad_link(&value).is_some()
        };
        for bad in [
            "/a.colletprt",
            "//host/share/a.colletprt",
            "\\\\host\\a",
            "C:/a.colletprt",
        ] {
            assert!(check(bad), "{bad}");
        }
        assert!(!check("../parts/a.colletprt"));
    }

    use super::*;
    use crate::files::MemFiles;
    use serde_json::json;

    fn object(value: Value) -> Object {
        match value {
            Value::Object(o) => o,
            _ => Object::new(),
        }
    }

    #[test]
    fn the_format_constant_matches_the_migration_chain() {
        assert_eq!(usize::try_from(FORMAT).ok(), Some(STEPS.len() + 1));
    }

    fn rename_title(kind: FileKind, o: &mut Object) {
        if kind == FileKind::Project
            && let Some(title) = o.remove("title")
        {
            o.insert("name".to_owned(), title);
        }
    }

    fn add_units(kind: FileKind, o: &mut Object) {
        if kind == FileKind::Project {
            o.insert("units".to_owned(), json!({"length": "in", "angle": "deg"}));
        }
    }

    #[test]
    fn migrations_run_in_order_from_the_files_format() {
        let steps: &[Step] = &[rename_title, add_units];
        let mut v1 = object(json!({"format": 1, "title": "Old"}));
        assert!(migrate_with(steps, FileKind::Project, "p", &mut v1).is_ok_and(|changed| changed));
        assert_eq!(
            Value::Object(v1),
            json!({"format": 3, "name": "Old", "units": {"length": "in", "angle": "deg"}})
        );

        // A format 2 file skips the first step.
        let mut v2 = object(json!({"format": 2, "title": "kept", "name": "N"}));
        assert!(migrate_with(steps, FileKind::Project, "p", &mut v2).is_ok_and(|changed| changed));
        assert_eq!(v2.get("title"), Some(&json!("kept")));

        let mut v3 = object(json!({"format": 3, "name": "N"}));
        assert!(migrate_with(steps, FileKind::Project, "p", &mut v3).is_ok_and(|changed| !changed));
    }

    #[test]
    fn an_old_project_loads_through_the_chain_and_is_rewritten_on_save() {
        let steps: &[Step] = &[rename_title];
        let mut files = MemFiles::default();
        files.files.insert(
            PROJECT_FILE.to_owned(),
            r#"{"format": 1, "title": "Old"}"#.to_owned(),
        );
        let loaded = load_with(steps, &files).expect("loads");
        assert_eq!(loaded.project.name, "Old");
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn newer_and_broken_formats_are_refused() {
        for (text, newer) in [
            (r#"{"format": 2, "name": "x"}"#, true),
            (r#"{"format": 0, "name": "x"}"#, false),
            (r#"{"format": "1", "name": "x"}"#, false),
            (r#"{"name": "x"}"#, false),
            (r#"[1]"#, false),
            (r#"{"format": 1"#, false),
        ] {
            let mut files = MemFiles::default();
            files.files.insert(PROJECT_FILE.to_owned(), text.to_owned());
            let error = load(&files).expect_err(text);
            assert_eq!(
                matches!(
                    error,
                    LoadError::Newer {
                        found: 2,
                        supported: 1,
                        ..
                    }
                ),
                newer,
                "{text}"
            );
        }
        assert!(matches!(
            load(&MemFiles::default()),
            Err(LoadError::Missing { .. })
        ));
    }

    #[test]
    fn paths_cannot_leave_the_project_folder() {
        for good in ["parts/bracket", "parts/Bracket_2", "a", "parts/v1.2"] {
            assert!(check_path(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "/abs",
            "parts//x",
            "../x",
            "parts/../../x",
            "parts/.hidden",
            "c:/x",
            "a\\b",
            "parts/x.",
            "parts/con",
            "parts/NUL.txt",
            "parts/com1",
            "parts/sp ace",
            "parts/é",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn feature_file_names() {
        assert!(feature_file_id("f_7kq2m9xa.extrude.json").is_some());
        for bad in [
            "f_7kq2m9xa.json",
            "f_7kq2m9xa.a.b.json",
            "e_7kq2m9xa.x.json",
            "notes.txt",
        ] {
            assert!(feature_file_id(bad).is_none(), "{bad}");
        }
    }
}
