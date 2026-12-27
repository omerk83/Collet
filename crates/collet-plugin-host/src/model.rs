//! What a plugin may read of the model.

use collet_app_core::{Actor, Session};
use serde_json::{Value, json};

/// The model as a plugin reads it: the project tree (parameters, parts, features) and, for
/// every body of the last build, volume, surface area and centre of mass. Lengths are mm.
pub fn read_model(session: &mut Session) -> Value {
    let snapshot = session.working_snapshot();
    let states = session.modeler().rebuild(&snapshot);
    let kernel = session.modeler().engine().kernel();
    let parts: Vec<Value> = states
        .iter()
        .map(|state| {
            let bodies: Vec<Value> = state
                .bodies()
                .iter()
                .map(|body| {
                    let mut out = json!({
                        "feature": body.key.feature.to_string(),
                        "slot": body.key.slot,
                    });
                    if let Ok(m) = kernel.mass_properties(body.kernel) {
                        out["volume"] = json!(m.volume);
                        out["area"] = json!(m.area);
                        out["centre_of_mass"] = json!(m.centroid);
                    }
                    out
                })
                .collect();
            json!({"part": state.part.to_string(), "bodies": bodies})
        })
        .collect();
    let tree = session
        .run(Actor::Plugin, "model.tree", json!({}))
        .unwrap_or(Value::Null);
    json!({"units": {"length": "mm"}, "tree": tree, "parts": parts})
}
