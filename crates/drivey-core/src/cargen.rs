//! The procedural car: a dozen boxes, four wheels and some trim, with
//! random proportions.  Port of Drivey.js `buildCar.js`.
//!
//! The JavaScript builds the car in a frame where x is lateral, y is up
//! and z runs from the nose (0) to the tail, then rotates it so that the
//! car heads along +y with z up, and scales it by 1.5.  The mesh here is
//! produced directly in that car frame: x to the right, +y ahead (the nose
//! at the origin, the body behind it), z up, metres.

use std::f64::consts::{FRAC_PI_2, TAU};

use glam::{DVec2, DVec3};

use crate::math::lerp;
use crate::mesh::{MeshData, Vertex};

/// A generated car, in car space.
#[derive(Debug, Clone, Default)]
pub struct CarModel {
    /// Body, trim, lights and wheels.
    pub opaque: MeshData,
    /// The windows (alpha 0.4), drawn with the transparent pipeline.
    pub windows: MeshData,
}

/// Overall scale of the model.
const SCALE: f64 = 1.5;

/// JS model coordinates `(x lateral, y up, z profile)` → car space.
fn to_car(p: DVec3) -> [f32; 3] {
    [
        (p.x * SCALE) as f32,
        (-p.z * SCALE) as f32,
        (p.y * SCALE) as f32,
    ]
}

/// Eight corners of a box: outer/inner × front/rear × top/bottom, in JS
/// model coordinates.
#[derive(Debug, Clone, Copy)]
struct Box8 {
    o_tf: DVec3,
    o_bf: DVec3,
    o_tr: DVec3,
    o_br: DVec3,
    i_tf: DVec3,
    i_bf: DVec3,
    i_tr: DVec3,
    i_br: DVec3,
}

/// `createBoxes`: a box whose profile corners are `tf`, `bf`, `tr`, `br`
/// (x = position along the car, y = height) and whose lateral extent at
/// each corner comes from the slope functions (so the six faces stay
/// planar).  With `reflect`, also the mirror image across the centre
/// line.
fn boxes(
    tf: DVec2,
    bf: DVec2,
    tr: DVec2,
    br: DVec2,
    outer: &dyn Fn(DVec2) -> f64,
    inner: Option<&dyn Fn(DVec2) -> f64>,
    reflect: bool,
) -> Vec<Box8> {
    let default_inner = |v: DVec2| -outer(v);
    let inner: &dyn Fn(DVec2) -> f64 = match inner {
        Some(f) => f,
        None => &default_inner,
    };
    let corner = |slope: &dyn Fn(DVec2) -> f64, v: DVec2| DVec3::new(slope(v), v.y, v.x);
    let mut out = vec![Box8 {
        o_tf: corner(outer, tf),
        o_bf: corner(outer, bf),
        o_tr: corner(outer, tr),
        o_br: corner(outer, br),
        i_tf: corner(inner, tf),
        i_bf: corner(inner, bf),
        i_tr: corner(inner, tr),
        i_br: corner(inner, br),
    }];
    if reflect {
        let mirrored_outer = |v: DVec2| -inner(v);
        let mirrored_inner = |v: DVec2| -outer(v);
        out.extend(boxes(
            tf,
            bf,
            tr,
            br,
            &mirrored_outer,
            Some(&mirrored_inner),
            false,
        ));
    }
    out
}

/// Append a box as twelve triangles.
fn emit_box(b: &Box8, shade: f64, alpha: f64, out: &mut MeshData) {
    let quads = [
        [b.o_tf, b.o_bf, b.o_br, b.o_tr],
        [b.i_tf, b.i_tr, b.i_br, b.i_bf],
        [b.o_tf, b.o_tr, b.i_tr, b.i_tf],
        [b.o_bf, b.i_bf, b.i_br, b.o_br],
        [b.o_tf, b.i_tf, b.i_bf, b.o_bf],
        [b.o_tr, b.o_br, b.i_br, b.i_tr],
    ];
    for q in quads {
        emit_quad(q, shade, alpha, out);
    }
}

fn vertex(p: DVec3, shade: f64, alpha: f64) -> Vertex {
    Vertex {
        pos: to_car(p),
        shade: shade as f32,
        alpha: alpha as f32,
        fade: 0.0,
        bulge: 0.0,
        blink: 0.0,
        id: 0,
    }
}

fn emit_quad(q: [DVec3; 4], shade: f64, alpha: f64, out: &mut MeshData) {
    let v = |p| vertex(p, shade, alpha);
    out.vertices
        .extend([v(q[0]), v(q[1]), v(q[2]), v(q[0]), v(q[2]), v(q[3])]);
}

/// A closed cylinder along the JS y axis (three.js `CylinderBufferGeometry`
/// with 30 segments), transformed by `place` into JS model coordinates.
fn emit_cylinder(
    radius: f64,
    height: f64,
    shade: f64,
    place: &dyn Fn(DVec3) -> DVec3,
    out: &mut MeshData,
) {
    const SEGMENTS: usize = 30;
    let ring = |i: usize, y: f64| {
        let a = i as f64 / SEGMENTS as f64 * TAU;
        place(DVec3::new(radius * a.sin(), y, radius * a.cos()))
    };
    let (top, bottom) = (height / 2.0, -height / 2.0);
    let (c_top, c_bottom) = (
        place(DVec3::new(0.0, top, 0.0)),
        place(DVec3::new(0.0, bottom, 0.0)),
    );
    for i in 0..SEGMENTS {
        let (a0, a1) = (ring(i, top), ring(i + 1, top));
        let (b0, b1) = (ring(i, bottom), ring(i + 1, bottom));
        emit_quad([a0, b0, b1, a1], shade, 1.0, out);
        let v = |p| vertex(p, shade, 1.0);
        out.vertices
            .extend([v(c_top), v(a0), v(a1), v(c_bottom), v(b1), v(b0)]);
    }
}

/// Build a car with random proportions from `rng`.
pub fn build_car(rng: &mut fastrand::Rng) -> CarModel {
    let mut rand = |mag: f64, offset: f64| offset + mag * rng.f64();
    let wheel_radius = rand(0.05, 0.25);
    let hubcap_radius = wheel_radius * 0.6;
    let wheel_thickness = wheel_radius * 0.5;
    let hubcap_thickness = wheel_radius * 0.55;
    let ground_clearance = wheel_radius * 0.8;
    let column_thickness = 0.05;
    let column_nudge = DVec2::new(column_thickness, 0.0);
    let roof_thickness = 0.025;
    let is_coupe = rand(1.0, 0.0) > 0.5;
    let has_tailgate = is_coupe || rand(1.0, 0.0) > 0.5;
    let is_convertible = !has_tailgate && rand(1.0, 0.0) > 0.5;
    let is_suv = has_tailgate && rand(1.0, 0.0) > 0.5;

    let pillar_spacings = [
        rand(0.1, wheel_radius * 2.0 + 0.1),
        rand(if is_coupe { 0.2 } else { 0.1 }, 0.7),
        if is_coupe { 0.0 } else { rand(0.1, 0.5) },
        rand(
            if has_tailgate && !is_coupe { 0.2 } else { 0.1 },
            wheel_radius * 2.0 + 0.1,
        ),
    ];

    let cabin_width = rand(0.3, 0.9);
    let roof_width = rand(0.3, 0.7) * cabin_width;
    let hood_height = rand(0.0125, 0.0);
    let cabin_height1 = rand(0.0125, 0.02 + wheel_radius * 2.0 - ground_clearance);
    let cabin_height2 = rand(0.0125, 0.1);
    let roof_height = rand(0.125, 0.2);
    let front_windshield_taper = rand(0.8, 0.05);
    let rear_windshield_taper =
        front_windshield_taper.min(rand(if has_tailgate { 0.2 } else { 0.3 }, 0.0));
    let front_overhang = rand(0.7, 0.1);
    let rear_overhang = rand(0.7, 0.1);
    let bottom_taper = rand(0.1, 0.0);

    let car_color = 0.075;
    let mut frame: Vec<Box8> = Vec::new();
    let mut windows: Vec<Box8> = Vec::new();
    let body_slope = move |_v: DVec2| cabin_width / 2.0;
    let roof_slope = move |_v: DVec2| roof_width / 2.0;

    // Frame bottom.
    let a = DVec2::new(bottom_taper, ground_clearance);
    let b = DVec2::new(a.x + pillar_spacings[0], ground_clearance);
    let c = DVec2::new(b.x + pillar_spacings[1], ground_clearance);
    let d = DVec2::new(c.x + pillar_spacings[2], ground_clearance);
    let e = DVec2::new(d.x + pillar_spacings[3] - bottom_taper, ground_clearance);

    // Frame middle.
    let f = DVec2::new(a.x - bottom_taper, a.y + cabin_height1);
    let g = DVec2::new(b.x, b.y + cabin_height1);
    let h = DVec2::new(c.x, c.y + cabin_height1);
    let i = DVec2::new(d.x, d.y + cabin_height1);
    let j = DVec2::new(e.x + bottom_taper, e.y + cabin_height1);

    frame.extend(boxes(f, a, g, b, &body_slope, None, false));
    frame.extend(boxes(g, b, h, c, &body_slope, None, false));
    frame.extend(boxes(h, c, i, d, &body_slope, None, false));
    frame.extend(boxes(i, d, j, e, &body_slope, None, false));

    // Frame top.
    let k = DVec2::new(f.x, f.y + hood_height);
    let l = DVec2::new(g.x, g.y + hood_height + cabin_height2);
    let m = DVec2::new(h.x, h.y + hood_height + cabin_height2);
    let n = DVec2::new(i.x, i.y + hood_height + cabin_height2);
    let o = DVec2::new(j.x, j.y + hood_height + cabin_height2);

    frame.extend(boxes(k, f, l, g, &body_slope, None, false));
    frame.extend(boxes(l, g, m, h, &body_slope, None, false));
    frame.extend(boxes(m, h, n, i, &body_slope, None, false));
    frame.extend(boxes(n, i, o, j, &body_slope, None, false));

    // Roof.
    let p = DVec2::new(
        l.x + front_windshield_taper * pillar_spacings[1],
        l.y + roof_height,
    );
    let q = DVec2::new(m.x, m.y + roof_height);
    let r = DVec2::new(
        if has_tailgate {
            n.x
        } else {
            n.x - rear_windshield_taper
        },
        n.y + roof_height,
    );
    let s = DVec2::new(
        o.x - rear_windshield_taper,
        if has_tailgate { o.y + roof_height } else { o.y },
    );

    let t = DVec2::new(p.x + column_thickness, p.y + roof_thickness);
    let u = DVec2::new(q.x, q.y + roof_thickness);
    let v = DVec2::new(
        r.x + if has_tailgate { 0.0 } else { -column_thickness },
        r.y + roof_thickness,
    );
    let w = DVec2::new(
        s.x + if has_tailgate { -column_thickness } else { 0.0 },
        s.y + roof_thickness,
    );
    let _ = u;

    // Column bar vertices.
    let l2 = l + column_nudge;
    let m2 = m + column_nudge;
    let n2 = if has_tailgate {
        n + column_nudge
    } else {
        n - column_nudge
    };
    let o2 = o - column_nudge;
    let p2 = p + column_nudge;
    let q2 = q + column_nudge;
    let r2 = if has_tailgate {
        r + column_nudge
    } else {
        r - column_nudge
    };
    let s2 = s - column_nudge;

    // Greenhouse.
    let greenhouse_outer =
        move |v: DVec2| lerp(cabin_width, roof_width, (v.y - l.y) / roof_height) / 2.0;
    let greenhouse_inner = move |v: DVec2| greenhouse_outer(v) - column_thickness;

    frame.extend(boxes(
        p,
        l,
        p2,
        l2,
        &greenhouse_outer,
        Some(&greenhouse_inner),
        true,
    ));
    windows.extend(boxes(p2, l2, p2, l2, &greenhouse_inner, None, false));

    if is_convertible {
        frame.extend(boxes(p, t, p2, t, &greenhouse_outer, None, false));
    } else {
        frame.extend(boxes(
            q,
            m,
            q2,
            m2,
            &greenhouse_outer,
            Some(&greenhouse_inner),
            true,
        ));
        frame.extend(boxes(
            r,
            n,
            r2,
            n2,
            &greenhouse_outer,
            Some(&greenhouse_inner),
            true,
        ));
        frame.extend(boxes(
            s,
            o,
            s2,
            o2,
            &greenhouse_outer,
            Some(&greenhouse_inner),
            true,
        ));

        windows.extend(boxes(
            p2,
            l2,
            q,
            m,
            &greenhouse_inner,
            Some(&greenhouse_inner),
            true,
        ));
        windows.extend(boxes(
            q2,
            m2,
            r,
            n,
            &greenhouse_inner,
            Some(&greenhouse_inner),
            true,
        ));

        if has_tailgate {
            frame.extend(boxes(t, p, w, s, &roof_slope, None, false));
            windows.extend(boxes(s, o, s, o, &greenhouse_inner, None, false));
            windows.extend(boxes(
                r2,
                n2,
                s2,
                o2,
                &greenhouse_inner,
                Some(&greenhouse_inner),
                true,
            ));
        } else {
            frame.extend(boxes(t, p, v, r, &roof_slope, None, false));
            windows.extend(boxes(r, n, r, n, &greenhouse_inner, None, false));
        }
    }

    // Axles.
    let mut front_wheel_pos = a;
    front_wheel_pos.x += wheel_radius + front_overhang * (pillar_spacings[0] - wheel_radius * 2.0);
    let mut rear_wheel_pos = e;
    rear_wheel_pos.x -=
        wheel_radius + rear_overhang * (pillar_spacings[3] - wheel_radius * 2.0 - bottom_taper);

    // Undercarriage.
    let under_slope = move |_v: DVec2| (cabin_width / 2.0) * 0.7;
    frame.extend(boxes(
        a,
        DVec2::new(front_wheel_pos.x, front_wheel_pos.y - 0.1),
        e,
        DVec2::new(rear_wheel_pos.x, rear_wheel_pos.y - 0.1),
        &under_slope,
        None,
        false,
    ));

    let mut opaque = MeshData::default();
    let mut window_mesh = MeshData::default();
    for b in &frame {
        emit_box(b, car_color, 1.0, &mut opaque);
    }
    for b in &windows {
        emit_box(b, car_color, 0.4, &mut window_mesh);
    }

    // Fenders.
    let fender_slope = move |_v: DVec2| cabin_width / 2.0 + 0.01;
    let fender = |front: DVec2, bottom: DVec2, dx0: f64, dx1: f64| {
        boxes(
            DVec2::new(front.x + dx0, front.y - cabin_height1 * 0.5),
            DVec2::new(bottom.x + dx0, bottom.y - 0.01),
            DVec2::new(front.x + dx1, front.y - cabin_height1 * 0.5),
            DVec2::new(bottom.x + dx1, bottom.y - 0.01),
            &fender_slope,
            None,
            false,
        )
    };
    for b in fender(f, a, -0.02, 0.05)
        .iter()
        .chain(fender(j, e, -0.05, 0.02).iter())
    {
        emit_box(b, car_color + 0.05, 1.0, &mut opaque);
    }

    // Mirrors.
    let mirror_outer = move |v: DVec2| body_slope(v) + 0.15;
    let mirror_inner = move |v: DVec2| body_slope(v) - 0.01;
    for b in boxes(
        DVec2::new(l.x, l.y + 0.1),
        l,
        DVec2::new(l2.x, l2.y + 0.1),
        l2,
        &mirror_outer,
        Some(&mirror_inner),
        true,
    ) {
        emit_box(&b, car_color, 1.0, &mut opaque);
    }

    // Headlights and tail lights.
    let light_outer = move |_v: DVec2| (cabin_width / 2.0) * 0.7;
    let light_inner = move |_v: DVec2| cabin_width / 2.0 + 0.01;
    let lights = |top: DVec2, bottom: DVec2, dx0: f64, dx1: f64| {
        boxes(
            DVec2::new(top.x + dx0, top.y - cabin_height1 * 0.5),
            DVec2::new(bottom.x + dx0, bottom.y - 0.01),
            DVec2::new(top.x + dx1, top.y - cabin_height1 * 0.5),
            DVec2::new(bottom.x + dx1, bottom.y - 0.01),
            &light_outer,
            Some(&light_inner),
            true,
        )
    };
    for b in lights(k, f, -0.01, 0.05) {
        emit_box(&b, 1.0, 1.0, &mut opaque);
    }
    for b in lights(o, j, -0.05, 0.01) {
        emit_box(&b, 0.75, 1.0, &mut opaque);
    }

    // Antenna.
    let antenna_tip = (p - l) * 0.5 + p;
    let antenna_inner = move |v: DVec2| greenhouse_outer(v) - 0.01;
    for b in boxes(
        DVec2::new(antenna_tip.x - 0.01, antenna_tip.y),
        DVec2::new(p.x - 0.01, p.y),
        antenna_tip,
        p,
        &greenhouse_outer,
        Some(&antenna_inner),
        false,
    ) {
        emit_box(&b, car_color, 1.0, &mut opaque);
    }

    // Licence plates.
    let plate_slope = |_v: DVec2| 0.1;
    let front_plate_top = DVec2::new(f.x - 0.02, f.y - cabin_height1 * 0.5);
    let front_plate_bottom = DVec2::new(front_plate_top.x, front_plate_top.y - 0.1);
    let rear_plate_top = DVec2::new(j.x + 0.01, j.y - 0.15);
    let rear_plate_bottom = DVec2::new(j.x + 0.01, j.y - 0.05);
    for b in boxes(
        front_plate_top,
        front_plate_bottom,
        front_plate_top,
        front_plate_bottom,
        &plate_slope,
        None,
        false,
    )
    .iter()
    .chain(
        boxes(
            rear_plate_top,
            rear_plate_bottom,
            rear_plate_top,
            rear_plate_bottom,
            &plate_slope,
            None,
            false,
        )
        .iter(),
    ) {
        emit_box(b, 0.2, 1.0, &mut opaque);
    }

    // Wheels: a tyre and a hubcap, axle along x (`rotation.z = π/2`).
    let side_x = cabin_width / 2.0 - 0.05;
    let wheel_at = |x: f64, z: f64| {
        move |p: DVec3| {
            // Rz(π/2): (x, y, z) → (−y, x, z), then translate.
            DVec3::new(-p.y + x, p.x + wheel_radius, p.z + z)
        }
    };
    for (x, z) in [
        (side_x, front_wheel_pos.x),
        (-side_x, front_wheel_pos.x),
        (side_x, rear_wheel_pos.x),
        (-side_x, rear_wheel_pos.x),
    ] {
        let place = wheel_at(x, z);
        emit_cylinder(wheel_radius, wheel_thickness, 0.1, &place, &mut opaque);
        emit_cylinder(
            hubcap_radius,
            hubcap_thickness,
            car_color,
            &place,
            &mut opaque,
        );
    }
    if is_suv {
        // On the tailgate, axle along the car (`rotation.y = π/2` after
        // the `rotation.z = π/2` of the wheel it is cloned from).
        let spare = move |p: DVec3| {
            let r = DVec3::new(-p.y, p.x, p.z);
            let r = DVec3::new(r.z, r.y, -r.x);
            DVec3::new(
                r.x + cabin_width * 0.05,
                r.y + j.y - wheel_radius * 0.5,
                r.z + j.x + wheel_thickness * 0.5,
            )
        };
        emit_cylinder(wheel_radius, wheel_thickness, 0.1, &spare, &mut opaque);
        emit_cylinder(
            hubcap_radius,
            hubcap_thickness,
            car_color,
            &spare,
            &mut opaque,
        );
    }

    let _ = FRAC_PI_2;
    CarModel {
        opaque,
        windows: window_mesh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cars_have_plausible_shapes_and_are_deterministic() {
        for seed in 0..40 {
            let car = build_car(&mut fastrand::Rng::with_seed(seed));
            assert!(car.opaque.triangle_count() > 300, "seed {seed}");
            assert!(car.windows.triangle_count() > 10, "seed {seed}");
            assert!(car.windows.vertices.iter().all(|v| v.alpha == 0.4));
            let mut min = DVec3::INFINITY;
            let mut max = DVec3::NEG_INFINITY;
            for v in car.opaque.vertices.iter().chain(&car.windows.vertices) {
                let p = DVec3::new(v.pos[0].into(), v.pos[1].into(), v.pos[2].into());
                min = min.min(p);
                max = max.max(p);
            }
            // Nose at the origin, body behind it, right-side up, 1.4–2.5 m
            // wide, 2.5–7 m long, under 2.5 m tall.
            assert!(
                max.y <= 0.1 && min.y > -7.0 && min.y < -2.5,
                "seed {seed}: {min} {max}"
            );
            assert!(
                (max.x + min.x).abs() < 0.05,
                "seed {seed}: asymmetric {min} {max}"
            );
            assert!(
                max.x - min.x > 1.3 && max.x - min.x < 2.6,
                "seed {seed}: {min} {max}"
            );
            assert!(
                min.z > -0.2 && max.z > 1.0 && max.z < 2.6,
                "seed {seed}: {min} {max}"
            );
            let again = build_car(&mut fastrand::Rng::with_seed(seed));
            assert_eq!(again.opaque, car.opaque);
        }
        let a = build_car(&mut fastrand::Rng::with_seed(1));
        let b = build_car(&mut fastrand::Rng::with_seed(2));
        assert_ne!(a.opaque.vertices.len(), b.opaque.vertices.len());
    }
}
