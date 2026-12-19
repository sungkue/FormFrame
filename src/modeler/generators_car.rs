//! Procedural compact road car (sedan / hatch / wagon) emitted as FormFrame `.mm` source.
//! Local space: Y up, metres, centred on X/Z, tyres on y = 0, nose toward +Z.

use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Sedan,
    Hatch,
    Wagon,
}

/// Small xorshift32 so a seed always produces the same car without extra dependencies.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng((seed ^ 0x9E37_79B9).wrapping_mul(0x85EB_CA6B) | 1)
    }
    fn unit(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        f64::from(x >> 8) / f64::from(1u32 << 24)
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    fn index(&mut self, len: usize) -> usize {
        ((self.unit() * len as f64) as usize).min(len - 1)
    }
}

#[derive(Clone, Copy)]
enum Mat {
    Paint,
    Glass,
    Trim,
    Gloss,
    Chrome,
    Tire,
    Alloy,
    RimDark,
    Brake,
    Caliper,
    Beam,
    Tail,
    Amber,
    Fog,
    Plate,
}

const MAT_COUNT: usize = 15;

fn n(v: f64) -> String {
    format!("{v:.4}")
}

fn v3(x: f64, y: f64, z: f64) -> String {
    format!("({}, {}, {})", n(x), n(y), n(z))
}

/// Evenly spaced samples over [a, b], both ends included.
fn steps(a: f64, b: f64, step: f64) -> Vec<f64> {
    let k = ((b - a).abs() / step).ceil().max(1.0) as usize;
    (0..=k).map(|i| a + (b - a) * i as f64 / k as f64).collect()
}

/// `right` runs from the top centreline down the +X side to the bottom centreline.
fn mirror_loop(right: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut p = right.to_vec();
    p.extend(
        right[1..right.len() - 1]
            .iter()
            .rev()
            .map(|&(x, y)| (-x, y)),
    );
    p
}

/// Loft along +Z from (x, y) sections; the DSL maps poly (a, b) at height t to (a, -b, t).
fn loft_z(sections: &[(f64, Vec<(f64, f64)>)]) -> String {
    let body: Vec<String> = sections
        .iter()
        .map(|(z, ring)| {
            let pts: Vec<String> = ring
                .iter()
                .map(|&(x, y)| format!("({}, {})", n(x), n(-y)))
                .collect();
            format!("({}, [{}])", n(*z), pts.join(", "))
        })
        .collect();
    format!("loft([{}], axis=\"z\")", body.join(", "))
}

/// Loft along +X from (y, z) sections; the DSL maps poly (a, b) at height t to (t, -a, b).
fn loft_x(sections: &[(f64, Vec<(f64, f64)>)]) -> String {
    let body: Vec<String> = sections
        .iter()
        .map(|(x, ring)| {
            let pts: Vec<String> = ring
                .iter()
                .map(|&(y, z)| format!("({}, {})", n(-y), n(z)))
                .collect();
            format!("({}, [{}])", n(*x), pts.join(", "))
        })
        .collect();
    format!("loft([{}], axis=\"x\")", body.join(", "))
}

fn tube(pts: &[(f64, f64, f64)], r: f64, segs: usize) -> String {
    let p: Vec<String> = pts.iter().map(|&(x, y, z)| v3(x, y, z)).collect();
    format!(
        "tube([{}], r={}, segs={segs}, smooth=1)",
        p.join(", "),
        n(r)
    )
}

fn ellipsoid(sx: f64, sy: f64, sz: f64) -> String {
    format!("sphere(1.0, scale={}, segs=10, rings=6)", v3(sx, sy, sz))
}

/// Greenhouse cross-section at one z: base on the body shoulder, tumblehome sides, crowned top.
#[derive(Clone, Copy)]
struct Gh {
    yb: f64,
    xb: f64,
    yt: f64,
    r: f64,
    cx: f64,
    crown: f64,
    tumble: f64,
}

impl Gh {
    fn xs(&self, y: f64) -> f64 {
        self.xb - (y - self.yb) * self.tumble
    }
    fn top_y(&self, x: f64) -> f64 {
        self.yt + self.crown * (1.0 - (x.abs() / self.cx).min(1.0))
    }
    fn arc(&self, e: f64) -> impl Iterator<Item = (f64, f64)> + '_ {
        (0..=4).map(move |k| {
            let a = PI / 2.0 * (1.0 - k as f64 / 4.0);
            (
                self.cx + (self.r + e) * a.cos(),
                self.yt - self.r + (self.r + e) * a.sin(),
            )
        })
    }
    fn glass_ring(&self) -> Vec<(f64, f64)> {
        let mut p = vec![(0.0, self.yt + self.crown)];
        p.extend(self.arc(0.0));
        p.push((self.xb, self.yb));
        p.push((0.0, self.yb));
        mirror_loop(&p)
    }
    fn roof_ring(&self) -> Vec<(f64, f64)> {
        let e = 0.012;
        let yc = self.yt - self.r - 0.03;
        let mut p = vec![(0.0, self.yt + self.crown + e)];
        p.extend(self.arc(e));
        p.push((self.xs(yc) + e, yc));
        p.push((self.xs(yc) - 0.04, yc));
        p.push((0.0, yc));
        mirror_loop(&p)
    }
    fn pillar_strip(&self) -> Vec<(f64, f64)> {
        let (e, y) = (0.012, self.yt - self.r);
        vec![
            (self.xb + e, self.yb),
            (self.xs(y) + e, y),
            (self.xs(y) - 0.025, y),
            (self.xb - 0.025, self.yb),
        ]
    }
}

struct Car {
    style: Style,
    hl: f64,
    hw: f64,
    zf: f64,
    zr: f64,
    tire_r: f64,
    tire_w: f64,
    rim_r: f64,
    xw: f64,
    arch_r: f64,
    sill: f64,
    belt: f64,
    hood_front: f64,
    z_cowl: f64,
    roof: f64,
    z_rf: f64,
    z_re: f64,
    z_ge: f64,
    tumble: f64,
    nose_d: f64,
    tail_d: f64,
}

impl Car {
    fn new(rng: &mut Rng, style: Style) -> Self {
        let (len, wb, roof, hood) = match style {
            Style::Sedan => (
                rng.range(4.22, 4.40),
                rng.range(2.58, 2.66),
                rng.range(1.42, 1.47),
                rng.range(1.08, 1.18),
            ),
            Style::Hatch => (
                rng.range(3.92, 4.10),
                rng.range(2.50, 2.58),
                rng.range(1.45, 1.50),
                rng.range(0.98, 1.06),
            ),
            Style::Wagon => (
                rng.range(4.25, 4.40),
                rng.range(2.58, 2.66),
                rng.range(1.46, 1.51),
                rng.range(1.06, 1.14),
            ),
        };
        let hl = len / 2.0;
        let hw = rng.range(0.85, 0.88);
        let zf = hl - rng.range(0.80, 0.86);
        let zr = zf - wb;
        let tire_r = rng.range(300.0 / 1000.0, 318.0 / 1000.0);
        let tire_w = rng.range(0.195, 0.215);
        let rim_r = rng.range(0.200, 0.222);
        let arch_r = tire_r + rng.range(0.045, 0.06);
        let z_cowl = hl - hood;
        let z_rf = z_cowl - rng.range(0.80, 0.92);
        let (z_re, z_ge) = match style {
            Style::Sedan => {
                let re = zr + rng.range(0.15, 0.25);
                (re, re - rng.range(0.55, 0.65))
            }
            Style::Hatch => (-hl + rng.range(0.30, 0.36), -hl + 0.05),
            Style::Wagon => (-hl + rng.range(0.16, 0.20), -hl + 0.05),
        };
        Car {
            style,
            hl,
            hw,
            zf,
            zr,
            tire_r,
            tire_w,
            rim_r,
            xw: hw - 0.025 - tire_w / 2.0,
            arch_r,
            sill: rng.range(0.17, 0.20),
            belt: rng.range(0.92, 0.96),
            hood_front: rng.range(0.77, 0.80),
            z_cowl,
            roof,
            z_rf,
            z_re,
            z_ge,
            tumble: rng.range(0.24, 0.30),
            nose_d: rng.range(0.17, 0.22),
            tail_d: rng.range(0.10, 0.14),
        }
    }

    fn end_round(&self, z: f64, reach: f64, amount: f64) -> f64 {
        let t = (1.0 - (self.hl - z.abs()).max(0.0) / reach).max(0.0);
        amount * t * t
    }

    /// Plan-view half width: curved nose and tail instead of square ends.
    fn half_w(&self, z: f64) -> f64 {
        let (f, b) = (self.hl - z, z + self.hl);
        let mut w = self.hw;
        if f < self.nose_d {
            w *= (f / self.nose_d).max(0.0).powf(1.0 / 2.6).max(0.3);
        }
        if b < self.tail_d {
            w *= (b / self.tail_d).max(0.0).powf(1.0 / 3.0).max(0.45);
        }
        w
    }

    fn top(&self, z: f64) -> f64 {
        let y = if z > self.z_cowl {
            let s = (z - self.z_cowl) / (self.hl - self.z_cowl);
            self.belt + (self.hood_front - self.belt) * s.powf(1.6)
        } else {
            self.belt + 0.035 * (self.z_cowl - z) / (self.z_cowl + self.hl)
        };
        y - self.end_round(z, 0.14, 0.06)
    }

    fn bottom_base(&self, z: f64) -> f64 {
        let (fa, ra) = (self.zf + self.arch_r, self.zr - self.arch_r);
        let y = if z > fa {
            self.sill + (0.27 - self.sill) * ((z - fa) / (self.hl - fa)).powf(1.3)
        } else if z < ra {
            self.sill + (0.30 - self.sill) * ((ra - z) / (ra + self.hl)).powf(1.3)
        } else {
            self.sill
        };
        y + self.end_round(z, 0.16, 0.07)
    }

    fn arch_cy(&self) -> f64 {
        self.tire_r + 0.01
    }

    fn bottom(&self, z: f64) -> f64 {
        let mut y = self.bottom_base(z);
        for zw in [self.zf, self.zr] {
            let d = z - zw;
            if d.abs() < self.arch_r {
                y = y.max(self.arch_cy() + (self.arch_r * self.arch_r - d * d).sqrt());
            }
        }
        y
    }

    /// (floor, beltline, half width, shoulder half width, shoulder radius, sill radius)
    fn dims(&self, z: f64) -> (f64, f64, f64, f64, f64, f64) {
        let (y0, y1, w) = (self.bottom(z), self.top(z), self.half_w(z));
        let h = y1 - y0;
        (
            y0,
            y1,
            w,
            w * 0.955,
            0.085f64.min(h * 0.3),
            0.06f64.min(h * 0.2),
        )
    }

    /// Right half of the body section: crowned hood/deck, rounded shoulder, bulged side, tucked sill.
    fn body_half(&self, z: f64) -> Vec<(f64, f64)> {
        let (y0, y1, w, ws, rs, rb) = self.dims(z);
        let crown = 0.03 * w / self.hw;
        let bulge = (y0 + (y1 - y0) * 0.5)
            .max(y0 + rb + 0.01)
            .min(y1 - rs - 0.01);
        let mut p: Vec<(f64, f64)> = (0..4)
            .map(|i| {
                let t = i as f64 / 4.0;
                (t * (ws - rs), y1 + crown * (1.0 - t * t))
            })
            .collect();
        for k in 0..=4 {
            let a = PI / 2.0 * (1.0 - k as f64 / 4.0);
            p.push((ws - rs + rs * a.cos(), y1 - rs + rs * a.sin()));
        }
        p.push(((ws + w) / 2.0, (y1 - rs + bulge) / 2.0));
        p.push((w, bulge));
        let wb = w * 0.975;
        for k in 0..=3 {
            let a = -PI / 2.0 * k as f64 / 3.0;
            p.push((wb - rb + rb * a.cos(), y0 + rb + rb * a.sin()));
        }
        p.push(((wb - rb) * 0.5, y0));
        p.push((0.0, y0));
        p
    }

    /// Outer body half width at height y (0 when y misses the section).
    fn body_x(&self, z: f64, y: f64) -> f64 {
        self.body_half(z)
            .windows(2)
            .filter(|s| s[0].1 > s[1].1 && s[1].1 <= y && y <= s[0].1)
            .map(|s| s[1].0 + (s[0].0 - s[1].0) * (y - s[1].1) / (s[0].1 - s[1].1))
            .fold(0.0, f64::max)
    }

    fn front_z(&self, x: f64, y: f64) -> f64 {
        // body_x is 0 when y misses a section, so x = 0 must still demand a real hit.
        let x = x.max(0.001);
        let (mut lo, mut hi) = (self.zf + self.arch_r + 0.02, self.hl);
        if self.body_x(hi, y) >= x {
            return hi;
        }
        for _ in 0..32 {
            let m = 0.5 * (lo + hi);
            if self.body_x(m, y) >= x {
                lo = m;
            } else {
                hi = m;
            }
        }
        lo
    }

    fn rear_z(&self, x: f64, y: f64) -> f64 {
        let x = x.max(0.001);
        let (mut lo, mut hi) = (-self.hl, self.zr - self.arch_r - 0.02);
        if self.body_x(lo, y) >= x {
            return lo;
        }
        for _ in 0..32 {
            let m = 0.5 * (lo + hi);
            if self.body_x(m, y) >= x {
                hi = m;
            } else {
                lo = m;
            }
        }
        hi
    }

    /// Plan angle (deg) that turns a +Z facing part onto the front surface at (x, y), x > 0.
    fn front_yaw(&self, x: f64, y: f64) -> f64 {
        let d = (self.front_z(x + 0.02, y) - self.front_z(x - 0.02, y)) / 0.04;
        (-d).atan().to_degrees().clamp(0.0, 55.0)
    }

    fn rear_yaw(&self, x: f64, y: f64) -> f64 {
        let d = (self.rear_z(x + 0.02, y) - self.rear_z(x - 0.02, y)) / 0.04;
        d.atan().to_degrees().clamp(0.0, 55.0)
    }

    fn gh_top(&self, z: f64, yb: f64) -> f64 {
        let y = if z >= self.z_rf {
            let s = ((self.z_cowl - z) / (self.z_cowl - self.z_rf)).clamp(0.0, 1.0);
            yb + (self.roof - yb) * (s - 0.12 * s.powi(6)) / 0.88
        } else if z <= self.z_re {
            let s = ((self.z_re - z) / (self.z_re - self.z_ge)).clamp(0.0, 1.0);
            let p = match self.style {
                Style::Sedan => 1.35,
                Style::Hatch => 1.1,
                Style::Wagon => 1.0,
            };
            self.roof - (self.roof - yb) * s.powf(p)
        } else {
            self.roof + 0.015 * (PI * (self.z_rf - z) / (self.z_rf - self.z_re)).sin()
        };
        y.max(yb + 0.012)
    }

    fn gh(&self, z: f64) -> Gh {
        let (_, y1, _, ws, rs, _) = self.dims(z);
        let (yb, xb) = (y1 - 0.02, ws - rs - 0.012);
        let yt = self.gh_top(z, yb);
        let r = 0.075f64.min((yt - yb) * 0.45);
        let cx = xb - (yt - r - yb) * self.tumble - r;
        Gh {
            yb,
            xb,
            yt,
            r,
            cx,
            crown: 0.025 * cx / 0.6,
            tumble: self.tumble,
        }
    }

    fn body_zs(&self) -> Vec<f64> {
        let mut zs = steps(-self.hl, self.hl, 0.15);
        for i in 1..6 {
            let d = 0.22 * (i as f64 / 6.0).powi(2);
            zs.push(self.hl - d);
            zs.push(-self.hl + d);
        }
        for zw in [self.zf, self.zr] {
            for k in 0..=8 {
                zs.push(zw + (self.arch_r - 0.001) * (PI * k as f64 / 8.0).cos());
            }
            zs.push(zw + self.arch_r + 0.004);
            zs.push(zw - self.arch_r - 0.004);
        }
        zs.push(self.z_cowl);
        zs.sort_by(f64::total_cmp);
        zs.dedup_by(|b, a| *b - *a < 0.003);
        zs
    }

    /// Horizontal moulding that follows the nose (front) or tail (rear) plan curve.
    fn fascia_bar(&self, front: bool, half: f64, yc: f64, hh: f64, inset: f64, out: f64) -> String {
        let secs: Vec<(f64, Vec<(f64, f64)>)> = steps(-half, half, 0.12)
            .into_iter()
            .map(|x| {
                let (zs, s) = if front {
                    (self.front_z(x.abs(), yc), 1.0)
                } else {
                    (self.rear_z(x.abs(), yc), -1.0)
                };
                let (zb, zo) = (zs - s * inset, zs + s * out);
                let c = (hh * 0.4).min(0.012);
                (
                    x,
                    vec![
                        (yc + hh, zb),
                        (yc + hh, zo - s * c),
                        (yc + hh - c, zo),
                        (yc - hh + c, zo),
                        (yc - hh, zo - s * c),
                        (yc - hh, zb),
                    ],
                )
            })
            .collect();
        loft_x(&secs)
    }

    fn emit(&self, rng: &mut Rng) -> String {
        let mut parts: [Vec<String>; MAT_COUNT] = Default::default();
        let mut add = |m: Mat, e: String| parts[m as usize].push(e);
        let mut hidden: Vec<String> = Vec::new();
        let lr = |e: &str| [e.to_string(), format!("{e} | scale(-1, 1, 1)")];
        let place = |e: &str, yaw: f64, x: f64, y: f64, z: f64| {
            format!(
                "{e} | rot_y({}) | move({}, {}, {})",
                n(yaw),
                n(x),
                n(y),
                n(z)
            )
        };
        let st = self.style;

        // Body shell, underbody and wheel wells.
        let zs = self.body_zs();
        let body: Vec<_> = zs
            .iter()
            .map(|&z| (z, mirror_loop(&self.body_half(z))))
            .collect();
        add(Mat::Paint, loft_z(&body));
        let wu_in = self.xw - self.tire_w / 2.0 - 0.03;
        let under: Vec<_> = steps(-self.hl + 0.2, self.hl - 0.24, 0.25)
            .into_iter()
            .map(|z| {
                let wu = wu_in.min(self.half_w(z) - 0.06);
                let y0 = self.bottom_base(z) + 0.012;
                let y1 = (self.top(z) - 0.12).max(y0 + 0.1);
                let half = [
                    (0.0, y1),
                    (wu, y1),
                    (wu, y0 + 0.03),
                    (wu - 0.03, y0),
                    (0.0, y0),
                ];
                (z, mirror_loop(&half))
            })
            .collect();
        add(Mat::Trim, loft_z(&under));
        for zw in [self.zf, self.zr] {
            let (xin, xout) = (wu_in - 0.01, self.hw * 0.93);
            let rad = self.arch_r - 0.008;
            let chord = 2.0 * self.arch_r * (PI / 18.0).sin() + 0.012;
            for k in 0..9 {
                let a = PI * (k as f64 + 0.5) / 9.0;
                let e = format!(
                    "box({}, 0.012, {}) | rot_x({}) | move({}, {}, {})",
                    n(xout - xin),
                    n(chord),
                    n(-(a.to_degrees() + 90.0)),
                    n((xin + xout) / 2.0),
                    n(self.arch_cy() + rad * a.sin()),
                    n(zw + rad * a.cos())
                );
                for s in lr(&e) {
                    add(Mat::Trim, s);
                }
            }
            let lip: Vec<_> = (0..=12)
                .map(|k| {
                    let a = PI * k as f64 / 12.0;
                    let (y, z) = (
                        self.arch_cy() + (self.arch_r + 0.006) * a.sin(),
                        zw + (self.arch_r + 0.006) * a.cos(),
                    );
                    (self.body_x(z, y + 0.012) - 0.006, y, z)
                })
                .collect();
            for s in lr(&tube(&lip, 0.014, 6)) {
                add(Mat::Paint, s);
            }
        }

        // Greenhouse: raked glass, roof skin, pillars and window trims.
        let gz = steps(self.z_ge, self.z_cowl, 0.08);
        let glass: Vec<_> = gz.iter().map(|&z| (z, self.gh(z).glass_ring())).collect();
        add(Mat::Glass, loft_z(&glass));
        let roof_back = match st {
            Style::Hatch => 0.07,
            _ => 0.03,
        };
        let rz = steps(self.z_re - roof_back, self.z_rf + 0.05, 0.1);
        let roof: Vec<_> = rz.iter().map(|&z| (z, self.gh(z).roof_ring())).collect();
        add(Mat::Paint, loft_z(&roof));
        let drip: Vec<_> = rz
            .iter()
            .map(|&z| {
                let g = self.gh(z);
                let yc = g.yt - g.r - 0.03;
                (g.xs(yc) + 0.01, yc, z)
            })
            .collect();
        for s in lr(&tube(&drip, 0.006, 5)) {
            add(Mat::Trim, s);
        }
        let zc0 = self.z_re
            + match st {
                Style::Sedan => 0.12,
                Style::Hatch => 0.32,
                Style::Wagon => 0.14,
            };
        let cp: Vec<_> = steps(self.z_ge, zc0, 0.05)
            .into_iter()
            .map(|z| (z, self.gh(z).pillar_strip()))
            .collect();
        for s in lr(&loft_z(&cp)) {
            add(Mat::Paint, s);
        }
        let ap: Vec<_> = steps(self.z_rf + 0.03, self.z_cowl - 0.005, 0.12)
            .into_iter()
            .map(|z| {
                let g = self.gh(z);
                let a = PI / 4.0;
                (
                    g.cx + (g.r + 0.004) * a.cos(),
                    g.yt - g.r + (g.r + 0.004) * a.sin(),
                    z,
                )
            })
            .collect();
        for s in lr(&tube(&ap, 0.026, 8)) {
            add(Mat::Paint, s);
        }
        let mut b_pillars = vec![
            self.z_rf
                - (self.z_rf - self.z_re)
                    * match st {
                        Style::Hatch => 0.5,
                        _ => 0.42,
                    },
        ];
        if st == Style::Wagon {
            b_pillars.push(self.z_re + 0.45);
        }
        let tilt = self.tumble.atan().to_degrees();
        for &zb in &b_pillars {
            let g = self.gh(zb);
            let yc = g.yt - g.r;
            let e = format!(
                "box(0.016, {}, 0.075) | rot_z({}) | move({}, {}, {})",
                n(yc - g.yb),
                n(tilt),
                n(g.xs((g.yb + yc) / 2.0) + 0.004),
                n((g.yb + yc) / 2.0),
                n(zb)
            );
            for s in lr(&e) {
                add(Mat::Gloss, s);
            }
        }
        let belt: Vec<_> = steps(zc0, self.z_cowl - 0.02, 0.2)
            .into_iter()
            .map(|z| {
                let (g, y) = (self.gh(z), self.top(z) + 0.004);
                (g.xs(y) + 0.004, y, z)
            })
            .collect();
        let belt_mat = if rng.unit() < 0.5 {
            Mat::Chrome
        } else {
            Mat::Trim
        };
        for s in lr(&tube(&belt, 0.007, 5)) {
            add(belt_mat, s);
        }
        {
            let g = self.gh(self.z_re + 0.1);
            add(
                Mat::Trim,
                format!(
                    "{} | move({}, {}, {})",
                    ellipsoid(0.035, 0.045, 0.1),
                    n(0.0),
                    n(g.top_y(0.0) + 0.012),
                    n(self.z_re + 0.1)
                ),
            );
        }
        if st == Style::Wagon {
            let rails = steps(self.z_re + 0.05, self.z_rf - 0.05, 0.15);
            let last = rails.len() - 1;
            let pts: Vec<_> = rails
                .into_iter()
                .enumerate()
                .map(|(i, z)| {
                    let g = self.gh(z);
                    let x = g.cx - 0.1;
                    let lift = if i == 0 || i == last { 0.012 } else { 0.05 };
                    (x, g.top_y(x) + lift, z)
                })
                .collect();
            for s in lr(&tube(&pts, 0.012, 6)) {
                add(Mat::Trim, s);
            }
        }

        // Door mirrors, cowl and wipers.
        let zm = self.z_cowl - 0.14;
        let (gm, ym) = (self.gh(zm), self.top(zm));
        let xm = gm.xs(ym + 0.03);
        for (m, e) in [
            (
                Mat::Trim,
                format!(
                    "box(0.13, 0.035, 0.06, 0.01, 1) | move({}, {}, {})",
                    n(xm + 0.045),
                    n(ym + 0.045),
                    n(zm + 0.01)
                ),
            ),
            (
                Mat::Paint,
                format!(
                    "{} | move({}, {}, {})",
                    ellipsoid(0.115, 0.07, 0.06),
                    n(xm + 0.15),
                    n(ym + 0.09),
                    n(zm)
                ),
            ),
            (
                Mat::Chrome,
                format!(
                    "{} | move({}, {}, {})",
                    ellipsoid(0.1, 0.058, 0.012),
                    n(xm + 0.15),
                    n(ym + 0.09),
                    n(zm - 0.05)
                ),
            ),
            (
                Mat::Amber,
                format!(
                    "{} | move({}, {}, {})",
                    ellipsoid(0.05, 0.01, 0.02),
                    n(xm + 0.2),
                    n(ym + 0.03),
                    n(zm + 0.02)
                ),
            ),
        ] {
            for s in lr(&e) {
                add(m, s);
            }
        }
        {
            let zc = self.z_cowl + 0.04;
            let g = self.gh(self.z_cowl);
            add(
                Mat::Trim,
                format!(
                    "box({}, 0.012, 0.08) | move(0.0, {}, {})",
                    n(2.0 * (g.xb - 0.06)),
                    n(self.top(zc) + 0.002),
                    n(zc)
                ),
            );
            let zw = self.z_cowl - (self.z_cowl - self.z_rf) * 0.1;
            let (gw, ga) = (self.gh(zw), self.gh(zw + 0.025));
            let slope = (gw.crown / gw.cx).atan().to_degrees();
            for (xc, len, sgn) in [(-0.3, 0.56, 1.0), (0.24, 0.5, -1.0)] {
                add(
                    Mat::Trim,
                    format!(
                        "box({}, 0.012, 0.018) | rot_z({}) | move({}, {}, {})",
                        n(len),
                        n(sgn * slope),
                        n(xc),
                        n(gw.top_y(xc) + 0.008),
                        n(zw)
                    ),
                );
                add(
                    Mat::Trim,
                    format!(
                        "box({}, 0.008, 0.012) | rot_z({}) | move({}, {}, {})",
                        n(len * 0.85),
                        n(sgn * slope),
                        n(xc + 0.02),
                        n(ga.top_y(xc) + 0.008),
                        n(zw + 0.025)
                    ),
                );
            }
        }

        // Front fascia: headlamps at the spec'd mount, grilles, plate, fog lamps, splitter.
        let (hx, hy) = (0.59, 0.68);
        let (hz, hyaw) = (self.front_z(hx, hy) + 0.012, self.front_yaw(hx, hy));
        let drl = format!(
            "capsule(a={}, b={}, ra=0.006, segs=8)",
            v3(-0.14, 0.03, -0.004),
            v3(0.15, 0.022, -0.01)
        );
        for (m, e) in [
            (
                Mat::Gloss,
                format!("{} | move(0.0, 0.0, -0.057)", ellipsoid(0.2, 0.072, 0.07)),
            ),
            (
                Mat::Chrome,
                format!("{} | move(0.0, 0.0, -0.034)", ellipsoid(0.17, 0.055, 0.05)),
            ),
            (
                Mat::Chrome,
                "torus(0.042, 0.006, segs=16, tube_segs=4, axis=\"z\") | move(0.0, 0.0, 0.004)"
                    .to_string(),
            ),
            (Mat::Beam, ellipsoid(0.038, 0.038, 0.02)),
            (Mat::Beam, drl),
            (
                Mat::Amber,
                format!(
                    "{} | move(0.165, -0.03, -0.012)",
                    ellipsoid(0.035, 0.018, 0.012)
                ),
            ),
        ] {
            for s in lr(&place(&e, hyaw, hx, hy, hz)) {
                add(m, s);
            }
        }
        let yg = (self.bottom_base(self.hl - 0.05) + hy - 0.08) / 2.0;
        add(
            Mat::Gloss,
            self.fascia_bar(true, 0.35, hy - 0.01, 0.032, 0.03, 0.008),
        );
        add(
            Mat::Trim,
            self.fascia_bar(true, 0.36, yg, 0.085, 0.04, 0.012),
        );
        let slat_mat = if rng.unit() < 0.5 {
            Mat::Chrome
        } else {
            Mat::Gloss
        };
        for dy in [-0.05, 0.0, 0.05] {
            add(
                slat_mat,
                self.fascia_bar(true, 0.33, yg + dy, 0.004, 0.0, 0.018),
            );
        }
        let zp = self.front_z(0.0, yg);
        add(
            Mat::Trim,
            format!(
                "box(0.5, 0.1, 0.03) | move(0.0, {}, {})",
                n(yg),
                n(zp + 0.005)
            ),
        );
        add(
            Mat::Plate,
            format!(
                "box(0.52, 0.11, 0.01) | move(0.0, {}, {})",
                n(yg),
                n(zp + 0.02)
            ),
        );
        let ylip = self.bottom_base(self.hl - 0.06) + 0.03;
        add(
            Mat::Trim,
            self.fascia_bar(true, 0.7, ylip, 0.025, 0.03, 0.015),
        );
        let (fx, fy) = (0.6, yg - 0.06);
        let (fz, fyaw) = (self.front_z(fx, fy), self.front_yaw(fx, fy));
        for (m, e) in [
            (Mat::Trim, ellipsoid(0.09, 0.045, 0.04)),
            (
                Mat::Fog,
                "cyl(0.028, 0.012, segs=16, axis=\"z\") | move(0.0, 0.0, 0.04)".to_string(),
            ),
            (
                Mat::Chrome,
                "torus(0.03, 0.004, segs=16, tube_segs=4, axis=\"z\") | move(0.0, 0.0, 0.04)"
                    .to_string(),
            ),
        ] {
            for s in lr(&place(&e, fyaw, fx, fy, fz)) {
                add(m, s);
            }
        }

        // Rear: tail lamps, plate, diffuser, exhaust.
        let (tx, ty, (sx, sy)) = match st {
            Style::Sedan => (0.6, self.top(-self.hl + 0.12) - 0.1, (0.16, 0.05)),
            _ => (0.62, self.top(-self.hl + 0.08) - 0.16, (0.1, 0.11)),
        };
        let (tz, tyaw) = (self.rear_z(tx, ty), -self.rear_yaw(tx, ty));
        for (m, e) in [
            (
                Mat::Tail,
                format!("{} | move(0.0, 0.0, 0.02)", ellipsoid(sx, sy, 0.045)),
            ),
            (
                Mat::Chrome,
                format!(
                    "{} | move({}, {}, -0.022)",
                    ellipsoid(0.045, 0.018, 0.012),
                    n(-0.35 * sx),
                    n(-0.35 * sy)
                ),
            ),
        ] {
            for s in lr(&place(&e, tyaw, tx, ty, tz)) {
                add(m, s);
            }
        }
        let yp = self.bottom_base(-self.hl + 0.05) + 0.16;
        let zp = self.rear_z(0.0, yp);
        add(
            Mat::Trim,
            format!(
                "box(0.5, 0.1, 0.03) | move(0.0, {}, {})",
                n(yp),
                n(zp - 0.005)
            ),
        );
        add(
            Mat::Plate,
            format!(
                "box(0.52, 0.11, 0.01) | move(0.0, {}, {})",
                n(yp),
                n(zp - 0.016)
            ),
        );
        let yd = self.bottom_base(-self.hl + 0.06) + 0.035;
        add(
            Mat::Trim,
            self.fascia_bar(false, 0.72, yd, 0.03, 0.03, 0.015),
        );
        add(
            Mat::Chrome,
            format!(
                "cyl(0.032, 0.22, segs=12, axis=\"z\") | move(-0.42, {}, {})",
                n(self.bottom_base(-self.hl + 0.2) - 0.012),
                n(-self.hl + 0.09)
            ),
        );

        // Side detail: door shut lines, handles, character line, rocker moulding.
        let zb = b_pillars[0];
        let zd = self.zr
            + self.arch_r
                * match st {
                    Style::Hatch => 0.5,
                    _ => 0.3,
                };
        for z in [self.z_cowl - 0.05, zb + 0.01, zd] {
            let (y0, y1) = (self.bottom(z) + 0.015, self.top(z) - 0.005);
            let pts: Vec<_> = steps(y0, y1, 0.12)
                .into_iter()
                .map(|y| (self.body_x(z, y) + 0.0005, y, z))
                .collect();
            for s in lr(&tube(&pts, 0.0025, 4)) {
                add(Mat::Trim, s);
            }
        }
        let handle_mat = if rng.unit() < 0.5 {
            Mat::Chrome
        } else {
            Mat::Paint
        };
        for z in [zb + 0.14, zd + 0.14] {
            let y = self.top(z) - 0.1;
            let e = format!(
                "box(0.018, 0.024, 0.12, 0.008, 1) | move({}, {}, {})",
                n(self.body_x(z, y) + 0.004),
                n(y),
                n(z)
            );
            for s in lr(&e) {
                add(handle_mat, s);
            }
        }
        let yl = self.belt - 0.13;
        let crease: Vec<_> = steps(
            self.zr - self.arch_r * 0.6,
            self.zf + self.arch_r * 0.3,
            0.3,
        )
        .into_iter()
        .map(|z| (self.body_x(z, yl) - 0.002, yl, z))
        .collect();
        for s in lr(&tube(&crease, 0.005, 5)) {
            add(Mat::Paint, s);
        }
        let ys = self.sill + 0.03;
        let rocker: Vec<_> = steps(
            self.zr + self.arch_r + 0.01,
            self.zf - self.arch_r - 0.01,
            0.4,
        )
        .into_iter()
        .map(|z| (self.body_x(z, ys) - 0.008, ys, z))
        .collect();
        for s in lr(&tube(&rocker, 0.025, 6)) {
            add(Mat::Trim, s);
        }

        // Wheels: shaped tyre, alloy with spokes, brake disc and caliper (outboard = +X, mirrored left).
        let (rr, hwt, rt) = (self.rim_r, self.tire_w / 2.0, self.tire_r);
        let prof = [
            (0.0, -0.8 * hwt),
            (rr - 0.01, -0.8 * hwt),
            (rr + 0.04, -hwt),
            (rt - 0.035, -0.97 * hwt),
            (rt - 0.01, -0.85 * hwt),
            (rt, -0.6 * hwt),
            (rt, 0.6 * hwt),
            (rt - 0.01, 0.85 * hwt),
            (rt - 0.035, 0.97 * hwt),
            (rr + 0.04, hwt),
            (rr - 0.01, 0.8 * hwt),
            // Close behind the brake disc. Closing at the outer sidewall hides the alloy.
            (rr - 0.013, -0.76 * hwt),
            (0.0, -0.76 * hwt),
        ];
        let prof: Vec<String> = prof
            .iter()
            .map(|&(r, y)| format!("({}, {})", n(r), n(y)))
            .collect();
        hidden.push(format!(
            "_tire = revolve([{}], segs=20, axis=\"x\")",
            prof.join(", ")
        ));
        let spoke_len = rr - 0.07;
        let spoke = |deg: f64, d: f64| {
            format!(
                "box(0.022, {}, {}) | rot_z(-5) | move(0.032, {}, 0.0) | rot_x({})",
                n(spoke_len),
                n(d),
                n(0.06 + spoke_len / 2.0),
                n(deg)
            )
        };
        let mut alloy = vec![
            format!(
                "ring({}, {}, 0.12, segs=20, axis=\"x\") | move(-0.01, 0.0, 0.0)",
                n(rr),
                n(rr - 0.012)
            ),
            format!(
                "torus({}, 0.01, segs=20, tube_segs=3, axis=\"x\") | move(0.05, 0.0, 0.0)",
                n(rr - 0.004)
            ),
            "cyl(0.07, 0.05, segs=20, axis=\"x\") | move(0.02, 0.0, 0.0)".to_string(),
        ];
        match rng.index(3) {
            0 => alloy.extend((0..5).map(|i| spoke(72.0 * i as f64, 0.05))),
            1 => alloy.extend((0..6).flat_map(|i| {
                let a = 60.0 * i as f64;
                [spoke(a - 7.0, 0.022), spoke(a + 7.0, 0.022)]
            })),
            _ => alloy.extend((0..10).map(|i| spoke(36.0 * i as f64, 0.026))),
        }
        hidden.push(format!("_alloy = merge([{}])", alloy.join(", ")));
        let lugs: Vec<String> = (0..5)
            .map(|i| {
                let a = 2.0 * PI * i as f64 / 5.0;
                format!(
                    "cyl(0.009, 0.014, segs=6, axis=\"x\") | move(0.05, {}, {})",
                    n(0.045 * a.cos()),
                    n(0.045 * a.sin())
                )
            })
            .collect();
        hidden.push(format!("_lugs = merge([{}])", lugs.join(", ")));
        hidden.push(format!(
            "_rimdark = merge([cyl({}, 0.01, segs=20, axis=\"x\") | move(-0.07, 0.0, 0.0), cyl(0.03, 0.01, segs=16, axis=\"x\") | move(0.048, 0.0, 0.0)])",
            n(rr - 0.008)
        ));
        hidden.push(format!(
            "_brake = cyl({}, 0.024, segs=20, axis=\"x\") | move(-0.04, 0.0, 0.0)",
            n(rr - 0.04)
        ));
        let (cphi, crad) = (35f64.to_radians(), rr - 0.05);
        hidden.push(format!(
            "_caliper = box(0.05, 0.11, 0.06, 0.012, 1) | rot_x(55) | move(-0.03, {}, {})",
            n(crad * cphi.cos()),
            n(-crad * cphi.sin())
        ));
        for (m, t) in [
            (Mat::Tire, "_tire"),
            (Mat::Alloy, "_alloy"),
            (Mat::Chrome, "_lugs"),
            (Mat::RimDark, "_rimdark"),
            (Mat::Brake, "_brake"),
            (Mat::Caliper, "_caliper"),
        ] {
            for zw in [self.zf, self.zr] {
                for (sx, mirror) in [(1.0, ""), (-1.0, " | scale(-1, 1, 1)")] {
                    add(
                        m,
                        format!(
                            "{t}{mirror} | move({}, {}, {})",
                            n(sx * self.xw),
                            n(rt),
                            n(zw)
                        ),
                    );
                }
            }
        }

        // Materials: one merged batch per material.
        const PAINTS: [(&str, f64, f64); 7] = [
            ("#1d2b45", 0.45, 0.28),
            ("#a7abb0", 0.6, 0.3),
            ("#e6e6e2", 0.05, 0.32),
            ("#141517", 0.35, 0.25),
            ("#6e0f14", 0.4, 0.27),
            ("#4b5157", 0.55, 0.3),
            ("#2e3d34", 0.4, 0.3),
        ];
        let paint = PAINTS[rng.index(PAINTS.len())];
        let alloy_hex = if rng.unit() < 0.7 {
            "#b4b8bc"
        } else {
            "#4a4d52"
        };
        let caliper_hex = if rng.unit() < 0.7 {
            "#26282b"
        } else {
            "#8a1a16"
        };
        // Last field is the explicit shading role ("" = none): glass, and bare metals only.
        let specs: [(Mat, &str, &str, f64, f64, &str); MAT_COUNT] = [
            (Mat::Paint, "car_body_paint", paint.0, paint.1, paint.2, ""),
            // Dielectric, lifted blue-grey tint so the glass reads as a dim cabin, not a flat black slab.
            (
                Mat::Glass,
                "windscreen_glass",
                "#1a2328",
                0.0,
                0.04,
                "glass",
            ),
            (Mat::Trim, "car_trim_black", "#0c0c0d", 0.0, 0.62, ""),
            (Mat::Gloss, "car_gloss_black", "#060607", 0.1, 0.14, ""),
            (
                Mat::Chrome,
                "car_bright_metal",
                "#c8ccd0",
                1.0,
                0.14,
                "metal",
            ),
            (Mat::Tire, "car_tire_rubber", "#151515", 0.0, 0.86, ""),
            (Mat::Alloy, "car_alloy_wheel", alloy_hex, 0.9, 0.3, "metal"),
            (Mat::RimDark, "car_wheel_shadow", "#1a1b1d", 0.3, 0.55, ""),
            (Mat::Brake, "car_brake_disc", "#5a5c5e", 0.85, 0.45, "metal"),
            (Mat::Caliper, "car_brake_caliper", caliper_hex, 0.2, 0.4, ""),
            (Mat::Beam, "beam_headlamp", "#fff4e0", 0.0, 0.1, ""),
            (Mat::Tail, "car_tail_lamp", "#8a0a0a", 0.1, 0.12, ""),
            (Mat::Amber, "car_indicator_amber", "#ff8a1a", 0.1, 0.15, ""),
            (Mat::Fog, "car_fog_lens", "#d8dde0", 0.2, 0.08, ""),
            (Mat::Plate, "car_plate", "#e6e6e0", 0.0, 0.4, ""),
        ];
        let mut out = hidden.join("\n");
        for (m, name, hex, metal, rough, role) in specs {
            let items = &parts[m as usize];
            if items.is_empty() {
                continue;
            }
            let role = if role.is_empty() {
                String::new()
            } else {
                format!(", role=\"{role}\"")
            };
            out.push_str(&format!(
                "\n{name} = merge([{}]) | mat(\"{name}\", color=\"{hex}\", metallic={}, roughness={}{role})",
                items.join(", "),
                n(metal),
                n(rough)
            ));
        }
        out.push('\n');
        out
    }
}

/// FormFrame `.mm` source for one photoreal compact car; `style` is "sedan", "hatch" or "wagon"
/// (anything else builds a sedan). The seed varies proportions, wheel design and finish.
pub(super) fn generate(seed: u32, style: &str) -> String {
    let style = match style {
        "hatch" => Style::Hatch,
        "wagon" => Style::Wagon,
        _ => Style::Sedan,
    };
    let mut rng = Rng::new(seed);
    let car = Car::new(&mut rng, style);
    car.emit(&mut rng)
}

#[cfg(test)]
mod tests {
    use super::generate;

    #[test]
    fn every_style_evaluates_as_a_grounded_car_within_budget() {
        for style in ["sedan", "hatch", "wagon"] {
            for seed in [0u32, 1, 77, 4_000_000_000] {
                let src = generate(seed, style);
                assert_eq!(src, generate(seed, style), "deterministic");
                let role_of = |name: &str| {
                    let line = src.lines().find(|l| l.starts_with(&format!("{name} = ")));
                    line.and_then(|l| l.split("role=\"").nth(1)?.split('"').next())
                };
                assert_eq!(role_of("windscreen_glass"), Some("glass"));
                assert_eq!(role_of("car_alloy_wheel"), Some("metal"));
                assert_eq!(role_of("car_body_paint"), None);
                for line in src.lines() {
                    let (lhs, _) = line.split_once(" = ").expect("IDENT = expression");
                    assert!(lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                }
                let scene = match crate::modeler::script::eval_script(&src) {
                    Ok(s) => s,
                    Err(e) => panic!("{style} {seed}: {e}"),
                };
                let tris: usize = scene.parts.iter().map(|p| p.mesh.tris.len()).sum();
                assert!(tris < 20_000, "{style} {seed}: {tris} tris");
                let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                for p in scene.parts.iter().flat_map(|p| p.mesh.pos.iter()) {
                    for (i, c) in [p.0, p.1, p.2].into_iter().enumerate() {
                        lo[i] = lo[i].min(c);
                        hi[i] = hi[i].max(c);
                    }
                }
                let len = hi[2] - lo[2];
                assert!((3.85..=4.5).contains(&len), "{style} {seed}: length {len}");
                assert!(lo[1].abs() < 0.01, "{style} {seed}: ground {}", lo[1]);
                assert!((lo[0] + hi[0]).abs() < 0.01 && (lo[2] + hi[2]).abs() < 0.1);
                let names: Vec<&str> = scene.parts.iter().map(|p| p.name.as_str()).collect();
                assert!(names.contains(&"beam_headlamp") && names.contains(&"windscreen_glass"));
            }
        }
        assert_ne!(generate(1, "sedan"), generate(2, "sedan"));
    }
}
