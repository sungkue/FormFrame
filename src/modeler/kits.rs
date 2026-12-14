//! Kits are JSON macros expanded before part parsing: each instance becomes ordinary parts named
//! `<prefix>_<component>` (a `.L`/`.R` prefix keeps its side suffix last: `hilt.L` -> `hilt_grip.L`).
//! Sizes are scaled with their unit kept (`"0.5hd"` x 1.3 = `"0.65hd"`), so kits work in any unit.
use super::units::{is_unitless_zero, split_len};
use crate::{J, R, arr, discovery::suggest_closest, fail_hint, obj, st};
use std::collections::BTreeMap;

type Obj = BTreeMap<String, J>;

pub const KIT_NAMES: [&str; 4] = [
    "sword_hilt",
    "joseon_helm",
    "pedestal_two_tier",
    "human_face",
];
/// Instance keys copied onto the kit's root part (the first generated part).
const ROOT_KEYS: [&str; 7] = ["attach", "between", "on", "at", "align", "rot_deg", "pivot"];
/// Instance keys copied onto every generated part.
const SHARED_KEYS: [&str; 4] = ["mirror", "flip", "deform", "parent_bone"];

fn params(kit: &str) -> &'static [&'static str] {
    match kit {
        "sword_hilt" => &[
            "grip_len",
            "grip_r",
            "guard_w",
            "guard_h",
            "guard_d",
            "pommel_r",
            "ferrule_h",
            "grooves",
            "grip_mat",
            "metal_mat",
        ],
        "joseon_helm" => &[
            "r",
            "h",
            "brim_r",
            "brim_tube",
            "finial_h",
            "flap_h",
            "flap_deg",
            "mat",
            "trim_mat",
            "flap_mat",
        ],
        "human_face" => &[
            "scale",
            "skin_mat",
            "eye_mat",
            "pupil_mat",
            "hair_mat",
            "lip_mat",
            "mustache",
            "beard",
            "beard_len",
            "brows",
            "ears",
        ],
        _ => &["r", "h", "top_scale", "top_h_scale", "mat"],
    }
}

/// Multiplies a length by `k` keeping its unit (`"1.4cm"` x 0.5 = `"0.7cm"`, numbers stay meters).
pub(crate) fn scale_len(v: &J, k: f64, ctx: &str) -> R<J> {
    let r9 = |x: f64| (x * 1e9).round() / 1e9;
    match v {
        J::Num(x) => Ok(J::Num(r9(x * k))),
        J::Str(s) if is_unitless_zero(s) => Ok(J::Num(0.0)),
        J::Str(s) => match split_len(s) {
            Some((x, unit)) => Ok(st(&format!("{}{}", r9(x * k), unit.suffix()))),
            None => fail_hint(
                format!("{ctx}: cannot read length {s:?}"),
                "Kit sizes are lengths such as \"10cm\", \"0.5hd\" or a number in meters.",
            ),
        },
        other => fail_hint(
            format!("{ctx}: expected a length, got {}", other.dump()),
            "Kit sizes are lengths such as \"10cm\", \"0.5hd\" or a number in meters.",
        ),
    }
}

/// Builds `<stem>_<component><side>` names for one kit instance.
struct Names {
    stem: String,
    side: &'static str,
}

impl Names {
    fn new(prefix: &str) -> Self {
        for side in [".L", ".R", "_L", "_R"] {
            if let Some(stem) = prefix.strip_suffix(side) {
                return Self {
                    stem: stem.to_owned(),
                    side,
                };
            }
        }
        Self {
            stem: prefix.to_owned(),
            side: "",
        }
    }
    fn of(&self, component: &str) -> String {
        format!("{}_{component}{}", self.stem, self.side)
    }
}

/// Instance parameters with kit defaults; sizes scale with their unit kept.
struct Params<'a> {
    o: &'a Obj,
    ctx: &'a str,
}

impl Params<'_> {
    fn get(&self, key: &str, default: J) -> J {
        match self.o.get(key) {
            None | Some(J::Null) => default,
            Some(v) => v.clone(),
        }
    }
    fn len(&self, key: &str, default: J) -> R<J> {
        let v = self.get(key, default);
        scale_len(&v, 1.0, &format!("{}.{key}", self.ctx))?;
        Ok(v)
    }
    fn ratio(&self, key: &str, default: f64, max: f64) -> R<f64> {
        match self.get(key, J::Num(default)) {
            J::Num(x) if x > 0.0 && x <= max => Ok(x),
            other => fail_hint(
                format!(
                    "{}.{key} must be a number in (0, {max}], got {}",
                    self.ctx,
                    other.dump()
                ),
                format!("Omit it for the kit default {default}."),
            ),
        }
    }
    fn scaled(&self, v: &J, k: f64, key: &str) -> R<J> {
        scale_len(v, k, &format!("{}.{key}", self.ctx))
    }
}

fn pt(r: J, y: J) -> J {
    arr([r, y])
}

fn attach(to: String, own: &str) -> J {
    obj([("to", st(&to)), ("own", st(own))])
}

/// The axis-following rule for kit children: their `up` (or `down`) goes along the target anchor
/// normal, so the whole kit follows the root's orientation.
fn follow(own_axis: &str) -> J {
    J::Obj([(own_axis.to_owned(), st("out"))].into_iter().collect())
}

fn sword_hilt(n: &Names, p: &Params) -> R<Vec<(String, J)>> {
    let grip_len = p.len("grip_len", st("10cm"))?;
    let grip_r = p.len("grip_r", st("1.4cm"))?;
    let pommel_r = p.len("pommel_r", st("2.2cm"))?;
    let guard_h = p.len("guard_h", st("1.2cm"))?;
    let grooves = match p.get("grooves", J::Num(3.0)) {
        J::Num(x) if (0.0..=12.0).contains(&x) && x.fract() == 0.0 => x as usize,
        other => {
            return fail_hint(
                format!(
                    "{}.grooves must be an integer 0..=12, got {}",
                    p.ctx,
                    other.dump()
                ),
                "Number of ring grooves on the grip; omit it for 3.",
            );
        }
    };
    let (grip, ferrule) = (n.of("grip"), n.of("ferrule"));
    let mut rings = vec![];
    for i in 1..=grooves {
        let at = p.scaled(&grip_len, i as f64 / (grooves + 1) as f64, "grip_len")?;
        rings.push(obj([(
            "groove",
            obj([
                ("ring", obj([("at", at)])),
                ("width", p.scaled(&grip_r, 0.22, "grip_r")?),
                ("depth", p.scaled(&grip_r, 0.07, "grip_r")?),
                ("profile", st("v")),
            ]),
        )]));
    }
    let s = |v: &J, k: f64, key: &str| p.scaled(v, k, key);
    Ok(vec![
        (
            grip.clone(),
            obj([
                (
                    "revolve",
                    obj([(
                        "profile",
                        arr([
                            pt(J::Num(0.0), J::Num(0.0)),
                            pt(s(&grip_r, 0.92, "grip_r")?, J::Num(0.0)),
                            pt(grip_r.clone(), s(&grip_len, 0.5, "grip_len")?),
                            pt(s(&grip_r, 0.92, "grip_r")?, grip_len.clone()),
                            pt(J::Num(0.0), grip_len.clone()),
                        ]),
                    )]),
                ),
                ("pivot", st("center")),
                ("mat", p.get("grip_mat", st("leather_dark"))),
                ("finish", arr(rings)),
            ]),
        ),
        (
            ferrule.clone(),
            obj([
                (
                    "cyl",
                    obj([
                        ("r", s(&grip_r, 1.12, "grip_r")?),
                        ("h", p.len("ferrule_h", st("1.2cm"))?),
                    ]),
                ),
                ("attach", attach(format!("{grip}.top"), "bottom")),
                ("align", follow("up")),
                ("mat", p.get("metal_mat", st("brass"))),
            ]),
        ),
        (
            n.of("guard"),
            obj([
                (
                    "box",
                    obj([
                        (
                            "size",
                            arr([
                                p.len("guard_w", st("16cm"))?,
                                guard_h.clone(),
                                p.len("guard_d", st("2.6cm"))?,
                            ]),
                        ),
                        ("bevel", s(&guard_h, 0.3, "guard_h")?),
                    ]),
                ),
                ("attach", attach(format!("{ferrule}.top"), "bottom")),
                ("align", follow("up")),
                ("mat", p.get("metal_mat", st("brass"))),
            ]),
        ),
        (
            n.of("pommel"),
            obj([
                (
                    "revolve",
                    obj([(
                        "profile",
                        arr([
                            pt(J::Num(0.0), J::Num(0.0)),
                            pt(s(&pommel_r, 0.7, "pommel_r")?, J::Num(0.0)),
                            pt(pommel_r.clone(), s(&pommel_r, 0.6, "pommel_r")?),
                            pt(
                                s(&pommel_r, 0.75, "pommel_r")?,
                                s(&pommel_r, 1.1, "pommel_r")?,
                            ),
                            pt(s(&grip_r, 0.8, "grip_r")?, s(&pommel_r, 1.3, "pommel_r")?),
                            pt(J::Num(0.0), s(&pommel_r, 1.3, "pommel_r")?),
                        ]),
                    )]),
                ),
                ("attach", attach(format!("{grip}.bottom"), "top")),
                ("align", follow("down")),
                ("mat", p.get("metal_mat", st("brass"))),
            ]),
        ),
    ])
}

fn joseon_helm(n: &Names, p: &Params) -> R<Vec<(String, J)>> {
    let r = p.len("r", st("11cm"))?;
    let h = p.len("h", st("13cm"))?;
    let fh = p.len("finial_h", st("8cm"))?;
    let flap_h = p.len("flap_h", st("12cm"))?;
    let flap_deg = p.ratio("flap_deg", 220.0, 360.0)?;
    let default_brim = p.scaled(&r, 1.3, "r")?;
    let bowl = n.of("bowl");
    let s = |v: &J, k: f64, key: &str| p.scaled(v, k, key);
    let neg_flap = s(&flap_h, -1.0, "flap_h")?;
    Ok(vec![
        (
            bowl.clone(),
            obj([
                (
                    "revolve",
                    obj([(
                        "profile",
                        arr([
                            pt(J::Num(0.0), J::Num(0.0)),
                            pt(r.clone(), J::Num(0.0)),
                            pt(s(&r, 0.98, "r")?, s(&h, 0.35, "h")?),
                            pt(s(&r, 0.85, "r")?, s(&h, 0.65, "h")?),
                            pt(s(&r, 0.5, "r")?, s(&h, 0.92, "h")?),
                            pt(J::Num(0.0), h.clone()),
                        ]),
                    )]),
                ),
                ("mat", p.get("mat", st("iron_dark"))),
            ]),
        ),
        (
            n.of("brim"),
            obj([
                (
                    "torus",
                    obj([
                        ("r", p.len("brim_r", default_brim)?),
                        ("tube", p.len("brim_tube", st("6mm"))?),
                    ]),
                ),
                ("attach", attach(format!("{bowl}.bottom"), "center")),
                ("align", follow("down")),
                ("mat", p.get("trim_mat", st("brass"))),
            ]),
        ),
        (
            n.of("finial"),
            obj([
                (
                    "revolve",
                    obj([(
                        "profile",
                        arr([
                            pt(J::Num(0.0), J::Num(0.0)),
                            pt(s(&fh, 0.15, "finial_h")?, J::Num(0.0)),
                            pt(s(&fh, 0.12, "finial_h")?, s(&fh, 0.3, "finial_h")?),
                            pt(s(&fh, 0.05, "finial_h")?, s(&fh, 0.85, "finial_h")?),
                            pt(J::Num(0.0), fh.clone()),
                        ]),
                    )]),
                ),
                ("attach", attach(format!("{bowl}.top"), "bottom")),
                ("align", follow("up")),
                ("mat", p.get("trim_mat", st("brass"))),
            ]),
        ),
        (
            n.of("flap"),
            obj([
                (
                    "revolve",
                    obj([
                        (
                            "profile",
                            arr([
                                pt(r.clone(), J::Num(0.0)),
                                pt(s(&r, 1.06, "r")?, J::Num(0.0)),
                                pt(s(&r, 1.3, "r")?, neg_flap.clone()),
                                pt(s(&r, 1.22, "r")?, neg_flap),
                            ]),
                        ),
                        ("angle_deg", J::Num(flap_deg)),
                    ]),
                ),
                ("attach", attach(format!("{bowl}.bottom"), "top")),
                ("align", follow("down")),
                // Revolve sweeps from local +X toward +Z (+90 deg); rotating +Y by (90 + flap_deg/2)
                // sends the flap midpoint to -Z (back of neck) and centers the open gap on +Z (face).
                ("rot_deg", crate::nums([0.0, 90.0 + flap_deg / 2.0, 0.0])),
                ("mat", p.get("flap_mat", st("navy_cloth"))),
            ]),
        ),
    ])
}

fn pedestal_two_tier(n: &Names, p: &Params) -> R<Vec<(String, J)>> {
    let r = p.len("r", st("30cm"))?;
    let h = p.len("h", st("12cm"))?;
    let low = n.of("low");
    let mat = p.get("mat", st("stone"));
    Ok(vec![
        (
            low.clone(),
            obj([
                ("cyl", obj([("r", r.clone()), ("h", h.clone())])),
                ("pivot", st("bottom")),
                ("mat", mat.clone()),
            ]),
        ),
        (
            n.of("high"),
            obj([
                (
                    "cyl",
                    obj([
                        ("r", p.scaled(&r, p.ratio("top_scale", 0.7, 1.0)?, "r")?),
                        ("h", p.scaled(&h, p.ratio("top_h_scale", 0.8, 4.0)?, "h")?),
                    ]),
                ),
                ("attach", attach(format!("{low}.top"), "bottom")),
                ("align", follow("up")),
                ("mat", mat),
            ]),
        ),
    ])
}

fn human_face(n: &Names, p: &Params) -> R<Vec<(String, J)>> {
    let scale = p.ratio("scale", 1.0, f64::MAX)?;
    let l = |v: &str| p.scaled(&st(v), scale, "scale");
    let attachment = |to: &str, own: &str, gap: &str| -> R<J> {
        Ok(obj([("to", st(to)), ("own", st(own)), ("gap", l(gap)?)]))
    };
    let flag = |key: &str, default: bool| -> R<bool> {
        match p.get(key, J::Bool(default)) {
            J::Bool(value) => Ok(value),
            other => fail_hint(
                format!("{}.{key} must be a boolean, got {}", p.ctx, other.dump()),
                "Use true or false.",
            ),
        }
    };
    let eye = n.of("eye.L");
    let mut parts = vec![
        (
            eye.clone(),
            obj([
                (
                    "sphere",
                    obj([
                        ("r", l("1.1cm")?),
                        ("scale", crate::nums([1.25, 0.8, 0.7])),
                        ("segs", J::Num(12.0)),
                        ("rings", J::Num(8.0)),
                    ]),
                ),
                ("mirror", J::Bool(true)),
                ("attach", attachment("head.eye.L", "center", "-2mm")?),
                ("mat", p.get("eye_mat", st("ivory"))),
            ]),
        ),
        (
            n.of("pupil.L"),
            obj([
                (
                    "sphere",
                    obj([
                        ("r", l("5.5mm")?),
                        ("segs", J::Num(10.0)),
                        ("rings", J::Num(6.0)),
                    ]),
                ),
                ("mirror", J::Bool(true)),
                (
                    "attach",
                    attachment(&format!("{eye}.front"), "center", "-2.5mm")?,
                ),
                ("mat", p.get("pupil_mat", st("hair"))),
            ]),
        ),
    ];
    if flag("brows", true)? {
        parts.push((
            n.of("brow.L"),
            obj([
                (
                    "box",
                    obj([
                        ("size", arr([l("3.2cm")?, l("6mm")?, l("9mm")?])),
                        ("bevel", l("2mm")?),
                    ]),
                ),
                ("mirror", J::Bool(true)),
                ("attach", attachment("head.brow.L", "center", "1mm")?),
                ("rot_deg", crate::nums([0.0, 0.0, -7.0])),
                ("mat", p.get("hair_mat", st("hair"))),
            ]),
        ));
    }
    parts.push((
        n.of("nose"),
        obj([
            (
                "cone",
                obj([
                    ("r", l("1.3cm")?),
                    ("r_top", l("4mm")?),
                    ("h", l("3.4cm")?),
                    ("axis", st("front")),
                    ("segs", J::Num(12.0)),
                ]),
            ),
            ("attach", attachment("head.nose", "center", "3mm")?),
            ("rot_deg", crate::nums([12.0, 0.0, 0.0])),
            ("mat", p.get("skin_mat", st("skin"))),
        ]),
    ));
    parts.push((
        n.of("lips"),
        obj([
            (
                "box",
                obj([
                    ("size", arr([l("3.2cm")?, l("9mm")?, l("1.0cm")?])),
                    ("bevel", l("3mm")?),
                ]),
            ),
            ("attach", attachment("head.mouth", "center", "1mm")?),
            ("mat", p.get("lip_mat", st("lacquer_red"))),
        ]),
    ));
    if flag("ears", true)? {
        parts.push((
            n.of("ear.L"),
            obj([
                (
                    "sphere",
                    obj([
                        ("r", l("1.8cm")?),
                        ("scale", crate::nums([0.42, 1.05, 0.68])),
                        ("segs", J::Num(12.0)),
                        ("rings", J::Num(8.0)),
                    ]),
                ),
                ("mirror", J::Bool(true)),
                ("attach", attachment("head.ear.L", "center", "0mm")?),
                ("mat", p.get("skin_mat", st("skin"))),
            ]),
        ));
    }
    if flag("mustache", false)? {
        parts.push((
            n.of("mustache.L"),
            obj([
                (
                    "tube",
                    obj([
                        (
                            "path",
                            arr([
                                arr([l("3mm")?, l("0mm")?, l("4mm")?]),
                                arr([l("2.8cm")?, l("-5mm")?, l("2mm")?]),
                                arr([l("5.2cm")?, l("-2.2cm")?, l("-4mm")?]),
                            ]),
                        ),
                        ("r_start", l("6mm")?),
                        ("r_end", l("2mm")?),
                        ("segs", J::Num(10.0)),
                    ]),
                ),
                ("mirror", J::Bool(true)),
                (
                    "attach",
                    obj([
                        ("to", st("head.mouth")),
                        ("own", st("origin")),
                        ("offset", arr([J::Num(0.0), l("7mm")?, l("2mm")?])),
                    ]),
                ),
                ("mat", p.get("hair_mat", st("hair"))),
            ]),
        ));
    }
    if flag("beard", false)? {
        parts.push((
            n.of("beard"),
            obj([
                (
                    "cone",
                    obj([
                        ("r", l("2.8cm")?),
                        ("r_top", l("5mm")?),
                        (
                            "h",
                            p.scaled(&p.len("beard_len", st("11cm"))?, scale, "beard_len")?,
                        ),
                        ("axis", st("down")),
                        ("segs", J::Num(14.0)),
                    ]),
                ),
                ("attach", attachment("head.chin", "top", "-5mm")?),
                ("mat", p.get("hair_mat", st("hair"))),
            ]),
        ));
    }
    Ok(parts)
}

/// Expands `kits` (`{"<prefix>": {"kit": "...", ...}}`) and `parts` entries carrying `"kit"`.
pub fn expand_kits(kits_j: &J, parts_obj: &mut BTreeMap<String, J>) -> R<()> {
    let mut instances: Vec<(String, J, String)> = vec![];
    match kits_j {
        J::Null => {}
        J::Obj(o) => {
            for (prefix, inst) in o {
                instances.push((prefix.clone(), inst.clone(), format!("kits.{prefix}")));
            }
        }
        other => {
            return fail_hint(
                format!(
                    "kits must be an object keyed by instance name, got {}",
                    other.dump()
                ),
                "Example: \"kits\": {\"hilt\": {\"kit\": \"sword_hilt\", \"attach\": {\"to\": \"hand.R.grip\"}}}",
            );
        }
    }
    let in_parts: Vec<String> = parts_obj
        .iter()
        .filter(|(_, v)| v["kit"] != J::Null)
        .map(|(k, _)| k.clone())
        .collect();
    for prefix in in_parts {
        if let Some(inst) = parts_obj.remove(&prefix) {
            instances.push((prefix.clone(), inst, format!("parts.{prefix}")));
        }
    }
    for (prefix, inst, ctx) in instances {
        let J::Obj(o) = &inst else {
            return fail_hint(
                format!("{ctx}: a kit instance must be an object"),
                "Example: {\"kit\": \"pedestal_two_tier\", \"r\": \"30cm\"}",
            );
        };
        let kit = match o.get("kit").unwrap_or(&J::Null) {
            J::Str(k) if KIT_NAMES.contains(&k.as_str()) => k.as_str(),
            other => {
                let shown = other.dump();
                let near = match other {
                    J::Str(k) => suggest_closest(k, KIT_NAMES)
                        .map(|c| format!("Did you mean {c:?}? "))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                return fail_hint(
                    format!("{ctx}.kit: unknown kit {shown}"),
                    format!("{near}Kits: {}.", KIT_NAMES.join(", ")),
                );
            }
        };
        let allowed: Vec<&str> = ["kit"]
            .into_iter()
            .chain(params(kit).iter().copied())
            .chain(ROOT_KEYS)
            .chain(SHARED_KEYS)
            .collect();
        if let Some(k) = o.keys().find(|k| !allowed.contains(&k.as_str())) {
            let near = suggest_closest(k, allowed.iter().copied())
                .map(|c| format!("Did you mean {c:?}? "))
                .unwrap_or_default();
            return fail_hint(
                format!("{ctx}: unknown key {k:?} for kit {kit:?}"),
                format!("{near}Allowed keys: {}.", allowed.join(", ")),
            );
        }
        let names = Names::new(&prefix);
        let wants_mirror = matches!(o.get("mirror"), Some(J::Bool(true) | J::Str(_)))
            || o.get("flip") == Some(&J::Bool(true));
        if wants_mirror && names.side.is_empty() {
            return fail_hint(
                format!("{ctx}: mirror/flip needs a side-suffixed instance name"),
                format!(
                    "Rename the instance to \"{prefix}.L\"; its parts become {}.",
                    Names::new(&format!("{prefix}.L")).of("<part>")
                ),
            );
        }
        let p = Params { o, ctx: &ctx };
        let mut generated = match kit {
            "sword_hilt" => sword_hilt(&names, &p)?,
            "joseon_helm" => joseon_helm(&names, &p)?,
            "human_face" => human_face(&names, &p)?,
            _ => pedestal_two_tier(&names, &p)?,
        };
        for (i, (_, part)) in generated.iter_mut().enumerate() {
            let keys: &[&str] = if i == 0 { &ROOT_KEYS } else { &[] };
            for &k in keys.iter().chain(SHARED_KEYS.iter()) {
                if let Some(v) = o.get(k) {
                    part[k] = v.clone();
                }
            }
        }
        for (name, part) in generated {
            if let Some(existing) = parts_obj.get_mut(&name) {
                fn merge(defaults: J, user: &mut J) {
                    if let (J::Obj(defaults), J::Obj(user)) = (defaults, user) {
                        for (key, value) in defaults {
                            if let Some(current) = user.get_mut(&key) {
                                merge(value, current);
                            } else {
                                user.insert(key, value);
                            }
                        }
                    }
                }
                merge(part, existing);
            } else {
                parts_obj.insert(name, part);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::units::tests::err_parts;
    use crate::parse;

    fn expand(kits: &str, parts: &str) -> R<BTreeMap<String, J>> {
        let mut p = parse(parts.as_bytes())?.obj()?.clone();
        expand_kits(&parse(kits.as_bytes())?, &mut p)?;
        Ok(p)
    }

    #[test]
    fn sword_hilt_expands_to_attached_parts() {
        let p = expand(
            r#"{"hilt":{"kit":"sword_hilt","grip_len":"0.06H","attach":{"to":"hand.R.grip"},"deform":"rigid"}}"#,
            "{}",
        )
        .unwrap();
        assert_eq!(
            p.keys().collect::<Vec<_>>(),
            ["hilt_ferrule", "hilt_grip", "hilt_guard", "hilt_pommel"]
        );
        let grip = &p["hilt_grip"];
        assert_eq!(grip["attach"]["to"], st("hand.R.grip"));
        assert_eq!(grip["pivot"], st("center"));
        assert_eq!(grip["finish"].items().unwrap().len(), 3);
        assert_eq!(
            grip["finish"].items().unwrap()[1]["groove"]["ring"]["at"],
            st("0.03H")
        );
        assert_eq!(
            grip["revolve"]["profile"].items().unwrap()[4],
            arr([J::Num(0.0), st("0.06H")])
        );
        assert_eq!(p["hilt_ferrule"]["attach"]["to"], st("hilt_grip.top"));
        assert_eq!(p["hilt_guard"]["attach"]["to"], st("hilt_ferrule.top"));
        assert_eq!(p["hilt_pommel"]["attach"]["own"], st("top"));
        assert!(p.values().all(|v| v["deform"] == st("rigid")));
        assert_eq!(p["hilt_guard"]["attach"].obj().unwrap().len(), 2);
    }

    #[test]
    fn kit_field_inside_parts_is_replaced_by_its_parts() {
        let p = expand(
            "null",
            r#"{"helm":{"kit":"joseon_helm","r":"0.5hd","attach":{"to":"head.top","own":"bottom"}},"body":{"socket":{}}}"#,
        )
        .unwrap();
        assert_eq!(
            p.keys().collect::<Vec<_>>(),
            ["body", "helm_bowl", "helm_brim", "helm_finial", "helm_flap"]
        );
        assert_eq!(p["helm_bowl"]["attach"]["to"], st("head.top"));
        assert_eq!(p["helm_brim"]["torus"]["r"], st("0.65hd"));
        assert_eq!(p["helm_flap"]["revolve"]["angle_deg"], J::Num(220.0));
        assert_eq!(p["helm_finial"]["attach"]["to"], st("helm_bowl.top"));
        let p = expand(r#"{"base":{"kit":"pedestal_two_tier","r":"40cm"}}"#, "{}").unwrap();
        assert_eq!(p["base_high"]["cyl"]["r"], st("28cm"));
        assert_eq!(p["base_high"]["attach"]["to"], st("base_low.top"));
        assert_eq!(p["base_low"]["pivot"], st("bottom"));
    }

    #[test]
    fn side_suffixed_instances_keep_mirrorable_names() {
        let p = expand(r#"{"hilt.L":{"kit":"sword_hilt","mirror":true}}"#, "{}").unwrap();
        assert!(p.contains_key("hilt_grip.L"));
        assert_eq!(p["hilt_ferrule.L"]["attach"]["to"], st("hilt_grip.L.top"));
        assert!(p.values().all(|v| v["mirror"] == J::Bool(true)));
        let (_, h) = err_parts(expand(
            r#"{"hilt":{"kit":"sword_hilt","mirror":true}}"#,
            "{}",
        ));
        assert!(h.contains("hilt.L"), "{h}");
    }

    #[test]
    fn kit_mistakes_explain_the_fix() {
        let (_, h) = err_parts(expand(r#"{"x":{"kit":"sword_hlt"}}"#, "{}"));
        assert!(
            h.contains("\"sword_hilt\"") && h.contains("pedestal_two_tier"),
            "{h}"
        );
        let p = expand(
            r#"{"x":{"kit":"pedestal_two_tier"}}"#,
            r#"{"x_low":{"cyl":{"r":"50cm"}}}"#,
        )
        .unwrap();
        assert_eq!(p["x_low"]["cyl"]["r"], st("50cm"));
        let (_, h) = err_parts(expand(
            r#"{"x":{"kit":"pedestal_two_tier","radius":"1m"}}"#,
            "{}",
        ));
        assert!(h.contains("Allowed keys"), "{h}");
        assert!(expand(r#"{"x":{"kit":"pedestal_two_tier","r":"big"}}"#, "{}").is_err());
        assert!(expand(r#"["x"]"#, "{}").is_err());
    }

    #[test]
    fn human_face_expands_and_accepts_overrides() {
        let p = expand(
            r#"{"face":{"kit":"human_face","scale":2,"mustache":true,"beard":true,"brows":false}}"#,
            r#"{"face_eye.L":{"mat":"jade"}}"#,
        )
        .unwrap();
        assert_eq!(p["face_eye.L"]["sphere"]["r"], st("2.2cm"));
        assert_eq!(p["face_eye.L"]["mat"], st("jade"));
        assert_eq!(p["face_pupil.L"]["attach"]["to"], st("face_eye.L.front"));
        assert!(!p.contains_key("face_brow.L"));
        assert_eq!(p["face_mustache.L"]["mirror"], J::Bool(true));
        assert_eq!(p["face_beard"]["cone"]["h"], st("22cm"));
    }

    #[test]
    fn scaling_keeps_the_unit() {
        assert_eq!(scale_len(&st("0.5hd"), 1.3, "t").unwrap(), st("0.65hd"));
        assert_eq!(scale_len(&st("1.4cm"), 0.5, "t").unwrap(), st("0.7cm"));
        assert_eq!(scale_len(&J::Num(2.0), 0.25, "t").unwrap(), J::Num(0.5));
        assert_eq!(scale_len(&st("0"), 3.0, "t").unwrap(), J::Num(0.0));
        assert!(scale_len(&st("12"), 2.0, "t").is_err());
    }
}
