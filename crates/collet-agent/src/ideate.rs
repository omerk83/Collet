//! Ideation (Block 6, 16-2): from an idea, a sketch or a photo to design concepts to compare.
//!
//! Two steps, both simple enough for a small local model. First the model asks what it needs
//! to know, in words only (no tools). Then each concept is a request of its own, built as
//! real features on the same starting model and told what the earlier concepts were, so that
//! it differs. The window keeps every concept on its own branch of the history; the person
//! compares them and takes one, or none.

use serde_json::Value;

/// How many concepts are offered.
pub const CONCEPTS: usize = 3;

/// The system prompt of the questions step.
pub const QUESTIONS_SYSTEM: &str = "You help turn an idea for a part into design concepts in \
    a CAD program. Before anything is designed, ask what you need to know. Ask at most four \
    short, numbered questions about what changes the design: overall size, what it holds or \
    fastens to, the loads, how it will be made. Do not ask what the idea or its pictures \
    already say. If nothing is unclear, say so in one line. Do not call tools and do not \
    design anything yet.";

/// Added to the system prompt of each concept's request, after the unattended addendum.
pub const ADDENDUM: &str = "\n\nYou are building one of several design concepts that the \
    person will compare. Start your first message with a line `Concept: <short name>`. Build \
    it in the model as features, in a new part named after the concept, unless the idea is to \
    change a part that is already there. Keep it simple: a few features that show the idea. \
    End with two or three lines on what this concept is good at and what it gives up.";

/// What the person wants, and what was asked about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    /// The idea in the person's words.
    pub idea: String,
    /// The model's questions.
    pub questions: String,
    /// The person's answers; empty to let the model choose.
    pub answers: String,
}

/// The request for concept `number` (from 1), given the earlier ones as name and description.
pub fn request(brief: &Brief, number: usize, earlier: &[(String, String)]) -> String {
    let mut text = format!("Idea: {}", brief.idea);
    if !brief.questions.trim().is_empty() {
        text.push_str(&format!(
            "\n\nYou asked:\n{}\n\nThe person answered: {}",
            brief.questions.trim(),
            match brief.answers.trim() {
                "" => "nothing; choose sensible values yourself.",
                answers => answers,
            }
        ));
    } else if !brief.answers.trim().is_empty() {
        text.push_str(&format!("\n\nAlso: {}", brief.answers.trim()));
    }
    text.push_str(&format!("\n\nBuild concept {number} of {CONCEPTS}."));
    if !earlier.is_empty() {
        text.push_str(" Make it clearly different in how it works or how it is shaped from these:");
        for (name, description) in earlier {
            text.push_str(&format!("\n- {name}: {description}"));
        }
    }
    text
}

/// The name the model gave its concept (`Concept: ...`), else `Concept <number>`.
pub fn name(said: &str, number: usize) -> String {
    said.lines()
        .filter_map(|line| {
            let line = line.trim_start_matches(['#', '*', ' ', '-']);
            let rest = line
                .get(..8)
                .filter(|head| head.eq_ignore_ascii_case("concept:"))
                .map(|_| &line[8..])?;
            let rest = rest.trim().trim_matches(['*', '`', '"']).trim();
            (!rest.is_empty()).then(|| clip(rest, 40))
        })
        .next()
        .unwrap_or_else(|| format!("Concept {number}"))
}

/// The model's last paragraph, which says what the concept is good at, on one line.
pub fn description(said: &str) -> String {
    let last = said
        .rsplit("\n\n")
        .map(str::trim)
        .find(|p| !p.is_empty())
        .unwrap_or_default();
    let words = last
        .lines()
        .filter(|l| {
            !l.trim_start_matches(['#', '*', ' '])
                .to_ascii_lowercase()
                .starts_with("concept:")
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    clip(&words, 300)
}

fn clip(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What a concept came to, from the rebuild report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measures {
    /// Volume of its bodies in mm³.
    pub volume: f64,
    /// How many bodies.
    pub bodies: usize,
    /// How many features.
    pub features: usize,
}

/// The parts of `report` that are new or changed against `base`, the report of the model
/// the concept started from.
fn changed<'a>(base: &'a Value, report: &'a Value) -> impl Iterator<Item = &'a Value> {
    let before = base["parts"].as_array();
    report["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |part| {
            !before.into_iter().flatten().any(|old| {
                old["id"] == part["id"]
                    && old["features"] == part["features"]
                    && old["bodies"] == part["bodies"]
            })
        })
}

/// The ids of the parts the concept made or changed.
pub fn changed_parts(base: &Value, report: &Value) -> Vec<String> {
    changed(base, report)
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .collect()
}

/// Measures the parts the concept made or changed.
pub fn measures(base: &Value, report: &Value) -> Measures {
    let mut out = Measures::default();
    for part in changed(base, report) {
        out.features += part["features"].as_array().map_or(0, Vec::len);
        for body in part["bodies"].as_array().into_iter().flatten() {
            out.bodies += 1;
            out.volume += body["volume"].as_f64().unwrap_or(0.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_request_carries_the_answers_and_the_earlier_concepts() {
        let brief = Brief {
            idea: "A phone stand".into(),
            questions: "1. Which phone?".into(),
            answers: String::new(),
        };
        let first = request(&brief, 1, &[]);
        assert!(first.contains("choose sensible values"), "{first}");
        assert!(!first.contains("different"), "{first}");
        let second = request(&brief, 2, &[("Wedge".into(), "Stiff.".into())]);
        assert!(
            second.contains("concept 2 of 3") && second.contains("- Wedge: Stiff."),
            "{second}"
        );
    }

    #[test]
    fn name_and_description_are_read_from_the_reply() {
        let said =
            "**Concept: Wedge**\n1. Sketch.\n\nStiff and quick to print.\nUses more plastic.";
        assert_eq!(name(said, 1), "Wedge");
        assert_eq!(
            description(said),
            "Stiff and quick to print. Uses more plastic."
        );
        assert_eq!(name("Done.", 2), "Concept 2");
        assert_eq!(name("é ünïcode line", 3), "Concept 3");
    }

    #[test]
    fn only_new_and_changed_parts_are_measured() {
        let old = json!({"id": "a", "features": [1], "bodies": [{"volume": 100.0}]});
        let new = json!({"id": "b", "features": [1, 2], "bodies": [{"volume": 7.0}]});
        let got = measures(&json!({"parts": [old]}), &json!({"parts": [old, new]}));
        assert_eq!(
            got,
            Measures {
                volume: 7.0,
                bodies: 1,
                features: 2
            }
        );
    }
}
