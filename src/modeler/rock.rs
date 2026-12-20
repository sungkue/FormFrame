//! Procedural boulder: a soft-max of seeded fracture planes (convex SDF) plus ridge/erosion/strata
//! detail, sampled radially on a lat-long sphere so the mesh is always closed and star-shaped.
//! Grid vertices slide onto nearby fracture edges and bedding planes so a coarse mesh keeps them.
//! Edges carry irregular chips sized to the grid, which break up the silhouette at no extra cost.
use super::RawMesh;
use crate::V;
use std::f64::consts::{PI, TAU};

const RINGS: usize = 17;
const SEGS: usize = 26;

struct Rng(u64);
impl Rng {
    // splitmix64
    fn f(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn r(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn dir(&mut self) -> V {
        let z = self.r(-1., 1.);
        let t = self.r(0., TAU);
        let s = (1. - z * z).sqrt();
        V(s * t.cos(), z, s * t.sin())
    }
}

struct Wave {
    k: V,
    phase: f64,
    amp: f64,
    ridge: bool,
}

struct Strata {
    axis: V,
    warp: V,
    freq: f64,
    phase: f64,
    amp: f64,
    /// Erosion depth per bed, alternating hard and soft.
    beds: [f64; 8],
}

impl Strata {
    /// Bed coordinate: integers are bedding planes.
    fn level(&self, p: V) -> f64 {
        self.axis.dot(p) * self.freq + self.phase + 0.4 * self.warp.dot(p).sin()
    }

    fn erosion(&self, p: V) -> f64 {
        let g = self.level(p);
        // Ledge: blend between neighbouring beds, centred on the bedding plane.
        let h = g + 0.175;
        let bed = |i: f64| self.beds[i.rem_euclid(8.) as usize % 8];
        let u = ((h - h.floor()) / 0.35).min(1.);
        let (below, above) = (bed(h.floor() - 1.), bed(h.floor()));
        below + (above - below) * u * u * (3. - 2. * u) + self.amp * (PI * g).cos().powi(4)
    }
}

/// Broad water-worn hollow.
struct Scour {
    center: V,
    radius: f64,
    depth: f64,
}

/// Irregular bites along fracture edges. Waves run over the ray direction and lengths are in grid
/// cells, so the wear scales with the rock and the mesh can always resolve it.
struct Chips {
    waves: [(V, f64); 2],
}

impl Chips {
    /// Coarsest angular grid spacing.
    const CELL: f64 = TAU / SEGS as f64;
    const DEPTH: f64 = 0.25;
    const WIDTH: f64 = 0.4;

    /// Removed depth at `p`, where `gap` is how far the second-highest face lies below the highest.
    fn erosion(&self, p: V, gap: f64) -> f64 {
        let cell = Self::CELL * p.len();
        let dir = p.unit();
        let [a, b] = self.waves.map(|(k, phase)| (k.dot(dir) + phase).sin());
        let bite = (0.5 + 0.25 * (a + b)).powi(2);
        Self::DEPTH * cell * bite * (-(gap / (Self::WIDTH * cell)).powi(2)).exp()
    }
}

struct Field {
    planes: Vec<(V, f64)>,
    /// Broken-out corner: the region beyond both planes is removed. Neither half-space contains
    /// the origin, so the body stays star-shaped.
    notch: Option<[(V, f64); 2]>,
    scour: Option<Scour>,
    bevel: f64,
    bevel_wave: V,
    bevel_phase: f64,
    waves: Vec<Wave>,
    strata: Option<Strata>,
    base: f64,
    chips: Option<Chips>,
}

impl Field {
    fn eval(&self, p: V) -> f64 {
        // Spatially varying bevel: some edges stay crisp, others erode round.
        let s = 0.5 + 0.5 * (self.bevel_wave.dot(p) + self.bevel_phase).sin();
        let k = self.bevel * (0.3 + 1.4 * s);
        let m = self
            .planes
            .iter()
            .map(|(n, d)| n.dot(p) - d)
            .fold(f64::MIN, f64::max);
        let sum: f64 = self
            .planes
            .iter()
            .map(|(n, d)| ((n.dot(p) - d - m) / k).exp())
            .sum();
        // Hard max with the ground plane keeps the whole contact face exactly flat.
        let mut poly = (m + k * sum.ln()).max(-p.1 - self.base);
        let notch = self
            .notch
            .map(|[(n, a), (o, b)]| (n.dot(p) - a).min(o.dot(p) - b));
        if let Some(h) = notch {
            poly = poly.max(h);
        }
        let mut detail = 0.;
        if let Some(chips) = &self.chips {
            let (top, next) = self
                .planes
                .iter()
                .map(|(n, d)| n.dot(p) - d)
                .chain(notch)
                .fold((f64::MIN, f64::MIN), |(top, next), h| {
                    (top.max(h), next.max(h.min(top)))
                });
            detail += chips.erosion(p, top - next);
        }
        for w in &self.waves {
            let x = (w.k.dot(p) + w.phase).sin();
            // Ridged term subtracts (adds material) along sharp crests.
            detail += if w.ridge {
                -w.amp * (1. - x.abs()).powi(2)
            } else {
                w.amp * x
            };
        }
        if let Some(st) = &self.strata {
            detail += st.erosion(p);
        }
        if let Some(s) = &self.scour {
            let r = (p - s.center).len() / s.radius;
            detail += s.depth * (-r * r).exp();
        }
        // Keep the resting face flat so the rock sits stably.
        let t = ((p.1 + self.base) / 0.15).clamp(0., 1.);
        poly + detail * t * t * (3. - 2. * t)
    }

    fn surface(&self, dir: V) -> V {
        let step = 0.02;
        let (mut t0, mut t1) = (0., step);
        while t1 < 2.5 && self.eval(dir * t1) < 0. {
            t0 = t1;
            t1 += step;
        }
        for _ in 0..30 {
            let tm = 0.5 * (t0 + t1);
            if self.eval(dir * tm) < 0. {
                t0 = tm
            } else {
                t1 = tm
            }
        }
        dir * (0.5 * (t0 + t1))
    }

    fn normal(&self, p: V) -> V {
        let e = 1e-3;
        let g = |d: V| self.eval(p + d) - self.eval(p - d);
        V(g(V(e, 0., 0.)), g(V(0., e, 0.)), g(V(0., 0., e))).unit()
    }

    /// Slides `dir` along its meridian onto the nearest bedding plane, if within reach.
    fn snap_to_bed(&self, dir: V, cell: f64) -> Option<V> {
        let st = self.strata.as_ref()?;
        let p = self.surface(dir);
        let g = st.level(p);
        let rise = (g.round() - g) / (st.freq * st.axis.1);
        let to = (p + V(0., rise, 0.)).unit();
        ((to - dir).len() < 0.4 * cell).then_some(to)
    }

    /// Slides `dir` onto the nearest visible edge between two fracture planes, if within reach.
    /// Reach stays below half the cell altitude, so grid triangles cannot flip.
    fn snap_to_edge(&self, dir: V, cell: f64) -> V {
        let hit = |(n, d): (V, f64)| {
            let c = n.dot(dir);
            if c > 1e-6 { d / c } else { f64::MAX }
        };
        let ground = (V(0., -1., 0.), self.base);
        let mut faces: Vec<(V, f64)> = self.planes.iter().copied().chain([ground]).collect();
        faces.sort_by(|a, b| hit(*a).total_cmp(&hit(*b)));
        let mut edges = vec![(faces[0], faces[1])];
        if let Some([a, b]) = self.notch {
            let (wall, other) = if hit(a) > hit(b) { (a, b) } else { (b, a) };
            if hit(wall) < hit(faces[0]) {
                edges[0] = (wall, other);
            }
            edges.push((faces[0], wall));
        }
        edges
            .into_iter()
            .map(|((n, a), (m, b))| {
                // Both planes are hit at the same distance where dir is perpendicular to q.
                let q = n * (1. / a) - m * (1. / b);
                q * (q.dot(dir) / q.dot(q))
            })
            .min_by(|a, b| a.len().total_cmp(&b.len()))
            .filter(|s| s.len() < 0.3 * cell)
            .map_or(dir, |s| (dir - s).unit())
    }

    /// Surface position and normal for one grid direction.
    fn sample(&self, dir: V, cell: f64) -> (V, V) {
        if self.scour.is_some() {
            let p = self.surface(dir);
            return (p, self.normal(p));
        }
        if let Some(bed) = self.snap_to_bed(dir, cell) {
            let p = self.surface(bed);
            return (p, self.normal(p));
        }
        // Keep the unsnapped normal: it belongs to one facet, so shading breaks at the edge.
        (
            self.surface(self.snap_to_edge(dir, cell)),
            self.normal(self.surface(dir)),
        )
    }
}

pub(super) fn build(seed: u32, style: &str) -> RawMesh {
    let mut rng = Rng(u64::from(seed) ^ 0x0B0A_1DE5_7EED_0001);
    // (semi-axes, extra planes, cut depth range, bevel, ridge amp, wave amp, strata, top tilt)
    let (axes, extra, cut, bevel, ridge_amp, wave_amp, strata, tilt) = match style {
        "river" => (
            [0.62, 0.34, 0.48],
            4,
            (0.88, 1.0),
            0.07,
            0.0,
            0.007,
            false,
            0.2,
        ),
        "layered" => (
            [0.56, 0.4, 0.5],
            2,
            (0.85, 0.98),
            0.015,
            0.004,
            0.004,
            true,
            0.08,
        ),
        _ => (
            [0.55, 0.45, 0.48],
            4,
            (0.76, 0.97),
            0.012,
            0.008,
            0.004,
            false,
            0.25,
        ),
    };
    let river = style == "river";
    let a = V(
        axes[0] * rng.r(0.85, 1.2),
        axes[1] * rng.r(0.78, 1.1),
        axes[2] * rng.r(0.72, 1.1),
    );
    let offset = V(rng.r(-0.06, 0.06), 0., rng.r(-0.06, 0.06));
    let support = |n: V| ((a.0 * n.0).powi(2) + (a.1 * n.1).powi(2) + (a.2 * n.2).powi(2)).sqrt();

    let yaw = rng.r(0., TAU);
    let mut normals: Vec<V> = (0..4)
        .map(|i| {
            let ang = yaw + i as f64 * PI * 0.5 + rng.r(-0.3, 0.3);
            V(ang.cos(), rng.r(-0.25, 0.35), ang.sin()).unit()
        })
        .collect();
    normals.push(V(rng.r(-tilt, tilt), 1., rng.r(-tilt, tilt)).unit());
    for _ in 0..extra {
        let n = rng.dir();
        normals.push(V(n.0, n.1.max(-0.45), n.2).unit());
    }
    let base = 0.72 * a.1;
    let mut planes: Vec<(V, f64)> = normals
        .into_iter()
        .map(|n| (n, support(n) * rng.r(cut.0, cut.1) + n.dot(offset)))
        .collect();
    if !river {
        // Chip the side/top and side/side edges with skewed cuts near each edge's closest point.
        for i in 0..4 {
            for j in [4, (i + 1) % 4] {
                let ((n, dn), (m, dm)) = (planes[i], planes[j]);
                let c = n.dot(m);
                let q = (n * (dn - c * dm) + m * (dm - c * dn)) * (1. / (1. - c * c));
                let chip = ((n + m).unit() + rng.dir() * 0.3).unit();
                planes.push((chip, q.dot(chip) * rng.r(0.86, 0.97)));
            }
        }
    }
    let side = rng.r(0., TAU);
    let notch = (!river).then(|| {
        let wall = V(side.cos(), rng.r(0., 0.3), side.sin()).unit();
        let floor = V(rng.r(-0.15, 0.15), 1., rng.r(-0.15, 0.15)).unit();
        [
            (wall, support(wall) * rng.r(0.5, 0.72)),
            (floor, a.1 * rng.r(0.25, 0.6)),
        ]
    });
    let scour = river.then(|| Scour {
        center: V(0.6 * a.0 * side.cos(), 0.8 * a.1, 0.6 * a.2 * side.sin()),
        radius: rng.r(0.22, 0.34),
        depth: rng.r(0.02, 0.08),
    });

    let mut waves = Vec::new();
    for i in 0..5 {
        let ridge = i < 3 && ridge_amp > 0.;
        let freq = if ridge { rng.r(5., 9.) } else { rng.r(3., 7.) };
        waves.push(Wave {
            k: rng.dir() * freq,
            phase: rng.r(0., TAU),
            amp: if ridge { ridge_amp } else { wave_amp },
            ridge,
        });
    }
    let strata = strata.then(|| Strata {
        axis: V(rng.r(-0.15, 0.15), 1., rng.r(-0.15, 0.15)).unit(),
        warp: rng.dir() * 3.,
        freq: rng.r(4., 6.),
        phase: rng.r(0., 1.),
        amp: 0.018,
        beds: std::array::from_fn(|i| {
            if i % 2 == 0 {
                rng.r(0., 0.01)
            } else {
                rng.r(0.02, 0.03)
            }
        }),
    });
    let field = Field {
        planes,
        notch,
        scour,
        bevel,
        bevel_wave: rng.dir() * rng.r(2., 4.),
        bevel_phase: rng.r(0., TAU),
        waves,
        strata,
        base,
        // Drawn last so each seed keeps its body shape. Water-worn rock has no crisp edges to chip.
        chips: (!river).then(|| Chips {
            waves: std::array::from_fn(|_| {
                let wavelength = rng.r(2.2, 3.5) * Chips::CELL;
                (rng.dir() * (TAU / wavelength), rng.r(0., TAU))
            }),
        }),
    };

    // (direction, shorter grid spacing there); the poles never slide.
    let mut dirs = vec![(V(0., 1., 0.), 0.)];
    for i in 1..=RINGS {
        let th = PI * i as f64 / (RINGS + 1) as f64;
        let cell = (PI / (RINGS + 1) as f64).min(th.sin() * TAU / SEGS as f64);
        for j in 0..SEGS {
            let ph = TAU * j as f64 / SEGS as f64;
            dirs.push((V(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin()), cell));
        }
    }
    dirs.push((V(0., -1., 0.), 0.));
    let (raw, nrm): (Vec<V>, Vec<V>) = dirs
        .into_iter()
        .map(|(d, cell)| field.sample(d, cell))
        .unzip();

    // Center xz, rest on y=0, normalize the wider horizontal extent to 1 m.
    let lo = raw.iter().fold(V(f64::MAX, f64::MAX, f64::MAX), |m, p| {
        V(m.0.min(p.0), m.1.min(p.1), m.2.min(p.2))
    });
    let hi = raw.iter().fold(V(f64::MIN, f64::MIN, f64::MIN), |m, p| {
        V(m.0.max(p.0), m.1.max(p.1), m.2.max(p.2))
    });
    let s = 1. / (hi.0 - lo.0).max(hi.2 - lo.2);
    let o = V(0.5 * (lo.0 + hi.0), lo.1, 0.5 * (lo.2 + hi.2));
    let pos: Vec<V> = raw.iter().map(|&p| (p - o) * s).collect();

    let ring = |i: usize, j: usize| (1 + (i - 1) * SEGS + j % SEGS) as u32;
    let bottom = (1 + RINGS * SEGS) as u32;
    let mut tris = Vec::with_capacity(2 * SEGS * RINGS);
    for j in 0..SEGS {
        tris.push([0, ring(1, j + 1), ring(1, j)]);
        for i in 1..RINGS {
            let (u0, u1, l0, l1) = (
                ring(i, j),
                ring(i, j + 1),
                ring(i + 1, j),
                ring(i + 1, j + 1),
            );
            tris.push([u0, l1, l0]);
            tris.push([u0, u1, l1]);
        }
        tris.push([ring(RINGS, j), ring(RINGS, j + 1), bottom]);
    }
    RawMesh {
        uv: vec![[0.; 2]; pos.len()],
        pos,
        nrm,
        tris,
    }
}

pub(super) const STYLES: &[&str] = &["fractured", "river", "layered"];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const STYLES: [&str; 3] = ["fractured", "river", "layered"];

    #[test]
    fn deterministic_and_seed_sensitive() {
        let a = build(7, "river");
        let b = build(7, "river");
        let c = build(8, "river");
        assert!(a.pos.iter().zip(&b.pos).all(|(p, q)| (*p - *q).len() == 0.));
        assert!(
            a.pos
                .iter()
                .zip(&c.pos)
                .any(|(p, q)| (*p - *q).len() > 1e-3)
        );
    }

    fn unit_cube() -> Field {
        let sides = [
            V(1., 0., 0.),
            V(-1., 0., 0.),
            V(0., 0., 1.),
            V(0., 0., -1.),
            V(0., 1., 0.),
        ];
        Field {
            planes: sides.map(|n| (n, 1.)).to_vec(),
            notch: None,
            scour: None,
            bevel: 0.005,
            bevel_wave: V(0., 0., 0.),
            bevel_phase: 0.,
            waves: Vec::new(),
            strata: None,
            base: 1.,
            chips: None,
        }
    }

    #[test]
    fn chips_roughen_edges_only_and_scale_with_the_rock() {
        let cube = |size: f64, chipped: bool| {
            let body = unit_cube();
            Field {
                planes: body.planes.iter().map(|&(n, d)| (n, d * size)).collect(),
                bevel: body.bevel * size,
                base: size,
                chips: chipped.then_some(Chips {
                    waves: [(V(0., 9., 0.), 0.); 2],
                }),
                ..body
            }
        };
        let inset = |size: f64, dir: V| {
            cube(size, false).surface(dir).len() - cube(size, true).surface(dir).len()
        };
        let edge: Vec<V> = (0..=18)
            .map(|i| V(1., 0.05 * i as f64, 1.).unit())
            .collect();
        let bites: Vec<f64> = edge.iter().map(|&d| inset(1., d)).collect();
        let deepest = bites.iter().copied().fold(f64::MIN, f64::max);
        let shallowest = bites.iter().copied().fold(f64::MAX, f64::min);
        assert!(deepest > 0.05 && deepest < 0.2, "{deepest}");
        assert!(shallowest > -1e-6 && shallowest < 0.005, "{shallowest}");
        // Facets stay clean, and so does the contact face.
        assert!(inset(1., V(1., 0.2, 0.).unit()).abs() < 1e-6);
        assert!(inset(1., V(0.3, -1., 0.3).unit()).abs() < 1e-6);
        // The same rock at half the size gets half the wear.
        for (&dir, bite) in edge.iter().zip(&bites) {
            assert!((inset(0.5, dir) * 2. - bite).abs() < 1e-6);
        }
    }

    #[test]
    fn vertices_near_a_fracture_edge_land_on_it() {
        let cube = unit_cube();
        let p = cube.sample(V(1., 0., 0.9).unit(), 0.3).0;
        assert!((p.0 - p.2).abs() < 1e-6 && p.0 > 0.98, "{} {}", p.0, p.2);
        // Out of reach: stays on the original ray.
        let q = cube.sample(V(1., 0., 0.4).unit(), 0.3).0;
        assert!((q.2 / q.0 - 0.4).abs() < 1e-6);
    }

    #[test]
    fn notch_breaks_out_a_corner() {
        let notched = Field {
            notch: Some([(V(1., 0., 0.), 0.6), (V(0., 1., 0.), 0.5)]),
            ..unit_cube()
        };
        let corner = notched.surface(V(1., 0.95, 0.).unit());
        assert!((corner.0 - 0.6).abs() < 1e-6, "{}", corner.0);
        let below = notched.surface(V(1., 0.2, 0.).unit());
        assert!((below.0 - 1.).abs() < 0.01, "{}", below.0);
    }

    #[test]
    fn bedding_planes_are_grooved_and_soft_beds_recede() {
        let beds = std::array::from_fn(|i| if i % 2 == 0 { 0. } else { 0.03 });
        let strata = Strata {
            axis: V(0., 1., 0.),
            warp: V(0., 0., 0.),
            freq: 5.,
            phase: 0.,
            amp: 0.018,
            beds,
        };
        let layered = Field {
            strata: Some(strata),
            ..unit_cube()
        };
        let hard = layered.surface(V(1., 0.1, 0.).unit());
        let soft = layered.surface(V(1., 0.3, 0.).unit());
        assert!(hard.0 - soft.0 > 0.02, "{} {}", hard.0, soft.0);
        let groove = layered.sample(V(1., 0.15, 0.).unit(), 0.3).0;
        assert!((groove.1 - 0.2).abs() < 0.015, "{}", groove.1);
        assert!(hard.0 - groove.0 > 0.02, "{} {}", hard.0, groove.0);
    }

    #[test]
    fn silhouettes_vary_by_seed_and_river_is_flatter() {
        let heights = |style| -> Vec<f64> {
            (0..12)
                .map(|seed| {
                    build(seed, style)
                        .pos
                        .iter()
                        .map(|p| p.1)
                        .fold(0., f64::max)
                })
                .collect()
        };
        for style in STYLES {
            let h = heights(style);
            let (lo, hi) = h
                .iter()
                .fold((f64::MAX, 0f64), |(a, b), &x| (a.min(x), b.max(x)));
            assert!(hi - lo > 0.08, "{style}: {lo}..{hi}");
        }
        assert!(heights("river").iter().sum::<f64>() < heights("fractured").iter().sum::<f64>());
    }

    #[test]
    fn closed_outward_nondegenerate_and_resting() {
        for style in STYLES {
            for seed in 0..6 {
                let m = build(seed, style);
                assert!((400..=900).contains(&m.tris.len()), "{style} {seed}");
                assert_eq!(m.uv.len(), m.pos.len());
                assert_eq!(m.nrm.len(), m.pos.len());

                let mut edges = HashSet::new();
                let mut vol = 0.;
                let mut acc = vec![V(0., 0., 0.); m.pos.len()];
                for t in &m.tris {
                    let [a, b, c] = t.map(|i| m.pos[i as usize]);
                    let fnrm = (b - a).cross(c - a);
                    assert!(fnrm.len() > 1e-8, "degenerate tri {style} {seed}");
                    vol += a.dot(b.cross(c)) / 6.;
                    for k in 0..3 {
                        assert!(
                            edges.insert((t[k], t[(k + 1) % 3])),
                            "dup edge {style} {seed}"
                        );
                        acc[t[k] as usize] = acc[t[k] as usize] + fnrm;
                    }
                }
                assert!(
                    edges.iter().all(|&(a, b)| edges.contains(&(b, a))),
                    "open {style} {seed}"
                );
                assert!(vol > 0.05, "inward or tiny {style} {seed}: {vol}");

                let agree = m
                    .nrm
                    .iter()
                    .zip(&acc)
                    .filter(|(n, f)| n.dot(f.unit()) > 0.)
                    .count();
                assert!(m.nrm.iter().all(|n| (n.len() - 1.).abs() < 1e-6));
                assert!(agree * 100 >= m.nrm.len() * 98, "normals {style} {seed}");

                let lo = m.pos.iter().fold(V(9., 9., 9.), |s, p| {
                    V(s.0.min(p.0), s.1.min(p.1), s.2.min(p.2))
                });
                let hi = m.pos.iter().fold(V(-9., -9., -9.), |s, p| {
                    V(s.0.max(p.0), s.1.max(p.1), s.2.max(p.2))
                });
                assert!(lo.1.abs() < 1e-9);
                assert!(((hi.0 - lo.0).max(hi.2 - lo.2) - 1.).abs() < 1e-9);
                assert!((hi.0 + lo.0).abs() < 1e-9 && (hi.2 + lo.2).abs() < 1e-9);
                assert!(hi.1 > 0.2 && hi.1 < 1.2, "height {style} {seed}: {}", hi.1);

                // Stable rest: vertex centroid projects inside the flat contact footprint.
                let foot: Vec<&V> = m.pos.iter().filter(|p| p.1 < 1e-6).collect();
                assert!(foot.len() >= 3, "no flat base {style} {seed}");
                let cx = m.pos.iter().map(|p| p.0).sum::<f64>() / m.pos.len() as f64;
                let cz = m.pos.iter().map(|p| p.2).sum::<f64>() / m.pos.len() as f64;
                let (fx0, fx1) = foot
                    .iter()
                    .fold((9., -9.), |(a, b): (f64, f64), p| (a.min(p.0), b.max(p.0)));
                let (fz0, fz1) = foot
                    .iter()
                    .fold((9., -9.), |(a, b): (f64, f64), p| (a.min(p.2), b.max(p.2)));
                assert!(
                    cx > fx0 && cx < fx1 && cz > fz0 && cz < fz1,
                    "unstable {style} {seed}"
                );
            }
        }
    }
}
