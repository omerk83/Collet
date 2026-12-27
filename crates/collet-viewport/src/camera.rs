//! The camera.
//!
//! The model is in millimetres with Z up. The camera looks at a target point from a
//! distance; its orientation is a rotation from camera space (X right, Y up, looking down
//! −Z) to model space. Orthographic projection is the default, as in CAD.

use glam::{DMat4, DQuat, DVec2, DVec3, DVec4};

/// An axis-aligned box in model space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// The corner with the smallest coordinates.
    pub min: DVec3,
    /// The corner with the largest coordinates.
    pub max: DVec3,
}

impl Bounds {
    /// The box around `points`; `None` if there are none.
    pub fn of(points: impl IntoIterator<Item = DVec3>) -> Option<Bounds> {
        points.into_iter().fold(None, |bounds, p| {
            Some(match bounds {
                None => Bounds { min: p, max: p },
                Some(b) => Bounds {
                    min: b.min.min(p),
                    max: b.max.max(p),
                },
            })
        })
    }

    /// The box around both.
    pub fn union(self, other: Bounds) -> Bounds {
        Bounds {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// The middle of the box.
    pub fn center(self) -> DVec3 {
        (self.min + self.max) / 2.0
    }

    /// The radius of the sphere around the box.
    pub fn radius(self) -> f64 {
        (self.max - self.min).length() / 2.0
    }
}

/// How depth is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Projection {
    /// Parallel lines stay parallel.
    #[default]
    Orthographic,
    /// Far things are smaller.
    Perspective,
}

/// The views of the view cube.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    /// Looking along +Y, Z up (the XZ plane, as SolidWorks and Onshape name it).
    Front,
    /// Looking along −Y.
    Back,
    /// Looking along −X.
    Right,
    /// Looking along +X.
    Left,
    /// Looking along −Z, Y up.
    Top,
    /// Looking along +Z.
    Bottom,
    /// From the front, right and top corner.
    Isometric,
}

impl StandardView {
    /// Every view, in the order of a menu.
    pub const ALL: [StandardView; 7] = [
        StandardView::Front,
        StandardView::Back,
        StandardView::Left,
        StandardView::Right,
        StandardView::Top,
        StandardView::Bottom,
        StandardView::Isometric,
    ];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            StandardView::Front => "Front",
            StandardView::Back => "Back",
            StandardView::Right => "Right",
            StandardView::Left => "Left",
            StandardView::Top => "Top",
            StandardView::Bottom => "Bottom",
            StandardView::Isometric => "Isometric",
        }
    }

    /// The view called `name` (`front`, `top`, `iso`, ...; any case), if there is one.
    pub fn parse(name: &str) -> Option<StandardView> {
        let name = name.trim().to_ascii_lowercase();
        match name.as_str() {
            "iso" | "isometric" => Some(StandardView::Isometric),
            _ => StandardView::ALL
                .into_iter()
                .find(|v| v.name().to_ascii_lowercase() == name),
        }
    }

    /// The direction the camera looks in and the direction that is up on screen.
    fn axes(self) -> (DVec3, DVec3) {
        match self {
            StandardView::Front => (DVec3::Y, DVec3::Z),
            StandardView::Back => (DVec3::NEG_Y, DVec3::Z),
            StandardView::Right => (DVec3::NEG_X, DVec3::Z),
            StandardView::Left => (DVec3::X, DVec3::Z),
            StandardView::Top => (DVec3::NEG_Z, DVec3::Y),
            StandardView::Bottom => (DVec3::Z, DVec3::NEG_Y),
            StandardView::Isometric => (DVec3::new(-1.0, 1.0, -1.0).normalize(), DVec3::Z),
        }
    }

    /// The orientation of a camera in this view.
    pub fn orientation(self) -> DQuat {
        let (forward, up) = self.axes();
        looking(forward, up)
    }
}

/// The rotation from camera space to model space of a camera looking along `forward` with
/// `up` towards the top of the screen.
fn looking(forward: DVec3, up: DVec3) -> DQuat {
    let back = -forward.normalize();
    let right = up.cross(back).normalize();
    let up = back.cross(right);
    DQuat::from_mat3(&glam::DMat3::from_cols(right, up, back)).normalize()
}

/// A parallel projection of the box `±half_w`, `±half_h`, `near` to `far` in front of the
/// camera onto clip space with depth 0 (near) to 1 (far).
fn orthographic(half_w: f64, half_h: f64, near: f64, far: f64) -> DMat4 {
    let depth = far - near;
    DMat4::from_cols(
        DVec4::new(1.0 / half_w, 0.0, 0.0, 0.0),
        DVec4::new(0.0, 1.0 / half_h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, -1.0 / depth, 0.0),
        DVec4::new(0.0, 0.0, -near / depth, 1.0),
    )
}

/// A perspective projection with vertical field of view `fov` onto the same clip space.
fn perspective(fov: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let f = 1.0 / (fov / 2.0).tan();
    let depth = near - far;
    DMat4::from_cols(
        DVec4::new(f / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, f, 0.0, 0.0),
        DVec4::new(0.0, 0.0, far / depth, -1.0),
        DVec4::new(0.0, 0.0, near * far / depth, 0.0),
    )
}

/// The vertical field of view of the perspective projection, radians.
const FIELD_OF_VIEW: f64 = 0.6;

/// The camera of one view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The point the camera looks at and turns about.
    pub target: DVec3,
    /// The rotation from camera space to model space.
    pub orientation: DQuat,
    /// Half the height of what is visible at the target, millimetres. This is the zoom for
    /// both projections.
    pub half_height: f64,
    /// The projection.
    pub projection: Projection,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            target: DVec3::ZERO,
            orientation: StandardView::Isometric.orientation(),
            half_height: 50.0,
            projection: Projection::Orthographic,
        }
    }
}

impl Camera {
    /// The direction to the right of the screen, in model space.
    pub fn right(&self) -> DVec3 {
        self.orientation * DVec3::X
    }

    /// The direction to the top of the screen.
    pub fn up(&self) -> DVec3 {
        self.orientation * DVec3::Y
    }

    /// The direction the camera looks in.
    pub fn forward(&self) -> DVec3 {
        self.orientation * DVec3::NEG_Z
    }

    /// How far the eye is from the target. In an orthographic view this only has to be
    /// outside the model; it is the distance at which a perspective view shows the same size.
    pub fn distance(&self) -> f64 {
        self.half_height / (FIELD_OF_VIEW / 2.0).tan()
    }

    /// Where the eye is.
    pub fn eye(&self) -> DVec3 {
        self.target - self.forward() * self.distance()
    }

    /// Turns to a standard view, keeping target and zoom.
    pub fn look(&mut self, view: StandardView) {
        self.orientation = view.orientation();
    }

    /// Turns to look along `forward` (not zero) with the model's Z axis up on screen, or Y
    /// when `forward` is along Z.
    pub fn look_along(&mut self, forward: DVec3) {
        let forward = forward.normalize();
        let up = if forward.cross(DVec3::Z).length() < 1e-6 {
            DVec3::Y
        } else {
            DVec3::Z
        };
        self.orientation = looking(forward, up);
    }

    /// Turns about the target like a turntable: `yaw` about the model's Z axis, `pitch`
    /// about the screen's horizontal axis. Radians; positive values turn the model to the
    /// right and down, as a drag to the right and down does.
    pub fn orbit_turntable(&mut self, yaw: f64, pitch: f64) {
        let about_z = DQuat::from_axis_angle(DVec3::Z, -yaw);
        let about_right = DQuat::from_axis_angle(self.right(), -pitch);
        self.orientation = (about_z * about_right * self.orientation).normalize();
    }

    /// Turns about the target around the screen's own axes: `yaw` about the vertical one,
    /// `pitch` about the horizontal one.
    pub fn orbit_free(&mut self, yaw: f64, pitch: f64) {
        let about_up = DQuat::from_axis_angle(self.up(), -yaw);
        let about_right = DQuat::from_axis_angle(self.right(), -pitch);
        self.orientation = (about_up * about_right * self.orientation).normalize();
    }

    /// Turns about the viewing direction; positive turns the picture clockwise.
    pub fn roll(&mut self, angle: f64) {
        let about_forward = DQuat::from_axis_angle(self.forward(), -angle);
        self.orientation = (about_forward * self.orientation).normalize();
    }

    /// Model millimetres per pixel at the target, in a view `height` pixels high.
    pub fn mm_per_pixel(&self, height: f64) -> f64 {
        2.0 * self.half_height / height.max(1.0)
    }

    /// Moves the view so that what was under the pointer stays under it after the pointer
    /// moved by `delta` pixels (x right, y down) in a view `height` pixels high.
    pub fn pan(&mut self, delta: DVec2, height: f64) {
        let scale = self.mm_per_pixel(height);
        self.target += (-self.right() * delta.x + self.up() * delta.y) * scale;
    }

    /// Zooms by `factor` (above 1 magnifies) keeping the point under `pointer` where it is.
    /// `pointer` is in normalised view coordinates: x and y from −1 to 1, y up, the middle of
    /// the view at the origin. `aspect` is width over height.
    pub fn zoom(&mut self, factor: f64, pointer: DVec2, aspect: f64) {
        let factor = factor.clamp(1e-3, 1e3);
        let before = self.half_height;
        self.half_height = (before / factor).clamp(1e-4, 1e7);
        let shrink = before - self.half_height;
        self.target += (self.right() * pointer.x * aspect + self.up() * pointer.y) * shrink;
    }

    /// Looks at the middle of `bounds` from the present direction, zoomed so that all of it
    /// is visible with a margin, in a view of the given aspect (width over height).
    pub fn fit(&mut self, bounds: Bounds, aspect: f64) {
        self.target = bounds.center();
        let radius = bounds.radius().max(1e-3);
        self.half_height = radius * 1.1 / aspect.min(1.0);
    }

    /// The matrix from model space to camera space.
    pub fn view(&self) -> DMat4 {
        DMat4::from_rotation_translation(self.orientation, self.eye()).inverse()
    }

    /// The matrix from camera space to clip space (x and y from −1 to 1, depth from 0 near
    /// to 1 far), for a view of the given aspect showing a scene inside `scene`.
    pub fn projection(&self, aspect: f64, scene: Option<Bounds>) -> DMat4 {
        // Near and far planes enclose the scene's sphere, wherever the eye is.
        let (center, radius) = scene.map_or((self.target, self.half_height), |b| {
            (b.center(), b.radius())
        });
        let depth = (center - self.eye()).dot(self.forward());
        let radius = radius.max(self.half_height).max(1e-3) * 1.01;
        let (near, far) = (depth - radius, depth + radius);
        let (half_w, half_h) = (self.half_height * aspect, self.half_height);
        match self.projection {
            Projection::Orthographic => orthographic(half_w, half_h, near, far),
            Projection::Perspective => {
                let near = near.max(self.distance() * 1e-3);
                perspective(FIELD_OF_VIEW, aspect, near, far.max(near * 2.0))
            }
        }
    }

    /// Model space to clip space.
    pub fn view_projection(&self, aspect: f64, scene: Option<Bounds>) -> DMat4 {
        self.projection(aspect, scene) * self.view()
    }

    /// Where a model point appears, in normalised view coordinates (see [`Camera::zoom`]).
    pub fn project(&self, point: DVec3, aspect: f64) -> DVec2 {
        let clip = self.view_projection(aspect, None) * point.extend(1.0);
        DVec2::new(clip.x, clip.y) / clip.w
    }

    /// The line of sight through `pointer` (normalised view coordinates): a point on it and
    /// its direction. Picking and sketch input use it.
    pub fn ray(&self, pointer: DVec2, aspect: f64) -> (DVec3, DVec3) {
        let offset = self.right() * pointer.x * aspect + self.up() * pointer.y;
        match self.projection {
            Projection::Orthographic => (self.eye() + offset * self.half_height, self.forward()),
            Projection::Perspective => {
                let through = self.target + offset * self.half_height;
                (self.eye(), (through - self.eye()).normalize())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: DVec3, b: DVec3) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn standard_views_look_where_they_say() {
        for view in StandardView::ALL {
            let mut camera = Camera::default();
            camera.look(view);
            let (forward, up) = view.axes();
            assert!(close(camera.forward(), forward), "{view:?}");
            if view != StandardView::Isometric {
                assert!(close(camera.up(), up), "{view:?}");
            }
            // Right, up and forward are a right-handed frame.
            assert!(close(camera.right().cross(camera.up()), -camera.forward()));
        }
        // Front: X to the right, Z up. Top: X to the right, Y up. Right: Y to the right.
        let mut camera = Camera::default();
        camera.look(StandardView::Front);
        assert!(close(camera.right(), DVec3::X));
        camera.look(StandardView::Top);
        assert!(close(camera.right(), DVec3::X));
        camera.look(StandardView::Right);
        assert!(close(camera.right(), DVec3::Y));
        // Isometric keeps Z upright on screen.
        camera.look(StandardView::Isometric);
        assert!(camera.right().z.abs() < 1e-12);
        assert!(camera.up().z > 0.0);
    }

    #[test]
    fn projection_puts_the_target_in_the_middle() {
        for projection in [Projection::Orthographic, Projection::Perspective] {
            let mut camera = Camera {
                target: DVec3::new(10.0, -4.0, 7.0),
                projection,
                ..Camera::default()
            };
            camera.orbit_free(0.3, -0.2);
            let middle = camera.project(camera.target, 1.5);
            assert!(middle.length() < 1e-9, "{projection:?}: {middle}");
            // A point half a view height up from the target is at the top edge.
            let top = camera.project(camera.target + camera.up() * camera.half_height, 1.5);
            assert!(
                (top - DVec2::new(0.0, 1.0)).length() < 1e-9,
                "{projection:?}: {top}"
            );
            // And the right edge is `aspect` times as far.
            let side = camera.target + camera.right() * camera.half_height * 1.5;
            let side = camera.project(side, 1.5);
            assert!(
                (side - DVec2::new(1.0, 0.0)).length() < 1e-9,
                "{projection:?}: {side}"
            );
        }
    }

    #[test]
    fn depth_runs_from_near_to_far_inside_the_scene() {
        let bounds = Bounds {
            min: DVec3::splat(-30.0),
            max: DVec3::splat(30.0),
        };
        for projection in [Projection::Orthographic, Projection::Perspective] {
            let mut camera = Camera {
                projection,
                ..Camera::default()
            };
            camera.fit(bounds, 1.0);
            let matrix = camera.view_projection(1.0, Some(bounds));
            let depth = |p: DVec3| {
                let clip = matrix * p.extend(1.0);
                clip.z / clip.w
            };
            let near = depth(bounds.center() - camera.forward() * bounds.radius());
            let far = depth(bounds.center() + camera.forward() * bounds.radius());
            assert!(0.0 <= near && near < far && far <= 1.0, "{near} {far}");
        }
    }

    #[test]
    fn turntable_keeps_z_upright_and_free_orbit_does_not_have_to() {
        let mut camera = Camera::default();
        camera.look(StandardView::Front);
        camera.orbit_turntable(0.7, 0.4);
        camera.orbit_turntable(-1.9, 0.3);
        assert!(camera.right().z.abs() < 1e-12, "the horizon stays level");
        // A drag to the right turns the model to the right: the camera goes left around Z.
        let mut camera = Camera::default();
        camera.look(StandardView::Front);
        camera.orbit_turntable(0.1, 0.0);
        assert!(camera.eye().x < 0.0);
        // A drag down tips the top of the model towards the viewer: the camera rises.
        let mut camera = Camera::default();
        camera.look(StandardView::Front);
        camera.orbit_turntable(0.0, 0.1);
        assert!(camera.eye().z > 0.0);
        let mut free = Camera::default();
        free.look(StandardView::Front);
        free.orbit_free(0.1, 0.0);
        assert!(free.eye().x < 0.0);
        free.orbit_free(0.0, 0.1);
        assert!(free.eye().z > 0.0);
        // The target never moves and the orientation stays a rotation.
        assert_eq!(free.target, DVec3::ZERO);
        assert!((free.orientation.length() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn roll_turns_the_picture() {
        let mut camera = Camera::default();
        camera.look(StandardView::Front);
        camera.roll(std::f64::consts::FRAC_PI_2);
        assert!(close(camera.forward(), DVec3::Y));
        // Clockwise on screen: what was up now points to the right, so the camera's up
        // points to the old left.
        assert!(close(camera.up(), DVec3::NEG_X));
    }

    #[test]
    fn pan_and_zoom_keep_the_point_under_the_pointer() {
        let aspect = 1.6;
        let height = 500.0;
        for projection in [Projection::Orthographic, Projection::Perspective] {
            let mut camera = Camera {
                projection,
                ..Camera::default()
            };
            camera.orbit_free(0.4, 0.3);
            // The model point under the pointer, on the plane through the target.
            let pointer = DVec2::new(0.5, -0.25);
            let under = camera.target
                + (camera.right() * pointer.x * aspect + camera.up() * pointer.y)
                    * camera.half_height;
            assert!((camera.project(under, aspect) - pointer).length() < 1e-9);

            let mut zoomed = camera;
            zoomed.zoom(2.5, pointer, aspect);
            assert!((zoomed.half_height - camera.half_height / 2.5).abs() < 1e-12);
            assert!(
                (zoomed.project(under, aspect) - pointer).length() < 1e-9,
                "{projection:?}"
            );

            // 40 pixels right and 30 down: the point follows by the same amount.
            let mut panned = camera;
            panned.pan(DVec2::new(40.0, 30.0), height);
            let moved = panned.project(under, aspect) - pointer;
            let pixels = DVec2::new(moved.x * aspect, -moved.y) * height / 2.0;
            assert!(
                (pixels - DVec2::new(40.0, 30.0)).length() < 1e-6,
                "{pixels}"
            );
        }
    }

    #[test]
    fn fit_shows_everything() {
        let bounds = Bounds::of([DVec3::new(0.0, 0.0, 0.0), DVec3::new(60.0, 20.0, 10.0)])
            .expect("two points");
        for aspect in [0.5, 1.0, 2.0] {
            for view in StandardView::ALL {
                let mut camera = Camera::default();
                camera.look(view);
                camera.fit(bounds, aspect);
                for x in [bounds.min.x, bounds.max.x] {
                    for y in [bounds.min.y, bounds.max.y] {
                        for z in [bounds.min.z, bounds.max.z] {
                            let p = camera.project(DVec3::new(x, y, z), aspect);
                            assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0, "{view:?} {aspect}: {p}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rays_pass_through_what_is_under_the_pointer() {
        let aspect = 1.3;
        for projection in [Projection::Orthographic, Projection::Perspective] {
            let mut camera = Camera {
                projection,
                target: DVec3::new(5.0, 6.0, 7.0),
                ..Camera::default()
            };
            camera.orbit_turntable(1.0, -0.2);
            let pointer = DVec2::new(-0.6, 0.8);
            let (origin, direction) = camera.ray(pointer, aspect);
            assert!((direction.length() - 1.0).abs() < 1e-12);
            for along in [10.0, 150.0] {
                let seen = camera.project(origin + direction * along, aspect);
                assert!((seen - pointer).length() < 1e-9, "{projection:?}");
            }
        }
    }
}
