use crate::render_types::{Environment, Lights, LocalLight, Style};
use crate::{
    R, fail,
    json::*,
    keys::{Track, mix},
    math::V,
    model::Model,
};
mod optics;
pub(crate) use optics::{OpticalHit, OpticalScene, optics_report};
mod procedural;
pub(crate) use procedural::Rule;
pub(crate) use procedural::{
    CustomBlend, CustomShaderSpec, CustomUniformVal, ErosionNoise, GpuFinishDesc, erosion_field,
    fbm, material_presets, shader_defaults, validate_custom_uniform_name,
};
use procedural::{ErosionSrc, Finish};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::{Command, Stdio},
};

pub(crate) fn decode_rgba(path: &std::path::Path, budget: usize) -> R<(usize, usize, Vec<u8>)> {
    let bytes = crate::buffers::read_file(path, budget as u64)?;
    let tex = Texture::decode(&bytes, 0, budget.saturating_sub(bytes.capacity()), false)?;
    Ok((tex.w, tex.h, tex.rgba))
}

pub(crate) fn texture_cap(j: &J) -> R<usize> {
    let value = &j["texture_max"];
    let cap = value.opt_u(0)?;
    if cap == 0 && *value != J::Null {
        return fail("texture_max: got 0, expected >= 1 px");
    }
    Ok(cap)
}

#[derive(Hash, Eq, PartialEq)]
pub(crate) struct Texture {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}
impl Texture {
    pub(crate) fn from_rgba(w: usize, h: usize, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), w * h * 4);
        Self { w, h, rgba }
    }

    pub(crate) fn dims_rgba(&self) -> (usize, usize, &[u8]) {
        (self.w, self.h, &self.rgba)
    }
    fn decode(bytes: &[u8], limit: usize, budget: usize, record_resize: bool) -> R<Self> {
        use crate::img_decode::{
            check_working_bytes, decode_image_rgba_budget, downscale_rgba, scaled_dimensions,
        };
        let source = if let Some(img) = decode_image_rgba_budget(bytes, budget)? {
            Self {
                w: img.w,
                h: img.h,
                rgba: img.rgba,
            }
        } else {
            Self::decode_ffmpeg(bytes, budget)?
        };
        let (w, h) = scaled_dimensions(source.w, source.h, limit);
        if (w, h) == (source.w, source.h) {
            return Ok(source);
        }
        check_working_bytes(source.w, source.h, source.rgba.len() + w * h * 4, budget)?;
        let (w, h, rgba) = downscale_rgba(source.w, source.h, source.rgba, limit);
        if record_resize {
            crate::system::adjusted(
                "texture_max",
                num(limit),
                num(w.max(h)),
                "texture_downsized",
            );
        }
        Ok(Self { w, h, rgba })
    }

    fn decode_ffmpeg(bytes: &[u8], budget: usize) -> R<Self> {
        // Allow decoder planes, RGBA conversion and the bounded PAM pipe to share the budget.
        let max_pixels = (budget.saturating_sub(1024) / 24).min(i32::MAX as usize);
        if max_pixels == 0 {
            return fail("texture decoder exceeds available working-memory budget");
        }
        let mut child = Command::new(crate::media::ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-max_alloc",
                &budget.to_string(),
                "-threads",
                "1",
                "-max_pixels",
                &max_pixels.to_string(),
                "-protocol_whitelist",
                "pipe",
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
                "-filter_threads",
                "1",
                "-pix_fmt",
                "rgba",
                "-threads",
                "1",
                "-c:v",
                "pam",
                "-f",
                "image2pipe",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(crate::media::launch_error)?;
        let result = (|| -> R<Vec<u8>> {
            crate::system::encoder(&child)?;
            let mut input = child.stdin.take().ok_or("texture input pipe")?;
            let output = child.stdout.take().ok_or("texture output pipe")?;
            std::thread::scope(|scope| -> R<_> {
                let send = scope.spawn(move || input.write_all(bytes));
                let mut pam = Vec::new();
                output
                    .take((max_pixels as u64) * 4 + 1024)
                    .read_to_end(&mut pam)?;
                send.join().map_err(|_| "texture input failed")??;
                Ok(pam)
            })
        })();
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let pam = result?;
        if !status.success() {
            return crate::fail_hint(
                "material image decoding failed; check image encoding or the working-memory budget",
                crate::media::FF_HINT,
            );
        }
        let end = pam
            .windows(7)
            .position(|w| w == b"ENDHDR\n")
            .ok_or("invalid PAM texture header")?
            + 7;
        let header = std::str::from_utf8(&pam[..end])?;
        let dim = |name: &str| -> R<usize> {
            Ok(header
                .lines()
                .find_map(|s| s.strip_prefix(name))
                .ok_or("missing texture dimension")?
                .parse()?)
        };
        let (w, h) = (dim("WIDTH ")?, dim("HEIGHT ")?);
        let pixels = w.checked_mul(h).filter(|&n| (1..=max_pixels).contains(&n));
        if pixels.and_then(|n| n.checked_mul(4)) != Some(pam.len() - end) {
            return fail("invalid RGBA texture dimensions");
        }
        Ok(Self {
            w,
            h,
            rgba: pam[end..].to_vec(),
        })
    }
}
#[derive(Clone, Copy)]
struct Map {
    image: usize,
    wrap: [usize; 2],
    uv: usize,
}
#[derive(Clone)]
struct Paint {
    timber: bool,
    finish: Option<Finish>,
    /// glTF `alphaMode` is `BLEND`.
    alpha_blend: bool,
    unlit: bool,
    factor: [f64; 4],
    legacy: [f64; 4],
    maps: [Option<Map>; 5],
    uv: std::sync::Arc<Vec<Vec<[f64; 2]>>>,
    uv0_index: Option<usize>,
    cut: f64,
    metallic: f64,
    rough: f64,
    emission: [f64; 3],
    scale: f64,
    strength: f64,
    erosion_image: Option<usize>,
    /// The field `erosion_image` was baked from (`erosion_noise`).
    erosion_noise: Option<ErosionNoise>,
    erosion: f64,
    erosion_softness: f64,
    edge_color: Option<[f64; 3]>,
    edge_width: f64,
    alpha_bands: Option<[f64; 3]>,
    depth_bias_m: f64,
    back_image: Option<usize>,
    custom_shader_idx: Option<usize>,
    custom_tex_images: [Option<usize>; 4],
}

#[derive(Clone, Debug)]
pub struct FrameMatMod {
    pub visible: bool,
    pub opacity: f64,
    pub alpha_cutoff: Option<f64>,
    pub uv_offset: [f64; 2],
    pub uv_scale: [f64; 2],
    pub color: Option<[f64; 3]>,
    pub emissive: Option<[f64; 3]>,
    pub erosion: Option<f64>,
    pub unlit: Option<bool>,
    pub custom_uniforms: BTreeMap<String, CustomUniformVal>,
}

impl Default for FrameMatMod {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 1.0,
            alpha_cutoff: None,
            uv_offset: [0.0, 0.0],
            uv_scale: [1.0, 1.0],
            color: None,
            emissive: None,
            erosion: None,
            unlit: None,
            custom_uniforms: BTreeMap::new(),
        }
    }
}

/// One `material_keys` state, the same for both forms. `None`: no key up to here sets the field (the
/// material's own value). Routing, decided here once: color, emissive and roughness drive the material
/// factors (`shot_world::WorldFx` paint patch: CPU, GPU, trigger blends, state_out); the other fields
/// drive the per-frame shading mod (`MaterialKeys` → `FrameMatMod`).
#[derive(Clone, Default)]
pub(crate) struct MatKey {
    pub visible: Option<bool>,
    pub opacity: Option<f64>,
    pub alpha_cutoff: Option<f64>,
    pub uv_offset: Option<[f64; 2]>,
    pub uv_scale: Option<[f64; 2]>,
    pub color: Option<[f64; 3]>,
    pub emissive: Option<[f64; 3]>,
    pub roughness: Option<f64>,
    pub erosion: Option<f64>,
    pub uniforms: BTreeMap<String, CustomUniformVal>,
}

impl MatKey {
    /// Writes the fields key `k` gives; the rest hold the previous key's value.
    fn set(&mut self, k: &J) -> R<()> {
        let unit = |name: &str| -> R<Option<f64>> {
            if k[name] == J::Null {
                return Ok(None);
            }
            let v = k[name].f()?;
            if !(0.0..=1.0).contains(&v) {
                return fail(&format!("material_keys {name} must be in 0..=1"));
            }
            Ok(Some(v))
        };
        let pair = |name: &str| -> R<Option<[f64; 2]>> {
            if k[name] == J::Null {
                return Ok(None);
            }
            let v = k[name].numbers::<2>()?;
            if v.iter().any(|x| !x.is_finite()) {
                return fail(&format!("material_keys {name} must be finite"));
            }
            Ok(Some(v))
        };
        let rgb = |name: &str| -> R<Option<[f64; 3]>> {
            if k[name] == J::Null {
                return Ok(None);
            }
            crate::color::parse(
                &k[name],
                crate::color::Space::LinearHdr(f64::INFINITY),
                &format!("material_keys {name}"),
            )
            .map(Some)
        };
        if k["visible"] != J::Null {
            self.visible = Some(k["visible"].flag()?);
        }
        self.opacity = unit("opacity")?.or(self.opacity);
        self.alpha_cutoff = unit("alpha_cutoff")?.or(self.alpha_cutoff);
        self.roughness = unit("roughness")?.or(self.roughness);
        self.erosion = unit("erosion")?.or(self.erosion);
        self.uv_offset = pair("uv_offset")?.or(self.uv_offset);
        self.uv_scale = pair("uv_scale")?.or(self.uv_scale);
        self.color = rgb("color")?.or(self.color);
        self.emissive = rgb("emissive")?.or(self.emissive);
        if k["uniforms"] != J::Null {
            for (name, v) in k["uniforms"].obj()? {
                validate_custom_uniform_name(name)?;
                self.uniforms
                    .insert(name.clone(), CustomUniformVal::parse(v)?);
            }
        }
        Ok(())
    }
    pub(crate) fn drives_paint(&self) -> bool {
        self.color.is_some() || self.emissive.is_some() || self.roughness.is_some()
    }
    fn drives_shading(&self) -> bool {
        self.visible.is_some()
            || self.opacity.is_some()
            || self.alpha_cutoff.is_some()
            || self.uv_offset.is_some()
            || self.uv_scale.is_some()
            || self.erosion.is_some()
            || !self.uniforms.is_empty()
    }
}

/// The keys of one `match` pattern (lower-cased).
pub(crate) struct MatTrack {
    pub pattern: String,
    pub keys: Track<MatKey>,
}

/// One level's `material_keys` (shot or actor) in either form: flat `{match, frame, ...}` entries and
/// grouped `{match, keys: [{frame, ...}]}` entries merge per match in array order, frames strictly
/// increasing. Model-free, so dry-run validation runs it too.
pub(crate) fn parse_material_keys(list: &J) -> R<Vec<MatTrack>> {
    let mut by_match: Vec<(String, Vec<&J>)> = vec![];
    for item in list.list()? {
        let pattern = item["match"].s()?.to_lowercase();
        if pattern.is_empty() {
            return fail("material_keys match must be nonempty");
        }
        let keys: Vec<&J> = if item["keys"] == J::Null {
            vec![item]
        } else {
            let keys = item["keys"].items()?;
            if keys.is_empty() {
                return fail("material_keys keys cannot be empty");
            }
            keys.iter().collect()
        };
        match by_match.iter_mut().find(|(p, _)| *p == pattern) {
            Some((_, list)) => list.extend(keys),
            None => by_match.push((pattern, keys)),
        }
    }
    by_match
        .into_iter()
        .map(|(pattern, keys)| {
            let keys = keys
                .into_iter()
                .map(|k| Ok((k["frame"].u()? as f64, k["curve"].clone(), k)))
                .collect::<R<Vec<_>>>()?;
            let keys = Track::build(&format!("material_keys '{pattern}'"), keys, MatKey::set)?;
            Ok(MatTrack { pattern, keys })
        })
        .collect()
}

struct MatKeyTrack {
    keys: Track<MatKey>,
    meshes: Vec<bool>,
}

pub struct MaterialKeys {
    tracks: Vec<MatKeyTrack>,
    mesh_may_blend: Vec<bool>,
    /// The actor draws no `Materials` (`appearance: "clay"`), so no paint patch exists: color and
    /// emissive keys set the clay surface here instead.
    clay: bool,
}

impl MaterialKeys {
    /// Shading keys of one shot spec: the shot's `material_keys` reach every actor, an actor's own
    /// `material_keys` reach only that actor (`spec` is `shot` itself for the shot's own model).
    /// `clay`: the spec draws no `Materials`; color and emissive keys then land here, not in the paint.
    pub fn parse(shot: &J, spec: &J, m: &Model, clay: bool) -> R<Self> {
        let mut found = parse_material_keys(&shot["material_keys"])?;
        if !std::ptr::eq(shot, spec) {
            found.extend(parse_material_keys(&spec["material_keys"])?);
        }
        let names = Materials::mesh_names(m);
        let mut mesh_may_blend = vec![false; m.meshes.len()];
        let mut tracks = vec![];
        for t in found {
            if !t
                .keys
                .states()
                .any(|k| k.drives_shading() || clay && (k.color.is_some() || k.emissive.is_some()))
            {
                continue;
            }
            let meshes: Vec<bool> = names
                .iter()
                .map(|n| Materials::name_matches(&t.pattern, n))
                .collect();
            if t.keys.states().any(|k| {
                k.opacity.is_some_and(|o| o < 0.9999) || k.erosion.is_some_and(|e| e > 0.0)
            }) {
                for (blend, &hit) in mesh_may_blend.iter_mut().zip(&meshes) {
                    *blend |= hit;
                }
            }
            tracks.push(MatKeyTrack {
                keys: t.keys,
                meshes,
            });
        }
        Ok(Self {
            tracks,
            mesh_may_blend,
            clay,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn may_blend(&self, mid: usize) -> bool {
        self.mesh_may_blend.get(mid).copied().unwrap_or(false)
    }

    /// A later track wins for the fields it keys. color and emissive are set only for `clay` specs;
    /// otherwise the paint patch (`WorldFx::paint`) carries them.
    pub fn evaluate(&self, mid: usize, eval_frame: f64) -> FrameMatMod {
        let mut out = FrameMatMod::default();
        let lerp = |x: f64, y: f64, u: f64| x + (y - x) * u;
        let lerp2 = |x: [f64; 2], y: [f64; 2], u: f64| [lerp(x[0], y[0], u), lerp(x[1], y[1], u)];
        let lerp3 = |x: [f64; 3], y: [f64; 3], u: f64| std::array::from_fn(|i| lerp(x[i], y[i], u));
        for tr in self
            .tracks
            .iter()
            .filter(|t| t.meshes.get(mid) == Some(&true))
        {
            let Some((a, b, u)) = tr.keys.at(eval_frame) else {
                continue;
            };
            let switch = |x: bool, y: bool, u: f64| if u >= 1.0 { y } else { x };
            out.visible = mix(a.visible, b.visible, u, true, switch).unwrap_or(out.visible);
            out.opacity = mix(a.opacity, b.opacity, u, 1.0, lerp).unwrap_or(out.opacity);
            out.uv_offset =
                mix(a.uv_offset, b.uv_offset, u, [0.0; 2], lerp2).unwrap_or(out.uv_offset);
            out.uv_scale = mix(a.uv_scale, b.uv_scale, u, [1.0; 2], lerp2).unwrap_or(out.uv_scale);
            // shortcut: alpha_cutoff and erosion first keyed mid-track blend from 0, not the material's own
            // value (unknown here); pass the paint in when that matters.
            out.alpha_cutoff =
                mix(a.alpha_cutoff, b.alpha_cutoff, u, 0.0, lerp).or(out.alpha_cutoff);
            out.erosion = mix(a.erosion, b.erosion, u, 0.0, lerp).or(out.erosion);
            if self.clay {
                out.color = mix(a.color, b.color, u, Surface::clay().base, lerp3).or(out.color);
                out.emissive = mix(a.emissive, b.emissive, u, [0.0; 3], lerp3).or(out.emissive);
            }
            for (name, vb) in &b.uniforms {
                let v = match a.uniforms.get(name) {
                    Some(va) => va
                        .lerp(vb, u)
                        .unwrap_or_else(|| if u >= 1.0 { vb.clone() } else { va.clone() }),
                    None if u >= 1.0 => vb.clone(),
                    None => continue,
                };
                out.custom_uniforms.insert(name.clone(), v);
            }
        }
        out
    }
}
impl Texture {
    fn png_input(path: &std::path::Path, budget: usize) -> R<Vec<u8>> {
        let bytes = crate::buffers::read_file(path, budget as u64)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.get(12..16) != Some(b"IHDR")
            || bytes.len() < 33
        {
            return fail("VFX texture must be a PNG");
        }
        Ok(bytes)
    }

    pub(crate) fn decode_png(path: &std::path::Path, limit: usize, budget: &mut usize) -> R<Self> {
        let bytes = Self::png_input(path, *budget)?;
        let tex = Self::decode(&bytes, limit, budget.saturating_sub(bytes.capacity()), true)?;
        *budget -= tex.rgba.len();
        Ok(tex)
    }
    pub(crate) fn sprite(path: &std::path::Path, limit: usize, budget: &mut usize) -> R<Self> {
        let bytes = Self::png_input(path, *budget)?;
        // PAM always has four channels. Preserve the input mask semantics, including PNG tRNS.
        let mut alpha = matches!(bytes[25], 4 | 6);
        let mut chunks = &bytes[8..];
        while !alpha && chunks.len() >= 12 {
            match &chunks[4..8] {
                b"tRNS" => alpha = true,
                b"IDAT" => break,
                _ => {}
            }
            let size = u32::from_be_bytes(chunks[..4].try_into()?) as usize;
            chunks = chunks.get(size + 12..).ok_or("invalid PNG chunk length")?;
        }
        let mut tex = Self::decode(&bytes, limit, budget.saturating_sub(bytes.capacity()), true)?;
        if !alpha {
            crate::system::adjusted(
                "texture",
                st(&path.to_string_lossy()),
                st("luminance"),
                "png_without_alpha",
            );
            let linear = srgb_table();
            for pixel in tex.rgba.as_chunks_mut::<4>().0 {
                let luminance = 0.2126 * linear[pixel[0] as usize]
                    + 0.7152 * linear[pixel[1] as usize]
                    + 0.0722 * linear[pixel[2] as usize];
                pixel[3] = (255. * luminance).round() as u8;
            }
        }
        *budget -= tex.rgba.len();
        Ok(tex)
    }
    pub(crate) fn sprite_sample(&self, u: f64, v: f64) -> [f64; 4] {
        self.sample([u, v], [33071; 2], true)
    }
    fn sample(&self, coords: [f64; 2], wrap: [usize; 2], srgb: bool) -> [f64; 4] {
        let axis = |i: usize, n: usize| {
            let u = match wrap[i] {
                33071 => coords[i].clamp(0., 1.),
                33648 => 1. - (coords[i].rem_euclid(2.) - 1.).abs(),
                _ => coords[i] - coords[i].floor(),
            };
            let x = u * n as f64 - 0.5;
            let index = |k: isize| {
                if wrap[i] == 10497 {
                    if k < 0 {
                        n - 1
                    } else if k as usize >= n {
                        0
                    } else {
                        k as usize
                    }
                } else {
                    k.clamp(0, n as isize - 1) as usize
                }
            };
            (
                index(x.floor() as isize),
                index(x.floor() as isize + 1),
                x - x.floor(),
            )
        };
        let (x, u, s) = axis(0, self.w);
        let (y, v, t) = axis(1, self.h);
        let linear = srgb_table();
        std::array::from_fn(|c| {
            let at = |i, j| {
                let b: u8 = self.rgba[4 * (self.w * j + i) + c];
                if srgb && c < 3 {
                    linear[b as usize]
                } else {
                    b as f64 / 255.
                }
            };
            (at(x, y) * (1. - s) + at(u, y) * s) * (1. - t)
                + (at(x, v) * (1. - s) + at(u, v) * s) * t
        })
    }
}
/// `erosion_field` rasterised into UV space: texel (x, y) holds h at the rest point whose UV is the texel
/// centre ((x + 0.5) / res, (y + 0.5) / res), wrapped like the REPEAT sampler; empty texels take the mean of
/// filled neighbours over 4 rings (seams), then 1 (never eroded).
fn bake_erosion(
    cfg: &ErosionNoise,
    res: usize,
    uv: &[[f64; 2]],
    rest: &[V],
    tris: &[[usize; 3]],
) -> Texture {
    let n = res as i64;
    let at = |x: i64, y: i64| (y.rem_euclid(n) * n + x.rem_euclid(n)) as usize;
    let mut h = vec![f32::NAN; res * res];
    for t in tris {
        let [a, b, c] = t.map(|i| uv[i]);
        let [pa, pb, pc] = t.map(|i| rest[i]);
        let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if det == 0. {
            continue;
        }
        let span = |k: usize| {
            let lo = (a[k].min(b[k]).min(c[k]) * res as f64 - 0.5).ceil() as i64;
            let hi = (a[k].max(b[k]).max(c[k]) * res as f64 - 0.5).floor() as i64;
            // shortcut: a UV triangle wider than one tile is rasterised over its first tile only; tiled
            // texels are shared anyway, upgrade if a model relies on UV tiling inside one triangle.
            lo..=hi.min(lo + n - 1)
        };
        for y in span(1) {
            for x in span(0) {
                let (u, v) = (
                    (x as f64 + 0.5) / res as f64 - a[0],
                    (y as f64 + 0.5) / res as f64 - a[1],
                );
                let s = (u * (c[1] - a[1]) - (c[0] - a[0]) * v) / det;
                let r = ((b[0] - a[0]) * v - u * (b[1] - a[1])) / det;
                if s < -1e-9 || r < -1e-9 || s + r > 1. + 1e-9 {
                    continue;
                }
                h[at(x, y)] = erosion_field(pa + (pb - pa) * s + (pc - pa) * r, cfg) as f32;
            }
        }
    }
    for _ in 0..4 {
        let src = h.clone();
        for y in 0..n {
            for x in 0..n {
                if !src[at(x, y)].is_nan() {
                    continue;
                }
                let near = [at(x + 1, y), at(x - 1, y), at(x, y + 1), at(x, y - 1)]
                    .map(|i| src[i])
                    .into_iter()
                    .filter(|v| !v.is_nan());
                let (sum, count) = near.fold((0., 0), |(s, k), v| (s + v, k + 1));
                if count > 0 {
                    h[at(x, y)] = sum / count as f32;
                }
            }
        }
    }
    Texture {
        w: res,
        h: res,
        rgba: h
            .iter()
            .flat_map(|&v| {
                let g = if v.is_nan() {
                    255
                } else {
                    (v.clamp(0., 1.) * 255.).round() as u8
                };
                [g, g, g, 255]
            })
            .collect(),
    }
}
fn srgb_table() -> &'static [f64; 256] {
    static LINEAR: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    LINEAR.get_or_init(|| std::array::from_fn(|i| decode(i as f64 / 255.)))
}
pub(crate) fn decode(x: f64) -> f64 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
pub(crate) fn encode(x: f64) -> f64 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
}
pub fn display(x: f64) -> u8 {
    (encode(x.clamp(0., 1.)) * 255.).round() as u8
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RampMode {
    #[default]
    None,
    Cel {
        bands: u8,
        softness: f64,
        shadow_tint: [f64; 3],
    },
    InkWash {
        bands: u8,
        bleed: f64,
        paper_warmth: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct NprStyle {
    pub ramp: RampMode,
    pub rim_strength: f64,
    pub rim_power: f64,
    pub rim_color: [f64; 3],
    pub rim_backlit: f64,
    pub sss_wrap: f64,
    pub sss_color: [f64; 3],
}

impl Default for NprStyle {
    fn default() -> Self {
        Self {
            ramp: RampMode::None,
            rim_strength: 0.0,
            rim_power: 3.0,
            rim_color: [1.0, 1.0, 1.0],
            rim_backlit: 0.35,
            sss_wrap: 0.0,
            sss_color: [0.95, 0.35, 0.22],
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NprOverride {
    pub(crate) ramp: Option<RampMode>,
    pub(crate) rim: Option<(f64, f64, [f64; 3], f64)>,
    pub(crate) sss: Option<(f64, [f64; 3])>,
}

impl NprOverride {
    pub(crate) fn update(&mut self, j: &J) -> R<()> {
        let cel_active = !matches!(j["cel_ramp"], J::Null | J::Bool(false));
        let ink_active = !matches!(j["ink_wash"], J::Null | J::Bool(false));
        if cel_active && ink_active {
            return fail("specify cel_ramp or ink_wash once");
        }
        if j["cel_ramp"] != J::Null {
            self.ramp = Some(match &j["cel_ramp"] {
                J::Bool(false) => RampMode::None,
                J::Bool(true) => RampMode::Cel {
                    bands: 3,
                    softness: 0.08,
                    shadow_tint: [0.45, 0.48, 0.62],
                },
                J::Num(v) => {
                    let b = v.round() as isize;
                    if (v - b as f64).abs() > 1e-6 || !(2..=12).contains(&b) {
                        return fail("cel_ramp bands must be 2..=12");
                    }
                    RampMode::Cel {
                        bands: b as u8,
                        softness: 0.08,
                        shadow_tint: [0.45, 0.48, 0.62],
                    }
                }
                c @ J::Obj(_) => {
                    let bands = c["bands"].opt_u(3)?;
                    let softness = c["softness"].opt_f(0.08)?;
                    let shadow_tint = crate::color::parse_or(
                        &c["shadow_tint"],
                        crate::color::Space::Unit01,
                        "cel_ramp.shadow_tint",
                        [0.45, 0.48, 0.62],
                    )?;
                    if !(2..=12).contains(&bands) || !(0.0..=0.5).contains(&softness) {
                        return fail("invalid cel_ramp parameters");
                    }
                    RampMode::Cel {
                        bands: bands as u8,
                        softness,
                        shadow_tint,
                    }
                }
                _ => return fail("invalid cel_ramp value"),
            });
        }
        if j["ink_wash"] != J::Null {
            self.ramp = Some(match &j["ink_wash"] {
                J::Bool(false) => RampMode::None,
                J::Bool(true) => RampMode::InkWash {
                    bands: 4,
                    bleed: 0.35,
                    paper_warmth: 0.12,
                },
                J::Obj(_) => {
                    let c = &j["ink_wash"];
                    let bands = c["bands"].opt_u(4)?;
                    let bleed = c["bleed"].opt_f(0.35)?;
                    let paper_warmth = c["paper_warmth"].opt_f(0.12)?;
                    if !(2..=12).contains(&bands)
                        || !(0.0..=1.0).contains(&bleed)
                        || !(0.0..=1.0).contains(&paper_warmth)
                    {
                        return fail("invalid ink_wash parameters");
                    }
                    RampMode::InkWash {
                        bands: bands as u8,
                        bleed,
                        paper_warmth,
                    }
                }
                _ => return fail("invalid ink_wash value"),
            });
        }
        if j["rim_light"] != J::Null {
            self.rim = Some(match &j["rim_light"] {
                J::Bool(false) => (0.0, 3.0, [1.0, 1.0, 1.0], 0.35),
                J::Bool(true) => (1.0, 3.0, [1.0, 1.0, 1.0], 0.35),
                J::Num(s) => {
                    if !s.is_finite() || !(0.0..=5.0).contains(s) {
                        return fail("rim_light strength must be 0..=5");
                    }
                    (*s, 3.0, [1.0, 1.0, 1.0], 0.35)
                }
                J::Obj(_) => {
                    let c = &j["rim_light"];
                    let s = c["strength"].opt_f(1.0)?;
                    let p = c["power"].opt_f(3.0)?;
                    let col = crate::color::parse_or(
                        &c["color"],
                        crate::color::Space::LinearHdr(5.),
                        "rim_light.color",
                        [1.0, 1.0, 1.0],
                    )?;
                    let bl = c["backlit"].opt_f(0.35)?;
                    if !s.is_finite()
                        || !(0.0..=5.0).contains(&s)
                        || !(0.5..=12.0).contains(&p)
                        || !(0.0..=1.0).contains(&bl)
                    {
                        return fail("invalid rim_light parameters");
                    }
                    (s, p, col, bl)
                }
                _ => return fail("invalid rim_light value"),
            });
        }
        if j["sss_wrap"] != J::Null {
            self.sss = Some(match &j["sss_wrap"] {
                J::Bool(false) => (0.0, [0.95, 0.35, 0.22]),
                J::Bool(true) => (0.4, [0.95, 0.35, 0.22]),
                J::Num(s) => {
                    if !s.is_finite() || !(0.0..=1.0).contains(s) {
                        return fail("sss_wrap strength must be 0..=1");
                    }
                    (*s, [0.95, 0.35, 0.22])
                }
                J::Obj(_) => {
                    let c = &j["sss_wrap"];
                    let s = c["strength"].opt_f(0.4)?;
                    let col = crate::color::parse_or(
                        &c["color"],
                        crate::color::Space::LinearHdr(2.),
                        "sss_wrap.color",
                        [0.95, 0.35, 0.22],
                    )?;
                    if !s.is_finite() || !(0.0..=1.0).contains(&s) {
                        return fail("invalid sss_wrap parameters");
                    }
                    (s, col)
                }
                _ => return fail("invalid sss_wrap value"),
            });
        }
        Ok(())
    }

    pub(crate) fn apply_to(&self, s: &mut NprStyle) {
        if let Some(r) = self.ramp {
            s.ramp = r;
        }
        if let Some((st, p, col, bl)) = self.rim {
            s.rim_strength = st;
            s.rim_power = p;
            s.rim_color = col;
            s.rim_backlit = bl;
        }
        if let Some((st, col)) = self.sss {
            s.sss_wrap = st;
            s.sss_color = col;
        }
    }
}

impl NprStyle {
    pub fn active(&self) -> bool {
        !matches!(self.ramp, RampMode::None) || self.rim_strength > 0.0 || self.sss_wrap > 0.0
    }

    pub fn parse(j: &J) -> R<Self> {
        let mut s = Self::default();
        let mut ov = NprOverride::default();
        ov.update(j)?;
        ov.apply_to(&mut s);
        Ok(s)
    }
}

pub(crate) fn visible_normal(n: V, geometric: V, eye: V) -> V {
    let nv = n.dot(eye);
    if nv >= 0.0 {
        return n;
    }
    let corrected = n + geometric * (-nv / geometric.dot(eye).max(1e-6));
    if corrected.dot(corrected) > 1e-12 {
        corrected.unit()
    } else {
        geometric
    }
}

pub struct Surface {
    pub base: [f64; 3],
    pub rough: f64,
    pub metal: f64,
    pub ao: f64,
    pub emission: [f64; 3],
    pub n: V,
    pub dielectric: f64,
    sheen: f64,
    pub glint_cap: f64,
    pub unlit: bool,
    pub npr: NprStyle,
}
impl Surface {
    pub fn clay() -> Self {
        Self {
            base: [0.74, 0.65, 0.49],
            rough: 0.75,
            metal: 0.,
            ao: 1.,
            emission: [0.; 3],
            n: V(0., 0., 1.),
            dielectric: 0.04,
            sheen: 0.,
            glint_cap: 0.,
            unlit: false,
            npr: NprStyle::default(),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn shade(
        &self,
        p: V,
        n: V,
        eye: V,
        key: V,
        visibility: f64,
        style: Style,
        lights: Option<Lights>,
        local: &[LocalLight],
        local_shadows: &[Option<crate::shadow::LocalShadow>],
        environment: &Environment,
    ) -> [f32; 3] {
        if self.unlit {
            return std::array::from_fn(|i| (self.base[i] + self.emission[i]) as f32);
        }
        let nv = n.dot(eye).clamp(0.001, 1.);
        let mut nl = n.dot(key).max(0.);
        if style.shading == "toon" || style.lighting == "toon" {
            nl = (nl * 4.).round() / 4.
        }
        let fill = lights
            .map_or(V::default(), |l| {
                let mut fill = V::default();
                for i in 1..3 {
                    let mut dot = n.dot(l.dir[i]).max(0.);
                    if style.shading == "toon" || style.lighting == "toon" {
                        dot = (dot * 4.).round() / 4.;
                    }
                    fill = fill + l.color[i] * (dot * l.intensity[i]);
                }
                fill
            })
            .a();
        let reflection = n * (2. * nv) - eye;
        let h = (eye + key).unit();
        let nh = n.dot(h).max(0.);
        let a2 = self.rough.max(0.08).powi(4);
        let d = a2 / (1. + nh * nh * (a2 - 1.)).max(0.00001).powi(2);
        let env = environment.sample(reflection, self.rough).a();
        let f0 = self
            .base
            .map(|base| self.dielectric + (base - self.dielectric) * self.metal);
        let grazing = (1. - nv).powi(5);
        let rough_a = self.rough.max(0.08).powi(2);
        let mut local_rgb = [0.; 3];
        for (li, light) in local.iter().enumerate() {
            let Some((l, l_spec, radiance, spec_norm)) =
                light.incident_surface(p, reflection, rough_a)
            else {
                continue;
            };
            let nl = n.dot(l);
            if nl <= 0. {
                continue;
            }
            let vis = local_shadows
                .get(li)
                .and_then(|s| s.as_ref())
                .map_or(1., |s| s.visibility(p, n));
            if vis <= 0. {
                continue;
            }
            let h = (eye + l_spec).unit();
            let nh = n.dot(h).max(0.);
            let nl_spec = n.dot(l_spec).max(0.01);
            let spec = spec_norm * a2
                / ((1. - nh * nh + nh * nh * a2).max(1e-8).powi(2)
                    * 4.
                    * (nv + nl_spec - nv * nl_spec).max(0.03));
            let fh = (1. - eye.dot(h).clamp(0., 1.)).powi(5);
            for i in 0..3 {
                let f = f0[i] + (1. - f0[i]) * fh;
                local_rgb[i] += vis
                    * radiance.a()[i]
                    * (nl * (self.base[i] * (1. - self.metal) * (1. - f) + self.sheen * grazing)
                        + nl_spec * f * spec);
            }
        }
        if !self.npr.active() {
            let ambient = (0.17 + 0.16 * (1. + n.1))
                * self.ao
                * if style.lighting == "dramatic" {
                    0.45
                } else {
                    1.
                };
            let denom = 4. * (nv + nl - nv * nl).max(0.03);
            let key_grazing = (1. - eye.dot(h).clamp(0., 1.)).powi(5);
            // Karis' analytic split-sum GGX fit, same as the GPU's HDRI branch: Schlick alone
            // makes rough dielectrics reflect the full environment at grazing angles.
            let smoothness = 1. - self.rough;
            let a = smoothness * (smoothness * smoothness).min((-9.28 * nv).exp2());
            let bias = 1.04 * (a + 0.0425 - 0.0275 * self.rough);
            let env_scale = 1.04 - 0.572 * self.rough - bias;
            let env_bias = bias + 0.022 * self.rough - 0.04;
            // Fades in from the GGX roughness floor. The optics pass shades a unit mirror
            // (dielectric 1) and applies its own Fresnel, so that must stay at 1.
            let split_sum = if self.dielectric < 1. {
                let t = ((self.rough - 0.35) / (0.60 - 0.35)).clamp(0., 1.);
                t * t * (3. - 2. * t) * (1. - self.metal)
            } else {
                0.
            };
            let mut dir_spec = [0.0f64; 3];
            let mut ind_spec = [0.0f64; 3];
            let mut diff = [0.0f64; 3];
            for i in 0..3 {
                let key_fres = f0[i] + (1. - f0[i]) * key_grazing;
                let schlick = f0[i] + (1. - f0[i]) * grazing;
                let env_fres =
                    schlick + ((f0[i] * env_scale + env_bias).max(0.) - schlick) * split_sum;
                let ambient_gain = lights.map_or(1., |l| {
                    l.ambient.a()[i] / crate::render_types::Lights::pbr_ambient(style)
                });
                let direct = visibility
                    * nl
                    * lights.map_or(1., |l| l.intensity[0] / 1.6 * l.color[0].a()[i]);
                diff[i] = self.base[i]
                    * (1. - self.metal)
                    * (ambient * ambient_gain + direct * 1.6 + fill[i])
                    + self.sheen * grazing * (ambient * ambient_gain + direct);
                dir_spec[i] = key_fres * (direct * d / denom);
                ind_spec[i] = env_fres * (env[i] * self.ao);
            }
            if self.glint_cap > 0.0 {
                let hs = dir_spec[0].max(dir_spec[1]).max(dir_spec[2]);
                let knee = 1.0 / (1.0 + hs / self.glint_cap);
                let t_nv = ((nv - 0.04) / (0.30 - 0.04)).clamp(0.0, 1.0);
                let nv_s = t_nv * t_nv * (3.0 - 2.0 * t_nv);
                let d_damp = 0.30 + 0.70 * nv_s;
                let i_damp = 0.45 + 0.55 * nv_s;
                for i in 0..3 {
                    dir_spec[i] *= knee * d_damp;
                    ind_spec[i] *= i_damp;
                }
            }
            return std::array::from_fn(|i| {
                (diff[i] + dir_spec[i] + ind_spec[i] + local_rgb[i] + self.emission[i]) as f32
            });
        }

        // Stylized NPR shading path (zero overhead when self.npr.active() == false)
        let raw_nl = n.dot(key);
        let smooth_step = |x: f64| {
            let t = x.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let (eff_nl, sss_band) = if self.npr.sss_wrap > 0.0 {
            let wrap = self.npr.sss_wrap;
            let wrapped = ((raw_nl + wrap) / (1.0 + wrap)).clamp(0.0, 1.0);
            let band = (1.0 - (raw_nl.abs() / (wrap + 0.15)).clamp(0.0, 1.0)).powi(2) * wrap * 0.55;
            (wrapped, band)
        } else {
            (raw_nl.max(0.0), 0.0)
        };
        let key_lit = (visibility * eff_nl).clamp(0.0, 1.0);
        let rim = if self.npr.rim_strength > 0.0 {
            let fresnel = (1.0 - nv).clamp(0.0, 1.0).powf(self.npr.rim_power);
            let mask = (1.0 - self.npr.rim_backlit)
                + self.npr.rim_backlit * (0.5 - 0.5 * raw_nl).clamp(0.0, 1.0);
            fresnel * mask * self.npr.rim_strength * (0.35 + 0.65 * visibility)
        } else {
            0.0
        };
        let key_rgb = lights.map_or([1.0; 3], |l| {
            let s = l.intensity[0] / 1.6;
            l.color[0].a().map(|c| c * s)
        });
        let ambient = (0.17 + 0.16 * (1. + n.1))
            * self.ao
            * if style.lighting == "dramatic" {
                0.45
            } else {
                1.
            };

        std::array::from_fn(|i| {
            let ambient_gain = lights.map_or(1., |l| {
                l.ambient.a()[i] / crate::render_types::Lights::pbr_ambient(style)
            });
            let light_gain = ambient_gain
                .max(key_rgb[i])
                .max(fill[i])
                .max(env[i])
                .max(local_rgb[i])
                .clamp(0., 1.);
            let (shaded_base, stylized_spec) = match self.npr.ramp {
                RampMode::None => {
                    let fres = f0[i] + (1. - f0[i]) * grazing;
                    let direct = visibility * eff_nl * key_rgb[i];
                    let base_term = self.base[i]
                        * (1. - self.metal)
                        * (ambient * ambient_gain + direct * 1.6 + fill[i]);
                    let spec_term = fres
                        * (env[i] * self.ao
                            + direct * d / (4. * (nv + eff_nl - nv * eff_nl).max(0.03)));
                    (base_term, spec_term)
                }
                RampMode::Cel {
                    bands,
                    softness,
                    shadow_tint,
                } => {
                    let nb = bands.max(2) as f64;
                    let scaled = key_lit * nb;
                    let base_band = scaled.floor();
                    let frac = scaled - base_band;
                    let w = softness.max(1e-4);
                    let q = (base_band + smooth_step((frac - (0.5 - 0.5 * w)) / w)) / nb;
                    let lit_col = self.base[i] * key_rgb[i] * (0.35 + 1.15 * q);
                    let shad_col = self.base[i]
                        * shadow_tint[i]
                        * (0.45 * light_gain + ambient * ambient_gain);
                    let cel_base =
                        shad_col * (1.0 - q) + lit_col * q + self.base[i] * fill[i] * 0.4;
                    let cel_spec = smooth_step((d * (1.0 - self.rough * 0.7) - 0.5) * 2.5)
                        * visibility
                        * key_rgb[i]
                        * (0.15 + 0.45 * f0[i]);
                    (cel_base, cel_spec)
                }
                RampMode::InkWash {
                    bands,
                    bleed,
                    paper_warmth,
                } => {
                    let nb = bands.max(2) as f64;
                    let noise = if bleed > 0.0 {
                        fbm(p * 3.5) * bleed * 0.35
                    } else {
                        0.0
                    };
                    let val = (key_lit + noise).clamp(0.0, 1.0);
                    let scaled = val * nb;
                    let base_band = scaled.floor();
                    let q_step = (base_band + smooth_step((scaled - base_band - 0.25) / 0.5)) / nb;
                    let q = 0.55 * q_step + 0.45 * val;
                    let luma =
                        0.2126 * self.base[0] + 0.7152 * self.base[1] + 0.0722 * self.base[2];
                    let ink_col = self.base[i] * 0.4 + luma * 0.6;
                    let warm = [1.02, 0.99, 0.92][i];
                    let wash_col = self.base[i] * (1.0 + paper_warmth * (warm - 1.0));
                    let combined =
                        ink_col * (1.0 - q) * (0.28 * light_gain + ambient * ambient_gain)
                            + wash_col * (0.32 + 1.05 * q) * key_rgb[i];
                    (combined + self.base[i] * fill[i] * 0.25, 0.0)
                }
            };
            let sss_term = self.base[i] * self.npr.sss_color[i] * sss_band * key_rgb[i];
            let rim_term = rim * self.npr.rim_color[i] * light_gain;
            (shaded_base
                + stylized_spec
                + sss_term
                + rim_term
                + self.sheen * grazing * (ambient * ambient_gain + key_lit * key_rgb[i])
                + local_rgb[i]
                + self.emission[i]) as f32
        })
    }
}
#[derive(Clone, Copy)]
pub(crate) struct GpuMapDesc {
    pub image: usize,
    pub wrap: [usize; 2],
    pub uv: usize,
}
#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Default))]
pub(crate) struct GpuPaintDesc {
    pub timber: bool,
    pub factor: [f64; 4],
    pub legacy: [f64; 4],
    pub metallic: f64,
    pub rough: f64,
    pub emission: [f64; 3],
    pub cut: f64,
    pub unlit: bool,
    pub scale: f64,
    pub strength: f64,
    pub maps: [Option<GpuMapDesc>; 5],
    pub erosion_image: Option<usize>,
    pub erosion: f64,
    pub erosion_softness: f64,
    pub edge_color: Option<[f64; 3]>,
    pub edge_width: f64,
    pub alpha_bands: Option<[f64; 3]>,
    pub depth_bias_m: f64,
    pub back_image: Option<usize>,
    pub custom_shader_idx: Option<usize>,
    pub custom_tex_images: [Option<usize>; 4],
    pub finish: Option<GpuFinishDesc>,
}
pub struct Materials {
    paints: Vec<Paint>,
    images: std::sync::Arc<BTreeMap<usize, std::sync::Arc<Texture>>>,
    custom_shaders: Vec<CustomShaderSpec>,
}
/// Per-frame material state driven by `material_keys` and `proximity_triggers`.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct PaintPatch {
    pub emission: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub rough: Option<f64>,
}
impl PaintPatch {
    pub(crate) fn is_empty(&self) -> bool {
        self.emission.is_none() && self.color.is_none() && self.rough.is_none()
    }
}
fn embedded_image(m: &Model, id: usize) -> R<&[u8]> {
    let img = m.doc["images"]
        .items()?
        .get(id)
        .ok_or("invalid image index")?;
    let view = m.doc["bufferViews"]
        .items()?
        .get(img["bufferView"].u()?)
        .ok_or("invalid texture buffer view")?;
    let offset = view["byteOffset"].opt_u(0)?;
    let bytes = m
        .bin
        .get(
            offset
                ..offset
                    .checked_add(view["byteLength"].u()?)
                    .ok_or("texture size overflow")?,
        )
        .ok_or("short texture buffer")?;
    Ok(bytes)
}

// All instance groups in one shot share the same texture cap. Retain just a
// reference to the GLB so a hash collision can never substitute another image.
#[derive(Default)]
#[allow(clippy::type_complexity)]
pub(crate) struct InstanceTextures {
    entries: BTreeMap<(usize, u64), (std::sync::Arc<Model>, usize, std::sync::Arc<Texture>)>,
}

impl InstanceTextures {
    pub(crate) fn load(
        &mut self,
        m: &std::sync::Arc<Model>,
        j: &J,
        remaining: usize,
    ) -> R<Materials> {
        use std::hash::{DefaultHasher, Hash, Hasher};

        let cap = texture_cap(j)?;
        let mut keys = Vec::new();
        let mut decoded = BTreeMap::new();
        // Ignore malformed or unused views here. The loader validates every
        // referenced view. Bound hashing even if many views alias the same data.
        let mut left = m.bin.len();
        let images = m.doc["images"].list().unwrap_or_default();
        for (id, image) in images.iter().enumerate() {
            if image["uri"] != J::Null {
                continue;
            }
            let Ok(bytes) = embedded_image(m, id) else {
                continue;
            };
            if bytes.is_empty() || bytes.len() > left {
                continue;
            }
            left -= bytes.len();
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let key = (cap, hasher.finish());
            if let Some((source, index, texture)) = self.entries.get(&key)
                && embedded_image(source, *index)? == bytes
            {
                decoded.insert(id, texture.clone());
            } else {
                keys.push((id, key));
            }
        }
        let paint = Materials::load_for(m, j, None, remaining, false, &mut decoded)?;
        for (id, key) in keys {
            if let Some(tex) = decoded.get(&id) {
                self.entries.insert(key, (m.clone(), id, tex.clone()));
            }
        }
        Ok(paint)
    }
}

impl Materials {
    pub fn has_custom_shaders(&self) -> bool {
        !self.custom_shaders.is_empty()
    }
    pub(crate) fn for_terrain(
        mesh_count: usize,
        ground: [f64; 3],
        rock: [f64; 3],
        strata: f64,
        snow_line: f64,
    ) -> Self {
        let mut finish = procedural::Finish::default();
        finish.set_terrain(ground, rock, strata, snow_line);
        let make_paint = || Paint {
            timber: false,
            finish: Some(finish.clone()),
            alpha_blend: false,
            unlit: false,
            factor: [ground[0], ground[1], ground[2], 1.0],
            legacy: [0.48, 0.48, 0.44, 1.0],
            maps: [None; 5],
            uv: std::sync::Arc::new(Vec::new()),
            uv0_index: None,
            cut: 0.0,
            metallic: 0.0,
            rough: 0.88,
            emission: [0.0; 3],
            scale: 1.0,
            strength: 0.45,
            erosion_image: None,
            erosion_noise: None,
            erosion: 0.0,
            erosion_softness: 0.05,
            edge_color: None,
            edge_width: 0.0,
            alpha_bands: None,
            depth_bias_m: 0.0,
            back_image: None,
            custom_shader_idx: None,
            custom_tex_images: [None; 4],
        };
        Self {
            paints: (0..mesh_count).map(|_| make_paint()).collect(),
            images: std::sync::Arc::new(BTreeMap::new()),
            custom_shaders: Vec::new(),
        }
    }
    pub(crate) fn custom_shaders(&self) -> &[CustomShaderSpec] {
        &self.custom_shaders
    }
    pub(crate) fn paint_desc(&self, id: usize) -> GpuPaintDesc {
        let p = &self.paints[id];
        GpuPaintDesc {
            timber: p.timber,
            factor: p.factor,
            legacy: p.legacy,
            metallic: p.metallic,
            rough: p.rough,
            emission: p.emission,
            cut: p.cut,
            unlit: p.unlit,
            scale: p.scale,
            strength: p.strength,
            maps: p.maps.map(|m| {
                m.map(|m| GpuMapDesc {
                    image: m.image,
                    wrap: m.wrap,
                    uv: m.uv,
                })
            }),
            erosion_image: p.erosion_image,
            erosion: p.erosion,
            erosion_softness: p.erosion_softness,
            edge_color: p.edge_color,
            edge_width: p.edge_width,
            alpha_bands: p.alpha_bands,
            depth_bias_m: p.depth_bias_m,
            back_image: p.back_image,
            custom_shader_idx: p.custom_shader_idx,
            custom_tex_images: p.custom_tex_images,
            finish: p.finish.as_ref().map(Finish::gpu_desc),
        }
    }
    pub(crate) fn uv_set(&self, id: usize, set: usize) -> Option<&[[f64; 2]]> {
        self.paints.get(id)?.uv.get(set).map(Vec::as_slice)
    }
    pub(crate) fn image_entries(&self) -> impl Iterator<Item = (usize, &std::sync::Arc<Texture>)> {
        self.images.iter().map(|(&id, tex)| (id, tex))
    }
    /// Lower-cased `[material, node, mesh]` names used by `match` patterns, one row per mesh.
    pub(crate) fn mesh_names(m: &Model) -> Vec<[String; 3]> {
        m.meshes
            .iter()
            .map(|mesh| {
                let mat = mesh
                    .material
                    .and_then(|id| m.doc["materials"].items().ok()?.get(id))
                    .and_then(|mat| mat["name"].s().ok())
                    .unwrap_or("");
                let mesh_name = m.doc["nodes"]
                    .items()
                    .ok()
                    .and_then(|n| n.get(mesh.node))
                    .and_then(|n| n["mesh"].u().ok())
                    .and_then(|i| m.doc["meshes"].items().ok()?.get(i))
                    .and_then(|m| m["name"].s().ok())
                    .unwrap_or("");
                [mat, m.names[mesh.node].as_str(), mesh_name].map(str::to_lowercase)
            })
            .collect()
    }
    /// Same wildcard rule as `material_overrides[].match` (case-insensitive substring, `*`, `?`).
    pub(crate) fn name_matches(pattern: &str, names: &[String; 3]) -> bool {
        let p = pattern.to_lowercase();
        names.iter().any(|n| procedural::matches(&p, n))
    }
    pub(crate) fn mesh_count(&self) -> usize {
        self.paints.len()
    }
    pub(crate) fn base_emission(&self, id: usize) -> [f64; 3] {
        let p = &self.paints[id];
        p.finish
            .as_ref()
            .and_then(|f| f.emission)
            .unwrap_or(p.emission)
    }
    pub(crate) fn base_color(&self, id: usize) -> [f64; 3] {
        let p = &self.paints[id];
        p.finish
            .as_ref()
            .and_then(|f| f.color)
            .unwrap_or([p.factor[0], p.factor[1], p.factor[2]])
    }
    pub(crate) fn base_rough(&self, id: usize) -> f64 {
        let p = &self.paints[id];
        p.finish.as_ref().and_then(|f| f.rough).unwrap_or(p.rough)
    }
    /// Cheap per-frame copy (textures and UVs shared) with procedural finish overrides applied.
    pub(crate) fn patched(&self, patches: &[(usize, PaintPatch)]) -> Self {
        let mut paints = self.paints.clone();
        for (id, patch) in patches {
            let Some(p) = paints.get_mut(*id) else {
                continue;
            };
            if patch.is_empty() {
                continue;
            }
            // Drive the glTF factors (legacy + PBR, CPU + GPU) so an unchanged key renders
            // identically; an existing procedural finish keeps precedence and is updated too.
            if let Some(e) = patch.emission {
                p.emission = e;
                if let Some(f) = p.finish.as_mut()
                    && f.emission.is_some()
                {
                    f.emission = Some(e);
                }
            }
            if let Some(c) = patch.color {
                for i in 0..3 {
                    p.factor[i] = c[i];
                    p.legacy[i] = if c[i] <= 0.0031308 {
                        12.92 * c[i]
                    } else {
                        1.055 * c[i].powf(1. / 2.4) - 0.055
                    };
                }
                if let Some(f) = p.finish.as_mut()
                    && f.color.is_some()
                {
                    f.set_color(c);
                }
            }
            if let Some(r) = patch.rough {
                p.rough = r.clamp(0., 1.);
                if let Some(f) = p.finish.as_mut() {
                    f.set_rough(r);
                }
            }
        }
        Self {
            paints,
            images: self.images.clone(),
            custom_shaders: self.custom_shaders.clone(),
        }
    }
    pub fn validate_overrides(j: &J) -> R<()> {
        Rule::parse(j).map(|_| ())
    }
    /// `eye`: unit direction from `p` toward the camera. `exposure`: open-sky fraction at `p`, asked only
    /// for rain films.
    #[allow(clippy::too_many_arguments)]
    pub fn procedural(
        &self,
        id: usize,
        p: V,
        surface: &mut Surface,
        n: &mut V,
        eye: V,
        time: f64,
        exposure: impl FnOnce() -> f64,
    ) {
        let Some(finish) = &self.paints[id].finish else {
            return;
        };
        let exposure = if finish.is_rain() { exposure() } else { 1. };
        finish.apply_weather(surface, p, n, eye, exposure, time);
    }
    pub(crate) fn has_rain_film(&self, id: usize) -> bool {
        self.paints[id].finish.as_ref().is_some_and(Finish::is_rain)
    }
    /// Leaves and cutout cards drip through instead of keeping the ground below dry.
    pub(crate) fn lets_rain_through(&self, id: usize) -> bool {
        let finish = self.paints[id].finish.as_ref();
        self.alpha_test(id) || finish.is_some_and(Finish::is_foliage)
    }
    /// A model that is no shot actor (particle meshes): rules with `actor` skip it.
    pub fn load_budget(m: &Model, j: &J, remaining: usize) -> R<Self> {
        Self::load_for(m, j, None, remaining, false, &mut BTreeMap::new())
    }
    /// `actor`: the shot actor index this model draws for (top-level model 0, then `actors[]`); `None` for
    /// instances, terrain and particle meshes. A `material_overrides` rule with `actor` reaches only that actor.
    /// `decoded`: glTF images of `m` already decoded at this `j`'s `texture_max`; reused, and new ones added.
    /// Budget checks run as if every image were decoded here.
    pub fn load_for(
        m: &Model,
        j: &J,
        actor: Option<usize>,
        remaining: usize,
        need_uv0: bool,
        decoded: &mut BTreeMap<usize, std::sync::Arc<Texture>>,
    ) -> R<Self> {
        Self::load_with_rules(m, j, actor, remaining, need_uv0, decoded, &Rule::parse(j)?)
    }
    pub(crate) fn load_with_rules(
        m: &Model,
        j: &J,
        actor: Option<usize>,
        remaining: usize,
        need_uv0: bool,
        decoded: &mut BTreeMap<usize, std::sync::Arc<Texture>>,
        parsed: &[Rule],
    ) -> R<Self> {
        let limit = texture_cap(j)?;
        let mut bytes_used = 0usize;
        let mut images = BTreeMap::new();
        let mut sources = BTreeMap::new();
        let mut extra_paths: BTreeMap<String, usize> = BTreeMap::new();
        let mut next_extra_id = m.doc["images"].list()?.len();
        let mut paints = vec![];
        let mut custom_shaders: Vec<CustomShaderSpec> = Vec::new();
        let override_material = if j["override_material"] == J::Null {
            None
        } else {
            Some(j["override_material"].flag()?)
        };
        let rules: Vec<Rule> = parsed
            .iter()
            .filter(|r| r.actor.is_none() || r.actor == actor)
            .cloned()
            .collect();
        // (per-mesh rest-pose points, bounds lo, hi), filled when the first `erosion_noise` mesh bakes
        let mut rest_pose: Option<(Vec<Vec<V>>, V, V)> = None;
        let mut baked = Vec::new();
        let mut baked_bytes = 0usize;
        for (mid, mesh) in m.meshes.iter().enumerate() {
            let mat = if let Some(id) = mesh.material {
                m.doc["materials"]
                    .items()?
                    .get(id)
                    .ok_or("invalid material index")?
            } else {
                &J::Null
            };
            let pbr = &mat["pbrMetallicRoughness"];
            let factor = pbr["baseColorFactor"].numbers::<4>().unwrap_or([1.; 4]);
            let has_gltf_material = mesh.material.is_some()
                && (pbr["baseColorTexture"] != J::Null
                    || factor != [1.0; 4]
                    || mat["emissiveTexture"] != J::Null
                    || mat["normalTexture"] != J::Null
                    || pbr["metallicRoughnessTexture"] != J::Null);
            let mut legacy = factor;
            for v in &mut legacy[..3] {
                *v = if *v <= 0.0031308 {
                    12.92 * *v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                }
            }
            let mut uv = vec![];
            let mut load_uv = |acc: Option<usize>| -> R<Vec<[f64; 2]>> {
                let count = mesh.verts.len();
                bytes_used = bytes_used.saturating_add(count.saturating_mul(16));
                if bytes_used.saturating_add(baked_bytes) > remaining {
                    return fail("material UVs exceed working-memory budget");
                }
                match acc {
                    Some(id) => m.uv(id, count),
                    None => Ok(vec![[0.0, 0.0]; count]),
                }
            };
            let mut sets = vec![];
            let mut maps = [None; 5];
            let advanced = crate::film::hdr_options(j)
                || j["lighting"].s().is_ok_and(|s| s != "legacy")
                || crate::film::configured(&j["exposure"]).is_some()
                || j["tonemap"] == J::Bool(true)
                || matches!(j["quality"].s(), Ok("balanced" | "high"));
            let look = mat["extras"]["look"].s().unwrap_or("");
            let generated = Finish::generated(look)
                .or_else(|| Finish::rain(look, j["surface_rain"].f().unwrap_or(0.)));
            let mut finish = if rules.is_empty() && generated.is_none() {
                None
            } else {
                let mesh_name = m.doc["nodes"]
                    .items()?
                    .get(mesh.node)
                    .and_then(|n| n["mesh"].u().ok())
                    .and_then(|i| m.doc["meshes"].items().ok()?.get(i))
                    .and_then(|m| m["name"].s().ok())
                    .unwrap_or("");
                Finish::matched_with_priority(
                    &rules,
                    [
                        mat["name"].s().unwrap_or(""),
                        &m.names[mesh.node],
                        mesh_name,
                    ],
                    has_gltf_material,
                    override_material,
                    generated,
                )?
            };
            // Generated foliage uses blade UVs for veins and translucency even without image maps.
            let wants_uv0 = need_uv0
                || finish.as_ref().is_some_and(Finish::is_foliage)
                || finish.as_ref().is_some_and(|f| {
                    f.erosion_src.is_some() || f.back_texture.is_some() || f.custom_shader.is_some()
                });
            if wants_uv0 && let Some(&(_, acc)) = mesh.uv.iter().find(|p| p.0 == 0) {
                uv.push(load_uv(Some(acc))?);
                sets.push(0);
            }
            let wants_uv1 = finish.as_ref().is_some_and(|f| f.custom_shader.is_some());
            if wants_uv1
                && !sets.contains(&1)
                && let Some(&(_, acc)) = mesh.uv.iter().find(|p| p.0 == 1)
            {
                if sets.is_empty() {
                    uv.push(load_uv(None)?);
                    sets.push(0);
                }
                uv.push(load_uv(Some(acc))?);
                sets.push(1);
            }
            for (slot, info) in [
                &pbr["baseColorTexture"],
                &mat["normalTexture"],
                &pbr["metallicRoughnessTexture"],
                &mat["occlusionTexture"],
                &mat["emissiveTexture"],
            ]
            .into_iter()
            .enumerate()
            {
                if *info == J::Null || (slot != 0 && !advanced) {
                    continue;
                }
                let tex = info["index"].u()?;
                let mut wrap = [10497; 2];
                let t = m.doc["textures"]
                    .items()?
                    .get(tex)
                    .ok_or("invalid texture index")?;
                let id = t["source"].u()?;
                if let Some(s) = t["sampler"]
                    .u()
                    .ok()
                    .and_then(|i| m.doc["samplers"].items().ok()?.get(i))
                {
                    wrap = [s["wrapS"].opt_u(10497)?, s["wrapT"].opt_u(10497)?]
                }
                #[allow(clippy::map_entry)]
                if !sources.contains_key(&id) {
                    let bytes = embedded_image(m, id)?;
                    sources.insert(id, bytes);
                }
                let set = info["texCoord"].opt_u(0)?;
                let index = if let Some(i) = sets.iter().position(|&x| x == set) {
                    i
                } else {
                    let acc = mesh
                        .uv
                        .iter()
                        .find(|p| p.0 == set)
                        .ok_or("texture missing TEXCOORD attribute")?
                        .1;
                    uv.push(load_uv(Some(acc))?);
                    sets.push(set);
                    sets.len() - 1
                };
                maps[slot] = Some(Map {
                    image: id,
                    wrap,
                    uv: index,
                });
            }
            let uv0_index = sets.iter().position(|&x| x == 0);
            let erosion_src = finish.as_ref().and_then(|f| f.erosion_src.as_ref());
            let (erosion_noise, noise_image) = match erosion_src {
                Some(ErosionSrc::Noise(spec)) => {
                    // a UV1-only custom-shader mesh gets a zero UV0 placeholder above; that is no UV0 either
                    let Some(uv0) = uv0_index.filter(|_| mesh.uv.iter().any(|p| p.0 == 0)) else {
                        return fail(&format!(
                            "material_overrides[].erosion_noise: mesh '{}' has no TEXCOORD_0; the field is baked into UV0",
                            m.names[mesh.node]
                        ));
                    };
                    // while baking: the f32 field, its dilation copy and the RGBA8 result
                    let need = spec.res.saturating_mul(spec.res).saturating_mul(12);
                    if baked_bytes.saturating_add(need) > remaining - bytes_used {
                        return fail(&format!(
                            "material_overrides[].erosion_noise.res: {} needs {} MiB per mesh, {} MiB already baked, working memory {} MiB",
                            spec.res,
                            need >> 20,
                            baked_bytes >> 20,
                            (remaining - bytes_used) >> 20
                        ));
                    }
                    let (points, lo, hi) = match rest_pose.take() {
                        Some(r) => r,
                        None => {
                            let world = m.world(&m.rest);
                            let points: Vec<Vec<V>> =
                                m.meshes.iter().map(|me| me.skin(&world)).collect();
                            let (lo, hi) = crate::model::bounds(&points)?;
                            (points, lo, hi)
                        }
                    };
                    let noise = spec.resolve(lo, hi);
                    let tex =
                        bake_erosion(&noise, spec.res, &uv[uv0], &points[mid], &mesh.triangles);
                    rest_pose = Some((points, lo, hi));
                    baked_bytes += tex.rgba.len();
                    let id = next_extra_id;
                    next_extra_id += 1;
                    baked.push((id, tex));
                    (Some(noise), Some(id))
                }
                _ => (None, None),
            };
            let mut register_extra = |path_opt: Option<&str>| -> R<Option<usize>> {
                let Some(path_str) = path_opt else {
                    return Ok(None);
                };
                if let Some(&eid) = extra_paths.get(path_str) {
                    return Ok(Some(eid));
                }
                let eid = next_extra_id;
                next_extra_id += 1;
                extra_paths.insert(path_str.to_owned(), eid);
                Ok(Some(eid))
            };
            let erosion_image = match erosion_src {
                Some(ErosionSrc::Map(path)) => register_extra(Some(path.as_str()))?,
                Some(ErosionSrc::Noise(_)) => noise_image,
                None => None,
            };
            let back_image =
                register_extra(finish.as_ref().and_then(|f| f.back_texture.as_deref()))?;
            let mut custom_tex_images = [None; 4];
            let custom_shader_idx =
                if let Some(cs) = finish.as_mut().and_then(|f| f.custom_shader.take()) {
                    bytes_used = bytes_used.saturating_add(cs.source.capacity());
                    if bytes_used.saturating_add(baked_bytes) > remaining {
                        return fail("material shaders exceed working-memory budget");
                    }
                    for (slot, tp) in cs.textures.iter().enumerate() {
                        custom_tex_images[slot] = register_extra(tp.as_deref())?;
                    }
                    let sidx = custom_shaders.len();
                    custom_shaders.push(cs);
                    Some(sidx)
                } else {
                    None
                };
            let cut = match mat["alphaMode"].s().unwrap_or("OPAQUE") {
                "MASK" => mat["alphaCutoff"].opt_f(0.5)?,
                _ => 0.,
            };
            let gltf_unlit = mat["extensions"]["KHR_materials_unlit"] != J::Null;
            let unlit = finish.as_ref().and_then(|f| f.unlit).unwrap_or(gltf_unlit);
            let erosion = finish.as_ref().and_then(|f| f.erosion).unwrap_or(0.0);
            let erosion_softness = finish
                .as_ref()
                .and_then(|f| f.erosion_softness)
                .unwrap_or(0.08);
            let edge_color = finish.as_ref().and_then(|f| f.edge_color);
            let edge_width = finish.as_ref().and_then(|f| f.edge_width).unwrap_or(0.12);
            let alpha_bands = finish.as_ref().and_then(|f| f.alpha_bands);
            let depth_bias_m = finish.as_ref().and_then(|f| f.depth_bias_m).unwrap_or(0.0);
            paints.push(Paint {
                timber: look == "formframe:timber",
                finish,
                alpha_blend: mat["alphaMode"].s().ok() == Some("BLEND"),
                unlit,
                factor,
                legacy,
                maps,
                scale: mat["normalTexture"]["scale"].opt_f(1.)?,
                strength: mat["occlusionTexture"]["strength"].opt_f(1.)?,
                uv: std::sync::Arc::new(uv),
                uv0_index,
                cut,
                metallic: pbr["metallicFactor"].opt_f(1.)?,
                rough: pbr["roughnessFactor"].opt_f(1.)?,
                emission: mat["emissiveFactor"].numbers().unwrap_or([0.; 3]),
                erosion_image,
                erosion_noise,
                erosion,
                erosion_softness,
                edge_color,
                edge_width,
                alpha_bands,
                depth_bias_m,
                back_image,
                custom_shader_idx,
                custom_tex_images,
            })
        }
        drop(rest_pose);
        let image_count = sources.len();
        for (loaded, (id, bytes)) in sources.into_iter().enumerate() {
            crate::system::check_canceled()?;
            let available = remaining.saturating_sub(bytes_used + baked_bytes);
            let tex = if let Some(tex) = decoded.get(&id) {
                crate::img_decode::check_working_bytes(tex.w, tex.h, tex.rgba.len(), available)?;
                tex.clone()
            } else {
                // `available` is what earlier images left over. Say so: one image is seldom too big.
                let tex = Texture::decode(bytes, limit, available, true).map_err(|e| {
                    if available >= bytes_used {
                        return e;
                    }
                    let mb = |n: usize| n.div_ceil(1 << 20);
                    format!(
                        "{e}. Textures of this model: {loaded} of {image_count} loaded, {} of the {} MiB budget used. Raise FORMFRAME_MEM_MB or split the model",
                        mb(bytes_used + baked_bytes),
                        mb(remaining)
                    )
                    .into()
                })?;
                std::sync::Arc::new(tex)
            };
            bytes_used += tex.rgba.len();
            images.insert(id, tex);
            crate::tick()?;
        }
        decoded.extend(images.iter().map(|(&id, t)| (id, t.clone())));
        let mut extra_budget = remaining.saturating_sub(bytes_used + baked_bytes);
        images.extend(
            baked
                .into_iter()
                .map(|(id, tex)| (id, std::sync::Arc::new(tex))),
        );
        for (path_str, eid) in extra_paths {
            let tex =
                Texture::decode_png(std::path::Path::new(&path_str), limit, &mut extra_budget)?;
            images.insert(eid, std::sync::Arc::new(tex));
        }
        Ok(Self {
            paints,
            images: std::sync::Arc::new(images),
            custom_shaders,
        })
    }
    pub fn lit(&self, id: usize, c: [u8; 3], highlight: f64) -> [u8; 3] {
        let m = &self.paints[id];
        let gloss = highlight.clamp(0., 1.).powf(4. + 28. * (1. - m.rough))
            * (0.04 + 0.5 * m.metallic)
            * (1. - 0.8 * m.rough);
        std::array::from_fn(|i| {
            (c[i] as f64 + 255. * (m.emission[i] + gloss)).clamp(0., 255.) as u8
        })
    }
    pub fn footprint(&self) -> usize {
        self.images.values().map(|i| i.rgba.len()).sum::<usize>()
            + self
                .custom_shaders
                .iter()
                .map(|s| s.source.capacity())
                .sum::<usize>()
            + self
                .paints
                .iter()
                .map(|p| p.uv.iter().map(|v| v.len() * 16).sum::<usize>())
                .sum::<usize>()
    }
    pub fn count(&self) -> usize {
        self.images.len()
    }
    #[allow(dead_code)]
    pub fn pixel(&self, id: usize, tri: [usize; 3], v: f64, q: f64, shade: f64) -> Option<[u8; 3]> {
        self.pixel_rgba(id, tri, v, q, shade).map(|(rgb, _)| rgb)
    }
    pub fn is_blend(&self, id: usize) -> bool {
        let p = &self.paints[id];
        p.alpha_blend
            || p.erosion_image.is_some()
            || p.custom_shader_idx
                .is_some_and(|si| self.custom_shaders[si].blend != CustomBlend::Opaque)
    }
    /// Why mesh `id` draws in the pass `is_blend` picks: a blend reason (custom shader blend, then
    /// erosion image from `erosion_map` or `erosion_noise`, then glTF alphaMode), else
    /// `custom_shader_opaque` for an opaque custom shader; `None` for a plain opaque mesh.
    pub fn pass_why(&self, id: usize) -> Option<&'static str> {
        let p = &self.paints[id];
        let cs = p.custom_shader_idx.map(|si| &self.custom_shaders[si]);
        match cs.map(|c| (c.blend, c.blend_given)) {
            Some((CustomBlend::Alpha, true)) => Some("custom_shader_alpha"),
            Some((CustomBlend::Alpha, false)) => Some("custom_shader_default_alpha"),
            Some((CustomBlend::Add, _)) => Some("custom_shader_add"),
            _ if p.erosion_image.is_some() => Some("erosion_map"),
            _ if p.alpha_blend => Some("alpha_mode_blend"),
            Some((CustomBlend::Opaque, _)) => Some("custom_shader_opaque"),
            None => None,
        }
    }
    /// The `erosion_noise` field mesh `id`'s erosion image was baked from.
    pub(crate) fn erosion_noise(&self, id: usize) -> Option<&ErosionNoise> {
        self.paints[id].erosion_noise.as_ref()
    }
    pub fn depth_bias_m(&self, id: usize) -> f64 {
        self.paints.get(id).map_or(0.0, |p| p.depth_bias_m)
    }
    pub fn is_unlit(&self, id: usize) -> bool {
        self.paints.get(id).is_some_and(|p| p.unlit)
    }
    #[allow(dead_code)]
    pub fn surface_alpha(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> f64 {
        self.surface_alpha_eval(id, tri, v, q, &FrameMatMod::default(), [1.0; 4], true)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn surface_alpha_eval(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        mm: &FrameMatMod,
        vcol: [f32; 4],
        front_facing: bool,
    ) -> f64 {
        let p = &self.paints[id];
        if let Some(coverage) = p.optical_coverage(mm) {
            return coverage;
        }
        let base_a = if !front_facing && let Some(back_id) = p.back_image {
            self.sample_uv0_xform(
                p,
                back_id,
                [33071; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[3]
        } else {
            self.sample_xform(p, 0, tri, v, q, false, mm.uv_offset, mm.uv_scale)[3]
        };
        let mut alpha = base_a * p.factor[3] * f64::from(vcol[3]) * mm.opacity;
        if let Some(er_id) = p.erosion_image {
            let h = self.sample_uv0_xform(
                p,
                er_id,
                [10497; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[0];
            let eff_er = mm.erosion.unwrap_or(p.erosion);
            let soft = p.erosion_softness.max(1e-4);
            let th = eff_er * (1.0 + 2.0 * soft) - soft;
            let s = ((h - (th - soft)) / (2.0 * soft)).clamp(0.0, 1.0);
            let cut = s * s * (3.0 - 2.0 * s);
            if cut < 0.004 {
                return 0.0;
            }
            alpha *= cut;
        }
        if let Some(bands) = p.alpha_bands {
            let smooth = |e0: f64, e1: f64, x: f64| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let a_in = alpha.clamp(0.0, 1.0);
            let s0 = smooth(0.01, 0.11, a_in);
            let s1 = smooth(0.31, 0.41, a_in);
            let s2 = smooth(0.63, 0.73, a_in);
            alpha = bands[0] * s0 + (bands[1] - bands[0]) * s1 + (bands[2] - bands[1]) * s2;
        }
        alpha.clamp(0., 1.)
    }
    pub fn pixel_rgba(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        shade: f64,
    ) -> Option<([u8; 3], f64)> {
        self.pixel_rgba_eval(
            id,
            tri,
            v,
            q,
            shade,
            &FrameMatMod::default(),
            [1.0; 4],
            true,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn pixel_rgba_eval(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        shade: f64,
        mm: &FrameMatMod,
        vcol: [f32; 4],
        front_facing: bool,
    ) -> Option<([u8; 3], f64)> {
        let p = &self.paints[id];
        let c = if !front_facing && let Some(back_id) = p.back_image {
            self.sample_uv0_xform(
                p,
                back_id,
                [33071; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )
        } else {
            self.sample_xform(p, 0, tri, v, q, false, mm.uv_offset, mm.uv_scale)
        };
        let mut alpha = c[3] * p.factor[3] * f64::from(vcol[3]) * mm.opacity;
        let mut eb = 0.0;
        if let Some(er_id) = p.erosion_image {
            let h = self.sample_uv0_xform(
                p,
                er_id,
                [10497; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[0];
            let eff_er = mm.erosion.unwrap_or(p.erosion);
            let soft = p.erosion_softness.max(1e-4);
            let th = eff_er * (1.0 + 2.0 * soft) - soft;
            let s = ((h - (th - soft)) / (2.0 * soft)).clamp(0.0, 1.0);
            let cut = s * s * (3.0 - 2.0 * s);
            if cut < 0.004 {
                return None;
            }
            alpha *= cut;
            if p.edge_color.is_some() && p.edge_width > 0.0 {
                let t = ((h - th) / p.edge_width).clamp(0.0, 1.0);
                eb = 1.0 - t * t * (3.0 - 2.0 * t);
            }
        }
        if let Some(bands) = p.alpha_bands {
            let smooth = |e0: f64, e1: f64, x: f64| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let a_in = alpha.clamp(0.0, 1.0);
            let s0 = smooth(0.01, 0.11, a_in);
            let s1 = smooth(0.31, 0.41, a_in);
            let s2 = smooth(0.63, 0.73, a_in);
            alpha = (bands[0] * s0 + (bands[1] - bands[0]) * s1 + (bands[2] - bands[1]) * s2)
                .clamp(0.0, 1.0);
        }
        let cut_thr = mm.alpha_cutoff.unwrap_or(p.cut);
        if alpha < cut_thr {
            return None;
        }
        let mut rgb: [f64; 3] = std::array::from_fn(|i| {
            let base = mm.color.map_or(c[i] * p.legacy[i], |mc| encode(mc[i]));
            base * f64::from(vcol[i])
        });
        if let Some(ec) = p.edge_color
            && eb > 0.0
        {
            for i in 0..3 {
                let e_srgb = encode(ec[i]);
                rgb[i] += (e_srgb - rgb[i]) * eb;
            }
        }
        Some((
            std::array::from_fn(|i| (shade * rgb[i] * 255.).round().clamp(0., 255.) as u8),
            alpha.clamp(0., 1.),
        ))
    }
    fn sample(
        &self,
        p: &Paint,
        slot: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        srgb: bool,
    ) -> [f64; 4] {
        self.sample_xform(p, slot, tri, v, q, srgb, [0.0, 0.0], [1.0, 1.0])
    }
    #[allow(clippy::too_many_arguments)]
    fn sample_xform(
        &self,
        p: &Paint,
        slot: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        srgb: bool,
        uv_offset: [f64; 2],
        uv_scale: [f64; 2],
    ) -> [f64; 4] {
        let Some(map) = p.maps[slot] else {
            return [1.; 4];
        };
        let [a, b, c] = tri.map(|i| p.uv[map.uv][i]);
        let uv = std::array::from_fn(|i| {
            (a[i] + (b[i] - a[i]) * v + (c[i] - a[i]) * q) * uv_scale[i] + uv_offset[i]
        });
        self.images[&map.image].sample(uv, map.wrap, srgb)
    }
    #[allow(clippy::too_many_arguments)]
    fn sample_uv0_xform(
        &self,
        p: &Paint,
        image_id: usize,
        wrap: [usize; 2],
        tri: [usize; 3],
        v: f64,
        q: f64,
        srgb: bool,
        uv_offset: [f64; 2],
        uv_scale: [f64; 2],
    ) -> [f64; 4] {
        let Some(uv_idx) = p.uv0_index else {
            return [1.0; 4];
        };
        let [a, b, c] = tri.map(|i| p.uv[uv_idx][i]);
        let uv = std::array::from_fn(|i| {
            (a[i] + (b[i] - a[i]) * v + (c[i] - a[i]) * q) * uv_scale[i] + uv_offset[i]
        });
        self.images[&image_id].sample(uv, wrap, srgb)
    }
    pub fn alpha_test(&self, id: usize) -> bool {
        let p = &self.paints[id];
        p.cut > 0. || p.erosion_image.is_some()
    }
    /// `alpha_test` with this frame's keyed cutoff.
    pub fn alpha_test_eval(&self, id: usize, mm: &FrameMatMod) -> bool {
        self.alpha_test(id) || mm.alpha_cutoff.is_some_and(|c| c > 0.0)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn opaque_eval(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        mm: &FrameMatMod,
        vcol: [f32; 4],
        front_facing: bool,
    ) -> bool {
        let p = &self.paints[id];
        let cut_thr = mm.alpha_cutoff.unwrap_or(p.cut);
        if cut_thr <= 0.0 && p.erosion_image.is_none() {
            return true;
        }
        let base_a = if !front_facing && let Some(back_id) = p.back_image {
            self.sample_uv0_xform(
                p,
                back_id,
                [33071; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[3]
        } else {
            self.sample_xform(p, 0, tri, v, q, false, mm.uv_offset, mm.uv_scale)[3]
        };
        let mut alpha = base_a * p.factor[3] * f64::from(vcol[3]) * mm.opacity;
        if let Some(er_id) = p.erosion_image {
            let h = self.sample_uv0_xform(
                p,
                er_id,
                [10497; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[0];
            let eff_er = mm.erosion.unwrap_or(p.erosion);
            let soft = p.erosion_softness.max(1e-4);
            let th = eff_er * (1.0 + 2.0 * soft) - soft;
            let s = ((h - (th - soft)) / (2.0 * soft)).clamp(0.0, 1.0);
            let cut = s * s * (3.0 - 2.0 * s);
            if cut < 0.004 {
                return false;
            }
            alpha *= cut;
        }
        if let Some(bands) = p.alpha_bands {
            let smooth = |e0: f64, e1: f64, x: f64| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let a_in = alpha.clamp(0.0, 1.0);
            let s0 = smooth(0.01, 0.11, a_in);
            let s1 = smooth(0.31, 0.41, a_in);
            let s2 = smooth(0.63, 0.73, a_in);
            alpha = (bands[0] * s0 + (bands[1] - bands[0]) * s1 + (bands[2] - bands[1]) * s2)
                .clamp(0.0, 1.0);
        }
        cut_thr <= 0.0 || alpha >= cut_thr
    }
    pub fn emits(&self, id: usize) -> bool {
        let p = &self.paints[id];
        p.finish
            .as_ref()
            .and_then(|f| f.emission)
            .unwrap_or(p.emission)
            .iter()
            .any(|&v| v > 0.)
    }
    pub fn emission(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> [f64; 3] {
        let p = &self.paints[id];
        if let Some(rgb) = p.finish.as_ref().and_then(|f| f.emission) {
            return rgb;
        }
        let rgb = self.sample(p, 4, tri, v, q, true);
        std::array::from_fn(|i| rgb[i] * p.emission[i])
    }
    pub fn basis(&self, id: usize, tri: [usize; 3], xyz: [V; 3]) -> Option<(V, V)> {
        let p = &self.paints[id];
        let uv = &p.uv[p.maps[1]?.uv];
        let [a, b, c] = tri.map(|i| uv[i]);
        let (u, v, s, t) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
        let det = u * t - v * s;
        if det.abs() < 1e-12 {
            return None;
        }
        let e = xyz[1] - xyz[0];
        let f = xyz[2] - xyz[0];
        Some(((e * t - f * v) * (1. / det), (f * u - e * s) * (1. / det)))
    }
    pub fn surface(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> Option<Surface> {
        self.surface_eval(id, tri, v, q, &FrameMatMod::default(), [1.0; 4], true)
            .map(|(s, _, _)| s)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn surface_eval(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        mm: &FrameMatMod,
        vcol: [f32; 4],
        front_facing: bool,
    ) -> Option<(Surface, f64, f64)> {
        let p = &self.paints[id];
        let base = if !front_facing && let Some(back_id) = p.back_image {
            self.sample_uv0_xform(
                p,
                back_id,
                [33071; 2],
                tri,
                v,
                q,
                true,
                mm.uv_offset,
                mm.uv_scale,
            )
        } else {
            self.sample_xform(p, 0, tri, v, q, true, mm.uv_offset, mm.uv_scale)
        };
        let mut alpha = base[3] * p.factor[3] * f64::from(vcol[3]) * mm.opacity;
        let surf_base = std::array::from_fn(|i| base[i] * p.factor[i]);
        let mut eb = 0.0;
        if let Some(er_id) = p.erosion_image {
            let h = self.sample_uv0_xform(
                p,
                er_id,
                [10497; 2],
                tri,
                v,
                q,
                false,
                mm.uv_offset,
                mm.uv_scale,
            )[0];
            let eff_er = mm.erosion.unwrap_or(p.erosion);
            let soft = p.erosion_softness.max(1e-4);
            let th = eff_er * (1.0 + 2.0 * soft) - soft;
            let s = ((h - (th - soft)) / (2.0 * soft)).clamp(0.0, 1.0);
            let cut = s * s * (3.0 - 2.0 * s);
            if cut < 0.004 {
                return None;
            }
            alpha *= cut;
            if p.edge_color.is_some() && p.edge_width > 0.0 {
                let t = ((h - th) / p.edge_width).clamp(0.0, 1.0);
                eb = 1.0 - t * t * (3.0 - 2.0 * t);
            }
        }
        if let Some(bands) = p.alpha_bands {
            let smooth = |e0: f64, e1: f64, x: f64| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let a_in = alpha.clamp(0.0, 1.0);
            let s0 = smooth(0.01, 0.11, a_in);
            let s1 = smooth(0.31, 0.41, a_in);
            let s2 = smooth(0.63, 0.73, a_in);
            alpha = (bands[0] * s0 + (bands[1] - bands[0]) * s1 + (bands[2] - bands[1]) * s2)
                .clamp(0.0, 1.0);
        }
        let cut_thr = mm.alpha_cutoff.unwrap_or(p.cut);
        if cut_thr > 0.0 && alpha < cut_thr {
            return None;
        }
        let mr = self.sample_xform(p, 2, tri, v, q, false, mm.uv_offset, mm.uv_scale);
        let n = if p.maps[1].is_some() {
            let c = self.sample_xform(p, 1, tri, v, q, false, mm.uv_offset, mm.uv_scale);
            V(
                (2. * c[0] - 1.) * p.scale,
                (2. * c[1] - 1.) * p.scale,
                2. * c[2] - 1.,
            )
        } else {
            V(0., 0., 1.)
        };
        let emission = if let Some(rgb) = p.finish.as_ref().and_then(|f| f.emission) {
            rgb
        } else {
            let rgb = self.sample_xform(p, 4, tri, v, q, true, mm.uv_offset, mm.uv_scale);
            std::array::from_fn(|i| rgb[i] * p.emission[i])
        };
        Some((
            Surface {
                base: surf_base,
                rough: mr[1] * p.rough,
                metal: mr[2] * p.metallic,
                emission,
                ao: 1.
                    + p.strength
                        * (self.sample_xform(p, 3, tri, v, q, false, mm.uv_offset, mm.uv_scale)[0]
                            - 1.),
                n,
                dielectric: 0.04,
                sheen: 0.,
                glint_cap: 0.,
                unlit: mm.unlit.unwrap_or(p.unlit),
                npr: NprStyle::default(),
            },
            p.optical_coverage(mm)
                .unwrap_or_else(|| alpha.clamp(0.0, 1.0)),
            eb,
        ))
    }
    pub fn finalize_surface(
        &self,
        id: usize,
        mm: &FrameMatMod,
        vcol: [f32; 4],
        eb: f64,
        surface: &mut Surface,
    ) {
        if let Some(mc) = mm.color {
            surface.base = mc;
        }
        for i in 0..3 {
            surface.base[i] *= f64::from(vcol[i]);
        }
        if let Some(ec) = self.paints[id].edge_color
            && eb > 0.0
        {
            for (c, &e) in surface.base.iter_mut().zip(&ec) {
                *c += (e - *c) * eb;
            }
        }
    }
}

// Shared edges belong to one triangle so a translucent quad has no doubly painted seam.
pub fn includes_edge(dx: f64, dy: f64, area: f64) -> bool {
    if dy == 0. {
        (dx > 0.) == (area > 0.)
    } else {
        (dy < 0.) == (area > 0.)
    }
}
pub fn over(dst: &mut [u8], src: [u8; 3], alpha: f64) {
    for (dst, src) in dst.iter_mut().zip(src) {
        *dst = (src as f64 * alpha + *dst as f64 * (1. - alpha)).round() as u8;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_decode_preserves_long_source_and_checks_real_working_bytes() {
        let bytes = crate::img_decode::encode_test_jpeg_blocks(1125, 1, |_, _| [95, 25, 180]);
        let decode = |cap| Texture::decode(&bytes, cap, 2 << 20, false).unwrap();
        let native = decode(0);
        assert_eq!((native.w, native.h, native.rgba.len()), (9000, 8, 288_000));
        let capped = decode(512);
        assert_eq!((capped.w, capped.h, capped.rgba.len()), (512, 1, 2048));
        let error = Texture::decode(&bytes, 512, 256 << 10, false)
            .err()
            .expect("source JPEG does not fit before resizing")
            .to_string();
        assert!(
            error.contains("9000x8 px") && error.contains("working-memory budget"),
            "{error}"
        );
    }

    #[test]
    fn untextured_leaf_keeps_blade_uvs() {
        let n = 1;
        let doc = parse(
            br#"{"nodes":[{}],"materials":[{"extras":{"look":"formframe:foliage"}}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC2"}],
            "bufferViews":[{"byteLength":8}]}"#,
        )
        .unwrap();
        let bin = [0.5f32, 0.75]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let m = Model {
            doc,
            bin,
            deps: vec![],
            names: vec!["leaf".into()],
            parent: vec![],
            order: vec![],
            rest: vec![],
            meshes: (0..n)
                .map(|i| crate::model::Mesh {
                    node: 0,
                    material: Some(i),
                    uv: vec![(0, 0)],
                    verts: vec![V::Y],
                    double_sided: false,
                    targets: vec![],
                    defaults: vec![],
                    normals: vec![],
                    colors: vec![],
                    shell_mask: vec![],
                    triangles: vec![],
                    weights: vec![],
                    binds: vec![],
                })
                .collect(),
        };
        let mats =
            Materials::load_for(&m, &J::Null, None, 1 << 20, false, &mut BTreeMap::new()).unwrap();
        assert_eq!(mats.uv_set(0, 0).unwrap(), &[[0.5, 0.75]]);
    }

    #[test]
    fn material_images_share_byte_budget_past_32_sources() {
        let n = 33;
        let mut bin = crate::img_decode::encode_test_jpeg_blocks(1, 1, |_, _| [24, 48, 96]);
        let mut doc = parse(
            br#"{
            "accessors":[{"bufferView":1,"componentType":5126,"count":1,"type":"VEC2"}]
        }"#,
        )
        .unwrap();
        doc["bufferViews"] = arr([
            obj([("byteLength", num(bin.len()))]),
            obj([("byteOffset", num(bin.len())), ("byteLength", num(8))]),
        ]);
        bin.extend([0; 8]);
        doc["images"] = arr((0..n).map(|_| obj([("bufferView", num(0))])));
        doc["textures"] = arr((0..n).map(|i| obj([("source", num(i))])));
        doc["materials"] = arr((0..n).map(|i| {
            let base = obj([("baseColorTexture", obj([("index", num(i))]))]);
            obj([("pbrMetallicRoughness", base)])
        }));
        let m = Model {
            doc,
            bin,
            deps: vec![],
            names: vec![],
            parent: vec![],
            order: vec![],
            rest: vec![],
            meshes: (0..n)
                .map(|i| crate::model::Mesh {
                    node: 0,
                    material: Some(i),
                    uv: vec![(0, 0)],
                    verts: vec![V::Y],
                    double_sided: false,
                    targets: vec![],
                    defaults: vec![],
                    normals: vec![],
                    colors: vec![],
                    shell_mask: vec![],
                    triangles: vec![],
                    weights: vec![],
                    binds: vec![],
                })
                .collect(),
        };
        let mut decoded = BTreeMap::new();
        let mut load = |bytes| Materials::load_for(&m, &J::Null, None, bytes, false, &mut decoded);
        let materials = load(1 << 20).unwrap();
        assert_eq!(materials.count(), n);
        assert!(load(materials.footprint()).is_ok());
        assert!(load(materials.footprint() - 1).is_err());
        let m = std::sync::Arc::new(m);
        let mut pool = InstanceTextures::default();
        let a = pool.load(&m, &J::Null, 1 << 20).unwrap();
        let b = pool.load(&m, &J::Null, 1 << 20).unwrap();
        assert!(std::sync::Arc::ptr_eq(&a.images[&0], &b.images[&0]));
        assert!(pool.load(&m, &J::Null, materials.footprint() - 1).is_err());
    }

    /// Specular share of a unit mirror's, for a black-diffuse surface on a Y-up plane.
    fn reflectance(rough: f64, metal: f64, eye: V, key: V, key_intensity: f64) -> f64 {
        let style = Style::legacy();
        let mut rig = Lights::preset(style, 1., crate::math::Tr::default().mat(), true);
        rig.intensity = [0.; 3];
        if key_intensity > 0. {
            rig.ambient = V::default();
        }
        let env = Environment::new(rig, crate::render_types::EnvSource::STUDIO);
        rig.intensity[0] = key_intensity;
        let shade = |dielectric, metal, base| {
            let mut s = Surface::clay();
            s.base = [base; 3];
            s.rough = rough;
            s.metal = metal;
            s.dielectric = dielectric;
            let p = V::default();
            f64::from(s.shade(p, V::Y, eye, key, 1., style, Some(rig), &[], &[], &env)[0])
        };
        shade(0.04, metal, if metal > 0. { 0.9 } else { 0. }) / shade(1., 0., 0.)
    }

    #[test]
    fn environment_fresnel_depends_on_roughness_only_for_dielectrics() {
        let eye = V(1., 0.05, 0.).unit();
        let schlick = |f0: f64| f0 + (1. - f0) * (1. - eye.1).powi(5);
        let env = |rough, metal| reflectance(rough, metal, eye, V::Y, 0.);
        assert!(env(0.9, 0.) < 0.1 && schlick(0.04) > 0.7);
        assert!(env(0.3, 0.) > env(0.6, 0.) && env(0.6, 0.) > env(0.9, 0.));
        assert!((env(0.08, 0.) - schlick(0.04)).abs() < 1e-5);
        assert!((env(0.9, 1.) - schlick(0.9)).abs() < 1e-5);
    }

    #[test]
    fn key_fresnel_follows_the_half_vector() {
        // Light straight back to the eye hits its microfacets head-on, even at a grazing view.
        let eye = V(1., 0.05, 0.).unit();
        assert!((reflectance(0.75, 0., eye, eye, 1.6) - 0.04).abs() < 1e-5);
    }

    #[test]
    fn cutout_shadows_follow_material_keys() {
        // Left texel clear, right texel solid; the whole caster samples the left one at rest.
        let mut mats = Materials::for_terrain(1, [1.; 3], [1.; 3], 0., 0.);
        let tex = Texture {
            w: 2,
            h: 1,
            rgba: vec![255, 255, 255, 0, 255, 255, 255, 255],
        };
        mats.images = std::sync::Arc::new(BTreeMap::from([(0, std::sync::Arc::new(tex))]));
        mats.paints[0].uv = std::sync::Arc::new(vec![vec![[0.25, 0.5]; 3]]);
        mats.paints[0].maps[0] = Some(Map {
            image: 0,
            wrap: [33071; 2],
            uv: 0,
        });
        let verts = [V(-0.35, -0.35, 1.), V(0.35, -0.35, 1.), V(0., 0.35, 1.)];
        let region: [V; 8] = std::array::from_fn(|i| {
            V(
                if i & 1 == 0 { -1. } else { 1. },
                if i & 2 == 0 { -1. } else { 1. },
                (i >> 2) as f64,
            )
        });
        let z = V(0., 0., 1.);
        let check = |mats: &Materials, mm: FrameMatMod, lit: f64| {
            let paint = Some((mats, &mm));
            let mut dir = crate::shadow::Shadow::new(128, z, region.into_iter(), region);
            dir.caster(&verts, &[[0, 1, 2]], paint, 0);
            assert_eq!(dir.visibility(V::default(), z), lit, "directional {mm:?}");
            let mut spot =
                crate::shadow::LocalShadow::new(V(0., 0., 2.5), -z, 8., Some([0.92, 0.7]), 128);
            spot.caster(&verts, &[[0, 1, 2]], paint, 0);
            assert_eq!(spot.visibility_point(V::default()), lit, "local {mm:?}");
        };
        let keyed = |alpha_cutoff, uv_offset, uv_scale| FrameMatMod {
            alpha_cutoff,
            uv_offset,
            uv_scale,
            ..Default::default()
        };
        // An opaque material is cut only by a keyed cutoff.
        check(&mats, FrameMatMod::default(), 0.);
        check(&mats, keyed(Some(0.5), [0.; 2], [1.; 2]), 1.);
        mats.paints[0].cut = 0.5;
        check(&mats, FrameMatMod::default(), 1.);
        check(&mats, keyed(None, [0.5, 0.], [1.; 2]), 0.);
        check(&mats, keyed(None, [0.; 2], [3., 1.]), 0.);
        check(&mats, keyed(Some(0.), [0.; 2], [1.; 2]), 0.);
    }

    #[test]
    fn translucent_over() {
        let mut d = [0, 100, 200];
        over(&mut d, [240, 90, 0], 0.25);
        assert_eq!(d, [60, 98, 150]);
    }
    #[test]
    fn shader_defaults_list_the_fields_each_shader_reads() {
        let wood = shader_defaults("wood_plank").unwrap();
        assert_eq!(wood["roughness"], J::Num(0.45));
        assert_eq!(wood["bump_strength"], J::Num(0.18));
        assert_eq!(wood["bump_scale"], J::Num(1.));
        assert_eq!(wood["wear"], J::Null);
        let standard = shader_defaults("standard").unwrap();
        assert_eq!(standard["roughness"], J::Null);
        assert_eq!(standard["bump_strength"], J::Null);
        assert_eq!(
            shader_defaults("building_facade").unwrap()["wear"],
            J::Num(0.15)
        );
        for wet in ["wet_concrete", "wet_asphalt"] {
            assert_eq!(shader_defaults(wet).unwrap()["wetness"], J::Num(0.55));
        }
        assert!(shader_defaults("terrain").is_none() && shader_defaults("nope").is_none());
    }
    #[test]
    fn bilinear_wrap_and_color_space() {
        let tex = Texture {
            w: 2,
            h: 1,
            rgba: vec![64, 0, 0, 255, 192, 0, 0, 255],
        };
        let sample = |u, wrap, linear| tex.sample([u, 0.5], [wrap, 10497], linear)[0];
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-10, "{a} vs {b}");
        near(sample(0.0, 10497, false), 128. / 255.);
        near(sample(-0.1, 33071, false), 64. / 255.);
        near(sample(1.1, 33071, false), 192. / 255.);
        near(sample(1.25, 33648, false), 192. / 255.);
        near(sample(-0.25, 33648, false), 64. / 255.);
        near(sample(-0.25, 10497, false), 192. / 255.);
        near(
            sample(0.5, 10497, true),
            (decode(64. / 255.) + decode(192. / 255.)) * 0.5,
        );
    }
}
