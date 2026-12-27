//! Commands on bodies: how a body looks and what it is called (ADR-0016).
//!
//! A body is named by the feature that added it and its slot, the same key the rebuild uses.
//! A body that is not built right now (its feature is behind the rollback bar, or failed) can
//! still be given a look, so the commands check the feature, not the geometry.

use collet_core::{ConfigId, DocId, FeatureId};
use collet_doc::{BodyLook, Part, body_key};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{configuration::configuration_mut, edit_part, no_feature, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "body.set_appearance",
            "Body appearance",
            "Sets the colour a body is drawn in, as `#rrggbb`; leave `color` out to go back to \
             the default colour. A body is named by the feature that added it (`feature`) and \
             which of that feature's bodies it is (`slot`, 0 for the first). With \
             `configuration` the colour is set for that configuration only.",
            set_appearance,
        ),
        Command::mutation(
            "body.set_hidden",
            "Hide or show body",
            "Hides a body (it is not drawn and cannot be picked in the view) or shows it again. \
             The body still exists and later features still work on it.",
            set_hidden,
        ),
        Command::mutation(
            "body.rename",
            "Rename body",
            "Gives a body a name in the Solid Bodies folder; leave `name` out to go back to the \
             name of the feature that made it.",
            rename,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Appearance {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature that added the body.
    #[schemars(with = "String")]
    feature: FeatureId,
    /// Which of the feature's bodies, counted from 0.
    #[serde(default)]
    slot: u32,
    /// The colour as `#rrggbb`. Leave out for the default colour.
    #[serde(default)]
    color: Option<String>,
    /// Set it for this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Hidden {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature that added the body.
    #[schemars(with = "String")]
    feature: FeatureId,
    /// Which of the feature's bodies, counted from 0.
    #[serde(default)]
    slot: u32,
    /// True to hide, false to show.
    hidden: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature that added the body.
    #[schemars(with = "String")]
    feature: FeatureId,
    /// Which of the feature's bodies, counted from 0.
    #[serde(default)]
    slot: u32,
    /// The new name. Leave out to use the feature's name again.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

/// `#rrggbb` in lower case, or why the text is not one.
pub(super) fn colour(text: &str) -> Result<String, CommandError> {
    let digits = text.strip_prefix('#').unwrap_or_default();
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(rejected(format!(
            "`{text}` is not a colour; write it as #rrggbb, for example #c0392b"
        )));
    }
    Ok(format!("#{}", digits.to_ascii_lowercase()))
}

/// Changes the entry of one body and drops it when it says nothing any more.
fn look(
    snapshot: &Snapshot,
    part: &DocId,
    feature: &FeatureId,
    slot: u32,
    change: impl FnOnce(&mut BodyLook) -> Result<(), CommandError>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part(snapshot, part, |part: &mut Part| {
        if part.feature(feature).is_none() {
            return Err(no_feature(feature));
        }
        let key = body_key(feature, slot);
        let mut entry = part.bodies.remove(&key).unwrap_or_default();
        let outcome = change(&mut entry);
        if !entry.is_default() {
            part.bodies.insert(key, entry);
        }
        outcome.map(|()| Done {})
    })
}

fn set_appearance(
    snapshot: &Snapshot,
    params: Appearance,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let color = params.color.as_deref().map(colour).transpose()?;
    if let Some(id) = &params.configuration {
        return edit_part(snapshot, &params.part, |part: &mut Part| {
            if color.is_some() && part.feature(&params.feature).is_none() {
                return Err(no_feature(&params.feature));
            }
            let key = body_key(&params.feature, params.slot);
            let configuration = configuration_mut(part, id)?;
            let mut entry = configuration.bodies.remove(&key).unwrap_or_default();
            entry.color = color;
            if !entry.is_default() {
                configuration.bodies.insert(key, entry);
            }
            Ok(Done {})
        });
    }
    look(snapshot, &params.part, &params.feature, params.slot, |l| {
        l.color = color;
        Ok(())
    })
}

fn set_hidden(
    snapshot: &Snapshot,
    params: Hidden,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    look(snapshot, &params.part, &params.feature, params.slot, |l| {
        l.hidden = params.hidden;
        Ok(())
    })
}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let name = params
        .name
        .as_deref()
        .map(|name| non_empty(name, "a body name"))
        .transpose()?;
    look(snapshot, &params.part, &params.feature, params.slot, |l| {
        l.name = name;
        Ok(())
    })
}
