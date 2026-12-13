//! Emitter lights (`vfx_particles[i].light`): local lights that follow a burst, the alive particles or
//! a bolt, baked per frame after `simulate` and capped against the static lights by `light_budget`.
use super::{Clock, Effects, Emitter, HDR, Kind, Particle};
use crate::{R, color, fail, json::J, math::V};

/// One local light an emitter adds to one frame; `LocalLight::emitter` converts it.
#[derive(Clone)]
pub struct EmitterLight {
    pub pos: V,
    pub color: V,
    pub intensity: f64,
    pub range: f64,
    pub scatter: f64,
    /// Line light: unit axis and length in metres, centred on `pos`.
    pub segment: Option<(V, f64)>,
    pub cast_shadows: bool,
    /// Request path of the emitter, `vfx_particles[i]`.
    pub path: String,
}

#[derive(Clone, Copy)]
enum Follow {
    /// At each burst origin: I = intensity·exp(−age/decay_s).
    Flash { decay_s: f64 },
    /// E(f) = Σ_alive luma(rgb)·alpha·r²; normalize by a fixed reference or the simulated peak.
    Emission,
    /// Bolt: a line light from start to end, I = intensity·alpha.
    Segment,
}

#[derive(Clone, Copy)]
pub(super) struct LightSpec {
    intensity: f64,
    range: f64,
    scatter: f64,
    reference_energy: Option<f64>,
    follow: Follow,
    /// None: the particles' colour scaled to max channel 1.
    color: Option<V>,
    cast_shadows: bool,
    /// floor_y + floor_lift_m: the lowest light height.
    min_y: f64,
}
impl LightSpec {
    /// None without `light`. Call once per emitter: a `decay_s` the follow mode does not read is
    /// reported as `adjusted`.
    pub(super) fn parse(
        e: &J,
        path: &str,
        kind: Kind,
        life_s: f64,
        floor_y: f64,
    ) -> R<Option<Self>> {
        let j = &e["light"];
        if *j == J::Null {
            return Ok(None);
        }
        let at = format!("{path}.light");
        let bolt = matches!(kind, Kind::Bolt(_));
        let follow = match &j["follow"] {
            J::Null if bolt => Follow::Segment,
            J::Null => Follow::Emission,
            f => match f.s()? {
                "flash" => Follow::Flash {
                    decay_s: j["decay_s"].opt_f(life_s / 3.)?,
                },
                "emission" => Follow::Emission,
                "segment" if bolt => Follow::Segment,
                "segment" => {
                    return fail(&format!(
                        "{at}.follow: segment runs from a bolt's start to its end, kind {} has none; accepted: flash, emission",
                        kind.name()
                    ));
                }
                other => {
                    return fail(&format!(
                        "{at}.follow: unknown '{other}'; expected flash, emission or segment"
                    ));
                }
            },
        };
        match follow {
            Follow::Flash { decay_s } if decay_s <= 0. => {
                return fail(&format!(
                    "{at}.decay_s: {decay_s}; expected > 0 seconds (default life_s/3)"
                ));
            }
            Follow::Emission | Follow::Segment if j["decay_s"] != J::Null => {
                crate::system::adjusted(
                    &format!("{at}.decay_s"),
                    j["decay_s"].clone(),
                    J::Null,
                    "ignored_by_follow",
                );
            }
            _ => {}
        }
        let intensity = j["intensity"].opt_f(1.)?;
        if intensity < 0. {
            return fail(&format!("{at}.intensity: {intensity}; expected >= 0"));
        }
        let range = j["range"].opt_f(5.)?;
        if range <= 0. {
            return fail(&format!("{at}.range: {range}; expected > 0 metres"));
        }
        let scatter = j["scatter"].opt_f(0.)?;
        if !(0.0..=2.0).contains(&scatter) {
            return fail(&format!("{at}.scatter: {scatter}; expected 0..=2"));
        }
        let reference_energy = match &j["reference_energy"] {
            J::Null => None,
            _ if !matches!(follow, Follow::Emission) => {
                return fail(&format!("{at}.reference_energy: requires follow emission"));
            }
            v => {
                let energy = v.f()?;
                if energy <= 0. {
                    return fail(&format!("{at}.reference_energy: {energy}; expected > 0"));
                }
                Some(energy)
            }
        };
        let color = match &j["color"] {
            J::Null => None,
            c => Some(V::from(color::parse(c, HDR, &format!("{at}.color"))?)),
        };
        Ok(Some(Self {
            intensity,
            range,
            scatter,
            reference_energy,
            follow,
            color,
            cast_shadows: match &j["cast_shadows"] {
                J::Null => false,
                c => c.flag()?,
            },
            min_y: floor_y + j["floor_lift_m"].opt_f(0.05)?,
        }))
    }
    pub(super) fn flashes(&self) -> bool {
        matches!(self.follow, Follow::Flash { .. })
    }
}

/// Start of one burst of an emitter whose light flashes; `origin` indexes `Effects::points`
/// (attached emitters), else `pos`.
pub(super) struct Burst {
    pub(super) emitter: usize,
    /// World seconds.
    pub(super) time: f64,
    pub(super) pos: V,
    pub(super) origin: Option<usize>,
}

#[derive(Default)]
pub(super) struct Lights {
    pub(super) bursts: Vec<Burst>,
    /// Per simulated frame (index like `Effects::frames`): emitter and light, before the budget.
    frames: Vec<Vec<(usize, EmitterLight)>>,
    /// Emitters `light_budget` removed, ascending.
    dropped: Vec<usize>,
}

impl Effects {
    /// Bakes the lights of every simulated frame from the particles; no work when no emitter has a
    /// light. A light below 1e-3 of its emitter's intensity is omitted.
    pub(super) fn bake_lights(&mut self, start: usize, fps: f64, clock: &Clock) {
        if self.emitters.iter().all(|e| e.light.is_none()) {
            return;
        }
        let times: Vec<f64> = (0..self.frames.len())
            .map(|i| clock.world_at((start + i) as f64 / fps))
            .collect();
        let mut frames: Vec<Vec<(usize, EmitterLight)>> = vec![Vec::new(); self.frames.len()];
        for (k, e) in self.emitters.iter().enumerate() {
            let Some(spec) = e.light else {
                continue;
            };
            let mut put =
                |i: usize, pos: V, color: V, intensity: f64, segment: Option<(V, f64)>| {
                    if intensity > 0. && intensity >= 1e-3 * spec.intensity {
                        frames[i].push((
                            k,
                            EmitterLight {
                                pos: V(pos.0, pos.1.max(spec.min_y), pos.2),
                                color: spec.color.unwrap_or(color),
                                intensity,
                                range: spec.range,
                                scatter: spec.scatter,
                                segment,
                                cast_shadows: spec.cast_shadows,
                                path: e.path.clone(),
                            },
                        ));
                    }
                };
            match spec.follow {
                Follow::Flash { decay_s } => {
                    let color = max_one(e.life_sample(0.).1);
                    for b in self.lights.bursts.iter().filter(|b| b.emitter == k) {
                        let pos = b.origin.map_or(b.pos, |o| self.points[o].pos);
                        for (i, t) in times.iter().enumerate() {
                            let age = t - b.time;
                            if age >= 0. {
                                put(i, pos, color, spec.intensity * (-age / decay_s).exp(), None);
                            }
                        }
                    }
                }
                Follow::Emission => {
                    let sums: Vec<Option<(f64, V, V)>> = self
                        .frames
                        .iter()
                        .zip(&times)
                        .map(|(ps, &time)| {
                            emission(
                                e,
                                ps.iter().filter(|p| p.emitter == k),
                                spec.reference_energy.map(|_| time),
                            )
                        })
                        .collect();
                    let reference = spec
                        .reference_energy
                        .unwrap_or_else(|| sums.iter().flatten().map(|s| s.0).fold(0., f64::max));
                    for (i, s) in sums.into_iter().enumerate() {
                        if let Some((energy, centroid, rgb)) = s {
                            put(
                                i,
                                centroid,
                                max_one(rgb),
                                spec.intensity * energy / reference,
                                None,
                            );
                        }
                    }
                }
                Follow::Segment => {
                    if let Kind::Bolt(bolt) = e.kind {
                        for (i, ps) in self.frames.iter().enumerate() {
                            for p in ps.iter().filter(|p| p.emitter == k) {
                                let end = bolt
                                    .target
                                    .map_or_else(|| p.pos + V::from(bolt.direction), V::from);
                                let d = end - p.pos;
                                let (_, c, alpha) = look(e, p, None);
                                put(
                                    i,
                                    (p.pos + end) * 0.5,
                                    max_one(c),
                                    spec.intensity * alpha,
                                    (d.len() > 0.).then(|| (d.unit(), d.len())),
                                );
                            }
                        }
                    }
                }
            }
        }
        self.lights.frames = frames;
    }

    /// Drops whole emitters so that, with `static_lights` request lights, no frame passes the GPU's
    /// local-light cap; each dropped emitter is one `adjusted` row. Runs on the job thread.
    pub fn light_budget(&mut self, static_lights: usize) {
        let room = crate::gpu::MAX_LOCAL_LIGHTS.saturating_sub(static_lights);
        let lit: Vec<Vec<(usize, f64)>> = self
            .lights
            .frames
            .iter()
            .map(|f| f.iter().map(|(k, l)| (*k, l.intensity)).collect())
            .collect();
        self.lights.dropped = over_budget(&lit, room);
        for &k in &self.lights.dropped {
            let e = &self.emitters[k];
            if let Some(spec) = e.light {
                crate::system::adjusted(
                    &format!("{}.light", e.path),
                    J::Num(spec.intensity),
                    J::Num(0.),
                    "light_cap",
                );
            }
        }
    }

    /// Lights of frame index `i` (as in `draw`) the budget kept.
    pub fn lights_at(&self, i: usize) -> Vec<EmitterLight> {
        self.lights
            .frames
            .get(i)
            .into_iter()
            .flatten()
            .filter(|(k, _)| !self.lights.dropped.contains(k))
            .map(|(_, l)| l.clone())
            .collect()
    }

    /// Frame index and intensity of the emitter's strongest light (first frame on ties), before the
    /// budget: the `light_peak` row value.
    pub(super) fn light_peak(&self, emitter: usize) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, f) in self.lights.frames.iter().enumerate() {
            for (_, l) in f.iter().filter(|(k, _)| *k == emitter) {
                if best.is_none_or(|b| l.intensity > b.1) {
                    best = Some((i, l.intensity));
                }
            }
        }
        best
    }
}

/// Fixed-reference lights use the sprite's jitter and world-time fade. Legacy lights sample life only.
fn look(e: &Emitter, p: &Particle, time: Option<f64>) -> (f64, V, f64) {
    let (r, c, a) = if time.is_some() {
        e.sample(p)
    } else {
        e.life_sample(p.u)
    };
    let r = match e.kind {
        Kind::Mesh(mp) => mp.scale_range[0] + (mp.scale_range[1] - mp.scale_range[0]) * p.scale_u,
        _ => r,
    };
    (r, c, e.paint.opacity * a * time.map_or(1., |t| e.fade(t)))
}

/// (Σw, w-weighted centroid, w-weighted rgb) with w = luma(rgb)·alpha·r²; None when nothing emits.
fn emission<'p>(
    e: &Emitter,
    ps: impl Iterator<Item = &'p Particle>,
    time: Option<f64>,
) -> Option<(f64, V, V)> {
    let (mut sum, mut at, mut rgb) = (0., V::default(), V::default());
    for p in ps {
        let (r, c, alpha) = look(e, p, time);
        let w = (0.2126 * c.0 + 0.7152 * c.1 + 0.0722 * c.2) * alpha * r * r;
        sum += w;
        at = at + p.pos * w;
        rgb = rgb + c * w;
    }
    (sum > 0.).then(|| (sum, at * (1. / sum), rgb * (1. / sum)))
}

/// `c` scaled so its largest channel is 1; white when black.
fn max_one(c: V) -> V {
    let m = c.0.max(c.1).max(c.2);
    if m > 0. { c * (1. / m) } else { V(1., 1., 1.) }
}

/// Emitters to drop so that no frame holds more than `room` lights. While a frame is over, the
/// emitter with the lowest peak intensity among those lit on an over-full frame goes (on equal
/// peaks the later emitter). Ascending.
fn over_budget(frames: &[Vec<(usize, f64)>], room: usize) -> Vec<usize> {
    let mut peak = std::collections::BTreeMap::new();
    for &(k, i) in frames.iter().flatten() {
        let p: &mut f64 = peak.entry(k).or_insert(0.);
        *p = p.max(i);
    }
    let mut dropped: Vec<usize> = Vec::new();
    loop {
        let mut weakest: Option<(f64, usize)> = None;
        for f in frames {
            let kept: Vec<usize> = f
                .iter()
                .map(|l| l.0)
                .filter(|k| !dropped.contains(k))
                .collect();
            if kept.len() <= room {
                continue;
            }
            for k in kept {
                let c = (peak[&k], k);
                if weakest.is_none_or(|w| c.0 < w.0 || (c.0 == w.0 && c.1 > w.1)) {
                    weakest = Some(c);
                }
            }
        }
        match weakest {
            Some((_, k)) => dropped.push(k),
            None => break,
        }
    }
    dropped.sort_unstable();
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_three_lights_drop_the_weakest_one() {
        let frame: Vec<(usize, f64)> = (0..33).map(|k| (k, 1. + k as f64)).collect();
        let frames = [frame];
        assert_eq!(over_budget(&frames, 32), [0]);
        assert_eq!(over_budget(&frames, 31), [0, 1]);
        assert!(over_budget(&frames, 33).is_empty());
    }

    #[test]
    fn only_emitters_on_full_frames_are_dropped() {
        // emitter 3 is the weakest overall but never on an over-full frame
        let frames = vec![vec![(0, 5.), (1, 1.), (2, 3.)], vec![(2, 3.), (3, 0.5)]];
        assert_eq!(over_budget(&frames, 2), [1]);
        assert_eq!(over_budget(&frames, 0), [0, 1, 2, 3]);
    }

    #[test]
    fn several_lights_of_one_emitter_count_each() {
        // two flash bursts of emitter 1 overlap on frame 0
        let frames = vec![vec![(0, 4.), (1, 2.), (1, 1.)]];
        assert_eq!(over_budget(&frames, 2), [1]);
        assert_eq!(over_budget(&frames, 1), [1]);
        // equal peaks: the later emitter goes first
        assert_eq!(over_budget(&[vec![(0, 2.), (1, 2.)]], 1), [1]);
    }

    #[test]
    fn colour_scales_to_max_channel_one() {
        assert_eq!(max_one(V(2., 1., 0.5)).a(), [1., 0.5, 0.25]);
        assert_eq!(max_one(V::default()).a(), [1., 1., 1.]);
    }

    #[test]
    fn light_defaults_and_field_errors() -> R<()> {
        let parse = |s: &str| -> R<Option<LightSpec>> {
            LightSpec::parse(
                &crate::json::parse(s.as_bytes())?,
                "vfx_particles[2]",
                Kind::Sparks,
                0.6,
                0.,
            )
        };
        let spec = parse(r#"{"light":{}}"#)?.ok_or("light")?;
        assert!(matches!(spec.follow, Follow::Emission));
        assert_eq!((spec.reference_energy, spec.scatter), (None, 0.));
        assert_eq!(
            (spec.intensity, spec.range, spec.cast_shadows),
            (1., 5., false)
        );
        assert!((spec.min_y - 0.05).abs() < 1e-12);
        let flash = parse(r#"{"light":{"follow":"flash","intensity":4}}"#)?.ok_or("light")?;
        assert!(matches!(flash.follow, Follow::Flash { decay_s } if (decay_s - 0.2).abs() < 1e-12));
        assert!(parse(r#"{}"#)?.is_none());
        let err = |s: &str| parse(s).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            err(r#"{"light":{"follow":"segment"}}"#)
                .starts_with("vfx_particles[2].light.follow: segment")
        );
        assert!(err(r#"{"light":{"range":0}}"#).starts_with("vfx_particles[2].light.range: 0"));
        for light in [r#"{"scatter":-1}"#, r#"{"scatter":2.01}"#] {
            assert!(
                err(&format!(r#"{{"light":{light}}}"#))
                    .starts_with("vfx_particles[2].light.scatter:")
            );
        }
        for light in [
            r#"{"reference_energy":0}"#,
            r#"{"follow":"flash","reference_energy":1}"#,
        ] {
            assert!(
                err(&format!(r#"{{"light":{light}}}"#))
                    .starts_with("vfx_particles[2].light.reference_energy:")
            );
        }
        assert!(
            err(r#"{"light":{"follow":"flash","decay_s":0}}"#)
                .starts_with("vfx_particles[2].light.decay_s: 0")
        );
        Ok(())
    }
}
