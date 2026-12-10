//! One parser for RGB colour fields. Each field names its space, so a value written in the wrong range
//! gets a hint instead of rendering near-black or blown out. Schema descriptions use `Space::describe`'s words.
//! Besides the bare `[r,g,b]` in the field's own space, every field takes the tagged forms `"#rrggbb"`
//! (sRGB), `{"srgb":[r,g,b]}` (sRGB 0..255) and `{"linear":[r,g,b]}` (linear, 1 = white), converted to
//! the field's space (sRGB <-> linear with the piecewise sRGB transfer function).
use crate::{R, json::*};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Space {
    /// sRGB-encoded display value 0..255 (rounded to u8); decoded to linear where it is lit or blended.
    Srgb8,
    /// Linear 0..1: a reflectance or tint factor.
    Unit01,
    /// Linear, 1.0 = white, HDR above 1 up to the cap (`f64::INFINITY` = uncapped).
    LinearHdr(f64),
}
impl Space {
    fn describe(self) -> String {
        match self {
            Space::Srgb8 => "sRGB 0..255".into(),
            Space::Unit01 => "linear 0..1".into(),
            Space::LinearHdr(max) if max.is_finite() => format!("linear HDR 0..{max}"),
            Space::LinearHdr(_) => "linear HDR >=0".into(),
        }
    }
    fn max(self) -> f64 {
        match self {
            Space::Srgb8 => 255.,
            Space::Unit01 => 1.,
            Space::LinearHdr(max) => max,
        }
    }
}

/// `field` names the JSON path in messages. A bare 0..255 field holding only values <= 1 still parses
/// (results do not change) but adds a job warning; a bare linear field given whole numbers over its cap fails
/// with the 0..1 value. A tagged form is converted, then range-checked in the field's space.
pub(crate) fn parse(j: &J, space: Space, field: &str) -> R<[f64; 3]> {
    if let Some(c) = tagged(j, space, field)? {
        if c.iter().any(|x| !(0.0..=space.max()).contains(x)) {
            return Err(format!(
                "{field}: {} is {} in this field's space, outside {}",
                j.dump(),
                nums(c).dump(),
                space.describe()
            )
            .into());
        }
        return Ok(c);
    }
    let c = j
        .numbers::<3>()
        .map_err(|e| format!("{field}: {e}; expected [r,g,b] {}", space.describe()))?;
    if c.iter().any(|x| !(0.0..=space.max()).contains(x)) {
        let whole = c
            .iter()
            .all(|x| x.fract() == 0. && (0.0..=255.).contains(x));
        if space != Space::Srgb8 && whole {
            let linear = c.map(|x| (crate::material::decode(x / 255.) * 1000.).round() / 1000.);
            return Err(format!(
                "{field}: this field is {}; {} looks like 0..255 sRGB - did you mean {}?",
                space.describe(),
                nums(c).dump(),
                nums(linear).dump()
            )
            .into());
        }
        return Err(format!(
            "{field}: expected {}, got {}",
            space.describe(),
            nums(c).dump()
        )
        .into());
    }
    if space == Space::Srgb8 && c.iter().all(|&x| x <= 1.) && c.iter().any(|&x| x > 0.) {
        crate::system::input_warning(format!(
            "{field}: this field is 0..255 sRGB; {} looks like 0..1 - did you mean {}?",
            nums(c).dump(),
            nums(c.map(|x| (x * 255.).round())).dump()
        ));
    }
    Ok(c)
}
/// A tagged colour in `space` (not yet range-checked); `None` for anything else, which the bare-array path
/// parses or rejects.
fn tagged(j: &J, space: Space, field: &str) -> R<Option<[f64; 3]>> {
    let from_srgb = |c: [f64; 3]| match space {
        Space::Srgb8 => c,
        Space::Unit01 | Space::LinearHdr(_) => c.map(|x| crate::material::decode(x / 255.)),
    };
    Ok(Some(match j {
        J::Str(s) => {
            let rgb = s
                .strip_prefix('#')
                .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .ok_or_else(|| {
                    format!("{field}: expected \"#rrggbb\" (6 hex digits), got {s:?}")
                })?;
            from_srgb([16, 8, 0].map(|shift| f64::from((rgb >> shift) & 0xff)))
        }
        J::Obj(o) if o.len() == 1 && o.contains_key("srgb") => {
            let c = j["srgb"]
                .numbers::<3>()
                .map_err(|e| format!("{field}.srgb: {e}; expected [r,g,b] sRGB 0..255"))?;
            if c.iter().any(|x| !(0.0..=255.).contains(x)) {
                return Err(
                    format!("{field}.srgb: expected sRGB 0..255, got {}", nums(c).dump()).into(),
                );
            }
            from_srgb(c)
        }
        J::Obj(o) if o.len() == 1 && o.contains_key("linear") => {
            let c = j["linear"]
                .numbers::<3>()
                .map_err(|e| format!("{field}.linear: {e}; expected [r,g,b] linear >=0"))?;
            if c.iter().any(|&x| x < 0.) {
                return Err(format!(
                    "{field}.linear: expected linear >=0, got {}",
                    nums(c).dump()
                )
                .into());
            }
            match space {
                Space::Srgb8 => c.map(|x| crate::material::encode(x) * 255.),
                Space::Unit01 | Space::LinearHdr(_) => c,
            }
        }
        J::Obj(_) => {
            return Err(format!(
                "{field}: a colour object has one key, srgb (0..255) or linear; got {}",
                j.dump()
            )
            .into());
        }
        _ => return Ok(None),
    }))
}
/// `parse`, with `default` when the field is absent.
pub(crate) fn parse_or(j: &J, space: Space, field: &str, default: [f64; 3]) -> R<[f64; 3]> {
    if *j == J::Null {
        Ok(default)
    } else {
        parse(j, space, field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn warnings_of(j: &str, space: Space) -> (R<[f64; 3]>, J) {
        crate::system::begin(false);
        let r = parse(
            &crate::json::parse(j.as_bytes()).unwrap(),
            space,
            "fog.color",
        );
        (r, crate::system::end()["warnings"].clone())
    }
    fn has(w: &J, needle: &str) -> bool {
        w.items()
            .unwrap()
            .iter()
            .any(|x| x.s().unwrap().contains(needle))
    }

    #[test]
    fn srgb8_field_with_unit_values_warns_once_and_keeps_the_value() {
        let (r, w) = warnings_of("[0.9,0.9,0.9]", Space::Srgb8);
        assert_eq!(r.unwrap(), [0.9; 3]);
        assert!(has(
            &w,
            "fog.color: this field is 0..255 sRGB; [0.9,0.9,0.9] looks like 0..1"
        ));
        assert!(has(&w, "did you mean [230,230,230]?"));
        for quiet in ["[0,0,0]", "[10,20,30]", "[1,2,0]"] {
            let (r, w) = warnings_of(quiet, Space::Srgb8);
            assert!(r.is_ok());
            assert!(!has(&w, "looks like"), "{quiet}: {}", w.dump());
        }
    }

    #[test]
    fn linear_fields_reject_whole_numbers_over_their_cap_with_the_linear_value() {
        let e = parse(&nums([230.; 3]), Space::Unit01, "floor_color").unwrap_err();
        assert!(e.to_string().contains("floor_color: this field is linear 0..1; [230,230,230] looks like 0..255 sRGB - did you mean [0.791,0.791,0.791]?"), "{e}");
        let e = parse(&nums([255.; 3]), Space::LinearHdr(5.), "rim_light.color").unwrap_err();
        assert!(e.to_string().contains("linear HDR 0..5"), "{e}");
        let e = parse(&nums([1.5, 0., 0.]), Space::Unit01, "x").unwrap_err();
        assert!(
            e.to_string()
                .contains("expected linear 0..1, got [1.5,0,0]"),
            "{e}"
        );
        assert!(parse(&nums([-1., 0., 0.]), Space::LinearHdr(f64::INFINITY), "x").is_err());
    }

    #[test]
    fn tagged_forms_convert_to_the_field_space_without_warnings() {
        let (r, w) = warnings_of(r##""#757d85""##, Space::Srgb8);
        assert_eq!(r.unwrap(), [117., 125., 133.]);
        assert!(!has(&w, "looks like"));
        let (r, w) = warnings_of(r#"{"srgb":[0.5,0.5,0.5]}"#, Space::Srgb8);
        assert_eq!(r.unwrap(), [0.5; 3]);
        assert!(!has(&w, "looks like"));
        let p = |s: &str, space| parse(&crate::json::parse(s.as_bytes()).unwrap(), space, "c");
        assert_eq!(
            p(r#"{"linear":[0.5,0,2]}"#, Space::LinearHdr(5.)).unwrap(),
            [0.5, 0., 2.]
        );
        let grey = p(r##""#808080""##, Space::Unit01).unwrap();
        assert!((grey[0] - crate::material::decode(128. / 255.)).abs() < 1e-12);
        assert_eq!(
            p(r#"{"srgb":[255,0,0]}"#, Space::Unit01).unwrap(),
            [1., 0., 0.]
        );
        let white = p(r#"{"linear":[1,1,0]}"#, Space::Srgb8).unwrap();
        assert!((white[0] - 255.).abs() < 1e-9 && white[2] == 0.);
        for (bad, needle) in [
            (r##""#75z""##, "c: expected \"#rrggbb\""),
            (r#"{"linear":[2,2,2]}"#, "outside sRGB 0..255"),
            (r#"{"srgb":[300,0,0]}"#, "c.srgb: expected sRGB 0..255"),
            (r#"{"linear":[-1,0,0]}"#, "c.linear: expected linear >=0"),
            (r#"{"rgb":[1,1,1]}"#, "one key, srgb (0..255) or linear"),
        ] {
            let e = p(bad, Space::Srgb8).unwrap_err().to_string();
            assert!(e.contains(needle), "{bad}: {e}");
        }
        let e = p(r#"{"linear":[1.5,0,0]}"#, Space::Unit01)
            .unwrap_err()
            .to_string();
        assert!(e.contains("outside linear 0..1"), "{e}");
    }

    #[test]
    fn hdr_fields_accept_values_above_one() {
        let (r, w) = warnings_of("[2,2,2]", Space::LinearHdr(f64::INFINITY));
        assert_eq!(r.unwrap(), [2.; 3]);
        assert!(!has(&w, "looks like"));
        assert_eq!(
            parse(&nums([4.; 3]), Space::LinearHdr(5.), "x").unwrap(),
            [4.; 3]
        );
        assert_eq!(
            parse_or(&J::Null, Space::Unit01, "x", [0.5; 3]).unwrap(),
            [0.5; 3]
        );
    }
}
