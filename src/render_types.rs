use crate::{R, fail, json::*, math::*};
mod lighting;
mod view;
pub use lighting::{EnvSource, Environment, LocalLight, LocalLights};
pub(crate) use view::NEAR;
pub use view::View;
#[derive(Clone, Copy)]
pub(crate) struct Camera {
    pub(crate) name: &'static str,
    pub(crate) projection: Option<crate::math::Projection>,
    pub(crate) r: V,
    pub(crate) u: V,
    pub(crate) back: V,
    pub(crate) center: V,
    pub(crate) ppm: f64,
    pub(crate) w: usize,
    pub(crate) h: usize,
}
fn blender(v: V) -> J {
    nums([v.0, -v.2, v.1])
}
impl Camera {
    pub(crate) fn project(&self, p: V) -> (f64, f64, f64) {
        if let Some(matrix) = &self.projection {
            return crate::math::projected(matrix, p).map_or(
                (f64::NAN, f64::NAN, f64::NAN),
                |(x, y, w)| {
                    (
                        x,
                        y,
                        if matrix[2][..3] == [0.; 3] {
                            p.dot(self.back)
                        } else {
                            1. / w
                        },
                    )
                },
            );
        }
        let d = p - self.center;
        (
            self.w as f64 / 2. + self.ppm * d.dot(self.r),
            self.h as f64 / 2. - self.ppm * d.dot(self.u),
            d.dot(self.back),
        )
    }
    pub(crate) fn calibration(&self, x: usize) -> J {
        let pp = self.ppm;
        let cx = self.w as f64 / 2.;
        let cy = self.h as f64 / 2.;
        let eye = self.center + self.back * 20.;
        let row = |v: V, t: f64| nums([v.0, v.1, v.2, t]);
        let last = nums([0., 0., 0., 1.]);
        obj([
            ("name", st(self.name)),
            ("x0", num(x)),
            ("w", num(self.w)),
            ("right", blender(self.r)),
            ("up", blender(self.u)),
            ("centre", blender(self.center)),
            ("px_per_m", J::Num(pp)),
            (
                "K_ortho",
                arr([
                    nums([pp, 0., 0., cx]),
                    nums([0., -pp, 0., cy]),
                    last.clone(),
                ]),
            ),
            (
                "world_to_camera",
                arr([
                    row(self.r, -eye.dot(self.r)),
                    row(self.u, -eye.dot(self.u)),
                    row(-self.back, eye.dot(self.back)),
                    last.clone(),
                ]),
            ),
            (
                "P_pixel",
                arr([
                    row(self.r * pp, cx - pp * self.r.dot(self.center)),
                    row(self.u * (-pp), cy + pp * self.u.dot(self.center)),
                    last,
                ]),
            ),
        ])
    }
}
#[derive(Clone, Copy)]
pub struct Style<'a> {
    pub lighting: &'a str,
    pub shading: &'a str,
}
impl<'a> Style<'a> {
    pub fn legacy() -> Self {
        Self {
            lighting: "legacy",
            shading: "flat",
        }
    }
    pub fn from(j: &'a J, shot: bool) -> Self {
        Self {
            lighting: j["lighting"].s().unwrap_or(
                if shot || matches!(j["quality"].s(), Ok("balanced" | "high")) {
                    "studio"
                } else {
                    "legacy"
                },
            ),
            shading: j["shading"].s().unwrap_or(
                if shot || matches!(j["quality"].s(), Ok("balanced" | "high")) {
                    "smooth"
                } else {
                    "flat"
                },
            ),
        }
    }
    pub fn light(self, n: V) -> f64 {
        let key = n.dot(V(-0.50, 0.75, 0.45).unit()).max(0.);
        let fill = n.dot(V(0.85, 0.25, 0.45)).max(0.);
        let rim = n.dot(V(0.35, 0.75, -0.55)).max(0.);
        let shade = match self.lighting {
            "legacy" => 0.48 + 0.52 * key,
            "dramatic" => 0.12 + 0.88 * key + 0.06 * fill + 0.32 * rim,
            _ => 0.25 + 0.10 * n.1 + 0.52 * key + 0.24 * fill + 0.18 * rim,
        };
        if self.shading == "toon" || self.lighting == "toon" {
            (shade * 4.).round().max(1.) / 4.
        } else {
            shade
        }
    }
}
#[derive(Clone, Copy)]
pub struct Lights {
    pub dir: [V; 3],
    pub color: [V; 3],
    pub intensity: [f64; 3],
    pub ambient: V,
    pub exposure: f64,
    /// Keyed film fog `[start, end, density]` (`light_keys[].fog_*`); None = the film's static `fog`.
    pub fog: Option<[f64; 3]>,
    /// Keyed bloom `[threshold, intensity]` (`light_keys[].bloom_*`); None = the film's static `bloom`.
    pub bloom: Option<[f64; 2]>,
}
pub const LIGHT_FIELDS: [[&str; 3]; 3] = [
    ["key_dir", "key_color", "key_intensity"],
    ["fill_dir", "fill_color", "fill_intensity"],
    ["rim_dir", "rim_color", "rim_intensity"],
];
/// `light_keys` fields of the film fog, in `Lights::fog` order.
pub(crate) const FOG_KEYS: [&str; 3] = ["fog_start", "fog_end", "fog_density"];
/// `light_keys` fields of the bloom, in `Lights::bloom` order.
pub(crate) const BLOOM_KEYS: [&str; 2] = ["bloom_threshold", "bloom_intensity"];
/// Keyed values between two keys; until a key first sets them they stay unset (the film's static value).
fn lerp_key<const N: usize>(a: Option<[f64; N]>, b: Option<[f64; N]>, t: f64) -> Option<[f64; N]> {
    match (a, b) {
        (Some(a), Some(b)) => Some(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)),
        _ => a,
    }
}
/// `base` with the values a key names; a key naming only some of them needs a base for the rest.
fn key_values<const N: usize>(
    j: &J,
    names: [&str; N],
    base: Option<[f64; N]>,
) -> R<Option<[f64; N]>> {
    if names.iter().all(|k| j[*k] == J::Null) {
        return Ok(base);
    }
    let mut out = [0.; N];
    for (i, k) in names.into_iter().enumerate() {
        out[i] = match (&j[k], base) {
            (J::Null, Some(b)) => b[i],
            (J::Null, None) => {
                return fail(&format!(
                    "light_keys: {k} has no value to start from; give it in this key or set the film block it keys"
                ));
            }
            (v, _) => v.f()?,
        };
    }
    Ok(Some(out))
}
impl Lights {
    pub fn pbr_ambient(style: Style) -> f64 {
        if style.lighting == "dramatic" {
            0.33 * 0.45
        } else {
            0.33
        }
    }
    pub fn zero(exposure: f64, basis: M) -> Self {
        Self {
            dir: [
                V(-0.5, 0.75, 0.45),
                V(0.85, 0.25, 0.45),
                V(0.35, 0.75, -0.55),
            ]
            .map(|d| basis.dir(d).unit()),
            color: [V(1., 1., 1.); 3],
            intensity: [0., 0., 0.],
            ambient: V::default(),
            exposure,
            fog: None,
            bloom: None,
        }
    }
    pub fn preset(style: Style, exposure: f64, basis: M, pbr: bool) -> Self {
        let (ambient, intensity) = if pbr {
            (Self::pbr_ambient(style), [1.6, 0., 0.])
        } else {
            match style.lighting {
                "legacy" => (0.48, [0.52, 0., 0.]),
                "dramatic" => (0.12, [0.88, 0.06, 0.32]),
                _ => (0.25, [0.52, 0.24, 0.18]),
            }
        };
        Self {
            dir: [
                V(-0.5, 0.75, 0.45),
                V(0.85, 0.25, 0.45),
                V(0.35, 0.75, -0.55),
            ]
            .map(|d| basis.dir(d).unit()),
            color: [V(1., 1., 1.); 3],
            intensity,
            ambient: [ambient; 3].into(),
            exposure,
            fog: None,
            bloom: None,
        }
    }
    fn keyed(mut self, j: &J) -> R<Self> {
        for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
            if j[dir] != J::Null {
                self.dir[i] = V::from(j[dir].numbers::<3>()?).unit();
                if self.dir[i].len() < 0.99 {
                    return fail("zero light direction");
                }
            }
            if j[color] != J::Null {
                self.color[i] = j[color].numbers::<3>()?.into();
            }
            self.intensity[i] = j[intensity].opt_f(self.intensity[i])?;
        }
        if j["ambient"] != J::Null {
            self.ambient = j["ambient"].numbers::<3>()?.into();
        }
        self.exposure = j["exposure"].opt_f(self.exposure)?;
        self.fog = key_values(j, FOG_KEYS, self.fog)?;
        self.bloom = key_values(j, BLOOM_KEYS, self.bloom)?;
        Ok(self)
    }
    pub fn evaluate(self, keys: &[J], frame: usize) -> R<Self> {
        if keys.is_empty() {
            return Ok(self);
        }
        let next = keys.partition_point(|k| k["frame"].u().unwrap() <= frame);
        let mut a = self;
        for k in &keys[..next] {
            a = a.keyed(k)?;
        }
        let (start, curve) = if next == 0 {
            (0, &J::Null)
        } else {
            let key = &keys[next - 1];
            (key["frame"].u()?, &key["curve"])
        };
        let Some(key) = keys.get(next) else {
            return Ok(a);
        };
        let b = a.keyed(key)?;
        let t = crate::timeline::ease(
            curve,
            (frame - start) as f64 / (key["frame"].u()? - start) as f64,
        )?;
        Ok(Self {
            dir: std::array::from_fn(|i| {
                Q::default()
                    .slerp(Q::arc(a.dir[i], b.dir[i]), t)
                    .rot(a.dir[i])
                    .unit()
            }),
            color: std::array::from_fn(|i| a.color[i].lerp(b.color[i], t)),
            intensity: std::array::from_fn(|i| {
                a.intensity[i] + (b.intensity[i] - a.intensity[i]) * t
            }),
            ambient: a.ambient.lerp(b.ambient, t),
            exposure: a.exposure + (b.exposure - a.exposure) * t,
            fog: lerp_key(a.fog, b.fog, t),
            bloom: lerp_key(a.bloom, b.bloom, t),
        })
    }
    pub fn irradiance(self, n: V, visibility: f64, toon: bool) -> V {
        let mut light = self.ambient;
        for i in 0..3 {
            let mut nl = n.dot(self.dir[i]).max(0.);
            if toon {
                nl = (nl * 4.).round() / 4.;
            }
            light = light
                + self.color[i] * (self.intensity[i] * nl * if i == 0 { visibility } else { 1. });
        }
        light
    }
}
/// What a `lighting` name stands for (`tool preset`): the built-in key/fill/rim rig light_keys start from, on
/// each shading path (`pbr`). Directions are view axes (x right, y up, z toward the camera): the rig turns with
/// the camera. The atmosphere sun, when present in a shot, replaces the key.
pub(crate) fn lighting_fields(name: &str) -> R<J> {
    if !matches!(name, "legacy" | "studio" | "dramatic" | "toon") {
        return fail(&format!(
            "lighting: got {name:?}, expected legacy, studio, dramatic or toon"
        ));
    }
    let style = Style {
        lighting: name,
        shading: "smooth",
    };
    let rig = |pbr: bool| {
        let l = Lights::preset(style, 1., Tr::default().mat(), pbr);
        let mut out = obj([("ambient", nums(l.ambient.a()))]);
        for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
            out[dir] = nums(l.dir[i].a());
            out[color] = nums(l.color[i].a());
            out[intensity] = J::Num(l.intensity[i]);
        }
        out
    };
    Ok(obj([
        ("legacy", rig(false)),
        ("pbr", rig(true)),
        ("toon_steps", J::Num(if name == "toon" { 4. } else { 0. })),
    ]))
}
pub fn dimensions(w: usize, h: usize) -> R<()> {
    if w == 0 || h == 0 || w.max(h) > i32::MAX as usize {
        return fail(&format!(
            "invalid image dimensions {w}x{h}: expected positive signed 32-bit width and height"
        ));
    }
    crate::validate::fits_memory(
        "image dimensions",
        &format!("{w}x{h} at 12 B/px"),
        w as f64 * h as f64 * 12.,
        "request a smaller frame",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_dimensions_follow_memory_instead_of_an_area_cutoff() {
        dimensions(4096, 2160).unwrap();
        dimensions(9000, 128).unwrap();
        assert!(dimensions(0, 128).is_err());
        assert!(dimensions(usize::MAX, usize::MAX).is_err());
        let error = dimensions(1_000_000, 1_000_000).unwrap_err().to_string();
        assert!(error.contains("--mem-mb"), "{error}");
    }

    #[test]
    fn fog_and_bloom_keys_interpolate_from_the_base_and_need_it_when_partial() {
        let keys = vec![
            parse(br#"{"frame":0,"fog_density":0}"#).unwrap(),
            parse(br#"{"frame":10,"fog_density":1,"bloom_intensity":2}"#).unwrap(),
        ];
        let mut base = Lights::zero(1., Tr::default().mat());
        assert!(base.evaluate(&keys, 5).is_err());
        base.fog = Some([2., 12., 0.5]);
        base.bloom = Some([0.85, 0.]);
        let mid = base.evaluate(&keys, 5).unwrap();
        assert_eq!(mid.fog, Some([2., 12., 0.5]));
        assert_eq!(mid.bloom, Some([0.85, 1.]));
        assert_eq!(base.evaluate(&keys, 10).unwrap().fog, Some([2., 12., 1.]));
        // a key that names every value needs no base
        let full =
            vec![parse(br#"{"frame":0,"fog_start":1,"fog_end":9,"fog_density":3}"#).unwrap()];
        let zero = Lights::zero(1., Tr::default().mat());
        assert_eq!(zero.evaluate(&full, 4).unwrap().fog, Some([1., 9., 3.]));
        assert_eq!(zero.evaluate(&[], 4).unwrap().fog, None);
    }
    #[test]
    fn light_keys_carry_forward_omitted_directional_properties() {
        let base = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        let keys = vec![
            parse(br#"{"frame":0,"key_intensity":4.0}"#).unwrap(),
            parse(br#"{"frame":20,"ambient":[0.5,0.5,0.5]}"#).unwrap(),
        ];
        let at_10 = base.evaluate(&keys, 10).unwrap();
        let at_20 = base.evaluate(&keys, 20).unwrap();
        assert!((at_10.intensity[0] - 4.0).abs() < 1e-6);
        assert!((at_20.intensity[0] - 4.0).abs() < 1e-6);
        assert!((at_20.ambient.0 - 0.5).abs() < 1e-6);
    }
}
