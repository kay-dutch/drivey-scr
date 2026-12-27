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
/// The widest the screens of a panorama show side by side, degrees.
/// Drivey's 90° vertical field of view on three 16:9 screens spans 364°,
/// wrapping round behind the car; past this span the shared vertical
/// field of view narrows instead.
pub const PANORAMA_MAX_DEGREES: f64 = 200.0;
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
    /// spin; 0 elsewhere); for a posed model, its roll about its length
    /// (a boat rocking; 0 for cars).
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
    /// Vertical field of view, radians.
    pub fov_y: f64,
}

impl View {
    /// The mount as Drivey shows it: no turn, the slight tilt kept, the
    /// 90° vertical field of view.
    pub fn plain(mount: Mount) -> View {
        View {
            mount,
            yaw: 0.0,
            level: false,
            fov_y: FOV_Y_DEGREES.to_radians(),
        }
    }
}

/// Horizontal field of view, radians, of a screen of `aspect` (width /
/// height) whose vertical one is `fov_y` radians.
pub fn horizontal_fov(fov_y: f64, aspect: f64) -> f64 {
    2.0 * ((fov_y / 2.0).tan() * aspect).atan()
}

/// One side screen of a [`Panorama`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side {
    /// Turn from the heading, radians, positive to the left.
    pub yaw: f64,
    /// Its vertical field of view, radians.
    pub fov_y: f64,
}

/// How the screens of a panorama share the view, as monitors set round
/// the driver like a cockpit: level, turned about the eye, each
/// neighbour's inner edge where the middle screen's edge is.  Screens of
/// the same height meet exactly along the whole seam: a side screen
/// narrower than the middle one stands closer (its own, slightly wider
/// vertical field of view), a wider one further away.  Identical screens
/// share one field of view and turn by a whole one.  Together they span
/// at most [`PANORAMA_MAX_DEGREES`], the vertical field of view narrowing
/// as needed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panorama {
    /// The middle screen's vertical field of view, radians.
    pub fov_y: f64,
    /// The screen to the left, if any.
    pub left: Option<Side>,
    /// The screen to the right, if any.
    pub right: Option<Side>,
    /// The horizontal span of all the screens, radians.
    pub span: f64,
}

impl Panorama {
    /// The layout for a middle screen of `middle` aspect (width / height)
    /// and neighbours of `left` and `right` aspects, `None` where there is
    /// no screen.
    pub fn new(left: Option<f64>, middle: f64, right: Option<f64>) -> Panorama {
        let max = PANORAMA_MAX_DEGREES.to_radians();
        let mut fov_y = FOV_Y_DEGREES.to_radians();
        if Self::layout(left, middle, right, fov_y).span > max {
            // The span grows with the field of view: halve the interval
            // until the widest one within the limit is found.
            let (mut lo, mut hi) = (0.0, fov_y);
            for _ in 0..60 {
                let mid = (lo + hi) / 2.0;
                if Self::layout(left, middle, right, mid).span > max {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            fov_y = lo;
        }
        Self::layout(left, middle, right, fov_y)
    }

    /// The layout with the middle screen's vertical field of view `fov_y`.
    /// Lengths are in half screen heights: a screen of aspect `a` is `a`
    /// wide either side of its centre, and a field of view `f` puts it at
    /// distance 1 / tan(f/2) from the eye.
    fn layout(left: Option<f64>, middle: f64, right: Option<f64>, fov_y: f64) -> Panorama {
        let focal = 1.0 / (fov_y / 2.0).tan();
        let half = (middle / focal).atan();
        // The eye's distance to the middle screen's edges, where the
        // neighbours' inner edges are.
        let seam = focal.hypot(middle);
        let side = |aspect: f64| {
            // A screen too wide to reach the seam facing the eye stops at
            // a tenth of that distance (its seam is then not exact).
            let distance = (seam * seam - aspect * aspect)
                .max(0.01 * seam * seam)
                .sqrt();
            let half_side = (aspect / distance).atan();
            (half_side, 2.0 * (1.0 / distance).atan(), half + half_side)
        };
        let l = left.map(side);
        let r = right.map(side);
        Panorama {
            fov_y,
            left: l.map(|(_, fov_y, turn)| Side { yaw: turn, fov_y }),
            right: r.map(|(_, fov_y, turn)| Side { yaw: -turn, fov_y }),
            span: 2.0 * (half + l.map_or(0.0, |s| s.0) + r.map_or(0.0, |s| s.0)),
        }
    }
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
    /// mount and the panorama's layout; `None` for a blank screen.  With
    /// one screen (no panorama) that is Drivey's plain view; with several,
    /// they are level and turned so their edges meet (see [`Panorama`]).
    pub fn view(self, middle: Mount, panorama: Option<&Panorama>) -> Option<View> {
        let Some(p) = panorama else {
            return (self != ScreenRole::Blank).then(|| View::plain(middle));
        };
        let (yaw, fov_y) = match self {
            ScreenRole::Middle => (0.0, p.fov_y),
            ScreenRole::Left => p.left.map_or((0.0, p.fov_y), |s| (s.yaw, s.fov_y)),
            ScreenRole::Right => p.right.map_or((0.0, p.fov_y), |s| (s.yaw, s.fov_y)),
            ScreenRole::Blank => return None,
        };
        Some(View {
            mount: middle,
            yaw,
            level: true,
            fov_y,
        })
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
    if view.level {
        // A panorama's screens roll together, about the car's forward
        // axis (the middle screen's view axis), so their seams stay put.
        mount_world(pose, view, pose.roll)
    } else {
        // One screen: about its own view axis, slightly tilted down.
        mount_world(pose, view, 0.0) * DMat4::from_rotation_z(pose.roll)
    }
}

/// The mount's world matrix.  The car moves first (climb, the lean and
/// nod of the ride, `roll` about its forward axis) and carries the eye to
/// the mount; only then does the view turn by its yaw, about the car's
/// vertical through the eye, like a head turning.  So the screens of a
/// panorama share one eye and one ride and differ by the turn alone,
/// which keeps their seams exact; with no turn this is Drivey's camera.
fn mount_world(pose: &Pose, view: &View, roll: f64) -> DMat4 {
    let body = car_exterior(pose) * DMat4::from_rotation_x(pose.climb);
    // A roll about the view axis of a level camera is a turn about the
    // car's +y (the camera looks along it) the other way round.
    let roll = DMat4::from_rotation_y(-roll);
    let turn = DMat4::from_rotation_z(view.yaw);
    let tilt = if view.level { 0.0 } else { DEFAULT_TILT };
    match view.mount {
        Mount::Driver => {
            body * DMat4::from_rotation_x(pose.pitch * PI)
                * DMat4::from_rotation_y(pose.tilt * PI)
                * DMat4::from_translation(DVec3::new(0.0, 0.0, 1.0))
                * roll
                * turn
                * DMat4::from_rotation_x(PI * (0.5 + tilt))
        }
        Mount::Hood => {
            // three.js Euler XYZ with rotation.x and rotation.z set: the
            // pitch, then the lean as a roll about the view axis, which for
            // a camera looking along +y is a turn about +y.
            body * DMat4::from_translation(DVec3::new(0.0, 3.0, 0.5))
                * DMat4::from_rotation_x(pose.pitch * PI)
                * DMat4::from_rotation_y(pose.tilt * PI)
                * roll
                * turn
                * DMat4::from_rotation_x(FRAC_PI_2)
        }
        Mount::Chase => {
            body * DMat4::from_translation(DVec3::new(0.0, -5.0, 2.0))
                * roll
                * turn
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
    car_exterior(pose) * DMat4::from_rotation_x(pose.climb) * DMat4::from_rotation_y(pose.roll)
}

/// The view matrix (world → camera space).
pub fn view_matrix(pose: &Pose, view: &View) -> DMat4 {
    camera_world(pose, view).inverse()
}

/// Projection for the GPU (y up, depth 0..1 as wgpu wants): reverse-z with
/// an infinite far plane (depth 1 at the near plane, 0 at infinity), for
/// precision over 0.05 m … 100 km.
pub fn projection(fov_y: f64, aspect: f64) -> DMat4 {
    glam::dcamera::rh::proj::directx::perspective_infinite_reverse(fov_y, aspect, NEAR)
}

/// The OpenGL projection Drivey.js used, kept only for the shader's
/// `screenZ` (clip z before the divide), which drives fade and bulge.
pub fn gl_projection(fov_y: f64, aspect: f64) -> DMat4 {
    glam::dcamera::rh::proj::opengl::perspective(fov_y, aspect, NEAR, FAR)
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

    /// The direction, in the world, of a screen's left (`side` −1) or right
    /// (+1) edge at the horizon.
    fn edge(pose: &Pose, view: &View, aspect: f64, side: f64) -> DVec3 {
        let half = horizontal_fov(view.fov_y, aspect) / 2.0;
        camera_world(pose, view).transform_vector3(DVec3::new(side * half.sin(), 0.0, -half.cos()))
    }

    /// A screen's point at `x` across (in half heights, its edges at ±aspect)
    /// and `y` up, on its own plane, in the world.
    fn on_screen(pose: &Pose, v: &View, x: f64, y: f64) -> DVec3 {
        let focal = 1.0 / (v.fov_y / 2.0).tan();
        camera_world(pose, v).transform_point3(DVec3::new(x, y, -focal))
    }

    #[test]
    fn panorama_views_tile_the_field_of_view() {
        let pose = Pose::new(DVec2::ZERO, FRAC_PI_2); // heading +y
        let views = |p: &Panorama| {
            [ScreenRole::Left, ScreenRole::Middle, ScreenRole::Right]
                .map(|r| r.view(Mount::Driver, Some(p)).unwrap())
        };
        // Two square screens (90° wide each at 90°) stay under the limit:
        // Drivey's own field of view, the right screen turned by 90°.
        let pair = Panorama::new(None, 1.0, Some(1.0));
        assert!((pair.fov_y - FOV_Y_DEGREES.to_radians()).abs() < 1e-12);
        let r = pair.right.unwrap();
        assert!((r.yaw + FRAC_PI_2).abs() < 1e-12);
        assert!((r.fov_y - pair.fov_y).abs() < 1e-12);
        assert_eq!(pair.left, None);
        // Three 16:9 screens would span 364° at 90°: the shared field of
        // view narrows until they span the limit, and no more.
        let wide = 16.0 / 9.0;
        let three = Panorama::new(Some(wide), wide, Some(wide));
        assert!((three.span.to_degrees() - PANORAMA_MAX_DEGREES).abs() < 1e-6);
        assert!(three.fov_y < FOV_Y_DEGREES.to_radians());
        let [left, middle, right] = views(&three);
        // All level and upright; identical screens share one field of view.
        for v in [&left, &middle, &right] {
            assert!((v.fov_y - three.fov_y).abs() < 1e-12);
            let fwd = camera_world(&pose, v).transform_vector3(DVec3::NEG_Z);
            assert!(fwd.z.abs() < 1e-9, "{fwd}");
            let up = camera_world(&pose, v).transform_vector3(DVec3::Y);
            assert!((up.z - 1.0).abs() < 1e-9, "{up}");
        }
        assert!(
            ScreenRole::Blank
                .view(Mount::Driver, Some(&three))
                .is_none()
        );
        // The seams are exact: each neighbour's inner edge is the middle
        // screen's edge, the same points in space all the way up and down,
        // also for screens of different shapes (an ultrawide between a
        // 16:9 and a 4:3 screen).
        for (l, m, r) in [(wide, wide, wide), (wide, 32.0 / 9.0, 4.0 / 3.0)] {
            let p = Panorama::new(Some(l), m, Some(r));
            let [left, middle, right] = views(&p);
            assert!(p.span <= PANORAMA_MAX_DEGREES.to_radians() + 1e-9);
            let eye = camera_world(&pose, &middle).transform_point3(DVec3::ZERO);
            for (side, v, aspect) in [(1.0, &right, r), (-1.0, &left, l)] {
                let gap = edge(&pose, &middle, m, side).distance(edge(&pose, v, aspect, -side));
                assert!(gap < 1e-9, "{l} {m} {r}");
                for height in [-0.8, -0.3, 0.5, 0.9] {
                    // Points on the two screens' planes, seen from the eye.
                    let a = on_screen(&pose, &middle, side * m, height) - eye;
                    let b = on_screen(&pose, v, -side * aspect, height) - eye;
                    assert!(a.distance(b) < 1e-9, "{l} {m} {r}");
                }
            }
        }
        let fwd_l = camera_world(&pose, &left).transform_vector3(DVec3::NEG_Z);
        let left_yaw = three.left.unwrap().yaw;
        assert!((fwd_l.angle_between(DVec3::Y) - left_yaw).abs() < 1e-9 && fwd_l.x < 0.0);
        // One screen keeps Drivey's tilt and field of view.
        assert_eq!(
            ScreenRole::Middle.view(Mount::Driver, None),
            Some(View::plain(Mount::Driver))
        );
        assert_eq!(ScreenRole::Blank.view(Mount::Driver, None), None);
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

    /// A pose with every motion at once: climbing, leaning, nodding,
    /// rolled.
    fn moving_pose() -> Pose {
        Pose {
            tilt: 0.03,
            pitch: -0.02,
            roll: 0.4,
            height: 2.0,
            climb: 0.1,
            ..Pose::new(DVec2::new(5.0, -3.0), 0.7)
        }
    }

    #[test]
    fn one_screen_is_drivey_s_camera_as_before() {
        // The composition before panoramas turned about the eye: the turn
        // was applied to the car, the roll about the camera's own axis.
        let old = |pose: &Pose, mount: Mount| {
            let exterior = car_exterior(pose) * DMat4::from_rotation_x(pose.climb);
            let m = match mount {
                Mount::Driver => {
                    exterior
                        * DMat4::from_rotation_x(pose.pitch * PI)
                        * DMat4::from_rotation_y(pose.tilt * PI)
                        * DMat4::from_translation(DVec3::new(0.0, 0.0, 1.0))
                        * DMat4::from_rotation_x(PI * (0.5 + DEFAULT_TILT))
                }
                Mount::Hood => {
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
            };
            m * DMat4::from_rotation_z(pose.roll)
        };
        let pose = moving_pose();
        for mount in [Mount::Driver, Mount::Hood, Mount::Chase] {
            let now = camera_world(&pose, &View::plain(mount));
            assert!(now.abs_diff_eq(old(&pose, mount), 1e-12), "{mount:?}");
        }
    }

    #[test]
    fn panorama_seams_hold_while_the_car_moves() {
        let pose = moving_pose();
        let wide = 16.0 / 9.0;
        let (l, m, r) = (wide, 32.0 / 9.0, 4.0 / 3.0);
        let p = Panorama::new(Some(l), m, Some(r));
        for mount in [Mount::Driver, Mount::Hood, Mount::Chase] {
            let [left, middle, right] = [ScreenRole::Left, ScreenRole::Middle, ScreenRole::Right]
                .map(|role| role.view(mount, Some(&p)).unwrap());
            // One eye for all three.
            let eye = |v: &View| camera_world(&pose, v).transform_point3(DVec3::ZERO);
            assert!(eye(&left).distance(eye(&middle)) < 1e-9, "{mount:?}");
            assert!(eye(&right).distance(eye(&middle)) < 1e-9, "{mount:?}");
            // The edges meet, whatever the ride does.
            for (side, v, aspect) in [(1.0, &right, r), (-1.0, &left, l)] {
                let gap = edge(&pose, &middle, m, side).distance(edge(&pose, v, aspect, -side));
                assert!(gap < 1e-9, "{mount:?}");
            }
        }
    }

    #[test]
    fn view_is_the_inverse_and_projection_is_reverse_z() {
        let pose = Pose::new(DVec2::new(3.0, 4.0), 1.0);
        let v = view_matrix(&pose, &View::plain(Mount::Driver));
        let p = v.transform_point3(
            camera_world(&pose, &View::plain(Mount::Driver)).transform_point3(DVec3::ZERO),
        );
        assert!(close(p, DVec3::ZERO));
        let proj = projection(FOV_Y_DEGREES.to_radians(), 16.0 / 9.0);
        let near = proj * DVec4::new(0.0, 0.0, -NEAR, 1.0);
        let far = proj * DVec4::new(0.0, 0.0, -1e6, 1.0);
        assert!((near.z / near.w - 1.0).abs() < 1e-9);
        assert!(far.z / far.w < 1e-6);
        // The GL clip z grows with distance and is about the distance.
        let gl = gl_projection(FOV_Y_DEGREES.to_radians(), 1.0) * DVec4::new(0.0, 0.0, -100.0, 1.0);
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
