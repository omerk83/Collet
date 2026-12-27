//! Agent repair (R6-7): the request the window sends when the person presses "Ask the agent"
//! on a feature that failed to build or lost a reference.
//!
//! The request carries what the agent needs to start: which feature, the error the rebuild
//! gave, the feature's definition, the references that did not resolve exactly and the
//! features after it that could not build either. It asks the agent to look first (the
//! pictures and measurements are tools it calls itself), explain the cause, and fix it with
//! commands. Those run in the transaction of the request, so the fix is one proposal that the
//! person accepts or rejects (R5-8), like any other.

use collet_app_core::{Actor, Session};
use serde_json::{Value, json};

/// What the agent is told in a repair request, added to the system prompt of every request:
/// how to read the three kinds of failure and what a fix may and may not be.
pub const REPAIR_INSTRUCTIONS: &str = "\
This request is a repair. A feature failed to build or lost a reference. Do it in this order: \
(1) Look: call `view_picture` of the model (and `section_picture` or `measure` where they \
help) and `feature_get` for the failing feature and, for a lost reference, the feature that \
made the geometry it names. (2) Explain the cause in two or three plain sentences, naming \
the feature, the number or the reference at fault. (3) Fix it with commands: change the \
failing feature's inputs with `feature_edit`, or the sketch it depends on, or its reference, \
so that the feature builds and means what it meant. Typical causes: a reference whose face \
or edge no longer exists after a change to the sketch before it (pick the face or edge it \
should be now, by name or query, never by position in a list); a fillet or chamfer larger \
than the edges and faces next to it allow (reduce it, to the largest value that builds, and \
say what you chose); a cut that does not touch the body (move or lengthen it so that it \
removes material, check with `measure` that the volume went down). Do not delete or suppress \
the failing feature to make the error go away unless nothing else keeps its meaning, and \
then say so. Change as little as possible. After the fix, `rebuild` must show every feature \
`built`; check the volume against what you expect and say in two lines what you changed.";

/// A feature that needs a repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// The part's id.
    pub part: String,
    /// The feature's id.
    pub feature: String,
    /// The feature's name.
    pub name: String,
    /// What is wrong, in the rebuild's words.
    pub message: String,
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn is_lost(reference: &Value) -> bool {
    reference["outcome"] == "lost"
}

/// The features of a rebuild report that failed or hold a lost reference, in tree order.
pub fn broken(report: &Value) -> Vec<Broken> {
    let mut out = Vec::new();
    for part in list(&report["parts"]) {
        for feature in list(&part["features"]) {
            let failed = feature["status"] == "error";
            let lost = list(&feature["references"]).iter().any(is_lost);
            if failed || lost {
                out.push(Broken {
                    part: text(&part["id"]).to_owned(),
                    feature: text(&feature["id"]).to_owned(),
                    name: text(&feature["name"]).to_owned(),
                    message: feature["message"]
                        .as_str()
                        .unwrap_or("a reference was lost")
                        .to_owned(),
                });
            }
        }
    }
    out
}

/// The request for the agent to repair feature `feature` of `part`, or `None` if there is no
/// such feature. The window's model is the project as it stands, so it builds the report
/// again (from the cache) rather than trust one that may be older than the last command.
pub fn request(session: &mut Session, part: &str, feature: &str) -> Option<String> {
    let report = session.rebuild();
    let part_report = list(&report["parts"])
        .iter()
        .find(|p| p["id"] == part)?
        .clone();
    let features = list(&part_report["features"]);
    let position = features.iter().position(|f| f["id"] == feature)?;
    let built = &features[position];
    let definition = session
        .run(
            Actor::Agent,
            "feature.get",
            json!({"part": part, "id": feature}),
        )
        .ok()?;
    let lost: Vec<&Value> = list(&built["references"])
        .iter()
        .filter(|r| r["outcome"] != "exact")
        .collect();
    // The features after it that fail too: usually the same cause, so the agent sees them.
    let after: Vec<String> = features[position + 1..]
        .iter()
        .filter(|f| f["status"] == "error")
        .map(|f| {
            format!(
                "`{}` ({}): {}",
                text(&f["name"]),
                text(&f["id"]),
                text(&f["message"])
            )
        })
        .collect();

    let mut out = format!(
        "Repair the feature `{}` (id {feature}, type {}) of part `{}` (id {part}).\n\n",
        text(&built["name"]),
        text(&built["type"]),
        text(&part_report["name"]),
    );
    match built["message"].as_str() {
        Some(message) => out.push_str(&format!("The rebuild says: {message}\n")),
        None => out.push_str("The rebuild gave no message; its status is ok but see below.\n"),
    }
    out.push_str(&format!("Status: {}.\n", text(&built["status"])));
    if !lost.is_empty() {
        out.push_str(&format!(
            "References that did not resolve exactly: {}\n",
            serde_json::to_string(&lost).unwrap_or_default()
        ));
    }
    if !after.is_empty() {
        out.push_str(&format!(
            "Features after it that also fail: {}\n",
            after.join("; ")
        ));
    }
    out.push_str(&format!(
        "\nIts definition:\n{}\n",
        serde_json::to_string_pretty(&definition["definition"]).unwrap_or_default()
    ));
    Some(out)
}

/// The system prompt of a repair request: the agent's usual one and the repair rules.
pub fn system() -> String {
    format!("{}\n\n{REPAIR_INSTRUCTIONS}", crate::AGENT_INSTRUCTIONS)
}

/// The one line the conversation shows for a repair request.
pub fn title(broken: &Broken) -> String {
    format!("Repair {}: {}", broken.name, broken.message)
}
