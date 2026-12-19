//! Screen-space inverse warp and aperture effects on premultiplied layer pixels.
#[cfg(test)]
mod tests {
    use super::*;
    fn effect(src: &str) -> R<(Fx, Props)> {
        let mut props = Props::default();
        let names = BTreeMap::from([("control".to_string(), 1)]);
        Ok((
            Fx::parse(&parse(src.as_bytes())?, &names, &mut props)?.unwrap(),
            props,
        ))
    }
    fn dot() -> Surface {
        let mut s = Surface::new([0., 0., 40., 40.], 40, 40);
        s.over(16, 16, [255; 3], 1.);
        s
    }
    #[test]
    fn mesh_displacement_and_inverse_jacobian() -> R<()> {
        let (fx, p) = effect(r#"{"mesh":{"offsets":[[[0.1,0],[0.1,0]],[[0.1,0],[0.1,0]]]}}"#)?;
        let mut s = dot();
        fx.apply(&mut s, None, &p, 0., 40., 40.);
        assert_eq!(s.get(20, 16), [1.; 4]);
        assert_eq!(s.get(16, 16), [0.; 4]);
        assert_eq!(fx.facts(&p, 0., 40.)["mesh"]["det_inverse"], nums([1., 1.]));
        let (fx, p) = effect(r#"{"mesh":{"offsets":[[[0,0],[1.1,0]],[[0,0],[1.1,0]]]}}"#)?;
        assert_eq!(fx.facts(&p, 0., 40.)["mesh"]["cells_det_le_0"], num(1));
        let (fx, p) =
            effect(r#"{"displace":{"layer":"control","amount":[0.1,0],"channels":"alpha"}}"#)?;
        let mut map = dot();
        map.over(20, 16, [255; 3], 1.);
        let mut s = dot();
        fx.apply(&mut s, Some(&map), &p, 0., 40., 40.);
        assert_eq!(s.get(20, 16), [1.; 4]);
        assert_eq!(s.get(16, 16), [0.; 4]);
        assert!(effect(r#"{"mesh":{"offsets":[[[0,0]],[]]}}"#).is_err());
        assert!(effect(r#"{"displace":{"layer":"missing"}}"#).is_err());
        Ok(())
    }
    #[test]
    fn procedural_activity_requires_speed_and_amplitude() -> R<()> {
        for (src, expected) in [
            (r#"{"wave":{"speed":1}}"#, true),
            (r#"{"ripple":{"speed":-2}}"#, true),
            (r#"{"displace":{"speed":1}}"#, true),
            (r#"{"wave":{"speed":0}}"#, false),
            (r#"{"ripple":{"speed":3,"amount":0}}"#, false),
            (r#"{"displace":{"speed":1,"amount":[0,0]}}"#, false),
            (r#"{"displace":{"layer":"control"}}"#, false),
        ] {
            assert_eq!(effect(src)?.0.time_varying(), expected, "{src}");
        }
        Ok(())
    }
    #[test]
    fn optical_spread_and_time_dependent_sampling() -> R<()> {
        let (fx, p) = effect(
            r#"{"bokeh":{"radius":0.06,"blades":6,"samples":33},"bloom":{"radius":0.08},"streak":{"length":0.2}}"#,
        )?;
        let mut s = dot();
        fx.apply(&mut s, None, &p, 0., 40., 40.);
        assert!(s.get(16, 16)[3] < 1. && s.get(22, 16)[3] > 0.);
        s.each(|_, _, px| assert!(px.iter().all(|x| (0.0..=1.).contains(x))));
        let (fx, p) = effect(
            r#"{"wave":{"frequency":0,"speed":1,"amount":[0.1,0]},"displace":{"amount":[0.001,0.001],"frequency":8,"seed":73},"twirl":3,"lens":{"chromatic":0.001,"k1":0.01}}"#,
        )?;
        let mut a = dot();
        let mut b = dot();
        fx.apply(&mut a, None, &p, 0., 40., 40.);
        fx.apply(&mut b, None, &p, 0.25, 40., 40.);
        assert!(a.get(16, 16)[3] > 0.5 && b.get(12, 16)[3] > 0.5);
        Ok(())
    }
}
use super::*;
use std::f64::consts::{PI, TAU};

type Point = [f64; 2];
fn pair(j: &J, default: Point, limit: f64) -> R<Point> {
    if *j == J::Null {
        return Ok(default);
    }
    let p = j.numbers::<2>()?;
    if p.iter().any(|x| x.abs() > limit) {
        return fail("fx vector exceeds range");
    }
    Ok(p)
}
fn mix(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn length([a, b]: Point) -> f64 {
    (a * a + b * b).sqrt()
}
struct Mesh {
    w: usize,
    h: usize,
    from: Vec<Point>,
    to: Vec<Point>,
}
impl Mesh {
    fn read(j: &J, p: &mut Props) -> R<Self> {
        check(j, "offsets to progress")?;
        let rows = j["offsets"].items()?;
        let h = rows.len();
        let w = rows
            .first()
            .ok_or("fx.mesh.offsets is empty")?
            .items()?
            .len();
        if !(2..=32).contains(&h) || !(2..=32).contains(&w) {
            return fail("fx.mesh requires 2..32 rows and columns");
        }
        let points = |rows: &[J]| -> R<Vec<Point>> {
            if rows.len() != h {
                return fail("fx.mesh grid heights differ");
            }
            let mut out = Vec::with_capacity(w * h);
            for row in rows {
                if row.items()?.len() != w {
                    return fail("fx.mesh grid widths differ");
                }
                for v in row.items()? {
                    if *v == J::Null {
                        return fail("fx.mesh needs [x,y] per point");
                    }
                    out.push(pair(v, [0.; 2], 2.)?);
                }
            }
            Ok(out)
        };
        let from = points(rows)?;
        let to = if j["to"] == J::Null {
            if j["progress"] != J::Null {
                return fail("fx.mesh.progress needs to");
            }
            vec![]
        } else {
            p.put("fx.mesh.progress", &j["progress"])?;
            points(j["to"].items()?)?
        };
        Ok(Self { w, h, from, to })
    }
    fn at(&self, u: f64) -> Vec<Point> {
        if self.to.is_empty() {
            return self.from.clone();
        }
        self.from
            .iter()
            .zip(&self.to)
            .map(|(&a, &b)| mix(a, b, u))
            .collect()
    }
    fn lookup(&self, pts: &[Point], [x, y]: Point) -> Point {
        let u = (x * 0.5 + 0.5).clamp(0., 1.) * (self.w - 1) as f64;
        let v = (y * 0.5 + 0.5).clamp(0., 1.) * (self.h - 1) as f64;
        let col = (u as usize).min(self.w - 2);
        let row = (v as usize).min(self.h - 2);
        let i = row * self.w + col;
        let u = u - col as f64;
        mix(
            mix(pts[i], pts[i + 1], u),
            mix(pts[i + self.w], pts[i + self.w + 1], u),
            v - row as f64,
        )
    }
    fn facts(&self, pts: &[Point], radius: f64, weight: f64) -> J {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut folds = 0;
        let sx = weight * (self.w - 1) as f64 / (2. * radius);
        let sy = weight * (self.h - 1) as f64 / (2. * radius);
        for y in 0..self.h - 1 {
            for x in 0..self.w - 1 {
                let i = y * self.w + x;
                let mut fold = false;
                // A bilinear cell's Jacobian determinant is affine, so extrema occur at corners.
                for left in [i, i + self.w] {
                    for top in [i, i + 1] {
                        let a = pts[left];
                        let b = pts[left + 1];
                        let c = pts[top];
                        let d = pts[top + self.w];
                        let det = (1. - sx * (b[0] - a[0])) * (1. - sy * (d[1] - c[1]))
                            - sx * sy * (b[1] - a[1]) * (d[0] - c[0]);
                        lo = lo.min(det);
                        hi = hi.max(det);
                        fold |= det <= 0.;
                    }
                }
                folds += usize::from(fold);
            }
        }
        obj([
            ("rows", num(self.h)),
            ("cols", num(self.w)),
            ("det_inverse", nums([lo, hi])),
            ("cells_det_le_0", num(folds)),
        ])
    }
}

#[derive(Default)]
struct Wave {
    amount: Point,
    frequency: f64,
    speed: f64,
    phase: f64,
}
impl Wave {
    fn phase(&self, t: f64) -> f64 {
        self.phase - self.speed * t
    }
    fn parse(j: &J, radial: bool) -> R<Self> {
        if *j == J::Null {
            return Ok(Self::default());
        }
        check(j, "amount frequency speed phase")?;
        let amount = if radial {
            [bounded(&j["amount"], 0.01, -2., 2.)?, 0.]
        } else {
            pair(&j["amount"], [0.01, 0.], 2.)?
        };
        Ok(Self {
            amount,
            frequency: bounded(&j["frequency"], 4., 0., 4096.)?,
            speed: bounded(&j["speed"], 0., -4096., 4096.)?,
            phase: bounded(&j["phase"], 0., -1e6, 1e6)?,
        })
    }
}
struct Displace {
    amount: Point,
    frequency: f64,
    speed: f64,
    seed: u32,
    channels: String,
}
impl Displace {
    fn sample(&self, x: i32, y: i32, h: f64, t: f64, map: Option<&Surface>) -> Point {
        let [u, v] = if self.channels == "noise" {
            let freq = self.frequency / h;
            let a = (x as f64 + 0.5) * freq;
            let b = (y as f64 + 0.5) * freq;
            let z = t * self.speed;
            [
                noise(a + z, b + z * 0.37, self.seed),
                noise(a - z * 0.41, b + z, self.seed ^ 0x51633e2d),
            ]
        } else if let Some(m) = map {
            let [r, g, b, a] = m.get(x, y).map(f64::from);
            match self.channels.as_str() {
                "rg" => [2. * r - a, 2. * g - a],
                "luma" => [2. * (0.2126 * r + 0.7152 * g + 0.0722 * b) - a; 2],
                _ => [a; 2],
            }
        } else {
            [0.; 2]
        };
        [u * self.amount[0], v * self.amount[1]]
    }
}
fn noise(x: f64, y: f64, seed: u32) -> f64 {
    let at = |i: u32, j: u32| {
        let mut n = i.wrapping_mul(0x68bc21eb) ^ j.wrapping_mul(0x02e5be93) ^ seed;
        n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
        n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
        (n ^ (n >> 16)) as f64 * (2. / u32::MAX as f64) - 1.
    };
    let i = x.floor() as i64 as u32;
    let j = y.floor() as i64 as u32;
    let smooth = |a: f64| a * a * (3. - 2. * a);
    let u = smooth(x - x.floor());
    let v = smooth(y - y.floor());
    let row = |j| at(i, j) * (1. - u) + at(i.wrapping_add(1), j) * u;
    row(j) * (1. - v) + row(j.wrapping_add(1)) * v
}

struct Light {
    radius: f64,
    angle: Option<f64>,
    threshold: f32,
    tint: [f32; 3],
}
impl Light {
    fn parse(j: &J, streak: bool, props: &mut Props) -> R<Self> {
        let (key, size, fields) = if streak {
            (
                "fx.streak.strength",
                "length",
                "length angle threshold strength tint",
            )
        } else {
            (
                "fx.bloom.strength",
                "radius",
                "radius threshold strength tint",
            )
        };
        check(j, fields)?;
        props.put(key, &j["strength"])?;
        let angle = if streak {
            Some(bounded(&j["angle"], 0., -1e6, 1e6)?.to_radians())
        } else {
            None
        };
        Ok(Self {
            radius: bounded(&j[size], if streak { 0.08 } else { 0.016 }, 0., 1.)?,
            angle,
            threshold: bounded(&j["threshold"], 0.65, 0., 0.999999)? as f32,
            tint: rgb(&j["tint"], [255; 3], key)?.map(|v| v as f32 / 255.),
        })
    }
    fn apply(&self, s: &mut Surface, h: f64, strength: f64) {
        if strength <= 0. || self.radius == 0. {
            return;
        }
        let mut bright = s.copy();
        bright.each(|_, _, p| {
            let k = ((0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] - self.threshold * p[3])
                / (1. - self.threshold))
                .clamp(0., p[3].max(0.));
            let gain = k / p[3].max(1e-9);
            *p = p.map(|c| c * gain);
        });
        let r = self.radius * h;
        let mut taps = vec![];
        if let Some(a) = self.angle {
            let n = (r.ceil() as i32).clamp(1, 24);
            let (dy, dx) = a.sin_cos();
            let mut sum = 0.;
            for k in -n..=n {
                let u = k as f64 / n as f64;
                let weight = (-3. * u.abs()).exp() as f32;
                taps.push((u * dx * r, u * dy * r, weight));
                sum += weight;
            }
            for t in &mut taps {
                t.2 /= sum;
            }
        } else {
            let r = r.ceil() as usize;
            for a in [r / 3, (r + 1) / 3, r.div_ceil(3)] {
                bright.blur(a);
            }
        }
        s.each(|x, y, p| {
            let q = if taps.is_empty() {
                bright.get(x, y)
            } else {
                let mut q = [0.; 4];
                for &(dx, dy, w) in &taps {
                    let v = bright.sample(x as f64 + dx, y as f64 + dy);
                    for c in 0..4 {
                        q[c] += v[c] * w;
                    }
                }
                q
            };
            let a = (q[3] * strength as f32).min(1.);
            p[3] += a * (1. - p[3]);
            for c in 0..3 {
                p[c] += (q[c] * self.tint[c] * strength as f32).min(a) * (1. - p[c]);
            }
        });
    }
}

struct Aperture {
    radius: f64,
    taps: Vec<Point>,
}
impl Aperture {
    fn parse(j: &J) -> R<Self> {
        check(j, "radius blades samples")?;
        let radius = bounded(&j["radius"], 0.008, 0., 0.5)?;
        let blades = j["blades"].opt_u(0)?;
        let n = j["samples"].opt_u(25)?;
        if blades != 0 && !(3..=16).contains(&blades) || !(5..=128).contains(&n) {
            return fail("fx.bokeh requires 0 or 3..16 blades, 5..128 samples");
        }
        let mut taps = vec![];
        for i in 0..n {
            let t = i as f64 * PI * (3. - 5f64.sqrt());
            let mut r = (i as f64 / (n - 1) as f64).sqrt();
            if blades != 0 {
                let half = PI / blades as f64;
                r *= half.cos() / (t.rem_euclid(2. * half) - half).cos();
            }
            let (s, c) = t.sin_cos();
            taps.push([r * c, r * s]);
        }
        Ok(Self { radius, taps })
    }
    fn apply(&self, s: &mut Surface, h: f64, weight: f64) {
        let r = self.radius * h * weight;
        if r == 0. {
            return;
        }
        let source = s.copy();
        s.each(|x, y, p| {
            let mut sum = [0.; 4];
            for &[u, v] in &self.taps {
                let q = source.sample(x as f64 + u * r, y as f64 + v * r);
                for c in 0..4 {
                    sum[c] += q[c];
                }
            }
            *p = sum.map(|v| v / self.taps.len() as f32);
        });
    }
}

pub(super) struct Fx {
    pub(super) map: Option<usize>,
    center: Point,
    radius: f64,
    mesh: Option<Mesh>,
    displace: Option<Displace>,
    wave: Wave,
    ripple: Wave,
    tangential: Point,
    warp: bool,
    bloom: Option<Light>,
    streak: Option<Light>,
    bokeh: Option<Aperture>,
}
struct Params {
    weight: f64,
    mesh: Vec<Point>,
    twirl: f64,
    k1: f64,
    k2: f64,
    ca: f64,
    bloom: f64,
    streak: f64,
}
impl Fx {
    pub(super) fn time_varying(&self) -> bool {
        [&self.wave, &self.ripple]
            .iter()
            .any(|w| w.speed != 0. && w.amount != [0.; 2])
            || self
                .displace
                .as_ref()
                .is_some_and(|d| self.map.is_none() && d.speed != 0. && d.amount != [0.; 2])
    }

    pub(super) fn parse(j: &J, names: &BTreeMap<String, usize>, p: &mut Props) -> R<Option<Self>> {
        if *j == J::Null {
            return Ok(None);
        }
        check(
            j,
            "center radius mix mesh displace wave twirl ripple lens bloom streak bokeh",
        )?;
        let lens = &j["lens"];
        if *lens != J::Null {
            check(lens, "k1 k2 tangential chromatic")?;
        }
        for (key, v) in [
            ("fx.mix", &j["mix"]),
            ("fx.twirl", &j["twirl"]),
            ("fx.lens.k1", &lens["k1"]),
            ("fx.lens.k2", &lens["k2"]),
            ("fx.lens.chromatic", &lens["chromatic"]),
        ] {
            p.put(key, v)?;
        }
        let mut map = None;
        let d = &j["displace"];
        let displace = if *d == J::Null {
            None
        } else {
            let channels = if d["layer"] != J::Null {
                check(d, "amount layer channels")?;
                let name = d["layer"].s()?;
                map =
                    Some(*names.get(name).ok_or_else(|| {
                        format!("fx.displace.layer: no earlier sibling '{name}'")
                    })?);
                choice(&d["channels"], "rg luma alpha")?
            } else {
                check(d, "amount frequency speed seed")?;
                "noise".into()
            };
            Some(Displace {
                amount: pair(&d["amount"], [0.01; 2], 2.)?,
                frequency: bounded(&d["frequency"], 8., 0., 4096.)?,
                speed: bounded(&d["speed"], 0., -4096., 4096.)?,
                seed: d["seed"].opt_u(0)? as u32,
                channels,
            })
        };
        let warp = ["mesh", "displace", "wave", "ripple", "twirl", "lens"]
            .iter()
            .any(|&k| j[k] != J::Null);
        if !warp
            && ["bloom", "streak", "bokeh"]
                .iter()
                .all(|&k| j[k] == J::Null)
        {
            return fail("fx needs a distortion or optical effect");
        }
        Ok(Some(Self {
            map,
            warp,
            displace,
            center: pair(&j["center"], [0.5; 2], 10.)?,
            radius: bounded(&j["radius"], 0.5, 1e-6, 10.)?,
            mesh: (j["mesh"] != J::Null)
                .then(|| Mesh::read(&j["mesh"], p))
                .transpose()?,
            wave: Wave::parse(&j["wave"], false)?,
            ripple: Wave::parse(&j["ripple"], true)?,
            tangential: pair(&lens["tangential"], [0.; 2], 2.)?,
            bloom: (j["bloom"] != J::Null)
                .then(|| Light::parse(&j["bloom"], false, p))
                .transpose()?,
            streak: (j["streak"] != J::Null)
                .then(|| Light::parse(&j["streak"], true, p))
                .transpose()?,
            bokeh: (j["bokeh"] != J::Null)
                .then(|| Aperture::parse(&j["bokeh"]))
                .transpose()?,
        }))
    }
    fn params(&self, p: &Props, t: f64) -> Params {
        let weight = p.v("fx.mix", t, 1.).clamp(0., 1.);
        Params {
            weight,
            mesh: self.mesh.as_ref().map_or_else(Vec::new, |m| {
                m.at(p.v("fx.mesh.progress", t, 0.).clamp(0., 1.))
            }),
            twirl: p.v("fx.twirl", t, 0.).to_radians(),
            k1: p.v("fx.lens.k1", t, 0.),
            k2: p.v("fx.lens.k2", t, 0.),
            ca: p.v("fx.lens.chromatic", t, 0.),
            bloom: p.v("fx.bloom.strength", t, 0.6).clamp(0., 16.) * weight,
            streak: p.v("fx.streak.strength", t, 0.6).clamp(0., 16.) * weight,
        }
    }
    fn margin(&self, q: &Params, h: f64) -> f64 {
        if q.weight == 0. {
            return 0.;
        }
        let lens = self.radius * (q.k1.abs() + q.k2.abs() + 3. * length(self.tangential));
        // A chord is at most the arc length or the diameter. max u*(1-u)^2 = 4/27.
        let turn = self.radius * (q.twirl.abs() * q.weight * 4. / 27.).min(2.);
        let mesh = q.mesh.iter().copied().map(length).fold(0., f64::max);
        let displacement = self.displace.as_ref().map_or(0., |d| length(d.amount));
        let warp = lens
            + mesh
            + displacement
            + length(self.wave.amount)
            + self.ripple.amount[0].abs()
            + q.ca.abs();
        let aperture = self.bokeh.as_ref().map_or(0., |x| x.radius);
        let radiance = |fx: &Option<Light>, level| {
            fx.as_ref()
                .filter(|_| level > 0.)
                .map_or(0., |l| (l.radius * h).ceil())
        };
        ((warp * q.weight + turn) * h).ceil()
            + (aperture * q.weight * h).ceil()
            + radiance(&self.bloom, q.bloom)
            + radiance(&self.streak, q.streak)
    }
    pub(super) fn bounds(&self, b: Rect, p: &Props, t: f64, h: f64) -> Rect {
        pad(b, self.margin(&self.params(p, t), h))
    }
    pub(super) fn facts(&self, p: &Props, t: f64, h: f64) -> J {
        let q = self.params(p, t);
        let mut facts = obj([
            ("mix", J::Num(q.weight)),
            ("pad_bound_px", J::Num(self.margin(&q, h))),
        ]);
        if self.warp {
            facts["center"] = nums(self.center);
            facts["radius_px"] = J::Num(self.radius * h);
            if q.twirl != 0. {
                facts["twirl_deg"] = J::Num(q.twirl.to_degrees() * q.weight);
            }
            if q.k1 != 0. || q.k2 != 0. || q.ca != 0. || self.tangential != [0.; 2] {
                facts["lens_k1_k2_p1_p2"] = nums(
                    [q.k1, q.k2, self.tangential[0], self.tangential[1]].map(|v| v * q.weight),
                );
                facts["rb_split_bound_px"] = J::Num(2. * q.ca.abs() * h * q.weight);
            }
            if let Some(mesh) = &self.mesh {
                facts["mesh"] = mesh.facts(&q.mesh, self.radius, q.weight);
                facts["mesh"]["max_shift_px"] =
                    J::Num(q.mesh.iter().copied().map(length).fold(0., f64::max) * q.weight * h);
            }
            if let Some(d) = &self.displace {
                facts["displace_channels"] = st(&d.channels);
                facts["displace_range_px"] = nums(d.amount.map(|a| a.abs() * q.weight * h));
                if self.map.is_none() {
                    facts["noise_phase"] = J::Num(d.speed * t);
                }
            }
            for (k, w) in [("wave", &self.wave), ("ripple", &self.ripple)] {
                if w.amount != [0.; 2] {
                    let value = if k == "ripple" {
                        ("amplitude_radial_px", J::Num(w.amount[0] * q.weight * h))
                    } else {
                        ("amplitude_xy_px", nums(w.amount.map(|a| a * q.weight * h)))
                    };
                    facts[k] = obj([("phase_cycles", J::Num(w.phase(t))), value])
                }
            }
        }
        if let Some(b) = &self.bokeh {
            facts["aperture_radius_px"] = J::Num(b.radius * q.weight * h);
            facts["aperture_samples"] = num(b.taps.len());
        }
        for (name, fx, gain) in [
            ("bloom", &self.bloom, q.bloom),
            ("streak", &self.streak, q.streak),
        ] {
            if let Some(fx) = fx {
                facts[name] = obj([
                    ("reach_px", J::Num(fx.radius * h)),
                    ("strength", J::Num(gain)),
                    ("threshold", J::Num(fx.threshold as f64)),
                ]);
            }
        }
        facts
    }
    pub(super) fn apply(
        &self,
        s: &mut Surface,
        map: Option<&Surface>,
        p: &Props,
        t: f64,
        w: f64,
        h: f64,
    ) {
        let q = self.params(p, t);
        if q.weight == 0. {
            return;
        }
        if self.warp {
            let src = s.copy();
            let cx = self.center[0] * w - 0.5;
            let cy = self.center[1] * h - 0.5;
            let radius = h * self.radius;
            let wave = self.wave.phase(t);
            let ripple = self.ripple.phase(t);
            let [p1, p2] = self.tangential;
            s.each(|x, y, out| {
                let dx = x as f64 - cx;
                let dy = y as f64 - cy;
                let r = length([dx, dy]);
                let u = dx / r.max(radius);
                let v = dy / r.max(radius);
                let r2 = u * u + v * v;
                let radial = r2 * (q.k1 + r2 * q.k2);
                let mut ox = radius * (u * radial + 2. * p1 * u * v + p2 * (r2 + 2. * u * u));
                let mut oy = radius * (v * radial + 2. * p2 * u * v + p1 * (r2 + 2. * v * v));
                if let Some(mesh) = &self.mesh {
                    let [a, b] = mesh.lookup(&q.mesh, [dx / radius, dy / radius]);
                    ox -= a * h;
                    oy -= b * h;
                }
                if let Some(d) = &self.displace {
                    let [a, b] = d.sample(x, y, h, t, map);
                    ox -= a * h;
                    oy -= b * h;
                }
                if self.wave.amount[0] != 0. {
                    ox -= h
                        * self.wave.amount[0]
                        * (TAU * (dy / h * self.wave.frequency + wave)).sin();
                }
                if self.wave.amount[1] != 0. {
                    oy -= h
                        * self.wave.amount[1]
                        * (TAU * (dx / h * self.wave.frequency + wave)).sin();
                }
                if self.ripple.amount[0] != 0. && r > 0. {
                    let f = h
                        * self.ripple.amount[0]
                        * (TAU * (r / h * self.ripple.frequency + ripple)).sin()
                        / r;
                    ox -= dx * f;
                    oy -= dy * f;
                }
                let mut sx = x as f64 + ox * q.weight;
                let mut sy = y as f64 + oy * q.weight;
                if q.twirl != 0. && r < radius {
                    let (sin, cos) = (-q.twirl * q.weight * (1. - r / radius).powi(2)).sin_cos();
                    sx += dx * (cos - 1.) - dy * sin;
                    sy += dx * sin + dy * (cos - 1.);
                }
                let mut sample = src.sample(sx, sy);
                if q.ca != 0. {
                    let d = q.ca * h * q.weight * r2;
                    let red = src.sample(sx - d * u, sy - d * v);
                    let blue = src.sample(sx + d * u, sy + d * v);
                    sample[0] = red[0];
                    sample[2] = blue[2];
                    sample[3] = sample[3].max(red[3]).max(blue[3]);
                }
                *out = sample;
            });
        }
        if let Some(b) = &self.bokeh {
            b.apply(s, h, q.weight);
        }
        if let Some(b) = &self.bloom {
            b.apply(s, h, q.bloom);
        }
        if let Some(b) = &self.streak {
            b.apply(s, h, q.streak);
        }
    }
}
