//! What a row of the feature tree lights in the 3D view: the faces of a body (its row in
//! Solid Bodies) or the faces a feature made (its row). The renderer already tints faces
//! for a property panel's preview; this uses the same channel with the colour of a pick or
//! of the pointer, so it works for any number of faces.

use super::View3d;

/// What is lit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Light {
    /// Every face of one body.
    Body {
        /// The part.
        part: String,
        /// The feature that added the body.
        feature: String,
        /// Which of the feature's bodies.
        slot: u32,
    },
    /// The faces one feature made, in every body that has them.
    Made {
        /// The part.
        part: String,
        /// The feature.
        feature: String,
    },
}

impl View3d {
    /// Lights `light` (`true` for the lighter colour of the pointer being over its row,
    /// `false` for what is selected), or nothing. A property panel's preview keeps its own
    /// tint while it is open.
    pub fn light(&mut self, light: Option<(Light, bool)>) {
        if self.lit == light {
            return;
        }
        self.lit = light;
        self.upload_bodies(vec![false; self.shown.len()]);
    }

    /// What is lit now.
    pub fn lit(&self) -> Option<&(Light, bool)> {
        self.lit.as_ref()
    }

    /// How many faces a row of the tree lights now (not counting a preview).
    pub fn lit_faces(&self) -> usize {
        let Some((light, _)) = &self.lit else {
            return 0;
        };
        self.shown
            .iter()
            .map(|shown| faces_of(shown, light).len())
            .sum()
    }

    /// Gives each body the faces to tint (the preview's, and what is lit), and sends the
    /// bodies marked in `changed`, or whose tint changed, to the graphics device.
    pub(super) fn upload_bodies(&mut self, mut changed: Vec<bool>) {
        let lit = self.lit.clone().map(|(light, _)| light);
        let previewing = self.previewing;
        for (shown, changed) in self.shown.iter_mut().zip(&mut changed) {
            let mut faces = shown.previewed.clone();
            if let (Some(light), false) = (&lit, previewing) {
                faces.extend(faces_of(shown, light));
            }
            faces.sort_unstable();
            faces.dedup();
            if faces != shown.geometry.preview {
                shown.geometry.preview = faces;
                *changed = true;
            }
        }
        let geometry: Vec<_> = self.shown.iter().map(|s| &s.geometry).collect();
        if let (Some(gpu), Some(renderer)) = (&self.gpu, &mut self.renderer) {
            renderer.update_bodies(&gpu.device, &geometry, &changed);
        }
    }
}

/// The faces of `shown` that `light` lights.
fn faces_of(shown: &super::Shown, light: &Light) -> Vec<u32> {
    match light {
        Light::Body {
            part,
            feature,
            slot,
        } => {
            if shown.part == *part && shown.feature == *feature && shown.slot == *slot {
                (0..shown.faces.len() as u32).collect()
            } else {
                Vec::new()
            }
        }
        Light::Made { part, feature } => {
            if shown.part != *part {
                return Vec::new();
            }
            let prefix = format!("{feature}/");
            shown
                .faces
                .iter()
                .zip(0..)
                .filter(|(face, _)| face.name.starts_with(&prefix))
                .map(|(_, number)| number)
                .collect()
        }
    }
}
