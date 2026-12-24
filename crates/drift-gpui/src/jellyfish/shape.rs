//! The jellyfish itself: its bell, frill, tentacles, glow and face as they are at one moment, drawn back to front.

use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

use super::raster::{Blend, Canvas, Corner, Shade};

type Point = [f32; 3];
type Ink = [f32; 3];

/// How far the eye is from it, and how much the lens takes in: 1 over the tangent of 19 degrees.
const EYE: f32 = 6.4;
const LENS: f32 = 2.904_21;
const SIZE: f32 = 0.72;
const LIFT: f32 = 0.65;
/// How far the face is from the middle.
const FACE: f32 = 1.06;
const EYES: [f32; 2] = [-0.22, 0.22];

const INK: Ink = [0.058_8, 0.086_3, 0.149];
const BLUSH: Ink = [1., 0.397, 0.479];
const WHITE: Ink = [1.; 3];

/// What it is drawn from: the moment, where the pointer is from -1 to 1, the accent, and how large, in pixels.
#[derive(Clone, Copy)]
pub struct Moment {
    pub time: f32,
    pub pointer: [f32; 2],
    /// In linear light.
    pub accent: Ink,
    pub pixels: usize,
}

/// A point of a mesh: where it is at rest, which way it faces, and how far round it is.
struct Spot {
    at: Point,
    normal: Point,
    round: f32,
}

struct Mesh {
    spots: Vec<Spot>,
    triangles: Vec<[usize; 3]>,
}

impl Mesh {
    /// Joins `rows` of `columns` spots, each triangle anticlockwise from outside.
    fn new(rows: usize, columns: usize, spot: impl Fn(f32, f32) -> Spot) -> Self {
        let mut spots = Vec::with_capacity((rows + 1) * (columns + 1));
        for row in 0..=rows {
            for column in 0..=columns {
                spots.push(spot(row as f32 / rows as f32, column as f32 / columns as f32));
            }
        }
        let place = |row: usize, column: usize| row * (columns + 1) + column;
        let quads = (0..rows).flat_map(|row| (0..columns).map(move |column| (row, column)));
        let triangles = quads
            .flat_map(|(row, column)| {
                let (a, b) = (place(row, column + 1), place(row, column));
                let (c, d) = (place(row + 1, column), place(row + 1, column + 1));
                [[a, b, d], [b, c, d]]
            })
            .collect();
        Self { spots, triangles }
    }

    /// Part of a ball, from `from` to `to` down from its top, moved up by `lift`.
    fn ball(radius: f32, (rows, columns): (usize, usize), (from, to): (f32, f32), lift: f32) -> Self {
        Self::new(rows, columns, |down, round| {
            let (down, about) = (from + down * (to - from), round * TAU);
            let normal = [-about.cos() * down.sin(), down.cos(), about.sin() * down.sin()];
            Spot {
                at: [normal[0] * radius, normal[1] * radius + lift, normal[2] * radius],
                normal,
                round,
            }
        })
    }

    /// A tube hanging from the origin, a good deal thinner at its end.
    fn tube(radius: f32, long: f32) -> Self {
        Self::new(40, 8, |down, round| {
            let (about, radius) = (round * TAU, radius * (1. - down * 0.72));
            Spot {
                at: [radius * about.sin(), -long * down, radius * about.cos()],
                normal: [0.; 3],
                round,
            }
        })
    }
}

/// How a tentacle hangs and sways.
struct Tentacle {
    mesh: Mesh,
    root: Point,
    long: f32,
    phase: f32,
    sway: f32,
}

impl Tentacle {
    fn new((radius, long): (f32, f32), (about, out): (f32, f32), phase: f32, sway: f32) -> Self {
        Self {
            mesh: Mesh::tube(radius, long),
            root: [about.cos() * out, -0.15, about.sin() * out],
            long,
            phase,
            sway,
        }
    }
}

struct Body {
    glow: Mesh,
    frill: Mesh,
    /// The furthest first.
    tentacles: Vec<Tentacle>,
    bell: Mesh,
}

static BODY: LazyLock<Body> = LazyLock::new(|| {
    let thick = (0..3).map(|at| {
        let at = at as f32;
        Tentacle::new((0.085, 1.9), (at / 3. * TAU + 0.5, 0.42), at * 2.1, 0.24)
    });
    let thin = (0..5).map(|at| {
        let at = at as f32;
        Tentacle::new((0.02, 2.6), (at / 5. * TAU, 0.6), at * 1.3 + 0.7, 0.34)
    });
    let mut tentacles: Vec<_> = thick.chain(thin).collect();
    tentacles.sort_by(|a, b| a.root[2].total_cmp(&b.root[2]));
    Body {
        glow: Mesh::ball(0.5, (16, 32), (0., PI), 0.28),
        frill: Mesh::ball(0.82, (20, 64), (PI * 0.3, PI * 0.7), 0.06),
        tentacles,
        bell: Mesh::ball(1., (40, 64), (0., PI * 0.62), 0.12),
    }
});

fn mix(from: Ink, to: Ink, part: f32) -> Ink {
    std::array::from_fn(|ink| from[ink] + (to[ink] - from[ink]) * part)
}

fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(point: Point) -> Point {
    let long = dot(point, point).sqrt();
    point.map(|part| part / long)
}

/// Turned about the upright, then nodded.
fn turned(point: Point, [nod, turn]: [f32; 2]) -> Point {
    let ([x, y, z], (sin, cos)) = (point, turn.sin_cos());
    let (x, z) = (cos * x + sin * z, cos * z - sin * x);
    let (sin, cos) = nod.sin_cos();
    [x, cos * y - sin * z, sin * y + cos * z]
}

/// A flat thing's point, facing the eye, as it is on a surface that faces `normal`.
fn laid(point: Point, normal: Point) -> Point {
    let across = |a: Point, b: Point| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let about = [-normal[1], normal[0], 0.];
    let (once, part) = (across(about, point), 1. / (1. + normal[2]));
    let twice = across(about, once);
    std::array::from_fn(|at| point[at] + once[at] + twice[at] * part)
}

fn on_face(x: f32, y: f32) -> Point {
    [x, y, (FACE * FACE - x * x - y * y).max(0.01).sqrt()]
}

/// The bell's colours, from the accent.
#[derive(Clone, Copy)]
struct Dyes {
    base: Ink,
    light: Ink,
    deep: Ink,
    rim: Ink,
}

/// The sides of a mesh drawn: those facing the eye, those facing away, or both.
#[derive(Clone, Copy, PartialEq)]
enum Sides {
    Front,
    Back,
    Both,
}

/// A spot as it is seen: where, which way it faces and is looked at from, and two parts its shade goes by.
struct Seen {
    screen: [f32; 2],
    normal: Point,
    view: Point,
    parts: [f32; 2],
}

struct Artist {
    canvas: Canvas,
    time: f32,
    /// From -1 to 1, a slow beat with a fainter one behind it.
    pulse: f32,
    lean: [f32; 2],
    lift: f32,
    dyes: Dyes,
}

impl Artist {
    fn new(moment: &Moment) -> Self {
        let (time, accent) = (moment.time, moment.accent);
        Self {
            canvas: Canvas::new(moment.pixels),
            time,
            pulse: ((time * 1.7).sin() + (time * 3.4 + 1.1).sin() * 0.3) / 1.3,
            lean: [
                -moment.pointer[1] * 0.12,
                moment.pointer[0] * 0.3 + (time * 0.14).sin() * 0.08,
            ],
            lift: LIFT + (time * 0.8).sin() * 0.05,
            dyes: Dyes {
                base: accent,
                light: mix(accent, WHITE, 0.55),
                deep: mix(accent, [0.; 3], 0.32),
                rim: mix(accent, WHITE, 0.68),
            },
        }
    }

    fn see(&self, at: Point, normal: Point, parts: [f32; 2]) -> Seen {
        let [x, y, z] = turned(at.map(|part| part * SIZE), self.lean);
        let from_eye = [x, y + self.lift, z - EYE];
        let (half, near) = (self.canvas.side() / 2., LENS / -from_eye[2]);
        Seen {
            screen: [half * (1. + from_eye[0] * near), half * (1. - from_eye[1] * near)],
            normal: turned(normal, self.lean),
            view: unit(from_eye.map(|part| -part)),
            parts,
        }
    }

    /// Draws a mesh whose spots are at `seen`; `shade` is told whether the side seen faces the eye.
    fn paint(
        &mut self,
        (mesh, seen): (&Mesh, &[Seen]),
        (sides, blend): (Sides, Blend),
        shade: impl Fn(&Seen, bool) -> Shade,
    ) {
        for triangle in &mesh.triangles {
            let [a, b, c] = triangle.map(|at| &seen[at]);
            let area = (b.screen[0] - a.screen[0]) * (c.screen[1] - a.screen[1])
                - (b.screen[1] - a.screen[1]) * (c.screen[0] - a.screen[0]);
            // Anticlockwise with y upwards is clockwise on the screen.
            let front = area < 0.;
            if sides == Sides::Both || front == (sides == Sides::Front) {
                let corners = [a, b, c].map(|spot| Corner {
                    at: spot.screen,
                    shade: shade(spot, front),
                });
                self.canvas.triangle(&corners, blend);
            }
        }
    }

    fn glow(&mut self) {
        let mesh = &BODY.glow;
        let seen: Vec<_> = mesh
            .spots
            .iter()
            .map(|spot| self.see(spot.at, spot.normal, [0.; 2]))
            .collect();
        let ([r, g, b], beat) = (self.dyes.light, self.pulse * 0.5 + 0.5);
        self.paint((mesh, &seen), (Sides::Front, Blend::Add), |spot, _| {
            let core = dot(spot.normal, spot.view).max(0.).powf(1.6);
            [r, g, b, core * (0.5 + beat * 0.35)]
        });
    }

    /// Where a bell breathes and ripples to, the more so the nearer its rim.
    fn breathed(&self, mesh: &Mesh) -> Vec<Seen> {
        let (time, pulse) = (self.time, self.pulse);
        let spots = mesh.spots.iter().map(|spot| {
            let [x, y, z] = spot.at;
            let high = ((y + 0.35) / 1.35).clamp(0., 1.);
            let skirt = (1. - high).powf(1.6);
            let about = z.atan2(x);
            let breath = 1. + pulse * (0.09 * skirt - 0.035 * (1. - skirt));
            let scallop = (about * 9. + time * 0.9).sin() * 0.045 * skirt;
            let ripple = (about * 4. - time * 1.4).sin() * 0.02 * skirt;
            let wide = breath * (1. + scallop + ripple);
            let at = [
                x * wide + (time * 0.7).sin() * 0.03 * skirt,
                y * (1. - pulse * 0.045 * (1. - skirt)),
                z * wide + (time * 0.55).cos() * 0.02 * skirt,
            ];
            self.see(at, spot.normal, [skirt, high])
        });
        spots.collect()
    }

    /// Draws a bell, `turned` where what faces away is lit as if it faced the eye, which the far wall is not.
    fn bell(&mut self, (mesh, seen): (&Mesh, &[Seen]), sides: Sides, (top, bottom): (Ink, Ink)) {
        let (rim, pulse) = (self.dyes.rim, self.pulse);
        self.paint((mesh, seen), (sides, Blend::Over), |spot, front| {
            let inside = sides == Sides::Both && !front;
            let facing = dot(spot.normal, spot.view) * if inside { -1. } else { 1. };
            let edge = (1. - facing.max(0.)).powf(2.4);
            let [skirt, high] = spot.parts;
            let base = mix(bottom, top, smooth(0.15, 0.95, high));
            let lit = mix(base, rim, edge * 0.85);
            let dim = if inside { 0.65 } else { 1. };
            let [r, g, b] = std::array::from_fn(|ink| (lit[ink] + rim[ink] * pulse * 0.08) * dim);
            [r, g, b, 0.4 + edge * 0.38 + skirt * 0.08]
        });
    }

    fn tentacle(&mut self, tentacle: &Tentacle) {
        let (time, phase) = (self.time, tentacle.phase);
        let spots = tentacle.mesh.spots.iter().map(|spot| {
            let [x, y, z] = spot.at;
            let down = -y / tentacle.long;
            let loose = down * down;
            let swing = (time * 1.9 - down * 4.5 + phase).sin() * tentacle.sway + (time * 0.6 + phase).sin() * 0.06;
            let drift = (time * 1.4 - down * 3.2 + phase * 1.7).cos() * tentacle.sway * 0.7;
            let at = [
                x + swing * loose + tentacle.root[0],
                y - self.pulse * 0.1 * down + tentacle.root[1],
                z + drift * loose + tentacle.root[2],
            ];
            self.see(at, [0.; 3], [down, spot.round])
        });
        let seen: Vec<_> = spots.collect();
        let dyes = self.dyes;
        self.paint((&tentacle.mesh, &seen), (Sides::Both, Blend::Over), |spot, _| {
            let [down, round] = spot.parts;
            let edge = (round * PI).sin();
            let [r, g, b] = mix(dyes.base, dyes.deep, down).map(|ink| ink + edge * 0.12);
            let solid = (1. - down * 0.85) * (0.35 + edge * 0.5) * smooth(0.02, 0.16, down);
            [r, g, b, solid]
        });
    }

    /// Draws a flat thing at `place` on the face: its points and how solid each is, three to a triangle.
    fn mark(&mut self, (place, normal): (Point, Point), gaze: [f32; 2], (ink, points): (Ink, &[(Point, f32)])) {
        let nod = [-gaze[1] * 0.1, gaze[0] * 0.16];
        let corners: Vec<_> = points
            .iter()
            .map(|(point, solid)| {
                let out = laid(*point, normal);
                let at = turned(std::array::from_fn(|part| place[part] + out[part]), nod);
                Corner {
                    at: self.see(at, normal, [0.; 2]).screen,
                    shade: [ink[0], ink[1], ink[2], *solid],
                }
            })
            .collect();
        let (triangles, _) = corners.as_chunks();
        for triangle in triangles {
            self.canvas.triangle(triangle, Blend::Over);
        }
    }

    fn face(&mut self, gaze: [f32; 2]) {
        let still = |x: f32, y: f32| (on_face(x, y), unit(on_face(x, y)));
        let look = |at: usize, reach: f32| (gaze[at] * reach).clamp(-reach, reach);
        let wide = blink(self.time);
        for x in EYES {
            let (_, normal) = still(x, 0.28);
            let place = on_face(x + look(0, 0.09), 0.28 + look(1, 0.07));
            self.mark((place, normal), gaze, (INK, &disc(0.085, ([0.; 3], wide), |_| 1.)));
            let shine = ([0.028, 0.032, 0.01], wide);
            self.mark((place, normal), gaze, (WHITE, &disc(0.026, shine, |_| 1.)));
        }
        self.mark(still(0., 0.13), gaze, (INK, &smile()));
        for x in [-0.38, 0.38] {
            let soft = disc(0.09, ([0.; 3], 1.), |out| smooth(0.5, 0.05, out / 2.) * 0.55);
            self.mark(still(x, 0.14), gaze, (BLUSH, &soft));
        }
    }
}

/// How open the eyes are: shut for a moment every few seconds.
fn blink(time: f32) -> f32 {
    let cycle = time % 4.6;
    match cycle < 0.14 && (cycle / 0.14 * PI).sin() > 0.5 {
        true => 0.08,
        false => 1.,
    }
}

/// A disc about `middle`, squeezed to `tall` of its height; `solid` goes by how far out a point is, from 0 to 1.
fn disc(radius: f32, (middle, tall): (Point, f32), solid: impl Fn(f32) -> f32) -> Vec<(Point, f32)> {
    const RINGS: usize = 6;
    const SIDES: usize = 24;
    let point = |ring: usize, side: usize| {
        let (out, about) = (ring as f32 / RINGS as f32, side as f32 / SIDES as f32 * TAU);
        let (x, y) = (about.cos() * out * radius, about.sin() * out * radius);
        ([middle[0] + x, (middle[1] + y) * tall, middle[2]], solid(out))
    };
    let rings = (0..RINGS).flat_map(|ring| (0..SIDES).map(move |side| (ring, side)));
    rings
        .flat_map(|(ring, side)| {
            let (a, b) = (point(ring, side), point(ring + 1, side));
            let (c, d) = (point(ring + 1, side + 1), point(ring, side + 1));
            [a, b, c, a, c, d]
        })
        .collect()
}

fn smile() -> Vec<(Point, f32)> {
    const STEPS: usize = 32;
    let point = |step: usize, radius: f32| {
        let about = PI * (1.05 + 0.9 * step as f32 / STEPS as f32);
        ([about.cos() * radius, about.sin() * radius, 0.], 1.)
    };
    (0..STEPS)
        .flat_map(|step| {
            let (a, b) = (point(step, 0.044), point(step, 0.066));
            let (c, d) = (point(step + 1, 0.066), point(step + 1, 0.044));
            [a, b, c, a, c, d]
        })
        .collect()
}

/// The jellyfish at `moment`, as the bytes of a square picture.
pub fn draw(moment: &Moment) -> Vec<u8> {
    let mut artist = Artist::new(moment);
    let (body, dyes) = (&*BODY, artist.dyes);

    artist.glow();
    let frill = artist.breathed(&body.frill);
    artist.bell((&body.frill, &frill), Sides::Both, (dyes.base, dyes.deep));
    for tentacle in &body.tentacles {
        artist.tentacle(tentacle);
    }
    let bell = artist.breathed(&body.bell);
    artist.bell((&body.bell, &bell), Sides::Back, (dyes.light, dyes.base));
    artist.face(moment.pointer);
    artist.bell((&body.bell, &bell), Sides::Front, (dyes.light, dyes.base));

    artist.canvas.bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_floats_on_nothing() {
        let moment = Moment {
            time: 1.,
            pointer: [0.; 2],
            accent: [0.9, 0.35, 0.11],
            pixels: 64,
        };
        let bytes = draw(&moment);
        let (pixels, _) = bytes.as_chunks::<4>();
        let alpha = |x: usize, y: usize| pixels[y * 64 + x][3];

        assert_eq!(pixels.len(), 64 * 64);
        assert!(
            [(0, 0), (63, 0), (0, 63), (63, 63)]
                .iter()
                .all(|(x, y)| alpha(*x, *y) == 0)
        );
        assert!(alpha(32, 16) > 200);
    }

    #[test]
    fn a_mark_lies_flat_on_the_face() {
        let normal = unit(on_face(0.3, 0.2));
        let out = laid([0.1, 0., 0.], normal);
        assert!(dot(out, normal).abs() < 1e-5);
        assert!((dot(out, out).sqrt() - 0.1).abs() < 1e-5);
    }
}
