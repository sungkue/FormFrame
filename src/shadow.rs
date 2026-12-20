use crate::{
    material::{FrameMatMod, Materials},
    math::V,
};

pub struct Shadow {
    axis: [V; 3],
    lo: V,
    scale: [f64; 2],
    size: usize,
    depth: Vec<f32>,
    texel: f64,
}

impl Shadow {
    pub fn new(size: usize, key: V, points: impl Iterator<Item = V>, region: [V; 8]) -> Self {
        let right = if key.1.abs() > 0.999999 {
            V(1., 0., 0.)
        } else {
            V::Y
        }
        .cross(key)
        .unit();
        let up = key.cross(right);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in points {
            for (i, a) in [right, up, key].iter().enumerate() {
                let x = p.dot(*a);
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x)
            }
        }
        // Fit receiver XY only: even casters behind the camera can project into the view.
        for (i, axis) in [right, up].iter().enumerate() {
            let projected = region.iter().map(|p| p.dot(*axis));
            lo[i] = lo[i].max(projected.clone().fold(f64::INFINITY, f64::min));
            hi[i] = hi[i].min(projected.fold(f64::NEG_INFINITY, f64::max));
        }
        let scale = [0, 1].map(|i| (size - 4) as f64 / (hi[i] - lo[i]).max(0.0001));
        Self {
            axis: [right, up, key],
            lo: lo.into(),
            scale,
            size,
            depth: vec![f32::NEG_INFINITY; size * size],
            texel: 1. / scale[0].min(scale[1]),
        }
    }
    fn project(&self, p: V) -> V {
        V(
            2. + (p.dot(self.axis[0]) - self.lo.0) * self.scale[0],
            2. + (p.dot(self.axis[1]) - self.lo.1) * self.scale[1],
            p.dot(self.axis[2]) - self.lo.2,
        )
    }
    pub fn caster(
        &mut self,
        verts: &[V],
        tris: &[[usize; 3]],
        paint: Option<(&Materials, &FrameMatMod)>,
        mid: usize,
    ) {
        let pts: Vec<_> = verts.iter().map(|&p| self.project(p)).collect();
        let mask = paint.filter(|(m, mm)| m.alpha_test_eval(mid, mm));
        for &tri in tris {
            let [a, b, c] = tri.map(|i| pts[i]);
            let e = b - a;
            let f = c - a;
            let det = e.0 * f.1 - e.1 * f.0;
            if det.abs() < 1e-9 {
                continue;
            }
            let dz_dx = (f.1 * e.2 - e.1 * f.2) / det;
            let dz_dy = (e.0 * f.2 - f.0 * e.2) / det;
            for y in a.1.min(b.1).min(c.1).floor().max(0.) as usize
                ..a.1.max(b.1).max(c.1).ceil().min(self.size as f64) as usize
            {
                let cy = y as f64 + 0.5;
                let mut left = f64::INFINITY;
                let mut right = f64::NEG_INFINITY;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    if (u.1 > cy) != (v.1 > cy) {
                        let x = u.0 + (cy - u.1) * (v.0 - u.0) / (v.1 - u.1);
                        left = left.min(x);
                        right = right.max(x);
                    }
                }
                let start = (left - 0.5).ceil().max(0.) as usize;
                let end = (right + 0.5).floor().min(self.size as f64) as usize;
                if start >= end {
                    continue;
                }
                let dy = cy - a.1;
                let dx = start as f64 + 0.5 - a.0;
                let z = a.2 + dx * dz_dx + dy * dz_dy;
                let row = &mut self.depth[y * self.size + start..y * self.size + end];
                if let Some((m, mm)) = mask {
                    for (i, depth) in row.iter_mut().enumerate() {
                        let x = dx + i as f64;
                        if m.opaque_eval(
                            mid,
                            tri,
                            (x * f.1 - dy * f.0) / det,
                            (e.0 * dy - e.1 * x) / det,
                            mm,
                            [1.0; 4],
                            true,
                        ) {
                            *depth = depth.max((z + i as f64 * dz_dx) as f32);
                        }
                    }
                } else {
                    for (i, depth) in row.iter_mut().enumerate() {
                        *depth = depth.max((z + i as f64 * dz_dx) as f32);
                    }
                }
            }
        }
    }
    pub fn visibility(&self, p: V, n: V) -> f64 {
        let cosine = n.dot(self.axis[2]);
        let n = if cosine < 0. { -n } else { n };
        let slope = (1. - cosine.powi(2)).max(0.).sqrt();
        let a = self.project(p + n * (self.texel * 0.65 * slope));
        let x = a.0.floor() as isize;
        let y = a.1.floor() as isize;
        if x < 2 || y < 2 || x >= self.size as isize - 2 || y >= self.size as isize - 2 {
            return 1.;
        }
        let bias = self.texel * 0.18;
        let dz = [0, 1].map(|i| -n.dot(self.axis[i]) / (self.scale[i] * cosine.abs().max(0.12)));
        // Fixed rotated Poisson disk in light space stays stable as the camera moves.
        let taps = [
            (0., 0.),
            (-0.64, -0.43),
            (0.45, -0.89),
            (-0.31, 0.56),
            (0.91, 0.22),
            (-1.33, 0.42),
            (0.22, 1.42),
            (1.25, -0.8),
            (-0.53, -1.41),
        ];
        let mut lit = 0;
        for (dx, dy) in taps {
            let sx = (a.0 + dx) as usize;
            let sy = (a.1 + dy) as usize;
            let plane = (sx as f64 + 0.5 - a.0) * dz[0] + (sy as f64 + 0.5 - a.1) * dz[1];
            lit += i32::from(a.2 + plane + bias >= self.depth[sy * self.size + sx] as f64);
        }
        lit as f64 / taps.len() as f64
    }
    /// Open fraction toward the key, ignoring `n`'s own surface: for rain, with the key straight up.
    pub fn exposure(&self, p: V, n: V) -> f64 {
        // Past the widest tap (1.42 + half a texel diagonal), so a wall's own top is no roof.
        self.visibility(p + n * (self.texel * 2.2), self.axis[2])
    }
}

/// Perspective depth shadow map for local spot and cubemap point lights.
#[derive(Clone)]
pub struct PerspectiveShadow {
    origin: V,
    right: V,
    up: V,
    forward: V,
    focal: f64,
    half: f64,
    near: f64,
    range: f64,
    size: usize,
    /// Inverse depth buffer (`1 / z`, cleared to `0.0`). Cloning cached static faces and
    /// rasterizing dynamic casters on top is bit-identical because `f32::max` on finite
    /// non-NaN depth values is associative and commutative.
    depth: Vec<f32>,
    texel_at_unit: f64,
}

impl PerspectiveShadow {
    pub fn new(size: usize, origin: V, dir: V, tan_half_fov: f64, range: f64) -> Self {
        let size = size.max(32);
        let forward = dir.unit();
        let ref_up = if forward.1.abs() > 0.99 {
            V(1., 0., 0.)
        } else {
            V::Y
        };
        let right = ref_up.cross(forward).unit();
        let up = forward.cross(right);
        let half = size as f64 * 0.5;
        let focal = half / tan_half_fov.max(0.05);
        Self {
            origin,
            right,
            up,
            forward,
            focal,
            half,
            near: (range * 0.015).clamp(0.03, 0.12),
            range,
            size,
            depth: vec![0.0_f32; size * size],
            texel_at_unit: 1. / focal,
        }
    }

    fn to_local(&self, p: V) -> [f64; 3] {
        let q = p - self.origin;
        [q.dot(self.right), q.dot(self.up), q.dot(self.forward)]
    }

    pub fn caster(
        &mut self,
        verts: &[V],
        tris: &[[usize; 3]],
        paint: Option<(&Materials, &FrameMatMod)>,
        mid: usize,
    ) {
        if verts.is_empty() || tris.is_empty() {
            return;
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in verts {
            let a = p.a();
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(a[k]);
            }
        }
        let o = self.origin.a();
        let mut d2 = 0.0_f64;
        for k in 0..3 {
            let c = o[k].clamp(lo[k], hi[k]) - o[k];
            d2 += c * c;
        }
        if d2 > (self.range + 0.05) * (self.range + 0.05) {
            return;
        }
        let locals: Vec<[f64; 3]> = verts.iter().map(|&p| self.to_local(p)).collect();
        let mask = paint.filter(|(m, mm)| m.alpha_test_eval(mid, mm));
        let near = self.near;
        let size_f = self.size as f64;
        for &tri in tris {
            let l0 = locals[tri[0]];
            let l1 = locals[tri[1]];
            let l2 = locals[tri[2]];
            if l0[2] <= near && l1[2] <= near && l2[2] <= near {
                continue;
            }
            // Clip against the near plane z = near so close interior walls do not vanish.
            let in_verts = [(l0, 0.0_f64, 0.0_f64), (l1, 1., 0.), (l2, 0., 1.)];
            let mut poly = [([0.0_f64; 3], 0.0_f64, 0.0_f64); 4];
            let mut poly_len = 0usize;
            for i in 0..3 {
                let (a, au, av) = in_verts[i];
                let (b, bu, bv) = in_verts[(i + 1) % 3];
                let a_in = a[2] >= near;
                let b_in = b[2] >= near;
                if a_in {
                    poly[poly_len] = (a, au, av);
                    poly_len += 1;
                }
                if a_in != b_in {
                    let t = (near - a[2]) / (b[2] - a[2]);
                    poly[poly_len] = (
                        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, near],
                        au + (bu - au) * t,
                        av + (bv - av) * t,
                    );
                    poly_len += 1;
                }
            }
            if poly_len < 3 {
                continue;
            }
            let mut proj = [(0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64); 4];
            for k in 0..poly_len {
                let (p, u, v) = poly[k];
                let inv_z = 1. / p[2];
                proj[k] = (
                    self.half + p[0] * inv_z * self.focal,
                    self.half + p[1] * inv_z * self.focal,
                    inv_z,
                    u * inv_z,
                    v * inv_z,
                );
            }
            for k in 1..poly_len - 1 {
                let [a, b, c] = [proj[0], proj[k], proj[k + 1]];
                let min_x = a.0.min(b.0).min(c.0);
                let max_x = a.0.max(b.0).max(c.0);
                let min_y = a.1.min(b.1).min(c.1);
                let max_y = a.1.max(b.1).max(c.1);
                if max_x < 0. || min_x >= size_f || max_y < 0. || min_y >= size_f {
                    continue;
                }
                let ex = b.0 - a.0;
                let ey = b.1 - a.1;
                let fx = c.0 - a.0;
                let fy = c.1 - a.1;
                let det = ex * fy - ey * fx;
                if det.abs() < 1e-9 {
                    continue;
                }
                let dz_e = b.2 - a.2;
                let dz_f = c.2 - a.2;
                let dinv_dx = (fy * dz_e - ey * dz_f) / det;
                let dinv_dy = (ex * dz_f - fx * dz_e) / det;
                let du_e = b.3 - a.3;
                let du_f = c.3 - a.3;
                let du_dx = (fy * du_e - ey * du_f) / det;
                let du_dy = (ex * du_f - fx * du_e) / det;
                let dv_e = b.4 - a.4;
                let dv_f = c.4 - a.4;
                let dv_dx = (fy * dv_e - ey * dv_f) / det;
                let dv_dy = (ex * dv_f - fx * dv_e) / det;
                for y in min_y.floor().max(0.) as usize..max_y.ceil().min(size_f) as usize {
                    let cy = y as f64 + 0.5;
                    let mut left = f64::INFINITY;
                    let mut right = f64::NEG_INFINITY;
                    for (u, v) in [(a, b), (b, c), (c, a)] {
                        if (u.1 > cy) != (v.1 > cy) {
                            let x = u.0 + (cy - u.1) * (v.0 - u.0) / (v.1 - u.1);
                            left = left.min(x);
                            right = right.max(x);
                        }
                    }
                    let start = (left - 0.5).ceil().max(0.) as usize;
                    let end = (right + 0.5).floor().min(size_f) as usize;
                    if start >= end {
                        continue;
                    }
                    let dy = cy - a.1;
                    let dx = start as f64 + 0.5 - a.0;
                    let inv0 = a.2 + dx * dinv_dx + dy * dinv_dy;
                    let row = &mut self.depth[y * self.size + start..y * self.size + end];
                    if let Some((m, mm)) = mask {
                        let u0 = a.3 + dx * du_dx + dy * du_dy;
                        let v0 = a.4 + dx * dv_dx + dy * dv_dy;
                        for (i, depth) in row.iter_mut().enumerate() {
                            let fi = i as f64;
                            let inv_z = inv0 + fi * dinv_dx;
                            if inv_z > 0. {
                                let w = 1. / inv_z;
                                let u = (u0 + fi * du_dx) * w;
                                let v = (v0 + fi * dv_dx) * w;
                                if m.opaque_eval(mid, tri, u, v, mm, [1.0; 4], true) {
                                    *depth = depth.max(inv_z as f32);
                                }
                            }
                        }
                    } else {
                        for (i, depth) in row.iter_mut().enumerate() {
                            let inv_z = inv0 + i as f64 * dinv_dx;
                            if inv_z > 0. {
                                *depth = depth.max(inv_z as f32);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn visibility(&self, p: V, n: V) -> f64 {
        let to_light = self.origin - p;
        let light_dir = to_light.unit();
        let n_use = if n.dot(light_dir) < 0. { -n } else { n };
        let cosine = n_use.dot(light_dir).clamp(0., 1.);
        let q0 = self.to_local(p);
        if q0[2] <= self.near {
            return 1.;
        }
        let slope = (1. - cosine * cosine).max(0.).sqrt();
        let world_texel = q0[2] * self.texel_at_unit;
        let p_bias = p + n_use * (world_texel * 0.75 * slope);
        let q = self.to_local(p_bias);
        if q[2] <= self.near {
            return 1.;
        }
        let inv_z = 1. / q[2];
        let sx = self.half + q[0] * inv_z * self.focal;
        let sy = self.half + q[1] * inv_z * self.focal;
        let ix = sx.floor() as isize;
        let iy = sy.floor() as isize;
        if ix < 2 || iy < 2 || ix >= self.size as isize - 2 || iy >= self.size as isize - 2 {
            return 1.;
        }
        let p_rel = p_bias - self.origin;
        let ndp = n_use.dot(p_rel);
        let bias = (world_texel * 0.9).max(0.012);
        let taps = [
            (0., 0.),
            (-0.64, -0.43),
            (0.45, -0.89),
            (-0.31, 0.56),
            (0.91, 0.22),
            (-1.33, 0.42),
            (0.22, 1.42),
            (1.25, -0.8),
            (-0.53, -1.41),
        ];
        let mut lit = 0;
        for (dx, dy) in taps {
            let tx = (sx + dx) as usize;
            let ty = (sy + dy) as usize;
            let stored = self.depth[ty * self.size + tx] as f64;
            if stored <= 0. {
                lit += 1;
                continue;
            }
            let ru = (tx as f64 + 0.5 - self.half) * self.texel_at_unit;
            let rv = (ty as f64 + 0.5 - self.half) * self.texel_at_unit;
            let ray = self.forward + self.right * ru + self.up * rv;
            let denom = n_use.dot(ray);
            let expected_z = if denom.abs() > 0.15 {
                (ndp / denom).clamp(q[2] * 0.7, q[2] * 1.35)
            } else {
                q[2]
            };
            lit += i32::from(expected_z <= 1. / stored + bias);
        }
        lit as f64 / taps.len() as f64
    }

    /// Fast single-tap visibility query for volumetric scattering samples.
    pub fn visibility_point(&self, p: V) -> f64 {
        let q = self.to_local(p);
        if q[2] <= self.near {
            return 1.;
        }
        let inv_z = 1. / q[2];
        let sx = self.half + q[0] * inv_z * self.focal;
        let sy = self.half + q[1] * inv_z * self.focal;
        if sx < 0. || sy < 0. || sx >= self.size as f64 || sy >= self.size as f64 {
            return 1.;
        }
        let stored = self.depth[sy as usize * self.size + sx as usize] as f64;
        if stored <= 0. {
            return 1.;
        }
        let bias = (q[2] * self.texel_at_unit * 0.8).max(0.015);
        if q[2] <= 1. / stored + bias { 1. } else { 0. }
    }
}

/// Shadow map for either a focused spot light or a 6-face omnidirectional point light.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum LocalShadow {
    Spot(PerspectiveShadow),
    Point([PerspectiveShadow; 6]),
}

impl LocalShadow {
    const CUBE_DIRS: [V; 6] = [
        V(1., 0., 0.),
        V(-1., 0., 0.),
        V(0., 1., 0.),
        V(0., -1., 0.),
        V(0., 0., 1.),
        V(0., 0., -1.),
    ];

    pub fn new(origin: V, dir: V, range: f64, cone: Option<[f64; 2]>, size: usize) -> Self {
        if let Some([_, outer_cos]) = cone
            && outer_cos >= 0.35
        {
            let tan_half = ((1. - outer_cos * outer_cos).max(0.).sqrt() / outer_cos).max(0.05);
            return Self::Spot(PerspectiveShadow::new(
                size,
                origin,
                dir,
                tan_half * 1.04,
                range,
            ));
        }
        let faces = Self::CUBE_DIRS.map(|d| PerspectiveShadow::new(size, origin, d, 1.03, range));
        Self::Point(faces)
    }

    pub fn faces_mut(&mut self) -> &mut [PerspectiveShadow] {
        match self {
            Self::Spot(s) => std::slice::from_mut(s),
            Self::Point(faces) => faces.as_mut_slice(),
        }
    }

    #[cfg(test)]
    pub fn caster(
        &mut self,
        verts: &[V],
        tris: &[[usize; 3]],
        paint: Option<(&Materials, &FrameMatMod)>,
        mid: usize,
    ) {
        for face in self.faces_mut() {
            face.caster(verts, tris, paint, mid);
        }
    }

    fn face_index(&self, p: V) -> usize {
        let origin = match self {
            Self::Spot(_) => return 0,
            Self::Point(faces) => faces[0].origin,
        };
        let d = p - origin;
        let ax = d.0.abs();
        let ay = d.1.abs();
        let az = d.2.abs();
        if ax >= ay && ax >= az {
            usize::from(d.0 < 0.)
        } else if ay >= az {
            2 + usize::from(d.1 < 0.)
        } else {
            4 + usize::from(d.2 < 0.)
        }
    }

    pub fn visibility(&self, p: V, n: V) -> f64 {
        match self {
            Self::Spot(s) => s.visibility(p, n),
            Self::Point(faces) => faces[self.face_index(p)].visibility(p, n),
        }
    }

    pub fn visibility_point(&self, p: V) -> f64 {
        match self {
            Self::Spot(s) => s.visibility_point(p),
            Self::Point(faces) => faces[self.face_index(p)].visibility_point(p),
        }
    }
}

/// Cache key for static-caster `PerspectiveShadow` faces in a resident daemon.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct StaticShadowKey {
    pub scene_hash: u64,
    pub light_transform_hash: u64,
}

impl StaticShadowKey {
    /// Deterministic FNV-1a hash over exact `f64::to_bits` light parameters.
    #[allow(dead_code)]
    pub(crate) fn light_transform_hash(
        size: usize,
        origin: V,
        dir: V,
        tan_half_fov: f64,
        range: f64,
    ) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        feed(&(size as u64).to_le_bytes());
        for c in [
            origin.0,
            origin.1,
            origin.2,
            dir.0,
            dir.1,
            dir.2,
            tan_half_fov,
            range,
        ] {
            feed(&c.to_bits().to_le_bytes());
        }
        h
    }
}

static STATIC_PERSPECTIVE_CACHE: crate::bake_cache::BakeCache<
    StaticShadowKey,
    Vec<PerspectiveShadow>,
> = crate::bake_cache::BakeCache::new();

/// Returns cached static-caster perspective shadow faces (building on miss), recording
/// `static_shadow_hit` or `static_shadow_miss` in the per-request cache events.
#[allow(dead_code)]
pub(crate) fn cached_static_perspective_faces<F>(
    key: StaticShadowKey,
    build: F,
) -> crate::R<(std::sync::Arc<Vec<PerspectiveShadow>>, bool)>
where
    F: FnOnce() -> crate::R<Vec<PerspectiveShadow>>,
{
    let limit = crate::system::cache_budget().shared;
    let (faces, hit) = STATIC_PERSPECTIVE_CACHE.get_or_bake(key, limit, build, |_, faces| {
        faces
            .iter()
            .map(|f| f.depth.capacity() * size_of::<f32>())
            .sum::<usize>()
            .saturating_add(faces.capacity() * size_of::<PerspectiveShadow>())
    })?;
    crate::system::cache_event(if hit {
        "static_shadow_hit"
    } else {
        "static_shadow_miss"
    });
    Ok((faces, hit))
}

pub(crate) fn cache_usage() -> crate::system::CacheUsage {
    STATIC_PERSPECTIVE_CACHE.usage()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_field_retains_small_offscreen_caster_in_large_scene() {
        let receiver = std::array::from_fn(|i| {
            V(
                if i & 1 == 0 { -1. } else { 1. },
                if i & 2 == 0 { -1. } else { 1. },
                (i >> 2) as f64,
            )
        });
        let mut map = Shadow::new(
            128,
            V(0., 0., 1.),
            [V(-30., -30., -30.), V(30., 30., 30.)].into_iter(),
            receiver,
        );
        let verts = [V(-0.08, -0.08, 3.), V(0.08, -0.08, 3.), V(0., 0.12, 3.)];
        map.caster(&verts, &[[0, 1, 2]], None, 0);
        let normal = V(0., 0., 1.);
        assert_eq!(map.visibility(V::default(), normal), 0.);
        assert_eq!(map.visibility(V(0.15, 0., 0.), normal), 1.);
        assert_eq!(map.visibility(V(0., 0., 3.), normal), 1.);
    }

    #[test]
    fn rain_exposure_is_blocked_by_a_roof_but_not_by_the_wall_itself() {
        let region: [V; 8] = std::array::from_fn(|i| {
            V(
                if i & 1 == 0 { -4. } else { 4. },
                if i & 2 == 0 { 0. } else { 4. },
                if i & 4 == 0 { -4. } else { 4. },
            )
        });
        let mut map = Shadow::new(256, V::Y, region.into_iter(), region);
        let quad = [[0, 1, 2], [0, 2, 3]];
        // Roof at y = 3 over x in -3..-1, and a 0.5 m thick wall top at y = 2 over x in 1..1.5.
        for (x0, x1, y) in [(-3., -1., 3.), (1., 1.5, 2.)] {
            let verts = [V(x0, y, -2.), V(x1, y, -2.), V(x1, y, 2.), V(x0, y, 2.)];
            map.caster(&verts, &quad, None, 0);
        }
        assert_eq!(map.exposure(V(-2., 0., 0.), V::Y), 0.);
        assert_eq!(map.exposure(V(-2., 3., 0.), V::Y), 1.);
        assert_eq!(map.exposure(V(0., 0., 0.), V::Y), 1.);
        assert_eq!(map.exposure(V(1.5, 1., 0.), V(1., 0., 0.)), 1.);
        assert_eq!(map.exposure(V(-2., 3., 0.), -V::Y), 0.);
    }

    #[test]
    fn local_spot_and_point_shadows_occlude_wall() {
        let occluder = [V(-0.35, -0.35, 1.0), V(0.35, -0.35, 1.0), V(0.0, 0.35, 1.0)];
        let mut spot = LocalShadow::new(V(0., 0., 2.5), V(0., 0., -1.), 8., Some([0.92, 0.7]), 128);
        spot.caster(&occluder, &[[0, 1, 2]], None, 0);
        let normal = V(0., 0., 1.);
        assert!(spot.visibility(V(0., 0., 0.), normal) < 0.1);
        assert_eq!(spot.visibility(V(0.9, 0., 0.), normal), 1.);
        assert_eq!(spot.visibility(V(0., 0., 1.8), normal), 1.);
        assert_eq!(spot.visibility_point(V(0., 0., 0.)), 0.);
        assert_eq!(spot.visibility_point(V(0., 0., 1.8)), 1.);

        let mut point = LocalShadow::new(V(0., 0., 2.5), -V::Y, 8., None, 96);
        point.caster(&occluder, &[[0, 1, 2]], None, 0);
        assert!(point.visibility(V(0., 0., 0.), normal) < 0.1);
        assert_eq!(point.visibility(V(0., 1.6, 0.), normal), 1.);
        assert_eq!(point.visibility(V(0., 0., 3.2), -normal), 1.);
    }

    #[test]
    fn static_perspective_cache_is_bit_identical_and_reuses_faces() {
        let static_tri = [V(-0.6, -0.6, 1.0), V(0.6, -0.6, 1.0), V(0.0, 0.7, 1.0)];
        let dyn_tri = [V(-0.2, -0.2, 1.3), V(0.3, -0.2, 1.3), V(0.0, 0.4, 1.3)];
        let origin = V(0.0, 0.0, 3.0);
        let dir = V(0.0, 0.0, -1.0);
        let key = StaticShadowKey {
            scene_hash: 0x5eed_cafe_1234_5678,
            light_transform_hash: StaticShadowKey::light_transform_hash(64, origin, dir, 1.0, 8.0),
        };
        assert_ne!(
            key.light_transform_hash,
            StaticShadowKey::light_transform_hash(64, V(0.0, 0.0, 3.0001), dir, 1.0, 8.0)
        );
        let (first, hit1) = cached_static_perspective_faces(key.clone(), || {
            let mut face = PerspectiveShadow::new(64, origin, dir, 1.0, 8.0);
            face.caster(&static_tri, &[[0, 1, 2]], None, 0);
            Ok(vec![face])
        })
        .unwrap();
        let (second, hit2) =
            cached_static_perspective_faces(key, || panic!("expected static shadow cache hit"))
                .unwrap();
        assert!(!hit1);
        assert!(hit2);
        assert!(std::sync::Arc::ptr_eq(&first, &second));

        // Cloning cached static face + dynamic caster must be bit-identical to building fresh.
        let mut from_cache = second[0].clone();
        from_cache.caster(&dyn_tri, &[[0, 1, 2]], None, 0);

        let mut fresh = PerspectiveShadow::new(64, origin, dir, 1.0, 8.0);
        fresh.caster(&static_tri, &[[0, 1, 2]], None, 0);
        fresh.caster(&dyn_tri, &[[0, 1, 2]], None, 0);

        let mut reversed = PerspectiveShadow::new(64, origin, dir, 1.0, 8.0);
        reversed.caster(&dyn_tri, &[[0, 1, 2]], None, 0);
        reversed.caster(&static_tri, &[[0, 1, 2]], None, 0);

        for (i, ((a, b), c)) in from_cache
            .depth
            .iter()
            .zip(&fresh.depth)
            .zip(&reversed.depth)
            .enumerate()
        {
            assert_eq!(a.to_bits(), b.to_bits(), "texel {i} cache vs fresh");
            assert_eq!(a.to_bits(), c.to_bits(), "texel {i} cache vs reversed");
        }
    }
}
