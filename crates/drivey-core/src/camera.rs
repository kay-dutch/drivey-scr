//! Camera mounts on the car, as in Drivey.js (`Drivey.js: init`).  World is
//! z-up; the car model heads along +y, so its yaw is `angle − π/2`.  A
//! three.js camera looks down its local −z, which is also what glam's
//! right-handed projections expect.

use std::f64::consts::{FRAC_PI_2, PI};

use glam::{DMat4, DVec2, DVec3};

/// The driver camera looks slightly down: `rotation.x = π(0.5 + tilt)`.
pub const DEFAULT_TILT: f64 = -0.0625;
/// Vertical field of view, degrees.
pub const FOV_Y_DEGREES: f64 = 90.0;
/// Near plane, metres.
pub const NEAR: f64 = 0.05;
/// Far plane, metres (the sky dome sits at this radius).
pub const FAR: f64 = 100_000.0;

/// Where the car is and how it leans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Position in the XY plane.
    pub position: DVec2,
    /// Heading, radians, counter-clockwise from +x.
    pub angle: f64,
    /// Roll from cornering (×π radians).
    pub tilt: f64,
    /// Pitch from accelerating (×π radians).
    pub pitch: f64,
    /// Roll of the camera about its view axis, radians (the Star Gate's
    /// spin; 0 elsewhere).
    pub roll: f64,
    /// Height of the road here (a level's elevation profile; 0 on flat
    /// levels).
    pub height: f64,
    /// Climb angle of the road here, radians, positive uphill.
    pub climb: f64,
}

impl Pose {
    /// Facing `angle` at `position`, level.
    pub fn new(position: DVec2, angle: f64) -> Self {
        Pose {
            position,
            angle,
            tilt: 0.0,
            pitch: 0.0,
            roll: 0.0,
            height: 0.0,
            climb: 0.0,
        }
    }
}

/// Which camera mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mount {
    /// In the driver's seat, 1 m up, looking slightly down.
    #[default]
    Driver,
    /// On the hood, 3 m ahead and 0.5 m up.
    Hood,
    /// 5 m behind and 2 m up.
    Chase,
}

/// A camera to render from: a mount, turned about the vertical by `yaw`,
/// and with Drivey's slight downward tilt removed when `level` (so that
/// screens turned by their field of view meet without a step).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// The mount.
    pub mount: Mount,
    /// Turn from the heading, radians, positive to the left.
    pub yaw: f64,
    /// Look straight ahead instead of slightly down.
    pub level: bool,
}

impl View {
    /// The mount as Drivey shows it: no turn, the slight tilt kept.
    pub fn plain(mount: Mount) -> View {
        View {
            mount,
            yaw: 0.0,
            level: false,
        }
    }
}

/// Horizontal field of view for a screen of `aspect` (width / height),
/// radians, from the 90° vertical one.
pub fn horizontal_fov(aspect: f64) -> f64 {
    2.0 * ((FOV_Y_DEGREES.to_radians() / 2.0).tan() * aspect).atan()
}

/// What a screen shows when the saver spans several: the primary display
/// is the middle one, its neighbours look out of the back seat, the rest
/// stay black.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenRole {
    /// The primary display: the chosen camera, forward by default.
    Middle,
    /// Directly left of the primary: the left backseat camera.
    Left,
    /// Directly right of the primary: the right backseat camera.
    Right,
    /// Any other screen.
    Blank,
}

impl ScreenRole {
    /// The role of the screen `offset` places to the right of the primary
    /// display (negative = to the left).
    pub fn from_offset(offset: i64) -> Self {
        match offset {
            0 => ScreenRole::Middle,
            -1 => ScreenRole::Left,
            1 => ScreenRole::Right,
            _ => ScreenRole::Blank,
        }
    }

    /// The roles of a row of screens of which `on[i]` says whether screen
    /// `i` runs the saver, `primary` being the primary display.  Screens
    /// that are off stay blank; of the rest, the one nearest the primary
    /// (the primary itself when on) is the middle, and the next ones on
    /// to either side look left and right, even across a blank screen.
    /// With nothing on, the first screen is the middle: no screen saver
    /// at all is not an option.
    pub fn assign(on: &[bool], primary: usize) -> Vec<ScreenRole> {
        let mut enabled: Vec<usize> = (0..on.len()).filter(|&i| on[i]).collect();
        if enabled.is_empty() && !on.is_empty() {
            enabled.push(0);
        }
        let mut roles = vec![ScreenRole::Blank; on.len()];
        let Some(at) = (0..enabled.len()).min_by_key(|&k| (enabled[k].abs_diff(primary), k)) else {
            return roles;
        };
        roles[enabled[at]] = ScreenRole::Middle;
        if at > 0 {
            roles[enabled[at - 1]] = ScreenRole::Left;
        }
        if let Some(&right) = enabled.get(at + 1) {
            roles[right] = ScreenRole::Right;
        }
        roles
    }

    /// The camera this screen renders from, given the middle screen's
    /// mount and this screen's aspect; `None` for a blank screen.  With
    /// one screen (`panorama` false) that is Drivey's plain view; with
    /// several, the three are level and turned by the horizontal field of
    /// view, so their edges meet.
    pub fn view(self, middle: Mount, aspect: f64, panorama: bool) -> Option<View> {
        let turn = horizontal_fov(aspect);
        match self {
            ScreenRole::Middle if !panorama => Some(View::plain(middle)),
            ScreenRole::Middle => Some(View {
                mount: middle,
                yaw: 0.0,
                level: true,
            }),
            ScreenRole::Left => Some(View {
                mount: middle,
                yaw: turn,
                level: true,
            }),
            ScreenRole::Right => Some(View {
                mount: middle,
                yaw: -turn,
                level: true,
            }),
            ScreenRole::Blank => None,
        }
    }
}

/// `myCarExterior`: translation and yaw of the car.  Also the sky dome's
/// model matrix.
pub fn car_exterior(pose: &Pose) -> DMat4 {
    DMat4::from_translation(DVec3::new(pose.position.x, pose.position.y, pose.height))
        * DMat4::from_rotation_z(pose.angle - FRAC_PI_2)
}

/// The camera's world matrix (camera space → world).
pub fn camera_world(pose: &Pose, view: &View) -> DMat4 {
    // The roll is about the camera's own view axis, applied last.
    mount_world(pose, view) * DMat4::from_rotation_z(pose.roll)
}

fn mount_world(pose: &Pose, view: &View) -> DMat4 {
    // The turn is about the car's vertical, before the mount's own pitch;
    // the road's climb pitches the whole car.
    let exterior =
        car_exterior(pose) * DMat4::from_rotation_z(view.yaw) * DMat4::from_rotation_x(pose.climb);
    let tilt = if view.level { 0.0 } else { DEFAULT_TILT };
    match view.mount {
        Mount::Driver => {
            exterior
                * DMat4::from_rotation_x(pose.pitch * PI)
                * DMat4::from_rotation_y(pose.tilt * PI)
                * DMat4::from_translation(DVec3::new(0.0, 0.0, 1.0))
                * DMat4::from_rotation_x(PI * (0.5 + tilt))
        }
        Mount::Hood => {
            // three.js Euler XYZ with rotation.x and rotation.z set.
            exterior
                * DMat4::from_translation(DVec3::new(0.0, 3.0, 0.5))
                * DMat4::from_rotation_x((pose.pitch + 0.5) * PI)
                * DMat4::from_rotation_z(-pose.tilt * PI)
        }
        Mount::Chase => {
            exterior
                * DMat4::from_translation(DVec3::new(0.0, -5.0, 2.0))
                * DMat4::from_rotation_x(FRAC_PI_2)
        }
    }
}

/// The sky dome's model matrix: it moves with the car and is turned to
/// face the camera's direction, so the gradient arches over what the
/// view looks at.
pub fn sky_model(pose: &Pose, view: &View) -> DMat4 {
    car_exterior(pose) * DMat4::from_rotation_z(view.yaw)
}

/// Where the car's model goes: on the road, pitched with its climb.
pub fn car_model(pose: &Pose) -> DMat4 {
    car_exterior(pose) * DMat4::from_rotation_x(pose.climb)
}

/// The view matrix (world → camera space).
pub fn view_matrix(pose: &Pose, view: &View) -> DMat4 {
    camera_world(pose, view).inverse()
}

/// Projection for the GPU (y up, depth 0..1 as wgpu wants): reverse-z with
/// an infinite far plane (depth 1 at the near plane, 0 at infinity), for
/// precision over 0.05 m … 100 km.
pub fn projection(aspect: f64) -> DMat4 {
    glam::dcamera::rh::proj::directx::perspective_infinite_reverse(
        FOV_Y_DEGREES.to_radians(),
        aspect,
        NEAR,
    )
}

/// The OpenGL projection Drivey.js used, kept only for the shader's
/// `screenZ` (clip z before the divide), which drives fade and bulge.
pub fn gl_projection(aspect: f64) -> DMat4 {
    glam::dcamera::rh::proj::opengl::perspective(FOV_Y_DEGREES.to_radians(), aspect, NEAR, FAR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec4;

    fn close(a: DVec3, b: DVec3) -> bool {
        a.distance(b) < 1e-9
    }

    #[test]
    fn driver_camera_sits_above_the_car_and_looks_ahead() {
        let pose = Pose::new(DVec2::new(10.0, 20.0), FRAC_PI_2); // heading +y
        let cam = camera_world(&pose, &View::plain(Mount::Driver));
        let eye = cam.transform_point3(DVec3::ZERO);
        assert!(close(eye, DVec3::new(10.0, 20.0, 1.0)), "{eye}");
        // Camera looks down its local −z: forward is +y, dipped a little.
        let forward = cam.transform_vector3(DVec3::NEG_Z);
        assert!(
            forward.y > 0.97 && forward.z < 0.0 && forward.x.abs() < 1e-9,
            "{forward}"
        );
        let up = cam.transform_vector3(DVec3::Y);
        assert!(up.z > 0.97, "{up}");
    }

    #[test]
    fn heading_turns_the_camera() {
        let pose = Pose::new(DVec2::ZERO, 0.0); // heading +x
        let forward =
            camera_world(&pose, &View::plain(Mount::Driver)).transform_vector3(DVec3::NEG_Z);
        assert!(forward.x > 0.97 && forward.y.abs() < 1e-9, "{forward}");
        let chase = camera_world(&pose, &View::plain(Mount::Chase)).transform_point3(DVec3::ZERO);
        assert!(close(chase, DVec3::new(-5.0, 0.0, 2.0)), "{chase}");
    }

    #[test]
    fn panorama_views_tile_the_field_of_view() {
        let pose = Pose::new(DVec2::ZERO, FRAC_PI_2); // heading +y
        let aspect = 1.6;
        let turn = horizontal_fov(aspect);
        assert!(
            (turn.to_degrees() - 116.0).abs() < 0.5,
            "{}",
            turn.to_degrees()
        );
        let middle = ScreenRole::Middle
            .view(Mount::Driver, aspect, true)
            .unwrap();
        let left = ScreenRole::Left.view(Mount::Driver, aspect, true).unwrap();
        let right = ScreenRole::Right.view(Mount::Driver, aspect, true).unwrap();
        assert!(
            ScreenRole::Blank
                .view(Mount::Driver, aspect, true)
                .is_none()
        );
        // All level, the sides turned by the horizontal field of view.
        for v in [&middle, &left, &right] {
            let fwd = camera_world(&pose, v).transform_vector3(DVec3::NEG_Z);
            assert!(fwd.z.abs() < 1e-9, "{fwd}");
            let up = camera_world(&pose, v).transform_vector3(DVec3::Y);
            assert!((up.z - 1.0).abs() < 1e-9, "{up}");
        }
        let fwd_l = camera_world(&pose, &left).transform_vector3(DVec3::NEG_Z);
        assert!((fwd_l.angle_between(DVec3::Y) - turn).abs() < 1e-9 && fwd_l.x < 0.0);
        // The middle screen's right edge direction is the right screen's
        // left edge direction: the seam is exact.
        let half = turn / 2.0;
        let edge = |v: &View, side: f64| {
            camera_world(&pose, v).transform_vector3(DVec3::new(
                side * half.sin(),
                0.0,
                -half.cos(),
            ))
        };
        assert!(edge(&middle, 1.0).distance(edge(&right, -1.0)) < 1e-9);
        assert!(edge(&middle, -1.0).distance(edge(&left, 1.0)) < 1e-9);
        // One screen keeps Drivey's tilt.
        let single = ScreenRole::Middle
            .view(Mount::Driver, aspect, false)
            .unwrap();
        assert_eq!(single, View::plain(Mount::Driver));
        assert_eq!(ScreenRole::from_offset(0), ScreenRole::Middle);
        assert_eq!(ScreenRole::from_offset(-1), ScreenRole::Left);
        assert_eq!(ScreenRole::from_offset(2), ScreenRole::Blank);
        // The dome turns with the view.
        let dome = sky_model(&pose, &left).transform_vector3(DVec3::Y);
        assert!(dome.distance(fwd_l) < 1e-9, "{dome} {fwd_l}");
        // Roll turns the camera's up about its view axis, nothing else.
        let rolled = Pose {
            roll: FRAC_PI_2,
            ..pose
        };
        let m = camera_world(&rolled, &middle);
        let fwd = m.transform_vector3(DVec3::NEG_Z);
        assert!(fwd.distance(DVec3::Y) < 1e-9, "{fwd}");
        let up = m.transform_vector3(DVec3::Y);
        assert!(up.z.abs() < 1e-9 && up.x.abs() > 0.999, "{up}");
        // Height lifts the eye, climb pitches the view up.
        let hill = Pose {
            height: 7.0,
            climb: 0.5,
            ..pose
        };
        let m = camera_world(&hill, &middle);
        // The eye is 1 m up along the car's own up, which the climb tilts.
        let eye = m.transform_point3(DVec3::ZERO);
        assert!((eye.z - (7.0 + 0.5f64.cos())).abs() < 1e-9, "{eye}");
        let fwd = m.transform_vector3(DVec3::NEG_Z);
        assert!((fwd.z - 0.5f64.sin()).abs() < 1e-9 && fwd.y > 0.0, "{fwd}");
    }

    #[test]
    fn view_is_the_inverse_and_projection_is_reverse_z() {
        let pose = Pose::new(DVec2::new(3.0, 4.0), 1.0);
        let v = view_matrix(&pose, &View::plain(Mount::Driver));
        let p = v.transform_point3(
            camera_world(&pose, &View::plain(Mount::Driver)).transform_point3(DVec3::ZERO),
        );
        assert!(close(p, DVec3::ZERO));
        let proj = projection(16.0 / 9.0);
        let near = proj * DVec4::new(0.0, 0.0, -NEAR, 1.0);
        let far = proj * DVec4::new(0.0, 0.0, -1e6, 1.0);
        assert!((near.z / near.w - 1.0).abs() < 1e-9);
        assert!(far.z / far.w < 1e-6);
        // The GL clip z grows with distance and is about the distance.
        let gl = gl_projection(1.0) * DVec4::new(0.0, 0.0, -100.0, 1.0);
        assert!((gl.z - 100.0).abs() < 0.2, "{}", gl.z);
    }

    #[test]
    fn roles_follow_the_switches() {
        use ScreenRole::{Blank, Left, Middle, Right};
        assert_eq!(ScreenRole::assign(&[true], 0), vec![Middle]);
        assert_eq!(
            ScreenRole::assign(&[true, true, true], 1),
            vec![Left, Middle, Right]
        );
        assert_eq!(
            ScreenRole::assign(&[true, true, true, true, true], 2),
            vec![Blank, Left, Middle, Right, Blank]
        );
        // The primary off: its nearest neighbour on takes the middle.
        assert_eq!(
            ScreenRole::assign(&[true, false, true], 1),
            vec![Middle, Blank, Right]
        );
        assert_eq!(
            ScreenRole::assign(&[false, true, true], 0),
            vec![Blank, Middle, Right]
        );
        // A side view across a blank screen.
        assert_eq!(
            ScreenRole::assign(&[true, false, true], 0),
            vec![Middle, Blank, Right]
        );
        // Everything off still gives one middle screen.
        assert_eq!(
            ScreenRole::assign(&[false, false, false], 1),
            vec![Middle, Blank, Blank]
        );
        assert!(ScreenRole::assign(&[], 0).is_empty());
    }
}
