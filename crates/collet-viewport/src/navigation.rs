//! Which mouse gesture moves the view how.
//!
//! A preset is data: for a pressed button and the modifier keys held, the action a drag
//! performs, plus the direction of the wheel and the way orbiting behaves. The interface asks
//! the preset and applies the answer to the [`Camera`]; nothing else knows about presets.

use glam::DVec2;

use crate::camera::Camera;

/// What a gesture does to the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Turn about the target.
    Orbit,
    /// Slide sideways.
    Pan,
    /// Magnify or shrink.
    Zoom,
    /// Turn about the viewing direction.
    Roll,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// The primary button.
    Left,
    /// The wheel button.
    Middle,
    /// The secondary button.
    Right,
}

/// The modifier keys held during a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// Ctrl (Command on macOS).
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
}

impl Modifiers {
    /// No key held.
    pub const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };
    /// Ctrl alone.
    pub const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    /// Shift alone.
    pub const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    /// Alt alone.
    pub const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
}

/// How an orbit drag turns the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrbitStyle {
    /// About the model's vertical axis and the screen's horizontal one: the horizon stays
    /// level.
    Turntable,
    /// About the screen's two axes: any orientation can be reached.
    Free,
}

/// A set of mouse conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// Middle button orbits; with Ctrl it pans, with Shift it zooms, with Alt it rolls.
    /// Rolling the wheel towards you magnifies.
    #[default]
    SolidWorks,
    /// Right button orbits; with Ctrl it pans; the middle button pans. Rolling the wheel
    /// away from you magnifies.
    Onshape,
    /// Middle button orbits like a turntable; with Shift it pans, with Ctrl it zooms.
    /// Rolling the wheel away from you magnifies.
    Blender,
}

impl Preset {
    /// Every preset, in the order of a menu.
    pub const ALL: [Preset; 3] = [Preset::SolidWorks, Preset::Onshape, Preset::Blender];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Preset::SolidWorks => "SolidWorks",
            Preset::Onshape => "Onshape",
            Preset::Blender => "Blender",
        }
    }

    /// The name in settings files.
    pub fn id(self) -> &'static str {
        match self {
            Preset::SolidWorks => "solidworks",
            Preset::Onshape => "onshape",
            Preset::Blender => "blender",
        }
    }

    /// The preset with this settings name.
    pub fn with_id(id: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.id() == id)
    }

    /// What dragging with `button` held does while `modifiers` are down; `None` if the
    /// preset leaves that gesture to the rest of the interface (selection, menus).
    pub fn drag(self, button: Button, modifiers: Modifiers) -> Option<Action> {
        use Button::{Middle, Right};
        let Modifiers { ctrl, shift, alt } = modifiers;
        match (self, button, ctrl, shift, alt) {
            (Preset::SolidWorks, Middle, false, false, false) => Some(Action::Orbit),
            (Preset::SolidWorks, Middle, true, false, false) => Some(Action::Pan),
            (Preset::SolidWorks, Middle, false, true, false) => Some(Action::Zoom),
            (Preset::SolidWorks, Middle, false, false, true) => Some(Action::Roll),
            (Preset::Onshape, Right, false, false, false) => Some(Action::Orbit),
            (Preset::Onshape, Right, true, false, false) => Some(Action::Pan),
            (Preset::Onshape, Middle, false, false, false) => Some(Action::Pan),
            (Preset::Blender, Middle, false, false, false) => Some(Action::Orbit),
            (Preset::Blender, Middle, false, true, false) => Some(Action::Pan),
            (Preset::Blender, Middle, true, false, false) => Some(Action::Zoom),
            _ => None,
        }
    }

    /// True if rolling the wheel away from you magnifies; false if rolling it towards you
    /// does.
    pub fn wheel_away_magnifies(self) -> bool {
        match self {
            Preset::SolidWorks => false,
            Preset::Onshape | Preset::Blender => true,
        }
    }

    /// How orbiting turns the view.
    pub fn orbit_style(self) -> OrbitStyle {
        match self {
            Preset::SolidWorks | Preset::Onshape => OrbitStyle::Free,
            Preset::Blender => OrbitStyle::Turntable,
        }
    }
}

/// The size of the view and where the pointer is in it, in pixels from the top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// The size of the view.
    pub size: DVec2,
    /// The pointer's position.
    pub position: DVec2,
}

impl Pointer {
    /// Width over height.
    pub fn aspect(&self) -> f64 {
        self.size.x.max(1.0) / self.size.y.max(1.0)
    }

    /// The position in normalised view coordinates: −1 to 1, y up.
    pub fn normalised(&self) -> DVec2 {
        let size = self.size.max(DVec2::ONE);
        DVec2::new(
            2.0 * self.position.x / size.x - 1.0,
            1.0 - 2.0 * self.position.y / size.y,
        )
    }
}

/// Zoom per wheel notch.
const WHEEL_STEP: f64 = 1.15;
/// Zoom per pixel of a zoom drag.
const DRAG_ZOOM: f64 = 1.005;

/// Applies a drag of `delta` pixels (x right, y down) to `camera`.
pub fn drag(camera: &mut Camera, preset: Preset, action: Action, delta: DVec2, pointer: Pointer) {
    match action {
        Action::Orbit => {
            // Dragging across the shorter side of the view turns half a revolution.
            let per_pixel = std::f64::consts::PI / pointer.size.min_element().max(1.0);
            let (yaw, pitch) = (delta.x * per_pixel, delta.y * per_pixel);
            match preset.orbit_style() {
                OrbitStyle::Turntable => camera.orbit_turntable(yaw, pitch),
                OrbitStyle::Free => camera.orbit_free(yaw, pitch),
            }
        }
        Action::Pan => camera.pan(delta, pointer.size.y),
        // Dragging up magnifies, about the middle of the view.
        Action::Zoom => camera.zoom(DRAG_ZOOM.powf(-delta.y), DVec2::ZERO, pointer.aspect()),
        Action::Roll => {
            let per_pixel = std::f64::consts::PI / pointer.size.min_element().max(1.0);
            camera.roll(delta.x * per_pixel);
        }
    }
}

/// Applies `notches` of the wheel (positive: rolled away from you) to `camera`, zooming
/// about the pointer. `reversed` is the user's setting to swap the preset's direction.
pub fn wheel(camera: &mut Camera, preset: Preset, reversed: bool, notches: f64, pointer: Pointer) {
    let magnify = if preset.wheel_away_magnifies() != reversed {
        notches
    } else {
        -notches
    };
    camera.zoom(
        WHEEL_STEP.powf(magnify),
        pointer.normalised(),
        pointer.aspect(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use Button::{Left, Middle, Right};

    #[test]
    fn solidworks() {
        let p = Preset::SolidWorks;
        assert_eq!(p.drag(Middle, Modifiers::NONE), Some(Action::Orbit));
        assert_eq!(p.drag(Middle, Modifiers::CTRL), Some(Action::Pan));
        assert_eq!(p.drag(Middle, Modifiers::SHIFT), Some(Action::Zoom));
        assert_eq!(p.drag(Middle, Modifiers::ALT), Some(Action::Roll));
        assert_eq!(p.drag(Right, Modifiers::NONE), None);
        assert!(!p.wheel_away_magnifies());
        assert_eq!(p.orbit_style(), OrbitStyle::Free);
    }

    #[test]
    fn onshape() {
        let p = Preset::Onshape;
        assert_eq!(p.drag(Right, Modifiers::NONE), Some(Action::Orbit));
        assert_eq!(p.drag(Right, Modifiers::CTRL), Some(Action::Pan));
        assert_eq!(p.drag(Middle, Modifiers::NONE), Some(Action::Pan));
        assert_eq!(p.drag(Middle, Modifiers::SHIFT), None);
        assert!(p.wheel_away_magnifies());
        assert_eq!(p.orbit_style(), OrbitStyle::Free);
    }

    #[test]
    fn blender() {
        let p = Preset::Blender;
        assert_eq!(p.drag(Middle, Modifiers::NONE), Some(Action::Orbit));
        assert_eq!(p.drag(Middle, Modifiers::SHIFT), Some(Action::Pan));
        assert_eq!(p.drag(Middle, Modifiers::CTRL), Some(Action::Zoom));
        assert_eq!(p.drag(Right, Modifiers::NONE), None);
        assert!(p.wheel_away_magnifies());
        assert_eq!(p.orbit_style(), OrbitStyle::Turntable);
    }

    #[test]
    fn no_preset_takes_the_left_button_or_odd_chords() {
        let chord = Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
        };
        for preset in Preset::ALL {
            for modifiers in [
                Modifiers::NONE,
                Modifiers::CTRL,
                Modifiers::SHIFT,
                Modifiers::ALT,
            ] {
                assert_eq!(preset.drag(Left, modifiers), None, "{preset:?}");
            }
            assert_eq!(preset.drag(Middle, chord), None, "{preset:?}");
            assert_eq!(Preset::with_id(preset.id()), Some(preset));
        }
        assert_eq!(Preset::with_id("catia"), None);
    }

    fn pointer() -> Pointer {
        Pointer {
            size: DVec2::new(800.0, 400.0),
            position: DVec2::new(600.0, 100.0),
        }
    }

    #[test]
    fn pointer_coordinates() {
        let p = pointer();
        assert_eq!(p.aspect(), 2.0);
        assert_eq!(p.normalised(), DVec2::new(0.5, 0.5));
    }

    #[test]
    fn the_wheel_follows_the_preset_and_the_setting() {
        let start = Camera::default();
        let after = |preset, reversed, notches| {
            let mut camera = start;
            wheel(&mut camera, preset, reversed, notches, pointer());
            camera.half_height
        };
        // Away from you: Onshape and Blender magnify, SolidWorks shrinks.
        assert!(after(Preset::Onshape, false, 1.0) < start.half_height);
        assert!(after(Preset::Blender, false, 1.0) < start.half_height);
        assert!(after(Preset::SolidWorks, false, 1.0) > start.half_height);
        assert!(after(Preset::SolidWorks, false, -1.0) < start.half_height);
        assert!(after(Preset::SolidWorks, true, 1.0) < start.half_height);
        // One notch out and one in is where it started.
        let mut camera = start;
        wheel(&mut camera, Preset::Blender, false, 1.0, pointer());
        wheel(&mut camera, Preset::Blender, false, -1.0, pointer());
        assert!((camera.half_height - start.half_height).abs() < 1e-9);
        assert!((camera.target - start.target).length() < 1e-9);
    }

    #[test]
    fn drags_do_what_the_action_says() {
        let start = Camera::default();
        let after = |preset, action, delta| {
            let mut camera = start;
            drag(&mut camera, preset, action, delta, pointer());
            camera
        };
        // Across the shorter side of the view: half a revolution about Z on a turntable.
        let turned = after(Preset::Blender, Action::Orbit, DVec2::new(400.0, 0.0));
        assert!(
            (turned.forward() + start.forward() * DVec2::new(1.0, 1.0).extend(-1.0)).length()
                < 1e-9
        );
        assert_eq!(turned.target, start.target);
        let panned = after(Preset::Onshape, Action::Pan, DVec2::new(10.0, 0.0));
        assert!((panned.target - start.target).length() > 0.0);
        assert_eq!(panned.orientation, start.orientation);
        let zoomed = after(Preset::SolidWorks, Action::Zoom, DVec2::new(0.0, -100.0));
        assert!(
            zoomed.half_height < start.half_height,
            "dragging up magnifies"
        );
        let rolled = after(Preset::SolidWorks, Action::Roll, DVec2::new(50.0, 0.0));
        assert!((rolled.forward() - start.forward()).length() < 1e-9);
        assert!((rolled.up() - start.up()).length() > 0.1);
    }
}
