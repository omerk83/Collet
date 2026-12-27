//! The designer's summary card (block 5, R11-5): when the agent's change waits for Accept or
//! Reject, the requirements of the part with the measured numbers, so the person decides on
//! what the designer proved. The numbers come from the same report as Tools > Requirements
//! (ADR-0031); the Accept and Reject buttons stay where they are.

use collet_core::shown::Shown;
use eframe::egui;
use serde_json::Value;

use crate::Model;
use crate::evaluate;

/// One requirement as the card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// What a person calls it.
    pub name: String,
    /// Whether the rebuilt part meets it.
    pub met: bool,
    /// The measured number, with the unit.
    pub text: String,
}

/// The card's content: the lines and the one-sentence verdict above them.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// "All 3 requirements met" or "1 of 3 requirements met".
    pub verdict: String,
    /// One line per requirement, in the order the part lists them.
    pub lines: Vec<Line>,
}

/// Reads the card from a report (`Model::display.report`). `None` when the part has no
/// requirements, so the card is not shown.
pub fn card(report: &Value, shown: Shown) -> Option<Card> {
    let parts = report["parts"].as_array()?;
    let with: Vec<&Value> = parts
        .iter()
        .filter(|p| p["requirements"].as_array().is_some_and(|r| !r.is_empty()))
        .collect();
    if with.is_empty() {
        return None;
    }
    // Several parts with requirements: each line says which part it is about.
    let lines: Vec<Line> = with
        .iter()
        .flat_map(|part| {
            let part_name = part["name"].as_str().unwrap_or("").to_owned();
            let several = with.len() > 1;
            part["requirements"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |row| {
                    let kind = row["kind"].as_str().unwrap_or("");
                    let limit = row["limit"].as_f64().unwrap_or(f64::NAN);
                    let (measured, limit, unit) =
                        evaluate::amounts(kind, row["measured"].as_f64(), limit, shown);
                    // A print time before any estimate has no number.
                    let measured = measured.unwrap_or_else(|| match row["passed"] == true {
                        true => "no place it applies".to_owned(),
                        false => "not measured".to_owned(),
                    });
                    let name = row["name"].as_str().unwrap_or("");
                    Line {
                        name: if several {
                            format!("{part_name}: {name}")
                        } else {
                            name.to_owned()
                        },
                        met: row["passed"].as_bool().unwrap_or(false),
                        text: format!("{measured} against {limit} {unit}")
                            .trim_end()
                            .to_owned(),
                    }
                })
        })
        .collect();
    let total = lines.len();
    let met = lines.iter().filter(|l| l.met).count();
    let verdict = if met == total {
        format!("All {total} requirements met")
    } else {
        format!("{met} of {total} requirements met")
    };
    Some(Card { verdict, lines })
}

/// Draws the card above the conversation, when the part has requirements.
pub(super) fn show(ui: &mut egui::Ui, model: &Model) {
    let Some(card) = model
        .display
        .as_ref()
        .and_then(|d| card(&d.report, Shown(model.length_unit())))
    else {
        return;
    };
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(&card.verdict);
        for line in &card.lines {
            let (colour, word) = if line.met {
                (egui::Color32::from_rgb(40, 150, 70), "Met")
            } else {
                (egui::Color32::from_rgb(210, 60, 50), "Not met")
            };
            ui.colored_label(colour, format!("{word}: {} - {}", line.name, line.text));
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn report(rows: Value) -> Value {
        json!({"parts": [{"requirements": rows}]})
    }

    #[test]
    fn no_requirements_no_card() {
        assert_eq!(card(&report(json!([])), Shown(collet_core::Unit::Mm)), None);
        assert_eq!(
            card(&json!({"parts": []}), Shown(collet_core::Unit::Mm)),
            None
        );
    }

    #[test]
    fn all_met_says_so_with_the_numbers() {
        let rows = json!([
            {"name": "Light", "kind": "mass_below", "limit": 50.0, "measured": 12.5, "passed": true},
            {"name": "One piece", "kind": "body_count", "limit": 1.0, "measured": 1.0, "passed": true},
        ]);
        let c = card(&report(rows), Shown(collet_core::Unit::Mm)).expect("card");
        assert_eq!(c.verdict, "All 2 requirements met");
        assert!(c.lines[0].met);
        assert_eq!(c.lines[0].text, "12.500 against 50 g");
        assert_eq!(c.lines[1].text, "1.000 against 1");
    }

    #[test]
    fn a_missed_one_is_counted_and_named() {
        let rows = json!([
            {"name": "Wall", "kind": "volume_above", "limit": 900.0, "measured": 400.0, "passed": false},
            {"name": "Light", "kind": "mass_below", "limit": 50.0, "measured": 12.5, "passed": true},
            {"name": "Hole", "kind": "volume_below", "limit": 9.0, "measured": 3.0, "passed": false},
        ]);
        let c = card(&report(rows), Shown(collet_core::Unit::Mm)).expect("card");
        assert_eq!(c.verdict, "1 of 3 requirements met");
        assert_eq!(c.lines.iter().filter(|l| !l.met).count(), 2);
        assert_eq!(c.lines[0].name, "Wall");
        assert_eq!(c.lines[0].text, "400.000 against 900 mm³");
    }
}
