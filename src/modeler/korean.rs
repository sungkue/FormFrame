//! Small single-storey Korean buildings. One structural grid, one roof, +Z entry.
use super::{
    build::mesh::{build_analytic_shape, patch},
    materials::srgb_to_linear_channel,
    script::{ScriptPart, ScriptScene},
    types::{Dir, RawMesh, ResolvedMaterial, ShapeSpec},
};
use crate::{
    J, R, fail,
    math::{Q, V},
};
#[path = "korean_bridges.rs"]
mod bridges;
#[path = "korean_mills.rs"]
mod mills;
#[path = "korean_roof.rs"]
mod roof;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Roof {
    Straw,
    Tile,
    Shingle,
    Bark,
}

struct Frame(ScriptScene);
const WOOD: u32 = 0x715037;
const DARK: u32 = 0x483425;
const STONE: u32 = 0xa39883;
const EARTH: u32 = 0xc1a582;
impl Frame {
    fn part(&mut self, mesh: RawMesh, c: u32) {
        let mat = format!("ink{c:06x}");
        self.0.materials.entry(mat.clone()).or_insert_with(|| {
            let srgb = [16, 8, 0].map(|i| ((c >> i) & 255u32) as f64 / 255.);
            let [r, g, b] = srgb.map(srgb_to_linear_channel);
            ResolvedMaterial {
                name: mat.clone(),
                look: "matte".into(),
                srgb,
                srgb_hex: format!("#{c:06x}"),
                linear_rgba: [r, g, b, 1.],
                metallic: 0.,
                roughness: 0.91,
                wear: 0.,
                shot_preset: "matte",
                double_sided: true,
                emissive_linear: None,
                grain: None,
            }
        });
        self.0.parts.push(ScriptPart {
            name: format!("member{}", self.0.parts.len()),
            mesh,
            mat,
            deform: None,
            parent_bone: None,
        });
    }
    fn patch(&mut self, rows: &[Vec<V>], c: u32) -> R<()> {
        self.part(patch(rows, false, false)?, c);
        Ok(())
    }
    fn block(&mut self, p: V, size: [f64; 3], c: u32) -> R<()> {
        let mut m = build_analytic_shape(&ShapeSpec::Box {
            size,
            bevel: 0.,
            segs: 1,
        })?;
        for v in &mut m.pos {
            *v = *v + p
        }
        self.part(m, c);
        Ok(())
    }
    fn span(&mut self, a: V, b: V, shape: ShapeSpec, c: u32) -> R<()> {
        let q = Q::arc(V(0., 1., 0.), (b - a).unit());
        let mut m = build_analytic_shape(&shape)?;
        for v in &mut m.pos {
            *v = q.rot(*v) + (a + b) * 0.5
        }
        for v in &mut m.nrm {
            *v = q.rot(*v)
        }
        self.part(m, c);
        Ok(())
    }
    fn beam(&mut self, a: V, b: V, width: f64, c: u32) -> R<()> {
        self.span(
            a,
            b,
            ShapeSpec::Box {
                size: [width, (b - a).len(), width],
                bevel: 0.,
                segs: 1,
            },
            c,
        )
    }
    fn rod(&mut self, a: V, b: V, r: f64, c: u32) -> R<()> {
        self.span(
            a,
            b,
            ShapeSpec::Cyl {
                r_top: r,
                r_bottom: r,
                h: (b - a).len(),
                axis: Dir::Up,
                segs: 8,
            },
            c,
        )
    }
    fn stone(&mut self, p: V, r: [f64; 3], c: u32) -> R<()> {
        let mut m = build_analytic_shape(&ShapeSpec::Sphere {
            r: 1.,
            scale: r,
            segs: 9,
            rings: 5,
        })?;
        for v in &mut m.pos {
            *v = *v + p
        }
        self.part(m, c);
        Ok(())
    }
    // Sill, paired timber leaves and recessed paper lattice. Backing stops at the jambs.
    fn doors(&mut self, x: f64, z: f64, y: f64, width: f64, h: f64, store: bool) -> R<()> {
        let w = width * 0.5;
        for hand in [-1., 1.] {
            let cx = x + hand * w * 0.5;
            self.block(V(cx, y + h * 0.5, z), [w - 0.009, h, 0.06], DARK)?;
            if store {
                for j in 0..5 {
                    self.block(
                        V(cx + w * (j as f64 - 2.) / 5., y + h * 0.5, z + 0.041),
                        [w / 5. - 0.013, h - 0.06, 0.025],
                        if j % 2 == 0 { WOOD } else { 0x886344 },
                    )?;
                }
                for v in [0.18, 0.81] {
                    self.block(V(cx, y + h * v, z + 0.066), [w - 0.02, 0.08, 0.035], DARK)?;
                }
            } else {
                let paper = h * 0.7;
                let mid = y + h * 0.60;
                self.block(V(cx, mid, z + 0.034), [w - 0.092, paper, 0.012], 0xead9b6)?;
                for j in -2..=2 {
                    self.block(
                        V(cx + j as f64 * (w - 0.08) / 6., mid, z + 0.05),
                        [0.019, paper, 0.022],
                        WOOD,
                    )?;
                }
                let rows = if h > 1.2 { 10 } else { 5 };
                for j in 1..rows {
                    self.block(
                        V(cx, mid + paper * (j as f64 / rows as f64 - 0.5), z + 0.051),
                        [w - 0.08, 0.018, 0.019],
                        WOOD,
                    )?;
                }
                self.block(
                    V(cx, y + h * 0.128, z + 0.035),
                    [w - 0.09, h * 0.17, 0.018],
                    0x876044,
                )?;
            }
            self.rod(
                V(x + hand * 0.068, y + h * 0.43, z + 0.035),
                V(x + hand * 0.068, y + h * 0.43, z + 0.092),
                0.026,
                0x36332c,
            )?;
        }
        Ok(())
    }

    fn kiln(&mut self, variant: u32, seed: u32) -> R<()> {
        let r = 1.35 + variant as f64 * 0.22;
        let mut dome = build_analytic_shape(&ShapeSpec::Sphere {
            r: 1.,
            scale: [r, 1.68, r],
            segs: 30,
            rings: 16,
        })?;
        // Trim the buried hemisphere at the foot.
        dome.tris
            .retain(|t| t.iter().any(|&i| dome.pos[i as usize].1 > 0.001));
        for p in &mut dome.pos {
            p.1 = p.1.max(0.)
        }
        self.part(dome, 0x9d704e);
        self.block(V(0., 0.42, r - 0.035), [0.65, 0.84, 0.24], 0x322722)?;
        for i in 0..9 {
            let t = std::f64::consts::PI * i as f64 / 8.;
            self.stone(
                V(0.45 * t.cos(), 0.66 + 0.39 * t.sin(), r + 0.04),
                [0.145, 0.17, 0.18],
                STONE,
            )?;
        }
        for side in [-1., 1.] {
            for j in 0..3 {
                self.stone(
                    V(side * 0.44, 0.13 + j as f64 * 0.22, r + 0.05),
                    [0.164, 0.14, 0.18],
                    0x978674,
                )?;
            }
        }
        for j in 0..26 {
            let t = 0.45 + (std::f64::consts::TAU - 0.90) * j as f64 / 25.;
            self.stone(
                V(r * t.sin(), 0.14, r * t.cos()),
                [0.195, 0.17, 0.19],
                STONE - ((j + seed % 3) % 3) * 0x070707,
            )?;
        }
        for j in 0..6 {
            self.block(
                V(0., 1.04 + 0.201 * j as f64, -r * 0.69),
                [0.57 - 0.034 * j as f64, 0.2, 0.5 - 0.025 * j as f64],
                0x89604a,
            )?;
        }
        Ok(())
    }
}
pub const STYLES: [&str; 24] = [
    "choga",
    "neowa",
    "gulpi",
    "granary",
    "farm_shelter",
    "jumak",
    "ink_workshop",
    "charcoal_kiln",
    "watermill",
    "water_pestle",
    "jeongja",
    "pond_pavilion",
    "lookout",
    "cloister",
    "hermitage",
    "sansingak",
    "seonangdang",
    "iljumun",
    "temple",
    "bell_tower",
    "temple_ruins",
    "footbridge",
    "covered_bridge",
    "stair_bridge",
];

pub(super) fn from_job(item: &J, seed: u32) -> R<ScriptScene> {
    let id = if item["style"] == J::Null {
        1 + seed % 24
    } else {
        let style = item["style"].s()?;
        STYLES
            .iter()
            .position(|&s| s == style)
            .ok_or_else(|| format!("unknown Korean style, expected {}", STYLES.join(", ")))?
            as u32
            + 1
    };
    let variant = if item["variant"] == J::Null {
        seed % 2
    } else {
        match item["variant"].s()? {
            "a" => 0,
            "b" => 1,
            _ => return fail("variant must be a or b"),
        }
    };
    generate(id, variant, seed)
}

pub fn generate(id: u32, variant: u32, seed: u32) -> R<ScriptScene> {
    if !(1..=24).contains(&id) || variant > 1 {
        return fail("expected Korean style 1..24 and variant 0..1");
    }
    let mut f = Frame(ScriptScene {
        parts: vec![],
        materials: Default::default(),
        landmarks: Default::default(),
        pivot: None,
    });
    match id {
        8 => f.kiln(variant, seed)?,
        9 | 10 => mills::build(&mut f, id, variant, seed)?,
        22..=24 => bridges::build(&mut f, id, variant, seed)?,
        _ => f.house(id, variant, seed)?,
    }
    Ok(f.0)
}

impl Frame {
    // Wheel-thrown earthenware. A narrow foot, rounded shoulder and overhanging lid.
    fn onggi(&mut self, foot: V, h: f64, glaze: u32) -> R<()> {
        let ring = |y: f64, radius: f64| {
            (0..=12)
                .map(|j| {
                    let a = std::f64::consts::TAU * (j % 12) as f64 / 12.;
                    foot + V(radius * a.cos(), y, radius * a.sin()) * h
                })
                .collect::<Vec<_>>()
        };
        self.patch(
            &[
                ring(0., 0.25),
                ring(0.14, 0.33),
                ring(0.52, 0.41),
                ring(0.72, 0.38),
                ring(0.86, 0.28),
                ring(0.91, 0.29),
            ],
            glaze,
        )?;
        self.rod(
            foot + V::Y * (h * 0.88),
            foot + V::Y * (h * 0.94),
            h * 0.34,
            DARK,
        )?;
        self.stone(
            foot + V::Y * (h * 0.94),
            [h * 0.327, h * 0.068, h * 0.327],
            glaze,
        )
    }

    fn house(&mut self, id: u32, v: u32, seed: u32) -> R<()> {
        use Roof::*;
        let mix = seed.wrapping_mul(0x9e3779b9).rotate_left(13) ^ id.wrapping_mul(0x7feb352d);
        // Each footprint has exactly one roof. Width is measured in bays, depth in metres.
        let (count, pitch, d, kind) = match id {
            1 => (3 + v, 1.33, 1.19, Straw),
            2 => (2 + v, 1.58, 1.35, Shingle),
            3 => (2 + v, 1.42, 1.23, Bark),
            4 => (2 + v, 1.32, 1.06, if v == 0 { Straw } else { Shingle }),
            5 => (1 + v, 1.83, 0.91, Straw),
            6 => (3 + v, 1.45, 1.31, Straw),
            7 => (2 + v, 1.65, 1.26, Tile),
            11 => (2 + v, 1.53, 1.04, Tile),
            12 => (2 + v, 1.46, 1.20, if v == 0 { Tile } else { Straw }),
            13 => (1 + v, 1.94, 0.98, Shingle),
            14 => (3 + v, 1.32, 0.86, Tile),
            15 => (2 + v, 1.46, 1.16, Tile),
            16 => (1 + v, 1.85, 1.03, Tile),
            17 => (1 + v, 1.67, 0.92, if v == 0 { Straw } else { Bark }),
            18 => (
                1,
                1.82 + v as f64 * 0.32,
                0.83,
                if v == 0 { Straw } else { Tile },
            ),
            19 => (3, 1.52 + v as f64 * 0.1, 1.38, Tile),
            20 => (1, 2.06 + v as f64 * 0.28, 1.02, Tile),
            21 => (3 + v, 1.28, 1.08, Tile),
            _ => unreachable!(),
        };
        let pitch = pitch * (0.97 + 0.06 * (mix & 255) as f64 / 255.);
        let pitch = pitch.min(5.56 / count as f64);
        let w = count as f64 * pitch * 0.5;
        let open = matches!(id, 5 | 11..=14 | 18 | 20);
        let floor = match id {
            4 => 0.46,
            12 | 13 => 0.43,
            18 => 0.,
            _ => 0.22,
        };
        let h = floor
            + match id {
                5 | 17 | 13 => 1.85,
                18 => 2.22,
                19 | 20 => 2.33,
                _ => 2.05,
            };
        let wood = match id {
            2 | 3 => 0x664a34,
            16 | 19 | 20 => 0x79432d,
            _ => WOOD,
        };
        let door = if count == 1 {
            0
        } else if count == 3 {
            1
        } else {
            (mix >> 9) % count
        };
        let center = |j: u32| -w + pitch * (j as f64 + 0.5);
        let porch = match id {
            1 | 6 | 7 | 15 => 0.57 + 0.09 * v as f64,
            _ if open => 0.,
            _ => 0.38,
        };
        let front = d - porch;
        if !matches!(id, 12 | 13 | 18 | 4) {
            self.block(
                V(0., 0.061, 0.),
                [2. * w + 0.18, 0.125, 2. * d + 0.18],
                0x948876,
            )?;
            for s in [-1., 1.] {
                for j in 0..count * 4 {
                    let z = s * (d + 0.078);
                    self.stone(
                        V(-w + (j as f64 + 0.5) * pitch / 4., 0.068, z),
                        [pitch * 0.142, 0.086, 0.113],
                        STONE - ((j + (mix & 3)) % 3) * 0x070605,
                    )?;
                }
            }
        }
        for j in 0..=count {
            let x = -w + j as f64 * pitch;
            for z in [-d, front] {
                self.stone(V(x, 0.106, z), [0.214, 0.15, 0.20], STONE)?;
                if id == 21 {
                    if (mix.rotate_left(j) & 1) == 0 {
                        self.rod(V(x, 0.2, z), V(x, 0.42, z), 0.085, DARK)?;
                    }
                    continue;
                }
                self.rod(V(x, 0.18, z), V(x, h + 0.025, z), 0.087, wood)?;
                self.block(V(x, h - 0.166, z), [0.235, 0.107, 0.246], WOOD)?;
            }
            if id != 21 {
                self.block(V(x, h - 0.04, 0.), [0.132, 0.14, 2. * d + 0.47], DARK)?;
            }
        }
        if id == 21 {
            return Ok(());
        }
        for z in [-d, front] {
            self.block(V(0., h - 0.074, z), [w * 2. + 0.36, 0.155, 0.151], wood)?;
        }
        if id != 18 {
            self.block(
                V(0., floor - 0.086, 0.),
                [2. * w + 0.22, 0.12, 2. * d + 0.23],
                DARK,
            )?;
            for j in 0..count * 7 {
                self.block(
                    V(-w + (j as f64 + 0.5) * pitch / 7., floor - 0.024, 0.),
                    [pitch / 7. - 0.006, 0.048, 2. * d + 0.18],
                    if j % 3 == 0 { 0x946e49 } else { 0x876445 },
                )?;
            }
        }
        if !open {
            let wall = h - floor - 0.16;
            let mid = floor + wall * 0.5;
            let clay = if matches!(id, 15 | 16 | 19 | 7) {
                0xd5c6a8
            } else {
                EARTH
            };
            for s in [-1., 1.] {
                let x = w * s;
                self.block(
                    V(x, mid, -porch * 0.5),
                    [0.087, wall, d + front - 0.14],
                    clay,
                )?;
                for z in [-d * 0.5, 0., front * 0.5] {
                    self.block(V(x, mid, z), [0.116, wall, 0.071], wood)?;
                }
                for y in [floor + 0.1, mid - 0.24] {
                    self.block(V(x, y, -porch * 0.5), [0.13, 0.055, d + front - 0.15], wood)?;
                }
            }
            for j in 0..count {
                let x = center(j);
                self.block(V(x, mid, -d), [pitch - 0.128, wall, 0.089], clay)?;
                if j == door || id == 19 {
                    self.doors(x, front, floor, pitch - 0.14, wall, id == 4 || id == 17)?;
                } else if matches!(id, 6 | 7) && j == (door + 1) % count {
                    // Open maru between the room and work bay.
                    self.block(V(x, floor + 0.08, front), [pitch - 0.14, 0.15, 0.12], wood)?;
                } else if matches!(id, 2 | 4) {
                    for course in 0..13 {
                        self.block(
                            V(x, floor + (course as f64 + 0.5) * wall / 13., front),
                            [pitch - 0.132, wall / 13. - 0.008, 0.103],
                            if course % 3 == 0 { 0x8e6943 } else { 0x775439 },
                        )?;
                    }
                } else {
                    let wi = (pitch - 0.35).min(0.94);
                    let win = wall * 0.46;
                    let low = 0.38 * wall;
                    for (y, height) in [
                        (floor + low * 0.5, low),
                        (
                            floor + low + win + (wall - low - win) * 0.5,
                            wall - low - win,
                        ),
                    ] {
                        self.block(V(x, y, front), [pitch - 0.13, height, 0.094], clay)?;
                    }
                    let strip = (pitch - 0.13 - wi) * 0.5;
                    for s in [-1., 1.] {
                        self.block(
                            V(x + s * (wi + strip) * 0.5, floor + low + win * 0.5, front),
                            [strip, win, 0.094],
                            clay,
                        )?;
                    }
                    self.doors(x, front, floor + low, wi, win, false)?;
                    self.block(
                        V(x, floor + low - 0.035, front),
                        [pitch - 0.13, 0.07, 0.146],
                        wood,
                    )?;
                }
            }
            // Exposed posts keep the outer lintel off the recessed paper doors.
            if porch > 0.5 {
                for j in 0..=count {
                    let a = V(-w + pitch * j as f64, floor, d);
                    self.rod(a, a + V::Y * (h - floor - 0.10), 0.069, wood)?;
                    self.block(a + V::Y * (h - floor - 0.18), [0.22, 0.12, 0.18], wood)?;
                }
                self.block(V(0., h - 0.085, d), [2. * w + 0.26, 0.135, 0.15], DARK)?;
            }
            // One unobstructed approach aligned to the actual door bay.
            let steps = if id == 4 { 3 } else { 1 };
            for i in 0..steps {
                let y = floor * (steps - i) as f64 / (steps + 1) as f64;
                self.block(
                    V(center(door), y * 0.5, d + 0.283 + 0.291 * i as f64),
                    [(pitch - 0.20).min(1.17), y, 0.293],
                    STONE,
                )?;
            }
        } else if matches!(id, 11..=14) {
            for sign in [-1., 1.] {
                self.block(V(sign * w, floor + 0.54, 0.), [0.077, 0.07, 2. * d], wood)?;
                for k in 1..9 {
                    self.block(
                        V(sign * w, floor + 0.27, d * (k as f64 / 4.5 - 1.)),
                        [0.043, 0.54, 0.043],
                        wood,
                    )?;
                }
            }
            self.block(V(0., floor + 0.54, -d), [2. * w, 0.072, 0.081], wood)?;
            for k in 1..count * 6 {
                self.block(
                    V(-w + pitch * k as f64 / 6., floor + 0.27, -d),
                    [0.041, 0.54, 0.041],
                    wood,
                )?;
            }
            self.block(
                V(center(door), floor * 0.25, d + 0.28),
                [1.04, floor * 0.5, 0.32],
                STONE,
            )?;
        } else if id == 20 {
            self.rod(V(0., h - 0.51, 0.), V(0., h - 0.08, 0.), 0.045, DARK)?;
            let bell = build_analytic_shape(&ShapeSpec::Cyl {
                r_bottom: 0.428,
                r_top: 0.3,
                h: 0.76,
                axis: Dir::Up,
                segs: 24,
            })?;
            let mut bell = bell;
            for p in &mut bell.pos {
                p.1 += h - 0.86;
            }
            self.part(bell, 0x5b6451);
            for (dy, r) in [(0.46, 0.31), (0.62, 0.342), (1.15, 0.436), (1.25, 0.457)] {
                self.rod(V(0., h - dy, 0.), V(0., h - dy + 0.041, 0.), r, 0x746948)?;
            }
        }
        // Keep the work yard on the side opposite the entrance. Its width is
        // part of the generated bounds used by the valley's plot reservation.
        let side = if center(door) > 0. { -1. } else { 1. };
        if matches!(id, 1..=3 | 6 | 7 | 15) {
            // Freestanding ondol chimney outside the drip edge, stone plinth and clay courses.
            let base = V(-side * (w + 0.69), 0., -d * 0.52);
            self.block(base + V::Y * 0.16, [0.59, 0.32, 0.61], STONE)?;
            let courses = 8 + (mix >> 14) % 3;
            for k in 0..courses {
                let r = 0.246 - 0.007 * k as f64;
                let a = base + V::Y * (0.32 + 0.217 * k as f64);
                self.rod(
                    a,
                    a + V::Y * 0.217,
                    r,
                    if k % 3 == 0 { 0x856856 } else { 0xa28469 },
                )?;
                self.rod(a, a + V::Y * 0.032, r + 0.008, 0x68564a)?;
            }
            let cap = base + V::Y * (0.32 + 0.217 * courses as f64);
            for x in [-0.12, 0.12] {
                self.block(cap + V(x, 0.076, 0.), [0.062, 0.16, 0.24], DARK)?;
            }
            self.block(cap + V::Y * 0.19, [0.48, 0.072, 0.46], 0x574f46)?;
            self.stone(cap + V::Y * 0.252, [0.15, 0.07, 0.12], STONE)?;
        }
        if matches!(id, 1 | 6 | 15) {
            let base = V(side * (w + 0.59), 0., d * 0.48);
            self.block(base + V::Y * 0.07, [0.77, 0.14, 1.65], STONE)?;
            for (x, z, h, c) in [
                (0., -0.48, 0.69, 0x593c31),
                (-0.07, 0.104, 0.58, 0x744c35),
                (0.09, 0.57, 0.45, 0x49342c),
            ] {
                self.onggi(base + V(side * x, 0.14, z), h, c)?;
            }
        } else if matches!(id, 2..=4 | 7) {
            // Split wood drying off the soil, log ends facing the yard.
            let base = V(side * (w + 0.57), 0., d * 0.31);
            for z in [-0.34, 0.34] {
                self.beam(
                    base + V(-0.34, 0.065, z),
                    base + V(0.34, 0.065, z),
                    0.13,
                    DARK,
                )?;
            }
            for row in 0..4 {
                for j in 0..(5 - row) {
                    let p = base
                        + V(
                            (j as f64 - 2. + 0.5 * row as f64) * 0.142,
                            0.20 + 0.121 * row as f64,
                            0.,
                        );
                    let end = p + V(0., 0., 0.49 + 0.024 * ((j + row) % 3) as f64);
                    self.rod(p - V(0., 0., 0.52), end, 0.071, WOOD)?;
                    self.rod(end, end + V(0., 0., 0.012), 0.056, 0xb6976d)?;
                }
            }
        }
        if matches!(id, 1 | 3 | 6 | 7 | 15) {
            // A side bay of the toenmaru projects into the yard, leaving the door steps free.
            let x = center(if side < 0. { 0 } else { count - 1 });
            let len = pitch - 0.16;
            for dx in [-1., 1.] {
                let p = V(x + dx * (len * 0.5 - 0.074), 0., d + 0.52);
                self.stone(p + V::Y * 0.076, [0.145, 0.10, 0.16], STONE)?;
                self.beam(
                    p + V::Y * (floor - 0.11),
                    p + V(0., floor - 0.11, -0.43),
                    0.115,
                    DARK,
                )?;
            }
            for k in 0..4 {
                self.block(
                    V(x, floor - 0.031, d + 0.175 + 0.139 * k as f64),
                    [len, 0.062, 0.134],
                    if k % 2 == 0 { WOOD } else { 0x946e49 },
                )?;
            }
            if id == 1 || id == 6 {
                let rail = V(x, h - 0.29, d + 0.084);
                for dx in [-0.39, 0.39] {
                    self.rod(rail + V(dx, 0., 0.), rail + V(dx, 0.26, 0.), 0.014, DARK)?;
                }
                self.rod(rail - V(0.48, 0., 0.), rail + V(0.48, 0., 0.), 0.028, WOOD)?;
                for k in 0..3 {
                    let a = rail + V(0.29 * (k as f64 - 1.), 0., 0.);
                    let b = a - V::Y * (0.28 + 0.087 * ((k + v) % 3) as f64);
                    self.rod(a, b, 0.012, DARK)?;
                    self.block(b, [0.215, 0.235, 0.148], 0xaf8150)?;
                    self.block(b, [0.022, 0.246, 0.161], 0x715330)?;
                }
            }
        }
        let rw = w + 0.39;
        let rd = d + 0.39;
        self.roof(
            V(0., h + 0.054, 0.),
            rw,
            rd,
            rd * if kind == Straw { 0.60 } else { 0.515 },
            kind,
            mix,
        )
    }
}
#[test]
fn modest_village_bounds_and_motion() -> R<()> {
    for id in 1..=24 {
        for v in 0..=1 {
            for s in [0, 981, 1453, 3002, u32::MAX] {
                let f = generate(id, v, s)?;
                assert!(!f.parts.is_empty());
                for part in &f.parts {
                    assert!(f.materials.contains_key(&part.mat));
                    assert!(
                        part.mesh
                            .pos
                            .iter()
                            .all(|p| p.0.abs() < 3.8 && p.1 < 4.1 && p.2.abs() < 4.25),
                        "oversize {id}/{v}/{s}: {}",
                        part.name
                    );
                }
                assert_eq!(
                    f.parts
                        .iter()
                        .any(|p| p.name.starts_with("wheel") || p.name.starts_with("lever")),
                    matches!(id, 9 | 10)
                );
            }
        }
    }
    Ok(())
}
