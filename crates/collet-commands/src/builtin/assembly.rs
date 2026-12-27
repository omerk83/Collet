//! Commands on assemblies and their components (ADR-0048).
//!
//! Handlers read no files. What a command needs from a linked part file (its path, the
//! document inside it, what it looks like) is passed in the parameters by the session.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collet_core::{ComponentId, ConfigId, DocId};
use collet_doc::{
    Assembly, Component, ComponentSource, Document, ExplodeStep, Object, Pose, Project, Seen,
    check_path,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::part::slug;
use super::{assembly, edit_assembly, is_relative_link, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that adds a component.
pub const INSERT: &str = "component.insert";
/// The command that swaps what a component is a copy of.
pub const REPLACE: &str = "component.replace";
/// The command that records where components' files are and what was seen there.
pub const LINK: &str = "component.link";

/// The command that copies an assembly and everything it links into one folder. The
/// application runs it, because it reads and writes files.
pub const PACK: &str = "assembly.pack";

/// Parameters of [`PACK`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackAndGo {
    /// The folder to fill, absolute or relative to the project folder. It must be empty or
    /// not there yet.
    pub folder: String,
}

/// What [`PACK`] wrote.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct Packed {
    /// The folder.
    pub folder: String,
    /// The files and project folders in it, the assembly first.
    pub files: Vec<String>,
}

/// The command that writes an assembly to a STEP file. The application runs it, because it
/// reads the part files and needs the kernel.
pub const EXPORT: &str = "assembly.export_step";

/// Parameters of [`EXPORT`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportAssembly {
    /// The assembly.
    #[schemars(with = "String")]
    pub assembly: DocId,
    /// Where to write the file, absolute or relative to the project folder.
    pub path: String,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<ExportAssembly, super::import::Exported>(
            EXPORT,
            "Export assembly STEP",
            "Writes every visible, unsuppressed component of an assembly, where it sits, to \
             one STEP file that keeps the assembly tree and names. Does not change the \
             document.",
        ),
        Command::mutation(
            "assembly.explode",
            "Exploded view",
            "Sets the steps of the assembly's exploded view: each moves components by an \
             offset in the assembly. An empty list removes the view. Components do not move \
             in the document.",
            explode,
        ),
        Command::effect::<PackAndGo, Packed>(
            PACK,
            "Pack and Go",
            "Copies the saved assembly and every file it links, sub-assemblies included, into \
             one folder and links the copies to each other. Does not change the document.",
        ),
        Command::mutation(
            "assembly.create",
            "New assembly",
            "Adds an empty assembly to the project and returns its id.",
            create,
        ),
        Command::mutation(
            "assembly.rename",
            "Rename assembly",
            "Changes an assembly's name.",
            rename,
        ),
        Command::mutation(
            "assembly.delete",
            "Delete assembly",
            "Removes an assembly from the project. Refused while another assembly of the \
             project uses it, or when it is the project's only document.",
            delete,
        ),
        Command::query(
            "assembly.get",
            "Get assembly",
            "Returns one assembly with its components (poses, fixed, suppressed, hidden) and \
             its mates.",
            get,
        ),
        Command::mutation(
            INSERT,
            "Insert component",
            "Adds a copy of a part or sub-assembly to an assembly. Give `document` for a \
             document of this project, or `path` for a .colletprt or .colletasm file (with \
             `document` if the file holds several). The first component is fixed, as in \
             SolidWorks, unless `fixed` says otherwise.",
            insert,
        ),
        Command::mutation(
            REPLACE,
            "Replace component",
            "Makes a component a copy of another part or sub-assembly, keeping its pose and \
             its mates. A mate whose face the new part does not have is shown for repair.",
            replace,
        ),
        Command::mutation(
            "component.delete",
            "Delete component",
            "Removes components and the mates that join them.",
            delete_components,
        ),
        Command::mutation(
            "component.fix",
            "Fix or float component",
            "Fixes components where they are, or lets them move (float).",
            fix,
        ),
        Command::mutation(
            "component.suppress",
            "Suppress component",
            "Leaves components out, with their mates, or brings them back.",
            suppress,
        ),
        Command::mutation(
            "component.hide",
            "Hide component",
            "Hides or shows components. Their mates still hold.",
            hide,
        ),
        Command::mutation(
            "component.configure",
            "Component configuration",
            "Chooses which configuration of the part components are copies of; leave \
             `configuration` out for Default.",
            configure,
        ),
        Command::mutation(
            "component.flexible",
            "Flexible sub-assembly",
            "Makes sub-assembly components flexible (their parts move under the parent's \
             mates) or rigid.",
            flexible,
        ),
        Command::mutation(
            "component.move",
            "Move component",
            "Sets the pose of components, as after a drag or a solve. A fixed component \
             cannot move. `inner` holds the poses inside flexible sub-assemblies.",
            move_components,
        ),
        Command::mutation(
            LINK,
            "Update component links",
            "Records where components' files are now (after the assembly was saved \
             elsewhere) and what the linked part looked like. Normally done by Save.",
            link,
        ),
    ]
}

fn no_component(id: &ComponentId) -> CommandError {
    CommandError::NotFound {
        what: "component",
        id: id.to_string(),
    }
}

/// The component `id` of `assembly`, to change.
pub(super) fn component_mut<'a>(
    assembly: &'a mut Assembly,
    id: &ComponentId,
) -> Result<&'a mut Component, CommandError> {
    assembly
        .components
        .iter_mut()
        .find(|c| &c.id == id)
        .map(Arc::make_mut)
        .ok_or_else(|| no_component(id))
}

/// Refuses to change a pattern copy in a way that its seed would undo.
pub(super) fn not_a_copy(component: &Component) -> Result<(), CommandError> {
    match component.pattern {
        Some(_) => Err(rejected(format!(
            "`{}` is a pattern copy; change the component it copies",
            component.name
        ))),
        None => Ok(()),
    }
}

/// Changes every component named, which must be at least one.
fn each_component(
    snapshot: &Snapshot,
    id: &DocId,
    components: &[ComponentId],
    mut edit: impl FnMut(&mut Component) -> Result<(), CommandError>,
) -> Result<(Snapshot, Done), CommandError> {
    if components.is_empty() {
        return Err(rejected("name at least one component"));
    }
    edit_assembly(snapshot, id, |a| {
        for component in components {
            edit(component_mut(a, component)?)?;
        }
        Ok(Done {})
    })
}

/// Sets the given poses. A fixed component may only be "moved" to where it already is.
pub(super) fn apply_poses(
    assembly: &mut Assembly,
    poses: &BTreeMap<ComponentId, Pose>,
) -> Result<(), CommandError> {
    for (id, pose) in poses {
        pose.check().map_err(rejected)?;
        let component = component_mut(assembly, id)?;
        if component.pattern.is_some() && component.pose != *pose {
            return Err(rejected(format!(
                "`{}` is a pattern copy; move the component it copies",
                component.name
            )));
        }
        if component.fixed && component.pose != *pose {
            return Err(rejected(format!(
                "`{}` is fixed; float it before moving it",
                component.name
            )));
        }
        component.pose = *pose;
    }
    Ok(())
}

/// Sets poses inside flexible sub-assemblies.
pub(super) fn apply_inner(
    assembly: &mut Assembly,
    inner: &BTreeMap<ComponentId, BTreeMap<String, Pose>>,
) -> Result<(), CommandError> {
    for (id, poses) in inner {
        let component = component_mut(assembly, id)?;
        if !component.flexible {
            return Err(rejected(format!("`{}` is not flexible", component.name)));
        }
        for (key, pose) in poses {
            pose.check().map_err(rejected)?;
            if key.split('/').any(|part| ComponentId::parse(part).is_err()) {
                return Err(rejected(format!("`{key}` is not a component path")));
            }
            component.inner.insert(key.clone(), *pose);
        }
    }
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct Done {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The assembly's name.
    name: String,
    /// Folder inside the project, such as `assemblies/gearbox`.
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Created {
    /// The new assembly's id.
    #[schemars(with = "String")]
    id: DocId,
    /// Its folder.
    path: String,
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Created), CommandError> {
    let name = non_empty(&params.name, "an assembly name")?;
    let taken = |path: &str| {
        snapshot
            .project
            .documents
            .iter()
            .any(|d| d.path().eq_ignore_ascii_case(path))
    };
    let path = match params.path {
        Some(path) => {
            check_path(&path).map_err(rejected)?;
            if taken(&path) {
                return Err(rejected(format!("the folder `{path}` is already used")));
            }
            path
        }
        None => {
            let base = format!("assemblies/{}", slug(&name));
            let mut path = base.clone();
            let mut n = 2;
            while taken(&path) {
                path = format!("{base}-{n}");
                n += 1;
            }
            check_path(&path).map_err(rejected)?;
            path
        }
    };
    let id = DocId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    if snapshot.project.documents.iter().any(|d| d.id() == &id) {
        return Err(rejected(format!("id `{id}` is already used")));
    }
    let mut new = Assembly::new(name, path.clone());
    new.id = id.clone();
    let mut next = snapshot.clone();
    next.project
        .documents
        .push(Document::Assembly(Arc::new(new)));
    Ok((next, Created { id, path }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The new name.
    name: String,
}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let name = non_empty(&params.name, "an assembly name")?;
    edit_assembly(snapshot, &params.assembly, |a| {
        a.name = name;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Explode {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The steps, in the order they play.
    steps: Vec<ExplodeStep>,
}

fn explode(
    snapshot: &Snapshot,
    params: Explode,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_assembly(snapshot, &params.assembly, |a| {
        for step in &params.steps {
            if step.components.is_empty() {
                return Err(rejected("an explode step moves at least one component"));
            }
            if let Some(missing) = step.components.iter().find(|id| a.component(id).is_none()) {
                return Err(no_component(missing));
            }
            if !step.offset.iter().all(|v| v.is_finite()) {
                return Err(rejected("an offset must hold finite numbers"));
            }
        }
        a.explode = params.steps;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Which {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
}

fn delete(
    snapshot: &Snapshot,
    params: Which,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    assembly(snapshot, &params.assembly)?;
    if snapshot.project.documents.len() == 1 {
        return Err(rejected("this is the project's only document"));
    }
    if let Some(user) = snapshot.project.assemblies().find(|a| {
        a.components
            .iter()
            .any(|c| c.source.file.is_none() && c.source.document == params.assembly)
    }) {
        return Err(rejected(format!(
            "assembly `{}` uses it; delete those components first",
            user.name
        )));
    }
    let mut next = snapshot.clone();
    next.project
        .documents
        .retain(|d| d.id() != &params.assembly);
    Ok((next, Done {}))
}

#[derive(Debug, Serialize, JsonSchema)]
struct AssemblyOut {
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    path: String,
    components: Vec<Component>,
    mates: Vec<collet_doc::Mate>,
    patterns: Vec<collet_doc::Pattern>,
    /// The steps of the exploded view.
    explode: Vec<ExplodeStep>,
    /// Mates that cannot hold because they, or a component they join, are suppressed.
    #[schemars(with = "Vec<String>")]
    suspended: Vec<collet_core::MateId>,
}

fn get(snapshot: &Snapshot, params: Which) -> Result<AssemblyOut, CommandError> {
    let a = assembly(snapshot, &params.assembly)?;
    Ok(AssemblyOut {
        id: a.id.clone(),
        name: a.name.clone(),
        path: a.path.clone(),
        components: a.components.iter().map(|c| (**c).clone()).collect(),
        mates: a.mates.iter().map(|m| (**m).clone()).collect(),
        patterns: a.patterns.iter().map(|p| (**p).clone()).collect(),
        explode: a.explode.clone(),
        suspended: a
            .mates
            .iter()
            .filter(|m| a.mate_suspended(m))
            .map(|m| m.id.clone())
            .collect(),
    })
}

/// What a component is to be a copy of.
#[derive(Debug, Deserialize, JsonSchema)]
struct Source {
    /// A document of this project, or which document of the file.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    document: Option<DocId>,
    /// A `.colletprt` or `.colletasm` file, absolute or relative to the assembly's folder. The
    /// application reads it and fills in the rest.
    #[serde(default)]
    path: Option<String>,
    /// The file relative to the assembly's folder, filled in by the application.
    #[serde(default)]
    file: Option<String>,
    /// What the component is called without its `<n>`; the document's name if left out.
    #[serde(default)]
    name: Option<String>,
    /// The configuration; Default if left out.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
    /// What the file looks like now, filled in by the application.
    #[serde(default)]
    seen: Option<Seen>,
}

/// True if assembly `from` of `project` is `target` or contains it through its own project's
/// documents; the chain of names is put into `chain`.
fn contains(
    project: &Project,
    from: &DocId,
    target: &DocId,
    seen: &mut BTreeSet<DocId>,
    chain: &mut Vec<String>,
) -> bool {
    let Some(a) = project.assembly(from) else {
        return false;
    };
    chain.push(a.name.clone());
    if from == target {
        return true;
    }
    if seen.insert(from.clone())
        && a.components
            .iter()
            .filter(|c| c.source.file.is_none())
            .any(|c| contains(project, &c.source.document, target, seen, chain))
    {
        return true;
    }
    chain.pop();
    false
}

/// The source as stored, and the name without its number.
fn checked_source(
    project: &Project,
    owner: &Assembly,
    source: &Source,
) -> Result<(ComponentSource, String), CommandError> {
    if source.path.is_some() {
        return Err(rejected(
            "`path` is read by the application; this command cannot open files",
        ));
    }
    let document = source
        .document
        .clone()
        .ok_or_else(|| rejected("give `document` or `path`"))?;
    let name = match &source.name {
        Some(name) => Some(non_empty(name, "a component name")?),
        None => None,
    };
    let name = match &source.file {
        Some(file) => {
            if !is_relative_link(file) {
                return Err(rejected(format!(
                    "`{file}` must be a relative path with `/`"
                )));
            }
            name.ok_or_else(|| rejected("a component from a file needs a `name`"))?
        }
        None => {
            let found = project
                .documents
                .iter()
                .find(|d| d.id() == &document)
                .ok_or_else(|| CommandError::NotFound {
                    what: "document",
                    id: document.to_string(),
                })?;
            if matches!(found, Document::Other(_)) {
                return Err(rejected("only a part or an assembly can be inserted"));
            }
            let mut chain = Vec::new();
            if contains(
                project,
                &document,
                &owner.id,
                &mut BTreeSet::new(),
                &mut chain,
            ) {
                chain.insert(0, owner.name.clone());
                return Err(rejected(format!(
                    "an assembly cannot contain itself: {}",
                    chain.join(" contains ")
                )));
            }
            if let (Document::Part(part), Some(configuration)) = (found, &source.configuration)
                && part.configuration(configuration).is_none()
            {
                return Err(rejected(format!(
                    "part `{}` has no configuration `{configuration}`",
                    part.name
                )));
            }
            match name {
                Some(name) => name,
                None => found.name().unwrap_or("component").to_owned(),
            }
        }
    };
    let source = ComponentSource {
        file: source.file.clone(),
        document,
        extra: Object::new(),
    };
    Ok((source, name))
}

/// `base<n>` with the smallest `n` above those in use.
pub(super) fn instance_name(
    assembly: &Assembly,
    base: &str,
    except: Option<&ComponentId>,
) -> String {
    let highest = assembly
        .components
        .iter()
        .filter(|c| Some(&c.id) != except)
        .filter_map(|c| {
            c.name
                .strip_prefix(base)?
                .strip_prefix('<')?
                .strip_suffix('>')?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    format!("{base}<{}>", highest.saturating_add(1))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Insert {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    #[serde(flatten)]
    source: Source,
    /// Where to put it; the origin, unrotated, if left out.
    #[serde(default)]
    pose: Option<Pose>,
    /// Fixed; left out, only the first component of the assembly is.
    #[serde(default)]
    fixed: Option<bool>,
    /// A sub-assembly whose parts move under this assembly's mates.
    #[serde(default)]
    flexible: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Inserted {
    /// The new component's id.
    #[schemars(with = "String")]
    id: ComponentId,
    /// Its name, such as `bracket<1>`.
    name: String,
}

fn insert(
    snapshot: &Snapshot,
    params: Insert,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Inserted), CommandError> {
    let owner = assembly(snapshot, &params.assembly)?;
    let (source, base) = checked_source(&snapshot.project, owner, &params.source)?;
    if params.flexible
        && source.file.is_none()
        && snapshot.project.assembly(&source.document).is_none()
    {
        return Err(rejected("only a sub-assembly can be flexible"));
    }
    let pose = params.pose.unwrap_or_default();
    pose.check().map_err(rejected)?;
    let id = ComponentId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    if owner.component(&id).is_some() {
        return Err(rejected(format!("id `{id}` is already used")));
    }
    let name = instance_name(owner, &base, None);
    let component = Component {
        id: id.clone(),
        name: name.clone(),
        source,
        configuration: params.source.configuration,
        fixed: params.fixed.unwrap_or(owner.components.is_empty()),
        suppressed: false,
        hidden: false,
        flexible: params.flexible,
        pose,
        inner: BTreeMap::new(),
        seen: params.source.seen,
        pattern: None,
        extra: Object::new(),
    };
    edit_assembly(snapshot, &params.assembly, |a| {
        a.components.push(Arc::new(component));
        Ok(Inserted { id, name })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Replace {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The component to replace.
    #[schemars(with = "String")]
    component: ComponentId,
    #[serde(flatten)]
    source: Source,
    /// The poses after solving the mates again.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Pose>>")]
    poses: Option<BTreeMap<ComponentId, Pose>>,
    /// Poses inside flexible sub-assemblies, as the solver found them.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

fn replace(
    snapshot: &Snapshot,
    params: Replace,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let owner = assembly(snapshot, &params.assembly)?;
    let (source, base) = checked_source(&snapshot.project, owner, &params.source)?;
    let name = instance_name(owner, &base, Some(&params.component));
    edit_assembly(snapshot, &params.assembly, |a| {
        let component = component_mut(a, &params.component)?;
        not_a_copy(component)?;
        component.source = source;
        component.name = name;
        component.configuration = params.source.configuration;
        component.seen = params.source.seen;
        component.inner = BTreeMap::new();
        component.flexible = false;
        if let Some(poses) = &params.poses {
            apply_poses(a, poses)?;
        }
        apply_inner(a, &params.inner)?;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Components {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
}

fn delete_components(
    snapshot: &Snapshot,
    params: Components,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let gone: BTreeSet<&ComponentId> = params.components.iter().collect();
    if gone.is_empty() {
        return Err(rejected("name at least one component"));
    }
    edit_assembly(snapshot, &params.assembly, |a| {
        if let Some(missing) = gone.iter().find(|id| a.component(id).is_none()) {
            return Err(no_component(missing));
        }
        remove_components(a, &gone);
        Ok(Done {})
    })
}

/// Removes components, their mates, and what patterns make of them. A deleted copy leaves
/// its place in the pattern empty; a pattern that loses all its seeds goes.
pub(super) fn remove_components(assembly: &mut Assembly, gone: &BTreeSet<&ComponentId>) {
    let mut gone: BTreeSet<ComponentId> = gone.iter().map(|id| (*id).clone()).collect();
    for i in 0..assembly.patterns.len() {
        let pattern = &assembly.patterns[i];
        let mut next = collet_doc::Pattern::clone(pattern);
        next.seeds.retain(|id| !gone.contains(id));
        for component in &assembly.components {
            let Some(copy) = &component.pattern else {
                continue;
            };
            if copy.pattern != next.id {
                continue;
            }
            if !next.seeds.contains(&copy.seed) {
                gone.insert(component.id.clone());
            } else if gone.contains(&component.id) && !next.skipped.contains(&copy.index) {
                next.skipped.push(copy.index);
            }
        }
        next.skipped.sort_unstable();
        if next != **pattern {
            assembly.patterns[i] = Arc::new(next);
        }
    }
    assembly.patterns.retain(|p| !p.seeds.is_empty());
    for step in &mut assembly.explode {
        step.components.retain(|id| !gone.contains(id));
    }
    assembly.explode.retain(|s| !s.components.is_empty());
    assembly.components.retain(|c| !gone.contains(&c.id));
    assembly.mates.retain(|m| {
        !m.elements()
            .any(|side| side.component.first().is_some_and(|id| gone.contains(id)))
    });
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Fix {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// True to fix, false to float.
    fixed: bool,
}

fn fix(
    snapshot: &Snapshot,
    params: Fix,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    each_component(snapshot, &params.assembly, &params.components, |c| {
        not_a_copy(c)?;
        c.fixed = params.fixed;
        Ok(())
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Suppress {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// True to suppress, false to bring back.
    suppressed: bool,
    /// The poses after solving the remaining mates.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Pose>>")]
    poses: Option<BTreeMap<ComponentId, Pose>>,
    /// Poses inside flexible sub-assemblies, as the solver found them.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

fn suppress(
    snapshot: &Snapshot,
    params: Suppress,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let (next, _) = each_component(snapshot, &params.assembly, &params.components, |c| {
        c.suppressed = params.suppressed;
        Ok(())
    })?;
    edit_assembly(&next, &params.assembly, |a| {
        if let Some(poses) = &params.poses {
            apply_poses(a, poses)?;
        }
        apply_inner(a, &params.inner)?;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Hide {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// True to hide, false to show.
    hidden: bool,
}

fn hide(
    snapshot: &Snapshot,
    params: Hide,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    each_component(snapshot, &params.assembly, &params.components, |c| {
        c.hidden = params.hidden;
        Ok(())
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Configure {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// The configuration; Default if left out.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

fn configure(
    snapshot: &Snapshot,
    params: Configure,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    each_component(snapshot, &params.assembly, &params.components, |c| {
        not_a_copy(c)?;
        if let (None, Some(configuration)) = (&c.source.file, &params.configuration) {
            let part = snapshot.project.part(&c.source.document);
            if part.is_some_and(|p| p.configuration(configuration).is_none()) {
                return Err(rejected(format!(
                    "`{}` has no configuration `{configuration}`",
                    c.name
                )));
            }
        }
        c.configuration = params.configuration.clone();
        Ok(())
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Flexible {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The sub-assembly components.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// True for flexible, false for rigid (which drops the inner poses).
    flexible: bool,
}

fn flexible(
    snapshot: &Snapshot,
    params: Flexible,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    each_component(snapshot, &params.assembly, &params.components, |c| {
        not_a_copy(c)?;
        if params.flexible
            && c.source.file.is_none()
            && snapshot.project.assembly(&c.source.document).is_none()
        {
            return Err(rejected(format!("`{}` is not a sub-assembly", c.name)));
        }
        c.flexible = params.flexible;
        if !params.flexible {
            c.inner = BTreeMap::new();
        }
        Ok(())
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Move {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// New poses by component id.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, Pose>")]
    poses: BTreeMap<ComponentId, Pose>,
    /// Poses inside flexible components: component id, then inner component id (ids joined
    /// with `/` when nested).
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

fn move_components(
    snapshot: &Snapshot,
    params: Move,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.poses.is_empty() && params.inner.is_empty() {
        return Err(rejected("give `poses` or `inner`"));
    }
    edit_assembly(snapshot, &params.assembly, |a| {
        apply_poses(a, &params.poses)?;
        apply_inner(a, &params.inner)?;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OneLink {
    /// The component.
    #[schemars(with = "String")]
    component: ComponentId,
    /// Where its file is now; unchanged if left out.
    #[serde(default)]
    file: Option<String>,
    /// What the source looks like.
    #[serde(default)]
    seen: Option<Seen>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Link {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// What to record.
    links: Vec<OneLink>,
}

fn link(
    snapshot: &Snapshot,
    params: Link,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_assembly(snapshot, &params.assembly, |a| {
        for link in &params.links {
            let component = component_mut(a, &link.component)?;
            if let Some(file) = &link.file {
                if component.source.file.is_none() || !is_relative_link(file) {
                    return Err(rejected(format!("`{file}` is not a link to record")));
                }
                component.source.file = Some(file.clone());
            }
            if let Some(seen) = &link.seen {
                component.seen = Some(seen.clone());
            }
        }
        Ok(Done {})
    })
}
