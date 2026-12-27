//! What the agent needs to draft a drawing (task 22-3): the how-to it is given when it makes
//! or reads one, and `drawing_check`, which says which of the part's sizes are dimensioned
//! once, which are missing, what is lost or off the sheet, and what has no tolerance. For an
//! assembly it says whether there is a parts list and a balloon for each of its items.
//!
//! "Sizes" are what the person asked for, as the document holds it: the part's named
//! parameters that are plain numbers (the guide tells the model to make one per size the
//! person gave) and its holes. A dimension covers a size when it reads the same number, so
//! the check is a test of numbers, not of intent: two equal sizes need two dimensions, and a
//! dimension that merely happens to read a size's number counts for it. A hole table covers
//! a hole whose diameter it lists, and a size it gives as a position.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collet_app_core::{Actor, Session, SheetDimension, hole_dims};
use collet_core::{DocId, Expr, Unit, ViewId};
use collet_doc::{Drawing, Part, Project, parameter_values};
use serde_json::{Value, json};

use crate::{Tool, ToolResult};

/// Told to a model that makes or reads a drawing. It is not in the system prompt, so that
/// work on a part pays nothing for it.
pub(crate) const GUIDE: &str = "\
How to make a drawing a shop can use. 1) `drawing_create` with the part, then `sheet_set` if \
the default sheet is too small or its scale too large. 2) `view_add_standard` for the front, \
top and right views (third angle), leaving room between them for dimensions; add an isometric \
with `view_add`, and a section view where a hole or a wall cannot be seen. Sheet positions are \
millimetres from the lower-left corner; the title block is in the lower right. 3) Call \
`drawing_check`: it lists every size the drawing must show. Give each exactly one dimension: \
`dimension_anchors` lists what a view offers, then `dimension_add` (a hole takes one \
hole_callout, which also covers its diameter and depth; do not dimension those again). Put \
dimension text outside the view, 10 mm or more apart. 4) Tolerances: the title block has the \
general ones; set `dimension_set` `tolerance` or `fit` only where a fit or a mate needs it, \
and say which you chose and why. Many holes can go in one table instead of callouts: \
`table_add` with `kind` hole. For an assembly there are no part sizes to give: add a parts \
list (`table_add` with `kind` bom on an assembly view) and one balloon per item \
(`balloon_suggest`, then `balloon_add_all`). A welded frame (structural members) takes a cut \
list (`table_add` with `kind` cut_list on a view of the part), with the same balloon tools. 5) Run `drawing_check` again until nothing is missing, lost \
or off the sheet, then tell the person what it still reports.";

/// The tool that checks a drawing.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "drawing_check".into(),
        description: "Checks a drawing against the part it shows: which sizes (named \
                      parameters and holes) are dimensioned once, missing or doubled, which \
                      dimensions are lost, which views or texts are off the sheet or overlap, \
                      what has no tolerance, and for an assembly whether there is a parts \
                      list with a balloon for each item. Read-only; call it before and after \
                      dimensioning."
            .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "drawing": {"type": "string", "description": "The drawing, by id or name, if there are several."},
            },
        }),
        mutating: false,
    }
}

/// The drawing named by `wanted` (id or name), else the project's only one.
pub(crate) fn drawing_of(session: &Session, wanted: Option<&str>) -> Result<Arc<Drawing>, String> {
    let project = &session.bus().working().project;
    let found: Vec<&Arc<Drawing>> = project
        .drawings()
        .filter(|d| wanted.is_none_or(|w| d.id.to_string() == w || d.name == w))
        .collect();
    match found.as_slice() {
        [only] => Ok(Arc::clone(only)),
        [] => Err("there is no such drawing".to_owned()),
        _ => Err("name the `drawing`; there is more than one".to_owned()),
    }
}

/// One thing a drawing has to show.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Size {
    /// A named parameter: a length in millimetres or an angle in degrees.
    Named {
        name: String,
        value: f64,
        angle: bool,
    },
    /// A hole feature, shown by a hole callout or a row of a hole table.
    Hole {
        id: String,
        name: String,
        /// Its diameter, to find it in a hole table.
        diameter: Option<f64>,
    },
}

/// Every string in a feature's definition that reads as an expression, with its names.
fn names_in(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            if let Ok(expr) = Expr::parse(text) {
                out.extend(expr.idents().into_iter().map(str::to_owned));
            }
        }
        Value::Array(items) => items.iter().for_each(|v| names_in(v, out)),
        Value::Object(map) => map.values().for_each(|v| names_in(v, out)),
        _ => {}
    }
}

/// The names a part's features use, with the names those are worked out from.
fn used_names(project: &Project, part: &Part, skip: &BTreeSet<String>) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    for feature in part.features.iter().filter(|f| !f.suppressed) {
        if skip.contains(&feature.id.to_string()) {
            continue;
        }
        names_in(
            &Value::Object(feature.definition.clone().into_iter().collect()),
            &mut used,
        );
    }
    loop {
        let more: Vec<String> = part
            .parameters
            .iter()
            .chain(&project.parameters)
            .filter(|p| used.contains(&p.name))
            .filter_map(|p| Expr::parse(&p.expr).ok())
            .flat_map(|e| {
                e.idents()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|n| !used.contains(n))
            .collect();
        if more.is_empty() {
            return used;
        }
        used.extend(more);
    }
}

/// The sizes of one part.
pub(crate) fn sizes(project: &Project, part: &Part) -> Vec<Size> {
    let holes: Vec<_> = part
        .features
        .iter()
        .filter(|f| !f.suppressed && f.feature_type.as_str() == "builtin/hole")
        .collect();
    // A parameter used only by holes is in their callouts.
    let hole_ids: BTreeSet<String> = holes.iter().map(|f| f.id.to_string()).collect();
    let used = used_names(project, part, &hole_ids);
    let values = parameter_values(project, Some(part));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let all = part
        .parameters
        .iter()
        .zip(&values.part)
        .chain(project.parameters.iter().zip(&values.project));
    for (parameter, value) in all {
        let plain = Expr::parse(&parameter.expr).is_ok_and(|e| e.idents().is_empty());
        if !plain || !used.contains(&parameter.name) || !seen.insert(parameter.name.clone()) {
            continue;
        }
        let Ok(quantity) = value else { continue };
        let (value, angle) = match (quantity.in_unit(Unit::Mm), quantity.in_unit(Unit::Deg)) {
            (Some(mm), _) => (mm, false),
            (None, Some(degrees)) => (degrees, true),
            // A count.
            (None, None) => continue,
        };
        out.push(Size::Named {
            name: parameter.name.clone(),
            value: value.abs(),
            angle,
        });
    }
    out.extend(holes.iter().map(|f| {
        let word = |key: &str, default: &'static str| {
            f.definition
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
        };
        let custom = || {
            Expr::parse(f.definition.get("diameter")?.as_str()?)
                .ok()?
                .eval(&values)
                .ok()?
                .in_unit(Unit::Mm)
        };
        Size::Hole {
            id: f.id.to_string(),
            name: f.name.clone(),
            diameter: hole_dims(
                word("kind", "simple"),
                word("size", "M6"),
                word("fit", "normal"),
            )
            .map(|d| d.diameter)
            .or_else(custom),
        }
    }));
    out
}

/// A dimension as the check sees it.
pub(crate) struct Read {
    pub kind: String,
    pub value: Option<f64>,
    pub reference: bool,
    pub anchors: Vec<String>,
}

/// The numbers a dimension of this kind shows: a diameter also shows a radius and the other
/// way round.
fn shows(read: &Read) -> Vec<f64> {
    let Some(value) = read.value else {
        return Vec::new();
    };
    match read.kind.as_str() {
        "diameter" => vec![value, value / 2.0],
        "radius" => vec![value, value * 2.0],
        "hole_callout" => Vec::new(),
        _ => vec![value],
    }
}

/// What the hole tables of a drawing say.
#[derive(Debug, Default)]
pub(crate) struct Tabled {
    /// The positions in them, millimetres.
    positions: Vec<f64>,
    /// The words of their size cells.
    sizes: Vec<String>,
}

/// How each size is covered: what is missing, and what is shown more often than there are
/// sizes of that number.
pub(crate) fn coverage(
    sizes: &[Size],
    reads: &[Read],
    tabled: &Tabled,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut shown, mut missing, mut doubled) = (Vec::new(), Vec::new(), Vec::new());
    let close = |a: f64, b: f64| (a - b).abs() < 1e-3;
    // Sizes of one number and kind are interchangeable, so they are counted together.
    let mut groups: Vec<(f64, bool, Vec<&str>)> = Vec::new();
    for size in sizes {
        if let Size::Named { name, value, angle } = size {
            match groups
                .iter_mut()
                .find(|g| g.1 == *angle && close(g.0, *value))
            {
                Some(group) => group.2.push(name),
                None => groups.push((*value, *angle, vec![name])),
            }
        }
    }
    let mut taken = vec![false; reads.len()];
    for (value, angle, names) in &groups {
        let covering: Vec<usize> = reads
            .iter()
            .enumerate()
            .filter(|(i, r)| {
                !taken[*i]
                    && !r.reference
                    && (r.kind == "angle") == *angle
                    && shows(r).iter().any(|v| close(*v, *value))
            })
            .map(|(i, _)| i)
            .collect();
        let unit = if *angle { "°" } else { " mm" };
        let what = |n: &[&str]| format!("{} ({}{unit})", n.join(", "), number(*value));
        for i in covering.iter().take(names.len()) {
            taken[*i] = true;
        }
        let in_tables = if *angle {
            0
        } else {
            tabled
                .positions
                .iter()
                .filter(|v| close(**v, *value))
                .count()
        };
        if covering.len() + in_tables < names.len() {
            missing.push(format!(
                "{}: {} dimension(s) for {} size(s)",
                what(names),
                covering.len() + in_tables,
                names.len()
            ));
        } else {
            shown.push(what(names));
            if covering.len() > names.len() {
                doubled.push(format!(
                    "{} is dimensioned {} times",
                    what(names),
                    covering.len()
                ));
            }
        }
    }
    for size in sizes {
        if let Size::Hole { id, name, diameter } = size {
            let callouts = reads
                .iter()
                .filter(|r| r.kind == "hole_callout" && r.anchors.iter().any(|a| a.contains(id)))
                .count();
            let listed = diameter.is_some_and(|d| {
                let word = format!("⌀{}", number(d));
                tabled
                    .sizes
                    .iter()
                    .any(|cell| cell.split_whitespace().any(|w| w == word))
            });
            match callouts {
                0 if listed => shown.push(format!("hole `{name}`")),
                0 => missing.push(format!("hole `{name}` has no hole callout")),
                1 => shown.push(format!("hole `{name}`")),
                n => doubled.push(format!("hole `{name}` is called out {n} times")),
            }
        }
    }
    (shown, missing, doubled)
}

fn number(v: f64) -> String {
    let text = format!("{v:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A box on the sheet: lower left, upper right.
pub(crate) type Area = [f64; 4];

fn overlaps(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn inside(area: &Area, width: f64, height: f64) -> bool {
    area[0] >= 0.0 && area[1] >= 0.0 && area[2] <= width && area[3] <= height
}

/// The box around what a view can be dimensioned by. A curve's own shape is not in it.
fn view_area(
    session: &mut Session,
    drawing: &DocId,
    view: &ViewId,
) -> Result<Option<Area>, String> {
    let mut area: Option<Area> = None;
    for target in session.view_targets(drawing, view)? {
        let r = target.radius.unwrap_or(0.0);
        for p in &target.points {
            let a = area.get_or_insert([p[0] - r, p[1] - r, p[0] + r, p[1] + r]);
            *a = [
                a[0].min(p[0] - r),
                a[1].min(p[1] - r),
                a[2].max(p[0] + r),
                a[3].max(p[1] + r),
            ];
        }
    }
    Ok(area)
}

/// What the tables and balloons of a drawing say now, as `table.list` gives it.
pub(crate) fn tables_of(session: &mut Session, drawing: &Drawing) -> Result<Value, String> {
    if drawing.tables.is_empty() && drawing.balloons.is_empty() {
        return Ok(json!({}));
    }
    session
        .run(Actor::Agent, "table.list", json!({"drawing": drawing.id}))
        .map_err(|e| e.to_string())
}

fn entries<'a>(read: &'a Value, key: &str) -> &'a [Value] {
    read[key].as_array().map_or(&[], Vec::as_slice)
}

fn pair(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0)]
}

/// What the hole tables list.
pub(crate) fn tabled(read: &Value) -> Tabled {
    let mut out = Tabled::default();
    for table in entries(read, "tables") {
        if table["kind"] != "hole" {
            continue;
        }
        for row in entries(table, "rows") {
            let cell = |i: usize| row[i].as_str().unwrap_or("");
            out.positions.extend(
                [cell(1), cell(2)]
                    .iter()
                    .filter_map(|c| c.parse::<f64>().ok())
                    .map(f64::abs),
            );
            out.sizes.push(cell(3).to_owned());
        }
    }
    out
}

/// The parts list items no balloon numbers. A balloon on `2.1` also numbers item 2.
fn unballooned(rows: &[(String, String)], balloons: &[&str]) -> Vec<String> {
    rows.iter()
        .filter(|(item, _)| {
            !balloons.iter().any(|b| {
                b.strip_prefix(item.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
        })
        .map(|(item, name)| format!("item {item} ({name}) has no balloon"))
        .collect()
}

/// What the parts list and balloons of an assembly drawing lack, and whatever any table or
/// balloon cannot say.
fn parts_list(read: &Value, assembly: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut lists = 0;
    for table in entries(read, "tables") {
        let kind = table["kind"].as_str().unwrap_or("");
        if let Some(problem) = table["problem"].as_str() {
            out.push(format!("a {kind} table: {problem}"));
        }
        if kind == "bom" && table["status"] == "shown" {
            lists += 1;
            for row in entries(table, "rows") {
                let text = |i: usize| row[i].as_str().unwrap_or("").to_owned();
                rows.push((text(0), text(1)));
            }
        }
    }
    let mut numbers = Vec::new();
    for balloon in entries(read, "balloons") {
        match balloon["item"].as_str() {
            Some(item) => numbers.push(item),
            None => out.push(format!(
                "a balloon shows `?`: {}",
                balloon["problem"].as_str().unwrap_or("")
            )),
        }
    }
    if assembly {
        if lists == 0 {
            out.push("an assembly drawing needs a parts list (`table_add`, `kind` bom)".to_owned());
        }
        rows.sort();
        rows.dedup();
        out.extend(unballooned(&rows, &numbers));
    }
    out
}

/// Views and tables off their sheet, on each other or on the title block, and text off the
/// sheet.
fn layout(
    session: &mut Session,
    drawing: &Drawing,
    reads: &[SheetDimension],
    tables: &Value,
) -> Vec<String> {
    let mut problems = Vec::new();
    for sheet in &drawing.sheets {
        let mut placed: Vec<(String, Area)> = Vec::new();
        for view in drawing.views.iter().filter(|v| v.sheet == sheet.id) {
            match view_area(session, &drawing.id, &view.id) {
                Ok(Some(area)) => placed.push((format!("view `{}`", view.name), area)),
                Ok(None) => problems.push(format!("view `{}` shows nothing", view.name)),
                Err(why) => problems.push(format!("view `{}` cannot be drawn: {why}", view.name)),
            }
        }
        for table in entries(tables, "tables") {
            if table["sheet"] != json!(sheet.id) {
                continue;
            }
            // `at` is its top left corner.
            let ([x, y], [w, h]) = (pair(&table["at"]), pair(&table["size"]));
            let kind = table["kind"].as_str().unwrap_or("");
            placed.push((format!("the {kind} table"), [x, y - h, x + w, y]));
        }
        for balloon in entries(tables, "balloons") {
            let view = drawing
                .views
                .iter()
                .find(|v| balloon["view"] == json!(v.id));
            let [x, y] = pair(&balloon["at"]);
            if view.is_some_and(|v| v.sheet == sheet.id)
                && !inside(&[x, y, x, y], sheet.width, sheet.height)
            {
                problems.push("a balloon is off the sheet".to_owned());
            }
        }
        let title = sheet.title_area();
        for (i, (name, area)) in placed.iter().enumerate() {
            if !inside(area, sheet.width, sheet.height) {
                problems.push(format!("{name} goes off the sheet"));
            }
            if title.is_some_and(|t| overlaps(area, &t)) {
                problems.push(format!("{name} is on the title block"));
            }
            for (other, b) in &placed[i + 1..] {
                if overlaps(area, b) {
                    problems.push(format!("{name} and {other} overlap"));
                }
            }
        }
        for d in reads {
            let on_sheet = drawing.view(&d.view).is_some_and(|v| v.sheet == sheet.id);
            let [x, y] = d.at;
            if on_sheet && !inside(&[x, y, x, y], sheet.width, sheet.height) {
                problems.push(format!("the {} dimension's text is off the sheet", d.kind));
            }
        }
    }
    problems
}

/// What says how close a size has to be, and does not.
fn tolerances(session: &mut Session, drawing: &Drawing) -> Vec<String> {
    let mut out = Vec::new();
    let texts = session
        .prepare_title_blocks(&drawing.id)
        .map(|job| job.unweighed());
    if let Ok(blocks) = texts {
        for sheet in &drawing.sheets {
            let general = blocks
                .sheets
                .iter()
                .find(|s| s.sheet == sheet.id)
                .is_some_and(|s| {
                    s.fields.iter().any(|(name, text)| {
                        name.starts_with("tolerance") && !text.trim().is_empty()
                    })
                });
            if !general {
                out.push(format!(
                    "sheet `{}` states no general tolerances in its title block",
                    sheet.name
                ));
            }
        }
    }
    let fits = drawing
        .dimensions
        .iter()
        .filter(|d| d.kind == "diameter" && !d.text.reference && d.text.tolerance.is_none())
        .count();
    if fits > 0 {
        out.push(format!(
            "{fits} diameter dimension(s) have no tolerance or fit; give one to any that a \
             shaft, pin or bearing goes into"
        ));
    }
    out
}

/// The `drawing_check` tool.
pub(crate) fn check(session: &mut Session, arguments: &Value) -> ToolResult {
    let drawing = match drawing_of(session, arguments["drawing"].as_str()) {
        Ok(drawing) => drawing,
        Err(why) => return ToolResult::error("not_found", why),
    };
    let read = match session.dimensions(&drawing.id) {
        Ok(read) => read,
        Err(why) => return ToolResult::error("refused", why),
    };
    let reads: Vec<Read> = read
        .iter()
        .map(|r| {
            let record = drawing.dimensions.iter().find(|d| d.id == r.id);
            Read {
                kind: r.kind.clone(),
                value: r.value,
                reference: record.is_some_and(|d| d.text.reference),
                anchors: record
                    .map(|d| d.anchors.iter().map(|a| a.anchor.clone()).collect())
                    .unwrap_or_default(),
            }
        })
        .collect();
    // The parts the views show, or the drawing's model while it has no views.
    let sources: Vec<_> = if drawing.views.is_empty() {
        drawing.model.iter().cloned().collect()
    } else {
        drawing.views.iter().map(|v| v.source.clone()).collect()
    };
    let mut parts: BTreeMap<String, Vec<Size>> = BTreeMap::new();
    let mut notes = Vec::new();
    let mut requirements = Vec::new();
    let mut assembly = false;
    for source in &sources {
        let shown = match session.sheet_part(source) {
            Ok(shown) => shown,
            Err(why) => {
                notes.push(why);
                continue;
            }
        };
        for (components, project, id) in &shown.parts {
            if !components.is_empty() {
                assembly = true;
                break;
            }
            let Some(part) = project.part(id) else {
                continue;
            };
            parts
                .entry(part.name.clone())
                .or_insert_with(|| sizes(project, part));
            requirements.extend(
                part.requirements
                    .iter()
                    .filter(|r| {
                        ["wall_above", "footprint_below", "height_below"].contains(&r.kind.as_str())
                    })
                    .map(|r| format!("{} ({} {} mm)", r.name, r.kind, number(r.limit))),
            );
        }
    }
    let all: Vec<Size> = parts.values().flatten().cloned().collect();
    let tables = match tables_of(session, &drawing) {
        Ok(tables) => tables,
        Err(why) => return ToolResult::error("refused", why),
    };
    let (shown, missing, doubled) = coverage(&all, &reads, &tabled(&tables));
    let parts_list = parts_list(&tables, assembly);
    if all.is_empty() && !assembly {
        notes.push(
            "the part has no named sizes or holes to check the dimensions against".to_owned(),
        );
    }
    requirements.sort();
    requirements.dedup();
    if !requirements.is_empty() {
        notes.push(format!(
            "limits to state in a note if the shop must check them: {}",
            requirements.join("; ")
        ));
    }
    if drawing.views.is_empty() {
        notes.push("the drawing has no views yet".to_owned());
    }
    let lost: Vec<String> = read
        .iter()
        .filter(|r| r.status != "shown")
        .map(|r| {
            format!(
                "a {} dimension is {}: {}",
                r.kind,
                r.status,
                r.problem.as_deref().unwrap_or("")
            )
        })
        .collect();
    let layout = layout(session, &drawing, &read, &tables);
    let tolerances = tolerances(session, &drawing);
    let complete = !drawing.views.is_empty()
        && missing.is_empty()
        && doubled.is_empty()
        && lost.is_empty()
        && layout.is_empty()
        && parts_list.is_empty();
    ToolResult::ok(json!({
        "drawing": drawing.name,
        "complete": complete,
        "dimensioned": shown,
        "missing": missing,
        "doubled": doubled,
        "lost": lost,
        "layout": layout,
        "parts_list": parts_list,
        "tolerances": tolerances,
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, value: f64) -> Size {
        Size::Named {
            name: name.to_owned(),
            value,
            angle: false,
        }
    }

    fn read(kind: &str, value: f64) -> Read {
        Read {
            kind: kind.to_owned(),
            value: Some(value),
            reference: false,
            anchors: Vec::new(),
        }
    }

    #[test]
    fn equal_sizes_need_one_dimension_each() {
        let sizes = [named("width", 20.0), named("depth", 20.0)];
        let (shown, missing, doubled) =
            coverage(&sizes, &[read("distance", 20.0)], &Tabled::default());
        assert!(shown.is_empty() && doubled.is_empty());
        assert_eq!(
            missing,
            ["width, depth (20 mm): 1 dimension(s) for 2 size(s)"]
        );
        let two = [read("distance", 20.0), read("horizontal", 20.0)];
        let (shown, missing, _) = coverage(&sizes, &two, &Tabled::default());
        assert_eq!(shown, ["width, depth (20 mm)"]);
        assert!(missing.is_empty());
    }

    #[test]
    fn a_diameter_shows_a_radius_and_extra_dimensions_are_said() {
        let sizes = [named("radius", 5.0)];
        let (shown, missing, _) = coverage(&sizes, &[read("diameter", 10.0)], &Tabled::default());
        assert_eq!((shown.len(), missing.len()), (1, 0));
        let (_, _, doubled) = coverage(
            &sizes,
            &[read("radius", 5.0), read("diameter", 10.0)],
            &Tabled::default(),
        );
        assert_eq!(doubled, ["radius (5 mm) is dimensioned 2 times"]);
        // A reference dimension is not one of them.
        let mut reference = read("diameter", 10.0);
        reference.reference = true;
        let (_, _, doubled) = coverage(
            &sizes,
            &[read("radius", 5.0), reference],
            &Tabled::default(),
        );
        assert!(doubled.is_empty());
    }

    #[test]
    fn an_angle_is_not_a_length_and_a_hole_wants_its_callout() {
        let sizes = [
            Size::Named {
                name: "tilt".to_owned(),
                value: 30.0,
                angle: true,
            },
            Size::Hole {
                id: "f_abc".to_owned(),
                name: "Hole1".to_owned(),
                diameter: Some(6.0),
            },
        ];
        let (_, missing, _) = coverage(&sizes, &[read("distance", 30.0)], &Tabled::default());
        assert_eq!(missing.len(), 2, "{missing:?}");
        let mut callout = read("hole_callout", 6.0);
        callout.anchors = vec!["centre (f_abc/side/p1)".to_owned()];
        let (shown, missing, _) =
            coverage(&sizes, &[read("angle", 30.0), callout], &Tabled::default());
        assert_eq!(shown.len(), 2);
        assert!(missing.is_empty());
    }

    #[test]
    fn a_hole_table_covers_its_holes_and_positions() {
        let sizes = [
            named("from_left", 20.0),
            Size::Hole {
                id: "f_abc".to_owned(),
                name: "Hole1".to_owned(),
                diameter: Some(6.6),
            },
        ];
        let table = json!({"tables": [{"kind": "hole", "status": "shown",
            "rows": [["A1", "20", "25", "⌀6.6 THRU"]]}]});
        let (shown, missing, _) = coverage(&sizes, &[], &tabled(&table));
        assert_eq!(shown.len(), 2, "{missing:?}");
        assert!(missing.is_empty());
    }

    #[test]
    fn a_balloon_on_a_sub_item_numbers_its_assembly() {
        let rows = [
            ("1".to_owned(), "A".to_owned()),
            ("2".to_owned(), "B".to_owned()),
        ];
        assert_eq!(
            unballooned(&rows, &["2.1", "10"]),
            ["item 1 (A) has no balloon"]
        );
    }
}
