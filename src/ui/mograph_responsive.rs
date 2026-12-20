//! Resolve aspect-ratio overrides before typesetting, then pack measured layers once.
//! An entrance, an invisible key or a short-lived caption never changes its neighbours' slots.
use super::*;

const TEXT: &str =
    "font weight size color tracking wrap fit align line_height break max_width max_lines";
const THEME: &str = "ink paper accent stroke_w label_size";
const OPTIONS: &str = "direction gap line_gap padding align justify wrap w h";
type Pair = [f64; 2];

fn inherit(style: &mut J, over: &J) -> R<()> {
    if *over == J::Null {
        return Ok(());
    }
    check(over, &format!("{TEXT} {THEME} palette"))?;
    for (k, v) in over.obj()? {
        style[k] = v.clone();
    }
    Ok(())
}

fn defaults(j: &mut J, style: &J, keys: &str) {
    for k in keys.split_ascii_whitespace() {
        if j[k] == J::Null && style[k] != J::Null {
            j[k] = style[k].clone();
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    vertical: bool,
    wrap: bool,
    box_size: Pair,
    inner: Pair,
    gap: f64,
    line_gap: f64,
    align: f64,
    justify: usize,
}
impl Layout {
    fn parse(j: &J, available: Pair) -> R<Self> {
        let size = [
            bounded(&j["w"], available[0], 0.000001, 100.)?,
            bounded(&j["h"], available[1], 0.000001, 100.)?,
        ];
        let pad = match &j["padding"] {
            J::Null => [0.; 2],
            J::Num(v) => [*v; 2],
            v => v.numbers()?,
        };
        let inner = [size[0] - 2. * pad[0], size[1] - 2. * pad[1]];
        if pad.iter().any(|&v| v < 0.) || inner.iter().any(|&v| v <= 0.) {
            return fail("padding must be nonnegative and leave positive inner dimensions");
        }
        let gap = bounded(&j["gap"], 0., 0., 100.)?;
        Ok(Self {
            vertical: choice(&j["direction"], "row column")? == "column",
            wrap: boolean(&j["wrap"])?,
            box_size: size,
            inner,
            gap,
            line_gap: bounded(&j["line_gap"], gap, 0., 100.)?,
            align: match choice(&j["align"], "center start end")?.as_str() {
                "start" => 0.,
                "end" => 1.,
                _ => 0.5,
            },
            justify: match choice(
                &j["justify"],
                "center start end space_between space_around space_evenly",
            )?
            .as_str()
            {
                "start" => 1,
                "end" => 2,
                "space_between" => 3,
                "space_around" => 4,
                "space_evenly" => 5,
                _ => 0,
            },
        })
    }
    fn axes(&self, [x, y]: Pair) -> Pair {
        if self.vertical { [y, x] } else { [x, y] }
    }
}

fn resolve(group: &mut J, style: &mut J, aspect: f64, available: Pair) -> R<Pair> {
    group.obj()?;
    inherit(style, &group["style"])?;
    let layout = &mut group["layout"];
    if *layout == J::Null {
        return Ok(available);
    }
    check(layout, &format!("{OPTIONS} breakpoints"))?;
    let points = layout["breakpoints"].list()?;
    if points.len() > 64 {
        return fail("at most 64 layout breakpoints");
    }
    let mut selected = obj([]);
    for bp in points {
        check(bp, &format!("{OPTIONS} style min_aspect max_aspect"))?;
        let min = bounded(&bp["min_aspect"], 0., 0., 100.)?;
        let max = bounded(&bp["max_aspect"], 100., 0., 100.)?;
        if min > max {
            return fail("min_aspect exceeds max_aspect");
        }
        if (min..=max).contains(&aspect) {
            inherit(style, &bp["style"])?;
            for k in OPTIONS.split_ascii_whitespace() {
                if bp[k] != J::Null {
                    selected[k] = bp[k].clone()
                }
            }
        }
    }
    for (k, v) in selected.obj()? {
        layout[k] = v.clone()
    }
    let config = Layout::parse(layout, available)?;
    layout["w"] = J::Num(config.box_size[0]);
    layout["h"] = J::Num(config.box_size[1]);
    Ok(config.inner)
}

fn visit(
    layers: &mut J,
    style: &J,
    aspect: f64,
    safe_w: f64,
    available: Pair,
    in_layout: bool,
    path: &str,
) -> R<()> {
    let J::Arr(list) = layers else {
        return fail(&format!("{path}: expected layer array"));
    };
    for (i, j) in list.iter_mut().enumerate() {
        let id = format!("{path}.{i}");
        if j["text"] != J::Null {
            defaults(j, style, TEXT);
            if in_layout
                && j["max_width"] == J::Null
                && j["at"] == J::Null
                && j["path_follow"] == J::Null
            {
                j["max_width"] = J::Num(available[0] / safe_w);
            }
        }
        for kind in [
            "mockup",
            "chart",
            "gate",
            "flow",
            "truth_table",
            "timing",
            "icon",
        ] {
            if j[kind] == J::Null {
                continue;
            }
            if kind == "icon" && j[kind].s().is_ok() && *style != obj([]) {
                j[kind] = obj([("kind", j[kind].clone())]);
            }
            if j[kind].obj().is_ok() {
                defaults(&mut j[kind], style, THEME);
                if kind == "chart" {
                    defaults(&mut j[kind], style, "palette")
                }
            }
        }
        if j["group"] != J::Null {
            let group = &mut j["group"];
            let mut inherited = style.clone();
            let inner = resolve(group, &mut inherited, aspect, available)
                .map_err(|e| format!("{id}.group: {e}"))?;
            let pack = group["layout"] != J::Null;
            visit(
                &mut group["layers"],
                &inherited,
                aspect,
                safe_w,
                inner,
                pack,
                &format!("{id}.group.layers"),
            )?;
        }
        if j["_layers"] != J::Null {
            visit(
                &mut j["_layers"],
                style,
                aspect,
                safe_w,
                available,
                in_layout,
                &format!("{id}.use"),
            )?;
        }
        if j["mockup"]["layers"] != J::Null {
            visit(
                &mut j["mockup"]["layers"],
                style,
                aspect,
                safe_w,
                available,
                false,
                &format!("{id}.mockup.layers"),
            )?;
        }
    }
    Ok(())
}

pub(super) fn prepare(layers: &J, w: usize, h: usize, safe: [f32; 4]) -> R<J> {
    if *layers == J::Null {
        return Ok(J::Null);
    }
    let safe_size = [
        (safe[2] - safe[0]) as f64 / h as f64,
        (safe[3] - safe[1]) as f64 / h as f64,
    ];
    let mut list = layers.clone();
    visit(
        &mut list,
        &obj([]),
        w as f64 / h as f64,
        safe_size[0],
        safe_size,
        false,
        "ui.layers",
    )?;
    Ok(list)
}

fn intrinsic(g: &Graph, i: usize, root: bool) -> Rect {
    let l = &g.nodes[i];
    let b = match &l.content {
        Content::Vector(v) => l
            .repeat
            .iter()
            .fold(EMPTY, |r, (m, _)| union(r, m.rect(v.bounds()))),
        Content::Text(t) => t.rest(),
        Content::Image { rect, .. } => *rect,
        Content::Group(kids) => kids
            .iter()
            .fold(EMPTY, |r, &k| union(r, intrinsic(g, k, false))),
    };
    if !valid(b) {
        return EMPTY;
    }
    let at = l.p.xy("at", l.own_end, [0.5, 0.5]);
    let pos = if root {
        l.p.xy("offset", l.own_end, [0., 0.]).map(|x| -x)
    } else {
        [
            (at[0] - 0.5) * (g.safe[2] - g.safe[0]) / g.h as f64,
            (at[1] - 0.5) * (g.safe[3] - g.safe[1]) / g.h as f64,
        ]
    };
    let measured = l.p.matrix(l.own_end, l.anchor, b, pos, 0.).rect(b);
    if valid(measured) { measured } else { b }
}

fn translate(v: &J, delta: Pair) -> R<J> {
    let move_by = |p: &J| -> R<J> {
        let [x, y] = p.numbers()?;
        Ok(nums([x + delta[0], y + delta[1]]))
    };
    if *v == J::Null {
        return Ok(nums(delta));
    }
    let mut offset = v.clone();
    if let J::Obj(_) = &offset
        && let J::Arr(keys) = &mut offset["keys"]
    {
        for key in keys {
            key["v"] = move_by(&key["v"])?;
        }
        Ok(offset)
    } else {
        move_by(v)
    }
}

struct Item {
    index: usize,
    bounds: Rect,
    size: Pair,
}
#[derive(Default)]
struct Line {
    items: Vec<Item>,
    extent: f64,
    breadth: f64,
}
impl Line {
    fn spacing(&self, justify: usize, available: f64) -> (f64, f64) {
        let space = available - self.extent;
        let n = self.items.len() as f64;
        match justify {
            1 => (0., 0.),
            2 => (space, 0.),
            3 if n > 1. && space > 0. => (0., space / (n - 1.)),
            4 if space > 0. => (space / n / 2., space / n),
            5 if space > 0. => (space / (n + 1.), space / (n + 1.)),
            _ => (space / 2., 0.),
        }
    }
}

pub(super) fn arrange(g: &mut Graph, group: &J, kids: &[usize]) -> R<()> {
    if group["layout"] == J::Null {
        return Ok(());
    }
    let cfg = Layout::parse(&group["layout"], [1., 1.])?;
    let [available, cross] = cfg.axes(cfg.inner);
    let specs = group["layers"].items()?;
    let mut lines = vec![Line::default()];
    for (index, &k) in kids.iter().enumerate() {
        let j = &specs[index];
        if j["at"] != J::Null || j["path_follow"] != J::Null || g.nodes[k].source {
            continue;
        }
        let b = intrinsic(g, k, true);
        if !valid(b) {
            continue;
        }
        let size = cfg.axes([b[2] - b[0], b[3] - b[1]]);
        let prev = lines.last().unwrap();
        if cfg.wrap && !prev.items.is_empty() && prev.extent + cfg.gap + size[0] > available + 1e-12
        {
            lines.push(Line::default());
        }
        let row = lines.last_mut().unwrap();
        if !row.items.is_empty() {
            row.extent += cfg.gap;
        }
        row.extent += size[0];
        row.breadth = row.breadth.max(size[1]);
        row.items.push(Item {
            index,
            bounds: b,
            size,
        });
    }
    let height =
        lines.iter().map(|l| l.breadth).sum::<f64>() + cfg.line_gap * (lines.len() - 1) as f64;
    let mut y = -cross / 2. + (cross - height) * cfg.align;
    for row in &lines {
        let (inset, extra) = row.spacing(cfg.justify, available);
        let mut x = -available / 2. + inset;
        for item in &row.items {
            let index = item.index;
            let [u, v] = cfg.axes([x, y + (row.breadth - item.size[1]) * cfg.align]);
            let delta = [u - item.bounds[0], v - item.bounds[1]];
            let offset = translate(&specs[index]["offset"], delta)?;
            g.nodes[kids[index]].p.put("offset", &offset)?;
            x += item.size[0] + cfg.gap + extra;
        }
        y += row.breadth + cfg.line_gap;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_uses_intrinsic_widths_breakpoints_and_authored_offsets() -> R<()> {
        let ui=parse(br#"{"layers":[{"group":{"style":{"size":0.04,"color":[4,8,12]},
        "layout":{"w":0.55,"gap":0.04,"padding":0.025,"wrap":true,"line_gap":0.06,
                  "breakpoints":[{"max_aspect":1,"direction":"column","style":{"size":0.025}}]},
        "layers":[
          {"shape":{"rect":{"w":0.2,"h":0.1}}},
          {"shape":{"rect":{"w":0.25,"h":0.1}},"offset":{"keys":[{"t":0,"v":[0,0.06]},{"t":1,"v":[0,0]}]}},
          {"shape":{"rect":{"w":0.12,"h":0.1}}},
          {"text":"X","at":[0.5,0.5],"color":[0,0,0]}
        ]}}]}"#)?;
        let build =
            |w, h| Graph::parse(&ui, w, h, 24., [0., 0., w as f32, h as f32], false, 8 << 20);
        let landscape = build(400, 200)?.unwrap();
        let portrait = build(200, 400)?.unwrap();
        let a = landscape.states(1.);
        let b = portrait.states(1.);
        let near = |x: f64, y: f64| assert!((x - y).abs() < 1e-8, "{x} != {y}");
        near(a[2].b[0] - a[1].b[2], 0.04 * 200.);
        near(a[3].b[1] - a[1].b[3], 0.06 * 200.);
        near(landscape.states(0.)[2].b[1] - a[2].b[1], 0.06 * 200.);
        near(b[2].b[1] - b[1].b[3], 0.04 * 400.);
        near(b[3].b[1] - b[2].b[3], 0.04 * 400.);
        let resolved = prepare(&ui["layers"], 200, 400, [0., 0., 200., 400.])?;
        let text = &resolved.items()?[0]["group"]["layers"].items()?[3];
        assert_eq!(text["size"], J::Num(0.025));
        assert_eq!(text["color"], nums([0.; 3]));
        Ok(())
    }

    #[test]
    fn invalid_padding_and_inverted_aspect_ranges_are_rejected() -> R<()> {
        for layout in [
            r#"{"w":0.4,"padding":[0.2,0]}"#,
            r#"{"breakpoints":[{"min_aspect":2,"max_aspect":1}]}"#,
        ] {
            let layers = arr([obj([(
                "group",
                obj([("layout", parse(layout.as_bytes())?), ("layers", arr([]))]),
            )])]);
            assert!(prepare(&layers, 400, 200, [0., 0., 400., 200.]).is_err());
        }
        Ok(())
    }
}
