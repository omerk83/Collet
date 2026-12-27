//! Notes, datums, feature control frames, surface finishes, welds and the revision table
//! (ADR-0065): what a click adds, the box they are picked by, and their properties.

use collet_app_core::Drawing;
use collet_core::AnnotationId;
use eframe::egui;
use serde_json::{Value, json};

use super::Picked;
use super::tree::{choice, line, lines};
use crate::Model;

/// What `annotation.add` says for a new one of `kind`, before where it goes.
pub(super) fn new_of(kind: &str, drawing: &Drawing) -> Value {
    match kind {
        "datum" => {
            // The next free letter; I, O and Q are not used (ASME Y14.5).
            let free = "ABCDEFGHJKLMNPRSTUVWXYZ".chars().find(|c| {
                !drawing
                    .annotations
                    .iter()
                    .any(|a| a.kind == "datum" && a.text == [c.to_string()])
            });
            json!({"kind": kind, "text": [free.unwrap_or('A').to_string()]})
        }
        "frame" => json!({"kind": kind,
                          "frames": [{"symbol": "flatness", "tolerance": "0.1"}]}),
        "finish" => json!({"kind": kind, "finish": {"roughness": "Ra 3.2"}}),
        "weld" => json!({"kind": kind, "weld": {"kind": "fillet"}}),
        _ => json!({"kind": "note", "text": ["Note"]}),
    }
}

/// True if the kind has to point at something.
pub(super) fn needs_anchor(kind: &str) -> bool {
    matches!(kind, "datum" | "weld")
}

impl Model {
    /// The revision table of the sheet shown is picked, or added with its first row.
    pub(crate) fn revision_table(&mut self) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let Some(state) = &mut self.drawing else {
            return;
        };
        let found = drawing
            .annotations
            .iter()
            .find(|a| a.kind == "revisions" && a.sheet == state.sheet);
        if let Some(found) = found {
            state.picked = Picked::Annotation(found.id.clone());
            return;
        }
        state.picks_new(&drawing);
        let params = json!({"sheet": state.sheet, "kind": "revisions",
                            "revisions": [{"rev": "A"}]});
        self.drawing_command("annotation.add", params);
    }

    /// Picks the annotation just added, so that what it says can be typed.
    pub(crate) fn follow_annotations(&mut self) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let Some(state) = &mut self.drawing else {
            return;
        };
        // A click on the sheet leaves a note's text before its box says so: take it here.
        let mut left = Vec::new();
        for a in drawing.annotations.iter().filter(|a| a.kind == "note") {
            if state.picked != Picked::Annotation(a.id.clone())
                && let Some(typed) = state.typing.take(&format!("{} text", a.id))
                && typed != a.text.join("\n")
            {
                let lines: Vec<&str> = typed.lines().collect();
                left.push(json!({"annotation": a.id, "text": lines}));
            }
        }
        for params in left {
            self.drawing_command("annotation.set", params);
        }
        let Some(state) = &mut self.drawing else {
            return;
        };
        let Some(had) = &state.annotations_had else {
            return;
        };
        if let Some(new) = drawing.annotations.iter().find(|a| !had.contains(&a.id)) {
            state.picked = Picked::Annotation(new.id.clone());
            // A new note is typed over at once, as in SolidWorks.
            state.focus_note = (new.kind == "note").then(|| new.id.clone());
            state.annotations_had = None;
        }
    }
}

/// The properties of the annotation picked.
pub(super) fn details(ui: &mut egui::Ui, model: &mut Model, drawing: &Drawing, id: &AnnotationId) {
    let Some(found) = drawing.annotations.iter().find(|a| &a.id == id) else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    let problem = state
        .dimensions
        .annotation(id)
        .and_then(|a| a.problem.clone());
    let focus = state.focus_note.as_ref() == Some(id);
    if focus {
        state.focus_note = None;
    }
    let typing = &mut state.typing;
    let mut asked: Option<(&str, Value)> = None;
    ui.strong(match found.kind.as_str() {
        "note" => "Note properties",
        "datum" => "Datum properties",
        "frame" => "Geometric tolerance properties",
        "finish" => "Surface finish properties",
        "weld" => "Weld properties",
        "revisions" => "Revision table",
        _ => "Annotation properties",
    });
    if let Some(why) = problem {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    let key = |part: &str| format!("{id} {part}");
    match found.kind.as_str() {
        "note" => {
            let now = found.text.join("\n");
            if let Some(typed) = lines(ui, typing, key("text"), "Text", &now, focus) {
                let all: Vec<&str> = typed.lines().collect();
                asked = Some(("text", json!(all)));
            }
        }
        "datum" => {
            let now = found.text.join("");
            if let Some(typed) = line(ui, typing, key("letter"), "Letter", &now) {
                asked = Some(("text", json!([typed.trim()])));
            }
        }
        "frame" => {
            let mut rows = json!(found.frames);
            let mut changed = false;
            for (i, frame) in found.frames.iter().enumerate() {
                ui.push_id(i, |ui| {
                    let symbols = [
                        ("straightness", "Straightness"),
                        ("flatness", "Flatness"),
                        ("circularity", "Circularity"),
                        ("cylindricity", "Cylindricity"),
                        ("profile_line", "Profile of a line"),
                        ("profile_surface", "Profile of a surface"),
                        ("angularity", "Angularity"),
                        ("perpendicularity", "Perpendicularity"),
                        ("parallelism", "Parallelism"),
                        ("position", "Position"),
                        ("circular_runout", "Circular runout"),
                        ("total_runout", "Total runout"),
                    ];
                    if let Some(next) = choice(ui, "Symbol", &frame.symbol, &symbols) {
                        // What the new symbol needs of datums, so that it is taken.
                        let form = ["straightness", "flatness", "circularity", "cylindricity"];
                        let needs = [
                            "angularity",
                            "perpendicularity",
                            "parallelism",
                            "circular_runout",
                            "total_runout",
                        ];
                        if form.contains(&next.as_str()) {
                            rows[i]["datums"] = json!([]);
                        } else if needs.contains(&next.as_str()) && frame.datums.is_empty() {
                            rows[i]["datums"] = json!(["A"]);
                        }
                        rows[i]["symbol"] = json!(next);
                        changed = true;
                    }
                    let tolerance = key(&format!("tolerance {i}"));
                    if let Some(typed) = line(ui, typing, tolerance, "Tolerance", &frame.tolerance)
                    {
                        rows[i]["tolerance"] = json!(typed.trim());
                        changed = true;
                    }
                    let mut round = frame.diameter;
                    if ui.checkbox(&mut round, "Diameter zone").changed() {
                        rows[i]["diameter"] = json!(round);
                        changed = true;
                    }
                    let modifiers = [("", "None"), ("M", "Maximum (M)"), ("L", "Least (L)")];
                    if let Some(next) = choice(ui, "Modifier", &frame.modifier, &modifiers) {
                        rows[i]["modifier"] = json!(next);
                        changed = true;
                    }
                    let datums = frame.datums.join(" ");
                    let label = "Datums, in order (such as A B)";
                    if let Some(typed) =
                        line(ui, typing, key(&format!("datums {i}")), label, &datums)
                    {
                        let letters: Vec<&str> =
                            typed.split([' ', ',']).filter(|l| !l.is_empty()).collect();
                        rows[i]["datums"] = json!(letters);
                        changed = true;
                    }
                });
                ui.separator();
            }
            if let Some(all) = rows.as_array_mut() {
                if all.len() < 4 && ui.button("Add row").clicked() {
                    all.push(json!({"symbol": "flatness", "tolerance": "0.1"}));
                    changed = true;
                }
                if all.len() > 1 && ui.button("Remove last row").clicked() {
                    all.pop();
                    changed = true;
                }
            }
            if changed {
                asked = Some(("frames", rows));
            }
        }
        "finish" => {
            let mut finish = json!(found.finish);
            let (removal, roughness) = found
                .finish
                .as_ref()
                .map_or(("", ""), |f| (&f.removal, &f.roughness));
            let kinds = [
                ("any", "Any process"),
                ("machined", "Machining required"),
                ("none", "Machining prohibited"),
            ];
            let now = if removal.is_empty() { "any" } else { removal };
            if let Some(next) = choice(ui, "Removal", now, &kinds) {
                finish["removal"] = json!(next);
                asked = Some(("finish", finish.clone()));
            }
            if let Some(typed) = line(ui, typing, key("roughness"), "Roughness", roughness) {
                finish["roughness"] = json!(typed);
                asked = Some(("finish", finish));
            }
        }
        "weld" => {
            let Some(weld) = &found.weld else {
                return;
            };
            let mut next = json!(weld);
            let mut changed = false;
            let kinds = [
                ("fillet", "Fillet"),
                ("v", "V groove"),
                ("bevel", "Bevel"),
                ("square", "Square"),
                ("plug", "Plug"),
            ];
            if let Some(kind) = choice(ui, "Weld", &weld.kind, &kinds) {
                next["kind"] = json!(kind);
                changed = true;
            }
            let sides = [
                ("arrow", "Arrow side"),
                ("other", "Other side"),
                ("both", "Both sides"),
            ];
            let side = if weld.side.is_empty() {
                "arrow"
            } else {
                &weld.side
            };
            if let Some(side) = choice(ui, "Side", side, &sides) {
                next["side"] = json!(side);
                changed = true;
            }
            for (part, label, now) in [
                ("size", "Size", &weld.size),
                ("length", "Length", &weld.length),
            ] {
                if let Some(typed) = line(ui, typing, key(part), label, now) {
                    next[part] = json!(typed);
                    changed = true;
                }
            }
            for (part, label, now) in [
                ("all_around", "All around", weld.all_around),
                ("field", "Field weld", weld.field),
            ] {
                let mut on = now;
                if ui.checkbox(&mut on, label).changed() {
                    next[part] = json!(on);
                    changed = true;
                }
            }
            let tail = found.text.join(" ");
            if let Some(typed) = line(ui, typing, key("tail"), "Tail", &tail) {
                let lines = if typed.is_empty() {
                    Vec::new()
                } else {
                    vec![typed]
                };
                asked = Some(("text", json!(lines)));
            }
            if changed {
                asked = Some(("weld", next));
            }
        }
        "revisions" => {
            let mut rows = json!(found.revisions);
            let mut changed = false;
            let mut removed = None;
            for (i, row) in found.revisions.iter().enumerate() {
                for (part, label, now) in [
                    ("rev", "Revision", &row.rev),
                    ("description", "Description", &row.description),
                    ("date", "Date", &row.date),
                    ("approved", "Approved", &row.approved),
                ] {
                    let label = format!("{label} {}", i + 1);
                    if let Some(typed) = line(ui, typing, key(&format!("{part} {i}")), &label, now)
                    {
                        rows[i][part] = json!(typed);
                        changed = true;
                    }
                }
                if found.revisions.len() > 1
                    && ui.button(format!("Remove revision {}", i + 1)).clicked()
                {
                    removed = Some(i);
                }
                ui.separator();
            }
            if let (Some(i), Some(all)) = (removed, rows.as_array_mut()) {
                all.remove(i);
                changed = true;
            }
            if let Some(all) = rows.as_array_mut()
                && ui.button("Add revision").clicked()
            {
                // The letter after the last one.
                let last = found.revisions.last().and_then(|r| r.rev.chars().next());
                let next = last
                    .filter(|c| c.is_ascii_uppercase() && *c < 'Z')
                    .map_or('A', |c| char::from(c as u8 + 1));
                all.push(json!({"rev": next.to_string()}));
                changed = true;
            }
            if changed {
                asked = Some(("revisions", rows));
            }
        }
        _ => {}
    }
    ui.separator();
    if ui.button("Delete annotation").clicked() {
        model.drawing_command("annotation.delete", json!({"annotation": id}));
    } else if let Some((part, value)) = asked {
        let mut params = json!({"annotation": id});
        params[part] = value;
        model.drawing_command("annotation.set", params);
    }
}
