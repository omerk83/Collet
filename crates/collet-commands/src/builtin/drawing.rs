//! Commands on drawings and their sheets (ADR-0061).
//!
//! Handlers read no files. A model in another file is named by its relative path and document
//! id, which the session works out from the path a person gives.

use std::sync::Arc;

use collet_core::units::{Dim, Unit};
use collet_core::{ConfigId, DocId, SheetId, ViewId};
use collet_doc::drawing::{formats, picture};
use collet_doc::{
    Document, Drawing, Object, PROJECTIONS, Property, Scale, Sheet, SheetFormat, Tolerances,
    ViewSource, check_path, convert_units,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::part::slug;
use super::property::checked_kind;
use super::{is_relative_link, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that makes a drawing.
pub const CREATE: &str = "drawing.create";
/// The command that points a drawing at its model.
pub const SET: &str = "drawing.set";
/// The command that rewrites the relative paths of a drawing's models.
pub const LINK: &str = "drawing.link";
/// The command that reads what every title block says. The application runs it, because it
/// reads the model's file.
pub const TITLE_BLOCK: &str = "drawing.title_block";

/// The paper of a new drawing when none is asked for.
pub const DEFAULT_PAPER: &str = "asme-a";

/// Parameters of [`TITLE_BLOCK`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleBlockOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
}

/// What a title block says, as [`TITLE_BLOCK`] returns it.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TitleBlocks {
    /// One entry per sheet, in tab order.
    pub sheets: Vec<SheetTexts>,
}

/// The texts of one sheet, with `$` references filled in.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct SheetTexts {
    /// The sheet.
    #[schemars(with = "String")]
    pub sheet: SheetId,
    /// Every named field of the sheet format, by its name.
    pub fields: std::collections::BTreeMap<String, String>,
    /// What could not be filled in, such as a model file that is not there.
    pub problems: Vec<String>,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            CREATE,
            "New drawing",
            "Adds a drawing with one sheet. `model` is the part or assembly it is of: give \
             `document` for one of this project, or `path` to a .colletprt or .colletasm \
             file. `paper` is asme-a to asme-e or iso-a4 to iso-a0; `template` takes the \
             result of `drawing.template`.",
            create,
        ),
        Command::mutation(
            "drawing.rename",
            "Rename drawing",
            "Changes a drawing's name.",
            rename,
        ),
        Command::mutation(
            "drawing.delete",
            "Delete drawing",
            "Removes a drawing from the project. Refused when it is the project's only \
             document.",
            delete,
        ),
        Command::mutation(
            SET,
            "Drawing settings",
            "Sets a drawing's projection angle (`third_angle` or `first_angle`), its general \
             tolerances (`tolerances`, as the title block states them) or the part or \
             assembly it is of (`model`, as in `drawing.create`).",
            set,
        ),
        Command::query(
            "drawing.get",
            "Get drawing",
            "Returns one drawing with its sheets, sheet formats, views and properties.",
            get,
        ),
        Command::query(
            "drawing.template",
            "Drawing template",
            "What a new drawing can start from: the projection angle, the paper, scale and \
             sheet format of the first sheet, and the drawing's properties. Pass it to \
             `drawing.create` as `template`.",
            template,
        ),
        Command::mutation(
            "drawing.property_set",
            "Set drawing property",
            "Adds a custom property to a drawing, or changes the one with the same `name` \
             (DrawnBy, DrawnDate, ApprovedBy...). A title block shows it as \
             `$PRP:\"name\"`. `type` is `text` (default), `number`, `yes_no` or `date`.",
            property_set,
        ),
        Command::mutation(
            "drawing.property_delete",
            "Delete drawing property",
            "Deletes a drawing's custom property by its name.",
            property_delete,
        ),
        Command::mutation(
            LINK,
            "Update drawing links",
            "Records where the files of a drawing's models are now (after the drawing was \
             saved elsewhere). Normally done by Save.",
            link,
        ),
        Command::mutation(
            "sheet.add",
            "Add sheet",
            "Adds a sheet to a drawing, after the last one. What is left out is taken from \
             the last sheet.",
            sheet_add,
        ),
        Command::mutation(
            "sheet.set",
            "Sheet properties",
            "Changes a sheet's `name`, `paper`, `orientation` (`landscape` or `portrait`), \
             `scale` ([1,2] is 1:2) or the view whose model fills its title block \
             (`properties_view`). A built-in sheet format is redrawn for the new paper and \
             keeps the field texts that were changed.",
            sheet_set,
        ),
        Command::mutation(
            "sheet.delete",
            "Delete sheet",
            "Removes a sheet and the views on it. A drawing keeps at least one sheet.",
            sheet_delete,
        ),
        Command::mutation(
            "sheet.move",
            "Move sheet",
            "Puts a sheet at another place in the tab order (`to`, from 0).",
            sheet_move,
        ),
        Command::mutation(
            "sheet.set_format",
            "Edit sheet format",
            "Replaces a sheet's border and title block with `sheet_format` (lines and texts, \
             as `drawing.get` returns it). Leave it out to go back to the built-in one of \
             the paper. `paper` and `orientation` change the paper in the same step, as a \
             saved sheet format does.",
            sheet_set_format,
        ),
        Command::mutation(
            "sheet.set_field",
            "Edit title block field",
            "Changes what one field of a sheet's title block says, such as `title` or \
             `material`. The text may hold `$PRPSHEET:\"name\"` (a property of the model), \
             `$PRP:\"name\"` (of the drawing), `$MATERIAL`, `$MASS`, `$NAME`, `$SCALE`, \
             `$SIZE`, `$SHEET`, `$SHEETS`, `$PROJECTION`, `$UNITS`, `$TOL1`, `$TOL2`, `$TOL3` \
             or `$TOLANGLE`.",
            sheet_set_field,
        ),
        Command::effect::<TitleBlockOf, TitleBlocks>(
            TITLE_BLOCK,
            "Read title blocks",
            "Returns what every title block of a drawing says now, with references to \
             model properties filled in. Does not change the document.",
        ),
    ]
}

fn drawing<'a>(snapshot: &'a Snapshot, id: &DocId) -> Result<&'a Arc<Drawing>, CommandError> {
    snapshot
        .project
        .drawing(id)
        .ok_or_else(|| CommandError::NotFound {
            what: "drawing",
            id: id.to_string(),
        })
}

/// A copy of `snapshot` in which `edit` has changed drawing `id`.
pub(super) fn edit_drawing<R>(
    snapshot: &Snapshot,
    id: &DocId,
    edit: impl FnOnce(&mut Drawing) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    drawing(snapshot, id)?;
    let mut next = snapshot.clone();
    let slot = next
        .project
        .documents
        .iter_mut()
        .find_map(|d| match d {
            Document::Drawing(d) if &d.id == id => Some(d),
            _ => None,
        })
        .ok_or_else(|| rejected(format!("there is no drawing `{id}`")))?;
    let out = edit(Arc::make_mut(slot))?;
    Ok((next, out))
}

fn sheet_mut<'a>(drawing: &'a mut Drawing, id: &SheetId) -> Result<&'a mut Sheet, CommandError> {
    drawing
        .sheets
        .iter_mut()
        .find(|s| &s.id == id)
        .map(Arc::make_mut)
        .ok_or_else(|| CommandError::NotFound {
            what: "sheet",
            id: id.to_string(),
        })
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

/// The model of a drawing as the commands take it.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelRef {
    /// The part or assembly document.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    document: Option<DocId>,
    /// Its file, relative to the drawing's folder; left out for a document of this project.
    #[serde(default)]
    file: Option<String>,
    /// A .colletprt or .colletasm file, absolute or relative to the drawing's folder; the
    /// application turns it into `file` and `document`.
    #[serde(default)]
    path: Option<String>,
    /// The configuration shown; leave out for Default.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

/// Refuses a link that is not a relative path written with `/`.
fn checked_file(file: &str) -> Result<(), CommandError> {
    if is_relative_link(file) {
        Ok(())
    } else {
        Err(rejected(format!(
            "`{file}` is not a relative path with `/`"
        )))
    }
}

/// Checks a model reference against this project.
pub(super) fn model_of(snapshot: &Snapshot, model: ModelRef) -> Result<ViewSource, CommandError> {
    if model.path.is_some() {
        return Err(rejected(
            "a model `path` is read by the application; give `document` (and `file`)",
        ));
    }
    let document = model
        .document
        .ok_or_else(|| rejected("say which `document` the model is"))?;
    if let Some(file) = &model.file {
        if !is_relative_link(file) {
            return Err(rejected(format!(
                "`{file}` is not a relative path with `/`"
            )));
        }
    } else {
        let project = &snapshot.project;
        match (project.part(&document), project.assembly(&document)) {
            (Some(part), _) => {
                if let Some(id) = &model.configuration
                    && part.configuration(id).is_none()
                {
                    return Err(rejected(format!(
                        "part `{}` has no configuration `{id}`",
                        part.name
                    )));
                }
            }
            (None, Some(_)) => {}
            (None, None) => {
                return Err(CommandError::NotFound {
                    what: "part or assembly",
                    id: document.to_string(),
                });
            }
        }
    }
    Ok(ViewSource {
        file: model.file,
        document,
        configuration: model.configuration,
        extra: Object::new(),
    })
}

fn checked_projection(projection: &str) -> Result<String, CommandError> {
    if PROJECTIONS.contains(&projection) {
        Ok(projection.to_owned())
    } else {
        Err(rejected(format!(
            "`{projection}` is not a projection angle; use {}",
            PROJECTIONS.join(" or ")
        )))
    }
}

/// The paper called `name`, the way up `portrait` asks for.
fn paper_size(name: &str, portrait: bool) -> Result<(f64, f64), CommandError> {
    let paper = formats::paper_named(name).ok_or_else(|| {
        let names: Vec<&str> = formats::PAPERS.iter().map(|p| p.name).collect();
        rejected(format!(
            "`{name}` is not a paper size; use {}",
            names.join(", ")
        ))
    })?;
    Ok(if portrait {
        (paper.short, paper.long)
    } else {
        (paper.long, paper.short)
    })
}

fn is_portrait(orientation: Option<&str>, otherwise: bool) -> Result<bool, CommandError> {
    match orientation {
        None => Ok(otherwise),
        Some("portrait") => Ok(true),
        Some("landscape") => Ok(false),
        Some(other) => Err(rejected(format!(
            "`{other}` is not an orientation; use landscape or portrait"
        ))),
    }
}

const MAX_TEXT: usize = 1000;
const MAX_ITEMS: usize = 2000;
const MAX_PICTURES: usize = 10;

fn checked_format(format: SheetFormat) -> Result<SheetFormat, CommandError> {
    let near = |v: f64| v.is_finite() && v.abs() <= 100_000.0;
    if format.lines.len() > MAX_ITEMS || format.texts.len() > MAX_ITEMS {
        return Err(rejected(
            "a sheet format holds at most 2000 lines and texts",
        ));
    }
    if !format
        .lines
        .iter()
        .all(|l| l.from.iter().chain(&l.to).all(|v| near(*v)))
    {
        return Err(rejected("a line of the sheet format is not on any sheet"));
    }
    if format.pictures.len() > MAX_PICTURES {
        return Err(rejected("a sheet format holds at most 10 pictures"));
    }
    for p in &format.pictures {
        if !(near(p.at[0]) && near(p.at[1]) && near(p.width) && near(p.height))
            || !(p.width > 0.0 && p.height > 0.0)
        {
            return Err(rejected("a picture needs a place and a size above 0"));
        }
        picture::read(&p.data).map_err(rejected)?;
    }
    let mut fields = std::collections::BTreeSet::new();
    for text in &format.texts {
        if !(near(text.at[0]) && near(text.at[1]) && near(text.width) && text.width >= 0.0) {
            return Err(rejected("a text of the sheet format is not on any sheet"));
        }
        if !(text.height > 0.0 && near(text.height)) {
            return Err(rejected("a text height must be more than 0"));
        }
        if text.text.chars().count() > MAX_TEXT {
            return Err(rejected("a text holds at most 1000 characters"));
        }
        if !text.field.is_empty() && !fields.insert(text.field.as_str()) {
            return Err(rejected(format!("two fields are called `{}`", text.field)));
        }
    }
    Ok(format)
}

fn checked_tolerances(tolerances: Tolerances) -> Result<Tolerances, CommandError> {
    tolerances.check().map_err(rejected)?;
    Ok(tolerances)
}

fn checked_scale(scale: Scale) -> Result<Scale, CommandError> {
    scale.check().map_err(rejected)?;
    Ok(scale)
}

/// What a new drawing can start from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingTemplate {
    /// `third_angle` or `first_angle`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projection: Option<String>,
    /// A paper size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paper: Option<String>,
    /// `landscape` or `portrait`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    orientation: Option<String>,
    /// The sheet's scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<Scale>,
    /// Border and title block; left out for the built-in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet_format: Option<SheetFormat>,
    /// The general tolerances.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tolerances: Option<Tolerances>,
    /// The drawing's properties.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<TemplateProperty>,
}

/// A property of a template.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateProperty {
    /// Its name.
    name: String,
    /// Its value.
    value: String,
    /// `text`, `number`, `yes_no` or `date`.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

/// `format`, on paper `paper` of `width` by `height`. A built-in format, changed at most in
/// what its fields say, is drawn again for that paper and keeps those texts; anything else
/// stays as the person made it.
fn repaper(format: SheetFormat, paper: &str, width: f64, height: f64) -> SheetFormat {
    let Some(of) = formats::paper_named(&format.name) else {
        return format;
    };
    let lines_and_labels = |f: &SheetFormat| {
        let mut f = f.clone();
        for text in &mut f.texts {
            if !text.field.is_empty() {
                text.text.clear();
            }
        }
        f
    };
    let shape = lines_and_labels(&format);
    let drawn = [(of.long, of.short), (of.short, of.long)]
        .into_iter()
        .find(|(w, h)| lines_and_labels(&formats::built_in(of.name, *w, *h)) == shape);
    let Some((w, h)) = drawn else {
        return format;
    };
    if of.name == paper && (w, h) == (width, height) {
        return format;
    }
    let old = formats::built_in(of.name, w, h);
    let mut new = formats::built_in(paper, width, height);
    let said = |f: &SheetFormat, field: &str| {
        f.texts
            .iter()
            .find(|t| t.field == field)
            .map(|t| t.text.clone())
    };
    for text in new.texts.iter_mut().filter(|t| !t.field.is_empty()) {
        if let Some(edited) = said(&format, &text.field)
            && said(&old, &text.field).as_ref() != Some(&edited)
        {
            text.text = edited;
        }
    }
    new
}

fn new_sheet(
    name: String,
    paper: &str,
    portrait: bool,
    scale: Scale,
    format: Option<SheetFormat>,
    ctx: &mut Ctx<'_>,
) -> Result<Sheet, CommandError> {
    let (width, height) = paper_size(paper, portrait)?;
    let sheet_format = match format {
        Some(format) => repaper(checked_format(format)?, paper, width, height),
        None => formats::built_in(paper, width, height),
    };
    Ok(Sheet {
        id: SheetId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?,
        name,
        paper: paper.to_owned(),
        width,
        height,
        scale: checked_scale(scale)?,
        sheet_format,
        properties_view: None,
        projection: None,
        extra: Object::new(),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The drawing's name.
    name: String,
    /// Folder inside the project, such as `drawings/bracket`.
    #[serde(default)]
    path: Option<String>,
    /// The part or assembly it is of.
    #[serde(default)]
    model: Option<ModelRef>,
    /// Paper size of the first sheet.
    #[serde(default)]
    paper: Option<String>,
    /// `landscape` (default) or `portrait`.
    #[serde(default)]
    orientation: Option<String>,
    /// Sheet scale, [1,2] for 1:2.
    #[serde(default)]
    scale: Option<Scale>,
    /// `third_angle` (default) or `first_angle`.
    #[serde(default)]
    projection: Option<String>,
    /// The general tolerances the title block states; left out for the built-in ones.
    #[serde(default)]
    tolerances: Option<Tolerances>,
    /// Settings to start from; what is given here wins over it.
    #[serde(default)]
    template: Option<DrawingTemplate>,
    /// The drawing file's unit of length, such as `in`. Left out, a drawing of a model in
    /// another file starts in the model's units.
    #[serde(default)]
    units: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Created {
    /// The new drawing's id.
    #[schemars(with = "String")]
    id: DocId,
    /// Its folder.
    path: String,
    /// Its first sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Created), CommandError> {
    let name = non_empty(&params.name, "a drawing name")?;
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
            let base = format!("drawings/{}", slug(&name));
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
    let template = params.template.unwrap_or_default();
    let paper = params
        .paper
        .or(template.paper)
        .unwrap_or_else(|| DEFAULT_PAPER.to_owned());
    let portrait = is_portrait(
        params.orientation.or(template.orientation).as_deref(),
        false,
    )?;
    let scale = params.scale.or(template.scale).unwrap_or(Scale::FULL);
    let sheet = new_sheet(
        "Sheet1".to_owned(),
        &paper,
        portrait,
        scale,
        template.sheet_format,
        ctx,
    )?;
    let mut new = Drawing::new(name, path.clone());
    new.id = id.clone();
    if let Some(projection) = params.projection.or(template.projection) {
        new.projection = checked_projection(&projection)?;
    }
    new.model = params.model.map(|m| model_of(snapshot, m)).transpose()?;
    new.tolerances = params
        .tolerances
        .or(template.tolerances)
        .map(checked_tolerances)
        .transpose()?;
    for property in template.properties {
        add_property(
            &mut new.properties,
            &property.name,
            property.value,
            property.kind.as_deref(),
            ctx,
        )?;
    }
    let sheet_id = sheet.id.clone();
    new.sheets.push(Arc::new(sheet));
    let mut next = snapshot.clone();
    next.project
        .documents
        .push(Document::Drawing(Arc::new(new)));
    if let Some(units) = &params.units {
        in_units(&mut next, units)?;
    }
    Ok((
        next,
        Created {
            id,
            path,
            sheet: sheet_id,
        },
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The new name.
    name: String,
}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let name = non_empty(&params.name, "a drawing name")?;
    edit_drawing(snapshot, &params.drawing, |d| {
        d.name = name;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
}

fn delete(
    snapshot: &Snapshot,
    params: Of,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    drawing(snapshot, &params.drawing)?;
    if snapshot.project.documents.len() == 1 {
        return Err(rejected("a project keeps at least one document"));
    }
    let mut next = snapshot.clone();
    next.project.documents.retain(|d| d.id() != &params.drawing);
    Ok((next, Done {}))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// `third_angle` or `first_angle`.
    #[serde(default)]
    projection: Option<String>,
    /// The general tolerances the title block states.
    #[serde(default)]
    tolerances: Option<Tolerances>,
    /// The part or assembly it is of.
    #[serde(default)]
    model: Option<ModelRef>,
    /// The drawing file's unit of length, such as `in`. Left out, a drawing with no view yet
    /// takes the units of a model in another file.
    #[serde(default)]
    units: Option<String>,
}

fn set(
    snapshot: &Snapshot,
    params: Settings,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let projection = params
        .projection
        .as_deref()
        .map(checked_projection)
        .transpose()?;
    let model = params.model.map(|m| model_of(snapshot, m)).transpose()?;
    let tolerances = params.tolerances.map(checked_tolerances).transpose()?;
    let (mut next, done) = edit_drawing(snapshot, &params.drawing, |d| {
        if let Some(projection) = projection {
            d.projection = projection;
        }
        if tolerances.is_some() {
            d.tolerances = tolerances;
        }
        if model.is_some() {
            d.model = model;
        }
        Ok(Done {})
    })?;
    if let Some(units) = &params.units {
        in_units(&mut next, units)?;
    }
    Ok((next, done))
}

/// Puts the drawing's project in the unit of length `symbol`, changing no size.
fn in_units(snapshot: &mut Snapshot, symbol: &str) -> Result<(), CommandError> {
    let mut units = snapshot.project.units;
    units.length = Unit::from_symbol(symbol)
        .filter(|u| u.dim() == Dim::LENGTH)
        .ok_or_else(|| rejected(format!("`{symbol}` is not a unit of length")))?;
    snapshot.project = convert_units(&snapshot.project, units).map_err(rejected)?;
    Ok(())
}

fn object(value: serde_json::Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn get(snapshot: &Snapshot, params: Of) -> Result<Map<String, Value>, CommandError> {
    let d = drawing(snapshot, &params.drawing)?;
    Ok(object(json!({
        "id": d.id,
        "name": d.name,
        "path": d.path,
        "projection": d.projection,
        "model": d.model,
        "properties": d.properties,
        "tolerances": d.tolerances.unwrap_or_default(),
        "sheets": d.sheets.iter().map(|s| (**s).clone()).collect::<Vec<_>>(),
        "views": d.views.iter().map(|v| (**v).clone()).collect::<Vec<_>>(),
        "dimensions": d.dimensions.iter().map(|x| (**x).clone()).collect::<Vec<_>>(),
        "tables": d.tables.iter().map(|x| (**x).clone()).collect::<Vec<_>>(),
        "balloons": d.balloons.iter().map(|x| (**x).clone()).collect::<Vec<_>>(),
        "annotations": d.annotations.iter().map(|x| (**x).clone()).collect::<Vec<_>>(),
    })))
}

fn template(snapshot: &Snapshot, params: Of) -> Result<Map<String, Value>, CommandError> {
    let d = drawing(snapshot, &params.drawing)?;
    let sheet = d.sheets.first();
    let template = DrawingTemplate {
        projection: Some(d.projection.clone()),
        paper: sheet.map(|s| s.paper.clone()),
        orientation: sheet.map(|s| {
            let way = if s.height > s.width {
                "portrait"
            } else {
                "landscape"
            };
            way.to_owned()
        }),
        scale: sheet.map(|s| s.scale),
        sheet_format: sheet.map(|s| s.sheet_format.clone()),
        tolerances: d.tolerances,
        properties: d
            .properties
            .iter()
            .map(|p| TemplateProperty {
                name: p.name.clone(),
                value: p.value.clone(),
                kind: p.kind.clone(),
            })
            .collect(),
    };
    Ok(object(json!({ "template": template })))
}

fn add_property(
    properties: &mut Vec<Property>,
    name: &str,
    value: String,
    kind: Option<&str>,
    ctx: &mut Ctx<'_>,
) -> Result<(), CommandError> {
    let name = non_empty(name, "a property name")?;
    if value.chars().count() > MAX_TEXT {
        return Err(rejected("a value holds at most 1000 characters"));
    }
    // A drawing has no parameters, so there is nothing for `=` to work out.
    if value.starts_with('=') {
        return Err(rejected("a drawing property takes no `=` expression"));
    }
    let kind = checked_kind(kind, &value)?;
    if let Some(found) = properties.iter_mut().find(|p| p.name == name) {
        found.value = value;
        found.kind = kind;
        return Ok(());
    }
    let id = collet_core::PropId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    properties.push(Property {
        id: id.to_string(),
        name,
        value,
        kind,
        extra: Object::new(),
    });
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PropertySet {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The property's name.
    name: String,
    /// The value.
    value: String,
    /// `text`, `number`, `yes_no` or `date`.
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

fn property_set(
    snapshot: &Snapshot,
    params: PropertySet,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        add_property(
            &mut d.properties,
            &params.name,
            params.value,
            params.kind.as_deref(),
            ctx,
        )?;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PropertyDelete {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The property's name.
    name: String,
}

fn property_delete(
    snapshot: &Snapshot,
    params: PropertyDelete,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let before = d.properties.len();
        d.properties.retain(|p| p.name != params.name);
        if d.properties.len() == before {
            return Err(rejected(format!("there is no property `{}`", params.name)));
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Link {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The old and new relative file of each model file that moved.
    files: Vec<Moved>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Moved {
    /// The path the drawing holds.
    from: String,
    /// The path it should hold.
    to: String,
}

fn link(
    snapshot: &Snapshot,
    params: Link,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    for moved in &params.files {
        checked_file(&moved.to)?;
    }
    edit_drawing(snapshot, &params.drawing, |d| {
        let moved = |file: &mut Option<String>| {
            if let Some(current) = file
                && let Some(m) = params.files.iter().find(|m| &m.from == current)
            {
                current.clone_from(&m.to);
            }
        };
        if let Some(model) = &mut d.model {
            moved(&mut model.file);
        }
        for view in &mut d.views {
            if view.source.file.is_some() {
                moved(&mut Arc::make_mut(view).source.file);
            }
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SheetAdd {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The tab's label.
    #[serde(default)]
    name: Option<String>,
    /// Paper size.
    #[serde(default)]
    paper: Option<String>,
    /// `landscape` or `portrait`.
    #[serde(default)]
    orientation: Option<String>,
    /// Sheet scale, [1,2] for 1:2.
    #[serde(default)]
    scale: Option<Scale>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct SheetAdded {
    /// The new sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
}

fn sheet_add(
    snapshot: &Snapshot,
    params: SheetAdd,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, SheetAdded), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let last = d.sheets.last().map(|s| (**s).clone());
        let taken = |name: &str| d.sheets.iter().any(|s| s.name == name);
        let name = match params.name {
            Some(name) => {
                let name = non_empty(&name, "a sheet name")?;
                if taken(&name) {
                    return Err(rejected(format!("there is already a sheet `{name}`")));
                }
                name
            }
            None => {
                let mut n = d.sheets.len() + 1;
                while taken(&format!("Sheet{n}")) {
                    n += 1;
                }
                format!("Sheet{n}")
            }
        };
        let paper = params
            .paper
            .clone()
            .or_else(|| last.as_ref().map(|s| s.paper.clone()))
            .unwrap_or_else(|| DEFAULT_PAPER.to_owned());
        let portrait = is_portrait(
            params.orientation.as_deref(),
            last.as_ref().is_some_and(|s| s.height > s.width),
        )?;
        let scale = params
            .scale
            .or_else(|| last.as_ref().map(|s| s.scale))
            .unwrap_or(Scale::FULL);
        // The same paper carries the last sheet's format over, edits and all.
        let format = last
            .filter(|s| s.paper == paper && (s.height > s.width) == portrait)
            .map(|s| s.sheet_format);
        let sheet = new_sheet(name, &paper, portrait, scale, format, ctx)?;
        let id = sheet.id.clone();
        d.sheets.push(Arc::new(sheet));
        Ok(SheetAdded { sheet: id })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SheetSet {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// The tab's label.
    #[serde(default)]
    name: Option<String>,
    /// Paper size.
    #[serde(default)]
    paper: Option<String>,
    /// `landscape` or `portrait`.
    #[serde(default)]
    orientation: Option<String>,
    /// Sheet scale, [1,2] for 1:2.
    #[serde(default)]
    scale: Option<Scale>,
    /// The view whose model fills the title block.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    properties_view: Option<ViewId>,
    /// `third_angle` or `first_angle`, for this sheet alone.
    #[serde(default)]
    projection: Option<String>,
}

fn sheet_set(
    snapshot: &Snapshot,
    params: SheetSet,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        if let Some(name) = &params.name
            && d.sheets
                .iter()
                .any(|s| s.id != params.sheet && s.name == name.trim())
        {
            return Err(rejected(format!("there is already a sheet `{name}`")));
        }
        if let Some(view) = &params.properties_view
            && d.view(view).is_none_or(|v| v.sheet != params.sheet)
        {
            return Err(rejected(format!("view `{view}` is not on this sheet")));
        }
        let projection = params
            .projection
            .as_deref()
            .map(checked_projection)
            .transpose()?;
        let sheet = sheet_mut(d, &params.sheet)?;
        if projection.is_some() {
            sheet.projection = projection;
        }
        if let Some(name) = &params.name {
            sheet.name = non_empty(name, "a sheet name")?;
        }
        if let Some(scale) = params.scale {
            sheet.scale = checked_scale(scale)?;
        }
        if let Some(view) = params.properties_view {
            sheet.properties_view = Some(view);
        }
        if params.paper.is_some() || params.orientation.is_some() {
            let paper = params.paper.clone().unwrap_or_else(|| sheet.paper.clone());
            let portrait = is_portrait(params.orientation.as_deref(), sheet.height > sheet.width)?;
            let (width, height) = paper_size(&paper, portrait)?;
            sheet.sheet_format = repaper(
                std::mem::take(&mut sheet.sheet_format),
                &paper,
                width,
                height,
            );
            sheet.paper = paper;
            sheet.width = width;
            sheet.height = height;
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OfSheet {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
}

fn sheet_delete(
    snapshot: &Snapshot,
    params: OfSheet,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        sheet_mut(d, &params.sheet)?;
        if d.sheets.len() == 1 {
            return Err(rejected("a drawing keeps at least one sheet"));
        }
        d.sheets.retain(|s| s.id != params.sheet);
        d.views.retain(|v| v.sheet != params.sheet);
        d.prune();
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SheetMove {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// Its new place in the tab order, from 0.
    to: usize,
}

fn sheet_move(
    snapshot: &Snapshot,
    params: SheetMove,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let from = d
            .sheets
            .iter()
            .position(|s| s.id == params.sheet)
            .ok_or_else(|| CommandError::NotFound {
                what: "sheet",
                id: params.sheet.to_string(),
            })?;
        let sheet = d.sheets.remove(from);
        d.sheets.insert(params.to.min(d.sheets.len()), sheet);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetFormat {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// Border and title block; left out for the built-in one of the paper.
    #[serde(default)]
    sheet_format: Option<SheetFormat>,
    /// Paper size, to change with the format.
    #[serde(default)]
    paper: Option<String>,
    /// `landscape` or `portrait`, to change with the format.
    #[serde(default)]
    orientation: Option<String>,
}

fn sheet_set_format(
    snapshot: &Snapshot,
    params: SetFormat,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let format = params.sheet_format.map(checked_format).transpose()?;
    edit_drawing(snapshot, &params.drawing, |d| {
        let sheet = sheet_mut(d, &params.sheet)?;
        if params.paper.is_some() || params.orientation.is_some() {
            let paper = params.paper.clone().unwrap_or_else(|| sheet.paper.clone());
            let portrait = is_portrait(params.orientation.as_deref(), sheet.height > sheet.width)?;
            (sheet.width, sheet.height) = paper_size(&paper, portrait)?;
            sheet.paper = paper;
        }
        sheet.sheet_format = match format {
            Some(format) => format,
            None => formats::built_in(&sheet.paper, sheet.width, sheet.height),
        };
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetField {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// The field, such as `title`.
    field: String,
    /// What it says.
    text: String,
}

fn sheet_set_field(
    snapshot: &Snapshot,
    params: SetField,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.text.chars().count() > MAX_TEXT {
        return Err(rejected("a text holds at most 1000 characters"));
    }
    edit_drawing(snapshot, &params.drawing, |d| {
        let sheet = sheet_mut(d, &params.sheet)?;
        let names: Vec<String> = sheet
            .sheet_format
            .texts
            .iter()
            .filter(|t| !t.field.is_empty())
            .map(|t| t.field.clone())
            .collect();
        let found = sheet
            .sheet_format
            .texts
            .iter_mut()
            .find(|t| !t.field.is_empty() && t.field == params.field)
            .ok_or_else(|| {
                rejected(format!(
                    "the sheet format has no field `{}`; it has {}",
                    params.field,
                    names.join(", ")
                ))
            })?;
        found.text = params.text;
        Ok(Done {})
    })
}
