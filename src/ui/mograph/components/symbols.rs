use super::*;
use std::fmt::Write;

// These internal 24-unit paths use absolute coordinate pairs only.
pub(super) fn scale_path(d: &str, s: &Design) -> String {
    let mut out = String::new();
    let mut x = true;
    for token in d.split_ascii_whitespace() {
        if let Ok(v) = token.parse::<f64>() {
            let scale = if x { s.w } else { s.h };
            write!(out, " {}", (v - 12.) * scale / 24.).unwrap();
            x = !x;
        } else {
            out.push_str(token);
        }
    }
    out
}

pub(super) const ICONS: &[(&str, &str)] = &[
    ("check", "M 3 13 L 9 19 L 21 5"),
    ("close", "M 5 5 L 19 19 M 5 19 L 19 5"),
    ("plus", "M 3 12 L 21 12 M 12 3 L 12 21"),
    ("minus", "M 3 12 L 21 12"),
    ("menu", "M 3 5 L 21 5 M 3 12 L 21 12 M 3 19 L 21 19"),
    ("arrow_right", "M 3 12 L 21 12 M 14 5 L 21 12 L 14 19"),
    ("arrow_left", "M 21 12 L 3 12 M 10 5 L 3 12 L 10 19"),
    ("arrow_up", "M 12 21 L 12 3 M 5 10 L 12 3 L 19 10"),
    ("arrow_down", "M 12 3 L 12 21 M 5 14 L 12 21 L 19 14"),
    ("chevron", "M 9 4 L 17 12 L 9 20"),
    (
        "download",
        "M 12 2 L 12 15 M 6 9 L 12 15 L 18 9 M 3 16 L 3 21 L 21 21 L 21 16",
    ),
    (
        "upload",
        "M 12 16 L 12 3 M 6 9 L 12 3 L 18 9 M 3 16 L 3 21 L 21 21 L 21 16",
    ),
    (
        "refresh",
        "M 21 10 C 19 -1 4 0 3 10 M 16 10 L 21 10 L 21 5 M 3 14 C 5 25 20 24 21 14 M 3 19 L 3 14 L 8 14",
    ),
    (
        "home",
        "M 2 11 L 12 2 L 22 11 M 5 9 L 5 21 L 10 21 L 10 15 L 14 15 L 14 21 L 19 21 L 19 9",
    ),
    (
        "search",
        "M 10 3 C 19 3 19 17 10 17 C 1 17 1 3 10 3 Z M 15 15 L 22 22",
    ),
    (
        "user",
        "M 12 2 C 18 2 18 11 12 11 C 6 11 6 2 12 2 Z M 3 21 C 3 12 21 12 21 21",
    ),
    ("mail", "M 3 5 L 21 5 L 21 19 L 3 19 Z M 3 6 L 12 13 L 21 6"),
    (
        "chat",
        "M 6 4 L 18 4 Q 21 4 21 7 L 21 14 Q 21 17 18 17 L 11 17 L 5 21 L 5 17 Q 3 17 3 14 L 3 7 Q 3 4 6 4 Z M 8 10 L 16 10",
    ),
    (
        "clock",
        "M 12 2 C 25 2 25 22 12 22 C -1 22 -1 2 12 2 Z M 12 6 L 12 12 L 16 15",
    ),
    (
        "calendar",
        "M 3 5 L 21 5 L 21 21 L 3 21 Z M 8 2 L 8 8 M 16 2 L 16 8 M 3 11 L 21 11",
    ),
    (
        "pin",
        "M 12 22 C 8 17 -4 3 12 2 C 28 3 16 17 12 22 Z M 12 7 C 16 7 16 13 12 13 C 8 13 8 7 12 7 Z",
    ),
    (
        "lock",
        "M 5 10 L 19 10 L 19 21 L 5 21 Z M 8 10 L 8 6 C 8 1 16 1 16 6 L 16 10 M 12 14 L 12 17",
    ),
    (
        "shield",
        "M 12 2 L 21 6 C 21 15 19 18 12 22 C 5 18 3 15 3 6 Z M 8 12 L 11 15 L 16 9",
    ),
    ("heart", "M 12 21 C -8 7 8 -2 12 7 C 16 -2 32 7 12 21 Z"),
    (
        "star",
        "M 12 2 L 15 9 L 22 9 L 16 14 L 18 21 L 12 17 L 6 21 L 8 14 L 2 9 L 9 9 Z",
    ),
    ("play", "M 6 3 L 21 12 L 6 21 Z"),
    ("pause", "M 8 4 L 8 20 M 16 4 L 16 20"),
    (
        "volume",
        "M 3 9 L 7 9 L 12 5 L 12 19 L 7 15 L 3 15 Z M 16 8 Q 20 12 16 16 M 19 4 Q 26 12 19 20",
    ),
    (
        "phone",
        "M 7 2 L 17 2 Q 19 2 19 5 L 19 19 Q 19 22 17 22 L 7 22 Q 5 22 5 19 L 5 5 Q 5 2 7 2 Z M 10 18 L 14 18",
    ),
    (
        "desktop",
        "M 2 4 L 22 4 L 22 17 L 2 17 Z M 12 17 L 12 21 M 7 21 L 17 21",
    ),
    (
        "cloud",
        "M 7 19 C 0 19 0 9 6 9 C 7 0 19 2 19 10 C 24 11 23 19 18 19 Z",
    ),
    ("bolt", "M 14 2 L 4 14 L 11 14 L 10 22 L 20 9 L 13 9 Z"),
    (
        "bulb",
        "M 9 17 C 9 13 5 13 5 9 C 5 0 19 0 19 9 C 19 13 15 13 15 17 Z M 10 21 L 14 21",
    ),
    (
        "chart",
        "M 3 3 L 3 21 L 22 21 M 8 16 L 8 11 M 13 16 L 13 4 M 18 16 L 18 8",
    ),
    (
        "trend",
        "M 2 18 L 9 10 L 13 14 L 22 5 M 15 5 L 22 5 L 22 12",
    ),
    (
        "card",
        "M 2 5 L 22 5 L 22 19 L 2 19 Z M 2 10 L 22 10 M 6 15 L 10 15",
    ),
    (
        "cart",
        "M 2 3 L 5 3 L 8 16 L 19 16 L 22 7 L 6 7 M 9 20 L 9.2 20 M 18 20 L 18.2 20",
    ),
    (
        "document",
        "M 5 2 L 14 2 L 19 7 L 19 22 L 5 22 Z M 14 2 L 14 7 L 19 7 M 9 12 L 15 12 M 9 17 L 13 17",
    ),
    ("folder", "M 2 5 L 9 5 L 12 8 L 22 8 L 22 20 L 2 20 Z"),
    (
        "layers",
        "M 12 2 L 22 7 L 12 12 L 2 7 Z M 2 12 L 12 17 L 22 12 M 2 17 L 12 22 L 22 17",
    ),
    (
        "cursor",
        "M 4 2 L 20 13 L 13 13 L 17 20 L 13 22 L 9 15 L 4 20 Z",
    ),
    (
        "warning",
        "M 12 3 L 22 21 L 2 21 Z M 12 9 L 12 14 M 12 17 L 12 17.2",
    ),
    (
        "bell",
        "M 3 17 Q 6 15 6 9 C 6 1 18 1 18 9 Q 18 15 21 17 Z M 10 20 Q 12 23 14 20",
    ),
    (
        "globe",
        "M 12 2 C 25 2 25 22 12 22 C -1 22 -1 2 12 2 Z M 12 2 C 6 6 6 18 12 22 C 18 18 18 6 12 2 Z M 3 12 L 21 12",
    ),
    (
        "database",
        "M 3 6 C 3 1 21 1 21 6 C 21 11 3 11 3 6 Z M 3 6 L 3 18 C 3 23 21 23 21 18 L 21 6 M 3 12 C 3 17 21 17 21 12",
    ),
    (
        "chip",
        "M 5 5 L 19 5 L 19 19 L 5 19 Z M 9 9 L 15 9 L 15 15 L 9 15 Z M 9 2 L 9 5 M 15 2 L 15 5 M 9 19 L 9 22 M 15 19 L 15 22 M 2 9 L 5 9 M 2 15 L 5 15 M 19 9 L 22 9 M 19 15 L 22 15",
    ),
];

fn symbol(k: &str, s: &Design) -> R<String> {
    let Some((_, d)) = ICONS.iter().find(|(name, _)| *name == k) else {
        return fail(&format!(
            "icon.kind: no icon '{k}', available: {}",
            ICONS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")
        ));
    };
    Ok(scale_path(d, s))
}

pub(super) fn icon(out: &mut Expanded, j: &J, s: &Design) -> R<()> {
    out.layers
        .push(path(&symbol(j["kind"].s()?, s)?, &s.ink, s.stroke));
    Ok(())
}

pub(super) fn mockup(out: &mut Expanded, j: &J, s: &Design) -> R<()> {
    let kind = string(j, "kind", "phone")?;
    let (w, h) = (s.w, s.h);
    let active = j["active"] != J::Null && j["active"].flag()?;
    let title = string(j, "title", "")?;
    let text = string(j, "text", "")?;
    let inset = (w.min(h) * 0.04).max(s.stroke).min(w.min(h) * 0.2);
    let radius = w.min(h) * 0.085;
    match kind {
        "cursor" => {
            let cursor = symbol("cursor", s)?;
            let tip = [-w / 3., -h * 10. / 24.];
            if active {
                out.layers.push(dot(tip, w * 0.55, &s.accent));
            }
            out.layers.push(path(&cursor, &s.ink, 0.));
            out.layers.push(path(&cursor, &s.paper, s.stroke));
            out.anchors.insert("tip".into(), tip);
        }
        "toggle" => {
            if w < h {
                return fail("toggle: expected w >= h");
            }
            out.layers.push(rect(
                [0., 0.],
                [w, h],
                h / 2.,
                if active { &s.accent } else { &s.ink },
            ));
            let p = [(w - h) * if active { 0.5 } else { -0.5 }, 0.];
            out.layers.push(dot(p, h * 0.78, &s.paper));
            out.anchors.insert("thumb".into(), p);
        }
        "input" | "button" => {
            let button = kind == "button";
            out.layers.push(rect(
                [0., 0.],
                [w, h],
                h * 0.2,
                if button { &s.accent } else { &s.paper },
            ));
            if !text.is_empty() {
                out.layers.push(label(
                    [0., 0.],
                    text,
                    s.size,
                    if button { &s.paper } else { &s.ink },
                ));
            }
        }
        _ => {
            let phone = kind == "phone";
            let window = matches!(kind, "browser" | "window");
            let border = if kind == "card" { 0. } else { inset };
            let inner_w = w - 2. * border;
            let inner_h = h - 2. * border;
            let inner_r = if window { radius * 0.5 } else { radius };
            if border > 0. {
                out.layers
                    .push(rect([0., 0.], [w, h], inner_r + inset, &s.ink));
            }
            out.layers
                .push(rect([0., 0.], [inner_w, inner_h], inner_r, &s.paper));
            let top = if window {
                inner_h * 0.14
            } else if phone {
                inner_h * 0.09
            } else {
                0.
            };
            let bottom = if phone { inner_h * 0.07 } else { 0. };
            let head = (top - inner_h) / 2.;
            if window {
                for i in 0..3 {
                    out.layers.push(dot(
                        [-inner_w / 2. + top * (0.52 + 0.45 * i as f64), head],
                        top * 0.24,
                        &s.ink,
                    ));
                }
                if kind == "browser" {
                    out.layers.push(rect(
                        [inner_w * 0.06, head],
                        [inner_w * 0.57, top * 0.62],
                        top * 0.18,
                        &st("#ffffff"),
                    ));
                }
                out.layers.push(segment(
                    [-inner_w / 2., head + top / 2.],
                    [inner_w / 2., head + top / 2.],
                    &s.ink,
                    s.stroke * 0.6,
                ));
            }
            if phone {
                out.layers
                    .push(rect([0., head], [inner_w * 0.34, top * 0.36], top, &s.ink));
                out.layers.push(rect(
                    [0., (inner_h - bottom) / 2.],
                    [inner_w * 0.36, bottom * 0.14],
                    bottom,
                    &s.ink,
                ));
            }
            let center = (top - bottom) / 2.;
            let screen_h = inner_h - top - bottom;
            let p = [0., center];
            out.anchors.insert("screen".into(), p);
            out.anchors
                .insert("top_left".into(), [-inner_w / 2., center - screen_h / 2.]);
            out.anchors.insert(
                "bottom_right".into(),
                [inner_w / 2., center + screen_h / 2.],
            );
            let mut content = Vec::new();
            if !title.is_empty() {
                let y = if window {
                    head
                } else {
                    center - screen_h * 0.26
                };
                out.layers.push(label([0., y], title, s.size, &s.ink));
                out.anchors.insert("title".into(), [0., y]);
            }
            if !text.is_empty() {
                content.push(label([0., 0.], text, s.size, &s.ink));
            }
            if j["progress"] != J::Null {
                let fraction = number(j, "progress", 0., 0., 1.)?;
                let y = screen_h * 0.28;
                let track_w = inner_w * 0.76;
                let track_h = screen_h * 0.044;
                let mut track = rect([0., y], [track_w, track_h], track_h, &s.ink);
                track["opacity"] = J::Num(0.14);
                content.push(track);
                if fraction > 0. {
                    content.push(rect(
                        [(fraction - 1.) * track_w / 2., y],
                        [fraction * track_w, track_h],
                        track_h,
                        &s.accent,
                    ));
                }
                out.anchors
                    .insert("progress".into(), [(fraction - 0.5) * track_w, center + y]);
            }
            let layers = j["layers"].list()?;
            if layers.len() > 256 {
                return fail("mockup.layers: maximum 256 children");
            }
            content.extend(layers.iter().cloned());
            if !content.is_empty() {
                let screen = obj([
                    ("w", J::Num(inner_w)),
                    ("h", J::Num(screen_h)),
                    ("radius", J::Num(if kind == "card" { inner_r } else { 0. })),
                ]);
                out.layers.push(obj([
                    ("offset", nums(p)),
                    ("group", obj([("layers", arr(content))])),
                    ("mask", obj([("shape", obj([("rect", screen)]))])),
                ]));
            }
        }
    }
    out.anchors.insert("center".into(), [0., 0.]);
    Ok(())
}
