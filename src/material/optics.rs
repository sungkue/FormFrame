use super::{FrameMatMod, Materials, Paint, Surface};
use crate::{R, fail, json::*, math::V, render_types::View};

#[derive(Clone, Copy)]
pub(crate) struct Optics {
    pub(crate) ior: f64,
    depth: f64,
    dispersion: f64,
    film: f64,
    coating: f64,
}

pub(crate) fn optics_report(j: &J) -> Option<J> {
    let rules = std::iter::once(j)
        .chain(j["instances"].list().ok()?)
        .flat_map(|j| j["material_overrides"].list().unwrap_or_default());
    let enabled = rules
        .filter(|r| matches!(r["optics"], J::Bool(true) | J::Obj(_)))
        .count();
    (enabled != 0).then(|| obj([
        ("rules", J::Num(enabled as f64)),
        ("method", st("cpu_hdr_snell_fresnel")),
        ("source", st("opaque_scene_before_blends")),
        ("limits", st("nearest interface, authored thickness, unshifted fallback outside view or behind foreground, no caustics")),
    ]))
}

impl Materials {
    pub(crate) fn optics(&self, id: usize) -> Option<Optics> {
        self.paints[id].finish.as_ref()?.optics
    }
    pub(crate) fn has_optics(&self) -> bool {
        (0..self.paints.len()).any(|i| self.optics(i).is_some())
    }
}

impl Paint {
    // Visibility already applied the MASK cutoff. Neither a surviving MASK texel nor
    // an OPAQUE texel uses glTF alpha as a second blend weight for the interface.
    pub(super) fn optical_coverage(&self, frame: &FrameMatMod) -> Option<f64> {
        self.finish.as_ref()?.optics?;
        (!self.alpha_blend && self.erosion_image.is_none() && self.alpha_bands.is_none())
            .then(|| frame.opacity.clamp(0., 1.))
    }
}

impl Optics {
    pub(super) fn parse(j: &J) -> R<Option<Self>> {
        match j {
            J::Bool(false) => return Ok(None),
            J::Bool(true) | J::Obj(_) => (),
            _ => return fail("material_overrides.optics must be boolean or object"),
        }
        let o = Self {
            ior: j["ior"].opt_f(1.5)?,
            depth: j["thickness_m"].opt_f(0.01)?,
            dispersion: j["dispersion"].opt_f(0.)?,
            film: j["film_nm"].opt_f(0.)?,
            coating: j["film_ior"].opt_f(1.38)?,
        };
        if !(1.0..=4.0).contains(&o.ior)
            || !(1.0..=4.0).contains(&o.coating)
            || !(0.0..=1.0).contains(&o.dispersion)
            || o.ior - o.dispersion * 0.5 < 1.
            || !(o.depth > 0. && o.depth <= 1000.)
            || !(0.0..=10000.0).contains(&o.film)
        {
            return fail(
                "optics requires ior and film_ior 1..4, dispersion 0..1 with ior - dispersion/2 >= 1, 0 < thickness_m <= 1000, film_nm 0..10000",
            );
        }
        Ok(Some(o))
    }

    // Unpolarized intensity, evaluated at three wavelengths as in ff_film.
    // The normal supplied by the rasterizer always points toward the eye.
    fn interface(&self, cos: f64, entering: bool, k: usize) -> Option<(f64, f64, f64)> {
        let index = self.ior + (k as f64 - 1.) * self.dispersion * 0.5;
        let (a, b) = if entering { (1., index) } else { (index, 1.) };
        let eta = a / b;
        let q = a * a * (1. - cos * cos);
        let out_cos2 = 1. - q / (b * b);
        if out_cos2 <= 0. {
            return None;
        }
        let out = out_cos2.sqrt();
        let fresnel = |n: f64, x: f64, m: f64, y: f64| {
            [
                (n * x - m * y) / (n * x + m * y),
                (m * x - n * y) / (m * x + n * y),
            ]
        };
        let power = if self.film == 0. {
            let [s, p] = fresnel(a, cos, b, out);
            (s * s + p * p) * 0.5
        } else {
            let n = self.coating;
            let c = (1. - q / (n * n)).max(0.).sqrt();
            if c == 0. {
                return None;
            }
            let left = fresnel(a, cos, n, c);
            let right = fresnel(n, c, b, out);
            let phase =
                (4. * std::f64::consts::PI * n * c * self.film / [650., 550., 450.][k]).cos();
            let mut power = 0.;
            for i in 0..2 {
                let (x, y) = (left[i], right[i]);
                let cross = 2. * x * y * phase;
                power += 0.5 * (x * x + y * y + cross) / (1. + x * x * y * y + cross).max(1e-12);
            }
            power
        };
        Some((eta, out, power.clamp(0., 1.)))
    }
}

pub(crate) struct OpticalScene {
    pub hdr: Vec<[f32; 3]>,
    pub depth: Vec<f32>,
    pub view: View,
}

pub(crate) struct OpticalHit<'a> {
    pub origin: usize,
    pub entering: bool,
    pub p: V,
    pub n: V,
    pub surface: &'a Surface,
    pub reflected: [f32; 3],
    pub coverage: f64,
}

impl OpticalScene {
    // Bilinear taps may land on a foreground silhouette. Do not bend foreground colour into glass.
    fn sample(&self, p: V, front: f32, origin: usize, k: usize) -> f64 {
        let view = self.view;
        let fallback = f64::from(self.hdr[origin][k]);
        let cam = view.space(p);
        if cam.2 <= 0. {
            return fallback;
        }
        let pixel = view.project(cam);
        let (x, y) = (pixel.0 - 0.5, pixel.1 - 0.5);
        if !(x >= 0. && x <= (view.w - 1) as f64 && y >= 0. && y <= (view.h - 1) as f64) {
            return fallback;
        }
        let (i, j) = (x as usize, y as usize);
        let tap = |u: usize, v: usize| {
            let ix = v.min(view.h - 1) * view.w + u.min(view.w - 1);
            if self.depth[ix].abs() >= front {
                fallback
            } else {
                f64::from(self.hdr[ix][k])
            }
        };
        let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
        mix(
            mix(tap(i, j), tap(i + 1, j), x.fract()),
            mix(tap(i, j + 1), tap(i + 1, j + 1), x.fract()),
            y.fract(),
        )
    }

    pub(crate) fn shade(&self, optics: Optics, hit: OpticalHit<'_>) -> [f32; 3] {
        let OpticalHit {
            origin,
            entering,
            p,
            n,
            surface,
            reflected,
            coverage,
        } = hit;
        let eye = if self.view.ortho {
            self.view.back
        } else {
            (self.view.eye - p).unit()
        };
        let cos = n.dot(eye).clamp(1e-6, 1.);
        let z = self.view.space(p).2;
        let front = (1. / z) as f32;
        let background = self.depth[origin].abs();
        let gap = if background > 0. {
            (1. / f64::from(background) - z).max(0.)
        } else {
            f64::INFINITY
        };
        std::array::from_fn(|k| {
            let reflection = f64::from(reflected[k]);
            let mut color = reflection;
            if let Some((eta, out, f)) = optics.interface(cos, entering, k) {
                let ray = n * (eta * cos - out) - eye * eta;
                let length = (optics.depth / out).min(gap / (-ray.dot(self.view.back)).max(1e-8));
                let transmitted = self.sample(p + ray * length, front, origin, k);
                color = f * reflection + (1. - f) * transmitted * surface.base[k].clamp(0., 1.);
            }
            let base = f64::from(self.hdr[origin][k]);
            (base + (color + surface.emission[k] - base) * coverage) as f32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optics_normal_incidence_and_exit_critical_angle() {
        let o = Optics::parse(&J::Bool(true)).unwrap().unwrap();
        let (_, cosine, power) = o.interface(1., true, 1).unwrap();
        assert_eq!(cosine, 1.);
        assert!((power - 0.04).abs() < 1e-12);
        assert!(o.interface(0.5, true, 1).is_some());
        assert!(o.interface(0.5, false, 1).is_none());
        assert!(o.interface(0.8, false, 1).is_some());
    }
}
