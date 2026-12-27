//! Configurations of a part (ADR-0039): named sets of overrides on top of the part as its files
//! describe it, the Default configuration. [`apply`] turns a part and a configuration into an
//! ordinary [`Part`], which is what gets built; nothing below the rebuild knows about variants.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::expr::rewrite_names;
use collet_core::{ConfigId, Expr};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Feature, Material, Object, Parameter, Part};

/// The name of the configuration that has no entry: the part as its files describe it.
pub const DEFAULT_CONFIGURATION: &str = "Default";

/// What a configuration changes about one feature.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FeatureOverride {
    /// Suppressed or not in this configuration; follows Default if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<bool>,
    /// Top-level fields of the feature's definition that are replaced; `null` leaves the
    /// field out.
    #[serde(default, skip_serializing_if = "Object::is_empty")]
    pub values: Object,
    /// Value expressions of sketch dimensions, by the dimension's constraint id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dimensions: BTreeMap<String, String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl FeatureOverride {
    /// True if the entry says nothing and can be left out of the file.
    pub fn is_default(&self) -> bool {
        self.suppressed.is_none()
            && self.values.is_empty()
            && self.dimensions.is_empty()
            && self.extra.is_empty()
    }

    /// `definition` with this override's values and dimension values in place, plus the ids
    /// of the dimensions that are not in it (or are driven).
    pub fn apply_to(&self, definition: &Object) -> (Object, Vec<String>) {
        let mut out = definition.clone();
        for (key, value) in &self.values {
            if value.is_null() {
                out.shift_remove(key);
            } else {
                out.insert(key.clone(), value.clone());
            }
        }
        let mut missing: Vec<String> = self.dimensions.keys().cloned().collect();
        if let Some(items) = out.get_mut("dimensions").and_then(Value::as_array_mut) {
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                if item.contains_key("driven") {
                    continue;
                }
                let Some(id) = item.get("id").and_then(Value::as_str).map(str::to_owned) else {
                    continue;
                };
                if let Some(expr) = self.dimensions.get(&id) {
                    item.insert("value".to_owned(), Value::String(expr.clone()));
                    missing.retain(|m| m != &id);
                }
            }
        }
        (out, missing)
    }
}

/// What a configuration changes about the look or material of one body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BodyOverride {
    /// The body's colour, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// What the body is made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl BodyOverride {
    /// True if the entry says nothing and can be left out of the file.
    pub fn is_default(&self) -> bool {
        self.color.is_none() && self.material.is_none() && self.extra.is_empty()
    }
}

/// A named variant of a part. Every key except `id` and `name` is optional; a missing one
/// follows Default. Overrides are by id, so renaming something does not break them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Configuration {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: ConfigId,
    /// The name, unique in its part.
    pub name: String,
    /// Parameter expressions, by parameter id (of the part or the project).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, String>,
    /// Changes to features, by feature id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub features: BTreeMap<String, FeatureOverride>,
    /// What the part is made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// The colour of the whole part, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The colour of a feature's faces, by feature id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub feature_colors: BTreeMap<String, String>,
    /// The colour of single faces, by face name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub face_colors: BTreeMap<String, String>,
    /// Looks and materials of bodies, by `<feature id>/<slot>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bodies: BTreeMap<String, BodyOverride>,
    /// Custom property values, by property id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Configuration {
    /// A configuration that follows Default in everything.
    pub fn new(id: ConfigId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parameters: BTreeMap::new(),
            features: BTreeMap::new(),
            material: None,
            color: None,
            feature_colors: BTreeMap::new(),
            face_colors: BTreeMap::new(),
            bodies: BTreeMap::new(),
            properties: BTreeMap::new(),
            extra: Object::new(),
        }
    }
}

/// Rewrites the names in the expressions that the configurations of `part` hold. `change` is
/// told which feature an expression belongs to (`None`: a parameter's) and each name in it,
/// and returns the new name, if it has one.
pub(crate) fn rewrite_overrides(
    part: &mut Part,
    change: &dyn Fn(Option<&str>, &str) -> Option<String>,
) {
    let text = |owner: Option<&str>, value: &mut String| {
        if Expr::parse(value).is_ok()
            && let Some(new) = rewrite_names(value, &|name: &str| change(owner, name))
        {
            *value = new;
        }
    };
    for configuration in &mut part.configurations {
        for expr in configuration.parameters.values_mut() {
            text(None, expr);
        }
        for (feature, entry) in &mut configuration.features {
            for expr in entry.dimensions.values_mut() {
                text(Some(feature), expr);
            }
            for value in entry.values.values_mut() {
                rewrite_value(value, feature, &text);
            }
        }
    }
}

fn rewrite_value(value: &mut Value, feature: &str, text: &impl Fn(Option<&str>, &mut String)) {
    match value {
        Value::String(s) => text(Some(feature), s),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|v| rewrite_value(v, feature, text)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|v| rewrite_value(v, feature, text)),
        _ => {}
    }
}

/// `part` as it is in `configuration`, and what the configuration names that no longer exists.
/// Those overrides are ignored (and stay in the file).
///
/// A project parameter that is overridden is shadowed by a parameter of the part with the same
/// name, so it changes what this part sees and nothing else. Project parameters that are
/// computed from it keep their Default values.
pub fn apply(
    part: &Part,
    project_parameters: &[Parameter],
    configuration: &Configuration,
) -> (Part, Vec<String>) {
    let mut out = part.clone();
    let mut problems = Vec::new();

    for (id, expr) in &configuration.parameters {
        if let Some(found) = out.parameters.iter_mut().find(|p| p.id.as_str() == id) {
            found.expr.clone_from(expr);
        } else if let Some(global) = project_parameters.iter().find(|p| p.id.as_str() == id) {
            // A part parameter of the same name already hides the project's.
            if !part.parameters.iter().any(|p| p.name == global.name) {
                let mut local = global.clone();
                local.expr.clone_from(expr);
                out.parameters.push(local);
            }
        } else {
            problems.push(format!("parameter `{id}` no longer exists"));
        }
    }

    for (id, change) in &configuration.features {
        let slot = out
            .features
            .iter_mut()
            .chain(out.detached.iter_mut())
            .find(|f| f.id.as_str() == id);
        let Some(slot) = slot else {
            problems.push(format!("feature `{id}` no longer exists"));
            continue;
        };
        let (definition, missing) = change.apply_to(&slot.definition);
        for dimension in missing {
            problems.push(format!(
                "dimension `{dimension}` of `{}` no longer exists",
                slot.name
            ));
        }
        let suppressed = change.suppressed.unwrap_or(slot.suppressed);
        if suppressed != slot.suppressed || definition != slot.definition {
            let feature: &mut Feature = Arc::make_mut(slot);
            feature.suppressed = suppressed;
            feature.definition = definition;
        }
    }

    if let Some(material) = &configuration.material {
        out.material = Some(material.clone());
    }
    if let Some(color) = &configuration.color {
        out.color = Some(color.clone());
    }
    for (id, color) in &configuration.feature_colors {
        if exists(part, id) {
            out.feature_colors.insert(id.clone(), color.clone());
        } else {
            problems.push(format!("feature `{id}` no longer exists"));
        }
    }
    out.face_colors.extend(
        configuration
            .face_colors
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
    for (key, change) in &configuration.bodies {
        let feature = key.split_once('/').map_or(key.as_str(), |(f, _)| f);
        if !exists(part, feature) {
            problems.push(format!("body `{key}` no longer exists"));
            continue;
        }
        let entry = out.bodies.entry(key.clone()).or_default();
        if let Some(color) = &change.color {
            entry.color = Some(color.clone());
        }
        if let Some(material) = &change.material {
            // A body's own material wins over the part's, in a configuration too.
            entry.material = Some(material.clone());
        }
    }
    for (id, value) in &configuration.properties {
        match out.properties.iter_mut().find(|p| &p.id == id) {
            Some(property) => property.value.clone_from(value),
            None => problems.push(format!("property `{id}` no longer exists")),
        }
    }
    problems.sort();
    problems.dedup();
    (out, problems)
}

fn exists(part: &Part, feature: &str) -> bool {
    part.features
        .iter()
        .chain(&part.detached)
        .any(|f| f.id.as_str() == feature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_of_a_newer_version_are_written_back() {
        let written = json!({
            "id": "cfg_a", "name": "Long", "later": 1,
            "parameters": {"p_a": "120 mm"},
            "features": {"f_a": {"suppressed": true, "values": {"depth": "12 mm"}, "later": 2}},
            "bodies": {"f_a/0": {"color": "#c0c0c0", "later": 3}},
            "properties": {"r_a": "BR-002"}
        });
        let read: Configuration = serde_json::from_value(written.clone()).expect("reads");
        assert_eq!(serde_json::to_value(&read).expect("writes"), written);
    }

    #[test]
    fn an_overridden_project_parameter_changes_only_the_part() {
        let globals = vec![Parameter::new("wall", "3 mm")];
        let mut part = Part::new("A", "parts/a");
        part.parameters = vec![Parameter::new("width", "10 * wall")];
        let mut configuration = Configuration::new(ConfigId::mint(), "Thick");
        configuration
            .parameters
            .insert(globals[0].id.to_string(), "5 mm".to_owned());
        configuration
            .parameters
            .insert("p_gone".to_owned(), "1 mm".to_owned());
        let (made, problems) = apply(&part, &globals, &configuration);
        let mut project = crate::Project::new("P");
        project.parameters = globals;
        let values = crate::parameter_values(&project, Some(&made));
        assert_eq!(values.part[0], Ok(collet_core::Quantity::mm(50.0)));
        assert_eq!(problems, ["parameter `p_gone` no longer exists"]);
    }
}
