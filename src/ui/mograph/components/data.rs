use super::super::Curve;
use super::*;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

fn tween(start: f64, duration: f64, from: J, to: J, curve: &J) -> J {
    obj([(
        "keys",
        arr([
            obj([("t", J::Num(start)), ("v", from), ("curve", curve.clone())]),
            obj([("t", J::Num(start + duration)), ("v", to)]),
        ]),
    )])
}

fn reveal(j: &mut J, start: f64, duration: f64, curve: &J) {
    if duration > 0. {
        j["opacity"] = tween(start, duration, J::Num(0.), J::Num(1.), curve);
    }
}

fn data(a: &J, n: usize, key: &str) -> R<Vec<f64>> {
    let values = a.items()?;
    if values.len() != n {
        return fail(&format!("{key}: expected {n} entries"));
    }
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = v.f()?;
            if x.abs() > 1e100 || !x.is_finite() {
                return fail(&format!("{key}.{i}: magnitude exceeds 1e100"));
            }
            Ok(x)
        })
        .collect()
}

fn limits(v: &[f64]) -> [f64; 2] {
    v.iter()
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], &x| {
            [lo.min(x), hi.max(x)]
        })
}

fn arc(r: f64, start: f64, end: f64, stroke: f64, color: &J) -> J {
    let at = |t: f64| [r * t.cos(), r * t.sin()];
    let [x, y] = at(start);
    let mut d = format!("M{x} {y}");
    for t in [(start + end) / 2., end] {
        let [x, y] = at(t);
        write!(d, "A{r} {r} 0 0 1 {x} {y}").unwrap();
    }
    let mut p = path(&d, color, stroke);
    p["stroke"]["cap"] = st("butt");
    p
}

pub(super) fn chart(out: &mut Expanded, j: &J, s: &Design, t0: f64) -> R<()> {
    let changes = j["keys"].list()?;
    if changes.is_empty() {
        if j["keys"] != J::Null {
            return fail("chart.keys: expected one or more changes");
        }
        return plot(out, j, s, t0, None);
    }
    sequence(out, j, s, t0, changes)
}

fn plot(
    out: &mut Expanded,
    j: &J,
    s: &Design,
    t0: f64,
    mut amounts: Option<&mut BTreeMap<usize, f64>>,
) -> R<()> {
    let k = string(j, "kind", "bar")?;
    let ring = matches!(k, "donut" | "pie" | "progress");
    let horizontal = k == "hbar";
    let bar = horizontal || k == "bar";
    if !ring && !bar && !matches!(k, "line" | "area" | "scatter") {
        return fail("chart.kind: expected bar, hbar, line, scatter, area, donut, pie or progress");
    }
    let n = j["values"].items()?.len();
    if !(1..=128).contains(&n) || n < 2 && matches!(k, "line" | "area") || k == "progress" && n != 1
    {
        return fail(
            "chart.values: expected 1 for progress, 2..128 for line/area, 1..128 elsewhere",
        );
    }
    let values = data(&j["values"], n, "values")?;
    let labels = j["labels"].list()?;
    if j["labels"] != J::Null && labels.len() != n {
        return fail("chart.labels: count must match values");
    }
    let unit = string(j, "unit", "")?;
    let show = j["show_values"] != J::Null && j["show_values"].flag()?;
    let dur = number(j, "grow_s", 0., 0., 86400.)?;
    let delay = number(j, "stagger_s", 0., 0., 86400.)?;
    if delay > 0. && (!(bar || k == "scatter") || dur == 0.) {
        return fail("chart.stagger_s: expected bar, hbar or scatter with grow_s");
    }
    let curve = &j["curve"];
    check_curve(curve)?;
    let x = if j["x"] == J::Null {
        (0..n).map(|i| i as f64).collect()
    } else {
        if bar || ring {
            return fail("chart.x: only line, area and scatter take x values");
        }
        data(&j["x"], n, "x")?
    };
    if matches!(k, "line" | "area") && x.windows(2).any(|p| p[1] <= p[0]) {
        return fail("chart.x: line and area require increasing x values");
    }
    let [left, right] = limits(&x);
    let [low, high] = limits(&values);
    let mut lo = number(
        j,
        "min",
        if k == "progress" { 0. } else { low.min(0.) },
        -1e100,
        1e100,
    )?;
    let mut hi = number(j, "max", high.max(0.), -1e100, 1e100)?;
    if k == "progress" && j["max"] == J::Null {
        hi = 1.
    }
    if hi == lo && j["max"] == J::Null && j["min"] == J::Null {
        lo = 0.;
        hi = 1.;
    }
    if hi <= lo || lo > low || hi < high {
        return fail("chart: min < max must include every value");
    }
    let total = values.iter().sum::<f64>();
    if ring
        && k != "progress"
        && (total <= 0. || low < 0. || j["min"] != J::Null || j["max"] != J::Null)
    {
        return fail("chart: pie/donut require nonnegative values, positive total, no min/max");
    }
    let (w, h) = (s.w, s.h);
    let range = hi - lo;
    let baseline = (-lo / range).clamp(0., 1.);
    let step = if horizontal { h } else { w } / n as f64;
    let radius = w.min(h) / 2.;
    let stroke = match k {
        "pie" => radius,
        "progress" => radius * 0.22,
        _ => radius * 0.34,
    };
    let r = radius - stroke / 2.;
    let mut fraction = 0f64;
    if k == "progress" {
        out.layers
            .push(arc(r, -FRAC_PI_2, TAU - FRAC_PI_2, stroke, &s.paper));
    } else if !ring {
        let axis = if horizontal {
            let x = (baseline - 0.5) * w;
            segment([x, -h / 2.], [x, h / 2.], &s.ink, s.stroke * 0.6)
        } else {
            let y = (0.5 - baseline) * h;
            segment([-w / 2., y], [w / 2., y], &s.ink, s.stroke * 0.6)
        };
        out.layers.push(axis);
    }
    let mut curve = String::new();
    let mut front = Vec::new();
    for (i, &value) in values.iter().enumerate() {
        let start = t0 + delay * i as f64;
        let color = if ring || j["palette"] != J::Null {
            &s.palette[i % s.palette.len()]
        } else {
            &s.accent
        };
        let u = (value - lo) / range;
        let (point, legend, value_pos);
        if ring {
            let part = if k == "progress" { u } else { value / total };
            let begin = TAU * fraction - FRAC_PI_2;
            let end = TAU * (fraction + part) - FRAC_PI_2;
            let mid = (begin + end) / 2.;
            let radial = |a: f64, d: f64| [d * a.cos(), d * a.sin()];
            point = radial(if k == "progress" { end } else { mid }, r);
            if amounts.is_some() {
                let mut sector = arc(r, -FRAC_PI_2, TAU - FRAC_PI_2, stroke, color);
                sector["trim"] = obj([
                    ("start", J::Num(fraction.min(1.))),
                    ("end", J::Num((fraction + part).min(1.))),
                ]);
                out.layers.push(sector);
            } else if part > 0. {
                let mut sector = arc(r, begin, end, stroke, color);
                if dur > 0. && t0 + dur * (fraction + part) > t0 + dur * fraction {
                    sector["trim"] = tween(
                        t0 + dur * fraction,
                        dur * part,
                        J::Num(0.),
                        J::Num(1.),
                        &j["curve"],
                    );
                }
                out.layers.push(sector);
            }
            if k == "progress" {
                legend = [0., if show { s.size * 0.65 } else { 0. }];
                value_pos = [
                    0.,
                    if labels.is_empty() {
                        0.
                    } else {
                        -s.size * 0.65
                    },
                ];
            } else {
                legend = radial(mid, radius + 1.4 * s.size);
                value_pos = point;
            }
            fraction += part;
            out.anchors.insert(format!("slice{i}"), point);
        } else if bar {
            let p = (i as f64 + 0.5) * step;
            let mid = (baseline + u) * 0.5;
            let sign = if u < baseline { -1. } else { 1. };
            let (pos, size, base, from);
            if horizontal {
                point = [(u - 0.5) * w, p - h / 2.];
                pos = [(mid - 0.5) * w, point[1]];
                size = [(u - baseline).abs() * w, step * 0.68];
                base = [(baseline - 0.5) * w, point[1]];
                from = [0., 1.];
                legend = [-w / 2. - 2. * s.size, point[1]];
                value_pos = [point[0] + sign * 1.6 * s.size, point[1]];
            } else {
                point = [p - w / 2., (0.5 - u) * h];
                pos = [point[0], (0.5 - mid) * h];
                size = [step * 0.68, (u - baseline).abs() * h];
                base = [point[0], (0.5 - baseline) * h];
                from = [1., 0.];
                legend = [point[0], h / 2. + s.size];
                value_pos = [point[0], point[1] - sign * s.size];
            }
            if amounts.is_some() {
                let mut b = rect(
                    pos,
                    if horizontal {
                        [w, size[1]]
                    } else {
                        [size[0], h]
                    },
                    step * 0.065,
                    color,
                );
                b["scale"] = nums(if horizontal {
                    [u - baseline, 1.]
                } else {
                    [1., u - baseline]
                });
                out.layers.push(b);
            } else if u != baseline {
                let mut b = rect(pos, size, step * 0.065, color);
                if dur > 0. {
                    b["offset"] = tween(start, dur, nums(base), nums(pos), &j["curve"]);
                    b["scale"] = tween(start, dur, nums(from), nums([1., 1.]), &j["curve"]);
                    let track = tween(start, dur, nums(base), nums(point), &j["curve"]);
                    for prefix in ["bar", "point"] {
                        out.anchor_keys
                            .insert(format!("{prefix}{i}"), track.clone());
                    }
                }
                out.layers.push(b);
            }
            out.anchors.insert(format!("bar{i}"), point);
        } else {
            let x = if left == right {
                0.
            } else {
                ((x[i] - left) / (right - left) - 0.5) * w
            };
            let y = (0.5 - u) * h;
            point = [x, y];
            legend = [x, h / 2. + s.size];
            value_pos = [x, y - s.size];
            write!(curve, "{}{x} {y}", if i == 0 { "M" } else { "L" }).unwrap();
            let mut marker = dot(
                point,
                s.stroke * if k == "scatter" { 4. } else { 2.6 },
                color,
            );
            if k == "scatter" {
                reveal(&mut marker, start, dur, &j["curve"]);
            }
            front.push(marker);
        }
        out.anchors.insert(format!("point{i}"), point);
        if let Some(v) = labels.get(i) {
            let text = v.s()?;
            if text.len() > 512 {
                return fail("chart.labels: maximum 512 bytes per label");
            }
            if !text.is_empty() {
                out.layers.push(label(legend, text, s.size, &s.ink));
            }
        }
        if show {
            let mut amount = label(value_pos, &format!("{value}{unit}"), s.size, &s.ink);
            reveal(&mut amount, start, dur, &j["curve"]);
            if let Some(values) = amounts.as_deref_mut() {
                values.insert(out.layers.len(), value);
            }
            out.layers.push(amount);
        }
    }
    if matches!(k, "area" | "line") {
        let mut series = Vec::new();
        if k == "area" {
            let y = (0.5 - baseline) * h;
            let mut area = path(
                &format!("{curve}L{} {y}L{} {y}Z", w / 2., -w / 2.),
                &s.accent,
                0.,
            );
            area["opacity"] = J::Num(0.24);
            series.push(area);
        }
        series.push(path(&curve, &s.accent, s.stroke));
        series.extend(front);
        if dur > 0. {
            let pad = s.stroke * 2.;
            out.layers.push(clip(
                series,
                [w + pad * 2., h + pad * 2.],
                tween(t0, dur, nums([0., 1.]), nums([1., 1.]), &j["curve"]),
            ));
        } else {
            out.layers.extend(series);
        }
    } else {
        out.layers.extend(front);
    }
    Ok(())
}

fn check_curve(j: &J) -> R<()> {
    Curve::parse(j)?;
    // Values, labels, morph progress and the mark attached to a point must agree.
    if matches!(j.s(), Ok("anticipate" | "back_out" | "spline"))
        || j["spring"] != J::Null
        || j.numbers::<4>()
            .is_ok_and(|[_, a, _, b]| !(0.0..=1.).contains(&a) || !(0.0..=1.).contains(&b))
    {
        return fail("chart.curve: use a non-overshooting curve for data interpolation");
    }
    Ok(())
}

struct Dataset {
    kind: String,
    values: Vec<f64>,
    t: f64,
    curve: J,
    drawing: Expanded,
    amounts: BTreeMap<usize, f64>,
}

fn cartesian(kind: &str) -> bool {
    !matches!(kind, "pie" | "donut" | "progress")
}

fn read_series(j: &J, t0: f64, changes: &[J]) -> R<Vec<Dataset>> {
    let n = j["values"].items()?.len();
    if !(1..=128).contains(&n) || changes.len() > 32 || (changes.len() + 1) * n > 1024 {
        return fail("chart: maximum 32 changes and 1024 data cells");
    }
    let growth = number(j, "grow_s", 0., 0., 86400.)?;
    let stagger = number(j, "stagger_s", 0., 0., 86400.)?;
    let start = t0 + stagger * (n - 1) as f64 + growth;
    if start > 1e7 || (growth == 0. && stagger > 0.) {
        return fail("chart: invalid growth duration or stagger");
    }
    let mut sets = Vec::new();
    let mut kind = string(j, "kind", "bar")?;
    let mut t = start;
    for (i, entry) in std::iter::once(j).chain(changes).enumerate() {
        if i > 0 {
            fields(entry, "t kind values curve")?;
            let next = entry["t"].f()?;
            if next <= t || next > 1e7 {
                return fail(&format!(
                    "chart.keys.{}.t: expected an increasing time after {t}",
                    i - 1
                ));
            }
            t = next;
            kind = string(entry, "kind", kind)?;
        }
        let curve = if entry["curve"] == J::Null {
            &j["curve"]
        } else {
            &entry["curve"]
        };
        check_curve(curve)?;
        sets.push(Dataset {
            kind: kind.into(),
            values: data(&entry["values"], n, "chart.values")?,
            t,
            curve: curve.clone(),
            drawing: Expanded::default(),
            amounts: BTreeMap::new(),
        });
    }
    Ok(sets)
}

fn group(layers: Vec<J>) -> J {
    obj([("group", obj([("layers", arr(layers))]))])
}

fn interpolate(a: &Dataset, b: &Dataset, unit: &str) -> R<J> {
    let dt = b.t - a.t;
    let transition = |v: J, w: J| tween(a.t, dt, v, w, &a.curve);
    if a.kind != b.kind {
        let mut old = group(a.drawing.layers.clone());
        let mut new = group(b.drawing.layers.clone());
        old["opacity"] = transition(J::Num(1.), J::Num(0.));
        new["opacity"] = transition(J::Num(0.), J::Num(1.));
        return Ok(group(vec![old, new]));
    }
    if a.drawing.layers.len() != b.drawing.layers.len() {
        return fail("chart: inconsistent geometry across keys");
    }
    let mut rows = a.drawing.layers.clone();
    for (index, (layer, target)) in rows.iter_mut().zip(&b.drawing.layers).enumerate() {
        for k in ["offset", "scale"] {
            if layer[k] != target[k] {
                layer[k] = transition(layer[k].clone(), target[k].clone())
            }
        }
        if layer["path"] != target["path"] {
            layer["morph"] = obj([
                ("d", target["path"].clone()),
                ("progress", transition(J::Num(0.), J::Num(1.))),
            ]);
        }
        for k in ["start", "end"] {
            if layer["trim"][k] != target["trim"][k] {
                layer["trim"][k] = transition(layer["trim"][k].clone(), target["trim"][k].clone());
            }
        }
        if let Some(&from) = a.amounts.get(&index) {
            let to = b.amounts[&index];
            if from != to {
                let precision = |v: f64| v.to_string().split_once('.').map_or(0, |(_, s)| s.len());
                let digits = precision(from).max(precision(to));
                if digits > 6 || unit.contains(['{', '}']) {
                    return fail(
                        "animated value labels take at most 6 decimals and a unit without braces",
                    );
                }
                layer["text"] = st("");
                layer["counter"] = obj([
                    ("from", J::Num(from)),
                    ("to", J::Num(to)),
                    ("dur_s", J::Num(dt)),
                    ("curve", a.curve.clone()),
                    ("format", st(&format!("{{:.{digits}}}{unit}"))),
                ]);
            }
        }
    }
    Ok(group(rows))
}

fn sequence(out: &mut Expanded, j: &J, s: &Design, t0: f64, changes: &[J]) -> R<()> {
    let mut sets = read_series(j, t0, changes)?;
    let mut frame = j.clone();
    frame["keys"] = J::Null;
    let unit = string(j, "unit", "")?;
    let (mut low, mut high) = (0f64, 0f64);
    for set in sets.iter().filter(|x| cartesian(&x.kind)) {
        let [a, b] = limits(&set.values);
        low = low.min(a);
        high = high.max(b);
    }
    if low == high {
        high = 1.;
    }
    let mut entrance = Expanded::default();
    for (index, set) in sets.iter_mut().enumerate() {
        frame["kind"] = st(&set.kind);
        frame["values"] = nums(set.values.iter().copied());
        frame["min"] = if cartesian(&set.kind) && j["min"] == J::Null {
            J::Num(low)
        } else {
            j["min"].clone()
        };
        frame["max"] = if cartesian(&set.kind) && j["max"] == J::Null {
            J::Num(high)
        } else {
            j["max"].clone()
        };
        if index == 0 && set.t > t0 {
            plot(&mut entrance, &frame, s, t0, None)?;
            let mut first = group(std::mem::take(&mut entrance.layers));
            first["t1"] = J::Num(set.t);
            out.layers.push(first);
        }
        frame["grow_s"] = J::Null;
        frame["stagger_s"] = J::Null;
        plot(&mut set.drawing, &frame, s, set.t, Some(&mut set.amounts))?;
    }
    for (i, pair) in sets.windows(2).enumerate() {
        let [a, b] = pair else { unreachable!() };
        let mut section = interpolate(a, b, unit)?;
        section["t0"] = J::Num(a.t);
        if i + 2 < sets.len() {
            section["t1"] = J::Num(b.t);
        }
        out.layers.push(section);
    }
    // Array index is the stable category identity, including across a chart type dissolve.
    for i in 0..sets[0].values.len() {
        let id = format!("point{i}");
        let mut keys = entrance
            .anchor_keys
            .get(&id)
            .map(|j| j["keys"].items().unwrap().to_vec())
            .unwrap_or_default();
        if keys.last().is_some_and(|v| v["t"] == J::Num(sets[0].t)) {
            keys.pop();
        }
        for d in &sets {
            keys.push(obj([
                ("t", J::Num(d.t)),
                ("v", nums(d.drawing.anchors[&id])),
                ("curve", d.curve.clone()),
            ]));
        }
        let track = obj([("keys", arr(keys))]);
        for prefix in ["point", "bar", "slice"] {
            let k = format!("{prefix}{i}");
            if sets.iter().any(|d| d.drawing.anchors.contains_key(&k)) {
                out.anchors
                    .insert(k.clone(), sets.last().unwrap().drawing.anchors[&id]);
                out.anchor_keys.insert(k, track.clone());
            }
        }
    }
    Ok(())
}

pub(super) fn clip(layers: Vec<J>, [w, h]: Point, scale: J) -> J {
    let mut mask = obj([
        (
            "shape",
            obj([("rect", obj([("w", J::Num(w)), ("h", J::Num(h))]))]),
        ),
        ("offset", nums([-w / 2., 0.])),
    ]);
    mask["anchor"] = nums([0., 0.5]);
    mask["scale"] = scale;
    obj([("group", obj([("layers", arr(layers))])), ("mask", mask)])
}

pub(super) fn flow(out: &mut Expanded, j: &J, s: &Design) -> R<()> {
    let down = match string(j, "dir", "lr")? {
        "lr" => false,
        "tb" => true,
        _ => return fail("flow.dir: expected lr or tb"),
    };
    let nodes = j["nodes"].items()?;
    let n = nodes.len();
    let edges = j["edges"].list()?;
    if !(1..=64).contains(&n) || edges.len() > 128 {
        return fail("flow takes 1..64 nodes and up to 128 edges");
    }
    let mut names = BTreeMap::new();
    let mut titles = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        fields(node, "name text")?;
        let key = name(&node["name"])?;
        if key.bytes().all(|b| b.is_ascii_digit()) && key != i.to_string() {
            return fail("flow.nodes: numeric names must match the node index");
        }
        if names.insert(key, i).is_some() {
            return fail("flow.nodes: duplicate name");
        }
        titles.push(string(node, "text", key)?);
    }
    let mut incoming = vec![Vec::new(); n];
    let mut pairs = Vec::new();
    for edge in edges {
        let [a, b] = edge.items()? else {
            return fail("flow.edges: expected [source,target]");
        };
        let find = |v: &J| -> R<usize> {
            names
                .get(v.s()?)
                .copied()
                .ok_or_else(|| format!("flow.edges: no node {}", v.dump()).into())
        };
        let (a, b) = (find(a)?, find(b)?);
        if a == b || incoming[b].contains(&a) {
            return fail("flow.edges: self edge or duplicate edge");
        }
        incoming[b].push(a);
        pairs.push((a, b));
    }
    // Break cycles in input order, then order each rank by its parents' mean rank position.
    let mut rank = vec![None; n];
    for _ in nodes {
        let ready = |i: usize| incoming[i].iter().all(|&p| rank[p].is_some());
        let Some(i) = (0..n)
            .filter(|&i| rank[i].is_none())
            .min_by_key(|&i| !ready(i))
        else {
            break;
        };
        rank[i] = Some(
            incoming[i]
                .iter()
                .filter_map(|&p| rank[p])
                .max()
                .map_or(0usize, |r| r + 1),
        );
    }
    let mut columns = vec![Vec::new(); 1 + rank.iter().flatten().max().copied().unwrap_or(0)];
    for (i, r) in rank.into_iter().enumerate() {
        columns[r.unwrap_or(0)].push(i);
    }
    let (w, h) = if down { (s.h, s.w) } else { (s.w, s.h) };
    let dx = w / columns.len() as f64;
    let dy = h / columns.iter().map(Vec::len).max().unwrap_or(1) as f64;
    let mut positions = vec![[0., 0.]; n];
    let point = |x, y| if down { [y, x] } else { [x, y] };
    for (k, col) in columns.iter_mut().enumerate() {
        let mean = |i: usize| {
            incoming[i].iter().map(|&p| positions[p][1]).sum::<f64>()
                / incoming[i].len().max(1) as f64
        };
        col.sort_by(|&a, &b| mean(a).total_cmp(&mean(b)));
        for (i, &node) in col.iter().enumerate() {
            positions[node] = [
                (k as f64 + 0.5) * dx - w / 2.,
                ((i as f64 + 0.5) / col.len() as f64 - 0.5) * h,
            ];
        }
    }
    let a = dx * 0.33;
    let b = dy * 0.32;
    let arrow = (s.stroke * 3.5).min(dx * 0.09);
    for (from, to) in pairs {
        let [x, y] = positions[from];
        let [u, v] = positions[to];
        let sign = if u > x { 1. } else { -1. };
        let [x0, y0] = point(x + sign * a, y);
        let [x1, y1] = point(u - sign * a, v);
        let [ax, ay] = point((x + u) / 2., y);
        let [bx, by] = point((x + u) / 2., v);
        let [tx, ty] = point(u - sign * (a + arrow), v - arrow * 0.64);
        let [sx, sy] = point(u - sign * (a + arrow), v + arrow * 0.64);
        out.layers.push(path(
            &format!("M{x0} {y0}C{ax} {ay} {bx} {by} {x1} {y1}M{tx} {ty}L{x1} {y1}L{sx} {sy}"),
            &s.accent,
            s.stroke,
        ));
    }
    for (i, [x, y]) in positions.into_iter().enumerate() {
        let p = point(x, y);
        out.anchors.insert(format!("node.{i}"), p);
        out.anchors
            .insert(format!("node.{}", nodes[i]["name"].s()?), p);
        out.layers
            .push(rect(p, point(2. * a, 2. * b), 0.14 * a.min(b), &s.paper));
        if !titles[i].is_empty() {
            out.layers.push(label(p, titles[i], s.size, &s.ink));
        }
    }
    Ok(())
}
