//! `drawing.export`: a drawing written to PDF or DXF.
//!
//! An effect: the document is not touched and there is no undo step. It goes in two steps,
//! like the checks: [`ExportJob`] is read from the session without building anything, and then
//! builds and projects with whichever [`Modeler`] is to hand, so that a window can run it off
//! its thread ([`Session::start_export`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use collet_commands::builtin::drawing::SheetTexts;
use collet_commands::builtin::export::{DrawingExportParams, DrawingExportResult, DrawingFormat};
use collet_commands::{BusError, CommandError, Snapshot};
use collet_core::{SheetId, Unit};
use collet_doc::{Drawing, Sheet, View, drawing::formats};
use collet_drawing::{Align, Drawn, Item, Label, Pen, Region, ViewFrame, format_items, view_items};
use collet_export::{Page, dxf, pdf};
use serde_json::Value;

use super::checks::{CheckJob, PendingCheck, gather};
use super::dimensions::{DimensionView, SheetPart, read_annotations, read_dimensions};
use super::drawing::TitleJob;
use super::sheet_views::SheetViewInfo;
use super::tables::TableJob;
use super::{Session, write_atomically};
use crate::drawer::Group;
use crate::modeling::Modeler;

/// The id of the command this module runs.
pub const COMMAND: &str = "drawing.export";

fn rejected(message: impl Into<String>) -> CommandError {
    CommandError::Rejected(message.into())
}

/// One sheet ready to write.
struct Composed {
    sheet: Arc<Sheet>,
    items: Vec<Item>,
}

impl Composed {
    fn page(&self) -> Page<'_> {
        Page {
            name: &self.sheet.name,
            width: self.sheet.width,
            height: self.sheet.height,
            items: &self.items,
        }
    }
}

fn format_of(params: &DrawingExportParams) -> Result<DrawingFormat, CommandError> {
    if let Some(format) = params.format {
        return Ok(format);
    }
    let extension = Path::new(&params.path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match extension.as_deref() {
        Some("pdf") => Ok(DrawingFormat::Pdf),
        Some("dxf") => Ok(DrawingFormat::Dxf),
        _ => Err(CommandError::InvalidParams(
            "give `format` (`pdf` or `dxf`), or a path ending in one".to_owned(),
        )),
    }
}

/// `path` with the sheet's name before the extension, so that each sheet has its own file.
fn sheet_path(path: &Path, sheet: &str) -> PathBuf {
    let safe: String = sheet
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let extension = path
        .extension()
        .map_or_else(|| "dxf".into(), |e| e.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}-{safe}.{extension}"))
}

/// One sheet with everything read from the session.
struct SheetJob {
    sheet: Arc<Sheet>,
    infos: Vec<SheetViewInfo>,
    /// The views' names, as `infos` counts them.
    labels: Vec<String>,
    groups: Vec<Group>,
    /// Of each view that has dimensions, as `infos` counts them, what reading them needs.
    dimensioned: Vec<Option<(Arc<View>, SheetPart)>>,
    /// The sheet's tables and balloons.
    tables: TableJob,
}

/// Everything an export needs from the session.
pub struct ExportJob {
    drawing: Arc<Drawing>,
    titles: TitleJob,
    /// The units dimensions are written in.
    unit: Unit,
    sheets: Vec<SheetJob>,
    target: PathBuf,
    format: DrawingFormat,
}

impl ExportJob {
    /// The border, title block and views of one sheet.
    fn compose(
        drawing: &Drawing,
        unit: Unit,
        sheet: SheetJob,
        fields: Option<&SheetTexts>,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Composed, String> {
        let SheetJob {
            sheet,
            infos,
            labels,
            groups,
            dimensioned,
            tables,
        } = sheet;
        for problem in fields.iter().flat_map(|f| &f.problems) {
            warnings.push(format!("{}: {problem}", sheet.name));
        }
        let mut items = format_items(&sheet, &|text| {
            fields
                .and_then(|f| f.fields.iter().find(|(name, _)| **name == text.field))
                .map_or_else(|| text.text.clone(), |(_, value)| value.clone())
        });
        // The projection symbol goes by the drawing's angle, so it is not in the format.
        for text in &sheet.sheet_format.texts {
            if text.field == "projection" {
                let (at, height) = formats::projection_symbol_at(text);
                let first_angle = drawing.projection_on(&sheet.id) == "first_angle";
                let symbol = formats::projection_symbol(first_angle, at, height);
                items.extend(symbol.into_iter().map(|[from, to]| Item::Line {
                    from,
                    to,
                    pen: Pen::Frame,
                }));
            }
        }
        for (index, info) in infos.iter().enumerate() {
            for missing in &info.missing {
                let note = format!("{}: {missing}", labels[index]);
                if !warnings.contains(&note) {
                    warnings.push(note);
                }
            }
        }
        // In the order of the tree, whatever model each view shows.
        let mut views: Vec<Vec<Item>> = vec![Vec::new(); infos.len()];
        for group in groups {
            gather::cancelled(cancel)?;
            let first = group.views.first().map_or(0, |v| v.0);
            let failed = |why: String, index: usize| {
                format!("view `{}` cannot be drawn: {why}", labels[index])
            };
            let job = group.model.map_err(|why| failed(why, first))?;
            let model = job
                .build(modeler, Some(cancel))
                .map(Arc::new)
                .map_err(|why| failed(why, first))?;
            for (index, spec) in group.views {
                gather::cancelled(cancel)?;
                let projected = spec
                    .draw(&job, &model, modeler, Some(cancel))
                    .map_err(|why| failed(why, index))?;
                let info = &infos[index];
                let drawn = info.draw(&projected);
                let frame = ViewFrame::new(&drawn, info.position, info.scale);
                views[index] = view_items(&drawn, &frame);
                views[index].extend(lettering(info, &drawn, &frame));
                views[index].extend(info.notes(&projected, &drawn, info.position));
                let Some((view, parts)) = &dimensioned[index] else {
                    continue;
                };
                // Read from the very projection that was drawn.
                let placed =
                    DimensionView::new(view, &projected, info, parts, [sheet.width, sheet.height]);
                let mut beside = Vec::new();
                for d in read_dimensions(drawing, std::slice::from_ref(&placed), unit) {
                    if let Some(problem) = &d.problem {
                        warnings.push(format!(
                            "{}: a dimension shows `?`: {problem}",
                            labels[index]
                        ));
                    }
                    beside.extend(d.items);
                }
                let paper = [sheet.width, sheet.height];
                let notes = read_annotations(drawing, &sheet.id, Some(&placed), paper, &beside);
                views[index].extend(beside);
                for a in notes {
                    if let Some(problem) = &a.problem {
                        warnings.push(format!(
                            "{}: a {} lost its leader: {problem}",
                            labels[index], a.kind
                        ));
                    }
                    views[index].extend(a.items);
                }
            }
        }
        items.extend(views.into_iter().flatten());
        let paper = [sheet.width, sheet.height];
        let own = read_annotations(drawing, &sheet.id, None, paper, &[]);
        items.extend(own.into_iter().flat_map(|a| a.items));
        items.extend(tables.items(modeler, cancel, warnings)?);
        Ok(Composed { sheet, items })
    }

    /// Builds, projects and writes the files.
    pub(super) fn run(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<DrawingExportResult, String> {
        let blocks = self.titles.run(modeler, cancel)?;
        let mut warnings = Vec::new();
        let mut composed = Vec::with_capacity(self.sheets.len());
        for sheet in self.sheets {
            let fields = blocks.sheets.iter().find(|b| b.sheet == sheet.sheet.id);
            composed.push(Self::compose(
                &self.drawing,
                self.unit,
                sheet,
                fields,
                modeler,
                cancel,
                &mut warnings,
            )?);
        }
        let failed = |e: collet_export::ExportError| e.to_string();
        let outputs: Vec<(PathBuf, Vec<u8>)> = match self.format {
            DrawingFormat::Pdf => {
                let pages: Vec<Page<'_>> = composed.iter().map(Composed::page).collect();
                vec![(
                    self.target,
                    pdf(&pages, &self.drawing.name).map_err(failed)?,
                )]
            }
            DrawingFormat::Dxf => {
                let pictured =
                    |c: &Composed| c.items.iter().any(|i| matches!(i, Item::Picture { .. }));
                if composed.iter().any(pictured) {
                    warnings.push("pictures, such as a logo, are left out of DXF".to_owned());
                }
                let several = composed.len() > 1;
                composed
                    .iter()
                    .map(|c| {
                        let path = if several {
                            sheet_path(&self.target, &c.sheet.name)
                        } else {
                            self.target.clone()
                        };
                        Ok((path, dxf(&c.page()).map_err(failed)?))
                    })
                    .collect::<Result<_, String>>()?
            }
        };
        gather::cancelled(cancel)?;
        let mut files = Vec::with_capacity(outputs.len());
        for (path, bytes) in outputs {
            write_atomically(&path, &bytes)
                .map_err(|e| format!("cannot write `{}`: {e}", path.display()))?;
            files.push(path.display().to_string());
        }
        Ok(DrawingExportResult { files, warnings })
    }
}

/// The caption under a view, and the letters of the sections and details taken from it.
fn lettering(info: &SheetViewInfo, drawn: &Drawn, frame: &ViewFrame) -> Vec<Item> {
    const HEIGHT: f64 = 3.5;
    let text = |at, text: &str| {
        let mut label = Label::new(at, HEIGHT, text);
        label.align = Align::Centre;
        Item::Text(label)
    };
    let mut out = Vec::new();
    for cut in &info.cuts {
        for (end, [sx, sy]) in cut.ends() {
            let [x, y] = frame.to_sheet(info.placed(end));
            let at = [x - sx * 11.0, y - sy * 11.0 - HEIGHT / 2.0];
            out.push(text(at, &cut.label));
        }
    }
    for (circle, letter) in &info.callouts {
        if let Region::Circle { centre, radius } = circle {
            let [x, y] = frame.to_sheet(info.placed(*centre));
            let by = (radius * frame.scale + 1.0) * std::f64::consts::FRAC_1_SQRT_2;
            out.push(text([x + by + 2.0, y + by], letter));
        }
    }
    if let Some(caption) = &info.caption
        && let Some((low, _)) = drawn.bounds()
    {
        let y = frame.to_sheet(low)[1] - 6.0 - HEIGHT;
        out.push(text([info.position[0], y], caption));
    }
    out
}

impl Session {
    /// Reads what `drawing.export` needs from the working copy. Nothing is built, but the
    /// mates of an assembly in this project are solved here.
    fn export_job(&mut self, params: DrawingExportParams) -> Result<ExportJob, CommandError> {
        let format = format_of(&params)?;
        let snapshot: &Snapshot = self.bus.working();
        let drawing: Arc<Drawing> = match &params.drawing {
            Some(id) => snapshot.project.drawing(id).cloned(),
            None => {
                let mut all = snapshot.project.drawings();
                match (all.next(), all.next()) {
                    (Some(only), None) => Some(only.clone()),
                    (None, _) => None,
                    _ => {
                        return Err(CommandError::InvalidParams(
                            "the project has several drawings; say which `drawing`".to_owned(),
                        ));
                    }
                }
            }
        }
        .ok_or_else(|| match &params.drawing {
            Some(id) => CommandError::NotFound {
                what: "drawing",
                id: id.to_string(),
            },
            None => rejected("the project has no drawing"),
        })?;
        let wanted: Vec<Arc<Sheet>> = match &params.sheet {
            Some(id) => vec![sheet_of(&drawing, id)?],
            None => drawing.sheets.clone(),
        };
        let titles = self
            .prepare_title_blocks(&drawing.id)
            .map_err(|e| rejected(e.to_string()))?;
        let mut sheets = Vec::with_capacity(wanted.len());
        for sheet in wanted {
            let (infos, groups) = self
                .sheet_groups(&drawing.id, &sheet.id)
                .map_err(rejected)?;
            let labels = infos
                .iter()
                .map(|i| {
                    drawing
                        .view(&i.id)
                        .map_or_else(String::new, |v| v.name.clone())
                })
                .collect();
            let mut dimensioned = Vec::with_capacity(infos.len());
            for info in &infos {
                let view = drawing.view(&info.id).filter(|v| {
                    drawing.dimensions.iter().any(|d| d.view == v.id)
                        || drawing
                            .annotations
                            .iter()
                            .any(|a| a.view.as_ref() == Some(&v.id))
                });
                dimensioned.push(match view {
                    Some(view) => Some((
                        Arc::clone(view),
                        self.sheet_part(&view.source).map_err(rejected)?,
                    )),
                    None => None,
                });
            }
            let tables = self
                .table_job(&drawing.id, Some(&sheet.id))
                .map_err(rejected)?;
            sheets.push(SheetJob {
                tables,
                sheet,
                infos,
                labels,
                groups,
                dimensioned,
            });
        }
        let target = crate::export::resolve(self, &params.path);
        Ok(ExportJob {
            unit: self.bus.working().project.units.length,
            drawing,
            titles,
            sheets,
            target,
            format,
        })
    }

    /// Starts `drawing.export` on a thread with a kernel of its own; the answer is what the
    /// command returns. `None` if this session's kernel was made elsewhere, in which case
    /// run the command instead.
    pub fn start_export(&mut self, params: Value) -> Result<Option<PendingCheck>, BusError> {
        let params = parsed(params)?;
        // Reading an assembly solves its mates, which must not wait for the kernel.
        if self.kernel_busy() && self.bus.working().project.assemblies().next().is_some() {
            return Err(rejected("the kernel is busy; ask again").into());
        }
        let job = self.export_job(params)?;
        self.start_job(CheckJob::export(job))
    }
}

fn parsed(params: Value) -> Result<DrawingExportParams, CommandError> {
    serde_json::from_value(params).map_err(|e| CommandError::InvalidParams(e.to_string()))
}

fn sheet_of(drawing: &Drawing, id: &SheetId) -> Result<Arc<Sheet>, CommandError> {
    drawing
        .sheet(id)
        .cloned()
        .ok_or_else(|| CommandError::NotFound {
            what: "sheet",
            id: id.to_string(),
        })
}

/// Runs `drawing.export` on the working copy of `session`, on this thread.
pub(super) fn run(session: &mut Session, params: Value) -> Result<Value, CommandError> {
    let job = session.export_job(parsed(params)?)?;
    let result = job
        .run(&mut session.modeler, &AtomicBool::new(false))
        .map_err(rejected)?;
    serde_json::to_value(result).map_err(|e| rejected(e.to_string()))
}
