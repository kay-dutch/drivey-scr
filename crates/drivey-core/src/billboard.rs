//! Pictures on the City's billboards: ads for the author's other screen
//! savers (Alien Aquarium, Matrix Dreams, NoSignal, SPACE27), green signs
//! to the other scenes, now and then a clock, and on the other boards a
//! tree, a snowman or a greeting in the festive season, or made-up ads
//! for roadside places the rest of the year.  Flat coloured shapes in the Cartoon look
//! (lit by lamps along the top after sunset), the boards' own dark in
//! the others.  The boards are the level's own (a wide box high on a
//! feature); the clocks' digits are models posed each frame.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use crate::camera::Pose;
use crate::cargen::CarModel;
use crate::level::{Item, Level, PartKind};
use crate::mesh::{MeshData, Scenery, Star};
use crate::paths::offset_sample;
use crate::road::Road;
use crate::shapes::Mesh;

/// Whether `level` gets pictures on its billboards.
pub fn runs_on(level: &Level) -> bool {
    level.name == "The City"
}

/// The colours a board may carry (the shader's `board_colour`, blink 222
/// to 237): white, red, yellow, blue, bright green, sign green, orange,
/// brown, cyan, ink, magenta, grey, purple, dark green, pale green, pink.
const WHITE: u8 = 0;
const RED: u8 = 1;
const YELLOW: u8 = 2;
const BLUE: u8 = 3;
const GREEN: u8 = 4;
const SIGN_GREEN: u8 = 5;
/// The clock's LED colour: the shader shows it in full by day, when the
/// other colours are muted.
const ORANGE: u8 = 6;
const BROWN: u8 = 7;
const CYAN: u8 = 8;
const INK: u8 = 9;
const MAGENTA: u8 = 10;
const GREY: u8 = 11;
const PURPLE: u8 = 12;
const DARK_GREEN: u8 = 13;
const PALE_GREEN: u8 = 14;
const PINK: u8 = 15;

/// The blink value of board colour `c`.
pub(crate) fn blink(c: u8) -> f32 {
    (222.0 + f32::from(c)) / 255.0
}

/// The blink value of board colour `c` on a screen that shines by day too
/// (blink 174 to 189; the blimp's).
pub(crate) fn screen_blink(c: u8) -> f32 {
    (174.0 + f32::from(c)) / 255.0
}

/// A board's face, metres: pictures are drawn in (u, v) from its lower
/// left corner as its viewer sees it, inside a dark frame.
pub(crate) const BOARD: (f64, f64) = (6.0, 4.0);
const FRAME: f64 = 0.1;
/// How far in front of the face each layer of a picture stands, metres
/// (the boards are 0.2 m thick).
const FACE: f64 = 0.1;
const LAYER: f64 = 0.02;
/// The lamps lighting a board: across its top, out in front on arms.
const LAMPS: [f64; 3] = [1.0, 3.0, 5.0];
const LAMP_OUT: f64 = 0.6;
const LAMP_SIZE: f32 = 0.5;
/// The boards' own shade (the level's ground shade).
const SHADE: f64 = 0.05;

/// What a board shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// An ad for Alien Aquarium.
    AlienAquarium,
    /// An ad for Matrix Dreams.
    MatrixDreams,
    /// An ad for NoSignal.
    NoSignal,
    /// An ad for SPACE27.
    Space27,
    /// A green sign to one of the other scenes ([`PLACES`]), with how far.
    Sign(usize, u32),
    /// The local time.
    Clock,
    /// A festive tree.
    Tree,
    /// A snowman.
    Snowman,
    /// A festive greeting.
    Greeting,
    /// A made-up ad: an all-night diner.
    Diner,
    /// A made-up ad: a drive-in cinema.
    DriveIn,
    /// A made-up ad: a radio station.
    Radio,
    /// A made-up ad: a motel.
    Motel,
}

/// The made-up ads, shown in turn on the boards the festive pictures
/// take in season.
pub(crate) const MADE_UP: [Show; 4] = [Show::Diner, Show::DriveIn, Show::Radio, Show::Motel];

/// One board in this many shows the time; of the others, this share
/// shows a sign.
const CLOCK_EVERY: usize = 9;
const SIGNS: f64 = 0.27;

/// The other scenes the signs point to, a line or two each.
pub const PLACES: [(&str, &str); 6] = [
    ("INDUSTRIAL", "ZONE"),
    ("CLIFFSIDE", "BEACH"),
    ("OVERPASS", ""),
    ("THE", "TUNNEL"),
    ("INDIAN", "PACIFIC"),
    ("DEEP DARK", "NIGHT"),
];

/// One billboard: the middle of its face on the ground, the road's
/// heading there (its front faces back along it, toward the traffic
/// coming), the height of its middle, and what it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Board {
    /// The board's middle, on the ground.
    pub at: DVec2,
    /// The road's heading there, radians.
    pub heading: f64,
    /// Height of the board's middle, metres.
    pub height: f64,
    /// What it shows.
    pub show: Show,
}

/// The billboards of `level` along `road` (its features' wide boxes high
/// up), each with its picture, the same for the same `seed`.  Of the
/// boards that are neither clocks nor signs, about half show festive
/// pictures when `festive`, made-up ads otherwise.
pub fn boards(level: &Level, road: &Road, seed: u64, festive: bool) -> Vec<Board> {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0xB111);
    let length = road.length().max(1.0);
    let mut places: Vec<(f64, DVec2, f64, f64)> = Vec::new();
    let features = level.items.iter().filter_map(|item| match item {
        Item::Feature(f) => Some(f),
        _ => None,
    });
    for feature in features {
        let Some(part) = feature
            .parts
            .iter()
            .find(|p| p.kind == PartKind::Box && p.width >= 4.0 && p.height >= 3.0 && p.y >= 5.0)
        else {
            continue;
        };
        // As the modeller lays out a feature's boxes (dash_params).
        let start = feature.start.map_or(0.0, |s| s / length) + part.z;
        let end = feature.end.map_or(1.0, |e| e / length) + part.z;
        let span = (part.length + feature.spacing) / length;
        if span <= 0.0 {
            continue;
        }
        let count = ((end - start) / span).floor().max(0.0) as usize;
        for i in 0..count {
            let t = start + i as f64 * span + part.length / length / 2.0;
            let s = offset_sample(road, t, part.x);
            places.push((
                t.rem_euclid(1.0),
                s.pos,
                s.angle,
                part.y + part.height / 2.0,
            ));
        }
    }
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut ads = 0;
    let mut made_up = rng.usize(..MADE_UP.len());
    places
        .into_iter()
        .enumerate()
        .map(|(k, (_, at, heading, height))| {
            let show = if k % CLOCK_EVERY == CLOCK_EVERY / 2 {
                Show::Clock
            } else if rng.f64() < SIGNS {
                Show::Sign(rng.usize(..PLACES.len()), rng.u32(3..40))
            } else if rng.bool() {
                if festive {
                    [Show::Tree, Show::Snowman, Show::Greeting][rng.usize(..3)]
                } else {
                    made_up += 1;
                    MADE_UP[made_up % MADE_UP.len()]
                }
            } else {
                ads += 1;
                [
                    Show::AlienAquarium,
                    Show::MatrixDreams,
                    Show::Space27,
                    Show::NoSignal,
                ][ads % 4]
            };
            Board {
                at,
                heading,
                height,
                show,
            }
        })
        .collect()
}

/// The pictures on `boards` (both faces of each), with the lamps lighting
/// them and their arms.
pub fn scenery(boards: &[Board], seed: u64) -> Scenery {
    let mut meshes = Vec::new();
    let mut lamps = Vec::new();
    for (k, board) in boards.iter().enumerate() {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xB0A2 ^ k as u64);
        let art = picture(board.show, &mut rng);
        let mut m = Mesh::new(SHADE);
        for face in [Face::front(board), Face::back(board)] {
            for tri in &art {
                let [a, b, c] = tri.corners.map(|p| face.at(p, tri.layer));
                m.tri_blink(a, b, c, blink(tri.colour));
            }
            for u in LAMPS {
                let base = face.at(DVec2::new(u, BOARD.1), 0);
                let lamp = base + face.out * LAMP_OUT + DVec3::Z * 0.35;
                m.tube(base, lamp, 0.04, 4, false);
                lamps.push(Star::lamp(lamp, LAMP_SIZE, 0));
            }
        }
        meshes.push(m.finish());
    }
    Scenery {
        meshes,
        lanterns: lamps,
        garlands: Vec::new(),
        rock: Vec::new(),
    }
}

/// One side of a board: where its picture's (u, v) lands in the world.
struct Face {
    middle: DVec3,
    right: DVec3,
    out: DVec3,
}

impl Face {
    /// The side facing the traffic coming along the road.
    fn front(board: &Board) -> Face {
        let along = DVec2::from_angle(board.heading);
        Face {
            middle: board.at.extend(board.height),
            right: -along.perp().extend(0.0),
            out: -along.extend(0.0),
        }
    }

    /// The side facing the other way.
    fn back(board: &Board) -> Face {
        let along = DVec2::from_angle(board.heading);
        Face {
            middle: board.at.extend(board.height),
            right: along.perp().extend(0.0),
            out: along.extend(0.0),
        }
    }

    /// The point (u, v) of the picture, on layer `layer`.
    fn at(&self, p: DVec2, layer: u8) -> DVec3 {
        self.middle
            + self.right * (p.x - BOARD.0 / 2.0)
            + DVec3::Z * (p.y - BOARD.1 / 2.0)
            + self.out * (FACE + LAYER * f64::from(layer + 1))
    }
}

/// A coloured triangle of a picture, in (u, v), on a layer (higher in
/// front).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tri {
    pub(crate) corners: [DVec2; 3],
    pub(crate) colour: u8,
    pub(crate) layer: u8,
}

/// A picture being drawn.
#[derive(Default)]
struct Art {
    tris: Vec<Tri>,
}

impl Art {
    fn tri(&mut self, a: DVec2, b: DVec2, c: DVec2, colour: u8, layer: u8) {
        self.tris.push(Tri {
            corners: [a, b, c],
            colour,
            layer,
        });
    }

    /// The rectangle from `lo` to `hi`.
    fn rect(&mut self, lo: DVec2, hi: DVec2, colour: u8, layer: u8) {
        let (a, b, c, d) = (lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y));
        self.tri(a, b, c, colour, layer);
        self.tri(a, c, d, colour, layer);
    }

    /// A filled polygon (convex, or star-shaped about its first point's
    /// centre `centre`).
    fn fan(&mut self, centre: DVec2, points: &[DVec2], colour: u8, layer: u8) {
        for i in 0..points.len() {
            self.tri(
                centre,
                points[i],
                points[(i + 1) % points.len()],
                colour,
                layer,
            );
        }
    }

    /// A disc of `r` about `c`.
    fn disc(&mut self, c: DVec2, r: f64, colour: u8, layer: u8) {
        let points: Vec<DVec2> = (0..20)
            .map(|i| c + DVec2::from_angle(f64::from(i) * TAU / 20.0) * r)
            .collect();
        self.fan(c, &points, colour, layer);
    }

    /// A ring between radii `r0` and `r1` about `c`.
    fn ring(&mut self, c: DVec2, r0: f64, r1: f64, colour: u8, layer: u8) {
        let n = 24;
        for i in 0..n {
            let (a, b) = (
                DVec2::from_angle(f64::from(i) * TAU / f64::from(n)),
                DVec2::from_angle(f64::from(i + 1) * TAU / f64::from(n)),
            );
            self.tri(c + a * r0, c + a * r1, c + b * r1, colour, layer);
            self.tri(c + a * r0, c + b * r1, c + b * r0, colour, layer);
        }
    }

    /// A ring between radii `r0` and `r1` about `c`, squashed upright by
    /// `squash` (a ring seen from a little above or below).
    fn oval_ring(&mut self, c: DVec2, r0: f64, r1: f64, squash: f64, colour: u8, layer: u8) {
        let n = 32;
        let at = |i: i32, r: f64| {
            let d = DVec2::from_angle(f64::from(i) * TAU / f64::from(n)) * r;
            c + DVec2::new(d.x, d.y * squash)
        };
        for i in 0..n {
            self.tri(at(i, r0), at(i, r1), at(i + 1, r1), colour, layer);
            self.tri(at(i, r0), at(i + 1, r1), at(i + 1, r0), colour, layer);
        }
    }

    /// The part of a ring between radii `r` about `c`, between the angles
    /// `a` (radians).
    fn arc(&mut self, c: DVec2, r: (f64, f64), a: (f64, f64), colour: u8, layer: u8) {
        let n = 10;
        let at = |i: i32, rad: f64| {
            c + DVec2::from_angle(a.0 + (a.1 - a.0) * f64::from(i) / f64::from(n)) * rad
        };
        for i in 0..n {
            self.tri(at(i, r.0), at(i, r.1), at(i + 1, r.1), colour, layer);
            self.tri(at(i, r.0), at(i + 1, r.1), at(i + 1, r.0), colour, layer);
        }
    }

    /// The top of a disc of `r` about `c` rising above the bottom of the
    /// frame, cut to the frame's sides.
    fn hill(&mut self, c: DVec2, r: f64, colour: u8, layer: u8) {
        let (lo, hi) = (FRAME, BOARD.0 - FRAME);
        let mut points: Vec<DVec2> = (0..=32)
            .map(|i| {
                let u = hi + (lo - hi) * f64::from(i) / 32.0;
                let dx = u - c.x;
                let top = c.y + (r * r - dx * dx).max(0.0).sqrt();
                DVec2::new(u, top.max(FRAME))
            })
            .collect();
        points.push(DVec2::new(lo, FRAME));
        points.push(DVec2::new(hi, FRAME));
        let centre = points.iter().copied().sum::<DVec2>() / points.len() as f64;
        self.fan(centre, &points, colour, layer);
    }

    /// Small stars scattered over the rectangle `lo` to `hi`.
    fn stars(&mut self, lo: DVec2, hi: DVec2, count: usize, rng: &mut fastrand::Rng, layer: u8) {
        for _ in 0..count {
            let p = lo + (hi - lo) * DVec2::new(rng.f64(), rng.f64());
            self.disc(p, 0.02 + rng.f64() * 0.025, WHITE, layer);
        }
    }

    /// A five-pointed star of `r` about `c`.
    fn star(&mut self, c: DVec2, r: f64, colour: u8, layer: u8) {
        let points: Vec<DVec2> = (0..10)
            .map(|k| {
                let a = PI / 2.0 + f64::from(k) * PI / 5.0;
                c + DVec2::from_angle(a) * if k % 2 == 0 { r } else { r * 0.42 }
            })
            .collect();
        self.fan(c, &points, colour, layer);
    }

    /// `text` in the block font, `px` metres a dot, centred on `u` with
    /// its baseline at `v`.
    fn text(&mut self, text: &str, u: f64, v: f64, px: f64, colour: u8, layer: u8) {
        let n = text.chars().count();
        let width = (6 * n).saturating_sub(1) as f64 * px;
        let mut x0 = u - width / 2.0;
        for ch in text.chars() {
            let rows = glyph(ch);
            for (r, row) in rows.iter().enumerate() {
                let y = v + (6 - r) as f64 * px;
                // Each run of dots in a row as one rectangle.
                let bytes = row.as_bytes();
                let mut c = 0;
                while c < bytes.len() {
                    if bytes[c] == b'#' {
                        let s = c;
                        while c < bytes.len() && bytes[c] == b'#' {
                            c += 1;
                        }
                        self.rect(
                            DVec2::new(x0 + s as f64 * px, y),
                            DVec2::new(x0 + c as f64 * px, y + px),
                            colour,
                            layer,
                        );
                    } else {
                        c += 1;
                    }
                }
            }
            x0 += 6.0 * px;
        }
    }

    /// `text` as [`Art::text`] on layer 3, over a dark outline a dot wide
    /// on layer 2, so that it reads over a busy picture.
    fn outlined(&mut self, text: &str, u: f64, v: f64, px: f64, colour: u8) {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            self.text(text, u + dx * px, v + dy * px, px, INK, 2);
        }
        self.text(text, u, v, px, colour, 3);
    }

    /// The dot size that fits `text` across `width` metres, at most `max`.
    fn fit(text: &str, width: f64, max: f64) -> f64 {
        let n = text.chars().count().max(1);
        (width / (6 * n - 1) as f64).min(max)
    }

    /// The board's background inside its frame.
    fn background(&mut self, colour: u8) {
        self.rect(
            DVec2::splat(FRAME),
            DVec2::new(BOARD.0 - FRAME, BOARD.1 - FRAME),
            colour,
            0,
        );
    }
}

/// The triangles of the picture `show` (some details picked by `rng`).
pub(crate) fn picture(show: Show, rng: &mut fastrand::Rng) -> Vec<Tri> {
    let mut a = Art::default();
    let w = BOARD.0 - 2.0 * FRAME - 0.4;
    match show {
        Show::AlienAquarium => {
            a.background(INK);
            // Glowing creatures: rings with spots round them.
            for _ in 0..9 {
                let r = 0.18 + rng.f64() * 0.35;
                let keep = FRAME + r * 1.4;
                let c = DVec2::new(
                    keep + rng.f64() * (BOARD.0 - 2.0 * keep),
                    keep + rng.f64() * (BOARD.1 - 2.0 * keep),
                );
                let colour = [PURPLE, MAGENTA, RED, YELLOW, PINK][rng.usize(..5)];
                a.ring(c, r * 0.75, r, colour, 1);
                a.disc(c, r * 0.22, colour, 1);
                let spots = 6 + rng.usize(..5);
                for k in 0..spots {
                    let p = c + DVec2::from_angle(k as f64 * TAU / spots as f64) * r * 1.3;
                    a.disc(p, r * 0.08, colour, 1);
                }
            }
            let px = Art::fit("AQUARIUM", w, 0.12);
            a.outlined("ALIEN", 3.0, 1.1 + 8.0 * px, px, WHITE);
            a.outlined("AQUARIUM", 3.0, 1.1, px, WHITE);
        }
        Show::MatrixDreams => {
            a.background(INK);
            // Code rain: columns of glyph-like marks, brighter at the head.
            let mut u = 0.25;
            while u < BOARD.0 - 0.3 {
                let top = 2.2 + rng.f64() * 1.6;
                let len = 8 + rng.usize(..12);
                for k in 0..len {
                    let v = top - k as f64 * 0.2;
                    if v < 0.2 {
                        break;
                    }
                    let colour = if k == len - 1 {
                        PALE_GREEN
                    } else if rng.f64() < 0.5 {
                        GREEN
                    } else {
                        DARK_GREEN
                    };
                    let wide = 0.08 + rng.f64() * 0.08;
                    a.rect(DVec2::new(u, v), DVec2::new(u + wide, v + 0.13), colour, 1);
                }
                u += 0.24;
            }
            let px = Art::fit("MATRIX", w, 0.12);
            a.outlined("MATRIX", 3.0, 1.1 + 8.0 * px, px, PALE_GREEN);
            a.outlined("DREAMS", 3.0, 1.1, px, PALE_GREEN);
        }
        Show::NoSignal => {
            a.background(INK);
            // Test-card bars above and below.
            let bars = [WHITE, YELLOW, CYAN, GREEN, MAGENTA, RED, BLUE];
            let bw = (BOARD.0 - 2.0 * FRAME) / bars.len() as f64;
            for (i, &c) in bars.iter().enumerate() {
                let x = FRAME + i as f64 * bw;
                a.rect(
                    DVec2::new(x, 2.95),
                    DVec2::new(x + bw, BOARD.1 - FRAME),
                    c,
                    1,
                );
                let below = bars[bars.len() - 1 - i];
                let shade = if i % 2 == 0 { GREY } else { below };
                a.rect(DVec2::new(x, FRAME), DVec2::new(x + bw, 0.75), shade, 1);
            }
            // The name, with a red and a blue fringe.
            let px = Art::fit("NOSIGNAL", w, 0.13);
            let v = 2.0 - 3.5 * px;
            a.text("NOSIGNAL", 3.0 - px * 0.6, v, px, RED, 1);
            a.text("NOSIGNAL", 3.0 + px * 0.6, v, px, BLUE, 2);
            a.text("NOSIGNAL", 3.0, v, px, WHITE, 3);
        }
        Show::Sign(place, km) => {
            a.background(SIGN_GREEN);
            // A white border.
            let (i, t) = (0.22, 0.07);
            a.rect(DVec2::new(i, i), DVec2::new(6.0 - i, i + t), WHITE, 1);
            a.rect(
                DVec2::new(i, 4.0 - i - t),
                DVec2::new(6.0 - i, 4.0 - i),
                WHITE,
                1,
            );
            a.rect(DVec2::new(i, i), DVec2::new(i + t, 4.0 - i), WHITE, 1);
            a.rect(
                DVec2::new(6.0 - i - t, i),
                DVec2::new(6.0 - i, 4.0 - i),
                WHITE,
                1,
            );
            let (one, two) = PLACES[place % PLACES.len()];
            let px = Art::fit(one, 4.8, 0.09).min(Art::fit(two, 4.8, 0.09));
            if two.is_empty() {
                a.text(one, 3.0, 2.2, px, WHITE, 2);
            } else {
                a.text(one, 3.0, 2.75, px, WHITE, 2);
                a.text(two, 3.0, 1.95, px, WHITE, 2);
            }
            // An arrow up, and how far.
            let base = DVec2::new(1.6, 0.55);
            a.rect(
                base + DVec2::new(-0.08, 0.0),
                base + DVec2::new(0.08, 0.6),
                WHITE,
                2,
            );
            a.tri(
                base + DVec2::new(-0.3, 0.55),
                base + DVec2::new(0.3, 0.55),
                base + DVec2::new(0.0, 0.95),
                WHITE,
                2,
            );
            a.text(&format!("{km} KM"), 3.4, 0.65, 0.09, WHITE, 2);
        }
        Show::Clock => {
            a.background(INK);
            // The digits' unlit segments, the colon lit; the lit
            // segments are posed over them (see `clock_poses`).
            for &u in &DIGITS {
                for seg in 0..7 {
                    let (lo, hi) = segment(seg);
                    let at = DVec2::new(u, CLOCK_V);
                    a.rect(at + lo, at + hi, BROWN, 1);
                }
            }
            for dv in [-0.45, 0.45] {
                let c = DVec2::new(3.0, CLOCK_V + dv);
                a.rect(c - DVec2::splat(0.1), c + DVec2::splat(0.1), ORANGE, 1);
            }
        }
        Show::Tree => {
            a.background(BLUE);
            for _ in 0..30 {
                let p = DVec2::new(0.3 + rng.f64() * 5.4, 0.3 + rng.f64() * 3.4);
                a.disc(p, 0.04, WHITE, 1);
            }
            let x = 3.0;
            a.rect(
                DVec2::new(x - 0.2, 0.25),
                DVec2::new(x + 0.2, 0.7),
                BROWN,
                1,
            );
            for (k, &(v0, half, v1)) in [(0.6, 1.4, 1.7), (1.4, 1.1, 2.5), (2.2, 0.8, 3.3)]
                .iter()
                .enumerate()
            {
                a.tri(
                    DVec2::new(x - half, v0),
                    DVec2::new(x + half, v0),
                    DVec2::new(x, v1),
                    GREEN,
                    2 + k as u8,
                );
            }
            a.star(DVec2::new(x, 3.4), 0.32, YELLOW, 5);
            for _ in 0..9 {
                let v = 0.8 + rng.f64() * 2.0;
                let half = 1.3 * (3.3 - v) / 2.7;
                let p = DVec2::new(x + (rng.f64() * 2.0 - 1.0) * half * 0.8, v);
                a.disc(p, 0.1, [RED, YELLOW, WHITE, MAGENTA][rng.usize(..4)], 6);
            }
        }
        Show::Snowman => {
            a.background(BLUE);
            for _ in 0..30 {
                let p = DVec2::new(0.3 + rng.f64() * 5.4, 0.3 + rng.f64() * 3.4);
                a.disc(p, 0.05, WHITE, 1);
            }
            a.rect(DVec2::new(FRAME, FRAME), DVec2::new(5.9, 0.5), WHITE, 1);
            let x = 3.0;
            a.disc(DVec2::new(x, 1.15), 0.75, WHITE, 2);
            a.disc(DVec2::new(x, 2.3), 0.55, WHITE, 3);
            a.disc(DVec2::new(x, 3.1), 0.38, WHITE, 4);
            a.rect(
                DVec2::new(x - 0.45, 3.38),
                DVec2::new(x + 0.45, 3.46),
                INK,
                5,
            );
            a.rect(
                DVec2::new(x - 0.28, 3.46),
                DVec2::new(x + 0.28, 3.85),
                INK,
                5,
            );
            a.rect(DVec2::new(x - 0.5, 2.62), DVec2::new(x + 0.5, 2.78), RED, 5);
            a.tri(
                DVec2::new(x, 3.15),
                DVec2::new(x, 3.03),
                DVec2::new(x + 0.4, 3.08),
                ORANGE,
                5,
            );
            for dx in [-0.13, 0.13] {
                a.disc(DVec2::new(x + dx, 3.22), 0.04, INK, 5);
            }
            for v in [2.1, 2.35, 1.4, 1.0] {
                a.disc(DVec2::new(x, v), 0.06, INK, 5);
            }
        }
        Show::Greeting => {
            a.background(RED);
            for _ in 0..7 {
                let c = DVec2::new(0.5 + rng.f64() * 5.0, 0.4 + rng.f64() * 3.2);
                a.star(c, 0.12 + rng.f64() * 0.12, YELLOW, 1);
            }
            let px = Art::fit("HOLIDAYS", w, 0.12);
            a.text("HAPPY", 3.0, 2.0 + 0.5 * px, px, WHITE, 2);
            a.text("HOLIDAYS", 3.0, 2.0 - 8.5 * px, px, WHITE, 2);
        }
        Show::Space27 => {
            a.background(INK);
            a.stars(DVec2::new(0.2, 1.0), DVec2::new(5.8, 3.8), 45, rng, 1);
            // A planet's limb at the bottom, its air a thin rim.
            let planet = DVec2::new(3.4, -4.0);
            a.hill(planet, 5.28, CYAN, 1);
            a.hill(planet, 5.2, BLUE, 2);
            // A ring station seen from a little above: rim, spokes, hub,
            // lit windows.
            let c = DVec2::new(1.5, 2.05);
            let (r, squash) = (0.8, 0.42);
            a.oval_ring(c, r * 0.84, r, squash, GREY, 3);
            for k in 0..4 {
                let d = DVec2::from_angle(f64::from(k) * PI / 4.0 + PI / 8.0) * r * 0.85;
                let d = DVec2::new(d.x, d.y * squash);
                let side = DVec2::new(0.0, 0.025);
                a.tri(c - d - side, c + d - side, c + d + side, GREY, 3);
                a.tri(c - d - side, c + d + side, c - d + side, GREY, 3);
            }
            a.disc(c, 0.11, WHITE, 4);
            for k in 0..10 {
                let d = DVec2::from_angle(f64::from(k) * TAU / 10.0) * r * 0.92;
                a.disc(c + DVec2::new(d.x, d.y * squash), 0.025, YELLOW, 4);
            }
            let px = Art::fit("SPACE27", w, 0.12);
            a.outlined("SPACE27", 3.0, 3.75 - 7.0 * px, px, WHITE);
        }
        Show::Diner => {
            a.background(INK);
            // A cup of coffee on a saucer, steam rising.
            a.ring(DVec2::new(1.72, 1.6), 0.16, 0.28, WHITE, 1);
            a.fan(
                DVec2::new(1.2, 1.55),
                &[
                    DVec2::new(0.78, 1.05),
                    DVec2::new(1.62, 1.05),
                    DVec2::new(1.78, 2.1),
                    DVec2::new(0.62, 2.1),
                ],
                WHITE,
                2,
            );
            a.rect(DVec2::new(0.68, 1.96), DVec2::new(1.72, 2.06), BROWN, 3);
            a.rect(DVec2::new(0.4, 0.88), DVec2::new(2.0, 1.05), WHITE, 2);
            for (k, u) in [0.95, 1.2, 1.45].into_iter().enumerate() {
                for i in 0..9 {
                    let v = 2.3 + f64::from(i) * 0.13;
                    let du = 0.08 * (v * 5.0 + k as f64).sin();
                    a.disc(DVec2::new(u + du, v), 0.035, GREY, 1);
                }
            }
            a.text(
                "NIGHT OWL",
                3.95,
                2.8,
                Art::fit("NIGHT OWL", 3.6, 0.07),
                ORANGE,
                1,
            );
            a.text("DINER", 3.95, 1.65, Art::fit("DINER", 3.6, 0.12), RED, 1);
            a.text(
                "OPEN 24H",
                3.95,
                0.55,
                Art::fit("OPEN 24H", 3.6, 0.075),
                YELLOW,
                1,
            );
        }
        Show::DriveIn => {
            a.background(INK);
            a.stars(DVec2::new(0.2, 2.0), DVec2::new(5.8, 3.8), 30, rng, 1);
            // The screen, a rocket on it.
            let (lo, hi) = (DVec2::new(1.5, 2.0), DVec2::new(4.5, 3.75));
            a.rect(lo, hi, WHITE, 2);
            a.rect(lo + 0.07, hi - 0.07, BLUE, 3);
            a.stars(lo + 0.15, hi - 0.15, 12, rng, 4);
            let r = DVec2::new(3.0, 2.85);
            a.rect(
                r + DVec2::new(-0.13, -0.45),
                r + DVec2::new(0.13, 0.35),
                WHITE,
                5,
            );
            a.tri(
                r + DVec2::new(-0.13, 0.35),
                r + DVec2::new(0.13, 0.35),
                r + DVec2::new(0.0, 0.7),
                RED,
                5,
            );
            for s in [-1.0, 1.0] {
                a.tri(
                    r + DVec2::new(0.13 * s, -0.1),
                    r + DVec2::new(0.13 * s, -0.45),
                    r + DVec2::new(0.35 * s, -0.5),
                    RED,
                    5,
                );
            }
            a.tri(
                r + DVec2::new(-0.1, -0.45),
                r + DVec2::new(0.1, -0.45),
                r + DVec2::new(0.0, -0.75),
                ORANGE,
                5,
            );
            let px = Art::fit("STARLITE", w, 0.1);
            a.text("STARLITE", 3.0, 1.1, px, YELLOW, 1);
            a.text("DRIVE-IN", 3.0, 0.25, px, WHITE, 1);
        }
        Show::Radio => {
            a.background(PURPLE);
            // A crescent moon.
            a.disc(DVec2::new(1.0, 3.05), 0.45, YELLOW, 1);
            a.disc(DVec2::new(1.22, 3.18), 0.4, PURPLE, 2);
            // A mast and its waves.
            let tip = DVec2::new(1.1, 1.75);
            a.tri(DVec2::new(0.8, FRAME), DVec2::new(1.4, FRAME), tip, INK, 1);
            a.disc(tip, 0.08, RED, 2);
            for k in 1..4 {
                let r = 0.22 * f64::from(k);
                for side in [0.0, PI] {
                    a.arc(tip, (r, r + 0.06), (side - 0.6, side + 0.6), CYAN, 1);
                }
            }
            a.text(
                "TWILIGHT",
                3.95,
                2.95,
                Art::fit("TWILIGHT", 3.6, 0.075),
                CYAN,
                1,
            );
            a.text("88.5", 3.95, 1.4, Art::fit("88.5", 3.6, 0.15), WHITE, 1);
            a.text("FM", 3.95, 0.5, 0.1, PINK, 1);
        }
        Show::Motel => {
            // A sunset in bands, the sun going down behind the ground.
            let bands = [ORANGE, PINK, MAGENTA, PURPLE];
            let step = (BOARD.1 - FRAME - 0.95) / bands.len() as f64;
            for (i, &c) in bands.iter().enumerate() {
                let v = 0.95 + i as f64 * step;
                a.rect(
                    DVec2::new(FRAME, v),
                    DVec2::new(BOARD.0 - FRAME, v + step),
                    c,
                    0,
                );
            }
            a.disc(DVec2::new(4.3, 1.0), 0.75, YELLOW, 1);
            a.rect(
                DVec2::new(FRAME, FRAME),
                DVec2::new(BOARD.0 - FRAME, 0.95),
                INK,
                2,
            );
            // A palm tree.
            let (base, top) = (DVec2::new(0.8, 0.95), DVec2::new(1.2, 2.95));
            for i in 0..6 {
                let t0 = f64::from(i) / 6.0;
                let t1 = f64::from(i + 1) / 6.0;
                let at = |t: f64| base + (top - base) * t + DVec2::new(-0.25 * (t * PI).sin(), 0.0);
                let (w0, w1) = (0.08 - 0.035 * t0, 0.08 - 0.035 * t1);
                let (p, q) = (at(t0), at(t1));
                a.fan(
                    (p + q) / 2.0,
                    &[
                        p - DVec2::X * w0,
                        p + DVec2::X * w0,
                        q + DVec2::X * w1,
                        q - DVec2::X * w1,
                    ],
                    INK,
                    3,
                );
            }
            for k in 0..7 {
                let ang = 0.15 + f64::from(k) * (PI - 0.3) / 6.0;
                let d = DVec2::from_angle(ang);
                let tip = top + d * 0.7 - DVec2::Y * (0.3 - 0.25 * ang.sin());
                let side = d.perp() * 0.09;
                a.fan(top, &[top + side, tip, top - side], INK, 3);
            }
            let px = Art::fit("SUNSET", 3.6, 0.1);
            a.outlined("SUNSET", 3.85, 2.55, px, WHITE);
            a.outlined("MOTEL", 3.85, 2.55 - 9.0 * px, px, WHITE);
            a.text("VACANCY", 3.0, 0.27, 0.075, PINK, 3);
        }
    }
    a.tris
}

/// The clock's four digits' middles across a board, and the height of
/// their middles.
const DIGITS: [f64; 4] = [0.875, 2.125, 3.875, 5.125];
const CLOCK_V: f64 = 2.0;
/// A digit's size and its segments' thickness, metres.
const DIGIT: (f64, f64) = (1.0, 2.2);
const STROKE: f64 = 0.2;

/// Seven-segment segment `seg` (a top, b upper right, c lower right, d
/// bottom, e lower left, f upper left, g middle) about a digit's middle.
fn segment(seg: usize) -> (DVec2, DVec2) {
    let (hw, hh, t) = (DIGIT.0 / 2.0, DIGIT.1 / 2.0, STROKE);
    let r = |x0: f64, y0: f64, x1: f64, y1: f64| (DVec2::new(x0, y0), DVec2::new(x1, y1));
    match seg {
        0 => r(-hw + t, hh - t, hw - t, hh),
        1 => r(hw - t, t / 2.0, hw, hh - t),
        2 => r(hw - t, -hh + t, hw, -t / 2.0),
        3 => r(-hw + t, -hh, hw - t, -hh + t),
        4 => r(-hw, -hh + t, -hw + t, -t / 2.0),
        5 => r(-hw, t / 2.0, -hw + t, hh - t),
        _ => r(-hw + t, -t / 2.0, hw - t, t / 2.0),
    }
}

/// Which segments each digit lights.
const SEGMENTS: [&[usize]; 10] = [
    &[0, 1, 2, 3, 4, 5],
    &[1, 2],
    &[0, 1, 6, 4, 3],
    &[0, 1, 6, 2, 3],
    &[5, 6, 1, 2],
    &[0, 5, 6, 2, 3],
    &[0, 5, 6, 4, 3, 2],
    &[0, 1, 2],
    &[0, 1, 2, 3, 4, 5, 6],
    &[0, 1, 2, 3, 5, 6],
];

/// The lit segments of `digit` in the clock picture's `slot` (0 to 3,
/// left to right), on the layer over its unlit ones.
pub(crate) fn lit_digit(slot: usize, digit: usize) -> Vec<Tri> {
    let mut a = Art::default();
    let at = DVec2::new(DIGITS[slot % DIGITS.len()], CLOCK_V);
    for &seg in SEGMENTS[digit % SEGMENTS.len()] {
        let (lo, hi) = segment(seg);
        a.rect(at + lo, at + hi, ORANGE, 2);
    }
    a.tris
}

/// The ten digits' lit segments, as models standing on a clock board's
/// front face at their own middle (+y along the road, +x to its right).
pub fn digit_models() -> Vec<CarModel> {
    (0..10)
        .map(|d| {
            let mut m = Mesh::new(SHADE);
            let y = -(FACE + LAYER * 3.0);
            for &seg in SEGMENTS[d] {
                let (lo, hi) = segment(seg);
                m.quad_blink(
                    [
                        DVec3::new(lo.x, y, lo.y),
                        DVec3::new(hi.x, y, lo.y),
                        DVec3::new(hi.x, y, hi.y),
                        DVec3::new(lo.x, y, hi.y),
                    ],
                    blink(ORANGE),
                );
            }
            CarModel {
                opaque: m.finish(),
                windows: MeshData::default(),
            }
        })
        .collect()
}

/// The digits to pose on the clock boards for `minutes` past midnight:
/// an index into [`digit_models`] and its pose, both faces of each.
pub fn clock_poses(boards: &[Board], minutes: u32) -> Vec<(usize, Pose)> {
    let (h, m) = ((minutes / 60) % 24, minutes % 60);
    let digits = [h / 10, h % 10, m / 10, m % 10].map(|d| d as usize);
    let mut poses = Vec::new();
    for board in boards.iter().filter(|b| b.show == Show::Clock) {
        for (heading, face) in [
            (board.heading, Face::front(board)),
            (board.heading + PI, Face::back(board)),
        ] {
            for (&u, &d) in DIGITS.iter().zip(&digits) {
                let at = face.middle + face.right * (u - BOARD.0 / 2.0);
                poses.push((
                    d,
                    Pose {
                        height: at.z + CLOCK_V - BOARD.1 / 2.0,
                        ..Pose::new(at.truncate(), heading)
                    },
                ));
            }
        }
    }
    poses
}

/// The block font: 5 x 7 dots a character, top row first.
fn glyph(ch: char) -> [&'static str; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'B' => [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
        'C' => [
            ".###.", "#...#", "#....", "#....", "#....", "#...#", ".###.",
        ],
        'D' => [
            "####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####.",
        ],
        'E' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
        'F' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#....",
        ],
        'G' => [
            ".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####",
        ],
        'H' => [
            "#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'I' => [
            ".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        'J' => [
            "..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##..",
        ],
        'K' => [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
        'L' => [
            "#....", "#....", "#....", "#....", "#....", "#....", "#####",
        ],
        'M' => [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
        'N' => [
            "#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#",
        ],
        'O' => [
            ".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'P' => [
            "####.", "#...#", "#...#", "####.", "#....", "#....", "#....",
        ],
        'Q' => [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
        'R' => [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
        'S' => [
            ".####", "#....", "#....", ".###.", "....#", "....#", "####.",
        ],
        'T' => [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
        'U' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'V' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
        'W' => [
            "#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#.",
        ],
        'X' => [
            "#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#",
        ],
        'Y' => [
            "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#..",
        ],
        'Z' => [
            "#####", "....#", "...#.", "..#..", ".#...", "#....", "#####",
        ],
        '0' => [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
        '1' => [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        '2' => [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
        '3' => [
            "#####", "...#.", "..#..", "...#.", "....#", "#...#", ".###.",
        ],
        '4' => [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
        '5' => [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
        '6' => [
            "..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###.",
        ],
        '7' => [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
        '8' => [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
        '9' => [
            ".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##..",
        ],
        '\'' => [
            "..#..", "..#..", ".#...", ".....", ".....", ".....", ".....",
        ],
        '.' => [
            ".....", ".....", ".....", ".....", ".....", ".##..", ".##..",
        ],
        '-' => [
            ".....", ".....", ".....", "#####", ".....", ".....", ".....",
        ],
        ':' => [
            ".....", ".##..", ".##..", ".....", ".##..", ".##..", ".....",
        ],
        _ => [
            ".....", ".....", ".....", ".....", ".....", ".....", ".....",
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city() -> (Level, Road) {
        let level = Level::parse(include_str!("../../../levels/City.html")).unwrap();
        let road = level.model(1).unwrap().main_road().clone();
        (level, road)
    }

    #[test]
    fn the_city_boards_carry_ads_signs_and_clocks() {
        let (level, road) = city();
        let boards = boards(&level, &road, 3, false);
        // 5000 m of road: a board every 400 m on one side and every 300 m
        // on the other.
        assert_eq!(boards.len(), 12 + 16);
        let count = |f: &dyn Fn(Show) -> bool| boards.iter().filter(|b| f(b.show)).count();
        assert!(count(&|s| matches!(s, Show::Sign(..))) >= 2);
        assert!(count(&|s| s == Show::AlienAquarium) >= 2);
        assert!(count(&|s| s == Show::MatrixDreams) >= 2);
        assert!(count(&|s| s == Show::Space27) >= 1);
        assert!(count(&|s| matches!(s, Show::Tree | Show::Snowman | Show::Greeting)) == 0);
        assert!(count(&|s| MADE_UP.contains(&s)) >= 2);
        for b in &boards {
            // 10 m posts, a 4 m board.
            assert!((b.height - 12.0).abs() < 1e-9);
            let off = crate::shapes::Line::new(&road).distance(b.at);
            assert!((off - 14.0).abs() < 1.0, "{off}");
        }
        let festive = boards_festive();
        assert!(
            festive
                .iter()
                .any(|b| matches!(b.show, Show::Tree | Show::Snowman | Show::Greeting))
        );
        assert!(!festive.iter().any(|b| MADE_UP.contains(&b.show)));
    }

    fn boards_festive() -> Vec<Board> {
        let (level, road) = city();
        boards(&level, &road, 3, true)
    }

    #[test]
    fn every_picture_stays_on_its_board() {
        let mut rng = fastrand::Rng::with_seed(1);
        let shows = [
            Show::AlienAquarium,
            Show::MatrixDreams,
            Show::NoSignal,
            Show::Sign(0, 12),
            Show::Sign(5, 7),
            Show::Clock,
            Show::Tree,
            Show::Snowman,
            Show::Greeting,
            Show::Space27,
            Show::Diner,
            Show::DriveIn,
            Show::Radio,
            Show::Motel,
        ];
        for show in shows {
            let art = picture(show, &mut rng);
            assert!(!art.is_empty());
            for tri in art {
                for p in tri.corners {
                    assert!(
                        p.x >= FRAME - 0.12
                            && p.x <= BOARD.0 - FRAME + 0.12
                            && p.y >= FRAME - 0.12
                            && p.y <= BOARD.1 - FRAME + 0.12,
                        "{show:?} at {p}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_clock_shows_the_time_on_both_faces() {
        let board = Board {
            at: DVec2::ZERO,
            heading: 0.0,
            height: 12.0,
            show: Show::Clock,
        };
        let poses = clock_poses(&[board], 21 * 60 + 47);
        assert_eq!(poses.len(), 8);
        let digits: Vec<usize> = poses.iter().map(|p| p.0).collect();
        assert_eq!(digits, [2, 1, 4, 7, 2, 1, 4, 7]);
        // The front face's digits run to its viewer's right: heading +x,
        // so right is -y.
        assert!(poses[0].1.position.y > poses[3].1.position.y);
        assert!(poses[4].1.position.y < poses[7].1.position.y);
        assert_eq!(digit_models().len(), 10);
        assert_eq!(digit_models()[8].opaque.vertices.len(), 7 * 6);
    }
}
