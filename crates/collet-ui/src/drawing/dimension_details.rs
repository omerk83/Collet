//! The properties of the dimension picked.

use collet_app_core::Drawing;
use collet_core::DimensionId;
use eframe::egui;
use serde_json::{Value, json};

use super::tree::{choice, line};
use crate::Model;
use crate::actions::Notice;
use crate::property::widgets::{card, check};

/// Kinds that read the same things another way, offered in place of one another.
const SWAPS: [&[(&str, &str)]; 2] = [
    &[("diameter", "Diameter"), ("radius", "Radius")],
    &[
        ("distance", "Aligned"),
        ("horizontal", "Horizontal"),
        ("vertical", "Vertical"),
    ],
];

pub(crate) fn show(ui: &mut egui::Ui, model: &mut Model, drawing: &Drawing, id: &DimensionId) {
    let Some(found) = drawing.dimensions.iter().find(|d| &d.id == id) else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    let mut asked: Vec<(&str, Value)> = Vec::new();
    let mut refused = None;
    let set = |key: &str, value: Value| {
        let mut params = json!({"dimension": id});
        params[key] = value;
        ("dimension.set", params)
    };
    let text = &found.text;
    card(ui, "Dimension", true, |ui| {
        if let Some(read) = state.dimensions.of(id) {
            // The panel's font has no diameter sign (U+2300).
            ui.label(format!("Reads: {}", read.lines.join(" ").replace('⌀', "Ø")));
            if let Some(why) = &read.problem {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
        }
        let kind = found.kind.as_str();
        if let Some(all) = SWAPS.iter().find(|s| s.iter().any(|(k, _)| *k == kind))
            && let Some(next) = choice(ui, "Type", kind, all)
        {
            asked.push(set("kind", json!(next)));
        }
        for (key, label, now) in [
            ("prefix", "Prefix", &text.prefix),
            ("suffix", "Suffix", &text.suffix),
        ] {
            if let Some(typed) = line(ui, &mut state.typing, format!("{id} {key}"), label, now) {
                asked.push(set(key, json!(typed)));
            }
        }
        let mut reference = text.reference;
        if check(ui, &mut reference, "Reference (in parentheses)").changed() {
            asked.push(set("reference", json!(reference)));
        }
    });
    card(ui, "Precision and tolerance", true, |ui| {
        let places = text.precision.map(|p| p.to_string()).unwrap_or_default();
        if let Some(typed) = line(
            ui,
            &mut state.typing,
            format!("{id} precision"),
            "Decimal places (empty: the units')",
            &places,
        ) {
            match typed.trim() {
                "" => asked.push(set("precision", Value::Null)),
                number => match number.parse::<u8>() {
                    Ok(n) => asked.push(set("precision", json!(n))),
                    Err(_) => refused = Some(format!("`{typed}` is not a number of places")),
                },
            }
        }
        let now = text.tolerance.as_ref().map_or("", |t| t.kind.as_str());
        let tolerance = text.tolerance.clone();
        let (upper, lower, class) = tolerance.as_ref().map_or((0.0, 0.0, String::new()), |t| {
            (t.upper, t.lower, t.class.clone())
        });
        let kinds = [
            ("", "None"),
            ("symmetric", "Symmetric"),
            ("deviation", "Bilateral"),
            ("limits", "Limits"),
            ("fit", "Fit"),
        ];
        if let Some(next) = choice(ui, "Tolerance", now, &kinds) {
            // Each kind starts with something that can be kept.
            let start = match next.as_str() {
                "symmetric" => json!({"kind": "symmetric", "upper": 0.1}),
                "deviation" | "limits" => json!({"kind": next, "upper": 0.1, "lower": -0.1}),
                "fit" => json!({"kind": "fit", "class": "H7"}),
                _ => Value::Null,
            };
            asked.push(set("tolerance", start));
        }
        let mut amount = |ui: &mut egui::Ui, key: &str, label: &str, now: f64| {
            let typed = line(
                ui,
                &mut state.typing,
                format!("{id} {key}"),
                label,
                &now.to_string(),
            )?;
            match typed.trim().parse::<f64>() {
                Ok(n) if n.is_finite() => Some(n),
                _ => {
                    refused = Some(format!("`{typed}` is not a number"));
                    None
                }
            }
        };
        let (new_upper, new_lower) = match now {
            "symmetric" => (amount(ui, "upper", "Plus and minus", upper), None),
            "deviation" | "limits" => (
                amount(ui, "upper", "Upper", upper),
                amount(ui, "lower", "Lower", lower),
            ),
            _ => (None, None),
        };
        if new_upper.is_some() || new_lower.is_some() {
            asked.push(set(
                "tolerance",
                json!({"kind": now, "upper": new_upper.unwrap_or(upper),
                   "lower": new_lower.unwrap_or(lower)}),
            ));
        }
        if now == "fit"
            && let Some(typed) = line(
                ui,
                &mut state.typing,
                format!("{id} class"),
                "Fit class (such as H7 or H7/g6)",
                &class,
            )
        {
            asked.push(set(
                "tolerance",
                json!({"kind": "fit", "class": typed.trim()}),
            ));
        }
    });
    if ui.button("Delete dimension").clicked() {
        asked.push(("dimension.delete", json!({"dimension": id})));
    }
    if let Some(text) = refused {
        model.notice = Some(Notice { text, error: true });
    }
    for (command, params) in asked {
        model.drawing_command(command, params);
    }
}
