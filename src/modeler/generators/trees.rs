//! Procedural tree and shrub generator emitting FormFrame `.mm` source.
//! One asset in local space: metres, Y up, trunk centred on X/Z, ground at y = 0.
//! Foliage is instanced from two sprig templates and batched into one bark and two leaf materials.

use std::f64::consts::TAU;

type P = [f64; 3];

const TREE_TRIS: usize = 68_000;
const SHRUB_TRIS: usize = 4_500;
/// Wood triangles up to which thick tubes are refined; trunks and lower limbs are emitted first.
const FINE_WOOD_TRIS: usize = 8_500;

#[derive(Clone, Copy)]
enum Species {
    Broadleaf,
    Pine,
    Shrub,
}

/// xorshift32 seeded through an integer hash so neighbouring seeds diverge.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        let mut s = seed ^ 0x9E37_79B9;
        s = (s ^ (s >> 16)).wrapping_mul(0x7FEB_352D);
        s = (s ^ (s >> 15)).wrapping_mul(0x846C_A68B);
        s ^= s >> 16;
        Rng(s | 1)
    }
    fn unit(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        f64::from(x) / 4_294_967_296.0
    }
    fn r(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
}

fn n(x: f64) -> String {
    format!("{x:.4}")
}
fn pt(p: P) -> String {
    format!("({},{},{})", n(p[0]), n(p[1]), n(p[2]))
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn unit(a: P) -> P {
    mul(
        a,
        1.0 / (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9),
    )
}
fn lerp(a: P, b: P, t: f64) -> P {
    add(a, mul(add(b, mul(a, -1.0)), t))
}
/// Point at fraction `t` of a polyline, by control-point index.
fn along(path: &[P], t: f64) -> P {
    let f = t.clamp(0.0, 1.0) * (path.len() - 1) as f64;
    let i = (f as usize).min(path.len() - 2);
    lerp(path[i], path[i + 1], f - i as f64)
}
fn length(path: &[P]) -> f64 {
    path.windows(2).map(|w| dist(w[0], w[1])).sum()
}
fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
/// Moves a limb's root back inside its host, so it leaves at a shallow angle and bends outward.
fn rooted(back: P, limb: &[P]) -> Vec<P> {
    let crook = add(mul(limb[0], 0.5), mul(add(back, limb[1]), 0.25));
    let mut path = vec![back, crook];
    path.extend_from_slice(&limb[1..]);
    path
}
/// Catmull-Rom samples through `pts`, matching the script `tube` smoothing.
fn curve(pts: &[P], sub: usize) -> Vec<P> {
    let last = pts.len() - 1;
    let mut out = Vec::with_capacity(last * sub + 1);
    for i in 0..last {
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p0 = if i == 0 {
            lerp(p1, p2, -1.0)
        } else {
            pts[i - 1]
        };
        let p3 = if i + 1 == last {
            lerp(p2, p1, -1.0)
        } else {
            pts[i + 2]
        };
        for s in 0..sub {
            let t = s as f64 / sub as f64;
            let (t2, t3) = (t * t, t * t * t);
            let near = add(
                mul(p1, 1.0 - 2.5 * t2 + 1.5 * t3),
                mul(p2, 0.5 * t + 2.0 * t2 - 1.5 * t3),
            );
            let far = add(mul(p0, t2 - 0.5 * (t + t3)), mul(p3, 0.5 * (t3 - t2)));
            out.push(add(near, far));
        }
    }
    out.push(pts[last]);
    out
}

/// Crown ellipsoid used to aim limbs and split sun/shade foliage.
struct Env {
    c: P,
    a: f64,
    b: f64,
}

impl Env {
    /// Lower half is clamped to a broad cylinder so limbs starting at the crown base still reach out.
    fn inside(&self, q: P, k: f64) -> bool {
        let y = ((q[1] - self.c[1]) / self.b).max(-0.55 * k);
        let (x, z) = ((q[0] - self.c[0]) / self.a, (q[2] - self.c[2]) / self.a);
        x * x + y * y + z * z < k * k
    }
}

struct Sprig {
    at: P,
    dir: P,
    scale: f64,
    sun: bool,
    /// Tube source of the twig that only exists to carry this sprig; already counted in `wood_tris`.
    twig: Option<String>,
}

struct Plant {
    rng: Rng,
    /// Separate stream for flares, collars and stubs so the main layout stream is unchanged.
    detail: Rng,
    wood: Vec<String>,
    wood_tris: usize,
    sprigs: Vec<Sprig>,
}

impl Plant {
    fn r(&mut self, a: f64, b: f64) -> f64 {
        self.rng.r(a, b)
    }
    /// Sides and samples per span for a tube of root radius `r`: thick ones get enough vertices for
    /// `bark_uv` to sculpt ribs and scars, until the plant's wood reaches `FINE_WOOD_TRIS`.
    fn fine(&self, path: &[P], r: f64, segs: usize, smooth: usize) -> (usize, usize) {
        if r < 0.045 {
            return (segs, smooth);
        }
        let spans = path.len() - 1;
        let sides = ((TAU * r / 0.028).round() as usize).clamp(segs, segs.max(40));
        let sub = ((length(path) / spans as f64 / 0.12).ceil() as usize).clamp(smooth, 16);
        if self.wood_tris + 2 * sides * spans * sub > FINE_WOOD_TRIS {
            (segs, smooth)
        } else {
            (sides, sub)
        }
    }
    /// Control points stay as given when the script smooths them; presampled paths are split linearly.
    fn tube(&mut self, path: &[P], r0: f64, r1: f64, segs: usize, smooth: usize) {
        let (segs, sub) = self.fine(path, r0.max(r1), segs, smooth);
        if sub == smooth || (smooth > 1 && path.len() > 2) {
            return self.raw_tube(path, r0, r1, segs, sub);
        }
        let mut pts = vec![path[0]];
        for w in path.windows(2) {
            pts.extend((1..=sub).map(|s| lerp(w[0], w[1], s as f64 / sub as f64)));
        }
        self.raw_tube(&pts, r0, r1, segs, 1);
    }
    fn raw_tube(&mut self, path: &[P], r0: f64, r1: f64, segs: usize, smooth: usize) {
        let rings = if path.len() < 3 || smooth <= 1 {
            path.len()
        } else {
            (path.len() - 1) * smooth + 1
        };
        self.wood_tris += 2 * segs * (rings - 1);
        let pts: Vec<String> = path.iter().map(|&p| pt(p)).collect();
        self.wood.push(format!(
            "tube([{}],r={},r_end={},segs={segs},smooth={smooth},cap=False)",
            pts.join(","),
            n(r0),
            n(r1)
        ));
    }
    /// Trunk limb that peels upward out of its host, plus a collar on the same curve swelling it into the bark.
    fn limb(&mut self, limb: &[P], host_r: f64, r: f64, r_tip: f64, segs: usize, smooth: usize) {
        let back = add(limb[0], [0.0, -(0.8 * host_r + r), 0.0]);
        let control = rooted(back, limb);
        // Limb and collar share one resolution, so they keep sharing samples.
        let (segs, smooth) = self.fine(&control, r, segs, smooth);
        let path = curve(&control, smooth);
        self.raw_tube(&path, r, r_tip, segs, 1);
        // `back` is always nearer than `reach`, so `end` is at least 1.
        let reach = host_r + r * self.detail.r(2.0, 3.5);
        let end = path
            .iter()
            .position(|&q| dist(q, limb[0]) >= reach)
            .unwrap_or(path.len() - 1);
        let (d0, d1) = (dist(path[end - 1], limb[0]), dist(path[end], limb[0]));
        let mut collar = path[..end].to_vec();
        collar.push(lerp(
            path[end - 1],
            path[end],
            ((reach - d0) / (d1 - d0)).clamp(0.0, 1.0),
        ));
        // Ends just under the limb surface, so no open rim shows.
        let r_end = r + (r_tip - r) * length(&collar) / length(&path);
        self.raw_tube(&collar, host_r * 0.95, r_end * 0.97, segs, 1);
    }
    /// Queues a sprig; ~10% are dropped so the crown keeps small sky gaps.
    fn sprig(&mut self, at: P, dir: P, env: &Env) {
        if self.rng.unit() < 0.1 {
            return;
        }
        let yn = (at[1] - env.c[1]) / env.b;
        let rn = ((at[0] - env.c[0]).powi(2) + (at[2] - env.c[2]).powi(2)).sqrt() / env.a;
        let sun = 0.55 * yn + 0.8 * rn + self.r(-0.3, 0.3) > 0.35;
        let scale = self.r(0.85, 1.15);
        self.sprigs.push(Sprig {
            at,
            dir: unit(dir),
            scale,
            sun,
            twig: None,
        });
    }
}

#[test]
fn only_thick_tubes_are_refined_and_only_within_the_wood_cap() {
    let path = [[0.0; 3], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]];
    let tris = |r: f64, smooth: usize, used: usize| {
        let mut p = Plant {
            rng: Rng::new(1),
            detail: Rng::new(2),
            wood: Vec::new(),
            wood_tris: used,
            sprigs: Vec::new(),
        };
        p.tube(&path, r, 0.5 * r, 8, smooth);
        let scene = crate::modeler::script::eval_script(&format!("t = {}", p.wood[0])).unwrap();
        assert_eq!(scene.parts[0].mesh.tris.len(), p.wood_tris - used);
        p.wood_tris - used
    };
    for smooth in [1, 3] {
        let plain = 2 * 8 * 2 * smooth;
        assert_eq!(tris(0.01, smooth, 0), plain, "twigs keep their cost");
        assert!(
            tris(0.18, smooth, 0) > 8 * plain,
            "trunks gain sides and rings"
        );
        assert_eq!(tris(0.18, smooth, FINE_WOOD_TRIS), plain, "cap reached");
    }
}

/// Folded blade along +Z, face +Y: rows are (fraction of length, width factor).
/// Costs 4 triangles per band, less 2 for each zero-width end row, which closes to a true point.
/// `lop` swings the blade side to side row by row, so the margins undulate instead of mirroring.
fn leaf_patch(
    rows: &[(f64, f64)],
    len: f64,
    half_w: f64,
    fold: f64,
    droop: f64,
    curl: f64,
    lop: f64,
) -> String {
    let rows: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, &(t, w))| {
            let hw = half_w * w;
            let lop = if i % 2 == 0 { lop } else { -lop };
            // Midrib stays near level over the basal third, then arcs down to the same tip drop (`droop * len`).
            let (z, y, x) = (
                t * len,
                droop * len * (0.4 * t * (1.0 - t) - t * t),
                curl * t * t * len,
            );
            // Margins sweep back (rounded shoulders, pointed tip), cup less toward the tip and twist with sideways curl.
            let (ze, lift, twist) = (
                z - 0.15 * hw,
                fold * hw * (1.0 - 0.35 * t),
                2.0 * curl * t * hw,
            );
            format!(
                "[{},{},{}]",
                pt([x - hw * (1.0 - lop), y + lift + twist, ze - lop * hw]),
                pt([x, y, z]),
                pt([x + hw * (1.0 + lop), y + lift - twist, ze + lop * hw])
            )
        })
        .collect();
    format!("patch([{}])", rows.join(","))
}

/// Returns (leaf template, sprig template builder output, sprig triangle count).
fn templates(sp: Species, rng: &mut Rng) -> (String, [String; 2], usize) {
    let (leaf, leaf_tris, twig_len) = match sp {
        Species::Broadleaf => {
            let len = rng.r(0.14, 0.182);
            (
                super::scan_leaf::blade(
                    &super::profiles::OAK,
                    len,
                    len * rng.r(0.305, 0.36),
                    0.30,
                    0.20,
                    rng.r(-0.08, 0.08),
                ),
                28,
                0.3,
            )
        }
        Species::Pine => {
            let len = rng.r(0.12, 0.155);
            (
                // Two-triangle pointed sliver, half the old width, so twice as many needles fit the same budget.
                leaf_patch(&[(0.0, 1.0), (1.0, 0.0)], len, 0.007, 0.7, 0.0, 0.0, 0.0),
                2,
                0.31,
            )
        }
        Species::Shrub => {
            let len = rng.r(0.076, 0.117);
            (
                super::scan_leaf::blade(
                    &super::profiles::HACKBERRY,
                    len,
                    len * rng.r(0.21, 0.245),
                    0.26,
                    0.18,
                    0.045,
                ),
                20,
                0.2,
            )
        }
    };
    // Extra per-leaf detail draws from its own stream so the tree RNG sequence is unchanged.
    let mut det = Rng::new(rng.0 ^ 0xA5C3_1E4F);
    let build = |rng: &mut Rng, det: &mut Rng| {
        let mut parts = vec![format!(
            "tube([(0,0,0),(0,0.0100,{})],r=0.0040,r_end=0.0015,segs=4,smooth=1,cap=False)",
            n(twig_len)
        )];
        match sp {
            // Alternate leaves in a loose spray, rolled round the twig at uneven nodes, smaller toward the base.
            Species::Broadleaf => {
                for i in 0..7u32 {
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let yaw = if i == 6 {
                        rng.r(-10.0, 10.0)
                    } else {
                        side * rng.r(35.0, 65.0)
                    };
                    let s = rng.r(0.8, 1.15) * (0.75 + 0.25 * f64::from(i) / 6.0);
                    // Older basal leaves hang lower; width/length vary so the spray is not one stamped blade.
                    parts.push(format!(
                        "_leaf | scale({},{},{}) | rot_z({}) | rot_x({}) | rot_y({}) | rot_z({}) | move(0,{},{})",
                        n(s * det.r(0.8, 1.2)),
                        n(s),
                        n(s * det.r(0.9, 1.1)),
                        n(side * rng.r(5.0, 25.0)),
                        n(rng.r(-15.0, 12.0) + f64::from(6 - i) * det.r(0.0, 3.0)),
                        n(yaw),
                        n(det.r(-25.0, 25.0)),
                        n(rng.r(0.0, 0.01)),
                        n(0.02 + 0.045 * f64::from(i) + det.r(-0.008, 0.008))
                    ));
                }
            }
            // Bottlebrush: forward-swept needle bundles spiralling round the shoot.
            Species::Pine => {
                for k in 0..7u32 {
                    for j in 0..3u32 {
                        let s = rng.r(0.8, 1.1) * (1.0 - 0.35 * f64::from(k) / 6.0);
                        // Basal bundles splay wider, tip bundles sweep forward; a small side tilt breaks the regular spiral.
                        let tilt = rng.r(40.0, 60.0) + 14.0 * (0.5 - f64::from(k) / 6.0);
                        let roll = f64::from(k) * 47.0 + f64::from(j) * 120.0 + rng.r(-15.0, 15.0);
                        // Each bundle is a pair of needles parted round and along the shoot.
                        for side in [-1.0, 1.0] {
                            parts.push(format!(
                                "_leaf | scale({},{},{}) | rot_y({}) | rot_x({}) | rot_z({}) | move(0,0,{})",
                                n(s),
                                n(s),
                                n(s * det.r(0.85, 1.15)),
                                n(det.r(-12.0, 12.0)),
                                n(tilt + det.r(-9.0, 9.0)),
                                n(roll + side * det.r(8.0, 35.0)),
                                n(0.02 + 0.045 * f64::from(k) + (side - 1.0) * det.r(0.003, 0.0075))
                            ));
                        }
                    }
                }
            }
            // Decussate pairs, each leaf slightly off true opposite.
            Species::Shrub => {
                for k in 0..3u32 {
                    let phi = f64::from(k) * 90.0 + rng.r(-10.0, 10.0);
                    for j in 0..2u32 {
                        let s = rng.r(0.85, 1.1) * (1.0 - 0.15 * f64::from(k));
                        parts.push(format!(
                            "_leaf | scale({},{},{}) | rot_x({}) | rot_z({}) | move(0,0,{})",
                            n(s * det.r(0.85, 1.15)),
                            n(s),
                            n(s),
                            n(rng.r(45.0, 65.0)),
                            n(phi + f64::from(j) * 180.0 + det.r(-14.0, 14.0)),
                            n(0.05 + 0.06 * f64::from(k) + det.r(-0.007, 0.007))
                        ));
                    }
                }
            }
        }
        let leaves = parts.len() - 1;
        (
            format!("merge([{}])", parts.join(",")),
            leaves * leaf_tris + 8,
        )
    };
    let (a, tris) = build(rng, &mut det);
    let (b, _) = build(rng, &mut det);
    (leaf, [a, b], tris)
}

/// Buttress flare plus surface roots; `r_tip` is the trunk tube's end radius.
fn roots(p: &mut Plant, trunk: &[P], r_tip: f64, count: usize, base_r: f64, az0: f64) {
    // A cone over the trunk foot so roots blend into the bole instead of meeting a straight cylinder.
    let t = (p.detail.r(0.55, 0.85) + 0.06) / (trunk[trunk.len() - 1][1] + 0.06);
    let (r0, host) = (
        base_r * p.detail.r(1.3, 1.45),
        base_r + (r_tip - base_r) * t,
    );
    // Two nested cones, tall and slim then short and wide, give the foot a concave sweep.
    let (slim, top) = (base_r * 1.15, host * 0.97);
    p.tube(
        &[trunk[0], along(trunk, t * 0.5), along(trunk, t)],
        slim,
        top,
        12,
        2,
    );
    p.tube(
        &[trunk[0], along(trunk, t * 0.35)],
        r0,
        (slim + (top - slim) * 0.35) * 0.97,
        12,
        1,
    );
    for k in 0..count {
        let a = az0 + k as f64 * TAU / count as f64 + p.r(-0.4, 0.4);
        let (c, s) = (a.cos(), a.sin());
        let reach = p.r(0.38, 0.55) * base_r / 0.18;
        // Runs down the bole, turns out along the ground, then wanders sideways as it dives.
        let wander = a + if k % 2 == 0 { 0.3 } else { -0.3 };
        let path = [
            [c * base_r * 0.4, 0.5, s * base_r * 0.4],
            [c * base_r * 0.8, 0.2, s * base_r * 0.8],
            [c * base_r * 1.5, 0.04, s * base_r * 1.5],
            [wander.cos() * reach, -0.05, wander.sin() * reach],
        ];
        p.tube(&path, base_r * 0.45, 0.02, 6, 2);
    }
}

/// Scaffold limb arching out to the crown shell, with alternating side branches carrying sprig clumps.
/// `host_r` is the trunk radius at `start`; a collar is added when the limb is thinner than its host.
fn broad_limb(p: &mut Plant, env: &Env, start: P, az: f64, el: f64, r0: f64, host_r: f64) {
    let dir = [az.cos() * el.cos(), el.sin(), az.sin() * el.cos()];
    let mut len = 0.3;
    while len < 4.5 && env.inside(add(start, mul(dir, len)), 0.66) {
        len += 0.05;
    }
    // Side scaffolds stop short of the shell by differing amounts; the leader keeps the full height.
    if r0 < host_r {
        len *= p.r(0.64, 1.0);
    }
    let side = [-az.sin(), 0.0, az.cos()];
    let bend = p.r(-0.22, 0.22);
    // Flat limbs sag mid-span and turn back up to the light; sag and weave vanish at the tip, so the crown shell holds.
    let sag = p.detail.r(0.06, 0.14) * el.cos();
    let weave = p.detail.r(-0.06, 0.06);
    let tip_r = 0.008;
    let mut limb = vec![start];
    for k in 1..=4u32 {
        let t = if k < 4 {
            (f64::from(k) + p.detail.r(-0.15, 0.15)) / 4.0
        } else {
            1.0
        };
        let (horiz, vert) = (
            len * el.cos() * t,
            len * (el.sin() * (1.35 * t - 0.35 * t * t) - sag * 4.0 * t * (1.0 - t)),
        );
        let jitter = if k < 4 {
            [p.r(-0.05, 0.05), p.r(-0.04, 0.04), p.r(-0.05, 0.05)]
        } else {
            [0.0; 3]
        };
        limb.push(add(
            add(start, [az.cos() * horiz, vert, az.sin() * horiz]),
            add(
                mul(side, len * (bend * t * t + weave * (TAU * t).sin())),
                jitter,
            ),
        ));
    }
    if r0 < host_r {
        p.limb(&limb, host_r, r0, tip_r, 8, 3);
    } else {
        p.tube(&limb, r0, tip_r, 8, 3);
    }
    let ns = 3 + p.r(0.0, 1.99) as usize;
    let mut sgn = if p.detail.unit() < 0.5 { 1.0 } else { -1.0 };
    for j in 0..ns {
        // Internodes shorten toward the tip.
        let t = 0.3 + 0.62 * ((j as f64 + p.r(0.05, 0.95)) / ns as f64).powf(0.8);
        let s0 = along(&limb, t);
        let tangent = unit(add(
            along(&limb, t + 0.05),
            mul(along(&limb, t - 0.05), -1.0),
        ));
        // Mostly alternate, with the occasional run on one side where a bud died.
        if p.detail.unit() < 0.75 {
            sgn = -sgn;
        }
        let a2 = az + sgn * p.r(0.5, 1.0) * (1.3 - 0.3 * t);
        let sl = p.r(0.5, 0.85) * (1.15 - 0.5 * t);
        // Exposed upper/outer branches climb to the light; shaded inner ones level off and droop.
        let light = (0.4
            + 0.6 * (s0[1] - env.c[1]) / env.b
            + 0.4 * (s0[0] - env.c[0]).hypot(s0[2] - env.c[2]) / env.a)
            .clamp(0.0, 1.0);
        let d2 = unit([
            a2.cos() * 0.8 + tangent[0] * 0.5,
            0.6 * light - 0.1 + p.r(-0.1, 0.3),
            a2.sin() * 0.8 + tangent[2] * 0.5,
        ]);
        let perp = [-a2.sin(), 0.0, a2.cos()];
        let bow = mul(perp, sl * p.detail.r(-0.14, 0.14));
        let knee = sl * p.detail.r(0.4, 0.6);
        let droop = 0.2 * sl * (1.0 - light);
        let sec = [
            s0,
            add(add(s0, mul(d2, knee)), add(bow, [0.0, p.r(0.0, 0.06), 0.0])),
            add(add(s0, mul(d2, sl)), [0.0, p.r(-0.08, 0.04) - droop, 0.0]),
        ];
        let sec_r = (0.024 * (1.2 - 0.5 * t)).min(0.85 * (r0 + (tip_r - r0) * t));
        p.tube(&rooted(along(&limb, t - 0.1), &sec), sec_r, 0.004, 5, 2);
        let k = 5 + p.r(0.0, 1.99) as usize;
        for m in 0..k {
            let at = along(
                &sec,
                0.3 + 0.7 * (m as f64 + p.detail.r(0.1, 0.9)) / k as f64,
            );
            let alt = if m % 2 == 0 { 1.0 } else { -1.0 };
            let d = add(
                add(d2, mul(perp, alt * p.r(0.6, 1.1))),
                [0.0, p.r(-0.1, 0.45) + 0.3 * (light - 0.6), 0.0],
            );
            p.sprig(at, d, env);
        }
        let up = p.r(0.1, 0.4);
        p.sprig(sec[2], add(d2, [0.0, up, 0.0]), env);
    }
    // Stepped back from the tip so the end shoots do not burst from one point.
    for i in 0..3u32 {
        let d = add(dir, [p.r(-0.5, 0.5), p.r(0.0, 0.5), p.r(-0.5, 0.5)]);
        p.sprig(along(&limb, 1.0 - 0.1 * f64::from(i)), d, env);
    }
}

fn broadleaf(p: &mut Plant) {
    let h = p.r(6.2, 6.9);
    let crown_r = p.r(1.9, 2.3);
    let clear = h * p.r(0.28, 0.36);
    let base_r = p.r(0.15, 0.2);
    let lean_az = p.r(0.0, TAU);
    let ld = [lean_az.cos(), 0.0, lean_az.sin()];
    let lean = p.r(0.06, 0.2);
    let top_y = h * p.r(0.8, 0.86);
    let freq = p.r(5.0, 8.0);
    let mut trunk = Vec::new();
    for i in 0..9u32 {
        let u = f64::from(i) / 8.0;
        let sway = 0.05 * (u * freq).sin();
        let off = lean * u.powf(1.6);
        trunk.push([
            ld[0] * off + sway * ld[2] + p.r(-0.03, 0.03) * u,
            -0.06 + (top_y + 0.06) * u,
            ld[2] * off - sway * ld[0] + p.r(-0.03, 0.03) * u,
        ]);
    }
    p.tube(&trunk, base_r, 0.04, 12, 3);
    roots(p, &trunk, 0.04, 4, base_r, lean_az);
    // Crown displaced toward the lean so the silhouette is lopsided.
    let env = Env {
        c: [
            trunk[8][0] + ld[0] * crown_r * 0.1,
            clear + (h - clear) * 0.5,
            trunk[8][2] + ld[2] * crown_r * 0.1,
        ],
        a: crown_r,
        b: (h - clear) * 0.5,
    };
    let nl = 7 + p.r(0.0, 2.99) as usize;
    let az0 = p.r(0.0, TAU);
    for i in 0..nl {
        let u = (i as f64 + p.r(0.2, 0.8)) / nl as f64;
        let y = clear + (top_y - clear) * u * 0.92;
        let t = (y + 0.06) / (top_y + 0.06);
        let start = along(&trunk, t);
        let az = az0 + i as f64 * 2.39996 + p.r(-0.5, 0.5);
        let el = (28.0 + 42.0 * u + p.r(-12.0, 12.0)).to_radians();
        // Scaffolds stay thinner than the trunk where they attach, so upper limbs do not out-girth the bole.
        let host = base_r + (0.04 - base_r) * t;
        let r0 = (base_r * (0.5 - 0.2 * u)).min(0.8 * host);
        broad_limb(p, &env, start, az, el, r0, host);
    }
    let el = p.r(72.0, 82.0).to_radians();
    // The leader continues the trunk and must cover its open 0.04 end, so it gets no cap or collar.
    broad_limb(p, &env, trunk[8], lean_az, el, base_r * 0.3, 0.04);
}

/// Trunk fraction where the pine bole turns from slow taper to fast; a ring of the 24-segment trunk curve.
const PINE_SPLIT: f64 = 14.0 / 24.0;

/// Pine trunk radius at height fraction `t`: a full lower bole, then a quick taper through the crown.
fn pine_girth(base_r: f64, t: f64) -> f64 {
    let mid = 0.6 * base_r;
    if t < PINE_SPLIT {
        base_r + (mid - base_r) * t / PINE_SPLIT
    } else {
        mid + (0.012 - mid) * (t - PINE_SPLIT) / (1.0 - PINE_SPLIT)
    }
}

/// Pulls a foliage anchor in to `PINE_REACH` of the axis.
fn pine_reach(q: P) -> P {
    let k = (PINE_REACH / q[0].hypot(q[2]).max(1e-9)).min(1.0);
    [q[0] * k, q[1], q[2] * k]
}

/// Flat foliage cloud on the outer part of a limb: forks fan out from fraction `from`, split again and carry shoots on top.
/// `r` is the limb's root radius, `rad` the fork length.
fn pine_pad(p: &mut Plant, env: &Env, limb: &[P], r: f64, from: f64, rad: f64) {
    let forks = (rad * 9.0) as usize;
    let first = if p.rng.unit() < 0.5 { 1.0 } else { -1.0 };
    // A shoot on the limb's own tip hides its open end.
    let last = along(limb, 1.0);
    pine_shoot(p, env, last, unit(add(last, mul(along(limb, 0.8), -1.0))));
    for j in 0..forks {
        let u = (j as f64 + p.r(0.1, 0.9)) / forks as f64;
        let t = from + (0.97 - from) * u;
        let s0 = along(limb, t);
        let ahead = add(along(limb, t + 0.1), mul(along(limb, t - 0.1), -1.0));
        let sgn = if j % 2 == 0 { first } else { -first };
        // Inner forks open wide and outer ones sweep forward, so the pad closes into a rounded fan.
        let a = ahead[2].atan2(ahead[0]) + sgn * (1.35 - 0.9 * u) * p.r(0.75, 1.2);
        let (d, across) = ([a.cos(), 0.0, a.sin()], [-a.sin(), 0.0, a.cos()]);
        let len = rad * (1.0 - 0.35 * u) * p.r(0.75, 1.15);
        let crook = add(
            mul(across, len * p.r(-0.12, 0.12)),
            [0.0, p.r(-0.02, 0.04), 0.0],
        );
        let end = pine_reach(add(add(s0, mul(d, len)), [0.0, p.r(0.04, 0.14), 0.0]));
        let fork = [s0, add(lerp(s0, end, 0.5), crook), end];
        let fork_r = 0.6 * (r + (0.006 - r) * t);
        p.tube(&rooted(along(limb, t - 0.1), &fork), fork_r, 0.004, 5, 2);
        pine_shoot(p, env, end, d);
        for k in 0..2u32 {
            let t = 0.4 + 0.3 * f64::from(k) + p.r(-0.08, 0.08);
            let side = if k == 0 { sgn } else { -sgn };
            let a = a + side * p.r(0.5, 0.95);
            let d = [a.cos(), 0.0, a.sin()];
            let s0 = along(&fork, t);
            let end = pine_reach(add(
                add(s0, mul(d, len * p.r(0.35, 0.55))),
                [0.0, p.r(0.03, 0.1), 0.0],
            ));
            let twig = [s0, add(lerp(s0, end, 0.5), [0.0, -0.01, 0.0]), end];
            let twig_r = 0.6 * (fork_r + (0.004 - fork_r) * t);
            p.tube(&rooted(along(&fork, t - 0.15), &twig), twig_r, 0.002, 4, 1);
            pine_shoot(p, env, twig[1], d);
            pine_shoot(p, env, end, d);
        }
    }
}

/// Candle-like shoot: outward along `d` but mostly up, which leaves the underside of a pad flat.
fn pine_shoot(p: &mut Plant, env: &Env, at: P, d: P) {
    let side = p.r(-0.5, 0.5);
    let dir = [
        0.6 * d[0] - side * d[2],
        p.r(0.45, 0.95),
        0.6 * d[2] + side * d[0],
    ];
    p.sprig(at, dir, env);
}

/// Furthest a pine foliage anchor sits from the axis; shoots overhang it by up to about 0.6 m.
const PINE_REACH: f64 = 2.1;

/// Garden pine: an S-bent bole with a few bare limbs, each ending in a flat cloud, under a small domed crown.
fn pine(p: &mut Plant) {
    let top = p.r(5.9, 6.4);
    let crown_r = p.r(1.4, 1.7);
    let base_r = p.r(0.17, 0.22);
    let lean_az = p.r(0.0, TAU);
    let bend = p.r(0.6, 0.9);
    // Bole offset along and across the lean, as fractions of `bend`: upright foot, one big sweep, then back over the root.
    const SWEEP: [(f64, f64); 9] = [
        (0.0, 0.0),
        (0.03, 0.02),
        (0.30, -0.10),
        (0.72, -0.22),
        (1.0, -0.10),
        (0.92, 0.18),
        (0.55, 0.34),
        (0.22, 0.26),
        (0.20, 0.08),
    ];
    let mut trunk = Vec::new();
    for (i, (off, cross)) in SWEEP.into_iter().enumerate() {
        let u = i as f64 / 8.0;
        let off = bend * off + p.detail.r(-0.04, 0.04) * u;
        let cross = bend * cross + p.detail.r(-0.04, 0.04) * u;
        trunk.push([
            off * lean_az.cos() - cross * lean_az.sin(),
            -0.06 + (top + 0.06) * u,
            off * lean_az.sin() + cross * lean_az.cos(),
        ]);
    }
    // Script tubes taper linearly, so the bole is two tubes on one curve meeting at `PINE_SPLIT`.
    let bole = curve(&trunk, 3);
    let cut = (PINE_SPLIT * (bole.len() - 1) as f64).round() as usize;
    let mid = pine_girth(base_r, PINE_SPLIT);
    p.tube(&bole[..=cut], base_r, mid, 12, 1);
    // Starts less than half a radius inside the lower tube, where `branch_join` does not take it for a side limb.
    let overlap = 0.4 * mid / dist(bole[cut], bole[cut - 1]);
    let mut upper = vec![lerp(bole[cut], bole[cut - 1], overlap)];
    upper.extend_from_slice(&bole[cut..]);
    p.tube(&upper, mid * 0.96, 0.012, 12, 1);
    // `roots` sees the lower tube's taper extended to the full height.
    let foot_tip = base_r + (mid - base_r) / PINE_SPLIT;
    // Limbs and flare follow the sampled bole, which leaves the control polyline at strong bends.
    roots(p, &bole, foot_tip, 3, base_r, lean_az);
    let centre = along(&bole, 0.6);
    let env = Env {
        c: centre,
        a: crown_r,
        b: 0.42 * top,
    };
    // The lowest limb reaches out under the sweep; golden-angle steps keep the next ones from stacking.
    let sides = 6 + p.r(0.0, 1.99) as usize;
    for i in 0..sides {
        let u = (i as f64 + p.r(0.0, 0.55)) / sides as f64;
        let t = 0.26 + 0.6 * u;
        let a = lean_az + i as f64 * 2.39996 + p.r(-0.35, 0.35);
        let (c, s) = (a.cos(), a.sin());
        let start = along(&bole, t);
        // Longer on the lean side, so the outline is lopsided.
        let mut len =
            crown_r * (1.0 - 0.5 * u) * (1.0 + 0.25 * (a - lean_az).cos()) * p.r(0.75, 1.15);
        while len > 0.5 && (start[0] + c * len).hypot(start[2] + s * len) > PINE_REACH - 0.5 {
            len -= 0.05;
        }
        // Limbs bend down under their weight, the lower ones most, and level out at the tip.
        let (rise, sag) = (0.12 + 0.2 * u, p.r(0.35, 0.55) * (1.0 - 0.4 * u));
        let zig = p.r(0.04, 0.08) * if p.rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let bow = p.r(-0.2, 0.2);
        let mut limb = vec![start];
        for (t, kink) in [
            (0.2, 0.6),
            (0.42, -1.0),
            (0.66, 1.0),
            (0.85, -0.5),
            (1.0, 0.0),
        ] {
            let side = len * (bow * t * t + zig * kink);
            let dy = len * (rise * t - sag * t * t + 0.25 * t * t * t + 0.4 * zig * kink);
            limb.push(add(
                start,
                [c * len * t - s * side, dy, s * len * t + c * side],
            ));
        }
        let host = pine_girth(base_r, t);
        let r = (0.05 * (1.0 - 0.45 * u) * base_r / 0.18).min(0.7 * host);
        p.limb(&limb, host, r, 0.006, 7, 2);
        let rad = 0.6 * (1.0 - 0.3 * u) * p.r(0.85, 1.15);
        pine_pad(p, &env, &limb, r, 0.5, rad);
    }
    // The bole ends inside a dome of short rising limbs and shoots, so neither a spike nor its open end shows.
    let az = p.r(0.0, TAU);
    for i in 0..3u32 {
        let t = 0.88 + 0.03 * f64::from(i);
        let a = az + f64::from(i) * TAU / 3.0 + p.r(-0.35, 0.35);
        let start = along(&bole, t);
        let len = p.r(0.32, 0.5);
        let limb = [(0.0, 0.0), (0.4, 0.35), (0.75, 0.6), (1.0, 0.7)]
            .map(|(x, y)| add(start, mul([a.cos() * x, y, a.sin() * x], len)));
        let host = pine_girth(base_r, t);
        let r = 0.7 * host;
        p.limb(&limb, host, r, 0.006, 5, 2);
        pine_pad(p, &env, &limb, r, 0.35, 0.38);
    }
    for i in 0..6u32 {
        let a = az + f64::from(i) * 2.39996;
        let at = along(&bole, 1.0 - 0.01 * f64::from(i));
        pine_shoot(p, &env, at, [a.cos(), 0.0, a.sin()]);
    }
}

/// Grow the outer foliage from the shrub scaffold.
fn shrub(p: &mut Plant) {
    let h = p.r(1.75, 1.92);
    let rad = p.r(0.47, 0.55);
    let ns = 5 + p.r(0.0, 1.99) as usize;
    let mut stems = Vec::with_capacity(ns);
    for i in 0..ns {
        let a = i as f64 * TAU / ns as f64 + p.r(-0.5, 0.5);
        // Each cane has its own vigour, spread and slow twist.
        let (vigour, twist) = (p.detail.r(0.7, 1.15), p.detail.r(-0.5, 0.5));
        let spread = rad * p.detail.r(0.6, 1.2);
        let node = |reach: f64, y: f64, turn: f64| {
            let a = a + twist * turn;
            [a.cos() * spread * reach, h * y, a.sin() * spread * reach]
        };
        let path = [
            [p.r(-0.04, 0.04), -0.03, p.r(-0.04, 0.04)],
            node(0.2, p.detail.r(0.22, 0.34), 0.0),
            node(0.38, p.detail.r(0.5, 0.62), 1.0),
            node(0.48, p.r(0.68, 0.86), 1.6),
        ];
        p.tube(&path, 0.016 * vigour, 0.003, 4, 1);
        stems.push(path);
    }
    let env = Env {
        c: [0.0, h * 0.52, 0.0],
        a: rad * 0.6,
        b: h * 0.42,
    };
    let weak_az = p.detail.r(0.0, TAU);
    for i in 0..48u32 {
        // Exponent below 1 thins the shaded skirt in favour of the lit top.
        let lit = ((f64::from(i) + 0.5) / 48.0).powf(0.85);
        let b = -0.45 + 1.45 * lit;
        let rr = (1.0 - b * b).sqrt();
        let a = f64::from(i) * 2.39996 + p.r(-0.2, 0.2);
        let nrm = [rr * a.cos(), b, rr * a.sin()];
        // Only ever pulls inward, so the outline gets hollows and one weak flank without growing.
        let depth = 0.9
            * (1.0 - 0.3 * p.detail.unit().powi(2))
            * (1.0 - 0.2 * (a - weak_az).cos().max(0.0));
        let at = [
            nrm[0] * env.a * depth,
            env.c[1] + nrm[1] * env.b * 0.85 + h * p.detail.r(-0.05, 0.05) * (1.0 - lit),
            nrm[2] * env.a * depth,
        ];
        // Side twigs fork upward from the nearest cane so foliage is carried by wood.
        let mut twig = None;
        if i % 4 == 2 {
            let t = (at[1] / h - p.detail.r(0.15, 0.3)).clamp(0.15, 0.9);
            let from = stems
                .iter()
                .map(|s| along(s, t))
                .min_by(|&x, &y| dist(x, at).total_cmp(&dist(y, at)));
            if let Some(from) = from {
                let knee = add(lerp(from, at, 0.5), [0.0, p.detail.r(-0.03, 0.02), 0.0]);
                p.tube(&[from, knee, at], 0.005, 0.002, 4, 1);
                // Held back until its sprig survives thinning, so no twig ends bare.
                twig = p.wood.pop();
            }
        }
        let d = add(nrm, [p.r(-0.2, 0.2), 0.1 + 0.3 * lit, p.r(-0.2, 0.2)]);
        let queued = p.sprigs.len();
        p.sprig(at, d, &env);
        if let Some(s) = p.sprigs.get_mut(queued) {
            s.twig = twig;
        }
    }
}

/// Emits FormFrame source for one tree ("broadleaf", "pine") or "shrub"; unknown styles fall back to broadleaf.
pub(super) fn generate(seed: u32, style: &str) -> String {
    let sp = match style {
        "pine" => Species::Pine,
        "shrub" => Species::Shrub,
        _ => Species::Broadleaf,
    };
    let mut p = Plant {
        rng: Rng::new(seed),
        detail: Rng::new(seed ^ 0xB5AD_4ECE),
        wood: Vec::new(),
        wood_tris: 0,
        sprigs: Vec::new(),
    };
    let (leaf, sprig_src, sprig_tris) = templates(sp, &mut p.rng);
    let budget = match sp {
        Species::Broadleaf => {
            broadleaf(&mut p);
            TREE_TRIS
        }
        Species::Pine => {
            pine(&mut p);
            TREE_TRIS
        }
        Species::Shrub => {
            shrub(&mut p);
            SHRUB_TRIS
        }
    };
    // Thin sprigs evenly (not from the top) if the requested crown would exceed the triangle budget.
    let allowed = budget.saturating_sub(p.wood_tris) / sprig_tris;
    // Fill sparse crowns with fans of shoots rooted at the same branch tip. Pine shoots instead fork
    // partway up the 0.31 m parent twig and sweep forward, so they do not read as radial starbursts.
    let (slide, splay) = match sp {
        Species::Pine => (0.15, 0.65),
        Species::Broadleaf | Species::Shrub => (0.0, 1.0),
    };
    let tips = p.sprigs.len();
    if tips > 0 {
        // Parents are listed bottom to top, so a partial round is spread over the whole list.
        let extra = allowed.min(tips * 5).saturating_sub(tips);
        for j in 0..extra {
            let parent = &p.sprigs[j * tips / extra];
            let (at, dir, sun) = (parent.at, parent.dir, parent.sun);
            let phi = (tips + j) as f64 * 2.399963;
            let bend = [phi.sin() * 0.87, p.r(-0.65, 0.7), phi.cos() * 0.87];
            let scale = p.r(0.88, 1.21);
            let fork = p.detail.r(0.3, 1.0) * slide;
            p.sprigs.push(Sprig {
                at: add(at, mul(dir, fork)),
                dir: unit(add(dir, mul(bend, splay))),
                scale,
                sun,
                twig: None,
            });
        }
    }
    let total = p.sprigs.len();
    let mut sun = Vec::new();
    let mut shade: Vec<String> = Vec::new();
    for (i, s) in std::mem::take(&mut p.sprigs).into_iter().enumerate() {
        if total > allowed && (i + 1) * allowed / total == i * allowed / total {
            continue;
        }
        p.wood.extend(s.twig);
        let tpl = if p.rng.unit() < 0.5 { "_sa" } else { "_sb" };
        let roll = p.r(-30.0, 30.0);
        let line = format!(
            "{tpl} | scale({}) | rot_z({}) | aim((0,0,1),{}) | move{}",
            n(s.scale),
            n(roll),
            pt(s.dir),
            pt(s.at)
        );
        if s.sun {
            sun.push(line)
        } else {
            shade.push(line)
        }
    }
    let (name, bark, sun_c, shade_c, leaf_rough) = match sp {
        Species::Broadleaf => ("broadleaf", "#4a4038", "#56722e", "#2f4419", 0.6),
        Species::Pine => ("pine", "#5a3d2b", "#3b5531", "#1f3420", 0.55),
        Species::Shrub => ("shrub", "#3e3428", "#4c6c2d", "#263b17", 0.62),
    };
    let mut out = format!(
        "_leaf = {leaf}\n_sa = {}\n_sb = {}\n",
        sprig_src[0], sprig_src[1]
    );
    // Per-tube bark seed from (seed, tube index); masked to 24 bits so it stays exact as a script number.
    let wood: Vec<String> = p
        .wood
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let s = Rng::new(seed.wrapping_add((i as u32).wrapping_mul(0x9E37_79B9))).0 & 0xFF_FFFF;
            format!("{w} | bark_uv({s})")
        })
        .collect();
    out += &format!(
        "bark = merge([{}]) | mat(\"bark_{name}\",color=\"{bark}\",metallic=0,roughness=0.92,grain=\"wood\",role=\"bark\")\n",
        wood.join(",")
    );
    for (ident, tone, color, items) in [
        ("leaf_sun", "sun", sun_c, &sun),
        ("leaf_shade", "shade", shade_c, &shade),
    ] {
        if !items.is_empty() {
            out += &format!(
                "{ident} = merge([{}]) | mat(\"leaf_{name}_{tone}\",color=\"{color}\",metallic=0,roughness={leaf_rough},double_sided=True,role=\"foliage\")\n",
                items.join(",")
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::generate;

    #[test]
    fn leaf_tip_keeps_droop_and_curl_with_flat_base() {
        let rows = [(0.0, 0.1), (0.5, 1.0), (1.0, 0.0)];
        let src = super::leaf_patch(&rows, 0.2, 0.05, 0.3, 0.25, 0.1, 0.0);
        // Midrib base at origin, tip at (curl*len, -droop*len, len); three columns per row keep the triangle count.
        assert!(src.contains("(0.0000,0.0000,0.0000)"), "{src}");
        assert!(src.contains("(0.0200,-0.0500,0.2000)"), "{src}");
        assert_eq!(src.matches('(').count(), 1 + 9, "{src}");
    }

    #[test]
    fn sprig_triangle_counts_match_the_evaluated_templates() {
        for (sp, budget) in [
            (super::Species::Broadleaf, 204),
            (super::Species::Pine, 92),
            (super::Species::Shrub, 128),
        ] {
            let (leaf, sprigs, tris) = super::templates(sp, &mut super::Rng::new(7));
            assert_eq!(tris, budget);
            for sprig in sprigs {
                let scene = crate::modeler::script::eval_script(&format!(
                    "_leaf = {leaf}\nsprig = {sprig}"
                ))
                .unwrap();
                assert_eq!(scene.parts[0].mesh.tris.len(), tris);
            }
        }
    }

    #[test]
    fn trunk_limb_and_collar_share_one_curve_rooted_below_the_fork() {
        let mut p = super::Plant {
            rng: super::Rng::new(1),
            detail: super::Rng::new(2),
            wood: Vec::new(),
            wood_tris: 0,
            sprigs: Vec::new(),
        };
        let limb = [
            [0.0, 1.0, 0.0],
            [0.5, 1.1, 0.0],
            [1.0, 1.1, 0.0],
            [1.5, 1.0, 0.0],
        ];
        p.limb(&limb, 0.15, 0.045, 0.008, 7, 2);
        assert_eq!(p.wood.len(), 2);
        let pts = |i: usize| {
            p.wood[i]
                .split("),(")
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let (wood, collar) = (pts(0), pts(1));
        assert_eq!(
            wood[0], "tube([(0.0000,0.8350,0.0000",
            "root sits inside the trunk"
        );
        assert_eq!(wood[..2], collar[..2], "collar follows the limb curve");
        assert!(
            wood.last().unwrap().starts_with("1.5000,1.0000,0.0000"),
            "tip is unchanged"
        );
        assert!(collar.len() < wood.len());
    }

    #[test]
    fn flat_broad_limb_sags_below_its_chord() {
        for seed in 0..16 {
            let mut p = super::Plant {
                rng: super::Rng::new(seed),
                detail: super::Rng::new(seed + 100),
                wood: Vec::new(),
                wood_tris: 0,
                sprigs: Vec::new(),
            };
            let env = super::Env {
                c: [0.0; 3],
                a: 50.0,
                b: 50.0,
            };
            super::broad_limb(&mut p, &env, [0.0; 3], 0.0, 0.2, 0.05, 0.04);
            let y: Vec<f64> = p.wood[0]
                .split("),(")
                .map(|q| q.split(',').nth(1).unwrap().parse().unwrap())
                .collect();
            assert_eq!(y.len(), 5, "control points set the triangle cost");
            assert!(y[2] < 0.5 * (y[0] + y[4]), "seed {seed}: {y:?}");
        }
    }

    #[test]
    fn pine_bole_is_fuller_than_a_cone_and_never_widens_upward() {
        let g = |i: u32| super::pine_girth(0.18, f64::from(i) / 100.0);
        assert!((g(0) - 0.18).abs() < 1e-9 && (g(100) - 0.012).abs() < 1e-9);
        assert!((0..100).all(|i| g(i + 1) < g(i)));
        assert!(g(50) > 1.1 * (0.18 + 0.012) * 0.5);
    }

    #[test]
    fn pine_foliage_is_separate_clouds_above_a_bare_lower_bole() {
        for seed in 0..20 {
            let mut p = super::Plant {
                rng: super::Rng::new(seed),
                detail: super::Rng::new(seed + 100),
                wood: Vec::new(),
                wood_tris: 0,
                sprigs: Vec::new(),
            };
            super::pine(&mut p);
            let ys = || p.sprigs.iter().map(|s| s.at[1]);
            let (lo, hi) = (ys().fold(f64::MAX, f64::min), ys().fold(f64::MIN, f64::max));
            assert!(lo > 0.8, "seed {seed}: foliage at {lo}");
            // Open sky between clouds: many cells of a height x azimuth grid over the crown hold no shoot.
            let rows = ((hi - lo) / 0.25) as usize + 1;
            let cells: std::collections::HashSet<_> = p
                .sprigs
                .iter()
                .map(|s| {
                    let az = s.at[2].atan2(s.at[0]).rem_euclid(super::TAU);
                    (
                        ((s.at[1] - lo) / 0.25) as usize,
                        (az / super::TAU * 8.0) as usize,
                    )
                })
                .collect();
            let filled = cells.len() as f64 / (rows * 8) as f64;
            assert!(filled < 0.7, "seed {seed}: {filled}");
        }
    }

    #[test]
    fn every_shrub_twig_ends_in_a_sprig() {
        for seed in 0..32 {
            let src = generate(seed, "shrub");
            let bark = src.lines().find(|l| l.starts_with("bark = ")).unwrap();
            // Only side twigs have this root radius; canes are at least 0.0112.
            let twigs: Vec<&str> = bark
                .split("tube([")
                .filter_map(|t| t.split_once("],r=0.0050,"))
                .map(|(path, _)| &path[path.rfind('(').unwrap()..])
                .collect();
            assert!(!twigs.is_empty(), "seed {seed}");
            for tip in twigs {
                assert!(
                    src.contains(&format!("| move{tip}")),
                    "seed {seed}: bare twig at {tip}"
                );
            }
        }
    }

    #[test]
    fn styles_evaluate_within_budget_and_stand_on_the_ground() {
        for (style, max_tris, h_lo, h_hi, max_r) in [
            ("broadleaf", 68_000, 5.8, 7.6, 3.2),
            ("pine", 68_000, 5.8, 7.6, 2.8),
            ("shrub", 4_500, 1.6, 2.1, 0.75),
        ] {
            for seed in [0, 1, 7, 12345, u32::MAX] {
                let src = generate(seed, style);
                assert_eq!(src, generate(seed, style), "deterministic");
                assert!(src.contains("role=\"bark\"") && src.contains("role=\"foliage\""));
                assert!(
                    src.lines()
                        .filter(|l| l.starts_with("bark = "))
                        .all(|l| l.matches("tube(").count() == l.matches("| bark_uv(").count())
                );
                assert!(!src.contains("bark_uv()"), "every tube carries a bark seed");
                assert!(
                    src.lines()
                        .all(|l| l.split_once(" = ").is_some_and(|(id, _)| id
                            .chars()
                            .all(|c| c == '_' || c.is_ascii_alphanumeric())))
                );
                let scene = crate::modeler::script::eval_script(&src)
                    .unwrap_or_else(|e| panic!("{style} {seed}: {e}"));
                let tris: usize = scene.parts.iter().map(|p| p.mesh.tris.len()).sum();
                assert!(tris <= max_tris, "{style} {seed}: {tris} tris");
                let (mut lo, mut hi, mut r) = (f64::MAX, f64::MIN, 0.0f64);
                for p in scene.parts.iter().flat_map(|p| &p.mesh.pos) {
                    lo = lo.min(p.1);
                    hi = hi.max(p.1);
                    r = r.max(p.0.hypot(p.2));
                }
                assert!((-0.1..0.0).contains(&lo), "{style} {seed}: base {lo}");
                assert!((h_lo..h_hi).contains(&hi), "{style} {seed}: top {hi}");
                assert!(r < max_r, "{style} {seed}: radius {r}");
            }
        }
        assert_ne!(generate(1, "pine"), generate(2, "pine"));
    }
}
