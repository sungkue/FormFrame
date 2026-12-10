use crate::render_types::{Environment, Lights, LocalLight, Style};
use crate::{R, fail, json::*, math::V, model::Model};
mod procedural;
pub(crate) use procedural::{
    CustomBlend, CustomShaderSpec, CustomUniformVal, GpuFinishDesc, fbm, material_presets,
    validate_custom_uniform_name,
};
use procedural::{Finish, Rule};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::{Command, Stdio},
};

pub(crate) fn decode_rgba(bytes: &[u8], limit: usize) -> R<(usize, usize, Vec<u8>)> {
    let tex = Texture::decode(bytes, limit)?;
    Ok((tex.w, tex.h, tex.rgba))
}

pub(crate) struct Texture {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}
impl Texture {
    pub(crate) fn dims_rgba(&self) -> (usize, usize, &[u8]) {
        (self.w, self.h, &self.rgba)
    }
}
impl Texture {
    fn decode(bytes: &[u8], limit: usize) -> R<Self> {
        if let Some(img) = crate::img_decode::decode_image_rgba(bytes, limit)? {
            return Ok(Self {
                w: img.w,
                h: img.h,
                rgba: img.rgba,
            });
        }
        let mut child = Command::new(crate::render_types::ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-max_pixels",
                "16777216",
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
                "-filter_threads",
                "1",
                "-vf",
                &format!(
                    "scale='min({limit},iw)':'min({limit},ih)':force_original_aspect_ratio=decrease"
                ),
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
            .spawn()?;
        let result = (|| -> R<Vec<u8>> {
            crate::system::encoder(&child)?;
            let mut input = child.stdin.take().ok_or("texture input pipe")?;
            let output = child.stdout.take().ok_or("texture output pipe")?;
            std::thread::scope(|scope| -> R<_> {
                let send = scope.spawn(move || input.write_all(bytes));
                let mut pam = Vec::new();
                output
                    .take((limit * limit * 4 + 1024) as u64)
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
            return fail(
                "material image decoding failed; check image encoding or use appearance=clay",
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
        if !(1..=limit).contains(&w) || !(1..=limit).contains(&h) || pam.len() - end != w * h * 4 {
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
    finish: Option<Finish>,
    blend: bool,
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

#[derive(Clone)]
struct MatKeyState {
    frame: usize,
    curve: J,
    visible: bool,
    opacity: f64,
    alpha_cutoff: Option<f64>,
    uv_offset: [f64; 2],
    uv_scale: [f64; 2],
    color: Option<[f64; 3]>,
    emissive: Option<[f64; 3]>,
    erosion: Option<f64>,
    uniforms: BTreeMap<String, CustomUniformVal>,
}

impl Default for MatKeyState {
    fn default() -> Self {
        Self {
            frame: 0,
            curve: J::Null,
            visible: true,
            opacity: 1.0,
            alpha_cutoff: None,
            uv_offset: [0.0, 0.0],
            uv_scale: [1.0, 1.0],
            color: None,
            emissive: None,
            erosion: None,
            uniforms: BTreeMap::new(),
        }
    }
}

struct MatKeyTrack {
    keys: Vec<MatKeyState>,
    meshes: Vec<bool>,
}

pub struct MaterialKeys {
    tracks: Vec<MatKeyTrack>,
    mesh_may_blend: Vec<bool>,
}

impl MaterialKeys {
    pub fn empty(mesh_count: usize) -> Self {
        Self {
            tracks: Vec::new(),
            mesh_may_blend: vec![false; mesh_count],
        }
    }

    pub fn parse(j: &J, m: &Model) -> R<Self> {
        let items = j["material_keys"].list()?;
        if items.is_empty() {
            return Ok(Self::empty(m.meshes.len()));
        }
        let mut by_pattern: BTreeMap<String, Vec<MatKeyState>> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for group in items {
            if group["keys"] == J::Null && group["frame"] != J::Null {
                continue;
            }
            let pat = group["match"].s()?.to_lowercase();
            if pat.is_empty() {
                return fail("empty material_keys match");
            }
            let key_items = group["keys"].items()?;
            if key_items.is_empty() {
                return fail("material_keys keys cannot be empty");
            }
            let list = by_pattern.entry(pat.clone()).or_insert_with(|| {
                order.push(pat);
                Vec::new()
            });
            for entry in key_items {
                let frame = entry["frame"].u()?;
                if entry["curve"] != J::Null {
                    crate::timeline::ease(&entry["curve"], 0.5)?;
                }
                if let Some(prev) = list.last()
                    && prev.frame >= frame
                {
                    return fail("material_keys frames must increase per match");
                }
                let mut st = list.last().cloned().unwrap_or_default();
                st.frame = frame;
                st.curve = entry["curve"].clone();
                if entry["visible"] != J::Null {
                    st.visible = entry["visible"].flag()?;
                }
                if entry["opacity"] != J::Null {
                    let op = entry["opacity"].f()?;
                    if !op.is_finite() || !(0.0..=1.0).contains(&op) {
                        return fail("material_keys opacity must be in 0..=1");
                    }
                    st.opacity = op;
                }
                if entry["alpha_cutoff"] != J::Null {
                    let c = entry["alpha_cutoff"].f()?;
                    if !c.is_finite() || !(0.0..=1.0).contains(&c) {
                        return fail("material_keys alpha_cutoff must be in 0..=1");
                    }
                    st.alpha_cutoff = Some(c);
                }
                if entry["uv_offset"] != J::Null {
                    let v = entry["uv_offset"].numbers::<2>()?;
                    if v.iter().any(|x| !x.is_finite()) {
                        return fail("material_keys uv_offset must be finite");
                    }
                    st.uv_offset = v;
                }
                if entry["uv_scale"] != J::Null {
                    let v = entry["uv_scale"].numbers::<2>()?;
                    if v.iter().any(|x| !x.is_finite()) {
                        return fail("material_keys uv_scale must be finite");
                    }
                    st.uv_scale = v;
                }
                if entry["color"] != J::Null {
                    let v = entry["color"].numbers::<3>()?;
                    if v.iter().any(|&x| !x.is_finite() || x < 0.0) {
                        return fail("material_keys color must be nonnegative");
                    }
                    st.color = Some(v);
                }
                if entry["emissive"] != J::Null {
                    let v = entry["emissive"].numbers::<3>()?;
                    if v.iter().any(|&x| !x.is_finite() || x < 0.0) {
                        return fail("material_keys emissive must be nonnegative");
                    }
                    st.emissive = Some(v);
                }
                if entry["erosion"] != J::Null {
                    let x = entry["erosion"].f()?;
                    if !x.is_finite() || !(0.0..=1.0).contains(&x) {
                        return fail("material_keys erosion must be in 0..=1");
                    }
                    st.erosion = Some(x);
                }
                if entry["uniforms"] != J::Null {
                    for (uname, uval) in entry["uniforms"].obj()? {
                        validate_custom_uniform_name(uname)?;
                        st.uniforms
                            .insert(uname.clone(), CustomUniformVal::parse(uval)?);
                    }
                }
                list.push(st);
            }
        }

        let nodes = m.doc["nodes"].list()?;
        let doc_meshes = m.doc["meshes"].list()?;
        let doc_mats = m.doc["materials"].list()?;
        let mut tracks = Vec::with_capacity(order.len());
        let mut mesh_may_blend = vec![false; m.meshes.len()];
        for pat in order {
            let keys = by_pattern.remove(&pat).unwrap();
            let mut matched = vec![false; m.meshes.len()];
            for (mid, mesh) in m.meshes.iter().enumerate() {
                let mat_name = mesh
                    .material
                    .and_then(|i| doc_mats.get(i))
                    .and_then(|v| v["name"].s().ok())
                    .unwrap_or("");
                let node_name = m.names.get(mesh.node).map(String::as_str).unwrap_or("");
                let mesh_name = nodes
                    .get(mesh.node)
                    .and_then(|n| n["mesh"].u().ok())
                    .and_then(|i| doc_meshes.get(i))
                    .and_then(|mm| mm["name"].s().ok())
                    .unwrap_or("");
                if [mat_name, node_name, mesh_name]
                    .iter()
                    .any(|n| procedural::matches(&pat, &n.to_lowercase()))
                {
                    matched[mid] = true;
                    if keys
                        .iter()
                        .any(|k| k.opacity < 0.9999 || k.erosion.is_some_and(|e| e > 0.0))
                    {
                        mesh_may_blend[mid] = true;
                    }
                }
            }
            tracks.push(MatKeyTrack {
                keys,
                meshes: matched,
            });
        }
        Ok(Self {
            tracks,
            mesh_may_blend,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn may_blend(&self, mid: usize) -> bool {
        self.mesh_may_blend.get(mid).copied().unwrap_or(false)
    }

    pub fn evaluate(&self, mid: usize, eval_frame: f64) -> FrameMatMod {
        let mut out = FrameMatMod::default();
        if self.tracks.is_empty() {
            return out;
        }
        for tr in &self.tracks {
            if !tr.meshes.get(mid).copied().unwrap_or(false) || tr.keys.is_empty() {
                continue;
            }
            let next = tr.keys.partition_point(|k| (k.frame as f64) <= eval_frame);
            if next == 0 {
                let k0 = &tr.keys[0];
                out.visible = k0.visible;
                out.opacity = k0.opacity;
                out.alpha_cutoff = k0.alpha_cutoff;
                out.uv_offset = k0.uv_offset;
                out.uv_scale = k0.uv_scale;
                out.color = k0.color;
                out.emissive = k0.emissive;
                out.erosion = k0.erosion;
                out.custom_uniforms = k0.uniforms.clone();
            } else if next >= tr.keys.len() {
                let kl = tr.keys.last().unwrap();
                out.visible = kl.visible;
                out.opacity = kl.opacity;
                out.alpha_cutoff = kl.alpha_cutoff;
                out.uv_offset = kl.uv_offset;
                out.uv_scale = kl.uv_scale;
                out.color = kl.color;
                out.emissive = kl.emissive;
                out.erosion = kl.erosion;
                out.custom_uniforms = kl.uniforms.clone();
            } else {
                let a = &tr.keys[next - 1];
                let b = &tr.keys[next];
                let span = (b.frame - a.frame).max(1) as f64;
                let raw_t = ((eval_frame - a.frame as f64) / span).clamp(0.0, 1.0);
                let u = crate::timeline::ease(&a.curve, raw_t).unwrap_or(raw_t);
                let lerp_f = |x: f64, y: f64| x + (y - x) * u;
                let lerp2 = |x: [f64; 2], y: [f64; 2]| [lerp_f(x[0], y[0]), lerp_f(x[1], y[1])];
                let lerp3 = |x: [f64; 3], y: [f64; 3]| {
                    [lerp_f(x[0], y[0]), lerp_f(x[1], y[1]), lerp_f(x[2], y[2])]
                };
                out.visible = if u >= 1.0 { b.visible } else { a.visible };
                out.opacity = lerp_f(a.opacity, b.opacity);
                out.uv_offset = lerp2(a.uv_offset, b.uv_offset);
                out.uv_scale = lerp2(a.uv_scale, b.uv_scale);
                out.alpha_cutoff = match (a.alpha_cutoff, b.alpha_cutoff) {
                    (Some(x), Some(y)) => Some(lerp_f(x, y)),
                    (Some(x), None) => Some(x),
                    (None, Some(y)) => Some(lerp_f(0.0, y)),
                    (None, None) => None,
                };
                out.color = match (a.color, b.color) {
                    (Some(x), Some(y)) => Some(lerp3(x, y)),
                    (Some(x), None) => Some(x),
                    (None, Some(y)) => (u >= 1.0).then_some(y),
                    (None, None) => None,
                };
                out.emissive = match (a.emissive, b.emissive) {
                    (Some(x), Some(y)) => Some(lerp3(x, y)),
                    (Some(x), None) => Some(x),
                    (None, Some(y)) => Some(lerp3([0.0; 3], y)),
                    (None, None) => None,
                };
                out.erosion = match (a.erosion, b.erosion) {
                    (Some(x), Some(y)) => Some(lerp_f(x, y)),
                    (Some(x), None) => Some(lerp_f(x, 0.0)),
                    (None, Some(y)) => Some(lerp_f(0.0, y)),
                    (None, None) => None,
                };
                for (name, va) in &a.uniforms {
                    let val = if let Some(vb) = b.uniforms.get(name) {
                        va.lerp(vb, u)
                            .unwrap_or_else(|| if u >= 1.0 { vb.clone() } else { va.clone() })
                    } else {
                        va.clone()
                    };
                    out.custom_uniforms.insert(name.clone(), val);
                }
                for (name, vb) in &b.uniforms {
                    if !a.uniforms.contains_key(name) && u >= 1.0 {
                        out.custom_uniforms.insert(name.clone(), vb.clone());
                    }
                }
            }
        }
        out
    }
}
impl Texture {
    pub(crate) fn decode_png(path: &std::path::Path, limit: usize, budget: &mut usize) -> R<Self> {
        let scratch = 2 * (4 * limit * limit + 1024);
        let available = budget
            .checked_sub(scratch)
            .ok_or("VFX texture exceeds working memory estimate")?;
        let bytes = crate::buffers::read_file(path, available.min(64 << 20) as u64)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.get(12..16) != Some(b"IHDR")
            || bytes.len() < 33
        {
            return fail("VFX texture must be a PNG");
        }
        let tex = Self::decode(&bytes, limit)?;
        *budget -= tex.rgba.len();
        Ok(tex)
    }
    pub(crate) fn sprite(path: &std::path::Path, limit: usize, budget: &mut usize) -> R<Self> {
        let scratch = 2 * (4 * limit * limit + 1024);
        let available = budget
            .checked_sub(scratch)
            .ok_or("VFX texture exceeds working memory estimate")?;
        let bytes = crate::buffers::read_file(path, available.min(64 << 20) as u64)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.get(12..16) != Some(b"IHDR")
            || bytes.len() < 33
        {
            return fail("VFX texture must be a PNG");
        }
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
        let mut tex = Self::decode(&bytes, limit)?;
        if !alpha {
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
pub fn display(x: f64, tone: bool) -> u8 {
    let y = if tone {
        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0., 1.)
    } else {
        x.clamp(0., 1.)
    };
    (encode(y) * 255.).round() as u8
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
                    let shadow_tint = if c["shadow_tint"] == J::Null {
                        [0.45, 0.48, 0.62]
                    } else {
                        c["shadow_tint"].numbers::<3>()?
                    };
                    if !(2..=12).contains(&bands)
                        || !(0.0..=0.5).contains(&softness)
                        || shadow_tint.iter().any(|&v| !(0.0..=1.0).contains(&v))
                    {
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
                    let col = if c["color"] == J::Null {
                        [1.0, 1.0, 1.0]
                    } else {
                        c["color"].numbers::<3>()?
                    };
                    let bl = c["backlit"].opt_f(0.35)?;
                    if !s.is_finite()
                        || !(0.0..=5.0).contains(&s)
                        || !(0.5..=12.0).contains(&p)
                        || col
                            .iter()
                            .any(|&v| !v.is_finite() || !(0.0..=5.0).contains(&v))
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
                    let col = if c["color"] == J::Null {
                        [0.95, 0.35, 0.22]
                    } else {
                        c["color"].numbers::<3>()?
                    };
                    if !s.is_finite()
                        || !(0.0..=1.0).contains(&s)
                        || col
                            .iter()
                            .any(|&v| !v.is_finite() || !(0.0..=2.0).contains(&v))
                    {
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
            let mut dir_spec = [0.0f64; 3];
            let mut ind_spec = [0.0f64; 3];
            let mut diff = [0.0f64; 3];
            for i in 0..3 {
                let fres = f0[i] + (1. - f0[i]) * grazing;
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
                dir_spec[i] = fres * (direct * d / denom);
                ind_spec[i] = fres * (env[i] * self.ao);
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
                    let shad_col = self.base[i] * shadow_tint[i] * (0.45 + ambient * ambient_gain);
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
                    let combined = ink_col * (1.0 - q) * (0.28 + ambient * ambient_gain)
                        + wash_col * (0.32 + 1.05 * q) * key_rgb[i];
                    (combined + self.base[i] * fill[i] * 0.25, 0.0)
                }
            };
            let sss_term = self.base[i] * self.npr.sss_color[i] * sss_band * key_rgb[i];
            let rim_term = rim * self.npr.rim_color[i];
            (shaded_base
                + stylized_spec
                + sss_term
                + rim_term
                + self.sheen * grazing * (ambient * ambient_gain + key_lit)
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
pub(crate) struct GpuPaintDesc {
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
    images: std::sync::Arc<BTreeMap<usize, Texture>>,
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
            finish: Some(finish.clone()),
            blend: false,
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
    pub(crate) fn image_entries(&self) -> impl Iterator<Item = (usize, &Texture)> {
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
    pub fn procedural(&self, id: usize, p: V, surface: &mut Surface, n: &mut V) -> bool {
        if let Some(finish) = &self.paints[id].finish {
            finish.apply(surface, p, n);
            return true;
        }
        false
    }
    pub fn load(m: &Model, j: &J) -> R<Self> {
        Self::load_budget_opts(m, j, 64 << 20, false)
    }
    pub fn load_budget(m: &Model, j: &J, remaining: usize) -> R<Self> {
        Self::load_budget_opts(m, j, remaining, false)
    }
    pub fn load_budget_opts(m: &Model, j: &J, remaining: usize, need_uv0: bool) -> R<Self> {
        let limit = j["texture_max"].opt_u(512)?;
        crate::validate::texture_limit(limit)?;
        let mut bytes_used = 0;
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
        let rules = Rule::parse(j)?;
        for mesh in &m.meshes {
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
            let mut sets = vec![];
            let mut maps = [None; 5];
            let advanced = crate::film::hdr_options(j)
                || j["lighting"].s().is_ok_and(|s| s != "legacy")
                || j["exposure"] != J::Null
                || j["tonemap"] == J::Bool(true)
                || matches!(j["quality"].s(), Ok("balanced" | "high"));
            let finish = if rules.is_empty() {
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
                )?
            };
            let wants_uv0 = need_uv0
                || finish.as_ref().is_some_and(|f| {
                    f.erosion_map.is_some() || f.back_texture.is_some() || f.custom_shader.is_some()
                });
            if wants_uv0 && let Some(&(_, acc)) = mesh.uv.iter().find(|p| p.0 == 0) {
                uv.push(m.uv(acc, mesh.verts.len())?);
                sets.push(0);
            }
            let wants_uv1 = finish.as_ref().is_some_and(|f| f.custom_shader.is_some());
            if wants_uv1
                && !sets.contains(&1)
                && let Some(&(_, acc)) = mesh.uv.iter().find(|p| p.0 == 1)
            {
                if sets.is_empty() {
                    uv.push(vec![[0.0, 0.0]; mesh.verts.len()]);
                    sets.push(0);
                }
                uv.push(m.uv(acc, mesh.verts.len())?);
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
                if !sources.contains_key(&id) {
                    if sources.len() >= 32 {
                        return fail("start texture budget exceeds 32 images; use appearance=clay");
                    }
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
                    uv.push(m.uv(acc, mesh.verts.len())?);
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
            let erosion_image =
                register_extra(finish.as_ref().and_then(|f| f.erosion_map.as_deref()))?;
            let back_image =
                register_extra(finish.as_ref().and_then(|f| f.back_texture.as_deref()))?;
            let mut custom_tex_images = [None; 4];
            let custom_shader_idx =
                if let Some(cs) = finish.as_ref().and_then(|f| f.custom_shader.as_ref()) {
                    for (slot, tp) in cs.textures.iter().enumerate() {
                        custom_tex_images[slot] = register_extra(tp.as_deref())?;
                    }
                    let sidx = custom_shaders.len();
                    custom_shaders.push(cs.clone());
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
            let cs_blend =
                custom_shader_idx.is_some_and(|si| custom_shaders[si].blend != CustomBlend::Opaque);
            let blend =
                mat["alphaMode"].s().ok() == Some("BLEND") || erosion_image.is_some() || cs_blend;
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
                finish,
                blend,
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
        let sources = sources.into_iter().collect::<Vec<_>>();
        let mut cursor = 0;
        while cursor < sources.len() {
            let capacity = (remaining - bytes_used) / (4 * limit * limit);
            if capacity == 0 {
                return Err(
                    format!("decoded textures exceed {} MiB", (remaining >> 20).max(64)).into(),
                );
            }
            let count = capacity
                .min(crate::system::threads())
                .min(sources.len() - cursor);
            crate::parallel::ordered(
                count,
                limit * limit * 4 + 12_000_000,
                |i| Texture::decode(sources[cursor + i].1, limit),
                |i, t| {
                    bytes_used += t.rgba.len();
                    images.insert(sources[cursor + i].0, t);
                    Ok(())
                },
            )?;
            cursor += count;
        }
        let mut extra_budget = remaining.saturating_sub(bytes_used);
        for (path_str, eid) in extra_paths {
            let tex =
                Texture::decode_png(std::path::Path::new(&path_str), limit, &mut extra_budget)?;
            images.insert(eid, tex);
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
                .paints
                .iter()
                .map(|p| p.uv.iter().map(|v| v.len() * 16).sum::<usize>())
                .sum::<usize>()
    }
    pub fn texture_bytes(&self) -> usize {
        self.images.values().map(|t| t.rgba.len()).sum()
    }
    pub fn count(&self) -> usize {
        self.images.len()
    }
    #[allow(dead_code)]
    pub fn pixel(&self, id: usize, tri: [usize; 3], v: f64, q: f64, shade: f64) -> Option<[u8; 3]> {
        self.pixel_rgba(id, tri, v, q, shade).map(|(rgb, _)| rgb)
    }
    pub fn is_blend(&self, id: usize) -> bool {
        self.paints[id].blend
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
    pub fn opaque(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> bool {
        self.opaque_eval(id, tri, v, q, &FrameMatMod::default(), [1.0; 4], true)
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
            alpha.clamp(0.0, 1.0),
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
        if let Some(me) = mm.emissive {
            surface.emission = me;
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
    fn translucent_over() {
        let mut d = [0, 100, 200];
        over(&mut d, [240, 90, 0], 0.25);
        assert_eq!(d, [60, 98, 150]);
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
