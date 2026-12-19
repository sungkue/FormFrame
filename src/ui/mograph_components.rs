//! Compile semantic layers into the same geometry and text as hand-authored layers.
#[path = "mograph_components_data.rs"]
mod data;
#[path = "mograph_components_logic.rs"]
mod logic;
#[path = "mograph_components_symbols.rs"]
mod symbols;

use super::check as fields;
use crate::{R, color, fail, json::*};
use std::collections::BTreeMap;

type Point = [f64; 2];

#[derive(Default)]
pub(super) struct Expanded {
    pub layers: Vec<J>,
    pub anchors: BTreeMap<String, Point>,
    pub anchor_keys: BTreeMap<String, J>,
    pub marks: BTreeMap<String, f64>,
}

struct Design {
    w: f64,
    h: f64,
    stroke: f64,
    size: f64,
    ink: J,
    paper: J,
    accent: J,
    palette: Vec<J>,
}

fn number(j: &J, key: &str, default: f64, min: f64, max: f64) -> R<f64> {
    let x = j[key].opt_f(default).map_err(|e| format!("{key}: {e}"))?;
    if !(min..=max).contains(&x) {
        return fail(&format!("{key}: expected {min}..{max}, got {x}"));
    }
    Ok(x)
}

fn string<'a>(j: &'a J, key: &str, default: &'a str) -> R<&'a str> {
    if j[key] == J::Null {
        return Ok(default);
    }
    let s = j[key].s().map_err(|e| format!("{key}: {e}"))?;
    if s.chars().count() > 4096 {
        return fail(&format!(
            "{key}: string exceeds the 4096-character text layer limit"
        ));
    }
    Ok(s)
}

fn name(j: &J) -> R<&str> {
    let s = j.s()?;
    if !(1..=64).contains(&s.len())
        || !s
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
    {
        return fail("expected a 1..64 character name using A-Z, a-z, digits, _ or -");
    }
    Ok(s)
}

fn paint(c: &J, default: &str, field: &str) -> R<J> {
    if *c == J::Null {
        return Ok(st(default));
    }
    Ok(nums(color::parse(c, color::Space::Srgb8, field)?))
}

fn path(d: &str, color: &J, width: f64) -> J {
    let mut p = obj([("path", st(d))]);
    if width == 0. {
        p["fill"] = color.clone()
    } else {
        p["stroke"] = obj([
            ("w", J::Num(width)),
            ("color", color.clone()),
            ("cap", st("round")),
            ("join", st("round")),
        ]);
    }
    p
}

fn segment([x, y]: Point, [u, v]: Point, color: &J, width: f64) -> J {
    path(&format!("M{x} {y}L{u} {v}"), color, width)
}

fn shape(kind: &str, pos: Point, [w, h]: Point, radius: f64, color: &J) -> J {
    let mut v = obj([("w", J::Num(w)), ("h", J::Num(h))]);
    if kind == "rect" {
        v["radius"] = J::Num(radius.min(w.min(h) / 2.))
    }
    obj([
        ("shape", obj([(kind, v)])),
        ("fill", color.clone()),
        ("offset", nums(pos)),
    ])
}

fn rect(pos: Point, size: Point, radius: f64, color: &J) -> J {
    shape("rect", pos, size, radius, color)
}

fn dot(pos: Point, d: f64, color: &J) -> J {
    shape("ellipse", pos, [d, d], 0., color)
}

fn label(pos: Point, text: &str, size: f64, color: &J) -> J {
    obj([
        ("text", st(text)),
        ("offset", nums(pos)),
        ("size", J::Num(size)),
        ("color", color.clone()),
        ("wrap", st("none")),
    ])
}

impl Design {
    fn parse(j: &J, kind: &str) -> R<Self> {
        let (keys, w, h) = match kind {
            "chart" => (
                "values labels x grow_s show_values min max unit palette kind keys curve stagger_s",
                0.8,
                0.38,
            ),
            "flow" => ("nodes edges dir", 1.1, 0.36),
            "gate" => ("kind inputs", 0.24, 0.16),
            "truth_table" => ("inputs out rows", 0.52, 0.38),
            "timing" => ("signals x_span_s draw_s", 0.9, 0.38),
            "icon" => ("kind", 0.1, 0.1),
            _ => match string(j, "kind", "phone")? {
                "window" | "browser" => ("kind title text progress layers", 0.84, 0.5),
                "card" => ("kind title text progress layers", 0.5, 0.28),
                "button" => ("kind text", 0.24, 0.072),
                "toggle" => ("kind active", 0.1, 0.05),
                "input" => ("kind text", 0.38, 0.072),
                "cursor" => ("kind active", 0.072, 0.072),
                "phone" => ("kind title text progress layers", 0.32, 0.64),
                k => return fail(&format!("unknown mockup kind {k}")),
            },
        };
        fields(
            j,
            &format!("w h ink paper accent stroke_w label_size {keys}"),
        )?;
        let w = number(j, "w", w, 0.001, 10.)?;
        let h = number(j, "h", if kind == "icon" { w } else { h }, 0.001, 10.)?;
        let stroke = number(
            j,
            "stroke_w",
            if kind == "icon" {
                w.min(h) / 12.
            } else {
                0.003f64.min(h.min(w) / 20.)
            },
            0.000001,
            1.,
        )?;
        let size = number(j, "label_size", 0.026f64.min(h * 0.4), 0.0001, 1.)?;
        let ink = paint(&j["ink"], "#182535", "ink")?;
        let paper = paint(&j["paper"], "#f4f7fb", "paper")?;
        let accent = paint(&j["accent"], "#316be8", "accent")?;
        let palette = if j["palette"] == J::Null {
            vec![
                accent.clone(),
                st("#10ad92"),
                st("#ffbb49"),
                st("#fe7065"),
                st("#934dec"),
                st("#23b3dc"),
            ]
        } else {
            let colors = j["palette"].items()?;
            if !(1..=128).contains(&colors.len()) {
                return fail("palette: expected 1..128 colors");
            }
            colors
                .iter()
                .map(|c| color::parse(c, color::Space::Srgb8, "palette").map(nums))
                .collect::<R<_>>()?
        };
        Ok(Self {
            w,
            h,
            stroke,
            size,
            ink,
            paper,
            accent,
            palette,
        })
    }
}

pub(super) fn marks(j: &J, t0: f64) -> R<BTreeMap<String, f64>> {
    if j["timing"] == J::Null {
        return Ok(BTreeMap::new());
    }
    logic::timing_marks(&j["timing"], &j["trim"], t0)
}

pub(super) fn expand(j: &J, t0: f64) -> R<Expanded> {
    let kind = [
        "chart",
        "flow",
        "gate",
        "truth_table",
        "timing",
        "mockup",
        "icon",
    ]
    .into_iter()
    .find(|&k| j[k] != J::Null)
    .ok_or("missing semantic component")?;
    let icon;
    let spec = if kind == "icon" && j[kind].s().is_ok() {
        icon = obj([("kind", j[kind].clone())]);
        &icon
    } else {
        &j[kind]
    };
    let style = Design::parse(spec, kind)?;
    let mut out = Expanded::default();
    match kind {
        "chart" => data::chart(&mut out, spec, &style, t0)?,
        "flow" => data::flow(&mut out, spec, &style)?,
        "gate" => logic::gate(&mut out, spec, &style)?,
        "truth_table" => logic::truth_table(&mut out, spec, &style)?,
        "timing" => logic::timing(&mut out, spec, &style, &j["trim"], t0)?,
        "mockup" => symbols::mockup(&mut out, spec, &style)?,
        _ => symbols::icon(&mut out, spec, &style)?,
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::vector::Vector;
    use super::*;

    fn geometry(layers: &[J]) -> R<()> {
        for layer in layers {
            if layer["group"] != J::Null {
                geometry(layer["group"]["layers"].items()?)?;
                if layer["mask"] != J::Null {
                    Vector::parse(&layer["mask"])?;
                }
            } else if layer["text"] == J::Null {
                Vector::parse(layer).map_err(|e| format!("{}: {e}", layer.dump()))?;
            }
        }
        Ok(())
    }

    #[test]
    fn semantic_layers_emit_vector_geometry_and_final_data_coordinates() -> R<()> {
        for &(k, _) in symbols::ICONS {
            geometry(&expand(&obj([("icon", st(k))]), 0.)?.layers)?;
        }
        for kind in [
            "and", "not", "or", "nand", "xor", "xnor", "nor", "buf", "latch_d", "dff",
        ] {
            let gate = expand(&obj([("gate", obj([("kind", st(kind))]))]), 0.)?;
            geometry(&gate.layers)?;
            assert_eq!(gate.anchors["out"], [0.12, 0.]);
        }
        for k in [
            "phone", "browser", "window", "card", "button", "toggle", "cursor", "input",
        ] {
            let mut v = obj([("kind", st(k))]);
            if matches!(k, "phone" | "browser" | "window" | "card") {
                v["progress"] = J::Num(0.7);
            }
            geometry(&expand(&obj([("mockup", v)]), 0.)?.layers)?;
        }
        for k in [
            "bar", "hbar", "line", "area", "scatter", "donut", "pie", "progress",
        ] {
            let values = if k == "progress" {
                nums([0.75])
            } else {
                nums([1., 2., 4.])
            };
            let c = obj([
                ("kind", st(k)),
                ("values", values),
                ("w", J::Num(1.)),
                ("h", J::Num(0.5)),
                ("grow_s", J::Num(1.)),
            ]);
            let chart = expand(&obj([("chart", c)]), 2.)?;
            geometry(&chart.layers)?;
            assert!(chart.anchors.contains_key("point0"));
            if matches!(k, "bar" | "hbar") {
                assert_eq!(chart.anchors["bar1"], [0., 0.]);
            }
            if k == "area" {
                assert_eq!(chart.anchors["point2"], [0.5, -0.25]);
            }
        }
        let flow = expand(
            &parse(br#"{"flow":{"nodes":[{"name":"a"},{"name":"b"}],"edges":[["a","b"]]}}"#)?,
            0.,
        )?;
        geometry(&flow.layers)?;
        assert!(flow.anchors["node.a"][0] < flow.anchors["node.b"][0]);
        let table = expand(
            &parse(br#"{"truth_table":{"inputs":["a","b"],"out":["xor","a","b"]}}"#)?,
            0.,
        )?;
        let outputs: Vec<_> = table
            .layers
            .iter()
            .filter(|x| x["color"] == st("#316be8"))
            .map(|x| x["text"].s().unwrap())
            .collect();
        assert_eq!(outputs, ["0", "1", "1", "0"]);
        let timing = expand(
            &parse(br#"{"timing":{"signals":[{"name":"CLK","clock":{}}],"draw_s":1}}"#)?,
            3.,
        )?;
        geometry(&timing.layers)?;
        assert_eq!(timing.marks["edge2"], 3.25);
        Ok(())
    }

    #[test]
    fn chart_motion_preserves_zero_categories_and_matches_anchor_times() -> R<()> {
        let series=expand(&parse(br#"{"chart":{"kind":"bar","w":0.8,"h":0.4,"min":0,"max":10,"values":[0,8],"keys":[{"t":2,"values":[10,4]},{"t":4,"kind":"line","values":[4,5]}],"show_values":true}}"#)?,0.)?;
        geometry(&series.layers)?;
        let mut p = super::super::Props::default();
        p.put("offset", &series.anchor_keys["point0"])?;
        assert_eq!(p.xy("offset", 0., [0.; 2]), [-0.2, 0.2]);
        assert_eq!(p.xy("offset", 1., [0.; 2]), [-0.2, 0.]);
        assert_eq!(p.xy("offset", 2., [0.; 2]), [-0.2, -0.2]);
        let children = series.layers[0]["group"]["layers"].items()?;
        assert_eq!(children[2]["counter"]["to"], J::Num(10.));
        assert_eq!(series.layers[1]["group"]["layers"].items()?.len(), 2);
        for k in ["area", "line", "hbar", "scatter", "donut", "pie"] {
            let mut spec =
                parse(br#"{"chart":{"values":[1,2,3],"keys":[{"t":2,"values":[4,3,1]}]}}"#)?;
            spec["chart"]["kind"] = st(k);
            let chart = expand(&spec, 0.)?;
            geometry(&chart.layers)?;
        }
        Ok(())
    }

    #[test]
    fn invalid_components_reject_bad_data_before_render() -> R<()> {
        for json in [
            r#"{"icon":"unknown"}"#,
            r#"{"chart":{"values":[]}}"#,
            r#"{"chart":{"kind":"pie","values":[0,0]}}"#,
            r#"{"chart":{"kind":"progress","values":[-1]}}"#,
            r#"{"chart":{"values":[2,8],"keys":[{"t":1,"values":[2]}]}}"#,
            r#"{"chart":{"grow_s":1,"values":[2,8],"keys":[{"t":0.8,"values":[1,2]}]}}"#,
            r#"{"chart":{"values":[1,3],"labels":["a"]}}"#,
            r#"{"flow":{"nodes":[{"name":"a"}],"edges":[["a","b"]]}}"#,
            r#"{"truth_table":{"inputs":["a"],"out":["not","b"]}}"#,
            r#"{"timing":{"signals":[{"name":"q","of":["dff","q","q"]}]}}"#,
            r#"{"timing":{"signals":[{"name":"clk","clock":{"period_s":0}}]}}"#,
            r#"{"timing":{"signals":[{"name":"a","bits":"012"}]}}"#,
            r#"{"mockup":{"kind":"phone","progres":0.3}}"#,
        ] {
            assert!(expand(&parse(json.as_bytes())?, 0.).is_err(), "{json}");
        }
        Ok(())
    }
}
