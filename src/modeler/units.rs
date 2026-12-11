//! Boundary parsing of lengths, proportions and named directions, plus the one rotation rule
//! (`align` first, `rot_deg` Euler composed on the right with the `assemble` Z·Y·X convention).
use super::types::{AlignSpec, Dir, Length, ProportionPreset, UnitContext};
use crate::{J, Q, R, V, fail_hint};

const LEN_EXAMPLES: &str =
    "\"0.12H\", \"1.1hd\", \"3cm\", \"8mm\", \"1.5m\" (or a bare number in meters)";
const DIR_NAMES: &str = "up, down, front, back, left, right, out, in";

/// Length suffix accepted inside unit strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LenUnit {
    Mm,
    Cm,
    M,
    /// Character height (`units.H`).
    H,
    /// Head unit (`units.hd`).
    Hd,
}

impl LenUnit {
    /// Checked in this order so `mm`/`cm` are not read as `m`.
    const SUFFIXES: [(&'static str, LenUnit); 5] = [
        ("mm", LenUnit::Mm),
        ("cm", LenUnit::Cm),
        ("hd", LenUnit::Hd),
        ("m", LenUnit::M),
        ("H", LenUnit::H),
    ];
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::H => "H",
            Self::Hd => "hd",
        }
    }
}

/// Splits `"<number><unit>"` (spaces allowed around the number) into a finite number and its unit.
/// This is the single length grammar; `kits` reuses it to scale lengths without resolving units.
pub(crate) fn split_len(s: &str) -> Option<(f64, LenUnit)> {
    let s = s.trim();
    let (num, unit) = LenUnit::SUFFIXES
        .iter()
        .find_map(|&(suf, u)| s.strip_suffix(suf).map(|n| (n.trim(), u)))?;
    let x: f64 = num.parse().ok()?;
    x.is_finite().then_some((x, unit))
}

/// A unitless string is only unambiguous when it is zero (`"0"`, `"0.0"`).
pub(crate) fn is_unitless_zero(s: &str) -> bool {
    s.trim().parse::<f64>() == Ok(0.0)
}

fn json_kind(v: &J) -> &'static str {
    match v {
        J::Null => "null",
        J::Bool(_) => "a boolean",
        J::Num(_) => "a number",
        J::Str(_) => "a string",
        J::Arr(_) => "an array",
        J::Obj(_) => "an object",
    }
}

impl ProportionPreset {
    pub fn parse(s: &str) -> R<Self> {
        match s.trim() {
            "real_7_5" => Ok(Self::Real7_5),
            "hero_8" => Ok(Self::Hero8),
            "stylized_6" => Ok(Self::Stylized6),
            "chibi_3" | "chibi" => Ok(Self::Chibi3),
            other => fail_hint(
                format!("units.proportion: unknown proportion {other:?}"),
                "Choose proportion from: real_7_5, hero_8, stylized_6, chibi_3 (or set numeric units.heads).",
            ),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Real7_5 => "real_7_5",
            Self::Hero8 => "hero_8",
            Self::Stylized6 => "stylized_6",
            Self::Chibi3 => "chibi_3",
        }
    }
    pub fn default_heads(self) -> f64 {
        match self {
            Self::Real7_5 => 7.5,
            Self::Hero8 => 8.0,
            Self::Stylized6 => 6.0,
            Self::Chibi3 => 3.0,
        }
    }
}

/// `units.H` / `units.hd` must be absolute (they define `H` and `hd` themselves).
fn absolute_len(v: &J, key: &str) -> R<Option<f64>> {
    let hint = format!(
        "Write units.{key} as an absolute length such as \"1.78m\", \"178cm\" or \"1780mm\"."
    );
    let m = match v {
        J::Null => return Ok(None),
        J::Num(x) => *x,
        J::Str(s) => match split_len(s) {
            Some((x, LenUnit::Mm)) => x * 1e-3,
            Some((x, LenUnit::Cm)) => x * 1e-2,
            Some((x, LenUnit::M)) => x,
            Some((_, u)) => {
                return fail_hint(
                    format!("units.{key}: {s:?} uses the relative unit {:?}", u.suffix()),
                    hint,
                );
            }
            None => return fail_hint(format!("units.{key}: cannot read length {s:?}"), hint),
        },
        other => {
            return fail_hint(
                format!("units.{key}: expected a length, got {}", json_kind(other)),
                hint,
            );
        }
    };
    if m.is_finite() && m > 0.0 {
        Ok(Some(m))
    } else {
        fail_hint(format!("units.{key} must be > 0 (got {m} m)"), hint)
    }
}

impl UnitContext {
    /// Parses `job["units"]` (`null` allowed: no `H`/`hd`, proportion `real_7_5`).
    pub fn from_json(j: &J) -> R<Self> {
        const KEYS: [&str; 4] = ["H", "hd", "heads", "proportion"];
        let o = match j {
            J::Null => &Default::default(),
            J::Obj(o) => o,
            other => {
                return fail_hint(
                    format!("units must be an object, got {}", json_kind(other)),
                    "Example: \"units\": {\"H\": \"1.78m\", \"proportion\": \"real_7_5\"}",
                );
            }
        };
        if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return fail_hint(
                format!("units: unknown key {k:?}"),
                format!("Allowed keys: {}.", KEYS.join(", ")),
            );
        }
        let proportion = match o.get("proportion").unwrap_or(&J::Null) {
            J::Null => ProportionPreset::Real7_5,
            J::Str(s) => ProportionPreset::parse(s)?,
            other => {
                return fail_hint(
                    format!(
                        "units.proportion: expected a string, got {}",
                        json_kind(other)
                    ),
                    "Choose proportion from: real_7_5, hero_8, stylized_6, chibi_3 (or set numeric units.heads).",
                );
            }
        };
        let explicit_heads = match o.get("heads").unwrap_or(&J::Null) {
            J::Null => None,
            J::Num(x) if *x > 1.0 => Some(*x),
            other => {
                return fail_hint(
                    format!("units.heads must be a number > 1, got {}", other.dump()),
                    "Heads = character height / head height, e.g. 7.5 (real), 8 (hero), 3 (chibi).",
                );
            }
        };
        let h = absolute_len(o.get("H").unwrap_or(&J::Null), "H")?;
        let hd = absolute_len(o.get("hd").unwrap_or(&J::Null), "hd")?;
        let mut heads = explicit_heads.unwrap_or(proportion.default_heads());
        let (height_m, head_m) = match (h, hd) {
            (Some(h), None) => (Some(h), Some(h / heads)),
            (None, Some(d)) => (Some(d * heads), Some(d)),
            (Some(h), Some(d)) => {
                let ratio = h / d;
                if ratio <= 1.0 {
                    return fail_hint(
                        format!("units.hd ({d} m) must be smaller than units.H ({h} m)"),
                        "Give only units.H (hd = H / heads) or a head height well below H.",
                    );
                }
                if let Some(eh) = explicit_heads
                    && ((ratio - eh) / eh).abs() > 0.01
                {
                    return fail_hint(
                        format!("units: H / hd = {ratio:.3} contradicts heads = {eh}"),
                        "Give two of H, hd, heads; the third is derived.",
                    );
                }
                heads = ratio;
                (Some(h), Some(d))
            }
            (None, None) => (None, None),
        };
        Ok(Self {
            height_m,
            head_m,
            proportion,
            heads,
        })
    }

    pub fn parse_len(&self, v: &J, ctx: &str) -> R<Length> {
        let s = match v {
            J::Num(x) if x.is_finite() => return Ok(Length(*x)),
            J::Str(s) => s,
            J::Null => {
                return fail_hint(
                    format!("{ctx} is required (there is no default length)"),
                    format!("Give a length: {LEN_EXAMPLES}."),
                );
            }
            other => {
                return fail_hint(
                    format!("{ctx}: expected a length, got {}", json_kind(other)),
                    format!("Give a length: {LEN_EXAMPLES}."),
                );
            }
        };
        if is_unitless_zero(s) {
            return Ok(Length(0.0));
        }
        let Some((x, unit)) = split_len(s) else {
            return fail_hint(
                format!("{ctx}: cannot read length {s:?} (a unit is required)"),
                format!("Write a number with a unit: {LEN_EXAMPLES}."),
            );
        };
        let k = match unit {
            LenUnit::Mm => 1e-3,
            LenUnit::Cm => 1e-2,
            LenUnit::M => 1.0,
            LenUnit::H => match self.height_m {
                Some(h) => h,
                None => {
                    return fail_hint(
                        format!("{ctx}: {s:?} uses H but the character height is not set"),
                        "Set \"units\": {\"H\": \"1.78m\"} to use H lengths.",
                    );
                }
            },
            LenUnit::Hd => match self.head_m {
                Some(d) => d,
                None => {
                    return fail_hint(
                        format!("{ctx}: {s:?} uses hd but the head unit is not set"),
                        "Set \"units\": {\"H\": \"1.78m\"} (hd = H / heads) or \"units\": {\"hd\": \"23.7cm\"} to use hd lengths.",
                    );
                }
            },
        };
        Ok(Length(x * k))
    }

    pub fn parse_pos_len(&self, v: &J, ctx: &str) -> R<f64> {
        let m = self.parse_len(v, ctx)?.m();
        if m.is_finite() && m > 0.0 {
            Ok(m)
        } else {
            fail_hint(
                format!("{ctx} must be > 0 (got {m} m)"),
                "Use a positive length such as \"3cm\" or \"0.1H\".",
            )
        }
    }

    pub fn parse_nonneg_len(&self, v: &J, ctx: &str) -> R<f64> {
        let m = self.parse_len(v, ctx)?.m();
        if m >= 0.0 {
            Ok(m)
        } else {
            fail_hint(
                format!("{ctx} must be >= 0 (got {m} m)"),
                "Use zero or a positive length such as \"4mm\".",
            )
        }
    }

    pub fn parse_vec3(&self, v: &J, ctx: &str) -> R<V> {
        match v {
            J::Arr(a) if a.len() == 3 => Ok(V(
                self.parse_len(&a[0], &format!("{ctx}[0]"))?.m(),
                self.parse_len(&a[1], &format!("{ctx}[1]"))?.m(),
                self.parse_len(&a[2], &format!("{ctx}[2]"))?.m(),
            )),
            other => fail_hint(
                format!("{ctx}: expected [x, y, z], got {}", other.dump()),
                "Write three lengths, e.g. [0, \"1.2m\", \"3cm\"] (+X = character left, +Y = up, +Z = front).",
            ),
        }
    }
}

impl Dir {
    pub fn parse(s: &str, ctx: &str) -> R<Self> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "up" => Self::Up,
            "down" => Self::Down,
            "front" => Self::Front,
            "back" => Self::Back,
            "left" => Self::Left,
            "right" => Self::Right,
            "out" => Self::Out,
            "in" => Self::In,
            _ => {
                return fail_hint(
                    format!("{ctx}: unknown direction {s:?}"),
                    format!("Use one of: {DIR_NAMES} (left = +X = character left)."),
                );
            }
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
            Self::Out => "out",
            Self::In => "in",
        }
    }
    /// Fixed axis in the part's local frame; `out`/`in` depend on the placement surface.
    pub fn local_axis(self) -> Option<V> {
        match self {
            Self::Up => Some(V(0.0, 1.0, 0.0)),
            Self::Down => Some(V(0.0, -1.0, 0.0)),
            Self::Front => Some(V(0.0, 0.0, 1.0)),
            Self::Back => Some(V(0.0, 0.0, -1.0)),
            Self::Left => Some(V(1.0, 0.0, 0.0)),
            Self::Right => Some(V(-1.0, 0.0, 0.0)),
            Self::Out | Self::In => None,
        }
    }
    /// World direction; `out` is the placement normal (`+Z` when degenerate), `in` its opposite.
    pub fn resolve(self, out_normal: V) -> V {
        let out = if out_normal.len() > 1e-12 {
            out_normal.unit()
        } else {
            V(0.0, 0.0, 1.0)
        };
        match self {
            Self::Out => out,
            Self::In => -out,
            fixed => fixed.local_axis().unwrap_or(out),
        }
    }
    pub fn mirror_x(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            other => other,
        }
    }
}

/// Right-handed rotation of `deg` degrees about the unit `axis`.
pub(crate) fn axis_deg(axis: V, deg: f64) -> Q {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    Q(axis.unit() * s, c)
}

/// `align` (own axis onto a direction, optional second-axis lock, twist about the target) and then
/// `rot_deg` Euler composed on the right, i.e. applied first in the part's local frame.
pub fn solve_rotation(align: Option<&AlignSpec>, rot_deg: Option<[f64; 3]>, out_normal: V) -> Q {
    let mut q = Q::default();
    if let Some(a) = align {
        // Own axes are local; `out`/`in` (rejected by the parser) fall back to local +Z/-Z.
        let local = |d: Dir| d.resolve(V(0.0, 0.0, 1.0));
        let to_v = a.primary_to.resolve(out_normal);
        q = Q::arc(local(a.primary_own), to_v);
        if let Some((own2, to2)) = a.secondary {
            let w = q.rot(local(own2));
            let t = to2.resolve(out_normal);
            let wp = w - to_v * w.dot(to_v);
            let tp = t - to_v * t.dot(to_v);
            if wp.len() > 1e-9 && tp.len() > 1e-9 {
                let ang = wp.cross(tp).dot(to_v).atan2(wp.dot(tp));
                q = axis_deg(to_v, ang.to_degrees()) * q;
            }
        }
        if a.twist_deg != 0.0 {
            q = axis_deg(to_v, a.twist_deg) * q;
        }
    }
    if let Some([rx, ry, rz]) = rot_deg {
        let euler =
            axis_deg(V(0.0, 0.0, 1.0), rz) * axis_deg(V::Y, ry) * axis_deg(V(1.0, 0.0, 0.0), rx);
        q = q * euler;
    }
    q.unit()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{obj, parse, st};

    /// Error text and hint of a `fail_hint` error (hint is empty for plain errors).
    pub(crate) fn err_parts<T: std::fmt::Debug>(r: R<T>) -> (String, String) {
        let e = r.expect_err("expected an error");
        let hint = e
            .downcast_ref::<crate::HintError>()
            .map(|h| h.hint.clone())
            .unwrap_or_default();
        (e.to_string(), hint)
    }

    pub(crate) fn close(a: V, b: V) -> bool {
        (a - b).len() < 1e-9
    }

    fn units(s: &str) -> UnitContext {
        UnitContext::from_json(&parse(s.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn unit_strings_convert_to_meters() {
        let u = units(r#"{"H":"1.8m"}"#);
        assert_eq!(u.heads, 7.5);
        assert!((u.head_m.unwrap() - 0.24).abs() < 1e-12);
        let len = |s: &str| u.parse_len(&st(s), "t").unwrap().m();
        assert!((len("0.5H") - 0.9).abs() < 1e-12);
        assert!((len("1.1hd") - 0.264).abs() < 1e-12);
        assert!((len("3cm") - 0.03).abs() < 1e-12);
        assert!((len("8mm") - 0.008).abs() < 1e-12);
        assert!((len("1.5m") - 1.5).abs() < 1e-12);
        assert!((len(" -0.25hd ") + 0.06).abs() < 1e-12);
        assert_eq!(len("0"), 0.0);
        assert_eq!(len("0.0"), 0.0);
        assert_eq!(u.parse_len(&J::Num(0.25), "t").unwrap().m(), 0.25);
        let v = u
            .parse_vec3(&parse(br#"[0, "1m", "-2cm"]"#).unwrap(), "t")
            .unwrap();
        assert!(close(v, V(0.0, 1.0, -0.02)));
    }

    #[test]
    fn head_unit_and_height_derive_each_other() {
        let u = units(r#"{"hd":"24cm","proportion":"hero_8"}"#);
        assert!((u.height_m.unwrap() - 1.92).abs() < 1e-12);
        let u = units(r#"{"H":"178cm","hd":"0.25m"}"#);
        assert_eq!((u.height_m, u.head_m), (Some(1.78), Some(0.25)));
        assert!((u.heads - 7.12).abs() < 1e-12);
        let u = units(r#"{"H":"1.2m","proportion":"chibi"}"#);
        assert_eq!(u.proportion, ProportionPreset::Chibi3);
        assert!((u.head_m.unwrap() - 0.4).abs() < 1e-12);
        let u = UnitContext::from_json(&J::Null).unwrap();
        assert_eq!((u.height_m, u.head_m, u.heads), (None, None, 7.5));
    }

    #[test]
    fn bad_lengths_explain_the_fix() {
        let u = units("{}");
        let (e, h) = err_parts(u.parse_len(&st("5"), "parts.a.box.size[0]"));
        assert!(
            e.contains("parts.a.box.size[0]") && h.contains("3cm"),
            "{e} / {h}"
        );
        let (_, h) = err_parts(u.parse_len(&st("0.1H"), "t"));
        assert!(h.contains(r#""units": {"H": "1.78m"}"#), "{h}");
        let (_, h) = err_parts(u.parse_len(&st("2hd"), "t"));
        assert!(h.contains(r#""H": "1.78m""#) && h.contains("hd"), "{h}");
        let (e, _) = err_parts(u.parse_len(&J::Null, "parts.a.cyl.h"));
        assert!(e.contains("required"), "{e}");
        assert!(u.parse_len(&st("3 inch"), "t").is_err());
        assert!(u.parse_len(&st("infcm"), "t").is_err());
        assert!(u.parse_pos_len(&st("0"), "t").is_err());
        assert!(u.parse_pos_len(&st("-1cm"), "t").is_err());
        assert_eq!(u.parse_nonneg_len(&st("0"), "t").unwrap(), 0.0);
        assert!(u.parse_nonneg_len(&st("-1mm"), "t").is_err());
        assert!(u.parse_vec3(&parse(b"[1, 2]").unwrap(), "t").is_err());
    }

    #[test]
    fn bad_units_block_explains_the_fix() {
        let (_, h) = err_parts(UnitContext::from_json(&obj([("proportion", st("giant"))])));
        assert!(h.contains("real_7_5") && h.contains("chibi_3"), "{h}");
        assert!(UnitContext::from_json(&st("1.78m")).is_err());
        assert!(UnitContext::from_json(&obj([("H", st("7hd"))])).is_err());
        assert!(UnitContext::from_json(&obj([("height", st("1.7m"))])).is_err());
        let both = parse(br#"{"H":"1.8m","hd":"0.24m","heads":6}"#).unwrap();
        assert!(UnitContext::from_json(&both).is_err());
    }

    #[test]
    fn directions_parse_mirror_and_resolve() {
        assert_eq!(Dir::parse(" Front ", "t").unwrap(), Dir::Front);
        let (_, h) = err_parts(Dir::parse("north", "t"));
        assert!(
            h.contains("up, down, front, back, left, right, out, in"),
            "{h}"
        );
        assert_eq!(Dir::Left.mirror_x(), Dir::Right);
        assert_eq!(Dir::Right.mirror_x(), Dir::Left);
        assert_eq!(Dir::Out.mirror_x(), Dir::Out);
        assert!(close(Dir::Left.local_axis().unwrap(), V(1.0, 0.0, 0.0)));
        assert!(Dir::In.local_axis().is_none());
        assert!(close(Dir::Out.resolve(V(0.0, 2.0, 0.0)), V::Y));
        assert!(close(Dir::In.resolve(V(0.0, 2.0, 0.0)), V(0.0, -1.0, 0.0)));
        assert!(close(Dir::Out.resolve(V::default()), V(0.0, 0.0, 1.0)));
        assert!(close(Dir::Back.resolve(V::Y), V(0.0, 0.0, -1.0)));
    }

    fn align(own: Dir, to: Dir, secondary: Option<(Dir, Dir)>, twist_deg: f64) -> AlignSpec {
        AlignSpec {
            primary_own: own,
            primary_to: to,
            secondary,
            twist_deg,
        }
    }

    #[test]
    fn align_puts_own_axis_on_target_and_locks_second_axis() {
        let up_to_front = align(Dir::Up, Dir::Front, None, 0.0);
        let q = solve_rotation(Some(&up_to_front), None, V::Y);
        assert!(close(q.rot(V::Y), V(0.0, 0.0, 1.0)));
        let n = V(1.0, 1.0, 0.0).unit();
        let q = solve_rotation(Some(&align(Dir::Up, Dir::Out, None, 0.0)), None, n);
        assert!(close(q.rot(V::Y), n));
        // Up onto front, then own front locked onto down.
        let locked = align(Dir::Up, Dir::Front, Some((Dir::Front, Dir::Down)), 0.0);
        let q = solve_rotation(Some(&locked), None, V::Y);
        assert!(close(q.rot(V::Y), V(0.0, 0.0, 1.0)));
        assert!(close(q.rot(V(0.0, 0.0, 1.0)), V(0.0, -1.0, 0.0)));
        // Twist turns about the target axis only.
        let q = solve_rotation(Some(&align(Dir::Up, Dir::Up, None, 90.0)), None, V::Y);
        assert!(close(q.rot(V::Y), V::Y));
        assert!(close(q.rot(V(1.0, 0.0, 0.0)), V(0.0, 0.0, -1.0)));
    }

    #[test]
    fn euler_matches_assemble_and_composes_on_the_right() {
        let rot = [30.0, -45.0, 60.0];
        let job = obj([("rot_deg", crate::nums(rot))]);
        let expect = crate::assemble::transform(&job).unwrap().q;
        let q = solve_rotation(None, Some(rot), V::Y);
        let p = V(0.3, -0.7, 0.2);
        assert!(close(q.rot(p), expect.rot(p)));
        let a = align(Dir::Up, Dir::Front, None, 0.0);
        let q = solve_rotation(Some(&a), Some(rot), V::Y);
        let qa = solve_rotation(Some(&a), None, V::Y);
        assert!(close(q.rot(p), qa.rot(expect.rot(p))));
    }

    #[test]
    fn length_grammar_splits_number_and_unit() {
        assert_eq!(split_len("12.5 cm"), Some((12.5, LenUnit::Cm)));
        assert_eq!(split_len("3mm"), Some((3.0, LenUnit::Mm)));
        assert_eq!(split_len("0.5hd"), Some((0.5, LenUnit::Hd)));
        assert_eq!(split_len("2H"), Some((2.0, LenUnit::H)));
        assert_eq!(split_len("m"), None);
        assert_eq!(split_len("pelvis"), None);
        assert!(is_unitless_zero("0.00") && !is_unitless_zero("1"));
    }
}
