//! A camera that circles around a point, with z up.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use nalgebra::{Matrix4, Point3, Vector2, Vector3};

/// Height of the view, as an angle.
const FIELD_OF_VIEW: f32 = FRAC_PI_4;
/// Straight up or down would leave no sideways direction.
const MAX_PITCH: f32 = FRAC_PI_2 - 0.001;
/// Radians per point of mouse movement.
const TURN_SPEED: f32 = 0.008;
const ZOOM_SPEED: f32 = 0.003;
/// A button press zooms as much as this much scrolling, about 15%.
const BUTTON_SCROLL: f32 = 50.0;
/// Millimetres.
const DISTANCES: std::ops::RangeInclusive<f32> = 1.0..=10_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    target: Point3<f32>,
    distance: f32,
    /// Direction from the target to the camera, in radians.
    yaw: f32,
    pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Corner,
    Top,
    Front,
    Right,
}

impl Camera {
    /// Shows a whole sphere.
    pub fn around(center: Point3<f32>, radius: f32) -> Self {
        let mut camera = Self {
            target: center,
            distance: 0.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        camera.look_from(Side::Corner);
        camera.show(center, radius);
        camera
    }

    /// Shows a whole sphere from the current direction.
    pub fn show(&mut self, center: Point3<f32>, radius: f32) {
        let distance = radius / (FIELD_OF_VIEW / 2.0).sin();
        self.target = center;
        self.distance = distance.clamp(*DISTANCES.start(), *DISTANCES.end());
    }

    /// Moves along with the object, so that the picture stays the same.
    pub fn follow(&mut self, movement: Vector3<f32>) {
        self.target += movement;
    }

    pub fn look_from(&mut self, side: Side) {
        (self.yaw, self.pitch) = match side {
            Side::Corner => (-FRAC_PI_4, 0.6),
            Side::Top => (-FRAC_PI_2, MAX_PITCH),
            Side::Front => (-FRAC_PI_2, 0.0),
            Side::Right => (0.0, 0.0),
        };
    }

    /// Turns with the mouse, as if the object was being held.
    pub fn turn(&mut self, mouse: Vector2<f32>) {
        self.yaw -= mouse.x * TURN_SPEED;
        self.pitch = (self.pitch + mouse.y * TURN_SPEED).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Moves so that the target stays under the mouse.
    pub fn shift(&mut self, mouse: Vector2<f32>, view_height: f32) {
        self.target -= self.across(mouse, view_height);
    }

    /// Positive scrolling comes closer.
    pub fn zoom(&mut self, scroll: f32) {
        self.zoom_at(scroll, Vector2::zeros(), 1.0);
    }

    /// Zooms so that what is under the mouse stays there. `mouse` starts at the
    /// middle of the view.
    pub fn zoom_at(&mut self, scroll: f32, mouse: Vector2<f32>, view_height: f32) {
        let before = self.across(mouse, view_height);
        let distance = self.distance * (-scroll * ZOOM_SPEED).exp();
        self.distance = distance.clamp(*DISTANCES.start(), *DISTANCES.end());
        self.target += before - self.across(mouse, view_height);
    }

    /// A way on the screen as a way in space, at the distance of the target.
    fn across(&self, screen: Vector2<f32>, view_height: f32) -> Vector3<f32> {
        let millimetres = 2.0 * self.distance * (FIELD_OF_VIEW / 2.0).tan() / view_height;
        let [right, up] = self.right_and_up();
        (right * screen.x - up * screen.y) * millimetres
    }

    /// Directions of the screen in space, of length one.
    pub fn right_and_up(&self) -> [Vector3<f32>; 2] {
        let back = self.direction();
        let right = Vector3::z().cross(&back).normalize();
        [right, back.cross(&right)]
    }

    /// Looks at the object from this side, or from the opposite one when it
    /// already does.
    pub fn look_along(&mut self, from: Vector3<f32>) {
        let is_there = self.direction().dot(&from) > 0.9999;
        let from = if is_there { -from } else { from };
        self.pitch = from.z.clamp(-1.0, 1.0).asin().clamp(-MAX_PITCH, MAX_PITCH);
        self.yaw = if from.xy().norm() > 0.01 {
            from.y.atan2(from.x)
        } else {
            // From above or below, y points up on the screen.
            -FRAC_PI_2 * from.z.signum()
        };
    }

    pub fn target(&self) -> Point3<f32> {
        self.target
    }

    pub fn distance(&self) -> f32 {
        self.distance
    }

    /// One step for a button. Negative steps zoom out.
    pub fn zoom_step(&mut self, steps: i32) {
        self.zoom(steps as f32 * BUTTON_SCROLL);
    }

    /// From the object to the viewer, of length one.
    pub fn direction(&self) -> Vector3<f32> {
        let level = self.pitch.cos();
        Vector3::new(
            level * self.yaw.cos(),
            level * self.yaw.sin(),
            self.pitch.sin(),
        )
    }

    /// Size on screen of 1 mm at a distance of 1 mm, as a share of the height.
    pub fn magnification(&self) -> f32 {
        0.5 / (FIELD_OF_VIEW / 2.0).tan()
    }

    /// Turns positions into places on screen, with depth from 0 to 1 as the
    /// graphics card expects. `aspect` is width divided by height.
    pub fn matrix(&self, aspect: f32) -> Matrix4<f32> {
        let eye = self.target + self.direction() * self.distance;
        let view = Matrix4::look_at_rh(&eye, &self.target, &Vector3::z());
        let (near, far) = (self.distance * 0.01, self.distance * 100.0);
        let scale = 1.0 / (FIELD_OF_VIEW / 2.0).tan();
        let depth = far / (near - far);
        #[rustfmt::skip]
        let projection = Matrix4::new(
            scale / aspect, 0.0,   0.0,   0.0,
            0.0,            scale, 0.0,   0.0,
            0.0,            0.0,   depth, near * depth,
            0.0,            0.0,   -1.0,  0.0,
        );
        projection * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [Side; 4] = [Side::Corner, Side::Top, Side::Front, Side::Right];
    const CENTER: Point3<f32> = Point3::new(10.0, -20.0, 5.0);

    fn on_screen(camera: &Camera, point: Point3<f32>) -> Vector3<f32> {
        let p = camera.matrix(1.5) * point.to_homogeneous();
        p.xyz() / p.w
    }

    #[test]
    fn the_whole_sphere_is_visible_from_every_side() {
        for side in SIDES {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.look_from(side);
            let middle = on_screen(&camera, CENTER);
            assert!(middle.xy().norm() < 1e-4);
            for axis in [Vector3::x(), Vector3::y(), Vector3::z()] {
                for sign in [-30.0, 30.0] {
                    let p = on_screen(&camera, CENTER + axis * sign);
                    assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0, "{side:?} {p}");
                    assert!((0.0..=1.0).contains(&p.z));
                }
            }
        }
    }

    #[test]
    fn directions_are_not_mirrored() {
        let mut camera = Camera::around(CENTER, 30.0);
        camera.look_from(Side::Front);
        let p = on_screen(&camera, CENTER + Vector3::new(5.0, 0.0, 8.0));
        assert!(p.x > 0.0 && p.y > 0.0, "x is right and z is up: {p}");
        camera.look_from(Side::Top);
        let p = on_screen(&camera, CENTER + Vector3::new(5.0, 8.0, 0.0));
        assert!(p.x > 0.0 && p.y > 0.0, "x is right and y is up: {p}");
        let near = on_screen(&camera, CENTER + Vector3::z());
        assert!(near.z < p.z, "nearer things have less depth");
    }

    #[test]
    fn an_axis_of_the_compass_shows_its_side_and_then_the_opposite_one() {
        for axis in [Vector3::x(), Vector3::y(), Vector3::z()] {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.look_along(axis);
            assert!(camera.direction().dot(&axis) > 0.99, "{axis}");
            camera.look_along(axis);
            assert!(camera.direction().dot(&axis) < -0.99, "{axis}");
        }
        for side in [1.0, -1.0] {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.look_along(Vector3::z() * side);
            let p = on_screen(&camera, CENTER + Vector3::y() * 8.0);
            assert!(p.y > 0.1 && p.x.abs() < 1e-3, "y is up: {p}");
        }
    }

    #[test]
    fn shifting_follows_the_mouse() {
        for side in SIDES {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.look_from(side);
            // A tenth of the view to the right, and a fifth down.
            camera.shift(Vector2::new(60.0, 120.0), 600.0);
            let p = on_screen(&camera, CENTER);
            assert!((p.x * 1.5 - 0.2).abs() < 1e-3, "{side:?} {p}");
            assert!((p.y + 0.4).abs() < 1e-3, "{side:?} {p}");
        }
    }

    #[test]
    fn extreme_input_stays_usable() {
        let mut camera = Camera::around(CENTER, 0.0);
        camera.zoom(1e6);
        camera.turn(Vector2::new(1e4, 1e6));
        assert!(camera.matrix(1.0).iter().all(|v| v.is_finite()));
        camera.zoom(-1e6);
        camera.turn(Vector2::new(-1e4, -1e6));
        assert!(camera.matrix(1.0).iter().all(|v| v.is_finite()));
    }
}
