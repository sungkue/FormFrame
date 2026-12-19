use super::*;
use std::{collections::BTreeSet, sync::Arc};

// Normalize a rotationally symmetric Type C luminaire. The authored intensity
// remains the peak. CPU and GPU interpolate the same six-degree samples.
fn read_ies(file: &str) -> R<[f32; 16]> {
    if std::fs::metadata(file)?.len() > 2 << 20 {
        return fail("IES file exceeds 2 MiB");
    }
    let text = std::fs::read_to_string(file)?;
    let mut lines = text.lines();
    if !lines.any(|s| s.trim().eq_ignore_ascii_case("TILT=NONE")) {
        return fail("IES requires TILT=NONE");
    }
    let values = lines
        .flat_map(|line| line.split(|c: char| c == ',' || c.is_ascii_whitespace()))
        .filter(|v| !v.is_empty())
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() < 18
        || !values.iter().all(|x| x.is_finite())
        || values[2] <= 0.
        || values[4] != 1.
        || values[5] != 1.
        || values[3].fract() != 0.
        || !(2.0..=4096.0).contains(&values[3])
    {
        return fail(
            "IES requires one Type C horizontal plane, positive multiplier and 2..4096 vertical angles",
        );
    }
    let n = values[3] as usize;
    if values.len() != 14 + 2 * n || values[13 + n] != 0. {
        return fail("IES expected one horizontal angle at 0 degrees and one candela column");
    }
    let a = &values[13..13 + n];
    let c = &values[14 + n..];
    let peak = c.iter().copied().fold(0., f64::max);
    if a[0] != 0.
        || a[n - 1] < 90.
        || a[n - 1] > 180.
        || a.windows(2).any(|w| w[0] >= w[1])
        || peak == 0.
        || c.iter().any(|&x| x < 0.)
    {
        return fail(
            "IES needs increasing angles spanning 0..90 and nonnegative candela with a positive peak",
        );
    }
    Ok(std::array::from_fn(|i| {
        let deg = 6. * i as f64;
        let b = a.partition_point(|&v| v < deg).max(1);
        let t = (deg - a[b - 1]) / (a[b] - a[b - 1]);
        ((c[b - 1] * (1. - t) + c[b] * t) / peak) as f32
    }))
}

#[derive(Clone)]
pub struct LocalLight {
    pub(crate) ies: Option<[f32; 16]>,
    id: Option<Arc<str>>,
    pos: V,
    color: V,
    intensity: f64,
    range: f64,
    dir: V,
    cone: Option<[f64; 2]>,
    axis: V,
    length: f64,
    cast_shadows: bool,
    shadow_size: usize,
    scatter: f64,
    pub(crate) glow: [f64; 2],
}

impl LocalLight {
    /// The point light (or, with `segment`, the line light of `length` along `axis` centred on `pos`) an
    /// effect emitter casts this frame; it is identified by the emitter's request path.
    pub(crate) fn emitter(l: &crate::vfx::EmitterLight) -> Self {
        let (axis, length) = l.segment.unwrap_or((V(0., 0., 1.), 0.));
        Self {
            ies: None,
            id: Some(Arc::from(l.path.as_str())),
            pos: l.pos,
            color: l.color,
            intensity: l.intensity,
            range: l.range,
            dir: -V::Y,
            cone: None,
            axis,
            length,
            cast_shadows: l.cast_shadows,
            shadow_size: 256,
            scatter: l.scatter,
            glow: [1.35, 0.],
        }
    }
    pub fn pos(&self) -> V {
        self.pos
    }
    pub fn intensity(&self) -> f64 {
        self.intensity
    }
    pub fn range(&self) -> f64 {
        self.range
    }
    pub fn dir(&self) -> V {
        self.dir
    }
    pub fn cone(&self) -> Option<[f64; 2]> {
        self.cone
    }
    pub fn cast_shadows(&self) -> bool {
        self.cast_shadows
    }
    pub fn shadow_size(&self) -> usize {
        self.shadow_size
    }
    pub fn scatter(&self) -> f64 {
        self.scatter
    }
    pub(crate) fn color(&self) -> V {
        self.color
    }
    pub(crate) fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
    pub(crate) fn is_spot(&self) -> bool {
        self.cone.is_some()
    }
    pub(crate) fn set_intensity(&mut self, v: f64) {
        self.intensity = v.max(0.);
    }
    pub(crate) fn set_color(&mut self, c: V) {
        self.color = V(c.0.max(0.), c.1.max(0.), c.2.max(0.));
    }
    pub(crate) fn axis(&self) -> V {
        self.axis
    }
    pub(crate) fn length(&self) -> f64 {
        self.length
    }
    pub fn incident_surface(&self, p: V, r: V, rough_a: f64) -> Option<(V, V, V, f64)> {
        if self.length <= 0. {
            let (l, radiance) = self.incident(p)?;
            return Some((l, l, radiance, 1.));
        }
        let half = self.axis * (0.5 * self.length);
        let a = self.pos - half;
        let b = self.pos + half;
        let ab = b - a;
        let ab2 = ab.dot(ab).max(1e-8);
        let td = ((p - a).dot(ab) / ab2).clamp(0., 1.);
        let p_diff = a + ab * td;
        let delta = p_diff - p;
        let d2 = delta.dot(delta);
        let t = d2 / self.range.powi(2);
        if t >= 1. || d2 < 1e-16 || self.intensity == 0. {
            return None;
        }
        let l_diff = delta * (1. / d2.sqrt());
        let mut attenuation = (1. - t * t).powi(2) / d2.max(1e-4);
        if let Some([inner, outer]) = self.cone {
            let cosine = self.dir.dot(-l_diff);
            if cosine < outer {
                return None;
            }
            if cosine < inner {
                let u = (cosine - outer) / (inner - outer);
                attenuation *= u * u * (3. - 2. * u);
            }
        }
        // Karis UE4 representative-point approximation on the line segment for specular highlight.
        let l0 = a - p;
        let r_dot_ab = r.dot(ab);
        let denom = (ab2 - r_dot_ab * r_dot_ab).max(1e-6);
        let ts = ((r_dot_ab * r.dot(l0) - l0.dot(ab)) / denom).clamp(0., 1.);
        let p_spec = a + ab * ts;
        let spec_vec = p_spec - p;
        let spec_d = spec_vec.len().max(1e-4);
        let l_spec = spec_vec * (1. / spec_d);
        let a_prime = (rough_a + (0.045 / (2. * spec_d)).min(0.35)).min(1.);
        let spec_norm = (rough_a / a_prime).powi(2).clamp(0.18, 1.);
        Some((
            l_diff,
            l_spec,
            self.color * (self.intensity * attenuation),
            spec_norm,
        ))
    }
    pub fn incident(&self, p: V) -> Option<(V, V)> {
        let delta = self.pos - p;
        let d2 = delta.dot(delta);
        let t = d2 / self.range.powi(2);
        if t >= 1. || d2 < 1e-16 || self.intensity == 0. {
            return None;
        }
        let l = delta * (1. / d2.sqrt());
        let mut attenuation = (1. - t * t).powi(2) / d2.max(1e-4);
        if let Some([inner, outer]) = self.cone {
            let cosine = self.dir.dot(-l);
            if cosine < outer {
                return None;
            }
            if cosine < inner {
                let u = (cosine - outer) / (inner - outer);
                attenuation *= u * u * (3. - 2. * u);
            }
        }
        if let Some(samples) = self.ies {
            let x = self.dir.dot(-l).clamp(0., 1.).acos().to_degrees() / 6.;
            let i = (x as usize).min(14);
            let t = x - i as f64;
            attenuation *= samples[i] as f64 * (1. - t) + samples[i + 1] as f64 * t;
        }
        Some((l, self.color * (self.intensity * attenuation)))
    }
    fn patch(&mut self, j: &J) -> R<()> {
        for (field, value) in [
            ("pos", &mut self.pos),
            ("color", &mut self.color),
            ("dir", &mut self.dir),
            ("axis", &mut self.axis),
        ] {
            if j[field] != J::Null {
                *value = j[field].numbers::<3>()?.into();
            }
        }
        self.dir = self.dir.unit();
        self.axis = self.axis.unit();
        self.range = j["range"].opt_f(self.range)?;
        self.intensity = j["intensity"].opt_f(self.intensity)?;
        self.length = j["length"].opt_f(self.length)?;
        if j["cast_shadows"] != J::Null {
            self.cast_shadows = j["cast_shadows"].flag()?;
        }
        self.shadow_size = j["shadow_size"].opt_u(self.shadow_size)?;
        self.scatter = j["scatter"].opt_f(self.scatter)?;
        if j["glow"] != J::Null {
            let g = &j["glow"];
            g.obj()?;
            let radius = g["radius"].opt_f(1.35)?;
            let gain = g["intensity"].opt_f(0.51)?;
            if self.cone.is_some()
                || !(0.001..=100.).contains(&radius)
                || !(0.0..=16.).contains(&gain)
            {
                return fail("point_lights.glow requires radius 0.001..100 m, intensity 0..16");
            }
            self.glow = [radius, gain];
        }
        if self.dir.len() < 0.99
            || self.axis.len() < 0.99
            || self.range <= 0.
            || self.intensity < 0.
            || self.length < 0.
            || self.color.a().iter().any(|&c| c < 0.)
            || !(64..=1024).contains(&self.shadow_size)
            || !(0.0..=2.0).contains(&self.scatter)
        {
            return fail("invalid local light parameters");
        }
        Ok(())
    }
}
struct Attachment {
    actor: Option<usize>,
    bone: Option<String>,
    offset: V,
    target: Option<V>,
}
type LightKeyFrame = (usize, J, Vec<LocalLight>);

pub struct LocalLights {
    base: Vec<LocalLight>,
    attachments: Vec<Attachment>,
    keys: Vec<LightKeyFrame>,
}
impl LocalLights {
    pub fn parse(j: &J) -> R<Self> {
        let mut base = Vec::new();
        let mut attachments = Vec::new();
        let mut bounds = [0; 3];
        let fields = ["point_lights", "spot_lights"];
        let actor_count = usize::from(j["model"] != J::Null) + j["actors"].list()?.len();
        for (kind, name) in fields.iter().enumerate() {
            let mut ids = BTreeSet::new();
            for entry in j[name].list()? {
                entry.obj()?;
                let id = if entry["id"] == J::Null {
                    None
                } else {
                    let id = entry["id"].s()?;
                    if id.is_empty() || !ids.insert(id) {
                        return fail("local light ids must be nonempty and unique per type");
                    }
                    Some(Arc::from(id))
                };
                let ies = entry["ies"].s().ok().map(read_ies).transpose()?;
                let cone = if kind == 1 {
                    let outer = entry["outer_deg"].opt_f(if ies.is_some() { 90. } else { 35. })?;
                    let inner = entry["inner_deg"].opt_f(if ies.is_some() {
                        outer
                    } else {
                        outer.min(20.)
                    })?;
                    if !(0.0..=90.).contains(&outer)
                        || outer == 0.
                        || !(0.0..=outer).contains(&inner)
                    {
                        return fail(
                            "spot lights require 0 <= inner_deg <= outer_deg <= 90 and outer_deg > 0",
                        );
                    }
                    Some([inner, outer].map(|a| a.to_radians().cos()))
                } else {
                    None
                };
                let mut light = LocalLight {
                    ies,
                    id,
                    pos: V::default(),
                    color: [1.; 3].into(),
                    intensity: 1.,
                    range: 5.,
                    dir: -V::Y,
                    cone,
                    axis: V(0., 0., 1.),
                    length: 0.,
                    cast_shadows: false,
                    shadow_size: if cone.is_some() { 512 } else { 256 },
                    scatter: 0.,
                    glow: [1.35, 0.],
                };
                light.patch(entry)?;
                let bone = (entry["attach_bone"] != J::Null)
                    .then(|| entry["attach_bone"].s().map(str::to_owned))
                    .transpose()?;
                let actor = if entry["attach_actor"] != J::Null || bone.is_some() {
                    let index = entry["attach_actor"].opt_u(0)?;
                    if index >= actor_count {
                        return fail("local light attach_actor out of range");
                    }
                    Some(index)
                } else {
                    None
                };
                let offset = if entry["offset"] == J::Null {
                    V::default()
                } else {
                    entry["offset"].numbers::<3>()?.into()
                };
                let target: Option<V> = if entry["target"] != J::Null {
                    if entry["dir"] != J::Null {
                        return fail("spot light accepts dir or target");
                    }
                    Some(entry["target"].numbers::<3>()?.into())
                } else {
                    None
                };
                if actor.is_none()
                    && target.is_some_and(|t| (t - (light.pos + offset)).len() < 1e-12)
                {
                    return fail("spot light target coincides with position");
                }
                base.push(light);
                attachments.push(Attachment {
                    actor,
                    bone,
                    offset,
                    target,
                });
            }
            bounds[kind + 1] = base.len();
        }
        let mut keys = vec![];
        let mut current = base.clone();
        for k in j["light_keys"].list()? {
            if base.is_empty() && fields.iter().all(|name| k[name] == J::Null) {
                continue;
            }
            for (kind, name) in fields.iter().enumerate() {
                let group_len = bounds[kind + 1] - bounds[kind];
                let mut seen = BTreeSet::new();
                for (index, patch) in k[name].list()?.iter().enumerate() {
                    let i = if patch["id"] == J::Null {
                        index
                    } else {
                        let id = patch["id"].s()?;
                        current[bounds[kind]..bounds[kind + 1]]
                            .iter()
                            .position(|l| l.id.as_deref() == Some(id))
                            .ok_or("unknown keyed local light id")?
                    };
                    if !seen.insert(i) {
                        return fail("duplicate local light key");
                    }
                    if i >= group_len {
                        return fail("local light key index out of range");
                    }
                    if patch["dir"] != J::Null
                        && attachments
                            .get(bounds[kind] + i)
                            .is_some_and(|a| a.target.is_some())
                    {
                        return fail("cannot key dir on target-driven spot light");
                    }
                    current[bounds[kind] + i].patch(patch)?;
                }
            }
            keys.push((k["frame"].u()?, k["curve"].clone(), current.clone()));
        }
        Ok(Self {
            base,
            attachments,
            keys,
        })
    }
    pub fn resolve(
        &self,
        frame: usize,
        mut transform: impl FnMut(usize, Option<&str>) -> R<M>,
    ) -> R<Vec<LocalLight>> {
        let next = self.keys.partition_point(|(f, _, _)| *f <= frame);
        let (start, curve, mut result) = next.checked_sub(1).map_or_else(
            || (0, &J::Null, self.base.clone()),
            |i| {
                let (f, c, lights) = &self.keys[i];
                (*f, c, lights.clone())
            },
        );
        if let Some((end, _, goal)) = self.keys.get(next) {
            let u = crate::timeline::ease(curve, (frame - start) as f64 / (*end - start) as f64)?;
            for (l, r) in result.iter_mut().zip(goal.iter()) {
                l.pos = l.pos.lerp(r.pos, u);
                l.color = l.color.lerp(r.color, u);
                l.dir = Q::default()
                    .slerp(Q::arc(l.dir, r.dir), u)
                    .rot(l.dir)
                    .unit();
                l.axis = Q::default()
                    .slerp(Q::arc(l.axis, r.axis), u)
                    .rot(l.axis)
                    .unit();
                l.range += (r.range - l.range) * u;
                l.intensity += (r.intensity - l.intensity) * u;
                l.length += (r.length - l.length) * u;
                l.scatter += (r.scatter - l.scatter) * u;
                for (v, target) in l.glow.iter_mut().zip(r.glow) {
                    *v += (target - *v) * u;
                }
            }
        }
        for (l, a) in result.iter_mut().zip(&self.attachments) {
            l.pos = l.pos + a.offset;
            if let Some(actor) = a.actor {
                let m = transform(actor, a.bone.as_deref())?;
                l.pos = m.pt(l.pos);
                l.dir = m.dir(l.dir).unit();
                l.axis = m.dir(l.axis).unit();
            }
            if let Some(target) = a.target {
                l.dir = (target - l.pos).unit();
            }
            if l.cone.is_some() && l.dir.len() < 0.99 {
                return fail("degenerate resolved spot light direction");
            }
        }
        Ok(result)
    }
    pub fn write_track(lights: &[LocalLight], row: &mut J, unity: bool) {
        let v = |p: V| nums([p.0, p.1, if unity { -p.2 } else { p.2 }]);
        for light in lights {
            let mut value = obj([
                ("pos", v(light.pos)),
                ("color", nums(light.color.a())),
                ("intensity", J::Num(light.intensity)),
                ("range", J::Num(light.range)),
            ]);
            if let Some(id) = &light.id {
                value["id"] = st(id);
            }
            let key = if let Some([inner, outer]) = light.cone {
                value["dir"] = v(light.dir);
                value["inner_deg"] = J::Num(inner.acos().to_degrees());
                value["outer_deg"] = J::Num(outer.acos().to_degrees());
                "spot_lights"
            } else {
                "point_lights"
            };
            row[key].push(value).unwrap();
        }
    }
}

/// What the reflection environment shows besides the key light's glint.
#[derive(Clone, Copy)]
pub enum EnvSource {
    /// World-Y sky/ground gradient (top, bottom), scaled by the rig ambient.
    Gradient([V; 2]),
    /// A planetshine cap centred on the fill light (fill colour x intensity, independent of ambient) and,
    /// everywhere else, sky = ambient x 3: blue inside an atmosphere, black in vacuum where ambient ~ 0.
    /// The planet is placed by the fill direction, not by world Y, so it works in any camera frame.
    Vacuum,
}
impl EnvSource {
    pub const STUDIO: Self = Self::Gradient([V(0.48, 0.63, 0.86), V(0.22, 0.17, 0.13)]);
}

#[path = "lighting_prefilter.rs"]
mod prefilter;
#[derive(Clone)]
pub struct Environment {
    levels: Vec<(usize, usize, Vec<[f32; 3]>)>,
}
impl Environment {
    #[allow(dead_code)]
    pub(crate) fn levels(&self) -> &[(usize, usize, Vec<[f32; 3]>)] {
        &self.levels
    }
    pub(crate) fn sky(atmo: &crate::film::AtmosphereConfig, time: f32) -> Self {
        let (w, h) = (64, 32);
        let mut image = Vec::with_capacity(w * h);
        for y in 0..h {
            let lat = std::f64::consts::PI * (0.5 - (y as f64 + 0.5) / h as f64);
            for x in 0..w {
                let lon = std::f64::consts::TAU * ((x as f64 + 0.5) / w as f64 - 0.5);
                let dir = V(lon.cos() * lat.cos(), lat.sin(), lon.sin() * lat.cos());
                // Approximate ground bounce with diffuse earth reflectance; never mirror the sun disc.
                let sky = crate::film::atmosphere::probe(atmo, V(dir.0, dir.1.abs(), dir.2), time);
                let rgb = if dir.1 < 0. {
                    V(sky.0 * 0.23, sky.1 * 0.20, sky.2 * 0.16)
                } else {
                    sky
                };
                image.push(rgb.a().map(|c| c.max(0.) as f32));
            }
        }
        Self {
            levels: prefilter::ggx(w, h, image),
        }
    }
    pub(crate) fn blend(&self, b: &Self, t: f32) -> Self {
        let mut a = self.clone();
        if t > 0. {
            for ((_, _, dst), (_, _, src)) in a.levels.iter_mut().zip(&b.levels) {
                for (d, s) in dst.iter_mut().flatten().zip(src.iter().flatten()) {
                    *d += (*s - *d) * t;
                }
            }
        }
        a
    }
    pub(crate) fn into_levels(self) -> Vec<(usize, usize, Vec<[f32; 3]>)> {
        self.levels
    }
    pub fn new(rig: Lights, source: EnvSource) -> Self {
        let (mut w, mut h) = (64, 32);
        let mut image = Vec::with_capacity(w * h);
        for y in 0..h {
            let lat = std::f64::consts::PI * (0.5 - (y as f64 + 0.5) / h as f64);
            let hemi = (lat.sin() + 1.) * 0.5;
            for x in 0..w {
                let lon = std::f64::consts::TAU * ((x as f64 + 0.5) / w as f64 - 0.5);
                let d = V(lon.cos() * lat.cos(), lat.sin(), lon.sin() * lat.cos());
                let base: [f64; 3] = match source {
                    EnvSource::Gradient([top, bottom]) => {
                        let sky = bottom.lerp(top, hemi);
                        std::array::from_fn(|i| sky.a()[i] * rig.ambient.a()[i] * 3.)
                    }
                    EnvSource::Vacuum => {
                        // soft cap: full radiance within ~60 deg of the fill, zero past ~93 deg
                        let c = ((d.dot(rig.dir[1]) + 0.05) / 0.55).clamp(0., 1.);
                        let planet = c * c * (3. - 2. * c);
                        std::array::from_fn(|i| {
                            rig.color[1].a()[i] * rig.intensity[1] * planet
                                + rig.ambient.a()[i] * 3. * (1. - planet)
                        })
                    }
                };
                let moon =
                    rig.color[0] * (rig.intensity[0] * d.dot(rig.dir[0]).max(0.).powi(96) * 2.);
                image.push(std::array::from_fn(|i| (base[i] + moon.a()[i]) as f32));
            }
        }
        let mut levels = vec![(w, h, image)];
        while h > 1 {
            let pixels = &levels.last().unwrap().2;
            let mut mip = Vec::with_capacity(w * h / 4);
            for y in (0..h).step_by(2) {
                for x in (0..w).step_by(2) {
                    let k = y * w + x;
                    mip.push(std::array::from_fn(|i| {
                        (pixels[k][i] + pixels[k + 1][i] + pixels[k + w][i] + pixels[k + w + 1][i])
                            * 0.25
                    }));
                }
            }
            w /= 2;
            h /= 2;
            levels.push((w, h, mip));
        }
        Self { levels }
    }
    pub fn sample(&self, r: V, roughness: f64) -> V {
        let u = 0.5 + r.2.atan2(r.0) / std::f64::consts::TAU;
        let v = 0.5 - r.1.clamp(-1., 1.).asin() / std::f64::consts::PI;
        let level = roughness.clamp(0., 1.) * (self.levels.len() - 1) as f64;
        let sample = |l: usize| {
            let (w, h, pixels) = &self.levels[l];
            let x = u * *w as f64 - 0.5;
            let y = (v * *h as f64 - 0.5).clamp(0., (*h - 1) as f64);
            let a = (x.floor() as isize).rem_euclid(*w as isize) as usize;
            let b = (a + 1) % w;
            let row = |j: usize| {
                let p = |i: usize| V::from(pixels[j * w + i].map(f64::from));
                p(a).lerp(p(b), x - x.floor())
            };
            row(y as usize).lerp(row((y as usize + 1).min(h - 1)), y.fract())
        };
        sample(level as usize).lerp(
            sample((level as usize + 1).min(self.levels.len() - 1)),
            level.fract(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attached_spot_key_tracks_and_range() {
        let j=parse(br#"{"model":"actor.glb","point_lights":[{"id":"lamp","color":[0,2,0],"range":4}],"spot_lights":[{"id":"phone","attach_bone":"hand","offset":[0,0,1],"dir":[0,0,1],"outer_deg":30}],"light_keys":[{"frame":8,"point_lights":[{"id":"lamp","intensity":5}]}]}"#).unwrap();
        let lights = LocalLights::parse(&j)
            .unwrap()
            .resolve(4, |i, b| {
                assert_eq!((i, b), (0, Some("hand")));
                Ok(M([V(0., 0., -1.), V::Y, V(1., 0., 0.)], V(4., 0., 2.)))
            })
            .unwrap();
        let near = lights[0].incident(V::Y).unwrap().1;
        let far = lights[0].incident(V::Y * 2.).unwrap().1;
        assert!(near.1 > 4. * far.1 && far.1 > 0. && near.0 == 0. && near.2 == 0.);
        assert!(lights[0].incident(V::Y * 4.).is_none());
        assert!(lights[1].incident(V(6., 0., 2.)).is_some());
        assert!(lights[1].incident(V(5., 0., 3.)).is_none());
        let mut row = obj([]);
        LocalLights::write_track(&lights, &mut row, true);
        let point = &row["point_lights"].items().unwrap()[0];
        let spot = &row["spot_lights"].items().unwrap()[0];
        assert_eq!(point["intensity"].f().unwrap(), 3.);
        assert_eq!(spot["pos"].numbers::<3>().unwrap(), [5., 0., -2.]);
        assert_eq!(spot["dir"].numbers::<3>().unwrap(), [1., 0., 0.]);
    }
    #[test]
    fn reflected_moon_is_filtered_by_roughness() {
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.dir[0] = V(1., 0., 0.);
        rig.color[0] = V(0., 0., 2.);
        rig.ambient = V::default();
        let env = Environment::new(rig, EnvSource::STUDIO);
        let smooth = env.sample(rig.dir[0], 0.);
        let rough = env.sample(rig.dir[0], 1.);
        assert!(smooth.2 > 2. && smooth.2 > rough.2 * 4. && smooth.0 == 0.);
        assert!(env.sample(-rig.dir[0], 0.).2 < 0.001);
        let mut metal = crate::material::Surface::clay();
        metal.metal = 1.;
        metal.base = [1.; 3];
        metal.rough = 0.;
        let mirror = metal.shade(
            V::default(),
            rig.dir[0],
            rig.dir[0],
            -rig.dir[0],
            0.,
            Style::legacy(),
            Some(rig),
            &[],
            &[],
            &env,
        );
        metal.rough = 1.;
        let matte = metal.shade(
            V::default(),
            rig.dir[0],
            rig.dir[0],
            -rig.dir[0],
            0.,
            Style::legacy(),
            Some(rig),
            &[],
            &[],
            &env,
        );
        assert!(mirror[2] > matte[2] * 4. && mirror[0] == 0.);
    }
    #[test]
    fn local_lights_contribute_diffuse_and_specular() {
        let j=parse(br#"{"point_lights":[{"pos":[0,1,0],"color":[1,0,0]}],"spot_lights":[{"pos":[0,1,0],"color":[0,1,0]}]}"#).unwrap();
        let lights = LocalLights::parse(&j)
            .unwrap()
            .resolve(0, |_, _| unreachable!())
            .unwrap();
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.intensity = [0.; 3];
        rig.ambient = V::default();
        let env = Environment::new(rig, EnvSource::STUDIO);
        let shade = |s: &crate::material::Surface, eye| {
            s.shade(
                V::default(),
                V::Y,
                eye,
                V::Y,
                1.,
                Style::legacy(),
                Some(rig),
                &lights,
                &[],
                &env,
            )
        };
        let mut s = crate::material::Surface::clay();
        let clay = shade(&s, V::Y);
        assert!(clay[0] > 0.5 && clay[1] > 0.5 && clay[2] == 0.);
        s.metal = 1.;
        s.rough = 0.08;
        let gloss = shade(&s, V::Y);
        let edge = shade(&s, V(1., 0.1, 0.).unit());
        assert!(gloss[0] > edge[0] * 10. && gloss[1] > edge[1] * 10.);
    }

    #[test]
    fn point_glow_is_independent_and_bounded() {
        let j = parse(br#"{"point_lights":[{"intensity":0,"glow":{}},{}]}"#).unwrap();
        let lights = LocalLights::parse(&j)
            .unwrap()
            .resolve(0, |_, _| unreachable!())
            .unwrap();
        assert_eq!(lights[0].glow, [1.35, 0.51]);
        assert_eq!(lights[1].glow[1], 0.);
        let bad = parse(br#"{"point_lights":[{"glow":{"radius":0}}]}"#).unwrap();
        assert!(LocalLights::parse(&bad).is_err());
    }

    #[test]
    fn tube_light_elongates_specular_highlight_along_axis() {
        let j_pt =
            parse(br#"{"point_lights":[{"pos":[0,1,0],"color":[1,1,1],"range":6}]}"#).unwrap();
        let j_tube = parse(
            br#"{"point_lights":[{"pos":[0,1,0],"color":[1,1,1],"range":6,"axis":[0,0,1],"length":1.5}]}"#,
        )
        .unwrap();
        let pt_lights = LocalLights::parse(&j_pt)
            .unwrap()
            .resolve(0, |_, _| unreachable!())
            .unwrap();
        let tube_lights = LocalLights::parse(&j_tube)
            .unwrap()
            .resolve(0, |_, _| unreachable!())
            .unwrap();
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.intensity = [0.; 3];
        rig.ambient = V::default();
        let env = Environment::new(rig, EnvSource::STUDIO);
        let mut glossy = crate::material::Surface::clay();
        glossy.metal = 1.;
        glossy.rough = 0.08;
        let off_pt = glossy.shade(
            V(0., 0., 0.65),
            V::Y,
            V::Y,
            V::Y,
            1.,
            Style::legacy(),
            Some(rig),
            &pt_lights,
            &[],
            &env,
        );
        let off_tube = glossy.shade(
            V(0., 0., 0.65),
            V::Y,
            V::Y,
            V::Y,
            1.,
            Style::legacy(),
            Some(rig),
            &tube_lights,
            &[],
            &env,
        );
        assert!(off_tube[1] > off_pt[1] * 10.);
    }
    #[test]
    fn light_keys_carry_forward_omitted_local_lights() {
        let j = parse(
            br#"{
                "model":"actor.glb",
                "point_lights":[
                    {"id":"lampA","pos":[0,1,0],"color":[1,1,1],"range":4,"intensity":1.0},
                    {"id":"lampB","pos":[1,1,0],"color":[1,1,1],"range":4,"intensity":1.0}
                ],
                "light_keys":[
                    {"frame":0,"point_lights":[{"id":"lampA","intensity":8.0}]},
                    {"frame":20,"point_lights":[{"id":"lampB","intensity":9.0}]}
                ]
            }"#,
        )
        .unwrap();
        let ll = LocalLights::parse(&j).unwrap();
        let f10 = ll.resolve(10, |_, _| unreachable!()).unwrap();
        let f20 = ll.resolve(20, |_, _| unreachable!()).unwrap();
        assert!((f10[0].intensity - 8.0).abs() < 1e-6);
        assert!((f10[1].intensity - 5.0).abs() < 1e-6);
        assert!((f20[0].intensity - 8.0).abs() < 1e-6);
        assert!((f20[1].intensity - 9.0).abs() < 1e-6);
    }
    #[test]
    fn vacuum_environment_is_black_except_planetshine_and_glint() {
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.dir = [V(1., 0., 0.), V(0., -1., 0.), V(0., 0., 1.)];
        rig.color[1] = V(0.85, 0.45, 0.25);
        rig.intensity = [6., 0.5, 0.];
        rig.ambient = V(0.0004, 0.0004, 0.0004);
        let vacuum = Environment::new(rig, EnvSource::Vacuum);
        let planet = vacuum.sample(V(0., -1., 0.), 0.);
        for (got, want) in planet.a().into_iter().zip([0.425, 0.225, 0.125]) {
            assert!(
                (got - want).abs() < 0.02 * want,
                "planetshine {got} vs {want}"
            );
        }
        assert!(
            vacuum
                .sample(V(0., 1., 0.), 0.)
                .a()
                .iter()
                .all(|&c| c < 2e-3)
        );
        assert!(
            vacuum
                .sample(V(0., 0., -1.), 0.)
                .a()
                .iter()
                .all(|&c| c < 0.05)
        );
        assert!(vacuum.sample(rig.dir[0], 0.).0 > 5.);
        // inside an atmosphere the same environment shows the ambient sky opposite the planet
        rig.ambient = V(0.05, 0.08, 0.15);
        let sky = Environment::new(rig, EnvSource::Vacuum).sample(V(0., 1., 0.), 0.);
        for (got, want) in sky.a().into_iter().zip([0.15, 0.24, 0.45]) {
            assert!((got - want).abs() < 0.02 * want, "sky {got} vs {want}");
        }
        assert!(
            (Environment::new(rig, EnvSource::Vacuum)
                .sample(V(0., -1., 0.), 0.)
                .0
                - 0.425)
                .abs()
                < 0.01
        );
        let studio = Environment::new(rig, EnvSource::STUDIO).sample(V(0., 1., 0.), 0.);
        assert!(
            studio.2 > 0.3 && studio.2 > 2. * studio.0,
            "studio keeps its blue sky"
        );
    }
}
