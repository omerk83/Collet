//! What the texts of a sheet format say: `$` references filled in from the model and the
//! drawing.

use std::collections::BTreeMap;

use collet_core::SheetId;
use collet_doc::{Drawing, Sheet, Tolerances, drawing::formats};

/// What the model a title block reads says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelFacts {
    /// The part's or assembly's name.
    pub name: String,
    /// What the part is made of.
    pub material: Option<String>,
    /// The custom properties, expressions worked out.
    pub properties: BTreeMap<String, String>,
    /// The weight in grams, if it was asked for and could be worked out.
    pub mass: Option<f64>,
    /// Lengths are in inches, so the weight is given in pounds.
    pub inch: bool,
}

/// Whether any text of `sheet` asks for the weight, which takes building the model.
pub fn wants_mass(sheet: &Sheet) -> bool {
    sheet
        .sheet_format
        .texts
        .iter()
        .any(|t| t.text.contains("$MASS"))
}

/// `name` as two people would type the same one: `Part Number`, `PartNumber`, `part_number`.
fn loose(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn property<'a>(properties: impl Iterator<Item = (&'a str, &'a str)>, name: &str) -> String {
    let all: Vec<(&str, &str)> = properties.collect();
    all.iter()
        .find(|(n, _)| *n == name)
        .or_else(|| all.iter().find(|(n, _)| loose(n) == loose(name)))
        .map_or_else(String::new, |(_, v)| (*v).to_owned())
}

fn weight(model: &ModelFacts) -> String {
    let Some(grams) = model.mass else {
        return String::new();
    };
    if model.inch {
        format!("{:.3} lb", grams / 453.592_37)
    } else if grams >= 1000.0 {
        format!("{:.3} kg", grams / 1000.0)
    } else {
        format!("{grams:.1} g")
    }
}

/// The latest revision in `sheet`'s revision table, else in that of the first sheet that
/// has one: the last row with a letter.
fn revision<'a>(drawing: &'a Drawing, sheet: &Sheet) -> Option<&'a str> {
    let latest = |id: &SheetId| {
        drawing
            .annotations
            .iter()
            .filter(|a| a.sheet == *id && a.kind == "revisions")
            .flat_map(|a| a.revisions.iter())
            .map(|r| r.rev.as_str())
            .rfind(|rev| !rev.trim().is_empty())
    };
    latest(&sheet.id).or_else(|| drawing.sheets.iter().find_map(|s| latest(&s.id)))
}

/// `text` of `sheet` with every `$` reference filled in. A property that is not there is
/// left blank, as SolidWorks does; a `$` that starts no reference stays as it is.
pub fn fill(text: &str, drawing: &Drawing, sheet: &Sheet, model: Option<&ModelFacts>) -> String {
    let number = drawing
        .sheets
        .iter()
        .position(|s| s.id == sheet.id)
        .map_or(1, |i| i + 1);
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = |start: &str| {
            let after = rest.strip_prefix(start)?;
            let end = after.find('"')?;
            Some((&after[..end], start.len() + end + 1))
        };
        if let Some((name, used)) = named("$PRPSHEET:\"") {
            // The revision table says the revision, as in SolidWorks; without one, the
            // model's property does.
            let table = (loose(name) == "revision")
                .then(|| revision(drawing, sheet))
                .flatten();
            if let Some(rev) = table {
                out.push_str(rev);
            } else if let Some(model) = model {
                let properties = model.properties.iter();
                out.push_str(&property(
                    properties.map(|(k, v)| (k.as_str(), v.as_str())),
                    name,
                ));
            }
            rest = &rest[used..];
        } else if let Some((name, used)) = named("$PRP:\"") {
            let properties = drawing.properties.iter();
            let mut value = property(
                properties.map(|p| (p.name.as_str(), p.value.as_str())),
                name,
            );
            // What was typed for the drawing stands.
            if value.is_empty() && loose(name) == "revision" {
                value = revision(drawing, sheet).unwrap_or_default().to_owned();
            }
            out.push_str(&value);
            rest = &rest[used..];
        } else {
            // `$SHEETS` before `$SHEET`, which starts it.
            let words: [Word; 13] = [
                ("$UNITS", |w| {
                    if w.inch() { "INCHES" } else { "MILLIMETERS" }.to_owned()
                }),
                ("$TOLANGLE", |w| {
                    format!("\u{b1}{}\u{b0}", w.tolerances().angle)
                }),
                ("$TOL1", |w| w.tolerance(0)),
                ("$TOL2", |w| w.tolerance(1)),
                ("$TOL3", |w| w.tolerance(2)),
                ("$MATERIAL", |w| {
                    w.model.and_then(|m| m.material.clone()).unwrap_or_default()
                }),
                ("$MASS", |w| w.model.map(weight).unwrap_or_default()),
                ("$NAME", |w| {
                    w.model.map(|m| m.name.clone()).unwrap_or_default()
                }),
                ("$SCALE", |w| w.sheet.scale.to_string()),
                ("$SIZE", |w| {
                    formats::paper_named(&w.sheet.paper)
                        .map_or_else(|| "CUSTOM".to_owned(), |p| p.label.to_owned())
                }),
                ("$SHEETS", |w| w.drawing.sheets.len().to_string()),
                ("$SHEET", |w| w.number.to_string()),
                ("$PROJECTION", |w| {
                    let angle = if w.drawing.projection_on(&w.sheet.id) == "first_angle" {
                        "FIRST ANGLE"
                    } else {
                        "THIRD ANGLE"
                    };
                    angle.to_owned()
                }),
            ];
            let words_of = Words {
                drawing,
                sheet,
                model,
                number,
            };
            match words.iter().find(|(word, _)| rest.starts_with(word)) {
                Some((word, value)) => {
                    out.push_str(&value(&words_of));
                    rest = &rest[word.len()..];
                }
                None => {
                    out.push('$');
                    rest = &rest[1..];
                }
            }
        }
    }
    out.push_str(rest);
    out
}

/// A `$` word and what it stands for.
type Word = (&'static str, fn(&Words) -> String);

struct Words<'a> {
    drawing: &'a Drawing,
    sheet: &'a Sheet,
    model: Option<&'a ModelFacts>,
    number: usize,
}

impl Words<'_> {
    fn inch(&self) -> bool {
        self.model.is_some_and(|m| m.inch)
    }

    fn tolerances(&self) -> Tolerances {
        self.drawing.tolerances.unwrap_or_default()
    }

    /// The general tolerance of the sizes with `at + 1` decimals: `X.X ±0.2` in
    /// millimetres, `.XX ±.01` in inches.
    fn tolerance(&self, at: usize) -> String {
        let t = self.tolerances();
        if self.inch() {
            let by = t.inch[at].to_string();
            let by = by.strip_prefix('0').unwrap_or(&by);
            format!(".{} \u{b1}{by}", "X".repeat(at + 1))
        } else {
            let places = ["X", "X.X", "X.XX"][at];
            format!("{places} \u{b1}{}", t.mm[at])
        }
    }
}
