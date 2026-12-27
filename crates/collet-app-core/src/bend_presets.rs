//! The person's K-factor, allowance, deduction and bend table presets for flat patterns, kept
//! in their configuration folder (`bend.json`), not in any project. Lengths are millimetres,
//! table angles degrees.

use std::path::{Path, PathBuf};

use collet_commands::builtin::flat::BendTableRow;
use collet_kernel_api::{BendRow, BendRule};
use serde::{Deserialize, Serialize};

/// How a preset works out a bend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetRule {
    /// The neutral line's share of the thickness, from the inside face.
    KFactor(f64),
    /// The flat length of every bend.
    Allowance(f64),
    /// What is taken off the outside flange lengths.
    Deduction(f64),
    /// A shop table.
    Table(Vec<BendTableRow>),
}

impl PresetRule {
    /// The rule the kernel unfolds with.
    pub fn rule(&self) -> BendRule {
        match self {
            PresetRule::KFactor(k) => BendRule::KFactor(*k),
            PresetRule::Allowance(a) => BendRule::Allowance(*a),
            PresetRule::Deduction(d) => BendRule::Deduction(*d),
            PresetRule::Table(rows) => BendRule::Table(
                rows.iter()
                    .map(|r| BendRow {
                        thickness: r.thickness,
                        radius: r.radius,
                        angle: r.angle.to_radians(),
                        allowance: r.allowance,
                    })
                    .collect(),
            ),
        }
    }

    /// The parameters of `part.export_flat` that say the same: the key and its value.
    pub fn parameter(&self) -> (&'static str, serde_json::Value) {
        match self {
            PresetRule::KFactor(k) => ("k_factor", (*k).into()),
            PresetRule::Allowance(a) => ("allowance", (*a).into()),
            PresetRule::Deduction(d) => ("deduction", (*d).into()),
            PresetRule::Table(rows) => ("table", serde_json::json!(rows)),
        }
    }
}

/// The presets by name, in the order they were saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BendPresets {
    /// Name and rule.
    #[serde(default)]
    pub presets: Vec<(String, PresetRule)>,
}

fn file(folder: &Path) -> PathBuf {
    folder.join("bend.json")
}

impl BendPresets {
    /// Those kept in `folder`; none if there is no readable file.
    pub fn load(folder: &Path) -> Self {
        std::fs::read(file(folder))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes them to `folder`.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        std::fs::write(file(folder), serde_json::to_vec_pretty(self)?)
    }

    /// The rule saved as `name`.
    pub fn get(&self, name: &str) -> Option<&PresetRule> {
        self.presets.iter().find(|p| p.0 == name).map(|p| &p.1)
    }

    /// Saves `rule` as `name`, replacing the one of that name.
    pub fn set(&mut self, name: &str, rule: PresetRule) {
        match self.presets.iter_mut().find(|p| p.0 == name) {
            Some(found) => found.1 = rule,
            None => self.presets.push((name.to_owned(), rule)),
        }
    }

    /// Forgets `name`.
    pub fn remove(&mut self, name: &str) {
        self.presets.retain(|p| p.0 != name);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn presets_come_back_and_replace_by_name() {
        let folder = std::env::temp_dir().join(format!("collet-bend-{}", std::process::id()));
        let mut presets = BendPresets::default();
        presets.set("steel", PresetRule::KFactor(0.4));
        presets.set("steel", PresetRule::KFactor(0.42));
        presets.set(
            "press",
            PresetRule::Table(vec![BendTableRow {
                thickness: 1.5,
                radius: 2.0,
                angle: 90.0,
                allowance: 4.0,
            }]),
        );
        presets.save(&folder).unwrap();
        let back = BendPresets::load(&folder);
        assert_eq!(back, presets);
        assert_eq!(back.get("steel"), Some(&PresetRule::KFactor(0.42)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
