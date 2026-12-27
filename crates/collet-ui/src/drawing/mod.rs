//! A drawing in the window (20-3): its sheets on a canvas, the tree of sheets and views on
//! the left, and the properties of what is picked.

mod annotations;
mod browser;
mod canvas;
mod confirm;
mod dimension_details;
mod dimensions;
mod export;
mod fields;
mod format_edit;
mod pictures;
mod tables;
mod toolbar;
mod tools;
mod tree;
mod views;

use std::sync::Arc;

use collet_app_core::{Drawing, PendingCheck, Sheet, TitleBlocks, ViewSource};
use collet_core::{
    AnnotationId, BalloonId, ComponentId, ConfigId, DimensionId, DocId, SheetId, TableId, ViewId,
};
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Action;

pub(crate) use browser::panel;
pub(crate) use canvas::{Canvas, view};
pub(crate) use export::print_file;
pub(crate) use toolbar::ribbon;
pub(crate) use tree::{details, status_words};

/// What is picked on the sheet or in the tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Picked {
    /// The sheet shown.
    #[default]
    Sheet,
    /// A title block field, by name.
    Field(String),
    /// A view.
    View(ViewId),
    /// A dimension.
    Dimension(DimensionId),
    /// A parts list or hole table.
    Table(TableId),
    /// A balloon.
    Balloon(BalloonId),
    /// A note, symbol or revision table.
    Annotation(AnnotationId),
}

/// The components of an assembly: chain of ids and name.
pub(crate) type Components = Vec<(Vec<ComponentId>, String)>;

/// What the window remembers about the drawing it shows.
pub struct State {
    /// The drawing.
    pub doc: DocId,
    /// The sheet shown.
    pub sheet: SheetId,
    /// What is picked.
    pub picked: Picked,
    /// The tab of the toolbar.
    pub(crate) tab: toolbar::Tab,
    /// The field being typed into, and the text so far.
    pub editing: Option<(String, String)>,
    /// What is being typed in the Details panel, keyed by what it belongs to.
    pub typing: tree::Typing,
    /// Pan and zoom.
    pub canvas: Canvas,
    /// The textures of the sheet format's pictures.
    pub(crate) pictures: pictures::Textures,
    /// The sheet format being edited, if it is.
    pub(crate) format: Option<format_edit::FormatEdit>,
    /// The views of the sheet shown.
    pub(crate) views: views::Views,
    /// The model each sheet's weight was last asked of.
    weighed: Vec<(SheetId, ViewSource)>,
    /// The configurations of the part the picked view shows.
    pub(crate) configurations: Option<(ViewSource, Vec<(ConfigId, String)>)>,
    /// The components of the assembly the picked section view cuts.
    pub(crate) components: Option<(ViewSource, Components)>,
    /// The sheets there were when one was asked to be added: the new one is shown.
    adding: Option<Vec<SheetId>>,
    /// The annotations there were when one was asked for, to pick the new one.
    pub(crate) annotations_had: Option<Vec<AnnotationId>>,
    /// The note just added, whose text box takes the typing.
    pub(crate) focus_note: Option<AnnotationId>,
    /// The tables and balloons of the sheet shown.
    pub(crate) tables: tables::Tables,
    /// The dimensions of the sheet shown.
    pub(crate) dimensions: dimensions::Dimensions,
    /// A broken-out section waiting for its depth.
    pub(crate) depth: Option<tools::Depth>,
    /// A delete waiting for a yes.
    pub(crate) confirm: Option<confirm::Confirm>,
    /// The export or print being made.
    export: Option<export::Export>,
    titles: TitleBlocks,
    weighing: Option<PendingCheck>,
}

impl State {
    fn new(doc: DocId, sheet: SheetId) -> Self {
        State {
            doc,
            sheet,
            picked: Picked::Sheet,
            tab: toolbar::Tab::default(),
            editing: None,
            typing: tree::Typing::default(),
            canvas: Canvas::default(),
            pictures: pictures::Textures::default(),
            format: None,
            views: views::Views::default(),
            weighed: Vec::new(),
            configurations: None,
            components: None,
            adding: None,
            tables: tables::Tables::default(),
            annotations_had: None,
            focus_note: None,
            dimensions: dimensions::Dimensions::default(),
            depth: None,
            confirm: None,
            export: None,
            titles: TitleBlocks { sheets: Vec::new() },
            weighing: None,
        }
    }

    /// What field `name` of the sheet shown says, filled in.
    pub fn filled(&self, name: &str) -> Option<&str> {
        let sheet = self.titles.sheets.iter().find(|s| s.sheet == self.sheet)?;
        sheet.fields.get(name).map(String::as_str)
    }

    /// What could not be filled in on the sheet shown.
    pub fn problems(&self) -> &[String] {
        self.titles
            .sheets
            .iter()
            .find(|s| s.sheet == self.sheet)
            .map_or(&[], |s| &s.problems)
    }

    /// Takes new texts, keeping the old weight of the sheets in `waiting` until the new one
    /// is worked out.
    fn take_titles(&mut self, mut titles: TitleBlocks, waiting: &[SheetId]) {
        for sheet in &mut titles.sheets {
            if !waiting.contains(&sheet.sheet) {
                continue;
            }
            let old = self.titles.sheets.iter().find(|s| s.sheet == sheet.sheet);
            let Some(old) = old else { continue };
            if let (Some(now), Some(before)) =
                (sheet.fields.get_mut("weight"), old.fields.get("weight"))
                && now.is_empty()
            {
                now.clone_from(before);
            }
        }
        self.titles = titles;
    }
}

impl Model {
    /// True if the document shown is a drawing.
    pub(crate) fn is_drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// The drawing shown, as the working copy has it.
    pub(crate) fn drawing_document(&self) -> Option<Arc<Drawing>> {
        let doc = &self.drawing.as_ref()?.doc;
        let snapshot = self.session.as_ref()?.working_snapshot();
        snapshot.project.drawing(doc).cloned()
    }

    /// The sheet shown.
    pub(crate) fn drawing_sheet(&self) -> Option<Arc<Sheet>> {
        let sheet = &self.drawing.as_ref()?.sheet;
        self.drawing_document()?.sheet(sheet).cloned()
    }

    /// Takes the drawing from the document again and reads its title blocks.
    pub(crate) fn show_drawing(&mut self, doc: DocId) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(found) = session.working_snapshot().project.drawing(&doc).cloned() else {
            self.drawing = None;
            return;
        };
        let Some(first) = found.sheets.first().map(|s| s.id.clone()) else {
            self.drawing = None;
            return;
        };
        let mut state = match self.drawing.take() {
            Some(state) if state.doc == doc => state,
            _ => Box::new(State::new(doc.clone(), first.clone())),
        };
        if found.sheet(&state.sheet).is_none() {
            // Undo can take the sheet away: show the first.
            state.sheet = first;
            state.picked = Picked::Sheet;
            state.editing = None;
        }
        if matches!(&state.picked, Picked::View(id) if found.view(id).is_none())
            || matches!(&state.picked, Picked::Dimension(id)
                if !found.dimensions.iter().any(|d| &d.id == id))
            || matches!(&state.picked, Picked::Table(id)
                if !found.tables.iter().any(|t| &t.id == id))
            || matches!(&state.picked, Picked::Balloon(id)
                if !found.balloons.iter().any(|b| &b.id == id))
            || matches!(&state.picked, Picked::Annotation(id)
                if !found.annotations.iter().any(|a| &a.id == id))
        {
            state.picked = Picked::Sheet;
        }
        state.weighing = None;
        state.configurations = None;
        state.components = None;
        state.dimensions.forget();
        state.tables.forget();
        if let Some(had) = state.adding.take()
            && let Some(new) = found.sheets.iter().find(|s| !had.contains(&s.id))
        {
            state.sheet = new.id.clone();
            state.picked = Picked::Sheet;
            state.canvas.fit();
        }
        match session.prepare_title_blocks(&doc) {
            Ok(job) => {
                let weighs = job.weighed_sheets();
                let now: Vec<(SheetId, ViewSource)> = found
                    .sheets
                    .iter()
                    .filter(|s| weighs.contains(&s.id))
                    .filter_map(|s| Some((s.id.clone(), found.sheet_model(s)?.clone())))
                    .collect();
                // An old weight stands in only for the same model.
                let same: Vec<SheetId> = now
                    .iter()
                    .filter(|n| state.weighed.contains(n))
                    .map(|n| n.0.clone())
                    .collect();
                state.weighed = now;
                state.take_titles(job.unweighed(), &same);
                if !weighs.is_empty() {
                    match session.start_title_blocks(job) {
                        Ok(Some(pending)) => state.weighing = Some(pending),
                        // A kernel made elsewhere has no thread of its own.
                        Ok(None) => match session.title_blocks(&doc) {
                            Ok(titles) => state.titles = titles,
                            Err(e) => self.problem = Some(e.to_string()),
                        },
                        Err(e) => self.problem = Some(e.to_string()),
                    }
                }
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
        let kernel = session.kernel_name();
        self.display = Some(collet_app_core::Display {
            report: json!({"parts": [], "kernel": {"id": kernel, "version": ""}}),
            bodies: Vec::new(),
        });
        self.assembly = None;
        self.building = None;
        self.drawing = Some(state);
        self.revision += 1;
        self.request_views();
    }

    /// Takes in the weights once they are worked out. True while they are on their way.
    pub(crate) fn follow_drawing(&mut self) -> bool {
        let views = self.follow_views();
        let export = self.follow_export();
        let tables = self.follow_tables();
        self.follow_annotations();
        views | export | tables | self.follow_weights()
    }

    fn follow_weights(&mut self) -> bool {
        let Some(state) = &mut self.drawing else {
            return false;
        };
        let Some(pending) = &mut state.weighing else {
            return false;
        };
        let Some(answer) = pending.poll() else {
            return true;
        };
        state.weighing = None;
        let titles = answer
            .and_then(|v| serde_json::from_value::<TitleBlocks>(v).map_err(|e| e.to_string()));
        match titles {
            Ok(titles) => state.titles = titles,
            Err(e) => self.problem = Some(e),
        }
        // One more frame, to show it.
        true
    }

    /// Queues `command` on the drawing shown, with `drawing` filled in.
    pub(crate) fn drawing_command(&mut self, command: &str, mut params: Value) {
        let Some(state) = &self.drawing else {
            return;
        };
        params["drawing"] = json!(state.doc);
        self.pending.push(Action::run(command, params));
    }

    /// Adds a sheet and shows it, as SolidWorks does.
    pub(crate) fn add_sheet(&mut self) {
        let had = self.drawing_document();
        if let (Some(had), Some(state)) = (had, &mut self.drawing) {
            state.adding = Some(had.sheets.iter().map(|s| s.id.clone()).collect());
        }
        self.drawing_command("sheet.add", json!({}));
    }

    /// Shows `sheet` of the drawing.
    pub(crate) fn show_sheet(&mut self, sheet: SheetId) {
        if let Some(state) = &mut self.drawing
            && state.sheet != sheet
        {
            state.sheet = sheet;
            state.picked = Picked::Sheet;
            state.editing = None;
            state.views.mode = views::Mode::Idle;
            state.format = None;
            state.canvas.fit();
            self.request_views();
        }
    }
}

impl State {
    /// The next annotation to appear is picked.
    pub(crate) fn picks_new(&mut self, drawing: &collet_app_core::Drawing) {
        self.annotations_had = Some(drawing.annotations.iter().map(|a| a.id.clone()).collect());
    }
}
