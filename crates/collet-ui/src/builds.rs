//! What the window shows is built off its thread (#298, #346): a kernel call can take
//! minutes, and every kernel in the process shares one lock, so this thread waits only a
//! moment for an answer and otherwise takes it in a later frame.

use std::time::Duration;

use crate::Model;

/// How long a frame waits for a build before leaving it to a later one: short enough not to
/// be felt, long enough that ordinary parts appear at once.
const MOMENT: Duration = Duration::from_millis(500);

impl Model {
    /// How long to wait for a worker now: not at all while the kernel is in a call.
    pub(crate) fn patience(&self) -> Duration {
        if self.preview_timing.wait {
            Duration::from_secs(3600)
        } else if self.kernel_busy() {
            Duration::ZERO
        } else {
            MOMENT
        }
    }

    /// True while the kernel is at work off the window's thread.
    pub fn kernel_busy(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.kernel_busy())
    }

    /// Refuses something that has to use the kernel on this thread while a worker is in it.
    pub(crate) fn unless_busy(&self) -> Result<(), String> {
        if self.kernel_busy() {
            return Err("Still working on the last change. Try again in a moment.".to_owned());
        }
        Ok(())
    }

    /// True while the picture on screen is behind the document.
    pub fn rebuilding(&self) -> bool {
        self.building.is_some()
    }

    /// While a sketch is open the model is shown rolled back to it, so that nothing made
    /// after it can be seen or picked.
    pub(crate) fn follow_sketch_view(&mut self) {
        let open = self
            .sketch
            .editor
            .as_ref()
            .map(|e| (e.part.clone(), e.sketch.clone()));
        let open = open.as_ref().map(|(p, s)| (p.as_str(), s.as_str()));
        if self
            .session
            .as_mut()
            .is_some_and(|session| session.view_sketch(open))
        {
            self.show_document();
            self.revision += 1;
        }
    }

    /// Builds the document again and shows it, now or when it is ready.
    pub(crate) fn show_document(&mut self) {
        if let Some(doc) = self.session.as_ref().and_then(|s| s.drawing_document()) {
            self.show_drawing(doc);
            return;
        }
        self.drawing = None;
        if let Some(doc) = self.session.as_ref().and_then(|s| s.assembly_document()) {
            self.show_assembly(doc);
            return;
        }
        self.assembly = None;
        let limit = self.patience();
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(job) = session.submit_build() else {
            // A kernel made elsewhere has no worker.
            self.display = Some(session.display());
            return;
        };
        match session.wait_build(job, limit) {
            Some(built) => {
                self.display = Some(built.display);
                self.building = None;
            }
            None => self.building = Some(job),
        }
    }

    /// Takes in what the workers have finished. Returns when to look again, if something is
    /// still on its way.
    pub(crate) fn follow_builds(&mut self) -> Option<Duration> {
        self.follow_sketch_view();
        if self.follow_drawing() {
            return Some(Duration::from_millis(50));
        }
        if self.follow_assembly() {
            return Some(Duration::from_millis(50));
        }
        let Some(session) = &mut self.session else {
            return None;
        };
        if self.building.is_some()
            && let Some(built) = session.poll_build()
            && Some(built.job) == self.building
        {
            self.building = None;
            self.display = Some(built.display);
            self.revision += 1;
            if self.selected_row().is_none() {
                self.selected = None;
            }
        }
        let Some(session) = &mut self.session else {
            return None;
        };
        if self.opening.is_some()
            && let Some(built) = session.poll_answer()
            && Some(built.job) == self.opening
        {
            self.opening = None;
            if let Some(editing) = &mut self.editing {
                editing.opened_with(built.before, built.through);
                self.revision += 1;
            }
        }
        (self.building.is_some() || self.opening.is_some()).then_some(Duration::from_millis(50))
    }
}
