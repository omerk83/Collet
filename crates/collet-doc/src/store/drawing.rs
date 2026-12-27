//! Loading and saving a drawing's folder (ADR-0061).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collet_core::{AnnotationId, BalloonId, DimensionId, DocId, SheetId, TableId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::assembly::{Folders, Wrapped, load_items};
use super::{FORMAT, FileKind, LoadError, SaveError, Step, invalid, read_with, text_of};
use crate::drawing::annotation::DrawingAnnotation;
use crate::drawing::dimension::DrawingDimension;
use crate::drawing::table::{Balloon, DrawingTable};
use crate::drawing::{Drawing, Sheet, Tolerances, View, ViewSource};
use crate::files::Files;
use crate::model::{DocEntry, Object, Property};

/// `<drawing>/drawing.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct DrawingFile {
    format: u32,
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    /// `third_angle` or `first_angle`.
    projection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<ViewSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<Property>,
    /// The general tolerances; left out for the built-in ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tolerances: Option<Tolerances>,
    /// Sheet ids in tab order.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    sheets: Vec<SheetId>,
    /// View ids in tree order.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    views: Vec<ViewId>,
    /// Dimension ids in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    dimensions: Vec<DimensionId>,
    /// Table ids in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    tables: Vec<TableId>,
    /// Balloon ids in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    balloons: Vec<BalloonId>,
    /// Annotation ids in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    annotations: Vec<AnnotationId>,
    #[serde(flatten)]
    extra: Object,
}

/// `<drawing>/sheets/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SheetFile {
    format: u32,
    #[serde(flatten)]
    sheet: Sheet,
}

/// `<drawing>/views/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct ViewFile {
    format: u32,
    #[serde(flatten)]
    view: View,
}

/// `<drawing>/dimensions/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct DimensionFile {
    format: u32,
    #[serde(flatten)]
    dimension: DrawingDimension,
}

/// `<drawing>/tables/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct TableFile {
    format: u32,
    #[serde(flatten)]
    table: DrawingTable,
}

/// `<drawing>/balloons/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct BalloonFile {
    format: u32,
    #[serde(flatten)]
    balloon: Balloon,
}

/// `<drawing>/annotations/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AnnotationFile {
    format: u32,
    #[serde(flatten)]
    annotation: DrawingAnnotation,
}

impl Wrapped for AnnotationFile {
    type Item = DrawingAnnotation;
}

impl Wrapped for TableFile {
    type Item = DrawingTable;
}

impl Wrapped for BalloonFile {
    type Item = Balloon;
}

impl Wrapped for DimensionFile {
    type Item = DrawingDimension;
}

impl Wrapped for SheetFile {
    type Item = Sheet;
}

impl Wrapped for ViewFile {
    type Item = View;
}

pub(super) fn load(
    steps: &[Step],
    files: &dyn Files,
    entry: DocEntry,
    warnings: &mut Vec<String>,
) -> Result<Drawing, LoadError> {
    let path = format!("{}/drawing.json", entry.path);
    let file: DrawingFile = read_with(steps, files, FileKind::Drawing, &path, warnings)?;
    if file.id != entry.id {
        return Err(invalid(
            &path,
            format!(
                "the id is `{}`, but project.json lists this folder as `{}`",
                file.id, entry.id
            ),
        ));
    }
    let sheets = load_items::<SheetId, SheetFile>(
        steps,
        files,
        FileKind::Sheet,
        &format!("{}/sheets", entry.path),
        &path,
        &file.sheets,
        |s| SheetId::parse(s).ok(),
        |f| (f.sheet.id.clone(), Arc::new(f.sheet)),
        warnings,
    )?;
    let views = load_items::<ViewId, ViewFile>(
        steps,
        files,
        FileKind::View,
        &format!("{}/views", entry.path),
        &path,
        &file.views,
        |s| ViewId::parse(s).ok(),
        |f| (f.view.id.clone(), Arc::new(f.view)),
        warnings,
    )?;
    let dimensions = load_items::<DimensionId, DimensionFile>(
        steps,
        files,
        FileKind::Dimension,
        &format!("{}/dimensions", entry.path),
        &path,
        &file.dimensions,
        |s| DimensionId::parse(s).ok(),
        |f| (f.dimension.id.clone(), Arc::new(f.dimension)),
        warnings,
    )?;
    let tables = load_items::<TableId, TableFile>(
        steps,
        files,
        FileKind::Table,
        &format!("{}/tables", entry.path),
        &path,
        &file.tables,
        |s| TableId::parse(s).ok(),
        |f| (f.table.id.clone(), Arc::new(f.table)),
        warnings,
    )?;
    let balloons = load_items::<BalloonId, BalloonFile>(
        steps,
        files,
        FileKind::Balloon,
        &format!("{}/balloons", entry.path),
        &path,
        &file.balloons,
        |s| BalloonId::parse(s).ok(),
        |f| (f.balloon.id.clone(), Arc::new(f.balloon)),
        warnings,
    )?;
    let annotations = load_items::<AnnotationId, AnnotationFile>(
        steps,
        files,
        FileKind::Annotation,
        &format!("{}/annotations", entry.path),
        &path,
        &file.annotations,
        |s| AnnotationId::parse(s).ok(),
        |f| (f.annotation.id.clone(), Arc::new(f.annotation)),
        warnings,
    )?;
    Ok(Drawing {
        id: file.id,
        name: file.name,
        path: entry.path,
        projection: file.projection,
        model: file.model,
        properties: file.properties,
        tolerances: file.tolerances,
        sheets,
        views,
        dimensions,
        tables,
        balloons,
        annotations,
        extra: file.extra,
        manifest_extra: entry.extra,
    })
}

/// Adds the files of `drawing` to `texts`.
pub(super) fn save(
    drawing: &Drawing,
    texts: &mut BTreeMap<String, String>,
    folders: &mut Folders,
) -> Result<(), SaveError> {
    let twice = |what: &str, id: &dyn std::fmt::Display| {
        SaveError::Invalid(format!(
            "{what} `{id}` appears twice in drawing `{}`",
            drawing.name
        ))
    };
    let folder = format!("{}/sheets", drawing.path);
    let mut names = BTreeSet::new();
    for sheet in &drawing.sheets {
        let name = format!("{}.json", sheet.id);
        let file = SheetFile {
            format: FORMAT,
            sheet: Sheet::clone(sheet),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("sheet", &sheet.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/views", drawing.path);
    let mut names = BTreeSet::new();
    for view in &drawing.views {
        let name = format!("{}.json", view.id);
        let file = ViewFile {
            format: FORMAT,
            view: View::clone(view),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("view", &view.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/dimensions", drawing.path);
    let mut names = BTreeSet::new();
    for dimension in &drawing.dimensions {
        let name = format!("{}.json", dimension.id);
        let file = DimensionFile {
            format: FORMAT,
            dimension: DrawingDimension::clone(dimension),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("dimension", &dimension.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/tables", drawing.path);
    let mut names = BTreeSet::new();
    for table in &drawing.tables {
        let name = format!("{}.json", table.id);
        let file = TableFile {
            format: FORMAT,
            table: DrawingTable::clone(table),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("table", &table.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/balloons", drawing.path);
    let mut names = BTreeSet::new();
    for balloon in &drawing.balloons {
        let name = format!("{}.json", balloon.id);
        let file = BalloonFile {
            format: FORMAT,
            balloon: Balloon::clone(balloon),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("balloon", &balloon.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/annotations", drawing.path);
    let mut names = BTreeSet::new();
    for annotation in &drawing.annotations {
        let name = format!("{}.json", annotation.id);
        let file = AnnotationFile {
            format: FORMAT,
            annotation: DrawingAnnotation::clone(annotation),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("annotation", &annotation.id));
        }
    }
    folders.push((folder, names));
    let file = DrawingFile {
        format: FORMAT,
        id: drawing.id.clone(),
        name: drawing.name.clone(),
        projection: drawing.projection.clone(),
        model: drawing.model.clone(),
        properties: drawing.properties.clone(),
        tolerances: drawing.tolerances,
        sheets: drawing.sheets.iter().map(|s| s.id.clone()).collect(),
        views: drawing.views.iter().map(|v| v.id.clone()).collect(),
        dimensions: drawing.dimensions.iter().map(|d| d.id.clone()).collect(),
        tables: drawing.tables.iter().map(|t| t.id.clone()).collect(),
        balloons: drawing.balloons.iter().map(|b| b.id.clone()).collect(),
        annotations: drawing.annotations.iter().map(|a| a.id.clone()).collect(),
        extra: drawing.extra.clone(),
    };
    texts.insert(format!("{}/drawing.json", drawing.path), text_of(&file)?);
    Ok(())
}
