use super::types::*;
use super::{kits, materials};
use crate::autorig::skeleton::opposite_name;
use crate::discovery::suggest_closest;
use crate::{J, R, V, fail_hint};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
#[path = "spec_route.rs"]
pub(crate) mod route;

const SHAPE_KEYS: [&str; 15] = [
    "box",
    "sphere",
    "cyl",
    "cone",
    "torus",
    "ring",
    "tube",
    "revolve",
    "loft",
    "sweep",
    "extrude2d",
    "skin",
    "shell",
    "pattern",
    "socket",
];

const PART_META_KEYS: [&str; 31] = [
    "shape",
    "shapes",
    "add",
    "item",
    "attach",
    "between",
    "on",
    "at",
    "pos",
    "move",
    "own",
    "align",
    "rot_deg",
    "rot",
    "scale",
    "pivot",
    "mat",
    "color",
    "srgb",
    "metallic",
    "roughness",
    "deform",
    "parent_bone",
    "crease_deg",
    "slice",
    "finish",
    "mirror",
    "flip",
    "kit",
    "name",
    "id",
];

const HUMAN_JOINTS: [&str; 22] = [
    "pelvis",
    "spine",
    "chest",
    "neck",
    "head",
    "head_tip",
    "upper_arm.L",
    "upper_arm.R",
    "forearm.L",
    "forearm.R",
    "hand.L",
    "hand.R",
    "hand_tip.L",
    "hand_tip.R",
    "thigh.L",
    "thigh.R",
    "shin.L",
    "shin.R",
    "foot.L",
    "foot.R",
    "toe.L",
    "toe.R",
];

pub fn is_known_joint_name(s: &str) -> bool {
    HUMAN_JOINTS.contains(&s)
}

pub fn parse_anchor_ref(raw: &str, ctx: &str) -> R<AnchorRef> {
    let raw = raw.trim();
    if raw.is_empty() {
        return fail_hint(
            format!("{ctx}: empty anchor reference"),
            "Use '<part_or_joint>.<anchor>' such as 'head.top', 'upper_arm.L.head', or 'grip.center'.",
        );
    }
    let (base, param) = raw
        .split_once('@')
        .map_or((raw, None), |(a, b)| (a.trim(), Some(b.trim())));
    if base.is_empty() || param.is_some_and(str::is_empty) {
        return fail_hint(
            format!("{ctx}: invalid anchor reference {raw:?}"),
            "Use '<target>.<anchor>' or '<target>@<0..1>', e.g. 'head.top', 'helmet_bowl.rim@0.5', or 'shin.L@0.4'.",
        );
    }
    let split = match base.rfind('.') {
        Some(i) if matches!(&base[i + 1..], "L" | "R") => base[..i].rfind('.'),
        other => other,
    };
    let (target, mut anchor) = split.map_or_else(
        || (base, String::from("origin")),
        |i| (&base[..i], base[i + 1..].to_owned()),
    );
    if let Some(t) = param {
        anchor = if anchor == "origin" {
            format!("@{t}")
        } else {
            format!("{anchor}@{t}")
        };
    }
    if target.is_empty() || anchor.is_empty() {
        return fail_hint(
            format!("{ctx}: invalid anchor reference {raw:?}"),
            "Use '<part_or_joint>.<anchor>' such as 'head.top'.",
        );
    }
    Ok(AnchorRef {
        raw: raw.to_owned(),
        target: target.to_owned(),
        anchor,
    })
}

fn opt_len(u: &UnitContext, j: &J, default: f64, ctx: &str) -> R<f64> {
    if *j == J::Null {
        Ok(default)
    } else {
        Ok(u.parse_len(j, ctx)?.0)
    }
}

fn opt_pos_len(u: &UnitContext, j: &J, default: f64, ctx: &str) -> R<f64> {
    if *j == J::Null {
        Ok(default)
    } else {
        u.parse_pos_len(j, ctx)
    }
}

fn dir_or(j: &J, default: Dir, ctx: &str) -> R<Dir> {
    if *j == J::Null {
        Ok(default)
    } else {
        let Some(s) = j.s().ok() else {
            return fail_hint(
                format!("{ctx}: direction must be a string"),
                "Use one of: up, down, front, back, left, right, out, in.",
            );
        };
        Dir::parse(s, ctx)
    }
}

fn point2(u: &UnitContext, j: &J, ctx: &str) -> R<[f64; 2]> {
    let Ok(a) = j.items() else {
        return fail_hint(
            format!("{ctx}: expected [x, y] coordinate pair"),
            "Write 2D coordinates as two lengths, e.g. [\"2cm\", \"5cm\"] or [0, \"0.3hd\"].",
        );
    };
    if a.len() != 2 {
        return fail_hint(
            format!("{ctx}: expected 2 coordinates, got {}", a.len()),
            "Use [x, y] with exactly 2 elements.",
        );
    }
    Ok([u.parse_len(&a[0], ctx)?.0, u.parse_len(&a[1], ctx)?.0])
}

fn parse_path3(u: &UnitContext, j: &J, ctx: &str) -> R<Vec<V>> {
    let Ok(items) = j.items() else {
        return fail_hint(
            format!("{ctx}: expected an array of 3D points"),
            "Provide at least 2 3D points, e.g. [[0, 0, 0], [0, \"20cm\", \"4cm\"]].",
        );
    };
    if items.len() < 2 {
        return fail_hint(
            format!("{ctx}: path needs at least 2 points, got {}", items.len()),
            "Add at least a start and end 3D point.",
        );
    }
    items
        .iter()
        .enumerate()
        .map(|(i, p)| u.parse_vec3(p, &format!("{ctx}[{i}]")))
        .collect()
}

fn parse_section2d(u: &UnitContext, j: &J, ctx: &str) -> R<Vec<[f64; 2]>> {
    match j {
        J::Arr(a) => {
            if a.len() < 3 {
                return fail_hint(
                    format!("{ctx}: 2D polygon needs at least 3 points, got {}", a.len()),
                    "Provide at least 3 [x, y] vertices or a section shape like \"ellipse 3cm 1.6cm\".",
                );
            }
            a.iter()
                .enumerate()
                .map(|(i, p)| point2(u, p, &format!("{ctx}[{i}]")))
                .collect()
        }
        J::Str(s) => {
            let words: Vec<&str> = s.split_whitespace().collect();
            let Some(&kind) = words.first() else {
                return fail_hint(
                    format!("{ctx}: empty section string"),
                    "Use e.g. \"ellipse 3cm 1.6cm\", \"circle 2cm\", \"rect 4cm 2cm\", or \"diamond 5cm 1.2cm\".",
                );
            };
            match kind {
                "circle" => {
                    if words.len() != 2 {
                        return fail_hint(
                            format!(
                                "{ctx}: 'circle' expects 1 size ('circle <diameter_or_2r>'), got {s:?}"
                            ),
                            "Example: \"circle 3cm\" or {\"kind\": \"circle\", \"r\": \"1.5cm\"}.",
                        );
                    }
                    let d = u.parse_pos_len(&J::Str(words[1].into()), ctx)?;
                    Ok(make_ellipse(d * 0.5, d * 0.5, 32))
                }
                "ellipse" => {
                    if words.len() != 3 {
                        return fail_hint(
                            format!(
                                "{ctx}: 'ellipse' expects 2 sizes ('ellipse <w> <d>'), got {s:?}"
                            ),
                            "Example: \"ellipse 2.6cm 1.6cm\".",
                        );
                    }
                    let w = u.parse_pos_len(&J::Str(words[1].into()), ctx)?;
                    let d = u.parse_pos_len(&J::Str(words[2].into()), ctx)?;
                    Ok(make_ellipse(w * 0.5, d * 0.5, 32))
                }
                "rect" => {
                    if words.len() != 3 {
                        return fail_hint(
                            format!("{ctx}: 'rect' expects 2 sizes ('rect <w> <d>'), got {s:?}"),
                            "Example: \"rect 4cm 1.5cm\".",
                        );
                    }
                    let w = u.parse_pos_len(&J::Str(words[1].into()), ctx)?;
                    let d = u.parse_pos_len(&J::Str(words[2].into()), ctx)?;
                    Ok(make_rect(w, d, 0.0))
                }
                "diamond" => {
                    if !(3..=4).contains(&words.len()) {
                        return fail_hint(
                            format!(
                                "{ctx}: 'diamond' expects 2 or 3 sizes ('diamond <w> <d> [fuller]'), got {s:?}"
                            ),
                            "Example: \"diamond 6cm 1.2cm\" or \"diamond 6cm 1.2cm 4mm\".",
                        );
                    }
                    let w = u.parse_pos_len(&J::Str(words[1].into()), ctx)?;
                    let d = u.parse_pos_len(&J::Str(words[2].into()), ctx)?;
                    let fuller = if words.len() == 4 {
                        Some(u.parse_nonneg_len(&J::Str(words[3].into()), ctx)?)
                    } else {
                        None
                    };
                    Ok(make_diamond(w, d, fuller))
                }
                "regular" => {
                    if words.len() != 3 {
                        return fail_hint(
                            format!("{ctx}: 'regular' expects 'regular <r> <sides>', got {s:?}"),
                            "Example: \"regular 3cm 6\".",
                        );
                    }
                    let r = u.parse_pos_len(&J::Str(words[1].into()), ctx)?;
                    let sides = words[2]
                        .parse::<usize>()
                        .ok()
                        .filter(|&n| n >= 3)
                        .ok_or_else(|| {
                            Box::new(crate::HintError {
                                error: format!("{ctx}: regular polygon sides must be integer >= 3"),
                                hint: "Example: \"regular 3cm 6\".".into(),
                                did_you_mean: None,
                            })
                                as Box<dyn std::error::Error + Send + Sync>
                        })?;
                    Ok(make_regular(r, sides))
                }
                other => fail_hint(
                    format!("{ctx}: unknown section shorthand {other:?}"),
                    "Supported section shorthands: ellipse, circle, rect, diamond, regular (or an explicit [[x,y], ...] polygon).",
                ),
            }
        }
        J::Obj(o) => {
            let kind = if let Some(J::Str(k)) = o.get("kind") {
                k.as_str()
            } else if let Some(k) = ["ellipse", "circle", "rect", "diamond", "regular"]
                .into_iter()
                .find(|&k| o.contains_key(k))
            {
                if let Some(sub) = o.get(k)
                    && (sub.items().is_ok() || sub.s().is_ok())
                {
                    let s = match sub {
                        J::Str(rest) => format!("{k} {rest}"),
                        J::Arr(vals) => {
                            let parts: Vec<String> = vals
                                .iter()
                                .map(|v| v.s().map(str::to_owned).unwrap_or_else(|_| v.dump()))
                                .collect();
                            format!("{k} {}", parts.join(" "))
                        }
                        _ => k.to_owned(),
                    };
                    return parse_section2d(u, &J::Str(s), ctx);
                }
                k
            } else {
                return fail_hint(
                    format!("{ctx}: section object missing 'kind'"),
                    "Set \"kind\" to one of: ellipse, circle, rect, diamond, regular.",
                );
            };
            let segs = j["segs"].opt_u(32)?.max(6);
            match kind {
                "circle" => {
                    let r = if j["r"] != J::Null {
                        u.parse_pos_len(&j["r"], &format!("{ctx}.r"))?
                    } else {
                        u.parse_pos_len(&j["w"], &format!("{ctx}.w"))? * 0.5
                    };
                    Ok(make_ellipse(r, r, segs))
                }
                "ellipse" => {
                    let rx = if j["rx"] != J::Null {
                        u.parse_pos_len(&j["rx"], &format!("{ctx}.rx"))?
                    } else {
                        u.parse_pos_len(&j["w"], &format!("{ctx}.w"))? * 0.5
                    };
                    let rz = if j["rz"] != J::Null {
                        u.parse_pos_len(&j["rz"], &format!("{ctx}.rz"))?
                    } else if j["ry"] != J::Null {
                        u.parse_pos_len(&j["ry"], &format!("{ctx}.ry"))?
                    } else {
                        u.parse_pos_len(&j["d"], &format!("{ctx}.d"))? * 0.5
                    };
                    Ok(make_ellipse(rx, rz, segs))
                }
                "rect" => {
                    let w = u.parse_pos_len(&j["w"], &format!("{ctx}.w"))?;
                    let d = if j["d"] != J::Null {
                        u.parse_pos_len(&j["d"], &format!("{ctx}.d"))?
                    } else {
                        u.parse_pos_len(&j["h"], &format!("{ctx}.h"))?
                    };
                    let bev = opt_len(u, &j["bevel"], 0.0, &format!("{ctx}.bevel"))?;
                    Ok(make_rect(w, d, bev))
                }
                "diamond" => {
                    let w = u.parse_pos_len(&j["w"], &format!("{ctx}.w"))?;
                    let d = if j["d"] != J::Null {
                        u.parse_pos_len(&j["d"], &format!("{ctx}.d"))?
                    } else {
                        u.parse_pos_len(&j["t"], &format!("{ctx}.t"))?
                    };
                    let fuller = if j["fuller"] != J::Null {
                        Some(u.parse_nonneg_len(&j["fuller"], &format!("{ctx}.fuller"))?)
                    } else {
                        None
                    };
                    Ok(make_diamond(w, d, fuller))
                }
                "regular" => {
                    let r = u.parse_pos_len(&j["r"], &format!("{ctx}.r"))?;
                    let sides = j["sides"].opt_u(6)?;
                    if sides < 3 {
                        return fail_hint(
                            format!("{ctx}.sides must be >= 3"),
                            "Use at least 3 sides for a regular polygon.",
                        );
                    }
                    Ok(make_regular(r, sides))
                }
                other => fail_hint(
                    format!("{ctx}: unknown section kind {other:?}"),
                    "Choose section kind from: ellipse, circle, rect, diamond, regular.",
                ),
            }
        }
        _ => fail_hint(
            format!("{ctx}: invalid 2D section"),
            "Provide [[x, y], ...] points, a section object {\"kind\": \"ellipse\", ...}, or shorthand \"ellipse 3cm 1.6cm\".",
        ),
    }
}

fn make_ellipse(rx: f64, rz: f64, segs: usize) -> Vec<[f64; 2]> {
    (0..segs)
        .map(|i| {
            let a = i as f64 * TAU / segs as f64;
            [rx * a.cos(), rz * a.sin()]
        })
        .collect()
}

fn make_regular(r: f64, sides: usize) -> Vec<[f64; 2]> {
    (0..sides)
        .map(|i| {
            let a = i as f64 * TAU / sides as f64;
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

fn make_rect(w: f64, d: f64, bevel: f64) -> Vec<[f64; 2]> {
    let (hw, hd) = (w * 0.5, d * 0.5);
    let b = bevel.clamp(0.0, hw.min(hd) * 0.49);
    if b <= 1e-9 {
        vec![[-hw, -hd], [hw, -hd], [hw, hd], [-hw, hd]]
    } else {
        vec![
            [-hw + b, -hd],
            [hw - b, -hd],
            [hw, -hd + b],
            [hw, hd - b],
            [hw - b, hd],
            [-hw + b, hd],
            [-hw, hd - b],
            [-hw, -hd + b],
        ]
    }
}

fn make_diamond(w: f64, d: f64, fuller: Option<f64>) -> Vec<[f64; 2]> {
    let (hw, hd) = (w * 0.5, d * 0.5);
    if let Some(f_depth) = fuller {
        let fh = (hd - f_depth).clamp(hd * 0.15, hd);
        vec![
            [hw, 0.0],
            [0.52 * hw, hd],
            [0.24 * hw, hd],
            [0.0, fh],
            [-0.24 * hw, hd],
            [-0.52 * hw, hd],
            [-hw, 0.0],
            [-0.52 * hw, -hd],
            [-0.24 * hw, -hd],
            [0.0, -fh],
            [0.24 * hw, -hd],
            [0.52 * hw, -hd],
        ]
    } else {
        vec![[hw, 0.0], [0.0, hd], [-hw, 0.0], [0.0, -hd]]
    }
}

fn resample_section(points: &[[f64; 2]], n: usize) -> R<Vec<[f64; 2]>> {
    if points.len() < 3 {
        return fail_hint(
            "2D section needs at least 3 vertices",
            "Provide a closed 2D polygon with at least 3 points.",
        );
    }
    if points.len() == n {
        return Ok(points.to_vec());
    }
    let mut cum = Vec::with_capacity(points.len() + 1);
    cum.push(0.0);
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        cum.push(cum[i] + (b[0] - a[0]).hypot(b[1] - a[1]));
    }
    let total = *cum.last().unwrap();
    if total <= 1e-12 {
        return fail_hint(
            "2D section has zero perimeter",
            "Use distinct 2D coordinates with positive width/depth.",
        );
    }
    Ok((0..n)
        .map(|i| {
            let d = total * i as f64 / n as f64;
            let k = (0..points.len())
                .find(|&k| cum[k + 1] >= d)
                .unwrap_or(points.len() - 1);
            let span = (cum[k + 1] - cum[k]).max(1e-15);
            let t = ((d - cum[k]) / span).clamp(0.0, 1.0);
            let a = points[k];
            let b = points[(k + 1) % points.len()];
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect())
}

pub fn parse_region_bound(u: &UnitContext, v: &J, ctx: &str) -> R<RegionBound> {
    match v {
        J::Num(n) if n.is_finite() => return Ok(RegionBound::WorldY(*n)),
        J::Str(_) => {}
        _ => {
            return fail_hint(
                format!("{ctx}: expected a height length or anchor bound"),
                "Examples: \"neck\", \"shin.L@0.4\", \"pelvis@-0.8hd\", \"coat.end@-4cm\", or \"50cm\".",
            );
        }
    }
    // Pure length string like "50cm", "0.3H", "1.2hd", "0"?
    if let Ok(len) = u.parse_len(v, ctx) {
        return Ok(RegionBound::WorldY(len.0));
    }
    let s = v.s()?.trim();
    if let Some((base, after_at)) = s.split_once('@') {
        let after_at = after_at.trim();
        // Ratio 0..=1 without unit suffix -> interpolation along bone/part!
        if after_at.parse::<f64>().is_ok() {
            return Ok(RegionBound::AnchorOffset {
                anchor: parse_anchor_ref(s, ctx)?,
                dy: 0.0,
            });
        }
        // Unit offset like "pelvis@-0.8hd" or "coat.end@-4cm"
        let dy = u
            .parse_len(&J::Str(after_at.to_owned()), ctx)
            .map_err(|_| {
                Box::new(crate::HintError {
                    error: format!("{ctx}: invalid region offset {after_at:?} in {s:?}"),
                    hint: "After '@', write either a 0..1 ratio (e.g. 'shin.L@0.4') or a length with unit (e.g. 'pelvis@-0.8hd', 'coat.end@-4cm').".into(),
                    did_you_mean: None,
                }) as Box<dyn std::error::Error + Send + Sync>
            })?
            .0;
        return Ok(RegionBound::AnchorOffset {
            anchor: parse_anchor_ref(base, ctx)?,
            dy,
        });
    }
    // Check trailing "+3cm" or "-4cm" attached to an anchor
    if let Some(idx) = s[1..].rfind(['+', '-']).map(|i| i + 1)
        && let Ok(dy) = u.parse_len(&J::Str(s[idx..].to_owned()), ctx)
    {
        return Ok(RegionBound::AnchorOffset {
            anchor: parse_anchor_ref(&s[..idx], ctx)?,
            dy: dy.0,
        });
    }
    Ok(RegionBound::AnchorOffset {
        anchor: parse_anchor_ref(s, ctx)?,
        dy: 0.0,
    })
}

fn parse_sink(u: &UnitContext, v: &J, ctx: &str) -> R<SinkSpec> {
    match v {
        J::Null => Ok(SinkSpec::Fraction(0.0)),
        J::Num(x) if x.is_finite() => Ok(SinkSpec::Fraction(*x)),
        J::Str(_) => Ok(SinkSpec::Meters(u.parse_len(v, ctx)?.0)),
        _ => fail_hint(
            format!(
                "{ctx}: sink must be a fraction number (e.g. 0.35) or length string (e.g. \"3mm\")"
            ),
            "Use 0.35 to sink 35% of item height, or \"3mm\" for an exact depth.",
        ),
    }
}

fn parse_shell_opening(u: &UnitContext, v: &J, ctx: &str) -> R<ShellOpening> {
    let target = if v["slit"] != J::Null {
        ("slit", &v["slit"])
    } else if v["box"] != J::Null {
        ("box", &v["box"])
    } else if v["cyl"] != J::Null {
        ("cyl", &v["cyl"])
    } else if let Ok(k) = v["kind"].s() {
        (k, v)
    } else if v["width"] != J::Null {
        ("slit", v)
    } else {
        return fail_hint(
            format!("{ctx}: unrecognized shell opening"),
            "Specify opening as {\"dir\": \"front\", \"width\": \"4.5cm\", \"from\"?: ..., \"to\"?: ...}, {\"box\": ...}, or {\"cyl\": ...}.",
        );
    };
    match target.0 {
        "slit" => {
            let o = target.1;
            let dir = dir_or(&o["dir"], Dir::Front, &format!("{ctx}.dir"))?;
            let width = u.parse_pos_len(&o["width"], &format!("{ctx}.width"))?;
            let from = if o["from"] == J::Null {
                None
            } else {
                Some(parse_region_bound(u, &o["from"], &format!("{ctx}.from"))?)
            };
            let to = if o["to"] == J::Null {
                None
            } else {
                Some(parse_region_bound(u, &o["to"], &format!("{ctx}.to"))?)
            };
            Ok(ShellOpening::Slit {
                dir,
                width,
                from,
                to,
            })
        }
        "box" => {
            let o = target.1;
            let size = u.parse_vec3(&o["size"], &format!("{ctx}.size"))?.a();
            let center = if o["center"] == J::Null {
                None
            } else {
                Some(u.parse_vec3(&o["center"], &format!("{ctx}.center"))?)
            };
            let anchor = if o["anchor"] == J::Null {
                None
            } else {
                Some(parse_anchor_ref(
                    o["anchor"].s()?,
                    &format!("{ctx}.anchor"),
                )?)
            };
            Ok(ShellOpening::Box {
                center,
                anchor,
                size,
            })
        }
        "cyl" => {
            let o = target.1;
            let r = u.parse_pos_len(&o["r"], &format!("{ctx}.r"))?;
            let length = opt_pos_len(
                u,
                if o["length"] != J::Null {
                    &o["length"]
                } else {
                    &o["h"]
                },
                1.0,
                &format!("{ctx}.length"),
            )?;
            let axis = dir_or(&o["axis"], Dir::Front, &format!("{ctx}.axis"))?;
            let center = if o["center"] == J::Null {
                None
            } else {
                Some(u.parse_vec3(&o["center"], &format!("{ctx}.center"))?)
            };
            let anchor = if o["anchor"] == J::Null {
                None
            } else {
                Some(parse_anchor_ref(
                    o["anchor"].s()?,
                    &format!("{ctx}.anchor"),
                )?)
            };
            Ok(ShellOpening::Cyl {
                center,
                anchor,
                axis,
                r,
                length,
            })
        }
        other => fail_hint(
            format!("{ctx}: unknown opening kind {other:?}"),
            "Supported shell opening kinds: slit, box, cyl.",
        ),
    }
}

fn find_single_shape<'a>(j: &'a J, ctx: &str) -> R<(&'static str, &'a J)> {
    let nested = &j["shape"];
    let mut found = Vec::new();
    for &k in &SHAPE_KEYS {
        if j[k] != J::Null {
            found.push((k, &j[k]));
        }
        if nested[k] != J::Null {
            found.push((k, &nested[k]));
        }
    }
    if found.is_empty() {
        return fail_hint(
            format!("{ctx}: missing shape definition"),
            format!("Add exactly one shape key: {}.", SHAPE_KEYS.join(", ")),
        );
    }
    if found.len() > 1 {
        let names: Vec<&str> = found.iter().map(|(k, _)| *k).collect();
        return fail_hint(
            format!("{ctx}: multiple shapes specified ({})", names.join(", ")),
            "Each part in 'parts' defines one shape; split extra geometry into separate named parts connected with 'attach'.",
        );
    }
    Ok(found[0])
}

fn check_shape_keys(j: &J, allowed: &[&str], ctx: &str) -> R<()> {
    if let Ok(o) = j.obj() {
        for k in o.keys() {
            if !allowed.contains(&k.as_str()) {
                let sugg = suggest_closest(k, allowed.iter().copied())
                    .map(|s| format!("Did you mean '{s}'? "))
                    .unwrap_or_default();
                return fail_hint(
                    format!("{ctx}: unknown shape option {k:?}"),
                    format!("{sugg}Allowed options: [{}].", allowed.join(", ")),
                );
            }
        }
    }
    Ok(())
}

fn parse_part_shape(j: &J, u: &UnitContext, ctx: &str) -> R<ShapeSpec> {
    if j["shapes"] != J::Null {
        let items_j = j["shapes"].items()?;
        if items_j.is_empty() {
            return fail_hint(
                format!("{ctx}.shapes is empty"),
                "Provide at least one sub-shape object in 'shapes'.",
            );
        }
        let mut items = Vec::with_capacity(items_j.len());
        for (i, sj) in items_j.iter().enumerate() {
            let sctx = format!("{ctx}.shapes[{i}]");
            let (sk, sdata) = find_single_shape(sj, &sctx)?;
            let sh = parse_shape_inner(sk, sdata, sj, u, &sctx, 32, 16)?;
            let pos_j = if sj["pos"] != J::Null {
                &sj["pos"]
            } else if sj["move"] != J::Null {
                &sj["move"]
            } else {
                &sj["at"]
            };
            let pos = if *pos_j == J::Null {
                V::default()
            } else {
                u.parse_vec3(pos_j, &format!("{sctx}.pos"))?
            };
            let rot_j = if sj["rot_deg"] != J::Null {
                &sj["rot_deg"]
            } else {
                &sj["rot"]
            };
            let rot_deg = if *rot_j == J::Null {
                None
            } else {
                Some(rot_j.numbers()?)
            };
            let scale = if sj["scale"] == J::Null {
                [1.0; 3]
            } else {
                sj["scale"].numbers()?
            };
            items.push(SubShape {
                shape: sh,
                pos,
                rot_deg,
                scale,
            });
        }
        return Ok(ShapeSpec::Compound { items });
    }

    let nested = &j["shape"];
    let mut found = Vec::new();
    for &k in &SHAPE_KEYS {
        if j[k] != J::Null {
            found.push((k, &j[k]));
        }
        if nested[k] != J::Null {
            found.push((k, &nested[k]));
        }
    }
    if found.is_empty() {
        return fail_hint(
            format!("{ctx}: missing shape definition"),
            format!(
                "Add a shape key ({}) or \"shapes\": [...].",
                SHAPE_KEYS.join(", ")
            ),
        );
    }
    if found.len() == 1 && j["add"] == J::Null {
        let (kind, sdata) = found[0];
        return parse_shape_inner(kind, sdata, j, u, ctx, 32, 16);
    }
    // Multiple shapes or `add: [...]` on one part -> auto-compose into `ShapeSpec::Compound`!
    let mut items = Vec::new();
    for (kind, sdata) in found {
        items.push(SubShape {
            shape: parse_shape_inner(kind, sdata, j, u, ctx, 32, 16)?,
            pos: V::default(),
            rot_deg: None,
            scale: [1.0; 3],
        });
    }
    if j["add"] != J::Null {
        for (i, sj) in j["add"].items()?.iter().enumerate() {
            let sctx = format!("{ctx}.add[{i}]");
            let (sk, sdata) = find_single_shape(sj, &sctx)?;
            let pos_j = if sj["pos"] != J::Null {
                &sj["pos"]
            } else if sj["move"] != J::Null {
                &sj["move"]
            } else {
                &sj["at"]
            };
            let pos = if *pos_j == J::Null {
                V::default()
            } else {
                u.parse_vec3(pos_j, &format!("{sctx}.pos"))?
            };
            let rot_j = if sj["rot_deg"] != J::Null {
                &sj["rot_deg"]
            } else {
                &sj["rot"]
            };
            items.push(SubShape {
                shape: parse_shape_inner(sk, sdata, sj, u, &sctx, 32, 16)?,
                pos,
                rot_deg: if *rot_j == J::Null {
                    None
                } else {
                    Some(rot_j.numbers()?)
                },
                scale: if sj["scale"] == J::Null {
                    [1.0; 3]
                } else {
                    sj["scale"].numbers()?
                },
            });
        }
    }
    Ok(ShapeSpec::Compound { items })
}

fn parse_shape_inner(
    kind: &str,
    j: &J,
    part_j: &J,
    u: &UnitContext,
    ctx: &str,
    default_segs: usize,
    default_rings: usize,
) -> R<ShapeSpec> {
    let allowed: &[&str] = match kind {
        "socket" => &[],
        "box" => &[
            "size", "w", "width", "h", "height", "d", "depth", "bevel", "segs", "segments",
        ],
        "sphere" => &["r", "radius", "scale", "segs", "segments", "rings"],
        "cyl" | "cone" => &[
            "r", "radius", "r_bottom", "r_top", "h", "height", "len", "length", "axis", "segs",
            "segments",
        ],
        "torus" => &[
            "r",
            "radius",
            "tube",
            "axis",
            "arc_deg",
            "segs",
            "segments",
            "tube_segs",
        ],
        "ring" => &[
            "r_outer", "r_inner", "h", "height", "len", "length", "axis", "segs", "segments",
        ],
        "tube" => &[
            "path",
            "points",
            "r",
            "radius",
            "r_start",
            "r_end",
            "segs",
            "segments",
            "cap",
            "avoid",
            "clearance",
        ],
        "revolve" => &[
            "profile",
            "points",
            "axis",
            "segs",
            "segments",
            "angle_deg",
            "scale",
        ],
        "loft" => &["along", "axis", "sections", "closed_caps"],
        "sweep" => &[
            "profile",
            "path",
            "points",
            "scale_end",
            "twist_deg",
            "closed_caps",
        ],
        "extrude2d" => &[
            "polygon",
            "points",
            "profile",
            "depth",
            "h",
            "height",
            "from",
            "to",
            "axis",
            "layer",
            "resolution",
            "canvas_h",
            "time_s",
        ],
        "skin" => &["radii", "blend", "voxel", "mirror", "max_tris"],
        "shell" => &[
            "of",
            "from",
            "to",
            "offset",
            "thickness",
            "flare",
            "openings",
            "voxel",
            "max_tris",
        ],
        "pattern" => &["rows", "grid", "along", "item"],
        _ => &[],
    };
    if !allowed.is_empty() || kind == "socket" {
        check_shape_keys(j, allowed, &format!("{ctx}.{kind}"))?;
    }
    let segs_j = if j["segs"] != J::Null {
        &j["segs"]
    } else {
        &j["segments"]
    };
    let segs = segs_j.opt_u(default_segs)?.max(3);
    fn r_field(j: &J) -> &J {
        if j["r"] != J::Null {
            &j["r"]
        } else {
            &j["radius"]
        }
    }
    fn h_field(j: &J) -> &J {
        if j["h"] != J::Null {
            &j["h"]
        } else if j["height"] != J::Null {
            &j["height"]
        } else if j["length"] != J::Null {
            &j["length"]
        } else {
            &j["len"]
        }
    }
    let axis = dir_or(&j["axis"], Dir::Up, &format!("{ctx}.axis"))?;
    Ok(match kind {
        "socket" => ShapeSpec::Socket,
        "box" => {
            let size = if j["size"] != J::Null {
                u.parse_vec3(&j["size"], &format!("{ctx}.box.size"))?.a()
            } else {
                let w_j = if j["w"] != J::Null {
                    &j["w"]
                } else {
                    &j["width"]
                };
                let h_j = h_field(j);
                let d_j = if j["d"] != J::Null {
                    &j["d"]
                } else {
                    &j["depth"]
                };
                if *w_j == J::Null || *h_j == J::Null || *d_j == J::Null {
                    return fail_hint(
                        format!("{ctx}.box: missing required 'size' (or w/h/d)"),
                        "Provide 3D box dimensions, e.g. \"box\": {\"size\": [\"8cm\", \"4cm\", \"2cm\"]}.",
                    );
                }
                [
                    u.parse_pos_len(w_j, &format!("{ctx}.box.w"))?,
                    u.parse_pos_len(h_j, &format!("{ctx}.box.h"))?,
                    u.parse_pos_len(d_j, &format!("{ctx}.box.d"))?,
                ]
            };
            if size.iter().any(|&s| s <= 0.0) {
                return fail_hint(
                    format!("{ctx}.box.size components must be > 0"),
                    "Use positive widths/heights/depths.",
                );
            }
            let bevel = match &j["bevel"] {
                J::Null => 0.0,
                J::Str(s) if s == "micro" => super::build::mesh::micro_bevel(size),
                b => u.parse_nonneg_len(b, &format!("{ctx}.box.bevel"))?,
            };
            let b_segs = if *segs_j == J::Null { 3 } else { segs };
            ShapeSpec::Box {
                size,
                bevel,
                segs: b_segs,
            }
        }
        "sphere" => ShapeSpec::Sphere {
            r: u.parse_pos_len(r_field(j), &format!("{ctx}.sphere.r"))?,
            scale: if j["scale"] == J::Null {
                [1.0; 3]
            } else {
                j["scale"].numbers()?
            },
            segs,
            rings: j["rings"].opt_u(default_rings)?.max(4),
        },
        "cyl" | "cone" => {
            let hj = h_field(j);
            if *hj == J::Null {
                return fail_hint(
                    format!("{ctx}.{kind}: missing required height 'h'"),
                    format!(
                        "Specify explicit height, e.g. \"{kind}\": {{\"r\": \"3cm\", \"h\": \"24cm\"}}."
                    ),
                );
            }
            let h = u.parse_pos_len(hj, &format!("{ctx}.{kind}.h"))?;
            let r_src = if j["r_bottom"] != J::Null {
                &j["r_bottom"]
            } else {
                r_field(j)
            };
            let rb = u.parse_pos_len(r_src, &format!("{ctx}.{kind}.r"))?;
            let rt = if j["r_top"] == J::Null {
                if kind == "cone" { 0.0 } else { rb }
            } else {
                u.parse_nonneg_len(&j["r_top"], &format!("{ctx}.{kind}.r_top"))?
            };
            if kind == "cyl" {
                ShapeSpec::Cyl {
                    r_bottom: rb,
                    r_top: rt,
                    h,
                    axis,
                    segs,
                }
            } else {
                ShapeSpec::Cone {
                    r_bottom: rb,
                    r_top: rt,
                    h,
                    axis,
                    segs,
                }
            }
        }
        "torus" => ShapeSpec::Torus {
            r: u.parse_pos_len(r_field(j), &format!("{ctx}.torus.r"))?,
            tube: u.parse_pos_len(&j["tube"], &format!("{ctx}.torus.tube"))?,
            axis,
            arc_deg: j["arc_deg"].opt_f(360.0)?,
            segs,
            tube_segs: j["tube_segs"].opt_u(default_rings.min(12))?.max(3),
        },
        "ring" => {
            let hj = h_field(j);
            if *hj == J::Null {
                return fail_hint(
                    format!("{ctx}.ring: missing required height 'h'"),
                    "Specify explicit height, e.g. \"ring\": {\"r_outer\": \"22cm\", \"r_inner\": \"18cm\", \"h\": \"6cm\"}.",
                );
            }
            let r_outer = u.parse_pos_len(&j["r_outer"], &format!("{ctx}.ring.r_outer"))?;
            let r_inner = u.parse_nonneg_len(&j["r_inner"], &format!("{ctx}.ring.r_inner"))?;
            if r_inner >= r_outer {
                return fail_hint(
                    format!(
                        "{ctx}.ring: r_inner ({r_inner}) must be smaller than r_outer ({r_outer})"
                    ),
                    "Ensure r_outer > r_inner.",
                );
            }
            ShapeSpec::Ring {
                r_outer,
                r_inner,
                h: u.parse_pos_len(hj, &format!("{ctx}.ring.h"))?,
                axis,
                segs,
            }
        }
        "tube" => {
            let path_j = if j["path"] != J::Null {
                &j["path"]
            } else {
                &j["points"]
            };
            let path = parse_path3(u, path_j, &format!("{ctx}.tube.path"))?;
            let r_src = if j["r_start"] != J::Null {
                &j["r_start"]
            } else {
                r_field(j)
            };
            let r_start = u.parse_pos_len(r_src, &format!("{ctx}.tube.r"))?;
            let r_end = if j["r_end"] == J::Null {
                r_start
            } else {
                u.parse_nonneg_len(&j["r_end"], &format!("{ctx}.tube.r_end"))?
            };
            let path = if j["avoid"] != J::Null {
                let gap = if j["clearance"] == J::Null {
                    0.
                } else {
                    u.parse_nonneg_len(&j["clearance"], ctx)?
                };
                route::detour(u, path, &j["avoid"], r_start.max(r_end) + gap)?
            } else if j["clearance"] != J::Null {
                return crate::fail("tube.clearance needs avoid boxes");
            } else {
                path
            };
            ShapeSpec::Tube {
                path,
                r_start,
                r_end,
                segs: segs_j.opt_u(14)?.max(3),
                cap: j["cap"] != J::Bool(false),
            }
        }
        "revolve" => {
            let prof_j = if j["profile"] != J::Null {
                &j["profile"]
            } else {
                &j["points"]
            };
            let Ok(items) = prof_j.items() else {
                return fail_hint(
                    format!("{ctx}.revolve: missing 'profile' array"),
                    "Provide 2D [r, y] profile points, e.g. [[0, 0], [\"4cm\", \"2cm\"], [0, \"8cm\"]].",
                );
            };
            if items.len() < 2 {
                return fail_hint(
                    format!("{ctx}.revolve: profile needs at least 2 [r, y] points"),
                    "Add at least 2 [r, y] points along the revolution axis.",
                );
            }
            let mut profile = Vec::with_capacity(items.len());
            for (i, pt) in items.iter().enumerate() {
                let p = point2(u, pt, &format!("{ctx}.revolve.profile[{i}]"))?;
                if p[0] < -1e-12 {
                    return fail_hint(
                        format!("{ctx}.revolve.profile[{i}]: radius {} must be >= 0", p[0]),
                        "Revolve profile points are [radius, height] with radius >= 0.",
                    );
                }
                profile.push([p[0].max(0.0), p[1]]);
            }
            ShapeSpec::Revolve {
                profile,
                axis,
                segs,
                angle_deg: j["angle_deg"].opt_f(360.0)?,
                scale: if j["scale"] == J::Null {
                    [1.0; 3]
                } else {
                    j["scale"].numbers()?
                },
            }
        }
        "loft" => {
            let Ok(items) = j["sections"].items() else {
                return fail_hint(
                    format!("{ctx}.loft: missing 'sections' array"),
                    "Provide at least 2 sections: [[0, \"ellipse 3cm 1.6cm\"], [\"80cm\", \"ellipse 1cm 0.6cm\"]].",
                );
            };
            if items.len() < 2 {
                return fail_hint(
                    format!(
                        "{ctx}.loft: requires at least 2 sections, got {}",
                        items.len()
                    ),
                    "Add at least 2 cross-sections at distinct positions.",
                );
            }
            let mut raw_secs = Vec::with_capacity(items.len());
            for (i, v) in items.iter().enumerate() {
                let sctx = format!("{ctx}.loft.sections[{i}]");
                let (at, prof) = match v {
                    J::Arr(a) if a.len() == 2 => (&a[0], &a[1]),
                    J::Obj(_) if v["at"] != J::Null && v["profile"] != J::Null => {
                        (&v["at"], &v["profile"])
                    }
                    _ => {
                        return fail_hint(
                            format!("{sctx}: invalid loft section"),
                            "Write each section as [height, profile] or {\"at\": height, \"profile\": profile}.",
                        );
                    }
                };
                raw_secs.push((
                    u.parse_len(at, &format!("{sctx}.at"))?.0,
                    parse_section2d(u, prof, &format!("{sctx}.profile"))?,
                ));
            }
            let first_n = raw_secs[0].1.len();
            let same_count = raw_secs.iter().all(|(_, p)| p.len() == first_n);
            let target_n = if same_count {
                first_n
            } else {
                raw_secs
                    .iter()
                    .map(|(_, p)| p.len())
                    .max()
                    .unwrap_or(16)
                    .max(16)
            };
            let mut sections = Vec::with_capacity(raw_secs.len());
            for (at, p) in raw_secs {
                sections.push((at, resample_section(&p, target_n)?));
            }
            ShapeSpec::Loft {
                along: dir_or(&j["along"], Dir::Up, &format!("{ctx}.loft.along"))?,
                sections,
                closed_caps: j["closed_caps"] != J::Bool(false),
            }
        }
        "sweep" => {
            let profile = parse_section2d(u, &j["profile"], &format!("{ctx}.sweep.profile"))?;
            let path = parse_path3(u, &j["path"], &format!("{ctx}.sweep.path"))?;
            ShapeSpec::Sweep {
                profile,
                path,
                scale_end: j["scale_end"].opt_f(1.0)?,
                twist_deg: j["twist_deg"].opt_f(0.0)?,
                closed_caps: j["closed_caps"] != J::Bool(false),
            }
        }
        "extrude2d" => {
            if j["layer"] != J::Null {
                if [
                    "polygon", "points", "profile", "from", "to", "axis", "h", "height",
                ]
                .iter()
                .any(|k| j[k] != J::Null)
                {
                    return crate::fail(
                        "extrude2d.layer uses depth, canvas_h and resolution on XY, not polygon or axis",
                    );
                }
                let depth = u.parse_pos_len(&j["depth"], ctx)?;
                let h = if j["canvas_h"] == J::Null {
                    1.
                } else {
                    u.parse_pos_len(&j["canvas_h"], ctx)?
                };
                let mesh = super::build::mesh::extrude_layer(
                    &j["layer"],
                    j["resolution"].opt_u(128)?,
                    j["time_s"].opt_f(0.)?,
                    h,
                    depth,
                )?;
                return Ok(ShapeSpec::Relief(std::sync::Arc::new(mesh)));
            }
            if ["resolution", "canvas_h", "time_s"]
                .iter()
                .any(|k| j[k] != J::Null)
            {
                return crate::fail("resolution, canvas_h and time_s require extrude2d.layer");
            }
            let poly_j = if j["polygon"] != J::Null {
                &j["polygon"]
            } else {
                &j["points"]
            };
            let polygon = parse_section2d(u, poly_j, &format!("{ctx}.extrude2d.polygon"))?;
            let (from, to) = if j["depth"] != J::Null {
                let d = u.parse_pos_len(&j["depth"], &format!("{ctx}.extrude2d.depth"))?;
                (-0.5 * d, 0.5 * d)
            } else if j["from"] != J::Null && j["to"] != J::Null {
                let f = u.parse_len(&j["from"], &format!("{ctx}.extrude2d.from"))?.0;
                let t = u.parse_len(&j["to"], &format!("{ctx}.extrude2d.to"))?.0;
                if (t - f).abs() <= 1e-12 {
                    return fail_hint(
                        format!("{ctx}.extrude2d: 'from' and 'to' must differ"),
                        "Set distinct 'from' and 'to' bounds or positive 'depth'.",
                    );
                }
                (f.min(t), f.max(t))
            } else {
                return fail_hint(
                    format!("{ctx}.extrude2d: missing required 'depth' (or 'from' and 'to')"),
                    "Specify explicit thickness, e.g. \"depth\": \"3.6cm\" or \"from\": \"-1.8cm\", \"to\": \"1.8cm\".",
                );
            };
            ShapeSpec::Extrude2d {
                polygon,
                from,
                to,
                axis: dir_or(&j["axis"], Dir::Front, &format!("{ctx}.extrude2d.axis"))?,
            }
        }
        "skin" => {
            let mut radii = BTreeMap::new();
            if j["radii"] != J::Null {
                let Ok(ro) = j["radii"].obj() else {
                    return fail_hint(
                        format!(
                            "{ctx}.skin.radii must be an object mapping joint names to lengths"
                        ),
                        "Example: \"radii\": {\"head\": \"0.5hd\", \"chest\": \"0.95hd\", \"upper_arm.L\": \"0.3hd\"}.",
                    );
                };
                for (k, v) in ro {
                    radii.insert(
                        k.clone(),
                        u.parse_pos_len(v, &format!("{ctx}.skin.radii.{k}"))?,
                    );
                }
            }
            if part_j["mirror"] != J::Bool(false) && j["mirror"] != J::Bool(false) {
                let mirrored: Vec<(String, f64)> = radii
                    .iter()
                    .filter_map(|(k, &r)| opposite_name(k).map(|opp| (opp, r)))
                    .collect();
                for (opp, r) in mirrored {
                    radii.entry(opp).or_insert(r);
                }
            }
            let default_blend = u.head_m.map_or(0.025, |hd| 0.10 * hd);
            let max_tris = if j["max_tris"] == J::Null {
                None
            } else {
                Some(j["max_tris"].u()?).filter(|&n| n > 0)
            };
            ShapeSpec::Skin {
                radii,
                blend: opt_len(u, &j["blend"], default_blend, &format!("{ctx}.skin.blend"))?
                    .max(0.0),
                voxel: opt_pos_len(u, &j["voxel"], 0.012, &format!("{ctx}.skin.voxel"))?,
                max_tris,
            }
        }
        "shell" => {
            let Ok(of) = j["of"].s() else {
                return fail_hint(
                    format!("{ctx}.shell: missing target 'of'"),
                    "Specify the underlying skin or shell part, e.g. \"of\": \"body\".",
                );
            };
            if j["from"] == J::Null || j["to"] == J::Null {
                return fail_hint(
                    format!("{ctx}.shell: 'from' and 'to' region bounds are required"),
                    "Example: \"from\": \"neck\", \"to\": \"shin.L@0.4\".",
                );
            }
            if j["offset"] == J::Null || j["thickness"] == J::Null {
                return fail_hint(
                    format!("{ctx}.shell: 'offset' and 'thickness' are required"),
                    "Example: \"offset\": \"1.5cm\", \"thickness\": \"6mm\".",
                );
            }
            let from = parse_region_bound(u, &j["from"], &format!("{ctx}.shell.from"))?;
            let to = parse_region_bound(u, &j["to"], &format!("{ctx}.shell.to"))?;
            let offset = u.parse_len(&j["offset"], &format!("{ctx}.shell.offset"))?.0;
            let thickness = u.parse_pos_len(&j["thickness"], &format!("{ctx}.shell.thickness"))?;
            let flare = if j["flare"] == J::Null {
                None
            } else if let Ok(scale) = j["flare"].f() {
                Some(FlareSpec {
                    at_end: true,
                    scale,
                    power: 1.4,
                })
            } else {
                let fo = &j["flare"];
                let at_end = fo["at"].s().unwrap_or("end") != "start";
                let scale = fo["scale"].opt_f(1.25)?;
                let power = fo["power"].opt_f(1.4)?.max(0.1);
                Some(FlareSpec {
                    at_end,
                    scale,
                    power,
                })
            };
            let mut openings = Vec::new();
            if j["openings"] != J::Null {
                for (i, ov) in j["openings"].items()?.iter().enumerate() {
                    openings.push(parse_shell_opening(
                        u,
                        ov,
                        &format!("{ctx}.shell.openings[{i}]"),
                    )?);
                }
            }
            let max_tris = if j["max_tris"] == J::Null {
                None
            } else {
                Some(j["max_tris"].u()?).filter(|&n| n > 0)
            };
            ShapeSpec::Shell {
                of: of.to_owned(),
                from,
                to,
                offset,
                thickness,
                flare,
                openings,
                voxel: opt_pos_len(u, &j["voxel"], 0.011, &format!("{ctx}.shell.voxel"))?,
                max_tris,
            }
        }
        "pattern" => {
            let item_j = if j["item"] != J::Null {
                &j["item"]
            } else if part_j["item"] != J::Null {
                &part_j["item"]
            } else {
                return fail_hint(
                    format!("{ctx}.pattern: missing 'item' shape"),
                    "Add \"item\": {\"sphere\": {\"r\": \"9mm\"}} (inside 'pattern' or on the part).",
                );
            };
            let (ik, idata) = find_single_shape(item_j, &format!("{ctx}.item"))?;
            if matches!(ik, "skin" | "shell" | "pattern" | "socket") {
                return fail_hint(
                    format!("{ctx}.item cannot be '{ik}'"),
                    "Use an analytic item shape such as sphere, cyl, box, cone, torus, or revolve.",
                );
            }
            // Lightweight default for repeated pattern items (10x6 = ~120 tris instead of 32x16 = 1,024 tris!)
            let item_shape =
                parse_shape_inner(ik, idata, item_j, u, &format!("{ctx}.item"), 10, 6)?;
            let mode = if j["rows"] != J::Null {
                let r = &j["rows"];
                let Ok(on) = r["on"].s() else {
                    return fail_hint(
                        format!("{ctx}.pattern.rows: missing 'on' target part"),
                        "Set \"on\": \"coat\" (name of target surface part).",
                    );
                };
                if r["from"] == J::Null || r["to"] == J::Null {
                    return fail_hint(
                        format!("{ctx}.pattern.rows: 'from' and 'to' bounds are required"),
                        "Example: \"from\": \"pelvis@-0.8hd\", \"to\": \"chest\".",
                    );
                }
                let rows = r["rows"].opt_u(1)?;
                if rows == 0 {
                    return fail_hint(
                        format!("{ctx}.pattern.rows.rows must be >= 1"),
                        "Set \"rows\" to at least 1.",
                    );
                }
                let count_per_row = if r["count"] != J::Null {
                    Some(r["count"].u()?)
                } else if r["count_per_row"] != J::Null {
                    Some(r["count_per_row"].u()?)
                } else {
                    None
                };
                let spacing = if r["spacing"] != J::Null {
                    u.parse_pos_len(&r["spacing"], &format!("{ctx}.pattern.rows.spacing"))?
                } else if count_per_row.is_some() {
                    0.0
                } else {
                    return fail_hint(
                        format!("{ctx}.pattern.rows: provide 'spacing' or 'count_per_row'"),
                        "Example: \"spacing\": \"4.5cm\" or \"count_per_row\": 20.",
                    );
                };
                let angle_range_deg = if r["angle_range_deg"] == J::Null {
                    None
                } else {
                    Some(r["angle_range_deg"].numbers::<2>()?)
                };
                PatternMode::Rows {
                    on: on.to_owned(),
                    from: parse_region_bound(u, &r["from"], &format!("{ctx}.pattern.rows.from"))?,
                    to: parse_region_bound(u, &r["to"], &format!("{ctx}.pattern.rows.to"))?,
                    rows,
                    spacing,
                    count_per_row,
                    sink: parse_sink(u, &r["sink"], &format!("{ctx}.pattern.rows.sink"))?,
                    stagger: r["stagger"] != J::Bool(false),
                    angle_range_deg,
                }
            } else if j["grid"] != J::Null {
                let g = &j["grid"];
                let Ok(on) = g["on"].s() else {
                    return fail_hint(
                        format!("{ctx}.pattern.grid: missing 'on' target part"),
                        "Set \"on\" to the surface part name.",
                    );
                };
                let u_count = g["u_count"].opt_u(1)?;
                let v_count = g["v_count"].opt_u(1)?;
                if u_count == 0 || v_count == 0 {
                    return fail_hint(
                        format!("{ctx}.pattern.grid: u_count and v_count must be >= 1"),
                        "Use positive integer grid counts.",
                    );
                }
                let near_src = if g["near"] != J::Null {
                    Some(g["near"].s()?)
                } else if g["center"] != J::Null && g["center"].s().is_ok() {
                    Some(g["center"].s()?)
                } else {
                    None
                };
                let at_src = if g["at"] != J::Null {
                    Some(&g["at"])
                } else if g["center"].items().is_ok() {
                    Some(&g["center"])
                } else {
                    None
                };
                PatternMode::Grid {
                    on: on.to_owned(),
                    near: near_src
                        .map(|s| parse_anchor_ref(s, &format!("{ctx}.pattern.grid.near")))
                        .transpose()?,
                    at: at_src
                        .map(|a| u.parse_vec3(a, &format!("{ctx}.pattern.grid.at")))
                        .transpose()?,
                    u_count,
                    v_count,
                    u_spacing: opt_len(u, &g["u_spacing"], 0.02, &format!("{ctx}.u_spacing"))?,
                    v_spacing: opt_len(u, &g["v_spacing"], 0.02, &format!("{ctx}.v_spacing"))?,
                    up: dir_or(&g["up"], Dir::Front, &format!("{ctx}.pattern.grid.up"))?,
                    sink: parse_sink(u, &g["sink"], &format!("{ctx}.pattern.grid.sink"))?,
                }
            } else if j["along"] != J::Null {
                let al = &j["along"];
                let on = al["on"].s().ok().map(str::to_owned);
                let curve = parse_path3(u, &al["curve"], &format!("{ctx}.pattern.along.curve"))?;
                let count = if al["count"] != J::Null {
                    let c = al["count"].u()?;
                    if c == 0 {
                        return fail_hint(
                            format!("{ctx}.pattern.along.count must be >= 1"),
                            "Use count >= 1 or positive spacing.",
                        );
                    }
                    Some(c)
                } else {
                    None
                };
                let spacing = if al["spacing"] != J::Null {
                    Some(u.parse_pos_len(&al["spacing"], &format!("{ctx}.pattern.along.spacing"))?)
                } else {
                    None
                };
                if count.is_none() && spacing.is_none() {
                    return fail_hint(
                        format!("{ctx}.pattern.along: specify 'count' or 'spacing'"),
                        "Example: \"count\": 12 or \"spacing\": \"3cm\".",
                    );
                }
                PatternMode::Along {
                    on,
                    curve,
                    count,
                    spacing,
                    sink: parse_sink(u, &al["sink"], &format!("{ctx}.pattern.along.sink"))?,
                }
            } else {
                return fail_hint(
                    format!("{ctx}.pattern: expected one of 'rows', 'grid', or 'along'"),
                    "Example: \"pattern\": {\"rows\": {\"on\": \"coat\", ...}}.",
                );
            };
            ShapeSpec::Pattern {
                mode,
                item: Box::new(item_shape),
            }
        }
        other => {
            return fail_hint(
                format!("{ctx}: unknown shape {other:?}"),
                format!("Choose shape from: {}.", SHAPE_KEYS.join(", ")),
            );
        }
    })
}

fn parse_slice_op(u: &UnitContext, v: &J, ctx: &str) -> R<SliceOp> {
    if let Ok(preset) = v.s() {
        let dir = match preset {
            "upper_half" => Dir::Up,
            "lower_half" => Dir::Down,
            "front_half" => Dir::Front,
            "back_half" => Dir::Back,
            "left_half" => Dir::Left,
            "right_half" => Dir::Right,
            _ => {
                return fail_hint(
                    format!("{ctx}: unknown slice preset {preset:?}"),
                    "Use one of: upper_half, lower_half, front_half, back_half, left_half, right_half (or an object {\"normal\": \"up\", \"point\": ...}).",
                );
            }
        };
        return Ok(SliceOp {
            point: None,
            anchor: None,
            normal_dir: Some(dir),
            normal_vec: None,
            use_bbox_center: true,
            cap: true,
        });
    }
    let point = if v["point"] == J::Null {
        None
    } else {
        Some(u.parse_vec3(&v["point"], &format!("{ctx}.point"))?)
    };
    let anchor = v["anchor"].s().ok().map(str::to_owned);
    let (normal_dir, normal_vec) = if v["normal"].s().is_ok() {
        (
            Some(Dir::parse(v["normal"].s()?, &format!("{ctx}.normal"))?),
            None,
        )
    } else if v["normal"].items().is_ok() {
        let n: [f64; 3] = v["normal"].numbers()?;
        let nv = V::from(n);
        if nv.len() <= 1e-9 {
            return fail_hint(
                format!("{ctx}.normal cannot be zero"),
                "Provide a non-zero normal vector or direction name like \"up\".",
            );
        }
        (None, Some(nv.unit()))
    } else {
        return fail_hint(
            format!("{ctx}: slice requires 'normal'"),
            "Set \"normal\" to a direction ('up', 'down', 'front', ...) or [nx, ny, nz].",
        );
    };
    Ok(SliceOp {
        point,
        anchor,
        normal_dir,
        normal_vec,
        use_bbox_center: v["use_bbox_center"] == J::Bool(true),
        cap: v["cap"] != J::Bool(false),
    })
}

fn parse_scalar_or_anchor(u: &UnitContext, v: &J, ctx: &str) -> R<(Option<f64>, Option<String>)> {
    if *v == J::Null {
        return Ok((Some(0.0), None));
    }
    if let Ok(len) = u.parse_len(v, ctx) {
        return Ok((Some(len.0), None));
    }
    if let Ok(s) = v.s() {
        return Ok((None, Some(s.to_owned())));
    }
    fail_hint(
        format!("{ctx}: expected a length or local anchor name"),
        "Example: \"at\": \"25cm\", \"at\": \"0.25H\", or \"at\": \"center\".",
    )
}

fn parse_pt_or_anchor(u: &UnitContext, v: &J, ctx: &str) -> R<(Option<V>, Option<String>)> {
    if v.items().is_ok() {
        Ok((Some(u.parse_vec3(v, ctx)?), None))
    } else if let Ok(s) = v.s() {
        Ok((None, Some(s.to_owned())))
    } else {
        fail_hint(
            format!("{ctx}: expected a 3D point [x, y, z] or local anchor name"),
            "Example: [\"-4cm\", \"1cm\", \"1.8cm\"] or \"top\".",
        )
    }
}

fn parse_groove_op(u: &UnitContext, v: &J, ctx: &str) -> R<GrooveOp> {
    let width = u.parse_pos_len(&v["width"], &format!("{ctx}.width"))?;
    let depth = u.parse_pos_len(&v["depth"], &format!("{ctx}.depth"))?;
    let profile = match v["profile"].s().unwrap_or("v") {
        "v" => GrooveProfileKind::V,
        "u" => GrooveProfileKind::U,
        "square" => GrooveProfileKind::Square,
        "bevel" => GrooveProfileKind::Bevel,
        other => {
            return fail_hint(
                format!("{ctx}.profile: unknown groove profile {other:?}"),
                "Choose groove profile from: v, u, square, bevel.",
            );
        }
    };
    let target = if v["ring"] != J::Null {
        let r = &v["ring"];
        let (at_scalar, at_anchor) =
            parse_scalar_or_anchor(u, &r["at"], &format!("{ctx}.ring.at"))?;
        let normal = dir_or(&r["normal"], Dir::Up, &format!("{ctx}.ring.normal"))?;
        GrooveTarget::Ring {
            at_scalar,
            at_anchor,
            normal,
        }
    } else if v["collar"] != J::Null {
        let c = &v["collar"];
        let (at_scalar, at_anchor) =
            parse_scalar_or_anchor(u, &c["at"], &format!("{ctx}.collar.at"))?;
        let axis = dir_or(&c["axis"], Dir::Up, &format!("{ctx}.collar.axis"))?;
        let radius = if c["radius"] == J::Null {
            None
        } else {
            Some(u.parse_pos_len(&c["radius"], &format!("{ctx}.collar.radius"))?)
        };
        let radius_tol = if c["radius_tol"] == J::Null {
            None
        } else {
            Some(u.parse_pos_len(&c["radius_tol"], &format!("{ctx}.collar.radius_tol"))?)
        };
        GrooveTarget::Collar {
            at_scalar,
            at_anchor,
            axis,
            radius,
            radius_tol,
        }
    } else if v["line"] != J::Null {
        let l = &v["line"];
        let (from_pt, from_anchor) =
            parse_pt_or_anchor(u, &l["from"], &format!("{ctx}.line.from"))?;
        let (to_pt, to_anchor) = parse_pt_or_anchor(u, &l["to"], &format!("{ctx}.line.to"))?;
        GrooveTarget::Line {
            from_pt,
            from_anchor,
            to_pt,
            to_anchor,
        }
    } else {
        return fail_hint(
            format!("{ctx}: groove requires one of 'ring', 'collar', or 'line'"),
            "Example: {\"groove\": {\"ring\": {\"at\": \"10cm\"}, \"width\": \"3mm\", \"depth\": \"1mm\", \"profile\": \"v\"}}.",
        );
    };
    Ok(GrooveOp {
        target,
        width,
        depth,
        profile,
    })
}

fn parse_finishes(u: &UnitContext, part_j: &J, ctx: &str) -> R<Vec<FinishOp>> {
    let mut out = Vec::new();
    if part_j["slice"] != J::Null {
        out.push(FinishOp::Slice(parse_slice_op(
            u,
            &part_j["slice"],
            &format!("{ctx}.slice"),
        )?));
    }
    if part_j["finish"] != J::Null {
        let Ok(items) = part_j["finish"].items() else {
            return fail_hint(
                format!("{ctx}.finish must be an array of finish operations"),
                "Example: \"finish\": [{\"groove\": {...}}, {\"slice\": \"lower_half\"}].",
            );
        };
        for (i, item) in items.iter().enumerate() {
            let fctx = format!("{ctx}.finish[{i}]");
            if item["slice"] != J::Null {
                out.push(FinishOp::Slice(parse_slice_op(u, &item["slice"], &fctx)?));
            } else if item["groove"] != J::Null {
                out.push(FinishOp::Groove(parse_groove_op(
                    u,
                    &item["groove"],
                    &fctx,
                )?));
            } else {
                return fail_hint(
                    format!("{fctx}: expected 'groove' or 'slice'"),
                    "Each entry in 'finish' must be {\"groove\": {...}} or {\"slice\": ...}.",
                );
            }
        }
    }
    Ok(out)
}

fn parse_align(j: &J, ctx: &str) -> R<Option<AlignSpec>> {
    if *j == J::Null {
        return Ok(None);
    }
    let Ok(o) = j.obj() else {
        return fail_hint(
            format!("{ctx}.align must be an object"),
            "Example: \"align\": {\"up\": \"out\"} or {\"own_axis\": \"up\", \"to\": \"front\", \"twist_deg\": 15}.",
        );
    };
    let twist_deg = j["twist_deg"].opt_f(0.0)?;
    if j["own_axis"] != J::Null || j["to"] != J::Null {
        let primary_own = dir_or(&j["own_axis"], Dir::Up, &format!("{ctx}.align.own_axis"))?;
        if matches!(primary_own, Dir::Out | Dir::In) {
            return fail_hint(
                format!("{ctx}.align.own_axis must be a local cardinal axis, not 'out'/'in'"),
                "Choose own_axis from: up, down, front, back, left, right.",
            );
        }
        if j["to"] == J::Null {
            return fail_hint(
                format!("{ctx}.align: missing 'to' target direction"),
                "Set \"to\" to one of: up, down, front, back, left, right, out, in.",
            );
        }
        let primary_to = Dir::parse(j["to"].s()?, &format!("{ctx}.align.to"))?;
        let secondary = if j["secondary_own"] != J::Null && j["secondary_to"] != J::Null {
            Some((
                Dir::parse(
                    j["secondary_own"].s()?,
                    &format!("{ctx}.align.secondary_own"),
                )?,
                Dir::parse(j["secondary_to"].s()?, &format!("{ctx}.align.secondary_to"))?,
            ))
        } else {
            None
        };
        return Ok(Some(AlignSpec {
            primary_own,
            primary_to,
            secondary,
            twist_deg,
        }));
    }
    let cardinals = ["up", "down", "front", "back", "left", "right"];
    let mut pairs = Vec::new();
    for (k, v) in o {
        if k == "twist_deg" {
            continue;
        }
        if !cardinals.contains(&k.as_str()) {
            return fail_hint(
                format!("{ctx}.align: unknown own-axis key {k:?}"),
                "Use cardinal axis keys (up, down, front, back, left, right) mapped to target directions, plus optional twist_deg.",
            );
        }
        let own = Dir::parse(k, &format!("{ctx}.align.{k}"))?;
        let Some(ts) = v.s().ok() else {
            return fail_hint(
                format!("{ctx}.align.{k} must be a direction string"),
                "Use one of: up, down, front, back, left, right, out, in.",
            );
        };
        let to = Dir::parse(ts, &format!("{ctx}.align.{k}"))?;
        pairs.push((own, to));
    }
    let Some(&(primary_own, primary_to)) = pairs.first() else {
        return fail_hint(
            format!("{ctx}.align has no axis mapping"),
            "Example: \"align\": {\"up\": \"out\"}.",
        );
    };
    let secondary = pairs.get(1).copied();
    Ok(Some(AlignSpec {
        primary_own,
        primary_to,
        secondary,
        twist_deg,
    }))
}

fn parse_placement(j: &J, u: &UnitContext, ctx: &str) -> R<PlacementSpec> {
    let modes = ["attach", "between", "on", "at"]
        .into_iter()
        .filter(|&k| j[k] != J::Null)
        .count();
    if modes > 1 {
        return fail_hint(
            format!("{ctx}: specify only one placement mode among 'attach', 'between', 'on', 'at'"),
            "Use a single placement relation per part.",
        );
    }
    let opt_vec = |v: &J, fctx: &str| -> R<V> {
        if *v == J::Null {
            Ok(V::default())
        } else {
            u.parse_vec3(v, fctx)
        }
    };
    if j["attach"] != J::Null {
        let a = &j["attach"];
        let Ok(to_s) = a["to"].s() else {
            return fail_hint(
                format!("{ctx}.attach: missing 'to' anchor"),
                "Example: \"attach\": {\"to\": \"head.top\", \"own\": \"bottom\"}.",
            );
        };
        Ok(PlacementSpec::Attach {
            to: parse_anchor_ref(to_s, &format!("{ctx}.attach.to"))?,
            own: a["own"].s().ok().map(str::to_owned),
            gap: opt_len(u, &a["gap"], 0.0, &format!("{ctx}.attach.gap"))?,
            offset: opt_vec(&a["offset"], &format!("{ctx}.attach.offset"))?,
        })
    } else if j["between"] != J::Null {
        let b = &j["between"];
        let Ok(sa) = b["a"].s() else {
            return fail_hint(
                format!("{ctx}.between: missing anchor 'a'"),
                "Provide both endpoints 'a' and 'b'.",
            );
        };
        let Ok(sb) = b["b"].s() else {
            return fail_hint(
                format!("{ctx}.between: missing anchor 'b'"),
                "Provide both endpoints 'a' and 'b'.",
            );
        };
        Ok(PlacementSpec::Between {
            a: parse_anchor_ref(sa, &format!("{ctx}.between.a"))?,
            b: parse_anchor_ref(sb, &format!("{ctx}.between.b"))?,
            t: b["t"].opt_f(0.5)?,
            own: b["own"].s().ok().map(str::to_owned),
            offset: opt_vec(&b["offset"], &format!("{ctx}.between.offset"))?,
        })
    } else if j["on"] != J::Null {
        let on = &j["on"];
        let Ok(surface) = on["surface"].s() else {
            return fail_hint(
                format!("{ctx}.on: missing 'surface' part name"),
                "Example: \"on\": {\"surface\": \"coat\", \"near\": \"chest.front\", \"sink\": \"2mm\"}.",
            );
        };
        let near = if on["near"] != J::Null {
            Some(parse_anchor_ref(
                on["near"].s()?,
                &format!("{ctx}.on.near"),
            )?)
        } else {
            None
        };
        let at = if on["at"] != J::Null {
            Some(u.parse_vec3(&on["at"], &format!("{ctx}.on.at"))?)
        } else {
            None
        };
        let dir = if on["dir"] != J::Null {
            Some(Dir::parse(on["dir"].s()?, &format!("{ctx}.on.dir"))?)
        } else {
            None
        };
        let sink = opt_len(u, &on["sink"], 0.0, &format!("{ctx}.on.sink"))?;
        let align_normal = if on["align_normal"] != J::Null {
            on["align_normal"] == J::Bool(true)
        } else {
            j["align"] == J::Null && j["rot_deg"] == J::Null
        };
        Ok(PlacementSpec::On {
            surface: surface.to_owned(),
            near,
            at,
            dir,
            own: on["own"].s().ok().map(str::to_owned),
            sink,
            align_normal,
        })
    } else if j["at"] != J::Null {
        let at = &j["at"];
        if at.items().is_ok() {
            Ok(PlacementSpec::Origin {
                pos: u.parse_vec3(at, &format!("{ctx}.at"))?,
                own: j["own"].s().ok().map(str::to_owned),
            })
        } else {
            Ok(PlacementSpec::Origin {
                pos: opt_vec(&at["pos"], &format!("{ctx}.at.pos"))?,
                own: at["own"]
                    .s()
                    .ok()
                    .or_else(|| j["own"].s().ok())
                    .map(str::to_owned),
            })
        }
    } else {
        let pos_j = if j["pos"] != J::Null {
            &j["pos"]
        } else {
            &j["move"]
        };
        Ok(PlacementSpec::Origin {
            pos: opt_vec(pos_j, &format!("{ctx}.pos"))?,
            own: j["own"].s().ok().map(str::to_owned),
        })
    }
}

fn mirror_anchor_ref(a: &AnchorRef) -> AnchorRef {
    let target = opposite_name(&a.target).unwrap_or_else(|| a.target.clone());
    let anchor = match a.anchor.as_str() {
        "left" => "right".into(),
        "right" => "left".into(),
        other => opposite_name(other).unwrap_or_else(|| other.to_owned()),
    };
    let raw = if anchor == "origin" {
        target.clone()
    } else if anchor.starts_with('@') {
        format!("{target}{anchor}")
    } else {
        format!("{target}.{anchor}")
    };
    AnchorRef {
        raw,
        target,
        anchor,
    }
}

fn mirror_region_bound(b: &RegionBound) -> RegionBound {
    match b {
        RegionBound::WorldY(y) => RegionBound::WorldY(*y),
        RegionBound::AnchorOffset { anchor, dy } => RegionBound::AnchorOffset {
            anchor: mirror_anchor_ref(anchor),
            dy: *dy,
        },
    }
}

fn mirror_part_spec(src: &PartSpec, new_name: String) -> PartSpec {
    let neg_x = |v: V| V(-v.0, v.1, v.2);
    let placement = match &src.placement {
        PlacementSpec::Origin { pos, own } => PlacementSpec::Origin {
            pos: neg_x(*pos),
            own: own.clone(),
        },
        PlacementSpec::Attach {
            to,
            own,
            gap,
            offset,
        } => PlacementSpec::Attach {
            to: mirror_anchor_ref(to),
            own: own.clone(),
            gap: *gap,
            offset: neg_x(*offset),
        },
        PlacementSpec::Between {
            a,
            b,
            t,
            own,
            offset,
        } => PlacementSpec::Between {
            a: mirror_anchor_ref(a),
            b: mirror_anchor_ref(b),
            t: *t,
            own: own.clone(),
            offset: neg_x(*offset),
        },
        PlacementSpec::On {
            surface,
            near,
            at,
            dir,
            own,
            sink,
            align_normal,
        } => PlacementSpec::On {
            surface: opposite_name(surface).unwrap_or_else(|| surface.clone()),
            near: near.as_ref().map(mirror_anchor_ref),
            at: at.map(neg_x),
            dir: dir.map(Dir::mirror_x),
            own: own.clone(),
            sink: *sink,
            align_normal: *align_normal,
        },
    };
    let align = src.align.as_ref().map(|al| AlignSpec {
        primary_own: al.primary_own,
        primary_to: al.primary_to.mirror_x(),
        secondary: al.secondary.map(|(so, st)| (so, st.mirror_x())),
        twist_deg: -al.twist_deg,
    });
    let rot_deg = src.rot_deg.map(|[rx, ry, rz]| [rx, -ry, -rz]);
    let shape = match &src.shape {
        ShapeSpec::Shell {
            of,
            from,
            to,
            offset,
            thickness,
            flare,
            openings,
            voxel,
            max_tris,
        } => ShapeSpec::Shell {
            of: opposite_name(of).unwrap_or_else(|| of.clone()),
            from: mirror_region_bound(from),
            to: mirror_region_bound(to),
            offset: *offset,
            thickness: *thickness,
            flare: *flare,
            openings: openings
                .iter()
                .map(|o| match o {
                    ShellOpening::Slit {
                        dir,
                        width,
                        from,
                        to,
                    } => ShellOpening::Slit {
                        dir: dir.mirror_x(),
                        width: *width,
                        from: from.as_ref().map(mirror_region_bound),
                        to: to.as_ref().map(mirror_region_bound),
                    },
                    ShellOpening::Box {
                        center,
                        anchor,
                        size,
                    } => ShellOpening::Box {
                        center: center.map(neg_x),
                        anchor: anchor.as_ref().map(mirror_anchor_ref),
                        size: *size,
                    },
                    ShellOpening::Cyl {
                        center,
                        anchor,
                        axis,
                        r,
                        length,
                    } => ShellOpening::Cyl {
                        center: center.map(neg_x),
                        anchor: anchor.as_ref().map(mirror_anchor_ref),
                        axis: axis.mirror_x(),
                        r: *r,
                        length: *length,
                    },
                })
                .collect(),
            voxel: *voxel,
            max_tris: *max_tris,
        },
        ShapeSpec::Pattern { mode, item } => {
            let m = match mode {
                PatternMode::Rows {
                    on,
                    from,
                    to,
                    rows,
                    spacing,
                    count_per_row,
                    sink,
                    stagger,
                    angle_range_deg,
                } => PatternMode::Rows {
                    on: opposite_name(on).unwrap_or_else(|| on.clone()),
                    from: mirror_region_bound(from),
                    to: mirror_region_bound(to),
                    rows: *rows,
                    spacing: *spacing,
                    count_per_row: *count_per_row,
                    sink: sink.clone(),
                    stagger: *stagger,
                    angle_range_deg: *angle_range_deg,
                },
                PatternMode::Grid {
                    on,
                    near,
                    at,
                    u_count,
                    v_count,
                    u_spacing,
                    v_spacing,
                    up,
                    sink,
                } => PatternMode::Grid {
                    on: opposite_name(on).unwrap_or_else(|| on.clone()),
                    near: near.as_ref().map(mirror_anchor_ref),
                    at: at.map(neg_x),
                    u_count: *u_count,
                    v_count: *v_count,
                    u_spacing: *u_spacing,
                    v_spacing: *v_spacing,
                    up: up.mirror_x(),
                    sink: sink.clone(),
                },
                PatternMode::Along {
                    on,
                    curve,
                    count,
                    spacing,
                    sink,
                } => PatternMode::Along {
                    on: on
                        .as_ref()
                        .map(|s| opposite_name(s).unwrap_or_else(|| s.clone())),
                    curve: curve.iter().copied().map(neg_x).collect(),
                    count: *count,
                    spacing: *spacing,
                    sink: sink.clone(),
                },
            };
            ShapeSpec::Pattern {
                mode: m,
                item: item.clone(),
            }
        }
        // Shell/Pattern are world-space; analytic local shapes (Tube/Sweep/Box/Revolve/...) are reflected by PartFrame::transform_local(mirror_x=true)!
        other => other.clone(),
    };
    let parent_bone = src
        .parent_bone
        .as_ref()
        .map(|b| opposite_name(b).unwrap_or_else(|| b.clone()));
    let mirror_x_applied = !src.mirror_x_applied;
    PartSpec {
        name: new_name,
        shape,
        placement,
        align,
        rot_deg,
        scale: src.scale,
        pivot: src.pivot.clone(),
        mat: src.mat.clone(),
        deform: src.deform,
        parent_bone,
        crease_deg: src.crease_deg,
        finish: src.finish.clone(),
        mirror_x_applied,
        canonical_sig: format!(
            "{}|mirror_x={}",
            src.canonical_sig,
            usize::from(mirror_x_applied)
        ),
    }
}

fn parse_skeleton_spec(j: &J, u: &UnitContext, auto_needed: bool) -> R<Option<SkeletonSpec>> {
    if *j == J::Null && !auto_needed {
        return Ok(None);
    }
    if u.height_m.is_none() {
        return fail_hint(
            "skeleton / skin modeling requires a character height scale (no silent 1m default)",
            "Set \"units\": {\"H\": \"1.78m\", \"proportion\": \"real_7_5\"} (or \"units\": {\"hd\": \"23.7cm\"}).",
        );
    }
    if *j == J::Null {
        return Ok(Some(SkeletonSpec {
            preset: "humanoid".into(),
            pose: RestPoseKind::APose,
            chest_width: None,
            pelvis_width: None,
            shoulder_width: None,
            arm_drop_deg: None,
            ground_y: 0.0,
            joint_overrides: BTreeMap::new(),
        }));
    }
    let Ok(o) = j.obj() else {
        return fail_hint(
            "skeleton must be an object",
            "Example: \"skeleton\": {\"preset\": \"humanoid\", \"pose\": \"a_pose\"}.",
        );
    };
    for k in o.keys() {
        if !matches!(
            k.as_str(),
            "preset" | "pose" | "adjust" | "arm_drop_deg" | "ground_y" | "joints"
        ) {
            return fail_hint(
                format!("skeleton: unknown key {k:?}"),
                "Allowed skeleton keys: preset, pose, adjust, arm_drop_deg, ground_y, joints.",
            );
        }
    }
    let preset = j["preset"].s().unwrap_or("humanoid");
    if preset != "humanoid" {
        return fail_hint(
            format!("skeleton.preset: unsupported preset {preset:?} in Stage 1"),
            "Use \"preset\": \"humanoid\".",
        );
    }
    let pose = match j["pose"].s().unwrap_or("a_pose") {
        "a_pose" | "a" => RestPoseKind::APose,
        "t_pose" | "t" => RestPoseKind::TPose,
        "stand" | "standing" | "statue" | "neutral" => RestPoseKind::Stand,
        other => {
            return fail_hint(
                format!("skeleton.pose: unknown pose {other:?}"),
                "Choose skeleton.pose from: \"a_pose\", \"t_pose\", or \"stand\".",
            );
        }
    };
    let adj = &j["adjust"];
    let opt_adj = |path_a: &str, path_b: &str| -> R<Option<f64>> {
        let v = &adj[path_a][path_b];
        if *v == J::Null {
            Ok(None)
        } else {
            Ok(Some(u.parse_pos_len(
                v,
                &format!("skeleton.adjust.{path_a}.{path_b}"),
            )?))
        }
    };
    let chest_width = opt_adj("chest", "width")?;
    let pelvis_width = opt_adj("pelvis", "width")?;
    let shoulder_width = opt_adj("shoulder", "width")?;
    let arm_drop_deg = if j["arm_drop_deg"] == J::Null {
        None
    } else {
        Some(j["arm_drop_deg"].f()?)
    };
    let ground_y = opt_len(u, &j["ground_y"], 0.0, "skeleton.ground_y")?;
    let mut joint_overrides = BTreeMap::new();
    if j["joints"] != J::Null {
        for (jn, jv) in j["joints"].obj()? {
            joint_overrides.insert(
                jn.clone(),
                u.parse_vec3(jv, &format!("skeleton.joints.{jn}"))?,
            );
        }
    }
    Ok(Some(SkeletonSpec {
        preset: "humanoid".into(),
        pose,
        chest_width,
        pelvis_width,
        shoulder_width,
        arm_drop_deg,
        ground_y,
        joint_overrides,
    }))
}

fn part_references_skeleton(p: &PartSpec, raw_parts: &BTreeMap<String, PartSpec>) -> bool {
    let is_sk = |t: &str| !raw_parts.contains_key(t) && is_known_joint_name(t);
    if matches!(p.shape, ShapeSpec::Skin { .. }) {
        return true;
    }
    match &p.placement {
        PlacementSpec::Attach { to, .. } if is_sk(&to.target) => return true,
        PlacementSpec::Between { a, b, .. } if is_sk(&a.target) || is_sk(&b.target) => return true,
        PlacementSpec::On { near: Some(n), .. } if is_sk(&n.target) => return true,
        _ => {}
    }
    let bound_sk = |b: &RegionBound| matches!(b, RegionBound::AnchorOffset { anchor, .. } if is_sk(&anchor.target));
    match &p.shape {
        ShapeSpec::Shell { from, to, .. } if bound_sk(from) || bound_sk(to) => return true,
        ShapeSpec::Pattern {
            mode: PatternMode::Rows { from, to, .. },
            ..
        } if bound_sk(from) || bound_sk(to) => return true,
        ShapeSpec::Pattern {
            mode: PatternMode::Grid { near: Some(n), .. },
            ..
        } if is_sk(&n.target) => return true,
        _ => {}
    }
    false
}

pub fn parse_spec(job: &J) -> R<Spec> {
    let mut u = UnitContext::from_json(&job["units"])?;
    let mut raw = match &job["parts"] {
        J::Obj(o) => o.clone(),
        J::Arr(items) => {
            let mut m = BTreeMap::new();
            for (i, item) in items.iter().enumerate() {
                let name = item["name"]
                    .s()
                    .or_else(|_| item["id"].s())
                    .map(str::to_owned)
                    .unwrap_or_else(|_| format!("part_{i}"));
                m.insert(name, item.clone());
            }
            m
        }
        J::Null => {
            return fail_hint(
                "make-model: missing required 'parts' object",
                "Provide \"parts\": {\"<part_name>\": {\"box\": ..., \"mat\": \"steel\"}}.",
            );
        }
        _ => {
            return fail_hint(
                "make-model: 'parts' must be an object or array of parts",
                "Use {\"parts\": {\"blade\": {...}, \"grip\": {...}}}.",
            );
        }
    };
    kits::expand_kits(&job["kits"], &mut raw)?;
    if raw.is_empty() {
        return fail_hint(
            "make-model: 'parts' is empty",
            "Add at least one named part to 'parts'.",
        );
    }

    // If character units were omitted completely but `H`/`hd` or `skin`/`skeleton` is used,
    // default smoothly to H = 1.75m only when `job["units"]` was omitted so quick sketches work without friction!
    if job["units"] == J::Null && u.height_m.is_none() {
        let raw_dump = job["parts"].dump();
        if job["skeleton"] != J::Null
            || raw_dump.contains("\"skin\"")
            || raw_dump.contains("\"human_face\"")
            || raw_dump.contains("hd\"")
            || raw_dump.contains("H\"")
        {
            u.height_m = Some(1.75);
            u.head_m = Some(1.75 / u.heads.max(1.0));
        }
    }

    let mut base_parts = BTreeMap::new();
    let mut mirror_requests: Vec<(String, bool)> = Vec::new();
    let mut used_mats = BTreeSet::new();
    let mut merged_materials = match &job["materials"] {
        J::Obj(o) => o.clone(),
        J::Null => BTreeMap::new(),
        other => {
            return fail_hint(
                format!("materials must be an object, got {}", other.dump()),
                "Example: \"materials\": {\"coat\": {\"look\": \"lacquer_cloth\", \"color\": \"#7a1a14\"}}",
            );
        }
    };

    for (name, j) in &raw {
        let pctx = format!("parts.{name}");
        let Ok(po) = j.obj() else {
            return fail_hint(
                format!("{pctx} must be a JSON object"),
                "Define shape, placement, and material inside an object.",
            );
        };
        for key in po.keys() {
            if !SHAPE_KEYS.contains(&key.as_str()) && !PART_META_KEYS.contains(&key.as_str()) {
                let mut all_valid = Vec::with_capacity(SHAPE_KEYS.len() + PART_META_KEYS.len());
                all_valid.extend_from_slice(&SHAPE_KEYS);
                all_valid.extend_from_slice(&PART_META_KEYS);
                let sugg = suggest_closest(key, all_valid.iter().copied())
                    .map(|s| format!("Did you mean '{s}'? "))
                    .unwrap_or_default();
                return fail_hint(
                    format!("{pctx}: unknown field {key:?}"),
                    format!(
                        "{sugg}Valid shape keys: [{}]; part keys: [shapes, attach, between, on, at, pos, move, align, rot_deg, scale, pivot, mat, color, deform, parent_bone, crease_deg, slice, finish, mirror, flip].",
                        SHAPE_KEYS.join(", ")
                    ),
                );
            }
        }

        let sh = parse_part_shape(j, &u, &pctx)?;
        let is_skin = matches!(sh, ShapeSpec::Skin { .. });

        let inline_color = if j["color"] != J::Null {
            Some(&j["color"])
        } else if j["srgb"] != J::Null {
            Some(&j["srgb"])
        } else {
            None
        };

        let mat = match &j["mat"] {
            J::Str(s) if s.trim().starts_with('#') => {
                let synth_name = format!("inline_{name}");
                let mut mdef = crate::obj([("color", J::Str(s.clone()))]);
                if j["metallic"] != J::Null {
                    mdef["metallic"] = j["metallic"].clone();
                }
                if j["roughness"] != J::Null {
                    mdef["roughness"] = j["roughness"].clone();
                }
                merged_materials.insert(synth_name.clone(), mdef);
                used_mats.insert(synth_name.clone());
                Some(synth_name)
            }
            J::Str(s) => {
                if let Some(c) = inline_color {
                    let synth_name = format!("{s}_{name}");
                    let mut mdef = crate::obj([("look", J::Str(s.clone())), ("color", c.clone())]);
                    if j["metallic"] != J::Null {
                        mdef["metallic"] = j["metallic"].clone();
                    }
                    if j["roughness"] != J::Null {
                        mdef["roughness"] = j["roughness"].clone();
                    }
                    merged_materials.insert(synth_name.clone(), mdef);
                    used_mats.insert(synth_name.clone());
                    Some(synth_name)
                } else {
                    used_mats.insert(s.clone());
                    Some(s.clone())
                }
            }
            J::Arr(_) => {
                let synth_name = format!("inline_{name}");
                let mut mdef = crate::obj([("color", j["mat"].clone())]);
                if j["metallic"] != J::Null {
                    mdef["metallic"] = j["metallic"].clone();
                }
                if j["roughness"] != J::Null {
                    mdef["roughness"] = j["roughness"].clone();
                }
                merged_materials.insert(synth_name.clone(), mdef);
                used_mats.insert(synth_name.clone());
                Some(synth_name)
            }
            J::Obj(_) => {
                let synth_name = format!("inline_{name}");
                merged_materials.insert(synth_name.clone(), j["mat"].clone());
                used_mats.insert(synth_name.clone());
                Some(synth_name)
            }
            J::Null if matches!(sh, ShapeSpec::Socket) => None,
            J::Null if inline_color.is_some() => {
                let synth_name = format!("inline_{name}");
                let mut mdef = crate::obj([("color", inline_color.unwrap().clone())]);
                if j["metallic"] != J::Null {
                    mdef["metallic"] = j["metallic"].clone();
                }
                if j["roughness"] != J::Null {
                    mdef["roughness"] = j["roughness"].clone();
                }
                merged_materials.insert(synth_name.clone(), mdef);
                used_mats.insert(synth_name.clone());
                Some(synth_name)
            }
            J::Null => {
                let def_mat = if is_skin { "skin" } else { "stone" };
                used_mats.insert(def_mat.to_owned());
                Some(def_mat.to_owned())
            }
            other => {
                return fail_hint(
                    format!("{pctx}.mat: unexpected value {}", other.dump()),
                    "Use a look name (\"brass\"), hex color (\"#8e1b1b\"), or object {\"color\": \"#8e1b1b\", \"metallic\": 0.5}.",
                );
            }
        };

        let deform = match &j["deform"] {
            J::Null => is_skin.then_some(DeformTag::Skin),
            J::Str(s) => match s.as_str() {
                "cloth" => Some(DeformTag::Cloth),
                "rigid" => Some(DeformTag::Rigid),
                "skin" => Some(DeformTag::Skin),
                other => {
                    return fail_hint(
                        format!("{pctx}.deform: unknown deform tag {other:?}"),
                        "Choose deform from: \"cloth\", \"rigid\", or \"skin\".",
                    );
                }
            },
            _ => {
                return fail_hint(
                    format!("{pctx}.deform must be a string"),
                    "Use \"cloth\" or \"rigid\".",
                );
            }
        };

        let default_crease = if matches!(sh, ShapeSpec::Skin { .. } | ShapeSpec::Shell { .. }) {
            180.0
        } else {
            60.0
        };
        let crease_deg = j["crease_deg"].opt_f(default_crease)?;
        let align = parse_align(&j["align"], &pctx)?;
        let rot_j = if j["rot_deg"] != J::Null {
            &j["rot_deg"]
        } else {
            &j["rot"]
        };
        let rot_deg = if *rot_j == J::Null {
            None
        } else {
            Some(rot_j.numbers()?)
        };
        let scale = if j["scale"] == J::Null {
            [1.0; 3]
        } else {
            j["scale"].numbers()?
        };
        let finish = parse_finishes(&u, j, &pctx)?;
        let placement = parse_placement(j, &u, &pctx)?;

        let mut sig_obj = j.clone();
        if let J::Obj(so) = &mut sig_obj {
            so.remove("attach");
            so.remove("between");
            so.remove("at");
            so.remove("pos");
        }
        let canonical_sig = format!(
            "{}|H={:?}|hd={:?}",
            sig_obj.dump(),
            u.height_m.map(f64::to_bits),
            u.head_m.map(f64::to_bits)
        );

        let part = PartSpec {
            name: name.clone(),
            shape: sh,
            placement,
            align,
            rot_deg,
            scale,
            pivot: j["pivot"].s().ok().map(str::to_owned),
            mat,
            deform,
            parent_bone: j["parent_bone"].s().ok().map(str::to_owned),
            crease_deg,
            finish,
            mirror_x_applied: false,
            canonical_sig,
        };

        if !is_skin {
            let flip_only = j["flip"] == J::Bool(true) || j["mirror"].s().ok() == Some("flip");
            let do_mirror = flip_only || j["mirror"] == J::Bool(true);
            if j["mirror"] != J::Null
                && !matches!(&j["mirror"], J::Bool(_))
                && j["mirror"].s().ok() != Some("flip")
            {
                return fail_hint(
                    format!("{pctx}.mirror: expected true, false, or \"flip\""),
                    "Set \"mirror\": true to create both .L and .R, or \"flip\": true for only the mirrored twin.",
                );
            }
            if do_mirror {
                mirror_requests.push((name.clone(), flip_only));
            }
        }
        base_parts.insert(name.clone(), part);
    }

    let mut parts = base_parts.clone();
    for (name, flip_only) in mirror_requests {
        let src = &base_parts[&name];
        if flip_only {
            parts.remove(&name);
            let dst_name = match opposite_name(&name) {
                Some(opp) if !base_parts.contains_key(&opp) => opp,
                _ => name.clone(),
            };
            parts.insert(dst_name.clone(), mirror_part_spec(src, dst_name));
        } else {
            let Some(opp) = opposite_name(&name) else {
                return fail_hint(
                    format!("parts.{name}: 'mirror: true' requires a side suffix (.L/.R or _L/_R)"),
                    format!(
                        "Rename '{name}' to '{name}.L' so the mirrored twin can be named '{name}.R'."
                    ),
                );
            };
            if base_parts.contains_key(&opp) {
                return fail_hint(
                    format!(
                        "parts.{name}: 'mirror: true' collides with already-defined part '{opp}'"
                    ),
                    format!("Either remove explicit '{opp}' or set 'mirror: false' on '{name}'."),
                );
            }
            parts.insert(opp.clone(), mirror_part_spec(src, opp));
        }
    }

    let auto_skel = parts.values().any(|p| part_references_skeleton(p, &parts));
    let skeleton = parse_skeleton_spec(&job["skeleton"], &u, auto_skel)?;
    let resolved_materials = materials::resolve_materials(&J::Obj(merged_materials), &used_mats)?;
    let pivot = if job["pivot"] == J::Null {
        None
    } else {
        Some(parse_anchor_ref(job["pivot"].s()?, "pivot")?)
    };

    let mut measure_contacts = Vec::new();
    if job["measure_contacts"] != J::Null {
        for (i, pair) in job["measure_contacts"].items()?.iter().enumerate() {
            let items = pair.items()?;
            if items.len() != 2 {
                return fail_hint(
                    format!("measure_contacts[{i}]: expected [part_a, part_b]"),
                    "Example: \"measure_contacts\": [[\"ear.L\", \"head\"]].",
                );
            }
            measure_contacts.push((items[0].s()?.to_owned(), items[1].s()?.to_owned()));
        }
    }

    let dry_run = job["dry_run"] == J::Bool(true);
    let output = match job["output"].s() {
        Ok(s) if !s.trim().is_empty() => s.to_owned(),
        _ if dry_run => String::new(),
        _ => {
            return fail_hint(
                "make-model: missing required 'output' GLB path",
                "Provide \"output\": \"asset.glb\".",
            );
        }
    };

    Ok(Spec {
        output,
        compact: job["compact"] != J::Bool(false),
        dry_run,
        units: u,
        skeleton,
        materials: resolved_materials,
        parts,
        pivot,
        measure_contacts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn side_names_and_anchor_parsing() {
        for (s, t, a) in [
            ("foot.L", "foot.L", "origin"),
            ("upper_arm.L.head", "upper_arm.L", "head"),
            ("hand.R.grip", "hand.R", "grip"),
            ("shin.L@0.4", "shin.L", "@0.4"),
            ("helmet_bowl.rim@0.5", "helmet_bowl", "rim@0.5"),
            ("armor/pauldron.L.bottom", "armor/pauldron.L", "bottom"),
        ] {
            let r = parse_anchor_ref(s, "test").unwrap();
            assert_eq!((r.target.as_str(), r.anchor.as_str()), (t, a));
        }
    }

    #[test]
    fn mirror_and_flip_expand_cleanly_and_require_side_suffix() {
        let j = parse(
            br#"{
                "output": "test.glb",
                "parts": {
                    "core": {"box": {"size": [0.2, 0.4, 0.2]}, "mat": "steel"},
                    "wing.L": {
                        "box": {"size": [0.3, 0.1, 0.05]},
                        "attach": {"to": "core.left", "own": "right", "gap": "1cm"},
                        "align": {"up": "left"},
                        "mat": "brass",
                        "mirror": true
                    }
                }
            }"#,
        )
        .unwrap();
        let spec = parse_spec(&j).unwrap();
        assert!(spec.parts.contains_key("wing.L"));
        assert!(spec.parts.contains_key("wing.R"));
        let wr = &spec.parts["wing.R"];
        assert!(wr.mirror_x_applied);
        match &wr.placement {
            PlacementSpec::Attach { to, .. } => assert_eq!(to.anchor, "right"),
            other => panic!("expected attach, got {other:?}"),
        }
        assert_eq!(wr.align.as_ref().unwrap().primary_to, Dir::Right);

        let bad = parse(
            br#"{"output":"x.glb","parts":{"wing":{"box":{"size":[1,1,1]},"mat":"brass","mirror":true}}}"#,
        )
        .unwrap();
        let err = parse_spec(&bad).unwrap_err();
        let he = err.downcast_ref::<crate::HintError>().expect("HintError");
        assert!(he.hint.contains("wing.L"), "hint: {}", he.hint);
    }

    #[test]
    fn missing_cyl_height_and_unknown_mat_give_actionable_hints() {
        let no_h = parse(br#"{"output":"x.glb","parts":{"p":{"cyl":{"r":"3cm"},"mat":"steel"}}}"#)
            .unwrap();
        let err = parse_spec(&no_h).unwrap_err();
        let he = err.downcast_ref::<crate::HintError>().expect("HintError");
        assert!(he.hint.contains("\"h\""), "hint: {}", he.hint);

        let bad_mat =
            parse(br#"{"output":"x.glb","parts":{"p":{"box":{"size":[1,1,1]},"mat":"brss"}}}"#)
                .unwrap();
        let err = parse_spec(&bad_mat).unwrap_err();
        let he = err.downcast_ref::<crate::HintError>().expect("HintError");
        assert!(he.hint.contains("brass"), "hint: {}", he.hint);
    }

    #[test]
    fn yi_sunsin_sketch_parses_completely() {
        let j = parse(
            br##"{
             "op":"make-model","output":"yi.glb","compact":true,
             "units":{"H":"1.78m","proportion":"real_7_5"},
             "materials":{
              "coat":{"look":"lacquer_cloth","srgb":"#7a1a14"},
              "trim":{"look":"cloth","srgb":"#0e1a3a"},
              "brass":{"look":"brass"},
              "armor":{"look":"iron_dark"},
              "skin":{"look":"skin","srgb":"#b98463"},
              "hair":{"look":"hair","srgb":"#16110e"},
              "boot":{"look":"leather","srgb":"#0b0908"}},
             "skeleton":{"preset":"humanoid","pose":"a_pose",
              "adjust":{"chest":{"width":"1.9hd"},"pelvis":{"width":"1.6hd"}}},
             "parts":{
              "body":{"skin":{"radii":{"head":"0.5hd","neck":"0.36hd","chest":"0.95hd","pelvis":"0.9hd",
                 "upper_arm.L":"0.3hd","forearm.L":"0.26hd","thigh.L":"0.42hd","shin.L":"0.3hd"},"blend":"0.15hd"},
               "mat":"skin","mirror":true},
              "coat":{"shell":{"of":"body","from":"neck","to":"shin.L@0.4","offset":"1.5cm","thickness":"6mm",
                 "flare":{"at":"end","scale":1.3}},"mat":"coat","deform":"cloth"},
              "hem":{"shell":{"of":"coat","from":"coat.end@-4cm","to":"coat.end","offset":"3mm","thickness":"4mm"},"mat":"trim"},
              "studs":{"pattern":{"rows":{"on":"coat","from":"pelvis@-0.8hd","to":"chest","rows":7,"spacing":"4.5cm","sink":0.35}},
               "item":{"sphere":{"r":"9mm"}},"mat":"brass"},
              "belt":{"shell":{"of":"coat","from":"pelvis@0.9hd","to":"pelvis@1.2hd","offset":"4mm","thickness":"5mm"},"mat":"boot"},
              "boot.L":{"shell":{"of":"body","from":"foot.L","to":"shin.L@0.6","offset":"6mm","thickness":"5mm"},"mat":"boot","mirror":true},
              "pauldron.L":{"sphere":{"r":"0.95hd","scale":[1,1.05,0.8]}, "slice":"lower_half",
               "attach":{"to":"upper_arm.L.head","own":"center","gap":"4mm"},"align":{"up":"out"},
               "mat":"armor","deform":"rigid","mirror":true},
              "helmet_bowl":{"revolve":{"profile":[[0,"0.0hd"],["0.55hd","0.0hd"],["0.5hd","0.35hd"],["0.25hd","0.6hd"],[0,"0.65hd"]]},
               "attach":{"to":"head.top","own":"bottom","gap":"-0.25hd"},"mat":"armor"},
              "helmet_brim":{"torus":{"r":"0.78hd","tube":"6mm"},"attach":{"to":"helmet_bowl.bottom","own":"center"},"mat":"brass"},
              "finial":{"revolve":{"profile":[[0,0],["1.2cm","1cm"],["0.6cm","8cm"],[0,"9cm"]]},"attach":{"to":"helmet_bowl.top","own":"bottom"},"mat":"brass"},
              "sword":{"loft":{"along":"up","sections":[[0,"ellipse 2.6cm 1.6cm"],["0.49H","ellipse 3cm 1.7cm"]]},
               "pivot":"bottom","attach":{"to":"hand.R.grip"},"align":{"up":"up"},"mat":"armor","deform":"rigid",
               "finish":[{"groove":{"ring":{"at":"0.25H"},"width":"3mm","depth":"1mm","profile":"v"}}]}}}
            "##,
        )
        .unwrap();
        let spec = parse_spec(&j).unwrap();
        assert!(spec.skeleton.is_some());
        assert!(spec.parts.contains_key("boot.R"));
        assert!(spec.parts.contains_key("pauldron.R"));
        assert_eq!(spec.parts.len(), 13);
    }
}
