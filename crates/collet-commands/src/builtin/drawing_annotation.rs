//! Commands on the notes, symbols and revision tables of a drawing (ADR-0065).

use std::sync::Arc;

use collet_core::{AnnotationId, DocId, SheetId, ViewId};
use collet_doc::{
    ANNOTATION_KINDS, Drawing, DrawingAnnotation, FINISH_REMOVAL, Finish, Frame, GTOL_SYMBOLS,
    Object, Revision, ViewAnchor, WELD_KINDS, WELD_SIDES, Weld,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::drawing::edit_drawing;
use super::rejected;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that says what every annotation of a drawing shows and whether its anchor is
/// still there. The application runs it, because it builds the model and projects the views.
pub const ANNOTATION_LIST: &str = "annotation.list";

/// Parameters of [`ANNOTATION_LIST`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationsOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// Only those on this sheet.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub sheet: Option<SheetId>,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<AnnotationsOf, serde_json::Map<String, serde_json::Value>>(
            ANNOTATION_LIST,
            "Read annotations",
            "Returns every note, symbol and revision table of a drawing with where it is on \
             the sheet and `status`: shown, or why its leader has nothing to point at (lost, \
             not_in_view, ambiguous, suspended...). Does not change the document.",
        ),
        Command::mutation(
            "annotation.add",
            "Add drawing annotation",
            "Adds to a sheet (`sheet`, or `view` to move with a view): `kind` note (`text` \
             lines), datum (`text` [letter], `anchor`), frame (`frames`, GD&T), finish \
             (`finish`), weld (`weld`, `anchor`, `text` for the tail) or revisions \
             (`revisions` rows, on a sheet). `anchor` is as `dimension.anchors` lists it. \
             `position` is millimetres from the view's position, or on the sheet without a \
             view; with an anchor it may be left out and a clear place is found.",
            add,
        ),
        Command::mutation(
            "annotation.set",
            "Annotation properties",
            "Changes an annotation's `position` (null places it automatically), `anchor` \
             (null takes the leader off), `text`, `frames`, `finish`, `weld` or `revisions`.",
            set,
        ),
        Command::mutation(
            "annotation.delete",
            "Delete drawing annotation",
            "Removes an annotation.",
            delete,
        ),
    ]
}

/// The words an anchor's text may start with (ADR-0058).
const ANCHORS: [&str; 5] = ["edge", "outline", "axis", "vertex", "centre"];

/// A datum's letter: one capital, or two, without I, O and Q (ASME Y14.5).
fn datum_letter(text: &str) -> bool {
    (1..=2).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() && !"IOQ".contains(c))
}

/// A datum reference: a letter with its material condition, `B` or `B(M)`.
fn datum_reference(text: &str) -> bool {
    let letter = text
        .strip_suffix("(M)")
        .or_else(|| text.strip_suffix("(L)"))
        .unwrap_or(text);
    datum_letter(letter)
}

fn check_frame(frame: &Frame) -> Result<(), CommandError> {
    let symbol = frame.symbol.as_str();
    if !GTOL_SYMBOLS.contains(&symbol) {
        return Err(rejected(format!(
            "`{symbol}` is not a geometric tolerance; use {}",
            GTOL_SYMBOLS.join(", ")
        )));
    }
    let value = frame.tolerance.parse::<f64>().ok();
    if frame.tolerance.len() > 20 || !value.is_some_and(|v| v.is_finite() && v >= 0.0) {
        return Err(rejected("a tolerance zone is a number, such as `0.05`"));
    }
    if !["", "M", "L"].contains(&frame.modifier.as_str()) {
        return Err(rejected("`modifier` is M, L or empty"));
    }
    if frame.datums.len() > 3 || !frame.datums.iter().all(|d| datum_reference(d)) {
        return Err(rejected(
            "`datums` are up to three letters, each as `A` or `B(M)`",
        ));
    }
    let form = ["straightness", "flatness", "circularity", "cylindricity"];
    if form.contains(&symbol) && !frame.datums.is_empty() {
        return Err(rejected(format!("{symbol} has no datums")));
    }
    let relates = ["angularity", "perpendicularity", "parallelism"];
    let runs = ["circular_runout", "total_runout"];
    if (relates.contains(&symbol) || runs.contains(&symbol)) && frame.datums.is_empty() {
        return Err(rejected(format!("{symbol} needs a datum")));
    }
    Ok(())
}

fn short(texts: &[&str]) -> Result<(), CommandError> {
    if texts.iter().any(|t| t.chars().count() > 200) {
        return Err(rejected("a line of text is at most 200 characters"));
    }
    Ok(())
}

/// Checks that an annotation says what its kind needs and is where it can be.
fn check(a: &DrawingAnnotation, drawing: &Drawing) -> Result<(), CommandError> {
    let kind = a.kind.as_str();
    if !ANNOTATION_KINDS.contains(&kind) {
        return Err(rejected(format!(
            "`{kind}` is not an annotation; use {}",
            ANNOTATION_KINDS.join(", ")
        )));
    }
    let lines: Vec<&str> = a.text.iter().map(String::as_str).collect();
    short(&lines)?;
    if a.text.len() > 100 {
        return Err(rejected("a note is at most 100 lines"));
    }
    if let Some(anchor) = &a.anchor {
        if a.view.is_none() {
            return Err(rejected("a leader needs a view"));
        }
        let word = anchor.anchor.split_once(' ').map(|x| x.0);
        if !word.is_some_and(|w| ANCHORS.contains(&w)) {
            return Err(rejected(format!("`{}` is not an anchor", anchor.anchor)));
        }
    }
    let only = |wanted: &str| {
        let has = [
            ("frames", !a.frames.is_empty()),
            ("finish", a.finish.is_some()),
            ("weld", a.weld.is_some()),
            ("revisions", !a.revisions.is_empty()),
        ];
        match has.into_iter().find(|(name, is)| *is && *name != wanted) {
            Some((name, _)) => Err(rejected(format!("a {kind} has no `{name}`"))),
            None => Ok(()),
        }
    };
    match kind {
        "note" => {
            only("")?;
            if a.text.iter().all(|t| t.trim().is_empty()) {
                return Err(rejected("a note needs `text`"));
            }
        }
        "datum" => {
            only("")?;
            let [letter] = lines.as_slice() else {
                return Err(rejected("a datum needs `text`: its letter"));
            };
            if !datum_letter(letter) {
                return Err(rejected("a datum is a capital letter other than I, O or Q"));
            }
            if a.anchor.is_none() {
                return Err(rejected("a datum needs an `anchor`"));
            }
            let taken = drawing
                .annotations
                .iter()
                .any(|x| x.id != a.id && x.kind == "datum" && x.text == a.text);
            if taken {
                return Err(rejected(format!("datum {letter} is already used")));
            }
        }
        "frame" => {
            only("frames")?;
            if a.frames.is_empty() || a.frames.len() > 4 {
                return Err(rejected("a feature control frame has 1 to 4 `frames`"));
            }
            for frame in &a.frames {
                check_frame(frame)?;
            }
        }
        "finish" => {
            only("finish")?;
            let Some(Finish { removal, roughness }) = &a.finish else {
                return Err(rejected("a surface finish needs `finish`"));
            };
            if !(removal.is_empty() || FINISH_REMOVAL.contains(&removal.as_str())) {
                return Err(rejected(format!(
                    "`removal` is {}",
                    FINISH_REMOVAL.join(", ")
                )));
            }
            short(&[roughness])?;
        }
        "weld" => {
            only("weld")?;
            let Some(Weld {
                kind: weld,
                side,
                size,
                length,
                ..
            }) = &a.weld
            else {
                return Err(rejected("a weld symbol needs `weld`"));
            };
            if !WELD_KINDS.contains(&weld.as_str()) {
                return Err(rejected(format!(
                    "a weld `kind` is {}",
                    WELD_KINDS.join(", ")
                )));
            }
            if !(side.is_empty() || WELD_SIDES.contains(&side.as_str())) {
                return Err(rejected(format!("`side` is {}", WELD_SIDES.join(", "))));
            }
            short(&[size, length])?;
            if a.anchor.is_none() {
                return Err(rejected("a weld symbol needs an `anchor`"));
            }
        }
        _ => {
            only("revisions")?;
            if a.view.is_some() || a.anchor.is_some() {
                return Err(rejected("a revision table is on a sheet, not a view"));
            }
            if a.revisions.is_empty() || a.revisions.len() > 100 {
                return Err(rejected("a revision table has 1 to 100 `revisions`"));
            }
            for Revision {
                rev,
                description,
                date,
                approved,
            } in &a.revisions
            {
                if rev.trim().is_empty() {
                    return Err(rejected("each revision needs `rev`"));
                }
                short(&[rev, description, date, approved])?;
            }
        }
    }
    match a.position {
        Some(p) if !p.iter().all(|v| v.is_finite() && v.abs() <= 100_000.0) => {
            Err(rejected("the annotation would not be on any sheet"))
        }
        None if a.anchor.is_none() && kind != "revisions" => {
            Err(rejected("without an `anchor`, give a `position`"))
        }
        _ => Ok(()),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet; not needed with a view.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    sheet: Option<SheetId>,
    /// The view it moves with.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    view: Option<ViewId>,
    /// What it is.
    kind: String,
    /// What its leader points at.
    #[serde(default)]
    anchor: Option<ViewAnchor>,
    /// Where it is.
    #[serde(default)]
    position: Option<[f64; 2]>,
    /// Lines of a note, a datum's letter or a weld's tail.
    #[serde(default)]
    text: Vec<String>,
    /// Feature control frame rows.
    #[serde(default)]
    frames: Vec<Frame>,
    /// Surface finish.
    #[serde(default)]
    finish: Option<Finish>,
    /// Weld.
    #[serde(default)]
    weld: Option<Weld>,
    /// Revision table rows.
    #[serde(default)]
    revisions: Vec<Revision>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new annotation.
    #[schemars(with = "String")]
    id: AnnotationId,
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let sheet = match &params.view {
            Some(view) => {
                let of = d.view(view).ok_or_else(|| CommandError::NotFound {
                    what: "view",
                    id: view.to_string(),
                })?;
                if params.sheet.as_ref().is_some_and(|s| s != &of.sheet) {
                    return Err(rejected("that view is on another sheet"));
                }
                of.sheet.clone()
            }
            None => {
                let sheet = params
                    .sheet
                    .clone()
                    .ok_or_else(|| rejected("give a `sheet` or a `view`"))?;
                if d.sheet(&sheet).is_none() {
                    return Err(CommandError::NotFound {
                        what: "sheet",
                        id: sheet.to_string(),
                    });
                }
                sheet
            }
        };
        let id = AnnotationId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
        let annotation = DrawingAnnotation {
            id: id.clone(),
            sheet,
            view: params.view,
            kind: params.kind,
            anchor: params.anchor,
            position: params.position,
            text: params.text,
            frames: params.frames,
            finish: params.finish,
            weld: params.weld,
            revisions: params.revisions,
            extra: Object::new(),
        };
        check(&annotation, d)?;
        d.annotations.push(Arc::new(annotation));
        Ok(Added { id })
    })
}

fn index(drawing: &Drawing, id: &AnnotationId) -> Result<usize, CommandError> {
    drawing
        .annotations
        .iter()
        .position(|a| &a.id == id)
        .ok_or_else(|| CommandError::NotFound {
            what: "annotation",
            id: id.to_string(),
        })
}

/// Tells a key given as null from one left out.
fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    from: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(from).map(Some)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Set {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The annotation.
    #[schemars(with = "String")]
    annotation: AnnotationId,
    /// Where it is; null places it automatically.
    #[serde(default, deserialize_with = "given")]
    position: Option<Option<[f64; 2]>>,
    /// What its leader points at; null takes the leader off.
    #[serde(default, deserialize_with = "given")]
    anchor: Option<Option<ViewAnchor>>,
    /// Lines of a note, a datum's letter or a weld's tail.
    #[serde(default)]
    text: Option<Vec<String>>,
    /// Feature control frame rows.
    #[serde(default)]
    frames: Option<Vec<Frame>>,
    /// Surface finish.
    #[serde(default)]
    finish: Option<Finish>,
    /// Weld.
    #[serde(default)]
    weld: Option<Weld>,
    /// Revision table rows.
    #[serde(default)]
    revisions: Option<Vec<Revision>>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set(
    snapshot: &Snapshot,
    params: Set,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = index(d, &params.annotation)?;
        let mut changed = (*d.annotations[at]).clone();
        if let Some(position) = params.position {
            changed.position = position;
        }
        if let Some(anchor) = params.anchor {
            changed.anchor = anchor;
        }
        if let Some(text) = params.text {
            changed.text = text;
        }
        if let Some(frames) = params.frames {
            changed.frames = frames;
        }
        if params.finish.is_some() {
            changed.finish = params.finish;
        }
        if params.weld.is_some() {
            changed.weld = params.weld;
        }
        if let Some(revisions) = params.revisions {
            changed.revisions = revisions;
        }
        check(&changed, d)?;
        d.annotations[at] = Arc::new(changed);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The annotation.
    #[schemars(with = "String")]
    annotation: AnnotationId,
}

fn delete(
    snapshot: &Snapshot,
    params: Of,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = index(d, &params.annotation)?;
        d.annotations.remove(at);
        Ok(Done {})
    })
}
