use super::super::Curve;
use super::*;
use std::fmt::Write;

fn inputs<'a>(j: &'a J, defaults: &[&'a str], max: usize) -> R<Vec<&'a str>> {
    let names = if j["inputs"] == J::Null {
        defaults.to_vec()
    } else {
        let a = j["inputs"].items()?;
        if a.len() > max {
            return fail(&format!("inputs: expected at most {max} names"));
        }
        a.iter().map(name).collect::<R<Vec<_>>>()?
    };
    if names.is_empty()
        || names
            .iter()
            .enumerate()
            .any(|(i, &s)| names[..i].contains(&s))
    {
        return fail("inputs: expected a nonempty list of distinct names");
    }
    Ok(names)
}

pub(super) fn gate(out: &mut Expanded, j: &J, s: &Design) -> R<()> {
    let k = string(j, "kind", "and")?;
    let unary = matches!(k, "not" | "buf");
    let stateful = matches!(k, "dff" | "latch_d");
    let inverted = matches!(k, "not" | "nand" | "nor" | "xnor");
    let args = inputs(
        j,
        match k {
            "not" | "buf" => &["a"],
            "dff" => &["D", "CLK"],
            "latch_d" => &["D", "EN"],
            _ => &["a", "b"],
        },
        8,
    )?;
    if unary && args.len() != 1 || stateful && args.len() != 2 || !unary && args.len() < 2 {
        return fail("gate.inputs: not/buf take 1 input, latch_d/dff 2, binary gates 2..8");
    }
    let d = match k {
        "not" | "buf" => "M 5 2 L 19 12 L 5 22 Z",
        "and" | "nand" => "M 5 2 L 11 2 C 22 2 22 22 11 22 L 5 22 Z",
        "or" | "nor" | "xor" | "xnor" => "M 4 2 Q 16 2 19 12 Q 16 22 4 22 Q 10 12 4 2 Z",
        "latch_d" | "dff" => "M 5 2 L 19 2 L 19 22 L 5 22 Z",
        _ => {
            return fail(
                "gate.kind: expected and, or, not, nand, nor, xor, xnor, buf, latch_d, dff",
            );
        }
    };
    let xy = |x: f64, y: f64| [(x - 12.) * s.w / 24., (y - 12.) * s.h / 24.];
    let thickness = s.stroke;
    let outline = super::symbols::scale_path(d, s);
    out.layers.push(path(&outline, &s.paper, 0.));
    out.layers.push(path(&outline, &s.ink, thickness));
    if matches!(k, "xor" | "xnor") {
        out.layers.push(path(
            &super::symbols::scale_path("M 2 2 Q 8 12 2 22", s),
            &s.ink,
            thickness,
        ));
    }
    for (i, a) in args.iter().enumerate() {
        let f = (i as f64 + 0.5) / args.len() as f64;
        let y = 2. + 20. * f;
        let right = if matches!(k, "or" | "nor" | "xor" | "xnor") {
            4. + 12. * f * (1. - f)
        } else {
            5.
        };
        let pin = xy(0., y);
        out.layers
            .push(segment(pin, xy(right, y), &s.ink, thickness));
        out.anchors.insert(format!("pin.{a}"), pin);
        if k == "dff" && i == 1 {
            out.layers.push(path(
                &super::symbols::scale_path("M 5 15 L 7 17 L 5 19", s),
                &s.ink,
                s.stroke,
            ));
        }
    }
    if stateful {
        out.layers.push(label(
            [0., 0.],
            if k == "dff" { "D FF" } else { "D Latch" },
            s.size,
            &s.ink,
        ));
    }
    let end = xy(24., 12.);
    let [x, y] = xy(19., 12.);
    let radius = if inverted { s.w.min(s.h) * 0.065 } else { 0. };
    if inverted {
        out.layers
            .push(dot([x + radius, y], radius * 2. + s.stroke, &s.ink));
        if 2. * radius > s.stroke {
            out.layers
                .push(dot([x + radius, y], radius * 2. - s.stroke, &s.paper));
        }
    }
    out.layers
        .push(segment([x + 2. * radius, y], end, &s.ink, thickness));
    out.anchors.insert("out".into(), end);
    Ok(())
}

type Signals = BTreeMap<String, Vec<bool>>;

fn evaluate(
    j: &J,
    signals: &Signals,
    stateful: bool,
    depth: usize,
    remaining: &mut usize,
) -> R<Vec<bool>> {
    if depth > 16 || *remaining == 0 {
        return fail("expression exceeds 16 levels or 256 nodes");
    }
    *remaining -= 1;
    if let Ok(s) = j.s() {
        return signals
            .get(s)
            .cloned()
            .ok_or_else(|| format!("unknown or forward reference '{s}'").into());
    }
    let Some((function, args)) = j.items()?.split_first() else {
        return fail("empty logic expression");
    };
    let k = function.s()?;
    let valid = match k {
        "not" => args.len() == 1,
        "latch" | "dff" => stateful && args.len() == 2,
        "and" | "or" | "xor" | "nand" | "nor" | "xnor" => (2..=16).contains(&args.len()),
        _ => false,
    };
    if !valid {
        return fail(&format!(
            "unknown function, invalid arity or stateful truth table expression: {k}"
        ));
    }
    let mut a = evaluate(&args[0], signals, stateful, depth + 1, remaining)?;
    for arg in &args[1..] {
        let b = evaluate(arg, signals, stateful, depth + 1, remaining)?;
        let mut prev = false;
        let mut q = false;
        for (x, y) in a.iter_mut().zip(b) {
            *x = match k {
                "and" | "nand" => *x && y,
                "or" | "nor" => *x || y,
                "latch" | "dff" => {
                    if y && (k == "latch" || !prev) {
                        q = *x;
                    }
                    prev = y;
                    q
                }
                _ => *x ^ y,
            };
        }
    }
    if matches!(k, "not" | "nand" | "nor" | "xnor") {
        for x in &mut a {
            *x = !*x
        }
    }
    Ok(a)
}

pub(super) fn truth_table(out: &mut Expanded, j: &J, s: &Design) -> R<()> {
    let args = inputs(j, &[], 5)?;
    let n = args.len();
    let mut labels = args.clone();
    labels.push("out");
    let columns: Vec<Vec<bool>> = match (&j["out"], &j["rows"]) {
        (J::Null, J::Arr(a)) if (1..=32).contains(&a.len()) => {
            let mut columns = vec![Vec::new(); n + 1];
            for row in a {
                let row = row.items()?;
                if row.len() != n + 1 {
                    return fail(
                        "truth_table.rows: expected one bit per input followed by an output bit",
                    );
                }
                for (column, value) in columns.iter_mut().zip(row) {
                    column.push(value.flag()?);
                }
            }
            columns
        }
        (expr, J::Null) if *expr != J::Null => {
            let mut columns: Vec<Vec<_>> = (0..n)
                .map(|i| (0..1 << n).map(|r| (r >> (n - i - 1)) & 1 == 1).collect())
                .collect();
            let vars = args
                .iter()
                .map(|&a| a.to_owned())
                .zip(columns.iter().cloned())
                .collect();
            columns.push(evaluate(expr, &vars, false, 0, &mut 256)?);
            columns
        }
        _ => return fail("truth_table takes either out or 1..32 rows"),
    };
    let count = columns[0].len();
    let dx = s.w / (n + 1) as f64;
    let dy = s.h / (count + 1) as f64;
    for r in 0..=count {
        let y = (r as f64 + 0.5) * dy - s.h / 2.;
        if r == 0 || r % 2 == 0 {
            out.layers.push(rect(
                [0., y],
                [s.w, dy],
                s.stroke,
                if r == 0 { &s.ink } else { &s.paper },
            ));
        }
        if r > 0 {
            out.anchors.insert(format!("row{}", r - 1), [0., y]);
        }
        for (c, column) in columns.iter().enumerate() {
            let p = [(c as f64 + 0.5) * dx - s.w / 2., y];
            let (text, color) = if r == 0 {
                (labels[c], &s.paper)
            } else {
                out.anchors.insert(format!("cell{}_{c}", r - 1), p);
                (
                    if column[r - 1] { "1" } else { "0" },
                    if c == n { &s.accent } else { &s.ink },
                )
            };
            out.layers.push(label(p, text, s.size, color));
        }
    }
    Ok(())
}

struct Waves {
    names: Vec<String>,
    times: Vec<f64>,
    samples: Signals,
    edges: Vec<f64>,
    span: f64,
}

fn waves(j: &J) -> R<Waves> {
    let rows = j["signals"].items()?;
    if !(1..=32).contains(&rows.len()) {
        return fail("timing.signals: expected 1..32 signals");
    }
    let mut names = Vec::new();
    let mut span = 0f64;
    let mut period = None;
    let mut raw = Vec::new();
    let mut times = vec![0.];
    for signal in rows {
        let id = name(&signal["name"])?.to_owned();
        if names.contains(&id) {
            return fail("timing.signals: duplicate name");
        }
        names.push(id);
        let mut points = Vec::new();
        if signal["bits"] != J::Null {
            fields(signal, "name bits step_s")?;
            let bits = signal["bits"].s()?;
            if !(1..=2048).contains(&bits.len()) || !bits.bytes().all(|x| matches!(x, b'0' | b'1'))
            {
                return fail("timing.bits: expected 1..2048 binary digits");
            }
            let step = number(signal, "step_s", 0.5, 0.000001, 86400.)?;
            span = span.max(bits.len() as f64 * step);
            for (i, b) in bits.bytes().enumerate() {
                if i == 0 || bits.as_bytes()[i - 1] != b {
                    points.push((i as f64 * step, b == b'1'));
                }
            }
        } else if signal["clock"] != J::Null {
            fields(signal, "name clock")?;
            let c = &signal["clock"];
            fields(c, "period_s duty")?;
            let p = number(c, "period_s", 1., 0.000001, 86400.)?;
            number(c, "duty", 0.5, 0.000001, 0.999999)?;
            period.get_or_insert(p);
        } else {
            fields(signal, "name of")?;
            if signal["of"] == J::Null {
                return fail("timing.signals: expected bits, clock or of");
            }
        }
        raw.push(points);
    }
    if span == 0. {
        span = period.unwrap_or(1.) * 4.;
    }
    span = number(j, "x_span_s", span, 0.000001, 86400.)?;
    let mut edges = Vec::new();
    for (signal, changes) in rows.iter().zip(&mut raw) {
        let c = &signal["clock"];
        if *c != J::Null {
            let p = c["period_s"].opt_f(1.)?;
            let duty = c["duty"].opt_f(0.5)?;
            let cycles = (span / p).ceil() as usize;
            if cycles > 1024 {
                return fail("timing: maximum 1024 cycles per clock");
            }
            let primary = edges.is_empty();
            for i in 0..cycles {
                let rise = i as f64 * p;
                if primary && rise < span {
                    edges.push(rise);
                }
                changes.push((rise, true));
                changes.push(((i as f64 + duty) * p, false));
            }
        }
        times.extend(changes.iter().map(|(t, _)| *t).filter(|&t| t < span));
    }
    // Coalesce coincident events before evaluating edge-triggered logic (e.g. 0.1*3 and 0.3).
    let equal = |a: f64, b: f64| (a - b).abs() <= a.abs().max(b.abs()) * 8. * f64::EPSILON;
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| equal(*a, *b));
    if times.len() > 4096 {
        return fail("timing: maximum 4096 distinct sample times");
    }
    let mut samples = Signals::new();
    let mut remaining = 256;
    for ((signal, id), changes) in rows.iter().zip(&names).zip(raw) {
        let series = if signal["of"] != J::Null {
            evaluate(&signal["of"], &samples, true, 0, &mut remaining)?
        } else {
            let mut i = 0;
            times
                .iter()
                .map(|&t| {
                    while i + 1 < changes.len()
                        && (changes[i + 1].0 < t || equal(changes[i + 1].0, t))
                    {
                        i += 1;
                    }
                    changes[i].1
                })
                .collect()
        };
        samples.insert(id.clone(), series);
    }
    Ok(Waves {
        names,
        times,
        samples,
        edges,
        span,
    })
}

struct Draw {
    scale: J,
    marks: BTreeMap<String, f64>,
}

fn draw(j: &J, trim: &J, t0: f64, waves: &Waves) -> R<Draw> {
    let trim = if trim["end"] != J::Null {
        fields(trim, "end")?;
        &trim["end"]
    } else {
        trim
    };
    let duration = number(j, "draw_s", 0., 0., 86400.)?;
    if j["draw_s"] != J::Null && *trim != J::Null {
        return fail("timing takes either draw_s or layer trim");
    }
    let mut marks = BTreeMap::new();
    let mut emit = |i: usize, t: f64| {
        marks.entry(format!("edge{}", i + 1)).or_insert(t);
    };
    let mut keys = Vec::new();
    if *trim == J::Null {
        for (i, &x) in waves.edges.iter().enumerate() {
            emit(i, t0 + x / waves.span * duration);
        }
        if duration == 0. {
            return Ok(Draw {
                scale: J::Null,
                marks,
            });
        }
        for (t, v) in [(t0, 0.), (t0 + duration, 1.)] {
            keys.push(obj([("t", J::Num(t)), ("v", nums([v, 1.]))]));
        }
    } else if let Ok(v) = trim.f() {
        if !(0.0..=1.0).contains(&v) {
            return fail("timing trim must be in 0..1");
        }
        for (i, &x) in waves.edges.iter().enumerate() {
            if x / waves.span <= v {
                emit(i, t0);
            }
        }
        return Ok(Draw {
            scale: nums([v, 1.]),
            marks,
        });
    } else {
        fields(trim, "keys")?;
        let track = trim["keys"].items()?;
        if !(1..=256).contains(&track.len()) {
            return fail("timing trim requires 1..256 keys");
        }
        let mut prev: Option<(f64, f64, Curve)> = None;
        let mut next_edge = 0;
        for key in track {
            fields(key, "t v curve")?;
            let t = key["t"].f()?;
            let v = key["v"].f()?;
            if !(0.0..=1e7).contains(&t) {
                return fail("timing trim times must be in 0..1e7");
            }
            if !(0.0..=1.0).contains(&v) {
                return fail("timing trim values must be in 0..1");
            }
            let curve = Curve::parse(&key["curve"])?;
            if matches!(
                key["curve"].s(),
                Ok("anticipate" | "back_out" | "bounce_out")
            ) || key["curve"]["spring"] != J::Null
                || key["curve"].numbers::<4>().is_ok_and(|[_, a, _, b]| {
                    !(0.0..=1.0).contains(&a) || !(0.0..=1.0).contains(&b)
                })
            {
                return fail("timing trim: expected a monotone curve");
            }
            if let Some((start, a, c)) = prev.as_ref() {
                if t <= *start || v < *a {
                    return fail(
                        "timing trim: expected increasing times and nondecreasing progress",
                    );
                }
                let dt = t - start;
                while next_edge < waves.edges.len() {
                    let u = waves.edges[next_edge] / waves.span;
                    if u > v {
                        break;
                    }
                    let (mut l, mut h) = (0., 1.);
                    for _ in 0..48 {
                        let m = (l + h) / 2.;
                        if *a + (v - a) * c.at(m, dt) >= u {
                            h = m
                        } else {
                            l = m
                        }
                    }
                    emit(next_edge, (start + h * dt).max(t0));
                    next_edge += 1;
                }
            } else {
                while next_edge < waves.edges.len() && waves.edges[next_edge] / waves.span <= v {
                    emit(next_edge, t0);
                    next_edge += 1;
                }
            }
            let mut k = key.clone();
            k["v"] = nums([v, 1.]);
            keys.push(k);
            prev = Some((t, v, curve));
        }
    }
    Ok(Draw {
        scale: obj([("keys", arr(keys))]),
        marks,
    })
}

pub(super) fn timing_marks(j: &J, trim: &J, t0: f64) -> R<BTreeMap<String, f64>> {
    Ok(draw(j, trim, t0, &waves(j)?)?.marks)
}

pub(super) fn timing(out: &mut Expanded, j: &J, s: &Design, trim: &J, t0: f64) -> R<()> {
    let data = waves(j)?;
    let progress = draw(j, trim, t0, &data)?;
    out.marks = progress.marks;
    let dx = |t: f64| (t / data.span - 0.5) * s.w;
    let dy = s.h / data.names.len() as f64;
    let mut lines = Vec::new();
    let mut first_clock = None;
    for (i, id) in data.names.iter().enumerate() {
        let y = (i as f64 + 0.5) * dy - s.h / 2.;
        if j["signals"].items()?[i]["clock"] != J::Null {
            first_clock.get_or_insert(y);
        }
        let x = -s.w / 2. - (id.len() as f64 * 0.32 + 0.75) * s.size;
        out.layers.push(label([x, y], id, s.size, &s.ink));
        out.anchors.insert(format!("signal.{id}"), [-s.w / 2., y]);
        let values = &data.samples[id];
        let level = |v: bool| y + dy * if v { -0.31 } else { 0.31 };
        let mut d = format!("M{} {}", -s.w / 2., level(values[0]));
        for k in 1..values.len() {
            if values[k] != values[k - 1] {
                write!(d, "H{}V{}", dx(data.times[k]), level(values[k])).unwrap();
            }
        }
        write!(d, "H{}", s.w / 2.).unwrap();
        lines.push(path(
            &d,
            if j["signals"].items()?[i]["of"] == J::Null {
                &s.ink
            } else {
                &s.accent
            },
            s.stroke,
        ));
    }
    for (i, &edge) in data.edges.iter().enumerate() {
        out.anchors.insert(
            format!("edge{}", i + 1),
            [dx(edge), first_clock.unwrap_or(0.)],
        );
    }
    if progress.scale == J::Null {
        out.layers.extend(lines)
    } else {
        out.layers.push(super::data::clip(
            lines,
            [s.w, s.h + s.stroke * 2.],
            progress.scale,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rising_edges_and_transparent_latches_use_simultaneous_values() -> R<()> {
        let j=parse(br#"{"signals":[{"name":"CLK","clock":{"period_s":1}},{"name":"D","bits":"01001001","step_s":0.25},{"name":"Q","of":["dff","D","CLK"]},{"name":"L","of":["latch","D","CLK"]},{"name":"X","of":["and",["not","L"],"Q"]}]}"#)?;
        let w = waves(&j)?;
        assert_eq!(w.span, 2.);
        assert_eq!(w.times, [0., 0.25, 0.5, 1., 1.25, 1.5, 1.75]);
        assert_eq!(
            w.samples["Q"],
            [false, false, false, true, true, true, true]
        );
        assert_eq!(
            w.samples["L"],
            [false, true, true, true, false, false, false]
        );
        assert_eq!(
            w.samples["X"],
            [false, false, false, false, true, true, true]
        );
        let trim = parse(br#"{"keys":[{"t":1,"v":0},{"t":4,"v":1}]}"#)?;
        let m = timing_marks(&j, &trim, 1.)?;
        assert_eq!(m["edge1"], 1.);
        assert!((m["edge2"] - 2.5).abs() < 1e-9);
        Ok(())
    }
}
