use super::*;

pub(super) fn length(p: &[P]) -> f64 {
    p.windows(2).map(|q| distance(q[0], q[1])).sum()
}

// Vertex count alone misses the cost of a path repeatedly crossing a scanline.
// Total turning is independent of translation and rotation and stays small for smooth curves.
pub(super) fn check(paths: &Paths) -> R<()> {
    let mut turns = paths.len() as f64;
    for p in paths {
        for q in p.windows(3) {
            let a = sub(q[1], q[0]);
            let b = sub(q[2], q[1]);
            turns += cross(a, b).atan2(dot(a, b)).abs() / PI;
        }
        if !turns.is_finite() || turns > 1024. {
            return fail("path exceeds contour and turn budget");
        }
    }
    Ok(())
}

pub(super) fn point(paths: &Paths, mut d: f64) -> (P, f64) {
    let mut sample = (
        paths.iter().flatten().next().copied().unwrap_or([0.; 2]),
        0.,
    );
    for p in paths {
        for pair in p.windows(2) {
            let v = sub(pair[1], pair[0]);
            let len = norm(v);
            if len == 0. {
                continue;
            }
            sample = (
                add(pair[0], mul(v, (d / len).min(1.))),
                v[1].atan2(v[0]).to_degrees(),
            );
            if d < len {
                return sample;
            }
            d -= len;
        }
    }
    sample
}

// Align knots on the same arc-length axis, retaining the corners of both outlines.
pub(super) fn align(a: &mut Vec<P>, b: &mut Vec<P>, mode: &str) -> R<()> {
    if closed(a) != closed(b) {
        return fail("morph requires matching open/closed contours");
    }
    if mode == "nearest" {
        if closed(a) {
            let area = |points: &[P]| points.windows(2).map(|w| cross(w[0], w[1])).sum::<f64>();
            if area(a).is_sign_negative() != area(b).is_sign_negative() {
                b.reverse();
            }
            let center = |p: &[P]| {
                let r = extrema(p.iter().copied()).unwrap();
                [(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5]
            };
            let reference = add(sub(a[0], center(a)), center(b));
            b.pop();
            let start = b
                .iter()
                .enumerate()
                .min_by(|(_, x), (_, y)| {
                    distance(**x, reference).total_cmp(&distance(**y, reference))
                })
                .unwrap()
                .0;
            b.rotate_left(start);
            b.push(b[0]);
        } else {
            let (u, v) = (*a.last().unwrap(), *b.last().unwrap());
            if distance(a[0], v) + distance(u, b[0]) < distance(a[0], b[0]) + distance(u, v) {
                b.reverse();
            }
        }
    }
    if a.len() == b.len() && mode != "arc" {
        return Ok(());
    }
    fn knots(p: &[P]) -> Vec<f64> {
        let l = length(p);
        let mut k = vec![0.];
        for pair in p.windows(2) {
            k.push(k.last().unwrap() + distance(pair[0], pair[1]) / l);
        }
        *k.last_mut().unwrap() = 1.;
        k
    }
    let ka = knots(a);
    let kb = knots(b);
    let mut t = [ka.as_slice(), kb.as_slice()].concat();
    t.sort_by(f64::total_cmp);
    t.dedup();
    let at = |p: &[P], k: &[f64], u: f64| {
        let i = k.partition_point(|x| *x <= u).saturating_sub(1);
        if i == p.len() - 1 {
            p[i]
        } else {
            lerp(p[i], p[i + 1], (u - k[i]) / (k[i + 1] - k[i]))
        }
    };
    *a = t.iter().map(|u| at(a, &ka, *u)).collect();
    *b = t.iter().map(|u| at(b, &kb, *u)).collect();
    Ok(())
}

fn slice(paths: &Paths, mut from: f64, mut to: f64, out: &mut Paths) {
    let eps = 1e-12 * to.abs().max(1.);
    for p in paths {
        let mut part = vec![];
        for pair in p.windows(2) {
            let len = distance(pair[0], pair[1]);
            if len > 0. && from < len - eps && to > eps {
                if part.is_empty() {
                    part.push(lerp(pair[0], pair[1], (from / len).max(0.)));
                }
                part.push(if to >= len - eps {
                    pair[1]
                } else {
                    lerp(pair[0], pair[1], to / len)
                });
            }
            from -= len;
            to -= len;
            if to <= 0. {
                break;
            }
        }
        if part.len() > 1 {
            out.push(part);
        }
        if to <= 0. {
            break;
        }
    }
}

pub(super) fn trim(paths: &Paths, [a, b, offset]: [f64; 3]) -> Paths {
    let mut out = vec![];
    if a >= b {
        return out;
    }
    let l: f64 = paths.iter().map(|p| length(p)).sum();
    let start = (a + offset).rem_euclid(1.) * l;
    let end = start + (b - a) * l;
    slice(paths, start, end, &mut out);
    if end > l {
        slice(paths, 0., end - l, &mut out);
        merge_seam(&mut out);
    }
    out
}

fn merge_seam(parts: &mut Paths) {
    if parts.len() > 1 && parts[0].last() == parts.last().unwrap().first() {
        let last = parts.pop().unwrap();
        parts[0].extend_from_slice(&last[1..]);
    }
}

fn dash(p: &[P], lengths: &[f64], offset: f64) -> Paths {
    let mut i = 0;
    let mut phase = offset.rem_euclid(lengths.iter().sum::<f64>());
    while phase >= lengths[i] && i + 1 < lengths.len() {
        phase -= lengths[i];
        i += 1;
    }
    let mut rem = (lengths[i] - phase).max(0.);
    let mut parts = vec![];
    let mut part = vec![];
    for edge in p.windows(2) {
        let len = distance(edge[0], edge[1]);
        // A floating-point remainder at an exact boundary must not become another round cap.
        let eps = 1e-12 * len.clamp(1., 100.);
        let mut start = 0.;
        while start < len {
            let end = if start + rem >= len - eps {
                len
            } else {
                start + rem
            };
            if i.is_multiple_of(2) && end - start > eps {
                if part.is_empty() {
                    part.push(lerp(edge[0], edge[1], start / len));
                }
                part.push(if end == len {
                    edge[1]
                } else {
                    lerp(edge[0], edge[1], end / len)
                });
            }
            if rem <= len - start + eps {
                if !part.is_empty() {
                    parts.push(std::mem::take(&mut part));
                }
                i = (i + 1) % lengths.len();
                rem = lengths[i];
            } else {
                rem -= len - start;
            }
            start = end;
        }
    }
    if !part.is_empty() {
        parts.push(part);
    }
    if closed(p) && parts.len() > 1 && parts[0].first() == parts.last().unwrap().last() {
        parts.rotate_right(1);
        let head = parts.remove(1);
        parts[0].extend_from_slice(&head[1..]);
    }
    parts
}

fn normal(v: P) -> P {
    [-v[1], v[0]]
}

fn arc(out: &mut Vec<P>, center: P, start: P, sweep: f64) {
    let r = norm(start);
    let a = start[1].atan2(start[0]);
    let n = (sweep.abs() * (r / (8. * TOL)).sqrt())
        .ceil()
        .clamp(1., 128.) as usize;
    for i in 1..=n {
        let (y, x) = (a + sweep * (i as f64 / n as f64)).sin_cos();
        out.push(add(center, [r * x, r * y]));
    }
}

pub(super) fn corners(p: &[P], r: f64) -> R<Vec<P>> {
    let ring = closed(p);
    let n = p.len() - ring as usize;
    let mut out = vec![];
    for i in 0..n {
        if out.len() > LIMIT {
            return fail("round_corners exceeds vertex budget");
        }
        let b = p[i];
        if !ring && (i == 0 || i == n - 1) {
            out.push(b);
            continue;
        }
        let a = sub(b, p[(i + n - 1) % n]);
        let c = sub(p[(i + 1) % n], b);
        let angle = cross(a, c).atan2(dot(a, c));
        if angle.abs() < 1e-6 || angle.abs() >= PI - 1e-6 {
            out.push(b);
            continue;
        }
        let tangent = (angle * 0.5).tan();
        let d = (r * tangent.abs()).min(0.5 * norm(a).min(norm(c)));
        let from = sub(b, mul(unit(a), d));
        let v = mul(normal(unit(a)), -d / tangent);
        out.push(from);
        arc(&mut out, sub(from, v), v, angle);
    }
    if ring {
        out.push(out[0]);
    }
    Ok(out)
}

fn side(p: &[P], r: f64, join: &str, square: bool) -> Vec<P> {
    let ring = closed(p);
    let n = p.len() - ring as usize;
    let mut out = vec![];
    for i in 0..n {
        let b = p[i];
        if !ring && (i == 0 || i + 1 == n) {
            let step = if i == 0 {
                unit(sub(p[1], b))
            } else {
                unit(sub(b, p[i - 1]))
            };
            let tip = if square {
                add(b, mul(step, if i == 0 { -r.abs() } else { r.abs() }))
            } else {
                b
            };
            out.push(add(tip, mul(normal(step), r)));
            continue;
        }
        let a = unit(sub(b, p[(i + n - 1) % n]));
        let c = unit(sub(p[(i + 1) % n], b));
        let cos = dot(a, c);
        let outer = cross(a, c) * r <= 0.;
        if (!outer || join == "miter" || cos > 0.999999) && 1. + cos >= 0.125 {
            out.push(add(b, mul(normal(add(a, c)), r / (1. + cos))));
        } else {
            let v = mul(normal(a), r);
            out.push(add(b, v));
            if outer && join == "round" {
                arc(&mut out, b, v, cross(a, c).atan2(cos));
            } else {
                out.push(add(b, mul(normal(c), r)));
            }
        }
    }
    if ring {
        out.push(out[0]);
    }
    out
}

pub(super) fn offset(p: &[P], d: f64) -> Vec<P> {
    let area: f64 = p.windows(2).map(|w| cross(w[0], w[1])).sum();
    side(
        p,
        if closed(p) && area > 0. { -d } else { d },
        "miter",
        false,
    )
}

pub(super) struct Stroke {
    pub(super) color: Rgb,
    width: f64,
    cap: String,
    join: String,
    dash: Vec<f64>,
}
impl Stroke {
    pub(super) fn parse(j: &J) -> R<Self> {
        keys(
            j,
            &["color", "w", "cap", "join", "dash", "dash_offset"],
            "stroke",
        )?;
        let width = positive(j["w"].f()?, "stroke.w")?;
        let cap = choice(&j["cap"], &["butt", "square", "round"], "stroke.cap")?;
        let join = choice(&j["join"], &["miter", "round", "bevel"], "stroke.join")?;
        let mut dash = vec![];
        for x in j["dash"].list()? {
            let d = positive(x.f()?, "stroke.dash")?;
            if d < 1e-8 {
                return fail("stroke.dash lengths must be >= 1e-8 H");
            }
            dash.push(d);
        }
        if dash.len() > 256 {
            return fail("stroke.dash takes up to 256 lengths");
        }
        if dash.len() % 2 == 1 {
            dash.extend_from_within(..);
        }
        let color = if j["color"] == J::Null {
            [255; 3]
        } else {
            rgb(&j["color"], "stroke.color")?
        };
        Ok(Self {
            color,
            width,
            cap: cap.into(),
            join: join.into(),
            dash,
        })
    }

    pub(super) fn check(&self, paths: &Paths) -> R<()> {
        let mut pieces = paths.len() as f64;
        if self.dashed() {
            let cycle = self.dash.iter().sum::<f64>();
            pieces += paths
                .iter()
                .map(|p| (length(p) / cycle).ceil())
                .sum::<f64>()
                * self.dash.len() as f64
                / 2.;
            if pieces > 8192. {
                return fail("stroke.dash generates too many segments");
            }
        }
        let steps = (PI * (self.width / (16. * TOL)).sqrt()).ceil().min(128.);
        let cap_cost = if self.cap == "round" { 2. * steps } else { 0. };
        let join_cost = if self.join == "round" { steps } else { 1. };
        let vertices = paths.iter().map(Vec::len).sum::<usize>() as f64;
        // Bound the expanded outline to 4 MiB of points before allocating the edge list.
        if (pieces + 2.) * (5. + cap_cost) + vertices * (3. + join_cost) > (8 * LIMIT) as f64 {
            return fail("stroke exceeds outline vertex budget");
        }
        Ok(())
    }

    pub(super) fn dashed(&self) -> bool {
        !self.dash.is_empty()
    }

    pub(super) fn bytes(&self) -> usize {
        self.cap.capacity() + self.join.capacity() + self.dash.capacity() * size_of::<f64>()
    }

    pub(super) fn outline(&self, paths: &Paths, phase: Option<f64>) -> Paths {
        let mut out = vec![];
        let mut stroke = |p: &[P]| {
            if p.len() < 2 {
                return;
            }
            let mut a = side(p, self.width * 0.5, &self.join, self.cap == "square");
            let mut b = side(p, -self.width * 0.5, &self.join, self.cap == "square");
            b.reverse();
            if closed(p) {
                out.push(a);
                out.push(b);
            } else {
                let start = sub(b[b.len() - 1], p[0]);
                if self.cap == "round" {
                    let end = p[p.len() - 1];
                    let v = sub(a[a.len() - 1], end);
                    arc(&mut a, end, v, -PI);
                }
                a.extend(b);
                if self.cap == "round" {
                    arc(&mut a, p[0], start, -PI);
                }
                a.push(a[0]);
                out.push(a);
            }
        };
        for p in paths {
            if let Some(d) = phase
                && self.dashed()
            {
                for part in dash(p, &self.dash, d) {
                    stroke(&part);
                }
            } else {
                stroke(p);
            }
        }
        out
    }
}
