//! OK and Cancel of the property panel, and the checks OK makes first.

use super::{Editing, Step};
use crate::{Model, Notice};
use collet_app_core::DisplayBody;

/// How far from the origin, in millimetres, a model may reach before the panel asks about
/// the units: half of SolidWorks' 1 km model box.
const FAR: f64 = 500_000.0;

/// What to say about bodies that reach farther than any part does: a value or a unit is
/// probably wrong. The feature still builds.
pub(super) fn far_warning(bodies: &[DisplayBody]) -> Option<String> {
    let reach = bodies
        .iter()
        .flat_map(|body| &body.mesh.positions)
        .flat_map(|p| p.iter())
        .fold(0.0_f64, |far, c| far.max(c.abs()));
    (reach > FAR).then(|| {
        format!(
            "Check the values and their units: the model now reaches {:.0} m from the origin.",
            reach / 1000.0
        )
    })
}

impl Editing {
    /// True if what OK would commit is known not to work: a required input is missing, or
    /// the command ran and the feature does not build. A feature that was already failing
    /// and was not changed does not count, since closing its panel changes nothing.
    pub(super) fn refuses_ok(&self) -> bool {
        self.problem.is_some() || (self.failed && self.executed)
    }
}

impl Model {
    /// Ends the panel: `keep` commits what it shows as one undo step, otherwise everything
    /// it did is dropped. Keeping is refused, and the panel stays open with the reason,
    /// while the feature does not build, as SolidWorks does.
    pub fn finish(&mut self, keep: bool) {
        let preview = self.preview.on();
        let limit = self.patience();
        let (Some(session), Some(editing)) = (&mut self.session, &mut self.editing) else {
            return;
        };
        if keep {
            // What OK commits has to be built first: a value typed a moment ago is not yet,
            // one still in the worker is waited for, and without a preview nothing ran. A
            // build that takes long finishes the panel later (see `follow_panel`).
            let fresh = editing.attempted.as_ref() != Some(&editing.definition());
            let stepped = fresh.then(|| editing.run(session, true, false));
            let built = match stepped {
                Some(Step::Built(built)) => Some(built),
                _ => match editing.pending {
                    Some(job) => {
                        let built = session.wait_preview_for(job, limit);
                        if built.is_none() {
                            editing.ok_asked = true;
                            return;
                        }
                        built
                    }
                    None => None,
                },
            };
            editing.ok_asked = false;
            if let Some(built) = built {
                editing.take(&built);
                editing.initial = false;
                if preview {
                    self.display = Some(built.display);
                }
                self.revision += 1;
            }
            if editing.refuses_ok() {
                return;
            }
        }
        let new_feature = keep && editing.feature.is_none();
        session.cancel_preview();
        self.preview_ms = None;
        // With nothing run there is nothing to keep, and no undo step to make.
        let ended = if keep && editing.executed {
            session.commit().map(|_| match &editing.far {
                Some(warning) => format!("{}. {warning}", editing.title),
                None => editing.title.clone(),
            })
        } else {
            session
                .abort()
                .map(|()| format!("Cancelled: {}", editing.title))
        };
        self.notice = Some(match ended {
            Ok(text) => Notice { text, error: false },
            Err(e) => Notice {
                text: e.to_string(),
                error: true,
            },
        });
        // With nothing kept, the picture from before the panel still stands; with the
        // preview on screen, it already is what was committed. Neither needs the kernel,
        // which may be in a long call (#298).
        let shown = keep && editing.executed && preview && editing.pending.is_none();
        let unchanged = (!keep || !editing.executed)
            .then(|| editing.document.take())
            .flatten();
        self.editing = None;
        self.selection.items.clear();
        self.selection.additive = false;
        if let Some(display) = unchanged {
            self.display = Some(display);
        } else if !shown {
            self.show_document();
        }
        self.revision += 1;
        // A new feature leaves nothing lit: not the sketch it was made from.
        let spent = new_feature
            && self
                .selected_row()
                .is_some_and(|row| row.feature_type == "builtin/sketch");
        if self.selected_row().is_none() || spent {
            self.selected = None;
        }
    }
}
