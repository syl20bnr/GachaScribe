//! The quill GachaScribe is known by, the star that twirls around it and the
//! light under it: triangles with a colour at each corner, for the application,
//! the browser reader and the icons alike. Everything follows from the time, so
//! a picture needs nothing from the one before.
use std::f32::consts::{PI, TAU};

pub type Point = [f32; 2];
/// Red, green, blue and opacity, from 0 to 1.
pub type Ink = [f32; 4];

#[derive(Clone, Copy)]
pub struct Corner {
    pub at: Point,
    pub ink: Ink,
}
/// Triangles, in the order they are painted.
#[derive(Default)]
pub struct Picture {
    pub corners: Vec<Corner>,
    pub triangles: Vec<u32>,
}
/// Where the quill floats: its middle, its length and its lean to the right.
#[derive(Clone, Copy)]
pub struct Pose {
    pub middle: Point,
    pub length: f32,
    pub lean: f32,
    /// How strongly the air moves it, from 0 for a still picture.
    pub breeze: f32,
    pub time: f32,
}

const fn hex(rgb: u32) -> Ink {
    [
        (rgb >> 16 & 255) as f32 / 255.0,
        (rgb >> 8 & 255) as f32 / 255.0,
        (rgb & 255) as f32 / 255.0,
        1.0,
    ]
}
fn fade(ink: Ink, opacity: f32) -> Ink {
    [ink[0], ink[1], ink[2], ink[3] * opacity.clamp(0.0, 1.0)]
}
fn mix(a: f32, b: f32, at: f32) -> f32 {
    a + (b - a) * at
}
fn blend(a: Ink, b: Ink, at: f32) -> Ink {
    std::array::from_fn(|i| mix(a[i], b[i], at.clamp(0.0, 1.0)))
}
/// The colour at `at` of a scale of colours spread evenly from 0 to 1.
fn scale(inks: &[Ink], at: f32) -> Ink {
    let at = at.clamp(0.0, 1.0) * (inks.len() - 1) as f32;
    let first = (at as usize).min(inks.len() - 2);
    blend(inks[first], inks[first + 1], at - first as f32)
}
fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let at = ((at - from) / (to - from)).clamp(0.0, 1.0);
    at * at * (3.0 - 2.0 * at)
}
fn add(a: Point, b: Point, by: f32) -> Point {
    [a[0] + b[0] * by, a[1] + b[1] * by]
}
fn unit(v: Point) -> Point {
    let length = v[0].hypot(v[1]).max(1e-6);
    [v[0] / length, v[1] / length]
}
fn turned(v: Point, by: f32) -> Point {
    let (sin, cos) = by.sin_cos();
    [v[0] * cos - v[1] * sin, v[0] * sin + v[1] * cos]
}
/// The same uneven number for the same `seed`, from 0 to 1.
fn uneven(seed: f32) -> f32 {
    ((seed * 127.1 + 11.7).sin() * 43_758.547).rem_euclid(1.0)
}

/// One step of a ribbon: its two edges, each with its colour.
type Step = [(Point, Ink); 2];

impl Picture {
    /// A band through `steps` whose sides melt over `soft`: the smoothing the
    /// renderers do not give triangles.
    pub fn ribbon(&mut self, steps: &[Step], soft: f32) {
        let first = self.corners.len() as u32;
        for [(a, ink_a), (b, ink_b)] in steps {
            let out = unit([a[0] - b[0], a[1] - b[1]]);
            for (at, ink) in [
                (add(*a, out, soft), fade(*ink_a, 0.0)),
                (*a, *ink_a),
                (*b, *ink_b),
                (add(*b, out, -soft), fade(*ink_b, 0.0)),
            ] {
                self.corners.push(Corner { at, ink });
            }
        }
        for step in 0..steps.len().saturating_sub(1) as u32 {
            for side in 0..3 {
                let at = first + step * 4 + side;
                self.triangles
                    .extend([at, at + 1, at + 4, at + 1, at + 5, at + 4]);
            }
        }
    }
    /// A line through `points`, `wide` and coloured as told along it.
    pub fn line(&mut self, points: &[Point], soft: f32, along: impl Fn(f32) -> (f32, Ink)) {
        let last = points.len() - 1;
        let steps: Vec<Step> = (0..=last)
            .map(|i| {
                let (before, after) = (points[i.saturating_sub(1)], points[(i + 1).min(last)]);
                let way = unit([after[0] - before[0], after[1] - before[1]]);
                let side = [way[1], -way[0]];
                let (wide, ink) = along(i as f32 / last as f32);
                [
                    (add(points[i], side, wide / 2.0), ink),
                    (add(points[i], side, -wide / 2.0), ink),
                ]
            })
            .collect();
        self.ribbon(&steps, soft);
    }
    /// A light: `ink` at its centre, nothing at its rim.
    pub fn glow(&mut self, middle: Point, radii: Point, ink: Ink) {
        // A small one is round enough with fewer corners.
        let small = radii[0] < 12.0;
        let around: u32 = if small { 12 } else { 40 };
        let rings: &[f32] = if small {
            &[0.45, 1.0]
        } else {
            &[0.18, 0.36, 0.56, 0.78, 1.0]
        };
        let first = self.corners.len() as u32;
        self.corners.push(Corner { at: middle, ink });
        for &ring in rings {
            for i in 0..around {
                let (sin, cos) = (i as f32 / around as f32 * TAU).sin_cos();
                let left = (1.0 - ring) * (1.0 - ring) * (1.0 + ring * 0.6);
                self.corners.push(Corner {
                    at: [
                        middle[0] + cos * radii[0] * ring,
                        middle[1] + sin * radii[1] * ring,
                    ],
                    ink: fade(ink, left),
                });
            }
        }
        for i in 0..around {
            let next = (i + 1) % around;
            self.triangles
                .extend([first, first + 1 + i, first + 1 + next]);
            for ring in 1..rings.len() as u32 {
                let (inner, outer) = (first + 1 + (ring - 1) * around, first + 1 + ring * around);
                self.triangles.extend([
                    inner + i,
                    outer + i,
                    outer + next,
                    inner + i,
                    outer + next,
                    inner + next,
                ]);
            }
        }
    }
    /// A star of four points, two long and two short, with its own light.
    pub fn star(&mut self, middle: Point, size: f32, turn: f32, opacity: f32, soft: f32) {
        self.glow(middle, [size * 2.1; 2], fade(GOLD_LIGHT, 0.55 * opacity));
        let reach = |angle: f32| {
            // Deep hollows between the points.
            let (sin, cos) = angle.sin_cos();
            size * (sin.abs().powf(0.62) + cos.abs().powf(0.62)).powf(-1.0 / 0.62)
        };
        let around = if size < 7.0 { 16 } else { 48 };
        let first = self.corners.len() as u32;
        self.corners.push(Corner {
            at: middle,
            ink: fade(hex(0xFFFFFF), opacity),
        });
        for ring in 0..2 {
            for i in 0..around {
                let angle = i as f32 / around as f32 * TAU;
                let far = reach(angle) + if ring == 0 { 0.0 } else { soft };
                let way = turned([angle.cos(), angle.sin()], turn);
                // Each point has a lit side and a side in shade.
                let shade = 0.5 + 0.5 * (angle * 4.0).sin();
                let ink = blend(hex(0xFFF3CF), hex(0xFFC560), shade);
                self.corners.push(Corner {
                    at: add(middle, way, far),
                    ink: fade(ink, if ring == 0 { opacity } else { 0.0 }),
                });
            }
        }
        let around = around as u32;
        for i in 0..around {
            let next = (i + 1) % around;
            let (a, b) = (first + 1 + i, first + 1 + next);
            self.triangles
                .extend([first, a, b, a, a + around, b + around, a, b + around, b]);
        }
    }
    /// Paints it on a clear canvas, `scale` pixels to its unit: rows of red,
    /// green and blue already multiplied by the opacity after them.
    pub fn painted(&self, [width, height]: [usize; 2], scale: f32) -> Vec<Ink> {
        let mut canvas = vec![[0.0_f32; 4]; width * height];
        for corners in self.triangles.as_chunks::<3>().0 {
            let corners = corners.map(|corner| self.corners[corner as usize]);
            let [a, b, c] = corners.map(|corner| corner.at.map(|part| part * scale));
            let far = |[a, b]: [Point; 2], at: Point| {
                (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])
            };
            let area = far([a, b], c);
            if area.abs() < 1e-9 {
                continue;
            }
            // An edge two triangles share gives its points to one of them.
            let inside = |far: f32, [a, b]: [Point; 2]| {
                far > 0.0 || far == 0.0 && (a[1] < b[1] || a[1] == b[1] && a[0] < b[0])
            };
            let edges = [[b, c], [c, a], [a, b]];
            let reach = |axis: usize, end: usize| {
                let from = a[axis].min(b[axis]).min(c[axis]).max(0.0) as usize;
                let to = a[axis].max(b[axis]).max(c[axis]).max(0.0) as usize + 1;
                from..to.min(end)
            };
            for y in reach(1, height) {
                for x in reach(0, width) {
                    let at = [x as f32 + 0.5, y as f32 + 0.5];
                    let share = edges.map(|edge| far(edge, at) / area);
                    if !share
                        .iter()
                        .zip(edges)
                        .all(|(far, edge)| inside(*far, edge))
                    {
                        continue;
                    }
                    let ink: Ink = std::array::from_fn(|part| {
                        (0..3).map(|i| corners[i].ink[part] * share[i]).sum()
                    });
                    let under = &mut canvas[y * width + x];
                    for part in 0..4 {
                        let over = if part == 3 { 1.0 } else { ink[part] } * ink[3];
                        under[part] = over + under[part] * (1.0 - ink[3]);
                    }
                }
            }
        }
        canvas
    }
}

const GOLD_LIGHT: Ink = hex(0xFFE2A0);
const LILAC: Ink = hex(0xC9A6FF);
/// Where the vanes begin on the shaft, from the point at 0 to the tip at 1.
const VANES: f32 = 0.27;
/// How far the shaft curves aside at its tip.
const CURVE: f32 = 0.17;

impl Pose {
    /// The pose of a quill that floats at `middle`, at `time` seconds.
    pub fn floating(middle: Point, length: f32, time: f32) -> Self {
        Self {
            middle: [
                middle[0] + (time * 0.55).sin() * length * 0.012,
                middle[1] + (time * 0.9).sin() * length * 0.032,
            ],
            length,
            lean: 0.56 + (time * 0.62 + 0.8).sin() * 0.05,
            breeze: 1.0,
            time,
        }
    }
    /// The shaft at `s`, from its point to its tip, and its direction there.
    fn shaft(&self, s: f32) -> (Point, Point) {
        // The air bends the free end most.
        let bend = CURVE + self.breeze * 0.028 * (self.time * 1.25).sin();
        let at = [bend * s.max(0.0).powi(2), -s];
        let way = unit([2.0 * bend * s.max(0.0), -1.0]);
        (at, way)
    }
    fn place(&self, at: Point) -> Point {
        let at = turned([at[0] - CURVE * 0.3, at[1] + 0.5], self.lean);
        add(self.middle, at, self.length)
    }
    /// A place beside the shaft: `s` along it, `aside` from it.
    fn beside(&self, s: f32, aside: f32) -> Point {
        let (at, way) = self.shaft(s);
        self.place(add(at, [-way[1], way[0]], aside))
    }
    /// How far the vane reaches from the shaft at `t`, from its base to its tip.
    fn vane(t: f32, side: f32) -> f32 {
        let wide = if side < 0.0 { 0.150 } else { 0.112 };
        let grown = smooth(-0.10, 0.34, t).powf(0.8);
        wide * grown * (1.0 - t.powf(2.5)).max(0.0).powf(0.80)
    }
    /// A barb: its middle line and how wide it is at its root.
    fn barb(&self, t: f32, side: f32, seed: f32) -> [Point; 8] {
        // The vane has parted in places: the barbs there lean to either side.
        let gaps: &[(f32, f32)] = if side < 0.0 {
            &[(0.30, 1.0), (0.63, 0.75)]
        } else {
            &[(0.19, 0.8), (0.47, 1.0), (0.76, 0.6)]
        };
        let mut pull = 0.0;
        for (at, deep) in gaps {
            let off = t - at;
            if off.abs() < 0.075 {
                let near = 1.0 - off.abs() / 0.075;
                pull += off.signum() * near * near * deep;
            }
        }
        let s = VANES + (1.0 - VANES) * t;
        let (root, way) = self.shaft(s);
        let across = [-way[1] * side, way[0] * side];
        let open = mix(0.98, 0.30, t.powf(0.9)) - pull * 0.18;
        let reach = Self::vane(t, side) * (1.0 + 0.055 * (uneven(seed) - 0.5) - pull.abs() * 0.07);
        let length = reach / open.sin().max(0.3) + 0.030 * t;
        // A wave of air runs up the vane.
        let wave = self.breeze
            * (0.050 * (self.time * 2.1 - t * 5.5 + side).sin()
                + 0.022 * (self.time * 3.7 - t * 13.0).sin());
        let mut at = root;
        std::array::from_fn(|i| {
            let along = i as f32 / 7.0;
            if i > 0 {
                let angle = open * (1.12 - 0.62 * along) + wave * along * 2.0;
                let step = [
                    way[0] * angle.cos() + across[0] * angle.sin(),
                    way[1] * angle.cos() + across[1] * angle.sin(),
                ];
                at = add(at, step, length / 7.0);
            }
            at
        })
    }

    /// The quill itself. `soft` is a pixel, in the units of the picture.
    pub fn quill(&self, picture: &mut Picture, soft: f32) {
        self.down(picture, soft);
        for side in [1.0, -1.0] {
            self.vanes(picture, side, soft);
        }
        self.stem(picture, soft);
        self.nib(picture, soft);
    }
    /// The loose down where the vanes begin.
    fn down(&self, picture: &mut Picture, soft: f32) {
        for i in 0..26 {
            let seed = i as f32;
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let s = VANES - 0.045 + 0.10 * uneven(seed + 3.0);
            let (root, way) = self.shaft(s);
            let across = [-way[1] * side, way[0] * side];
            let long = 0.055 + 0.055 * uneven(seed + 9.0);
            let sway = self.breeze * 0.35 * (self.time * 1.7 + seed).sin();
            let mut at = root;
            let points: Vec<Point> = (0..9)
                .map(|k| {
                    let along = k as f32 / 8.0;
                    if k > 0 {
                        let angle = 1.75 - 1.5 * along * (0.4 + uneven(seed + 5.0)) + sway * along;
                        let step = [
                            way[0] * angle.cos() + across[0] * angle.sin(),
                            way[1] * angle.cos() + across[1] * angle.sin(),
                        ];
                        at = add(at, step, long / 8.0);
                    }
                    self.place(at)
                })
                .collect();
            let ink = blend(hex(0xFFF6E2), LILAC, uneven(seed + 1.0) * 0.6);
            let wide = self.length * 0.0055;
            picture.line(&points, soft, |along| {
                (
                    wide * (1.0 - 0.8 * along),
                    fade(ink, 0.75 * (1.0 - along * 0.75)),
                )
            });
        }
    }
    fn vanes(&self, picture: &mut Picture, side: f32, soft: f32) {
        // No more than the picture has room to show.
        let barbs = (self.length * 0.23).clamp(24.0, 110.0) as usize;
        let lit = [
            hex(0xEBD8FF),
            hex(0xFFFAEC),
            hex(0xFFF3D2),
            hex(0xFFE7AE),
            hex(0xFFD084),
        ];
        let shade = [
            hex(0xC3A2EE),
            hex(0xFFD6A4),
            hex(0xFFBE74),
            hex(0xF59A70),
            hex(0xDA7CB0),
        ];
        let (inks, rim) = if side < 0.0 {
            (&lit, hex(0xFFC07C))
        } else {
            (&shade, hex(0xA866D8))
        };
        for i in 0..barbs {
            let t = i as f32 / (barbs - 1) as f32;
            let seed = i as f32 + if side < 0.0 { 0.0 } else { 500.0 };
            let points = self.barb(t, side, seed);
            let next = self.barb(t + 2.1 / barbs as f32, side, seed);
            let base = scale(inks, t);
            let tone = 0.94 + 0.10 * uneven(seed + 40.0);
            let steps: Vec<Step> = (0..8)
                .map(|k| {
                    let along = k as f32 / 7.0;
                    let ink = blend(base, rim, smooth(0.45, 1.0, along) * 0.62);
                    let ink = [ink[0] * tone, ink[1] * tone, ink[2] * tone, 1.0];
                    // Light catches the upper edge, the lower one is in the
                    // shadow of the barb before.
                    let low = blend(ink, hex(0x6A3A78), 0.17);
                    let high = blend(ink, hex(0xFFFFFF), 0.30);
                    let thin = 1.0 - smooth(0.70, 1.0, along) * 0.85;
                    let far = [
                        mix(points[k][0], next[k][0], thin),
                        mix(points[k][1], next[k][1], thin),
                    ];
                    [(self.place(points[k]), low), (self.place(far), high)]
                })
                .collect();
            picture.ribbon(&steps, soft);
        }
        // The hollow along the shaft.
        let steps: Vec<Step> = (0..=24)
            .map(|k| {
                let t = k as f32 / 24.0;
                let s = VANES + (1.0 - VANES) * t * 0.97;
                let wide = 0.024 * (1.0 - t * 0.7);
                [
                    (self.beside(s, 0.0), fade(hex(0x5B3570), 0.42)),
                    (self.beside(s, side * wide), fade(hex(0x5B3570), 0.0)),
                ]
            })
            .collect();
        picture.ribbon(&steps, 0.0);
    }
    fn stem(&self, picture: &mut Picture, soft: f32) {
        let wide = |s: f32| 0.0125 * (1.0 - smooth(0.12, 1.0, s)).powf(0.75) + 0.0016;
        let band = |from: f32, to: f32, of: [f32; 2], inks: [Ink; 2]| -> Vec<Step> {
            (0..=30)
                .map(|k| {
                    let s = mix(from, to, k as f32 / 30.0);
                    of.map(|aside| self.beside(s, aside * wide(s)))
                        .into_iter()
                        .zip(inks)
                        .collect::<Vec<_>>()
                        .try_into()
                        .unwrap()
                })
                .collect()
        };
        picture.ribbon(
            &band(0.12, 0.985, [-1.0, 0.1], [hex(0xFFF9EA), hex(0xFFE9C4)]),
            soft,
        );
        picture.ribbon(
            &band(0.12, 0.985, [0.1, 1.0], [hex(0xFFE9C4), hex(0xB9785F)]),
            soft,
        );
    }
    /// The gold point: a collar, two shoulders, the slit and its eye.
    fn nib(&self, picture: &mut Picture, soft: f32) {
        // Along the nib from its point; half its width there.
        let outline = |s: f32| {
            let u = s / 0.135;
            if u < 0.72 {
                0.0012 + 0.0265 * (u / 0.72).powf(1.55)
            } else {
                mix(0.0277, 0.0150, smooth(0.72, 1.0, u))
            }
        };
        for (side, near, far) in [
            (-1.0, hex(0xFFF4CC), hex(0xF0B455)),
            (1.0, hex(0xE9A548), hex(0x9A5A3C)),
        ] {
            let steps: Vec<Step> = (0..=22)
                .map(|k| {
                    let s = 0.135 * k as f32 / 22.0;
                    let shine = (1.0 - ((s / 0.135 - 0.62) / 0.13).powi(2)).max(0.0) * 0.6;
                    [
                        (self.beside(s, 0.0), blend(near, hex(0xFFFFFF), shine * 0.6)),
                        (
                            self.beside(s, side * outline(s)),
                            blend(far, hex(0xFFF1C8), shine),
                        ),
                    ]
                })
                .collect();
            picture.ribbon(&steps, soft);
        }
        let slit: Vec<Point> = (0..6)
            .map(|k| self.beside(0.074 * k as f32 / 5.0, 0.0))
            .collect();
        picture.line(&slit, soft * 0.5, |_| (self.length * 0.0030, hex(0x4A2A3C)));
        let eye = self.beside(0.078, 0.0);
        let round: Vec<Step> = (0..=20)
            .map(|k| {
                let way = turned([1.0, 0.0], k as f32 / 20.0 * TAU);
                [
                    (add(eye, way, self.length * 0.0068), hex(0x3A2036)),
                    (eye, hex(0x3A2036)),
                ]
            })
            .collect();
        picture.ribbon(&round, soft * 0.5);
        for (s, high) in [(0.128, 0.011), (0.146, 0.007)] {
            let ring: Vec<Step> = (0..=8)
                .map(|k| {
                    let aside = mix(-1.0, 1.0, k as f32 / 8.0);
                    let light = (1.0 - ((aside + 0.35) / 0.8).powi(2)).max(0.0);
                    let ink = blend(hex(0x9A5A3C), hex(0xFFF6D6), light);
                    let sag = (1.0 - aside * aside) * 0.005;
                    [
                        (self.beside(s - sag, aside * 0.0185), ink),
                        (self.beside(s + high - sag, aside * 0.0185), ink),
                    ]
                })
                .collect();
            picture.ribbon(&ring, soft);
        }
    }

    /// Where the star is after `turns` around the quill, and how near: 1 in
    /// front of it, -1 behind.
    fn orbit(&self, turns: f32) -> (Point, f32) {
        let (sin, cos) = (turns * TAU).sin_cos();
        // It climbs and comes back down as it goes round.
        let s = 0.56 + 0.20 * (turns * TAU * 0.21).sin();
        let wide = 0.255 + 0.03 * (turns * 1.7).sin();
        let aside = cos * wide;
        let at = [aside, -s - 0.10 * aside + sin * wide * 0.36];
        (self.place([at[0] + CURVE * s * s, at[1]]), sin)
    }
    /// The star and the light it leaves, in front of the quill or behind it.
    pub fn magic(&self, picture: &mut Picture, turns: f32, front: bool, soft: f32) {
        const TAIL: usize = 72;
        const LONG: f32 = 0.92;
        let trail: Vec<(Point, f32, f32)> = (0..=TAIL)
            .map(|i| {
                let past = i as f32 / TAIL as f32;
                let (at, near) = self.orbit(turns - past * LONG);
                (at, near, past)
            })
            .collect();
        for run in trail.chunk_by(|a, b| (a.1 >= 0.0) == (b.1 >= 0.0)) {
            if (run[0].1 >= 0.0) != front {
                continue;
            }
            // One more step joins it to the part on the other side.
            let end = trail
                .iter()
                .position(|step| step.2 == run[run.len() - 1].2)
                .unwrap();
            let start = end + 1 - run.len();
            let run = &trail[start..(end + 2).min(trail.len())];
            if run.len() < 2 {
                continue;
            }
            let points: Vec<Point> = run.iter().map(|step| step.0).collect();
            for (wide, strength, ink) in [
                (0.050, 0.22, LILAC),
                (0.017, 0.60, GOLD_LIGHT),
                (0.0055, 1.0, hex(0xFFFDF2)),
            ] {
                picture.line(&points, soft + self.length * wide * 0.3, |along| {
                    let at = &run[(along * (run.len() - 1) as f32).round() as usize];
                    let left = 1.0 - at.2;
                    let depth = 0.80 + 0.20 * at.1;
                    (
                        self.length * wide * left.powf(0.7) * depth * 0.7,
                        fade(ink, strength * left.powf(1.5) * (0.55 + 0.45 * depth)),
                    )
                });
            }
        }
        // Sparks fall from it and go out.
        for i in 0..26 {
            let every = 0.052;
            let born = (turns / every).floor() - i as f32;
            let age = (turns / every - born) / 26.0;
            let (from, near) = self.orbit(born * every);
            if (near >= 0.0) != front {
                continue;
            }
            let drift = [
                (uneven(born) - 0.5) * 0.12,
                (uneven(born + 7.0) - 0.25) * 0.10 + age * 0.06,
            ];
            let at = add(from, drift, self.length * age.sqrt());
            let twinkle = 0.6 + 0.4 * (age * 30.0 + born).sin();
            let size = self.length * (0.007 + 0.014 * uneven(born + 2.0)) * (1.0 - age * 0.6);
            picture.star(at, size, born, (1.0 - age).powf(1.3) * twinkle, soft);
        }
        let (at, near) = self.orbit(turns);
        if (near >= 0.0) == front {
            let size = self.length * 0.078 * (0.84 + 0.22 * near);
            picture.star(at, size, turns * TAU * 0.5, 1.0, soft);
        }
    }
}

/// The circle of light the quill floats over, seen from the side.
pub fn circle(
    picture: &mut Picture,
    middle: Point,
    radius: f32,
    time: f32,
    strength: f32,
    soft: f32,
) {
    const FLAT: f32 = 0.27;
    let on = |angle: f32, far: f32| {
        [
            middle[0] + angle.cos() * radius * far,
            middle[1] + angle.sin() * radius * far * FLAT,
        ]
    };
    picture.glow(
        middle,
        [radius * 1.35, radius * 1.35 * FLAT],
        fade(hex(0x9C78F0), 0.55 * strength),
    );
    let ring = |picture: &mut Picture, far: f32, wide: f32, ink: Ink| {
        let points: Vec<Point> = (0..=96).map(|i| on(i as f32 / 96.0 * TAU, far)).collect();
        picture.line(&points, soft, |along| {
            // Nearer, brighter.
            let near = 0.62 + 0.38 * (along * TAU).sin();
            (wide * near, fade(ink, strength * near))
        });
    };
    ring(picture, 1.0, 0.7, GOLD_LIGHT);
    ring(picture, 0.91, 0.2, fade(LILAC, 0.8));
    ring(picture, 0.56, 0.3, fade(LILAC, 0.8));
    // Two squares make the eight-pointed star inside.
    for turn in [0.0, PI / 4.0] {
        for i in 0..4 {
            let angle = |i: i32| time * 0.12 + turn + i as f32 * PI / 2.0;
            picture.line(&[on(angle(i), 0.91), on(angle(i + 1), 0.91)], soft, |_| {
                (0.1, fade(GOLD_LIGHT, 0.42 * strength))
            });
        }
    }
    for i in 0..36 {
        let angle = -time * 0.09 + i as f32 / 36.0 * TAU;
        let near = 0.55 + 0.45 * angle.sin();
        let long = if i % 3 == 0 { 0.105 } else { 0.045 };
        picture.line(&[on(angle, 1.03), on(angle, 1.03 + long)], soft, |_| {
            (0.2, fade(GOLD_LIGHT, 0.7 * near * strength))
        });
    }
}
