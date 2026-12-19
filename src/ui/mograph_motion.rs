use super::*;

#[derive(Clone)]
pub(super) struct Curve(J);
impl Curve {
    pub(super) fn parse(j: &J) -> R<Self> {
        match j.s() {
            Ok(
                "expo_out" | "expo_in_out" | "back_out" | "anticipate" | "bounce_out"
                | "smoothstep" | "ease" | "smootherstep" | "spline",
            ) => {}
            _ if j["spring"] != J::Null => {
                check(j, "spring")?;
                let s = &j["spring"];
                check(s, "freq_hz damping_ratio")?;
                if !(0.01..=200.).contains(&s["freq_hz"].f()?)
                    || !(0.0..=100.).contains(&s["damping_ratio"].f()?)
                {
                    return fail("spring needs freq_hz 0.01..200 and damping_ratio 0..100");
                }
            }
            _ => {
                crate::timeline::ease_open(j, 0.5)?;
                if j.items()
                    .is_ok_and(|a| a.iter().any(|x| x.f().unwrap_or(0.).abs() > 100.))
                {
                    return fail("Bezier y handles must be in -100..100");
                }
            }
        }
        Ok(Self(j.clone()))
    }
    pub(super) fn at(&self, u: f64, duration: f64) -> f64 {
        if u <= 0. || u >= 1. {
            return u.clamp(0., 1.);
        }
        self.open(u, duration)
    }
    fn open(&self, u: f64, duration: f64) -> f64 {
        let back = |v: f64| v * v * (2.70158 * v - 1.70158);
        match self.0.s() {
            Ok("smootherstep" | "spline") => smoother(u),
            Ok("back_out") => 1. - back(1. - u),
            Ok("anticipate") => back(u),
            Ok("smoothstep" | "ease") => crate::timeline::smoothstep(u),
            Ok("expo_out") => 1. - (-10. * u).exp2(),
            Ok("expo_in_out") => {
                if u < 0.5 {
                    (20. * u - 10.).exp2() / 2.
                } else {
                    1. - (10. - 20. * u).exp2() / 2.
                }
            }
            Ok("bounce_out") => {
                let (p, k) = if u < 1. / 2.75 {
                    (0., 0.)
                } else if u < 2. / 2.75 {
                    (1.5, 0.75)
                } else if u < 2.5 / 2.75 {
                    (2.25, 0.9375)
                } else {
                    (2.625, 0.984375)
                };
                7.5625 * (u - p / 2.75).powi(2) + k
            }
            _ if self.0["spring"] != J::Null => {
                let s = &self.0["spring"];
                let x = std::f64::consts::TAU * s["freq_hz"].f().unwrap() * duration * u;
                let z = s["damping_ratio"].f().unwrap();
                let q = (1. - z * z).abs().sqrt();
                1. - if q < 1e-7 {
                    (1. + x) * (-x).exp()
                } else if z < 1. {
                    (-z * x).exp() * ((q * x).cos() + z / q * (q * x).sin())
                } else {
                    ((z + q) * ((q - z) * x).exp() - (z - q) * (-(q + z) * x).exp()) / (2. * q)
                }
            }
            _ => crate::timeline::ease_open(&self.0, u).unwrap(),
        }
    }
}

fn smoother(u: f64) -> f64 {
    u.powi(3) * (10. + u * (-15. + 6. * u))
}

struct Key {
    velocity: Option<[f64; 3]>,
    acceleration: Option<[f64; 3]>,
    t: f64,
    v: [f64; 3],
    curve: Curve,
}
pub(super) struct Track {
    keys: Vec<Key>,
    n: usize,
    max: Option<f64>,
    cycle: Option<bool>,
    inertia: Vec<(f64, f64)>,
}
impl Track {
    fn parse(j: &J, n: usize, max: Option<f64>, scale: bool) -> R<Self> {
        let value = |v: &J| -> R<[f64; 3]> {
            let result = match n {
                1 => [v.f()?, 0., 0.],
                2 if scale && v.f().is_ok() => [v.f()?, v.f()?, 0.],
                2 => {
                    let [x, y] = v.numbers()?;
                    [x, y, 0.]
                }
                _ => crate::color::parse(v, crate::color::Space::Srgb8, "color")?,
            };
            if result.iter().any(|x| x.abs() > 1e7) {
                return fail("track magnitude exceeds 1e7");
            }
            Ok(result)
        };
        let mut keys: Vec<Key> = vec![];
        let mut cycle = None;
        let mut inertia = vec![];
        if j["keys"] != J::Null {
            check(j, "keys loop inertia")?;
            if j["inertia"] != J::Null {
                let q = &j["inertia"];
                check(q, "delay_s amount decay echoes")?;
                let delay = bounded(&q["delay_s"], 0.08, 0.0001, 20.)?;
                let mut gain = bounded(&q["amount"], 0.35, -4., 4.)?;
                let decay = bounded(&q["decay"], 0.5, 0., 1.)?;
                let count = q["echoes"].opt_u(3)?;
                if !(1..=16).contains(&count) {
                    return fail("inertia.echoes must be 1..16");
                }
                for i in 1..=count {
                    if gain != 0. {
                        inertia.push((i as f64 * delay, gain))
                    }
                    gain *= -decay
                }
            }
            cycle = match j["loop"].s() {
                Ok("repeat") => Some(false),
                Ok("pingpong") => Some(true),
                _ if j["loop"] == J::Null => None,
                _ => return fail("loop expects repeat or pingpong"),
            };
            let input = j["keys"].items()?;
            if input.len().saturating_mul(size_of::<Key>()) > crate::system::mem_budget_bytes() {
                return fail("animation keys exceed the working memory budget");
            }
            for (i, k) in input.iter().enumerate() {
                check(k, "t v curve velocity acceleration")?;
                let derivative = |j: &J| -> R<Option<[f64; 3]>> {
                    if *j == J::Null {
                        return Ok(None);
                    }
                    let d = if n == 3 { j.numbers()? } else { value(j)? };
                    if d.iter().any(|x| x.abs() > 1e7) {
                        return fail("spline derivative magnitude exceeds 1e7");
                    }
                    Ok(Some(d))
                };
                let t = k["t"].f()?;
                if !(0.0..=1e7).contains(&t) || keys.last().is_some_and(|p| p.t >= t) {
                    return fail(&format!(
                        "keys.{i}.t: expected strictly increasing seconds in 0..1e7"
                    ));
                }
                keys.push(Key {
                    t,
                    v: value(&k["v"])?,
                    velocity: derivative(&k["velocity"])?,
                    acceleration: derivative(&k["acceleration"])?,
                    curve: Curve::parse(&k["curve"])?,
                });
            }
            if keys.is_empty() || cycle.is_some() && keys.len() < 2 {
                return fail("expected at least one key (loop needs at least 2)");
            }
        } else {
            keys.push(Key {
                t: 0.,
                v: value(j)?,
                velocity: None,
                acceleration: None,
                curve: Curve(J::Null),
            });
        }
        for (i, k) in keys.iter().enumerate() {
            if (k.velocity.is_some() || k.acceleration.is_some())
                && !(i > 0 && keys[i - 1].curve.0.s().ok() == Some("spline")
                    || i + 1 < keys.len() && k.curve.0.s().ok() == Some("spline"))
            {
                return fail("key velocity/acceleration requires an adjacent spline interval");
            }
        }
        Ok(Self {
            inertia,
            keys,
            n,
            max,
            cycle,
        })
    }
    pub(super) fn end(&self) -> f64 {
        self.keys.last().unwrap().t + self.inertia.last().map_or(0., |v| v.0)
    }
    pub(super) fn start(&self) -> f64 {
        self.keys[0].t
    }
    pub(super) fn times(&self) -> impl Iterator<Item = f64> + '_ {
        self.keys
            .iter()
            .map(|k| k.t)
            .chain(self.inertia.last().map(|_| self.end()))
    }
    pub(super) fn varying(&self) -> usize {
        (0..self.n).filter(|&c| self.changes(c)).count()
    }
    fn changes(&self, c: usize) -> bool {
        self.keys.iter().any(|k| {
            k.v[c] != self.keys[0].v[c]
                || k.velocity.is_some_and(|v| v[c] != 0.)
                || k.acceleration.is_some_and(|v| v[c] != 0.)
        })
    }
    pub(super) fn animated(&self) -> bool {
        self.keys.len() > 1
    }
    pub(super) fn looping(&self) -> bool {
        self.cycle.is_some()
    }
    fn raw(&self, t: f64) -> [f64; 3] {
        let mut out = self.base(t);
        let mut prev = out;
        for &(delay, amount) in &self.inertia {
            let delayed = self.base(t - delay);
            for c in 0..self.n {
                out[c] += amount * (prev[c] - delayed[c])
            }
            prev = delayed;
        }
        out
    }
    fn base(&self, mut t: f64) -> [f64; 3] {
        let end = self.keys.last().unwrap().t;
        if let Some(ping) = self.cycle
            && t > end
        {
            let span = end - self.start();
            let x = (t - self.start()) % (span * if ping { 2. } else { 1. });
            t = self.start() + if x > span { 2. * span - x } else { x };
        }
        let i = self.keys.partition_point(|k| k.t <= t);
        if i == 0 {
            return self.keys[0].v;
        }
        let a = &self.keys[i - 1];
        let Some(b) = self.keys.get(i) else {
            return a.v;
        };
        let dt = b.t - a.t;
        if a.curve.0.s().ok() == Some("spline") {
            // Shared first and second derivatives give C2 joins on nonuniform time grids.
            let u = (t - a.t) / dt;
            let v = 1. - u;
            let tangent = |ix: usize, c: usize| {
                self.keys[ix].velocity.map_or_else(
                    || {
                        if ix == 0 || ix + 1 == self.keys.len() {
                            return 0.;
                        }
                        let (l, r) = (&self.keys[ix - 1], &self.keys[ix + 1]);
                        (r.v[c] - l.v[c]) / (r.t - l.t)
                    },
                    |p| p[c],
                )
            };
            let h = |u: f64| u * (1. - u).powi(3) * (1. + 3. * u);
            let g = |u: f64| 0.5 * u * u * (1. - u).powi(3);
            return std::array::from_fn(|c| {
                a.v[c]
                    + (b.v[c] - a.v[c]) * smoother(u)
                    + dt * (h(u) * tangent(i - 1, c) - h(v) * tangent(i, c))
                    + dt * dt
                        * (g(u) * a.acceleration.unwrap_or_default()[c]
                            + g(v) * b.acceleration.unwrap_or_default()[c])
            });
        }
        let u = a.curve.at((t - a.t) / dt, dt);
        std::array::from_fn(|c| a.v[c] + u * (b.v[c] - a.v[c]))
    }
    pub(super) fn at(&self, t: f64) -> [f64; 3] {
        let v = self.raw(t);
        self.max.map_or(v, |m| v.map(|x| x.clamp(0., m)))
    }
    // Per coordinate, sampled in physical seconds. Always include both ends of every interval.
    pub(super) fn rows(&self, id: &str, prop: &str) -> Vec<J> {
        let mut rows = vec![];
        for c in 0..self.n {
            let min = self
                .keys
                .iter()
                .map(|k| k.v[c])
                .fold(f64::INFINITY, f64::min);
            let max = self
                .keys
                .iter()
                .map(|k| k.v[c])
                .fold(f64::NEG_INFINITY, f64::max);
            let range = max - min;
            if !self.changes(c) {
                continue;
            }
            let goal = self.at(self.end())[c];
            let (mut settle, mut peak, mut over, mut jump, mut clamped) =
                (self.start(), 0f64, 0f64, 0f64, 0.);
            let mut last_outside = false;
            let mut samples = 0;
            for (j, a) in self.keys.iter().enumerate() {
                let b = self.keys.get(j + 1).unwrap_or(a);
                let finish = if j + 1 == self.keys.len() {
                    self.end()
                } else {
                    b.t
                };
                let span = finish - a.t;
                if span == 0. {
                    continue;
                }
                let n = ((span * 480.).ceil() as usize).clamp(64, 4096);
                samples += n;
                let dt = span / n as f64;
                let mut prev = self.raw(a.t)[c];
                if let Some(m) = self.max {
                    prev = prev.clamp(0., m)
                }
                if range > 0. && a.curve.0["spring"] != J::Null {
                    jump = jump
                        .max((1. - a.curve.open(1., span)).abs() * (b.v[c] - a.v[c]).abs() / range);
                }
                for i in 0..=n {
                    let t = if i == n { finish } else { a.t + i as f64 * dt };
                    let raw = self.raw(t)[c];
                    let v = self.max.map_or(raw, |m| raw.clamp(0., m));
                    if raw != v && i < n {
                        clamped += dt
                    }
                    if i > 0 {
                        peak = peak.max((v - prev).abs() / dt)
                    }
                    over = over.max((min - v).max(v - max));
                    let outside = (v - goal).abs() > range * 0.01;
                    if last_outside && !outside {
                        settle = t
                    }
                    last_outside = outside;
                    prev = v;
                }
            }
            let field = if self.n == 1 {
                prop.to_owned()
            } else {
                format!("{prop}.{c}")
            };
            rows.push(arr([
                st(id),
                st(&field),
                J::Num(self.start()),
                J::Num(self.end()),
                if self.looping() || range == 0. {
                    J::Null
                } else {
                    J::Num(settle)
                },
                J::Num(range),
                J::Num(peak),
                if range == 0. {
                    J::Null
                } else {
                    J::Num(over * 100. / range)
                },
                if range == 0. { J::Null } else { J::Num(jump) },
                J::Num(clamped),
                arr(self.keys.iter().take(self.keys.len() - 1).map(|k| {
                    if k.curve.0 == J::Null {
                        st("linear")
                    } else {
                        k.curve.0.clone()
                    }
                })),
                num(samples),
                num(self.keys.len()),
            ]));
        }
        rows
    }
}

#[derive(Default)]
pub(super) struct Props(pub BTreeMap<&'static str, Track>);
impl Props {
    pub(super) fn put(&mut self, name: &'static str, j: &J) -> R<()> {
        if *j == J::Null {
            return Ok(());
        }
        let (n, max) = match name {
            "offset" | "scale" | "at" | "pan" | "skew" => (2, None),
            "color" => (3, Some(255.)),
            "opacity"
            | "trim.start"
            | "trim.end"
            | "morph.progress"
            | "path_follow.u"
            | "grain"
            | "transition.progress" => (1, Some(1.)),
            _ => (1, None),
        };
        let track = Track::parse(j, n, max, name == "scale").map_err(|e| format!("{name}: {e}"))?;
        self.0.insert(name, track);
        Ok(())
    }
    pub(super) fn v(&self, k: &str, t: f64, d: f64) -> f64 {
        self.0.get(k).map_or(d, |p| p.at(t)[0])
    }
    pub(super) fn xy(&self, k: &str, t: f64, d: [f64; 2]) -> [f64; 2] {
        self.0.get(k).map_or(d, |p| {
            let [x, y, _] = p.at(t);
            [x, y]
        })
    }
    pub(super) fn color(&self, t: f64) -> Option<[u8; 3]> {
        self.0
            .get("color")
            .map(|p| p.at(t).map(|x| x.round() as u8))
    }
    pub(super) fn end(&self) -> f64 {
        self.0
            .values()
            .filter(|t| t.animated())
            .map(Track::end)
            .fold(0., f64::max)
    }
    pub(super) fn transform(j: &J) -> R<Self> {
        let mut p = Self::default();
        for k in ["offset", "scale", "rotate", "opacity", "skew"] {
            p.put(k, &j[k])?
        }
        if j["at"].s().is_err() {
            p.put("at", &j["at"])?
        }
        Ok(p)
    }
    pub(super) fn matrix(
        &self,
        t: f64,
        anchor: Option<[f64; 2]>,
        b: [f64; 4],
        pos: [f64; 2],
        angle: f64,
    ) -> Affine {
        let [sx, sy] = self.xy("scale", t, [1., 1.]);
        let [kx, ky] = self.xy("skew", t, [0., 0.]).map(|a| a.to_radians().tan());
        let [dx, dy] = self.xy("offset", t, [0., 0.]);
        let (s, c) = (angle + self.v("rotate", t, 0.)).to_radians().sin_cos();
        let mut m = Affine {
            a: sx * (c - s * ky),
            b: sx * (s + c * ky),
            c: sy * (c * kx - s),
            d: sy * (s * kx + c),
            e: pos[0] + dx,
            f: pos[1] + dy,
        };
        if let Some([x, y]) = anchor {
            [m.e, m.f] = m.apply([-b[0] - x * (b[2] - b[0]), -b[1] - y * (b[3] - b[1])]);
        }
        m
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_track_reports_every_transition() -> R<()> {
        let keys = arr((0..4097).map(|i| obj([("t", J::Num(i as f64 / 100.)), ("v", num(i % 2))])));
        let tr = Track::parse(&obj([("keys", keys)]), 1, None, false)?;
        let report = tr.rows("a", "x");
        assert_eq!(report[0].items()?[10].items()?.len(), 4096);
        Ok(())
    }

    #[test]
    fn continuous_keys_and_secondary_action() -> R<()> {
        let tr=Track::parse(&parse(br#"{"keys":[{"t":0,"v":0,"curve":"spline"},{"t":1,"v":1,"curve":"spline","velocity":2,"acceleration":3},{"t":2.4,"v":3}]}"#)?,1,None,false)?;
        for dt in [-0.0001, 0.0001] {
            let d = tr.at(1. + dt)[0] - 1.;
            assert!((d / dt - 2.).abs() < 0.001);
            assert!(((d - 2. * dt) * 2. / (dt * dt) - 3.).abs() < 0.01);
        }
        let tr=Track::parse(&parse(br#"{"keys":[{"t":0,"v":0},{"t":1,"v":1}],"inertia":{"delay_s":0.2,"amount":0.5,"echoes":2}}"#)?,1,None,false)?;
        assert!(tr.at(1.)[0] > 1. && tr.at(1.2)[0] < 1.);
        assert_eq!(tr.at(1.5)[0], 1.);
        let excursion=Track::parse(&parse(br#"{"keys":[{"t":0,"v":1,"curve":"spline","velocity":1},{"t":1,"v":1,"velocity":-1}]}"#)?,1,None,false)?;
        let rows = excursion.rows("a", "size");
        assert_eq!(rows.len(), 1);
        let row = rows[0].items()?;
        assert!(row[6].f()? > 0.);
        for k in [4, 7, 8] {
            assert_eq!(row[k], J::Null)
        }
        Ok(())
    }
    #[test]
    fn spring_returns_and_crossed_bezier() -> R<()> {
        let spec = parse(br#"{"spring":{"freq_hz":1,"damping_ratio":0}}"#)?;
        let c = Curve::parse(&spec)?;
        assert!((c.at(0.5, 1.) - 2.).abs() < 1e-10);
        let tr=Track::parse(&parse(br#"{"keys":[{"t":0,"v":0,"curve":{"spring":{"freq_hz":1,"damping_ratio":0}}},{"t":1,"v":1}]}"#)?,1,None,false)?;
        let row = tr.rows("a", "scale");
        assert_eq!(row[0].items()?[8], J::Num(1.));
        assert!((Curve::parse(&nums([0.87, 0., 0.13, 1.]))?.at(0.5, 1.) - 0.5).abs() < 1e-6);
        Ok(())
    }
}
