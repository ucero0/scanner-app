//! A camera that circles around a point, with z up, or looks as the scanner does.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use nalgebra::{Isometry3, Matrix4, Point3, UnitQuaternion, Vector2, Vector3};

/// Height of the view, as an angle.
const FIELD_OF_VIEW: f32 = FRAC_PI_4;
/// Straight up or down would leave no sideways direction.
const MAX_PITCH: f32 = FRAC_PI_2 - 0.001;
/// Radians per point of mouse movement.
const TURN_SPEED: f32 = 0.008;
const ZOOM_SPEED: f32 = 0.003;
/// A button press zooms as much as this much scrolling, about 15%.
const BUTTON_SCROLL: f32 = 50.0;
/// How fast a tilted picture gets upright again, per point of mouse movement.
const LEVEL_SPEED: f32 = 0.01;
/// Nearer than this to a wanted place, in millimetres and radians, the camera is
/// there. Looking straight down is never reached closer.
const ARRIVED: (f64, f64) = (0.1, 0.002);
/// Millimetres.
const DISTANCES: std::ops::RangeInclusive<f32> = 1.0..=10_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    target: Point3<f32>,
    distance: f32,
    /// Direction from the target to the camera, in radians.
    yaw: f32,
    pitch: f32,
    /// Turns the picture around its middle. Only the scanner is held tilted.
    roll: f32,
    /// While it follows the scanner, it turns around its own axes, because z need
    /// not be up on the screen.
    is_following: bool,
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
            roll: 0.0,
            is_following: false,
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
        self.level();
    }

    /// Makes the picture upright, with z up.
    pub fn level(&mut self) {
        self.roll = 0.0;
        self.is_following = false;
    }

    /// Leaves the scanner, but the picture stays the same.
    pub fn stop_following(&mut self) {
        self.is_following = false;
    }

    pub fn is_following(&self) -> bool {
        self.is_following
    }

    /// How the camera moved since `before`, seen from there.
    pub fn moved_since(&self, before: &Self) -> Isometry3<f64> {
        before.scanner_place().inverse() * self.scanner_place()
    }

    /// Goes this share of the way to where the scanner is, which looks along its z
    /// axis with y down. The user can then turn around `object`. Returns whether
    /// it is there.
    pub fn approach(
        &mut self,
        scanner: &Isometry3<f64>,
        object: Option<Point3<f32>>,
        share: f32,
    ) -> bool {
        let eye = Point3::from(scanner.translation.vector.cast::<f32>());
        let ahead = (scanner.rotation * Vector3::z()).cast();
        let distance = object.map(|object| (object - eye).dot(&ahead));
        let distance = distance.filter(|distance| DISTANCES.contains(distance));
        let wanted = Self::at(scanner, distance.unwrap_or(self.distance), self.yaw);

        let (from, to) = (self.scanner_place(), wanted.scanner_place());
        let is_there = (from.translation.vector - to.translation.vector).norm() < ARRIVED.0
            && from.rotation.angle_to(&to.rotation) < ARRIVED.1
            && f64::from((self.distance - wanted.distance).abs()) < ARRIVED.0;
        *self = match from.try_lerp_slerp(&to, f64::from(share), 1e-9) {
            Some(between) if !is_there => {
                let distance = self.distance + (wanted.distance - self.distance) * share;
                Self::at(&between, distance, self.yaw)
            }
            // Exactly the other way there is no shortest turn.
            _ => wanted,
        };
        is_there
    }

    /// Sees what a scanner in this place sees. `yaw` is only for looking straight
    /// up or down, where the direction has none.
    fn at(scanner: &Isometry3<f64>, distance: f32, yaw: f32) -> Self {
        let back = scanner.rotation * -Vector3::z();
        let is_steep = back.xy().norm() < 1e-4;
        let pitch = back.z.atan2(back.xy().norm()) as f32;
        let target = scanner.translation.vector - back * f64::from(distance);
        let mut camera = Self {
            target: Point3::from(target.cast()),
            distance,
            yaw: if is_steep {
                yaw
            } else {
                back.y.atan2(back.x) as f32
            },
            pitch: pitch.clamp(-MAX_PITCH, MAX_PITCH),
            roll: 0.0,
            is_following: true,
        };
        let [right, up, _] = camera.axes();
        let wanted_up = scanner.rotation * -Vector3::y();
        camera.roll = (-wanted_up.dot(&right)).atan2(wanted_up.dot(&up)) as f32;
        camera
    }

    /// Where a scanner would see the same picture.
    fn scanner_place(&self) -> Isometry3<f64> {
        let [_, up, back] = self.axes();
        let eye = self.target.cast() + back * f64::from(self.distance);
        let turn = UnitQuaternion::face_towards(&-back, &-up);
        Isometry3::from_parts(eye.into(), turn)
    }

    /// Right and up on the screen, and from the object to the viewer, of length
    /// one. `f32` would be too coarse for small turns near straight down.
    fn axes(&self) -> [Vector3<f64>; 3] {
        let [yaw, pitch, roll] = [self.yaw, self.pitch, self.roll].map(|a| f64::from(a).sin_cos());
        let right = Vector3::new(-yaw.0, yaw.1, 0.0);
        let up = Vector3::new(-pitch.0 * yaw.1, -pitch.0 * yaw.0, pitch.1);
        let back = Vector3::new(pitch.1 * yaw.1, pitch.1 * yaw.0, pitch.0);
        [
            right * roll.1 + up * roll.0,
            up * roll.1 - right * roll.0,
            back,
        ]
    }

    /// Turns with the mouse, as if the object was being held. A tilted picture gets
    /// upright on the way, unless the camera follows the scanner.
    pub fn turn(&mut self, mouse: Vector2<f32>) {
        if self.is_following {
            let angles = (mouse * TURN_SPEED).cast::<f64>();
            let turn = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), angles.x)
                * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), -angles.y);
            let rotation = self.scanner_place().rotation * turn;
            let back = rotation * Vector3::z() * f64::from(-self.distance);
            let eye = self.target.cast() + back;
            let place = Isometry3::from_parts(eye.into(), rotation);
            *self = Self {
                target: self.target,
                ..Self::at(&place, self.distance, self.yaw)
            };
            return;
        }
        let (sin, cos) = self.roll.sin_cos();
        self.roll *= (-mouse.norm() * LEVEL_SPEED).exp();
        let mouse = Vector2::new(mouse.x * cos + mouse.y * sin, mouse.y * cos - mouse.x * sin);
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
        let [right, up, _] = self.axes();
        [right.cast(), up.cast()]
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
        self.level();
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
        self.axes()[2].cast()
    }

    /// Size on screen of 1 mm at a distance of 1 mm, as a share of the height.
    pub fn magnification(&self) -> f32 {
        0.5 / (FIELD_OF_VIEW / 2.0).tan()
    }

    /// Turns positions into places on screen, with depth from 0 to 1 as the
    /// graphics card expects. `aspect` is width divided by height.
    pub fn matrix(&self, aspect: f32) -> Matrix4<f32> {
        let eye = self.target + self.direction() * self.distance;
        let view = Matrix4::look_at_rh(&eye, &self.target, &self.right_and_up()[1]);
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

    /// Held tilted, straight down, and level.
    fn scanners() -> [Isometry3<f32>; 4] {
        let place = |eye: [f32; 3], look: [f32; 3], down: [f32; 3]| {
            let turn = UnitQuaternion::face_towards(&look.into(), &down.into());
            Isometry3::from_parts(Point3::from(eye).into(), turn)
        };
        [
            place([200.0, 30.0, 180.0], [-1.0, 0.1, -0.8], [0.3, 0.5, -1.0]),
            place([10.0, -20.0, 300.0], [0.0, 0.0, -1.0], [1.0, 1.0, 0.0]),
            place([10.0, -300.0, 5.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
            place([10.0, -300.0, 5.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ]
    }

    #[test]
    fn the_scanner_view_shows_what_the_scanner_sees() {
        for scanner in scanners() {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.approach(&scanner.cast(), None, 1.0);
            for seen in [
                [0.0, 0.0, 250.0],
                [40.0, -25.0, 300.0],
                [-10.0, 60.0, 200.0],
            ] {
                let p = on_screen(&camera, scanner * Point3::from(seen));
                // Half of the height is 45 / 2 degrees. The scanner's y is down.
                let scale = 1.0 / 22.5_f32.to_radians().tan();
                let wanted = [seen[0] * scale / 1.5, -seen[1] * scale].map(|v| v / seen[2]);
                let error = (p.xy() - Vector2::from(wanted)).norm();
                assert!(error < 0.01, "{p} {wanted:?}");
            }
        }
    }

    #[test]
    fn the_camera_glides_to_the_scanner_and_arrives() {
        for scanner in scanners() {
            let mut camera = Camera::around(CENTER, 30.0);
            let steps =
                (0..200).take_while(|_| !camera.approach(&scanner.cast(), Some(CENTER), 0.1));
            let steps = steps.count();
            assert!((20..200).contains(&steps), "{steps}");
            let there = camera;
            assert!(camera.approach(&scanner.cast(), Some(CENTER), 0.1));
            let difference = camera.matrix(1.0) - there.matrix(1.0);
            assert!(difference.abs().max() < 0.1, "{difference}");
        }
    }

    #[test]
    fn a_following_camera_turns_with_the_mouse_even_straight_down() {
        for scanner in scanners() {
            let mut camera = Camera::around(CENTER, 30.0);
            camera.approach(&scanner.cast(), None, 1.0);
            let near = camera.target() + camera.direction() * 10.0;
            let (before, target) = (on_screen(&camera, near), camera.target());
            camera.turn(Vector2::new(6.0, 8.0));
            let moved = on_screen(&camera, near) - before;
            let way = Vector2::new(moved.x * 1.5, -moved.y).normalize();
            assert!(way.dot(&Vector2::new(0.6, 0.8)) > 0.99, "{way}");
            assert_eq!(camera.target(), target);
        }
    }

    #[test]
    fn turning_a_tilted_picture_follows_the_mouse_and_makes_it_upright() {
        let mut camera = Camera::around(CENTER, 30.0);
        camera.roll = 1.2;
        // What is nearer than the middle moves with the mouse.
        let near = CENTER + camera.direction() * 10.0;
        let before = on_screen(&camera, near);
        camera.turn(Vector2::new(3.0, 4.0));
        let moved = on_screen(&camera, near) - before;
        let way = Vector2::new(moved.x * 1.5, -moved.y).normalize();
        assert!(way.dot(&Vector2::new(0.6, 0.8)) > 0.99, "{way}");
        (0..100).for_each(|_| camera.turn(Vector2::new(10.0, 0.0)));
        assert!(camera.roll.abs() < 0.001);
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
