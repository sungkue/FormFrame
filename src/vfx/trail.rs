//! Particle trails (`vfx_particles[i].trail`): a camera-facing strip through the positions one particle
//! had over the previous frames.
use super::Particle;
use crate::{R, fail, json::J, math::V};

/// Quad corners, strip parameter a at its two ends (0 head, 1 tail) and alpha factor (1 − a)^alpha_power.
pub(super) type Segment = ([V; 4], [f64; 2], [f64; 2]);

#[derive(Clone, Copy)]
pub(super) struct TrailSpec {
    /// History in output frames, length_s·fps; the strip reaches back ceil(span_f) frames.
    span_f: f64,
    /// Full width at the head, narrowing as 1 − a to 0 at the tail.
    width_m: f64,
    /// Catmull-Rom steps per frame of history.
    subdivisions: usize,
    alpha_power: f64,
}
impl TrailSpec {
    pub(super) fn parse(e: &J, path: &str, fps: f64) -> R<Option<Self>> {
        let j = &e["trail"];
        if *j == J::Null {
            return Ok(None);
        }
        let need = |k: &str| j[k].f().map_err(|err| format!("{path}.trail.{k}: {err}"));
        let length_s = need("length_s")?;
        let spec = Self {
            span_f: length_s * fps,
            width_m: need("width_m")?,
            subdivisions: j["subdivisions"].opt_u(4)?,
            alpha_power: j["alpha_power"].opt_f(1.5)?,
        };
        let bad = if length_s <= 0. {
            Some(("length_s", length_s, "> 0 seconds"))
        } else if spec.width_m < 0. {
            Some(("width_m", spec.width_m, ">= 0 metres"))
        } else if spec.subdivisions == 0 {
            Some(("subdivisions", 0., ">= 1"))
        } else if spec.alpha_power < 0. {
            Some(("alpha_power", spec.alpha_power, ">= 0"))
        } else {
            None
        };
        match bad {
            Some((field, got, accepted)) => {
                fail(&format!("{path}.trail.{field}: {got}; expected {accepted}"))
            }
            None => Ok(Some(spec)),
        }
    }

    /// The strip of particle `id` at frame index `i`: its positions at frames i, i−1, .. back to
    /// ceil(length_s·fps) frames or the first frame without it. `front`: camera view axis.
    pub(super) fn quads(
        &self,
        frames: &[Vec<Particle>],
        i: usize,
        id: u32,
        front: V,
    ) -> Vec<Segment> {
        let centre: Vec<V> = (0..=(self.span_f.ceil() as usize).min(i))
            .map_while(|k| {
                let f = &frames[i - k];
                f.binary_search_by_key(&id, |q| q.id).ok().map(|n| f[n].pos)
            })
            .collect();
        self.strip(&centre, front)
    }

    /// `centre[k]`: position k frames back (head first); a = k / span_f along the strip.
    fn strip(&self, centre: &[V], front: V) -> Vec<Segment> {
        let n = centre.len();
        let mut sections: Vec<(V, f64)> = Vec::new();
        for k in 0..n.saturating_sub(1) {
            let (p1, p2) = (centre[k], centre[k + 1]);
            let p0 = if k == 0 { p1 * 2. - p2 } else { centre[k - 1] };
            let p3 = if k + 2 >= n {
                p2 * 2. - p1
            } else {
                centre[k + 2]
            };
            for step in usize::from(k > 0)..=self.subdivisions {
                let x = step as f64 / self.subdivisions as f64;
                let (x2, x3) = (x * x, x * x * x);
                let p = (p1 * 2.
                    + (p2 - p0) * x
                    + (p0 * 2. - p1 * 5. + p2 * 4. - p3) * x2
                    + (-p0 + p1 * 3. - p2 * 3. + p3) * x3)
                    * 0.5;
                sections.push((p, ((k as f64 + x) / self.span_f).min(1.)));
            }
        }
        // A particle at rest repeats its position; coincident sections would give zero-length quads.
        sections.dedup_by(|next, prev| (next.0 - prev.0).len() <= 1e-12);
        let last = sections.len().saturating_sub(1);
        let mut side = front.perp();
        let edges: Vec<(V, V, f64)> = (0..sections.len())
            .map(|s| {
                let (c, a) = sections[s];
                let across =
                    front.cross(sections[s.saturating_sub(1)].0 - sections[(s + 1).min(last)].0);
                if across.len() > 1e-12 {
                    side = across.unit();
                }
                let half = side * (0.5 * self.width_m * (1. - a));
                (c - half, c + half, a)
            })
            .collect();
        edges
            .windows(2)
            .map(|w| {
                let a = [w[0].2, w[1].2];
                (
                    [w[0].0, w[1].0, w[1].1, w[0].1],
                    a,
                    a.map(|a| (1. - a).powf(self.alpha_power)),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(json: &str) -> R<TrailSpec> {
        let e = crate::json::parse(json.as_bytes())?;
        TrailSpec::parse(&e, "vfx_particles[0]", 2.)?.ok_or_else(|| "no trail".into())
    }

    #[test]
    fn straight_strip_narrows_and_fades_to_the_tail() -> R<()> {
        let t = spec(r#"{"trail":{"length_s":1,"width_m":0.2,"subdivisions":2,"alpha_power":2}}"#)?;
        // head at x=0 moving +x, 1 m per frame, 2 frames of history (length_s 1 s at 2 fps)
        let centre = [V(0., 0., 0.), V(-1., 0., 0.), V(-2., 0., 0.)];
        let q = t.strip(&centre, V(0., 0., -1.));
        assert_eq!(q.len(), 4);
        for (k, (corners, a, alpha)) in q.iter().enumerate() {
            assert!((corners[0].0 + 0.5 * k as f64).abs() < 1e-12);
            assert!((corners[1].0 + 0.5 * (k + 1) as f64).abs() < 1e-12);
            assert!((a[0] - 0.25 * k as f64).abs() < 1e-12);
            assert!((alpha[0] - (1. - a[0]).powi(2)).abs() < 1e-12);
            // width across the leading edge = width_m·(1 − a)
            assert!(((corners[3] - corners[0]).len() - 0.2 * (1. - a[0])).abs() < 1e-12);
        }
        assert!((q[3].0[2] - q[3].0[1]).len() < 1e-12);
        Ok(())
    }

    #[test]
    fn particle_at_rest_draws_nothing() -> R<()> {
        let t = spec(r#"{"trail":{"length_s":0.1,"width_m":0.05}}"#)?;
        assert!(t.strip(&[V(1., 2., 3.); 4], V(0., 0., -1.)).is_empty());
        assert!(t.strip(&[V(1., 2., 3.)], V(0., 0., -1.)).is_empty());
        Ok(())
    }

    #[test]
    fn bad_trail_fields_are_named() -> R<()> {
        let err = |s: &str| spec(s).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            err(r#"{"trail":{"length_s":0,"width_m":0.1}}"#)
                .starts_with("vfx_particles[0].trail.length_s: 0")
        );
        assert!(err(r#"{"trail":{"length_s":1}}"#).starts_with("vfx_particles[0].trail.width_m"));
        assert!(
            err(r#"{"trail":{"length_s":1,"width_m":0.1,"subdivisions":0}}"#)
                .starts_with("vfx_particles[0].trail.subdivisions")
        );
        Ok(())
    }
}
