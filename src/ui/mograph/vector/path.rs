//! SVG path data. All curves become polylines here, before arc-length operations.
use super::*;

pub(super) struct Numbers<'a>(pub(super) &'a str);
impl Numbers<'_> {
    pub(super) fn peek(&mut self) -> Option<u8> {
        self.0 = self
            .0
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        self.0.bytes().next()
    }

    pub(super) fn number(&mut self) -> R<f64> {
        self.peek();
        let b = self.0.as_bytes();
        let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            i += 1;
            i += usize::from(matches!(b.get(i), Some(b'+' | b'-')));
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        let x = self.0[..i]
            .parse::<f64>()
            .map_err(|_| "expected SVG number")?;
        self.0 = &self.0[i..];
        if x.abs() > MAX_COORD {
            return fail("SVG coordinate out of range");
        }
        Ok(x)
    }
    pub(super) fn pair(&mut self) -> R<P> {
        Ok([self.number()?, self.number()?])
    }
    fn flag(&mut self) -> R<bool> {
        match self.peek() {
            Some(x @ (b'0' | b'1')) => {
                self.0 = &self.0[1..];
                Ok(x == b'1')
            }
            _ => fail("arc flag must be 0 or 1"),
        }
    }
}

fn cubic(p: &mut Vec<P>, [a, b, c, d]: [P; 4], tolerance: f64) -> R<()> {
    if p.len() >= LIMIT {
        return fail("too many flattened path vertices");
    }
    // Near very large SVG coordinates, a subdivision can round back to its input.
    if distance(b, lerp(a, d, 1. / 3.)).max(distance(c, lerp(a, d, 2. / 3.))) <= tolerance.max(1e-8)
    {
        p.push(d);
        return Ok(());
    }
    let ab = lerp(a, b, 0.5);
    let bc = lerp(b, c, 0.5);
    let cd = lerp(c, d, 0.5);
    let l = lerp(ab, bc, 0.5);
    let r = lerp(bc, cd, 0.5);
    let mid = lerp(l, r, 0.5);
    cubic(p, [a, ab, l, mid], tolerance)?;
    cubic(p, [mid, r, cd, d], tolerance)
}

pub(super) fn ellipse(
    p: &mut Vec<P>,
    center: P,
    r: P,
    phi: f64,
    angle: f64,
    sweep: f64,
    tolerance: f64,
) {
    let (s, c) = phi.sin_cos();
    let max_r = r[0].max(r[1]);
    let da = (8. * tolerance / max_r).sqrt().min(TAU / 128.);
    let mut n = (sweep.abs() / da).ceil().clamp(1., 8192.) as usize;
    if sweep.abs() == TAU {
        n = n.next_multiple_of(4);
    }
    for i in 1..=n {
        let (y, x) = (angle + sweep * (i as f64 / n as f64)).sin_cos();
        p.push(add(
            center,
            [c * x * r[0] - s * y * r[1], s * x * r[0] + c * y * r[1]],
        ));
    }
}

fn arc(
    p: &mut Vec<P>,
    r: P,
    phi: f64,
    large: bool,
    clockwise: bool,
    end: P,
    tolerance: f64,
) -> R<()> {
    let start = *p.last().unwrap();
    if start == end {
        return Ok(());
    }
    if r[0].min(r[1]) < 0. {
        return fail("A: radii must be nonnegative");
    }
    if r.contains(&0.) {
        p.push(end);
        return Ok(());
    }
    if r[0].min(r[1]) < 1e-10 {
        return fail("A: radii must be nonnegative and >= 1e-10 when nonzero");
    }
    // Solve in the ellipse's unit circle. SVG scales both radii if the chord is too long.
    let (s, c) = phi.sin_cos();
    let [dx, dy] = mul(sub(start, end), 0.5);
    let h = [(c * dx + s * dy) / r[0], (c * dy - s * dx) / r[1]];
    let k = norm(h).max(1.);
    let h = mul(h, 1. / k);
    let r = mul(r, k);
    if r[0].max(r[1]) > MAX_COORD {
        return fail("A: ellipse out of range");
    }
    let l2 = dot(h, h);
    if l2 == 0. {
        p.push(end);
        return Ok(());
    }
    let sign = if large == clockwise { -1. } else { 1. };
    let center = mul([h[1], -h[0]], sign * (1. - l2).max(0.).sqrt() / l2.sqrt());
    let a = sub(h, center);
    let b = sub(mul(h, -1.), center);
    let mut delta = cross(a, b).atan2(dot(a, b));
    if clockwise && delta < 0. {
        delta += TAU;
    }
    if !clockwise && delta > 0. {
        delta -= TAU;
    }
    let [x, y] = [center[0] * r[0], center[1] * r[1]];
    let origin = add(lerp(start, end, 0.5), [c * x - s * y, s * x + c * y]);
    ellipse(p, origin, r, phi, a[1].atan2(a[0]), delta, tolerance);
    *p.last_mut().unwrap() = end;
    Ok(())
}

pub(super) fn parse(d: &str, tolerance: f64) -> R<Paths> {
    if d.len() > 2_097_152 {
        return fail("path exceeds 2 MiB");
    }
    let mut it = Numbers(d);
    let mut paths = vec![];
    let mut points = vec![];
    let mut count = 0;
    let mut pen = [0.; 2];
    let mut last_control = None;
    let mut cmd = 0;
    while let Some(ch) = it.peek() {
        if ch.is_ascii_alphabetic() {
            it.0 = &it.0[1..];
            cmd = ch;
        }
        let op = cmd.to_ascii_uppercase();
        if op == b'M' && !points.is_empty() {
            count += points.len();
            paths.push(std::mem::take(&mut points));
        }
        if points.is_empty() && op != b'M' {
            if paths.is_empty() || cmd == 0 {
                return fail("expected SVG M command");
            }
            points.push(pen);
        }
        let origin = if cmd.is_ascii_lowercase() {
            pen
        } else {
            [0.; 2]
        };
        let reflect = |kind| match last_control {
            Some((k, c)) if k == kind => sub(mul(pen, 2.), c),
            _ => pen,
        };
        let mut control = None;
        match op {
            b'M' | b'L' => {
                points.push(add(origin, it.pair()?));
                cmd = if cmd.is_ascii_lowercase() { b'l' } else { b'L' };
            }
            b'H' => points.push([origin[0] + it.number()?, pen[1]]),
            b'V' => points.push([pen[0], origin[1] + it.number()?]),
            b'C' | b'S' => {
                let c1 = if op == b'C' {
                    add(origin, it.pair()?)
                } else {
                    reflect(b'C')
                };
                let c2 = add(origin, it.pair()?);
                cubic(
                    &mut points,
                    [pen, c1, c2, add(origin, it.pair()?)],
                    tolerance,
                )?;
                control = Some((b'C', c2));
            }
            b'Q' | b'T' => {
                let c = if op == b'Q' {
                    add(origin, it.pair()?)
                } else {
                    reflect(b'Q')
                };
                let end = add(origin, it.pair()?);
                cubic(
                    &mut points,
                    [pen, lerp(pen, c, 2. / 3.), lerp(end, c, 2. / 3.), end],
                    tolerance,
                )?;
                control = Some((b'Q', c));
            }
            b'A' => arc(
                &mut points,
                it.pair()?,
                it.number()?.to_radians(),
                it.flag()?,
                it.flag()?,
                add(origin, it.pair()?),
                tolerance,
            )?,
            b'Z' => {
                points.push(points[0]);
                cmd = 0;
            }
            _ => return fail("expected SVG M L H V C S Q T A or Z command"),
        }
        last_control = control;
        pen = *points.last().unwrap();
        if count + points.len() > LIMIT || pen.iter().any(|v| v.abs() > MAX_COORD) {
            return fail("path out of range or too many vertices");
        }
        if op == b'Z' {
            count += points.len();
            paths.push(std::mem::take(&mut points));
        }
    }
    if !points.is_empty() {
        paths.push(points);
    }
    for path in &mut paths {
        path.dedup_by(|a, b| distance(*a, *b) < 1e-12);
    }
    paths.retain(|p| p.len() > 1);
    if paths.is_empty() {
        return fail("path needs at least one nonzero segment");
    }
    Ok(paths)
}
