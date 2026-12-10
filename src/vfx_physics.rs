//! Pure VFX math, the one reference for both renderers: the CPU path calls these functions and the
//! GLSL in `vfx_fs` mirrors the per-pixel ones (`hg4pi`, `lit_normal_ts`, `wrap_lambert`,
//! `cracks_coverage`, `flipbook_cell`, `streak_tail`) line by line.
use crate::json::*;
use crate::math::{Q, Tr, V};
use crate::model::{Mesh, Model};
use crate::{R, fail};
use std::f64::consts::TAU;

/// GLSL `smoothstep`; callers keep edge0 < edge1 (GLSL leaves reversed edges undefined).
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn field<T>(r: R<T>, path: &str, k: &str) -> R<T> {
    r.map_err(|e| format!("{path}.{k}: {e}").into())
}

/// Planckian chroma, Krystek (1985) (u, v) at max(T, 1000 K) -> xy -> XYZ with Y = 1 -> linear sRGB, negatives 0.
pub(crate) fn blackbody_rgb(t_k: f64) -> [f64; 3] {
    let t = t_k.max(1000.);
    let t2 = t * t;
    let u = (0.860117757 + 1.54118254e-4 * t + 1.28641212e-7 * t2)
        / (1. + 8.42420235e-4 * t + 7.08145163e-7 * t2);
    let v = (0.317398726 + 4.22806245e-5 * t + 4.20481691e-8 * t2)
        / (1. - 2.89741816e-5 * t + 1.61456053e-7 * t2);
    let d = 2. * u - 8. * v + 4.;
    let (x, y) = (3. * u / d, 2. * v / d);
    let (cx, cz) = (x / y, (1. - x - y) / y);
    [
        3.2406 * cx - 1.5372 - 0.4986 * cz,
        -0.9689 * cx + 1.8758 + 0.0415 * cz,
        0.0557 * cx - 0.2040 + 1.0570 * cz,
    ]
    .map(|c| c.max(0.))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmissionCurve {
    T4,
    Wien,
}

/// T4: (T/t_ref)^4 (Stefan-Boltzmann); Wien: exp(25924/t_ref - 25924/T) (c2/555 nm); both x smoothstep(700, 900, T).
pub(crate) fn blackbody_gain(t_k: f64, t_ref_k: f64, c: EmissionCurve) -> f64 {
    let g = match c {
        EmissionCurve::T4 => (t_k / t_ref_k).powi(4),
        EmissionCurve::Wien => (25924. / t_ref_k - 25924. / t_k).exp(),
    };
    g * smoothstep(700., 900., t_k)
}

/// 4pi x Henyey-Greenstein = (1 - g^2) / (1 + g^2 - 2 g cos_t)^1.5 (mean 1 over the sphere); |g| < 1.
pub(crate) fn hg4pi(cos_t: f64, g: f64) -> f64 {
    (1. - g * g) / (1. + g * g - 2. * g * cos_t).powf(1.5)
}

/// Sprite normal in (right, up, toward camera) at sprite coords x, y in -1..1:
/// n = normalize(c x, c y, sqrt(max(1 - x^2 - y^2, 0)) + 1e-3); n.xy -= bump * central-difference grad f (eps 0.05);
/// renormalize. bump 0 never evaluates f.
pub(crate) fn lit_normal_ts(
    x: f64,
    y: f64,
    curvature: f64,
    bump: f64,
    f: &dyn Fn(f64, f64) -> f64,
) -> [f64; 3] {
    let nz = (1. - x * x - y * y).max(0.).sqrt();
    let n = V(curvature * x, curvature * y, nz + 1e-3).unit();
    if bump == 0. {
        return n.a();
    }
    const EPS: f64 = 0.05;
    let gx = (f(x + EPS, y) - f(x - EPS, y)) / (2. * EPS);
    let gy = (f(x, y + EPS) - f(x, y - EPS)) / (2. * EPS);
    V(n.0 - bump * gx, n.1 - bump * gy, n.2).unit().a()
}

/// Wrapped Lambert: max((n.l + wrap) / (1 + wrap), 0); wrap > -1.
pub(crate) fn wrap_lambert(n_dot_l: f64, wrap: f64) -> f64 {
    ((n_dot_l + wrap) / (1. + wrap)).max(0.)
}

/// Crack decal at sprite coords x, y in -1..1 (rho = |(x, y)|, metres = (x, y) radius_m). E = 1 + 2 radial;
/// q = (x, y) radius_m / cell_m * max(rho, 1e-6)^(1/E - 1) (cells E x longer along the radius and finer toward the
/// centre; radial 0 gives q = metres / cell_m); d = F2 - F1 of 2D cellular noise (seed, jitter 1) at q;
/// w = width (1 - rho)^0.7 + 0.004; coverage = max(1 - smoothstep(w/2, w, d), 0.8 (1 - smoothstep(0.1, 0.25, rho)));
/// returns (coverage, clamp(d / w, 0, 1)); rho >= 1 gives (0, 1).
pub(crate) fn cracks_coverage(
    x: f64,
    y: f64,
    radius_m: f64,
    cell_m: f64,
    width: f64,
    radial: f64,
    seed: u32,
) -> (f64, f64) {
    let rho = (x * x + y * y).sqrt();
    if rho >= 1. {
        return (0., 1.);
    }
    let k = radius_m / cell_m * rho.max(1e-6).powf(1. / (1. + 2. * radial) - 1.);
    let cells = crate::noise::Node::Cellular {
        mode: crate::noise::CellularReturn::F2MinusF1,
        jitter: 1.,
    };
    let d = cells.eval2(seed, [x * k, y * k]);
    let w = width * (1. - rho).powf(0.7) + 0.004;
    let crater = 0.8 * (1. - smoothstep(0.1, 0.25, rho));
    (
        (1. - smoothstep(0.5 * w, w, d)).max(crater),
        (d / w).clamp(0., 1.),
    )
}

/// Flipbook in image coords (v = 0 is the top row): c = floor(phi) mod frames, cell uv =
/// ((c mod cols + u) / cols, (floor(c / cols) + v) / rows); returns (uv of c, uv of c + 1 mod frames, fract(phi)).
pub(crate) fn flipbook_cell(
    u: f64,
    v: f64,
    phi: f64,
    cols: u32,
    rows: u32,
    frames: u32,
) -> ([f64; 2], [f64; 2], f64) {
    let (nf, nc, nr) = (f64::from(frames), f64::from(cols), f64::from(rows));
    let cell = |k: f64| {
        let c = k - nf * (k / nf).floor();
        let row = (c / nc).floor();
        [(c - nc * row + u) / nc, (row + v) / nr]
    };
    let k = phi.floor();
    (cell(k), cell(k + 1.), phi - k)
}

/// Streak alpha factor 1 - tail_fade (1 - t_along); t_along 0 at the tail end, 1 at the head.
pub(crate) fn streak_tail(t_along: f64, tail_fade: f64) -> f64 {
    1. - tail_fade * (1. - t_along)
}

/// Spawn shape in the emitter's local frame (+Y = shape axis); `Arc` angles in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpawnShape {
    Point,
    Sphere { r: f64, surface: bool },
    Disc { r: f64, inner: f64 },
    Arc { r: f64, a0: f64, a1: f64 },
    Box { half: [f64; 3] },
    Cone { r: f64, h: f64 },
}

impl SpawnShape {
    /// The `spawn` object (absent = Point). ring = Disc { inner: 1 }. Shapes bones and mesh are resolved by the
    /// caller before this; `normal`, `bones`, `actor`, `match`, `erosion_band` are read there too.
    pub(crate) fn parse(j: &J, path: &str) -> R<Self> {
        if *j == J::Null {
            return Ok(Self::Point);
        }
        let shape = field(j["shape"].s(), path, "shape")?;
        let size = |k: &str, d: f64| -> R<f64> {
            let x = field(j[k].opt_f(d), path, k)?;
            if x < 0. {
                return fail(&format!("{path}.{k}: {x} is negative; expected >= 0"));
            }
            Ok(x)
        };
        let (s, uses): (Self, &[&str]) = match shape {
            "point" => (Self::Point, &[]),
            "sphere" => {
                let surface =
                    j["surface"] != J::Null && field(j["surface"].flag(), path, "surface")?;
                (
                    Self::Sphere {
                        r: size("radius", 0.5)?,
                        surface,
                    },
                    &["radius", "surface"],
                )
            }
            "disc" => (
                Self::Disc {
                    r: size("radius", 0.5)?,
                    inner: size("inner", 0.)?,
                },
                &["radius", "inner"],
            ),
            "ring" => (
                Self::Disc {
                    r: size("radius", 0.5)?,
                    inner: 1.,
                },
                &["radius"],
            ),
            "arc" => {
                let [a0, a1] = if j["angle_deg"] == J::Null {
                    [0., 360.]
                } else {
                    field(j["angle_deg"].numbers(), path, "angle_deg")?
                };
                (
                    Self::Arc {
                        r: size("radius", 0.5)?,
                        a0,
                        a1,
                    },
                    &["radius", "angle_deg"],
                )
            }
            "box" => {
                let half = if j["half"] == J::Null {
                    [0.5; 3]
                } else {
                    field(j["half"].numbers(), path, "half")?
                };
                if let Some(x) = half.iter().find(|x| **x < 0.) {
                    return fail(&format!("{path}.half: {x} is negative; expected >= 0"));
                }
                (Self::Box { half }, &["half"])
            }
            "cone" => (
                Self::Cone {
                    r: size("radius", 0.5)?,
                    h: size("height", 1.)?,
                },
                &["radius", "height"],
            ),
            other => {
                return fail(&format!(
                    "{path}.shape: unknown '{other}'; expected point, sphere, disc, ring, arc, box, cone, bones or mesh"
                ));
            }
        };
        for k in ["radius", "surface", "inner", "angle_deg", "half", "height"] {
            if j[k] != J::Null && !uses.contains(&k) {
                return fail(&format!(
                    "{path}.{k}: shape {shape} does not use {k}; it uses [{}]",
                    uses.join(", ")
                ));
            }
        }
        Ok(s)
    }
}

/// One sample (offset m, unit normal, unit tangent), uniform by length, area or volume; fixed draws per shape
/// (point 0, arc 1, disc 2, sphere surface 2, sphere 3, box 3, cone 3). Angle t is right-handed about +Y from +X
/// (90 deg = -Z): disc rho = r sqrt(inner^2 + r2 (1 - inner^2)), t = 2pi r1; arc rho = r, t = a0 + (a1 - a0) r1;
/// sphere y = 2 r1 - 1, t = 2pi r2, radius r cbrt(r3) (surface: r); box half (2r - 1) per axis; cone apex at the
/// origin opening along +Y, s = cbrt(r1), y = h s, rho = r s sqrt(r2), t = 2pi r3. Normal: sphere the radial unit,
/// else +Y. Tangent = unit(Y x offset), +X when the offset lies on the axis.
pub(crate) fn spawn_local(
    s: &SpawnShape,
    rng: &mut dyn FnMut() -> f64,
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let polar = |rho: f64, t: f64, y: f64| V(rho * t.cos(), y, -rho * t.sin());
    let (o, n) = match *s {
        SpawnShape::Point => (V::default(), V::Y),
        SpawnShape::Sphere { r, surface } => {
            let y = 2. * rng() - 1.;
            let u = polar((1. - y * y).max(0.).sqrt(), TAU * rng(), y);
            let k = if surface { r } else { r * rng().cbrt() };
            (u * k, u)
        }
        SpawnShape::Disc { r, inner } => {
            let t = TAU * rng();
            (
                polar(
                    r * (inner * inner + rng() * (1. - inner * inner)).sqrt(),
                    t,
                    0.,
                ),
                V::Y,
            )
        }
        SpawnShape::Arc { r, a0, a1 } => {
            (polar(r, (a0 + (a1 - a0) * rng()).to_radians(), 0.), V::Y)
        }
        SpawnShape::Box { half } => {
            let x = half[0] * (2. * rng() - 1.);
            let y = half[1] * (2. * rng() - 1.);
            (V(x, y, half[2] * (2. * rng() - 1.)), V::Y)
        }
        SpawnShape::Cone { r, h } => {
            let s = rng().cbrt();
            let rho = r * s * rng().sqrt();
            (polar(rho, TAU * rng(), h * s), V::Y)
        }
    };
    let t = V(o.2, 0., -o.0);
    let tangent = if t.len() > 0. {
        t.unit()
    } else {
        V(1., 0., 0.)
    };
    (o.a(), n.a(), tangent.a())
}

/// Thin flat plate: body plane XZ, normal +Y, `size_m` = [x width, z length] in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plate {
    pub(crate) area_density: f64,
    pub(crate) cd: [f64; 2],
    pub(crate) cl: f64,
    pub(crate) cp: f64,
    pub(crate) rot_damping: f64,
    pub(crate) air_density: f64,
    pub(crate) size_m: [f64; 2],
}

impl Plate {
    /// The `aero` object: area_density_kg_m2 (> 0, 0.08), cd [cd0, cd90] (>= 0, [0.1, 1.2]), cl (1.2), cp (0.25),
    /// rot_damping (>= 0, 0.1), air_density (>= 0 kg/m3, 1.2).
    pub(crate) fn parse(j: &J, path: &str, size_m: [f64; 2]) -> R<Self> {
        j.obj().map_err(|e| format!("{path}: {e}"))?;
        let get = |k: &str, d: f64| field(j[k].opt_f(d), path, k);
        let area_density = get("area_density_kg_m2", 0.08)?;
        if area_density <= 0. {
            return fail(&format!(
                "{path}.area_density_kg_m2: {area_density}; expected > 0 (kg/m2)"
            ));
        }
        let cd = if j["cd"] == J::Null {
            [0.1, 1.2]
        } else {
            field(j["cd"].numbers(), path, "cd")?
        };
        let rot_damping = get("rot_damping", 0.1)?;
        let air_density = get("air_density", 1.2)?;
        for (k, x) in [
            ("cd", cd[0]),
            ("cd", cd[1]),
            ("rot_damping", rot_damping),
            ("air_density", air_density),
        ] {
            if x < 0. {
                return fail(&format!("{path}.{k}: {x} is negative; expected >= 0"));
            }
        }
        Ok(Self {
            area_density,
            cd,
            cl: get("cl", 1.2)?,
            cp: get("cp", 0.25)?,
            rot_damping,
            air_density,
            size_m,
        })
    }
}

/// Quasi-steady plate (Andersen, Pesavento & Wang, JFM 541, 2005), q = [x, y, z, w] body -> world, w = world
/// angular velocity rad/s. u = v - wind, n = q(+Y), s = n.u/|u| (sin of the attack angle), A = width x length,
/// mass sigma A, D = rho |u|^2 A / 2: drag -D (cd0 (1 - s^2) + cd90 s^2) u/|u|; lift -2 D cl s (n - s u/|u|)
/// (= D cl sin 2a, turns u without changing |u|); both act at cp x chord x (1 - |s|) toward the leading edge
/// unit(u/|u| - s n), chord = plate extent along that edge; rotational drag -rot_damping rho A L^2 (L |w| + |u|) w,
/// L = longest side; plus gravity g. Advances v, q, w by dt in substeps h <= 0.25 / (fastest rate of drag, rotational
/// drag, pitch stiffness, |w|): v += (drag/m + g) h after the lift turn; world angular momentum += torque h; q turns
/// by w h. The caller moves the position with the new v.
pub(crate) fn plate_step(
    p: &Plate,
    v: &mut [f64; 3],
    q: &mut [f64; 4],
    w: &mut [f64; 3],
    wind: [f64; 3],
    g: [f64; 3],
    dt: f64,
) {
    let [a, b] = p.size_m;
    let area = a * b;
    let m = p.area_density * area;
    let inertia = V(m * b * b / 12., m * (a * a + b * b) / 12., m * a * a / 12.);
    let i_min = inertia.0.min(inertia.2);
    let l = a.max(b);
    let k_max = 0.5 * p.air_density * area * (p.cd[0].max(p.cd[1]) + p.cl.abs());
    let (wind, g) = (V::from(wind), V::from(g));
    let (mut vel, mut rot, mut om) = (V::from(*v), Q::from(*q), V::from(*w));
    let mut left = dt;
    while left > 0. {
        let n = rot.rot(V::Y);
        let u = vel - wind;
        let speed = u.len();
        let (mut drag, mut lift, mut arm) = (V::default(), V::default(), V::default());
        if speed > 0. {
            let uh = u * (1. / speed);
            let s = n.dot(uh);
            let dyn_p = 0.5 * p.air_density * speed * speed * area;
            drag = uh * (-dyn_p * (p.cd[0] * (1. - s * s) + p.cd[1] * s * s));
            lift = (n - uh * s) * (-2. * dyn_p * p.cl * s);
            let edge = uh - n * s;
            if edge.len() > 0. {
                let e = edge.unit();
                let eb = rot.inv().rot(e);
                arm = e * (p.cp * (a * eb.0.abs() + b * eb.2.abs()) * (1. - s.abs()));
            }
        }
        let spin = om.len();
        let damp = p.rot_damping * p.air_density * area * l * l * (l * spin + speed);
        let torque = arm.cross(drag + lift) - om * damp;
        let rate = (k_max * speed / m)
            .max(damp / i_min)
            .max((k_max * speed * speed * p.cp.abs() * (a + b) / i_min).sqrt())
            .max(spin);
        let h = left.min(0.25 / rate);
        let turned = u + lift * (h / m);
        let tl = turned.len();
        let u2 = if tl > 0. {
            turned * (speed / tl)
        } else {
            turned
        };
        vel = wind + u2 + (drag * (1. / m) + g) * h;
        let ob = rot.inv().rot(om);
        let momentum =
            rot.rot(V(inertia.0 * ob.0, inertia.1 * ob.1, inertia.2 * ob.2)) + torque * h;
        let turn = om * h;
        let angle = turn.len();
        if angle > 0. {
            let (sin, cos) = (0.5 * angle).sin_cos();
            rot = (Q(turn * (sin / angle), cos) * rot).unit();
        }
        let lb = rot.inv().rot(momentum);
        om = rot.rot(V(lb.0 / inertia.0, lb.1 / inertia.1, lb.2 / inertia.2));
        left -= h;
    }
    *v = vel.a();
    *q = rot.a();
    *w = om.a();
}

/// Uniform 0..1 from an integer hash of `i`.
fn hash01(i: u32) -> f64 {
    let mut h = i.wrapping_mul(0x9E37_79B9) ^ 0x68E3_1DA4;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    f64::from(h) / 4294967296.
}

/// Icosphere level 1 (42 shared points), point i at radius 0.5 (1 + 0.25 (2 hash01(i) - 1)); faces wound outward.
fn rock_faces() -> Vec<[V; 3]> {
    let p = (1. + 5f64.sqrt()) / 2.;
    let mut pts: Vec<V> = [
        [-1., p, 0.],
        [1., p, 0.],
        [-1., -p, 0.],
        [1., -p, 0.],
        [0., -1., p],
        [0., 1., p],
        [0., -1., -p],
        [0., 1., -p],
        [p, 0., -1.],
        [p, 0., 1.],
        [-p, 0., -1.],
        [-p, 0., 1.],
    ]
    .iter()
    .map(|c| V::from(*c).unit())
    .collect();
    const ICOSA: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut mids = std::collections::BTreeMap::new();
    let mut tris = vec![];
    for [i, j, k] in ICOSA {
        let mut mid = |a: usize, b: usize| {
            *mids.entry((a.min(b), a.max(b))).or_insert_with(|| {
                pts.push((pts[a] + pts[b]).unit());
                pts.len() - 1
            })
        };
        let (ij, jk, ki) = (mid(i, j), mid(j, k), mid(k, i));
        tris.extend([[i, ij, ki], [j, jk, ij], [k, ki, jk], [ij, jk, ki]]);
    }
    for (i, pt) in pts.iter_mut().enumerate() {
        *pt = *pt * (0.5 * (1. + 0.25 * (2. * hash01(i as u32) - 1.)));
    }
    tris.iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| pts[i]);
            if (b - a).cross(c - a).dot(a + b + c) < 0. {
                [a, c, b]
            } else {
                [a, b, c]
            }
        })
        .collect()
}

/// Built-in mesh-particle models with a complete glTF doc + bin (f32 attributes, u32 indices, material 0).
/// "rock": `rock_faces`, flat shaded (3 vertices per face), rough stone. "sheet": 1 (x) x 1.6 (z) plane at y = 0,
/// normal +Y, double-sided, TEXCOORD_0 u = x + 0.5, v = (z + 0.8) / 1.6.
pub(crate) fn builtin_model(name: &str) -> R<Model> {
    let f = |x: f64| f64::from(x as f32);
    let r32 = |p: V| V(f(p.0), f(p.1), f(p.2));
    let (verts, normals, uvs, triangles, color, roughness, double_sided): (
        Vec<V>,
        Vec<V>,
        Vec<[f64; 2]>,
        Vec<[usize; 3]>,
        [f64; 4],
        f64,
        bool,
    ) = match name {
        "rock" => {
            let faces = rock_faces();
            let verts = faces.iter().flatten().map(|p| r32(*p)).collect();
            let normals = faces
                .iter()
                .flat_map(|[a, b, c]| [r32((*b - *a).cross(*c - *a).unit()); 3])
                .collect();
            let triangles = (0..faces.len())
                .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
                .collect();
            (
                verts,
                normals,
                vec![],
                triangles,
                [0.3, 0.28, 0.25, 1.],
                0.95,
                false,
            )
        }
        "sheet" => {
            let corners = [[-0.5, -0.8], [-0.5, 0.8], [0.5, 0.8], [0.5, -0.8]];
            (
                corners.iter().map(|c| r32(V(c[0], 0., c[1]))).collect(),
                vec![V::Y; 4],
                corners
                    .iter()
                    .map(|c| [c[0] + 0.5, (c[1] + 0.8) / 1.6])
                    .collect(),
                vec![[0, 1, 2], [0, 2, 3]],
                [0.85, 0.85, 0.82, 1.],
                0.8,
                true,
            )
        }
        _ => {
            return fail(&format!(
                "builtin:{name} is not a built-in model; expected builtin:rock or builtin:sheet"
            ));
        }
    };
    let mut bin: Vec<u8> = vec![];
    let (mut views, mut accessors) = (vec![], vec![]);
    let mut add = |bytes: Vec<u8>, ct: usize, kind: &str, count: usize| {
        views.push(obj([
            ("buffer", num(0)),
            ("byteOffset", num(bin.len())),
            ("byteLength", num(bytes.len())),
        ]));
        bin.extend(bytes);
        accessors.push(obj([
            ("bufferView", num(views.len() - 1)),
            ("componentType", num(ct)),
            ("count", num(count)),
            ("type", st(kind)),
        ]));
        accessors.len() - 1
    };
    let floats = |xs: &mut dyn Iterator<Item = f64>| -> Vec<u8> {
        xs.flat_map(|x| (x as f32).to_le_bytes()).collect()
    };
    let n = verts.len();
    let mut attributes = obj([
        (
            "POSITION",
            num(add(
                floats(&mut verts.iter().flat_map(|p| p.a())),
                5126,
                "VEC3",
                n,
            )),
        ),
        (
            "NORMAL",
            num(add(
                floats(&mut normals.iter().flat_map(|p| p.a())),
                5126,
                "VEC3",
                n,
            )),
        ),
    ]);
    let uv = if uvs.is_empty() {
        vec![]
    } else {
        let id = add(floats(&mut uvs.iter().flatten().copied()), 5126, "VEC2", n);
        attributes["TEXCOORD_0"] = num(id);
        vec![(0, id)]
    };
    let indices: Vec<u8> = triangles
        .iter()
        .flatten()
        .flat_map(|i| (*i as u32).to_le_bytes())
        .collect();
    let index_id = add(indices, 5125, "SCALAR", 3 * triangles.len());
    let bound = |pick: fn(f64, f64) -> f64| {
        nums((0..3).map(|c| verts.iter().map(|p| p.a()[c]).reduce(pick).unwrap_or(0.)))
    };
    accessors[0]["min"] = bound(f64::min);
    accessors[0]["max"] = bound(f64::max);
    let doc = obj([
        ("asset", obj([("version", st("2.0"))])),
        ("scene", num(0)),
        ("scenes", arr([obj([("nodes", arr([num(0)]))])])),
        ("nodes", arr([obj([("name", st(name)), ("mesh", num(0))])])),
        (
            "meshes",
            arr([obj([
                ("name", st(name)),
                (
                    "primitives",
                    arr([obj([
                        ("attributes", attributes),
                        ("indices", num(index_id)),
                        ("material", num(0)),
                    ])]),
                ),
            ])]),
        ),
        (
            "materials",
            arr([obj([
                ("name", st(name)),
                ("doubleSided", J::Bool(double_sided)),
                (
                    "pbrMetallicRoughness",
                    obj([
                        ("baseColorFactor", nums(color)),
                        ("metallicFactor", J::Num(0.)),
                        ("roughnessFactor", J::Num(roughness)),
                    ]),
                ),
            ])]),
        ),
        ("accessors", arr(accessors)),
        ("bufferViews", arr(views)),
        ("buffers", arr([obj([("byteLength", num(bin.len()))])])),
    ]);
    Ok(Model {
        deps: vec![],
        doc,
        bin,
        names: vec![name.into()],
        parent: vec![None],
        order: vec![0],
        rest: vec![Tr::default()],
        meshes: vec![Mesh {
            targets: vec![],
            defaults: vec![],
            material: Some(0),
            double_sided,
            uv,
            node: 0,
            verts,
            normals,
            colors: vec![],
            shell_mask: vec![],
            triangles,
            weights: vec![],
            binds: vec![],
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn lcg(seed: u32) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            f64::from(s) / 4294967296.
        }
    }
    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }
    fn len(a: [f64; 3]) -> f64 {
        V::from(a).len()
    }

    #[test]
    fn blackbody_chroma_runs_from_red_to_blue_at_unit_luminance() {
        // Planckian 6504 K lies about 0.003 Duv from D65: near white, not exactly white.
        let w = blackbody_rgb(6504.);
        assert!(w.iter().all(|c| close(*c, 1., 0.05)), "{w:?}");
        let luma = 0.2126 * w[0] + 0.7152 * w[1] + 0.0722 * w[2];
        assert!(close(luma, 1., 1e-3), "{luma}");
        for t in [1000., 1800., 3000.] {
            let c = blackbody_rgb(t);
            assert!(c[0] > c[1] && c[1] > c[2], "{t} K {c:?}");
        }
        let ember = blackbody_rgb(1000.);
        assert!(ember[2] / ember[0] < 0.05, "{ember:?}");
        assert_eq!(blackbody_rgb(500.), ember);
        let hot = blackbody_rgb(15000.);
        assert!(hot[2] > hot[1] && hot[1] > hot[0], "{hot:?}");
    }

    #[test]
    fn blackbody_gain_follows_stefan_boltzmann_or_wien_above_the_draper_point() {
        assert_eq!(blackbody_gain(3000., 1500., EmissionCurve::T4), 16.);
        assert!(close(
            blackbody_gain(1500., 1500., EmissionCurve::Wien),
            1.,
            1e-12
        ));
        // Wien at 555 nm: ratio exp(c2/lambda (1/T1 - 1/T2)), c2 = 1.4388e-2 m K.
        let ratio = blackbody_gain(2000., 1500., EmissionCurve::Wien)
            / blackbody_gain(1000., 1500., EmissionCurve::Wien);
        let want = (1.4388e-2f64 / 555e-9 * (1. / 1000. - 1. / 2000.)).exp();
        // The spec rounds c2/555 nm to 25924 K.
        assert!(close(ratio / want, 1., 5e-4), "{ratio} {want}");
        for c in [EmissionCurve::T4, EmissionCurve::Wien] {
            assert_eq!(blackbody_gain(650., 1500., c), 0.);
            assert_eq!(blackbody_gain(700., 1500., c), 0.);
        }
        assert!(close(
            blackbody_gain(800., 800., EmissionCurve::T4),
            0.5,
            1e-12
        ));
    }

    #[test]
    fn hg4pi_integrates_to_one_with_mean_cosine_g() {
        for g in [-0.6, 0., 0.3, 0.8] {
            // Simpson over mu in -1..1: (1/2) int hg4pi = 1, (1/2) int mu hg4pi = g.
            let n = 20000;
            let (mut norm, mut mean) = (0., 0.);
            for i in 0..=n {
                let mu = -1. + 2. * i as f64 / n as f64;
                let k = if i == 0 || i == n {
                    1.
                } else if i % 2 == 1 {
                    4.
                } else {
                    2.
                };
                norm += k * hg4pi(mu, g);
                mean += k * mu * hg4pi(mu, g);
            }
            let h = 2. / n as f64 / 3. / 2.;
            assert!(close(norm * h, 1., 1e-6), "g {g}: {}", norm * h);
            assert!(close(mean * h, g, 1e-6), "g {g}: {}", mean * h);
        }
        assert_eq!(hg4pi(0.3, 0.), 1.);
        assert!(hg4pi(1., 0.6) > hg4pi(-1., 0.6));
    }

    #[test]
    fn wrap_lambert_shifts_the_terminator() {
        assert_eq!(wrap_lambert(0.5, 0.), 0.5);
        assert_eq!(wrap_lambert(-0.2, 0.), 0.);
        assert_eq!(wrap_lambert(-0.5, 0.5), 0.);
        assert_eq!(wrap_lambert(1., 0.5), 1.);
        assert!(close(wrap_lambert(0., 0.5), 1. / 3., 1e-15));
    }

    #[test]
    fn lit_normal_is_a_bumped_unit_dome() {
        let flat = |_: f64, _: f64| 0.;
        let n = lit_normal_ts(0., 0., 1., 0.35, &flat);
        assert!(close(n[0], 0., 1e-15) && close(n[1], 0., 1e-15) && close(n[2], 1., 1e-12));
        let n = lit_normal_ts(0.6, 0., 1., 0., &|_, _| panic!("bump 0 must not sample f"));
        let want = V(0.6, 0., 0.8 + 1e-3).unit();
        assert!(
            close(n[0], want.0, 1e-12) && close(n[2], want.2, 1e-12),
            "{n:?}"
        );
        let n = lit_normal_ts(0.3, -0.4, 0., 0., &flat);
        assert_eq!(n, [0., 0., 1.]);
        // f = x has gradient (1, 0): the normal leans to -x by bump.
        let n = lit_normal_ts(0., 0., 1., 0.5, &|x, _| x);
        let want = V(-0.5, 0., 1.).unit();
        assert!(
            close(n[0], want.0, 1e-12) && close(n[2], want.2, 1e-12),
            "{n:?}"
        );
        for (x, y) in [(0.9, 0.9), (-0.3, 0.7), (1., 0.)] {
            assert!(close(
                len(lit_normal_ts(x, y, 1.5, 0.35, &|a, b| (a * 7.).sin() * b)),
                1.,
                1e-12
            ));
        }
    }

    #[test]
    fn cracks_are_thin_radial_lines_around_a_crater() {
        let cov = |x: f64, y: f64, radial: f64, seed: u32| {
            cracks_coverage(x, y, 1., 0.18, 0.06, radial, seed)
        };
        assert!(cov(0., 0., 0.6, 1).0 >= 0.8);
        assert!(cov(0.05, -0.04, 0.6, 1).0 >= 0.8);
        assert_eq!(cov(1.2, 0., 0.6, 1), (0., 1.));
        assert_eq!(cov(0.8, 0.8, 0.6, 1), (0., 1.));
        let (mut hit, mut total, mut differs) = (0, 0, false);
        for i in 0..200 {
            for j in 0..200 {
                let (x, y) = (i as f64 / 100. - 1., j as f64 / 100. - 1.);
                let (c, t) = cov(x, y, 0.6, 3);
                assert!((0. ..=1.).contains(&c) && (0. ..=1.).contains(&t));
                assert_eq!((c, t), cov(x, y, 0.6, 3));
                differs |= (c, t) != cov(x, y, 0.6, 4);
                let rho = x.hypot(y);
                if rho > 0.35 && rho < 0.9 {
                    total += 1;
                    hit += usize::from(c > 0.5);
                }
            }
        }
        let frac = hit as f64 / total as f64;
        assert!(frac > 0.02 && frac < 0.3, "cracked fraction {frac}");
        assert!(differs);
        // radial 0: plain cells at metres / cell_m.
        let (x, y) = (0.4, -0.3);
        let d = crate::noise::Node::Cellular {
            mode: crate::noise::CellularReturn::F2MinusF1,
            jitter: 1.,
        }
        .eval2(9, [x / 0.18, y / 0.18]);
        let w = 0.06 * (0.5f64).powf(0.7) + 0.004;
        assert!(close(cov(x, y, 0., 9).1, (d / w).clamp(0., 1.), 1e-12));
        // radial stretch: crack crossings per metre along circles exceed those along radii.
        let crossings = |radial: f64, pts: &mut dyn Iterator<Item = (f64, f64)>| {
            let (mut n, mut prev) = (0, true);
            for (x, y) in pts {
                let on = cov(x, y, radial, 5).0 > 0.5;
                n += usize::from(on && !prev);
                prev = on;
            }
            n as f64
        };
        let density = |radial: f64| {
            let tan = crossings(
                radial,
                &mut (0..8000).map(|i| {
                    let t = i as f64 / 8000. * TAU;
                    (0.6 * t.cos(), 0.6 * t.sin())
                }),
            ) / (TAU * 0.6);
            let rad = (0..24)
                .map(|k| {
                    let t = k as f64 / 24. * TAU;
                    crossings(
                        radial,
                        &mut (0..1500).map(|i| {
                            let r = 0.3 + 0.6 * i as f64 / 1500.;
                            (r * t.cos(), r * t.sin())
                        }),
                    )
                })
                .sum::<f64>()
                / (24. * 0.6);
            tan / rad
        };
        assert!(
            density(2.) > 2. * density(0.),
            "{} {}",
            density(2.),
            density(0.)
        );
    }

    #[test]
    fn flipbook_cells_run_row_by_row_from_the_top_and_wrap() {
        assert_eq!(
            flipbook_cell(0.5, 0.5, 0., 4, 2, 8),
            ([0.125, 0.25], [0.375, 0.25], 0.)
        );
        assert_eq!(
            flipbook_cell(0.5, 0.5, 5.25, 4, 2, 8),
            ([0.375, 0.75], [0.625, 0.75], 0.25)
        );
        assert_eq!(
            flipbook_cell(0.5, 0.5, 7.5, 4, 2, 8),
            ([0.875, 0.75], [0.125, 0.25], 0.5)
        );
        assert_eq!(
            flipbook_cell(0., 1., 9., 4, 2, 8),
            flipbook_cell(0., 1., 1., 4, 2, 8)
        );
        assert_eq!(flipbook_cell(0., 0., 5., 4, 2, 6).1, [0., 0.]);
        assert_eq!(
            flipbook_cell(0., 0., -0.5, 4, 2, 8),
            ([0.75, 0.5], [0., 0.], 0.5)
        );
    }

    #[test]
    fn streak_tail_fades_from_head_to_tail() {
        assert_eq!(streak_tail(1., 0.8), 1.);
        assert!(close(streak_tail(0., 0.8), 0.2, 1e-15));
        assert_eq!(streak_tail(0.3, 0.), 1.);
    }

    fn sample(s: SpawnShape, n: usize) -> Vec<([f64; 3], [f64; 3], [f64; 3])> {
        let mut rng = lcg(7);
        (0..n).map(|_| spawn_local(&s, &mut rng)).collect()
    }
    fn frac(v: &[([f64; 3], [f64; 3], [f64; 3])], f: impl Fn(&[f64; 3]) -> bool) -> f64 {
        v.iter().filter(|s| f(&s.0)).count() as f64 / v.len() as f64
    }

    #[test]
    fn spawn_samples_fill_their_shapes_uniformly() {
        let n = 40000;
        let s = sample(
            SpawnShape::Sphere {
                r: 2.,
                surface: false,
            },
            n,
        );
        assert!(s.iter().all(|(o, nn, t)| len(*o) <= 2. + 1e-12
            && close(len(*nn), 1., 1e-12)
            && close(len(*t), 1., 1e-12)
            && close(V::from(*t).dot(V::from(*nn)), 0., 1e-9)
            && t[1] == 0.));
        assert!(close(frac(&s, |o| len(*o) < 1.), 0.125, 0.01));
        let s = sample(
            SpawnShape::Sphere {
                r: 2.,
                surface: true,
            },
            n,
        );
        assert!(
            s.iter()
                .all(|(o, nn, _)| close(len(*o), 2., 1e-12) && close(o[1], 2. * nn[1], 1e-12))
        );
        assert!(close(frac(&s, |o| o[1] > 1.), 0.25, 0.01)); // Archimedes: zone area ~ height
        let s = sample(SpawnShape::Disc { r: 1., inner: 0. }, n);
        assert!(s.iter().all(|(o, nn, t)| o[1] == 0.
            && len(*o) <= 1. + 1e-12
            && *nn == [0., 1., 0.]
            && close(V::from(*t).dot(V::from(*o)), 0., 1e-9)));
        assert!(close(frac(&s, |o| len(*o) < 0.5f64.sqrt()), 0.5, 0.01));
        let s = sample(SpawnShape::Disc { r: 1., inner: 0.5 }, n);
        assert!(
            s.iter()
                .all(|(o, _, _)| len(*o) >= 0.5 - 1e-12 && len(*o) <= 1. + 1e-12)
        );
        assert!(close(
            frac(&s, |o| len(*o) < 0.75),
            (0.5625 - 0.25) / 0.75,
            0.01
        ));
        let s = sample(
            SpawnShape::Arc {
                r: 1.,
                a0: 0.,
                a1: 90.,
            },
            n,
        );
        let angle = |o: &[f64; 3]| (-o[2]).atan2(o[0]).to_degrees();
        assert!(s.iter().all(|(o, _, t)| close(len(*o), 1., 1e-12)
            && (-1e-9..=90. + 1e-9).contains(&angle(o))
            && close(t[0], o[2], 1e-12)
            && close(t[2], -o[0], 1e-12)));
        assert!(close(frac(&s, |o| angle(o) < 45.), 0.5, 0.01));
        // Tangent points toward increasing angle: at 0 deg (+X) it is -Z.
        let (o, _, t) = spawn_local(
            &SpawnShape::Arc {
                r: 1.,
                a0: 0.,
                a1: 0.,
            },
            &mut lcg(1),
        );
        assert!(
            close(o[0], 1., 1e-12) && close(t[2], -1., 1e-12),
            "{o:?} {t:?}"
        );
        let s = sample(SpawnShape::Box { half: [1., 2., 3.] }, n);
        assert!(
            s.iter()
                .all(|(o, _, _)| o[0].abs() <= 1. && o[1].abs() <= 2. && o[2].abs() <= 3.)
        );
        assert!(close(frac(&s, |o| o[0] < 0.), 0.5, 0.01));
        assert!(close(frac(&s, |o| o[1].abs() < 1.), 0.5, 0.01));
        let s = sample(SpawnShape::Cone { r: 1., h: 2. }, n);
        assert!(
            s.iter().all(
                |(o, _, _)| (0. ..=2.).contains(&o[1]) && o[0].hypot(o[2]) <= o[1] / 2. + 1e-12
            )
        );
        assert!(close(frac(&s, |o| o[1] < 1.), 0.125, 0.01)); // volume below half height = (1/2)^3
        assert_eq!(
            sample(SpawnShape::Point, 1)[0],
            ([0.; 3], [0., 1., 0.], [1., 0., 0.])
        );
        assert_eq!(
            sample(SpawnShape::Cone { r: 1., h: 2. }, 5),
            sample(SpawnShape::Cone { r: 1., h: 2. }, 5)
        );
    }

    #[test]
    fn spawn_draw_counts_are_fixed_per_shape() {
        for (s, draws) in [
            (SpawnShape::Point, 0),
            (
                SpawnShape::Arc {
                    r: 1.,
                    a0: 0.,
                    a1: 90.,
                },
                1,
            ),
            (SpawnShape::Disc { r: 1., inner: 0. }, 2),
            (
                SpawnShape::Sphere {
                    r: 1.,
                    surface: true,
                },
                2,
            ),
            (
                SpawnShape::Sphere {
                    r: 1.,
                    surface: false,
                },
                3,
            ),
            (SpawnShape::Box { half: [1.; 3] }, 3),
            (SpawnShape::Cone { r: 1., h: 1. }, 3),
        ] {
            let mut count = 0;
            spawn_local(&s, &mut || {
                count += 1;
                0.5
            });
            assert_eq!(count, draws, "{s:?}");
        }
    }

    #[test]
    fn spawn_parse_reads_defaults_and_names_bad_fields() {
        let p =
            |s: &str| SpawnShape::parse(&parse(s.as_bytes()).unwrap(), "vfx_particles[0].spawn");
        assert_eq!(SpawnShape::parse(&J::Null, "s").unwrap(), SpawnShape::Point);
        assert_eq!(
            p(r#"{"shape":"ring","radius":2}"#).unwrap(),
            SpawnShape::Disc { r: 2., inner: 1. }
        );
        assert_eq!(
            p(r#"{"shape":"arc"}"#).unwrap(),
            SpawnShape::Arc {
                r: 0.5,
                a0: 0.,
                a1: 360.
            }
        );
        assert_eq!(
            p(r#"{"shape":"box"}"#).unwrap(),
            SpawnShape::Box { half: [0.5; 3] }
        );
        assert_eq!(
            p(r#"{"shape":"cone","height":3}"#).unwrap(),
            SpawnShape::Cone { r: 0.5, h: 3. }
        );
        assert_eq!(
            p(r#"{"shape":"sphere","surface":true,"normal":[0,0,1]}"#).unwrap(),
            SpawnShape::Sphere {
                r: 0.5,
                surface: true
            }
        );
        let err = |s: &str| p(s).unwrap_err().to_string();
        assert_eq!(
            err(r#"{"shape":"sphere","half":[1,1,1]}"#),
            "vfx_particles[0].spawn.half: shape sphere does not use half; it uses [radius, surface]"
        );
        assert!(
            err(r#"{"shape":"cube"}"#)
                .starts_with("vfx_particles[0].spawn.shape: unknown 'cube'; expected point,")
        );
        assert_eq!(
            err(r#"{"shape":"disc","radius":-1}"#),
            "vfx_particles[0].spawn.radius: -1 is negative; expected >= 0"
        );
        assert_eq!(
            err(r#"{"shape":"box","half":[1,-2,1]}"#),
            "vfx_particles[0].spawn.half: -2 is negative; expected >= 0"
        );
        assert!(
            err(r#"{"shape":"cone","height":"x"}"#)
                .starts_with("vfx_particles[0].spawn.height: expected finite number")
        );
        assert!(
            err(r#"{"radius":1}"#).starts_with("vfx_particles[0].spawn.shape: expected string")
        );
    }

    fn defaults() -> Plate {
        Plate::parse(&parse(b"{}").unwrap(), "aero", [0.2, 0.32]).unwrap()
    }

    #[test]
    fn plate_falls_broadside_at_its_drag_terminal_speed() {
        let p = defaults();
        let (mut v, mut q, mut w) = ([0.; 3], [0., 0., 0., 1.], [0.; 3]);
        for _ in 0..360 {
            plate_step(
                &p,
                &mut v,
                &mut q,
                &mut w,
                [0.; 3],
                [0., -9.81, 0.],
                1. / 120.,
            );
        }
        // m g = 1/2 rho v^2 A cd90 with m = sigma A.
        let terminal = (2. * 0.08 * 9.81 / (1.2 * 1.2f64)).sqrt();
        assert!(
            close(-v[1], terminal, 1e-3 * terminal),
            "{v:?} vs {terminal}"
        );
        assert_eq!((v[0], v[2], q, w), (0., 0., [0., 0., 0., 1.], [0.; 3]));
    }

    #[test]
    fn tilted_plate_glides_and_falls_slower_than_free_fall() {
        let p = defaults();
        let (s, c) = (5f64.to_radians().sin(), 5f64.to_radians().cos());
        let (mut v, mut q, mut w) = ([0.; 3], [0., 0., s, c], [0.; 3]);
        let (mut y, mut x, dt) = (2., 0., 1. / 120.);
        for _ in 0..76 {
            plate_step(&p, &mut v, &mut q, &mut w, [0.; 3], [0., -9.81, 0.], dt);
            y += v[1] * dt;
            x += v[0] * dt;
        }
        // Free fall from 2 m reaches the floor at 0.64 s; the sheet is still high and has drifted sideways.
        assert!(y > 0.3, "y {y}");
        assert!(x.abs() > 0.05, "x {x}");
        assert!(close(q.iter().map(|a| a * a).sum::<f64>(), 1., 1e-9));
    }

    #[test]
    fn plate_aero_never_adds_speed() {
        let mut rng = lcg(12345);
        for _ in 0..100 {
            let p = Plate {
                area_density: 0.01 + 0.2 * rng(),
                cd: [0.1 * rng(), 1.2],
                cl: 3. * rng(),
                cp: 0.25,
                rot_damping: 0.1 * rng(),
                air_density: 1.2,
                size_m: [0.05 + 0.5 * rng(), 0.05 + 0.5 * rng()],
            };
            let mut v = [60. * rng() - 30., 60. * rng() - 30., 60. * rng() - 30.];
            let mut q = [rng() - 0.5, rng() - 0.5, rng() - 0.5, rng() - 0.5];
            let mut w = [20. * rng() - 10., 20. * rng() - 10., 20. * rng() - 10.];
            let mut prev = len(v);
            for _ in 0..240 {
                plate_step(&p, &mut v, &mut q, &mut w, [0.; 3], [0.; 3], 1. / 120.);
                assert!(len(v) <= prev && w.iter().all(|x| x.is_finite()), "{p:?}");
                prev = len(v);
            }
        }
    }

    #[test]
    fn plate_parse_reads_defaults_and_names_bad_fields() {
        let p = defaults();
        assert_eq!(
            (
                p.area_density,
                p.cd,
                p.cl,
                p.cp,
                p.rot_damping,
                p.air_density,
                p.size_m
            ),
            (0.08, [0.1, 1.2], 1.2, 0.25, 0.1, 1.2, [0.2, 0.32])
        );
        let err = |s: &str| {
            Plate::parse(
                &parse(s.as_bytes()).unwrap(),
                "vfx_particles[2].aero",
                [1., 1.],
            )
            .unwrap_err()
            .to_string()
        };
        assert_eq!(
            err(r#"{"area_density_kg_m2":0}"#),
            "vfx_particles[2].aero.area_density_kg_m2: 0; expected > 0 (kg/m2)"
        );
        assert_eq!(
            err(r#"{"cd":[-0.1,1]}"#),
            "vfx_particles[2].aero.cd: -0.1 is negative; expected >= 0"
        );
        assert!(err(r#"{"cd":[1]}"#).starts_with("vfx_particles[2].aero.cd: expected 2 numbers"));
        assert!(err("true").starts_with("vfx_particles[2].aero: expected object"));
    }

    #[test]
    fn builtin_rock_is_a_closed_lumpy_icosphere() {
        let m = builtin_model("rock").unwrap();
        let mesh = &m.meshes[0];
        assert_eq!(
            (mesh.triangles.len(), mesh.verts.len(), mesh.double_sided),
            (80, 240, false)
        );
        assert!(
            mesh.verts
                .iter()
                .all(|p| (0.375 - 1e-6..=0.625 + 1e-6).contains(&p.len()))
        );
        for (t, tri) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = tri.map(|i| mesh.verts[i]);
            let n = mesh.normals[3 * t];
            assert!(
                close(n.len(), 1., 1e-6)
                    && n.dot(a + b + c) > 0.
                    && (b - a).cross(c - a).dot(n) > 0.
            );
        }
        // Closed: every edge of the shared positions is used once in each direction.
        let key = |p: V| [p.0, p.1, p.2].map(|x| (x * 1e6).round() as i64);
        let mut edges = std::collections::BTreeMap::new();
        for tri in &mesh.triangles {
            for k in 0..3 {
                *edges
                    .entry((key(mesh.verts[tri[k]]), key(mesh.verts[tri[(k + 1) % 3]])))
                    .or_insert(0) += 1;
            }
        }
        assert!(
            edges
                .iter()
                .all(|((a, b), n)| *n == 1 && edges.get(&(*b, *a)) == Some(&1))
        );
        assert_eq!(
            m.doc["accessors"].items().unwrap()[0]["count"],
            J::Num(240.)
        );
        assert_eq!(
            builtin_model("rock").unwrap().meshes[0]
                .verts
                .iter()
                .map(|p| p.a())
                .collect::<Vec<_>>(),
            mesh.verts.iter().map(|p| p.a()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn builtin_sheet_is_a_double_sided_uv_plane() {
        let m = builtin_model("sheet").unwrap();
        let mesh = &m.meshes[0];
        assert_eq!(mesh.triangles.len(), 2);
        assert!(
            mesh.double_sided
                && m.doc["materials"].items().unwrap()[0]["doubleSided"] == J::Bool(true)
        );
        let xs: Vec<[f64; 3]> = mesh.verts.iter().map(|p| p.a()).collect();
        assert_eq!(
            xs,
            [
                [-0.5, 0., -0.8],
                [-0.5, 0., 0.8],
                [0.5, 0., 0.8],
                [0.5, 0., -0.8]
            ]
            .map(|p| p.map(|x| f64::from(x as f32)))
        );
        for tri in &mesh.triangles {
            let [a, b, c] = tri.map(|i| mesh.verts[i]);
            assert!((b - a).cross(c - a).1 > 0.);
        }
        let (set, acc) = mesh.uv[0];
        assert_eq!(set, 0);
        assert_eq!(
            m.uv(acc, 4).unwrap(),
            [[0., 0.], [0., 1.], [1., 1.], [1., 0.]]
        );
        assert_eq!(
            m.doc["accessors"].items().unwrap()[0]["max"],
            nums([0.5, 0., f64::from(0.8f32)])
        );
        assert_eq!(
            builtin_model("cube").err().unwrap().to_string(),
            "builtin:cube is not a built-in model; expected builtin:rock or builtin:sheet"
        );
    }
}
