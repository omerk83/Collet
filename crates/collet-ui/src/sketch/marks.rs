//! Relation marks in the canvas (R4-3): which ones are shown, where, which one is under the
//! pointer, the menu of a mark, and the left pane's part for a selected relation.
//!
//! A mark is shown beside what its relation ties when that is hovered or selected, when the
//! relation itself is selected, or for every relation while "Show Relations" is on. The
//! coincident marks, which every corner would carry, are small and show only at their point.

use eframe::egui;
use glam::DVec2;

use super::draw::lit;
use super::geometry::Shape;
use super::{Contents, Editor, relations};
use crate::Model;

/// A relation mark, as laid out in the view.
#[derive(Debug, Clone)]
pub struct Mark {
    /// Where it is on screen.
    pub rect: egui::Rect,
    /// The relation's key (`horizontal`, `coincident`, ...).
    pub rule: String,
    /// The relation's id.
    pub id: String,
}

/// What decides which marks show.
pub struct Show<'a> {
    /// "Show Relations" is on.
    pub all: bool,
    /// The selected relation.
    pub relation: Option<&'a str>,
    /// The selected references.
    pub selected: &'a [String],
    /// The reference under the pointer, or the last one while the pointer is on its marks.
    pub hovered: Option<&'a str>,
}

/// What a mark's menu chose.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// Delete the relation.
    Delete(String),
    /// Select the entities the relation ties.
    Select(String),
}

fn entity_of(reference: &str) -> &str {
    reference.split_once('.').map_or(reference, |(e, _)| e)
}

fn is_coincident(rule: &str) -> bool {
    matches!(rule, "coincident" | "on")
}

impl Show<'_> {
    fn lit_ref(&self, reference: &str) -> bool {
        self.hovered == Some(reference) || self.selected.iter().any(|s| s == reference)
    }

    fn lit_entity(&self, reference: &str) -> bool {
        let entity = entity_of(reference);
        self.hovered.is_some_and(|h| entity_of(h) == entity)
            || self.selected.iter().any(|s| entity_of(s) == entity)
    }
}

/// The marks to show, laid out on screen. `px` is the size of a pixel in sketch units.
pub fn layout(
    contents: &Contents,
    shapes: &[Shape],
    show: &Show<'_>,
    px: f64,
    to_screen: &dyn Fn(DVec2) -> egui::Pos2,
) -> Vec<Mark> {
    let mut marks = Vec::new();
    let mut stacked: Vec<(egui::Pos2, usize)> = Vec::new();
    for item in contents.relations() {
        let (Some(rule), Some(id)) = (relations::rule(item), item["id"].as_str()) else {
            continue;
        };
        let chosen = show.all || show.relation == Some(id);
        let refs = relations::references(item);
        // Where a relation is marked: a midpoint and a symmetric relation at their points
        // only, a point lying on a curve at the point.
        let marked: Vec<&String> = match rule {
            "midpoint" => refs.iter().take(1).collect(),
            "symmetric" => refs.iter().take(2).collect(),
            "on" => refs.iter().take(1).collect(),
            _ => refs.iter().collect(),
        };
        for reference in marked {
            let small = is_coincident(rule);
            let visible = chosen
                || if small {
                    show.lit_ref(reference)
                } else {
                    show.lit_entity(reference)
                };
            if !visible {
                continue;
            }
            let Some((at, out)) = relations::mark_place(shapes, reference) else {
                continue;
            };
            let base = to_screen(at);
            let outward = to_screen(at + out * px) - base;
            let outward = if outward.length() > 0.0 {
                outward.normalized()
            } else {
                egui::vec2(0.0, -1.0)
            };
            // A second mark on the same spot goes beside the first.
            let count = match stacked.iter_mut().find(|(p, _)| (*p - base).length() < 1.0) {
                Some((_, n)) => {
                    *n += 1;
                    *n - 1
                }
                None => {
                    stacked.push((base, 1));
                    0
                }
            };
            let side = egui::vec2(-outward.y, outward.x);
            let (distance, size) = if small { (10.0, 9.0) } else { (14.0, 13.0) };
            let centre = base + outward * distance + side * (count as f32 * 15.0);
            marks.push(Mark {
                rect: egui::Rect::from_center_size(centre, egui::Vec2::splat(size)),
                rule: rule.to_owned(),
                id: id.to_owned(),
            });
        }
    }
    marks
}

/// The relation whose mark is at `pos`, the one drawn last if several overlap.
pub fn hit(marks: &[Mark], pos: egui::Pos2) -> Option<String> {
    marks
        .iter()
        .rev()
        .find(|m| m.rect.expand(2.0).contains(pos))
        .map(|m| m.id.clone())
}

/// Takes the marks of this frame and says which one the pointer is on. While it is on one,
/// the thing hovered before stays hovered, so that its marks do not vanish under the pointer.
pub fn under(
    editor: &mut Editor,
    marks: &[Mark],
    pointer: Option<egui::Pos2>,
    hovered: Option<&str>,
) -> Option<String> {
    let found = pointer.and_then(|p| hit(marks, p));
    if found.is_none() {
        editor.mark_keep = hovered.map(str::to_owned);
    }
    editor.marks = marks.iter().map(|m| (m.rect, m.id.clone())).collect();
    found
}

/// Draws the marks; the selected relation's and the one under the pointer in the selection
/// colour.
pub fn draw(
    painter: &egui::Painter,
    marks: &[Mark],
    chosen: Option<&str>,
    under: Option<&str>,
    dark: bool,
) {
    let normal = if dark {
        egui::Color32::from_rgb(120, 200, 140)
    } else {
        egui::Color32::from_rgb(20, 120, 50)
    };
    for mark in marks {
        let on = chosen == Some(mark.id.as_str()) || under == Some(mark.id.as_str());
        let colour = if on { lit(dark) } else { normal };
        relations::glyph(painter, mark.rect, &mark.rule, colour);
    }
}

/// The references the relation `id` ties, as stored.
pub fn tied(contents: &Contents, id: &str) -> Vec<String> {
    contents
        .relations()
        .iter()
        .find(|c| c["id"] == id)
        .map(relations::references)
        .unwrap_or_default()
}

/// True if `id` is the id of a stored relation (not a dimension).
pub fn is_relation(contents: &Contents, id: &str) -> bool {
    contents.relations().iter().any(|c| c["id"] == id)
}

/// The menu of a mark, open where it was right-clicked. Returns what was chosen; closes
/// after a choice, a click elsewhere or Escape.
pub fn menu(ui: &mut egui::Ui, editor: &mut Editor) -> Option<Choice> {
    let (id, pos) = editor.mark_menu.clone()?;
    let mut choice = None;
    let area = egui::Area::new(egui::Id::unique("relation mark menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                if ui.button("Delete").clicked() {
                    choice = Some(Choice::Delete(id.clone()));
                }
                if ui.button("Select entities").clicked() {
                    choice = Some(Choice::Select(id.clone()));
                }
            });
        });
    let outside = ui.input(|i| i.pointer.any_pressed())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !area.response.rect.contains(p));
    if choice.is_some() || outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        editor.mark_menu = None;
    }
    choice
}

/// The left pane's part for the selected relation: what it is, what it ties, Delete.
pub fn panel(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, id: &str) {
    let Some(item) = contents.relations().iter().find(|c| c["id"] == id) else {
        return;
    };
    let name = relations::rule(item).map_or("Relation", relations::name);
    ui.add_space(6.0);
    ui.strong("Selected Relation");
    ui.label(name);
    ui.add_space(4.0);
    ui.strong("Ties");
    for reference in relations::references(item) {
        ui.label(super::describe(contents, &reference));
    }
    ui.add_space(4.0);
    if ui
        .button("Delete")
        .on_hover_text("Deletes this relation")
        .clicked()
    {
        model.remove_item(id);
    }
}

/// What the entities of a relation are as a selection: its references.
pub fn select_entities(editor: &mut Editor, references: Vec<String>) {
    editor.relation = None;
    editor.selected = references;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::geometry::Geom;
    use serde_json::json;

    fn contents() -> Contents {
        let shape = |id: &str, geom| Shape {
            id: id.to_owned(),
            geom,
            construction: false,
            reference: false,
            follows: None,
        };
        Contents {
            lost: Vec::new(),
            shapes: vec![
                shape("e_a", Geom::Line(DVec2::ZERO, DVec2::new(10.0, 0.0))),
                shape(
                    "e_b",
                    Geom::Line(DVec2::new(10.0, 0.0), DVec2::new(10.0, 8.0)),
                ),
            ],
            plane: None,
            definition: crate::sketch::Definition::Under(1),
            free: Vec::new(),
            message: None,
            entities: json!([]),
            constraints: json!([
                {"id": "c_1", "horizontal": ["e_a"]},
                {"id": "c_2", "coincident": ["e_a.end", "e_b.start"]},
            ]),
            dimensions: json!([]),
        }
    }

    fn place(p: DVec2) -> egui::Pos2 {
        egui::pos2(p.x as f32, p.y as f32)
    }

    fn shown(show: &Show<'_>) -> Vec<String> {
        let c = contents();
        layout(&c, &c.shapes, show, 1.0, &place)
            .into_iter()
            .map(|m| m.id)
            .collect()
    }

    #[test]
    fn marks_show_for_what_is_hovered_selected_or_everything() {
        let none = Show {
            all: false,
            relation: None,
            selected: &[],
            hovered: None,
        };
        assert!(shown(&none).is_empty());
        let hover = |h| Show {
            hovered: Some(h),
            ..Show {
                all: false,
                relation: None,
                selected: &[],
                hovered: None,
            }
        };
        // A line shows its Horizontal; a corner shows its coincident mark.
        assert_eq!(shown(&hover("e_a")), ["c_1"]);
        assert_eq!(shown(&hover("e_a.end")), ["c_1", "c_2"]);
        assert_eq!(shown(&hover("e_b.start")), ["c_2"]);
        assert!(shown(&hover("e_b")).is_empty());
        let selected = ["e_a.start".to_owned()];
        let with_selection = Show {
            selected: &selected,
            ..none
        };
        assert_eq!(shown(&with_selection), ["c_1"]);
        let chosen = Show {
            relation: Some("c_2"),
            ..with_selection
        };
        assert_eq!(shown(&chosen), ["c_1", "c_2", "c_2"]);
        let all = Show {
            all: true,
            ..chosen
        };
        assert_eq!(shown(&all).len(), 3);
    }

    #[test]
    fn what_a_relation_ties_is_its_references() {
        assert_eq!(tied(&contents(), "c_2"), ["e_a.end", "e_b.start"]);
        assert!(is_relation(&contents(), "c_1"));
        assert!(!is_relation(&contents(), "c_9"));
    }
}
