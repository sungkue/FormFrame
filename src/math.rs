use std::ops::{Add, Mul, Neg, Sub};
#[derive(Clone, Copy, Debug, Default)]
pub struct V(pub f64, pub f64, pub f64);
impl From<[f64; 3]> for V {
    fn from(a: [f64; 3]) -> Self {
        V(a[0], a[1], a[2])
    }
}
impl V {
    pub const Y: V = V(0., 1., 0.);
    #[inline]
    pub fn a(self) -> [f64; 3] {
        [self.0, self.1, self.2]
    }
    #[inline]
    pub fn dot(self, b: V) -> f64 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    #[inline]
    pub fn cross(self, b: V) -> V {
        V(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
    #[inline]
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    #[inline]
    pub fn unit(self) -> V {
        self * (1. / self.len().max(1e-15))
    }
    #[inline]
    pub fn lerp(self, b: V, t: f64) -> V {
        self + (b - self) * t
    }
    pub fn perp(self) -> V {
        self.cross(if self.1.abs() < 0.8 {
            V::Y
        } else {
            V(1., 0., 0.)
        })
        .unit()
    }
}
impl Add for V {
    type Output = V;
    #[inline]
    fn add(self, b: V) -> V {
        V(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for V {
    type Output = V;
    #[inline]
    fn sub(self, b: V) -> V {
        self + -b
    }
}
impl Neg for V {
    type Output = V;
    #[inline]
    fn neg(self) -> V {
        self * (-1.)
    }
}
impl Mul<f64> for V {
    type Output = V;
    #[inline]
    fn mul(self, k: f64) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Q(pub V, pub f64);
impl Default for Q {
    fn default() -> Self {
        Q(V::default(), 1.)
    }
}
impl Q {
    pub fn from(a: [f64; 4]) -> Q {
        Q(V(a[0], a[1], a[2]), a[3]).unit()
    }
    #[inline]
    pub fn a(self) -> [f64; 4] {
        [self.0.0, self.0.1, self.0.2, self.1]
    }
    /// The one `rot_deg` convention: `[x, y, z]` degrees, R = Rz·Ry·Rx. Rotate about X first, then
    /// Y, then Z, all about the fixed parent axes (same as intrinsic Z, then Y', then X'').
    pub fn from_euler_zyx_deg(r: V) -> Q {
        let axis = |v: V, deg: f64| {
            let (s, c) = (deg.to_radians() * 0.5).sin_cos();
            Q(v * s, c)
        };
        axis(V(0., 0., 1.), r.2) * axis(V::Y, r.1) * axis(V(1., 0., 0.), r.0)
    }
    #[inline]
    pub fn dot(self, b: Q) -> f64 {
        self.0.dot(b.0) + self.1 * b.1
    }
    #[inline]
    pub fn unit(self) -> Q {
        let l = self.dot(self).sqrt();
        if l < 1e-15 {
            return Q::default();
        }
        Q(self.0 * (1. / l), self.1 / l)
    }
    #[inline]
    pub fn inv(self) -> Q {
        Q(-self.0, self.1)
    }
    #[inline]
    pub fn rot(self, v: V) -> V {
        let t = self.0.cross(v) * 2.;
        v + t * self.1 + self.0.cross(t)
    }
    pub fn arc(a: V, b: V) -> Q {
        let (a, b) = (a.unit(), b.unit());
        let dot = a.dot(b);
        if dot < -0.9999999 {
            // 1 + dot loses precision near a half turn. Keep the measured tilt.
            // a × b cancels catastrophically when b ≈ -a; a × (a + b) is the same vector without it.
            let cross = a.cross(a + b);
            let sin = cross.len();
            if sin < 1e-15 {
                return Q(a.perp(), 0.);
            }
            let half_sin = ((1. - dot) * 0.5).sqrt();
            Q(cross * (half_sin / sin), sin / (2. * half_sin)).unit()
        } else {
            Q(a.cross(b), 1. + dot).unit()
        }
    }
    pub fn slerp(self, mut b: Q, t: f64) -> Q {
        let mut d = self.dot(b);
        if d < 0. {
            d = -d;
            b = Q(-b.0, -b.1)
        }
        let (u, v) = if d > 0.9995 {
            (1. - t, t)
        } else {
            let h = d.clamp(-1., 1.).acos();
            (((1. - t) * h).sin() / h.sin(), (t * h).sin() / h.sin())
        };
        Q(self.0 * u + b.0 * v, self.1 * u + b.1 * v).unit()
    }
}
impl Mul for Q {
    type Output = Q;
    #[inline]
    fn mul(self, b: Q) -> Q {
        Q(
            self.0 * b.1 + b.0 * self.1 + self.0.cross(b.0),
            self.1 * b.1 - self.0.dot(b.0),
        )
    }
}
#[derive(Clone, Copy, Debug)]
pub struct M(pub [V; 3], pub V);
#[derive(Clone, Copy, Debug)]
pub struct Tr {
    pub t: V,
    pub q: Q,
    pub s: V,
}
impl Default for Tr {
    fn default() -> Self {
        Self {
            t: V::default(),
            q: Q::default(),
            s: V(1., 1., 1.),
        }
    }
}
impl Tr {
    pub fn mat(self) -> M {
        M(
            [
                self.q.rot(V(self.s.0, 0., 0.)),
                self.q.rot(V(0., self.s.1, 0.)),
                self.q.rot(V(0., 0., self.s.2)),
            ],
            self.t,
        )
    }
}
impl M {
    #[inline]
    pub fn det(self) -> f64 {
        let [x, y, z] = self.0;
        x.dot(y.cross(z))
    }
    #[inline]
    pub fn orient_tri(winding: f64, tri: [usize; 3]) -> [usize; 3] {
        if winding < 0. {
            [tri[0], tri[2], tri[1]]
        } else {
            tri
        }
    }
    pub fn winding(self) -> f64 {
        if self.det() < 0. { -1. } else { 1. }
    }
    pub fn normal(self, v: V) -> V {
        let [x, y, z] = self.0;
        ((y.cross(z) * v.0 + z.cross(x) * v.1 + x.cross(y) * v.2) * self.winding()).unit()
    }
    pub fn dir(self, v: V) -> V {
        self.0[0] * v.0 + self.0[1] * v.1 + self.0[2] * v.2
    }
    pub fn pt(self, v: V) -> V {
        self.dir(v) + self.1
    }
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, b: M) -> M {
        M(b.0.map(|v| self.dir(v)), self.pt(b.1))
    }
    pub fn inv_dir(self, v: V) -> V {
        let [x, y, z] = self.0;
        let det = self.det();
        V(v.dot(y.cross(z)), v.dot(z.cross(x)), v.dot(x.cross(y))) * (1. / det)
    }
    pub fn from(a: [f64; 16]) -> M {
        let v = |i| V(a[i], a[i + 1], a[i + 2]);
        M([v(0), v(4), v(8)], v(12))
    }
    pub fn decomp(self) -> Tr {
        let [x, y, z] = self.0;
        let sx = x.len() * if self.det() < 0. { -1. } else { 1. };
        let s = V(sx, y.len(), z.len());
        let tr = |q| Tr { t: self.1, q, s };
        let (u, v, w) = if sx != 0. && s.1 != 0. && s.2 != 0. {
            (x * (1. / sx), y.unit(), z.unit())
        } else {
            // A collapsed scale hides its axis. Complete the surviving columns to a
            // right-handed frame; with just one column, its twist is unconstrained.
            let axis = |v: V, scale: f64| if scale == 0. { v } else { v * (1. / scale) };
            let (u, v, w) = (axis(x, sx), axis(y, s.1), axis(z, s.2));
            match s {
                V(0., 0., 0.) => return tr(Q::default()),
                V(_, 0., 0.) => return tr(Q::arc(V(1., 0., 0.), u)),
                V(0., _, 0.) => return tr(Q::arc(V::Y, v)),
                V(0., 0., _) => return tr(Q::arc(V(0., 0., 1.), w)),
                V(0., _, _) => (v.cross(w).unit(), v, w),
                V(_, 0., _) => (u, w.cross(u).unit(), w),
                _ => (u, v, u.cross(v).unit()),
            }
        };
        let trace = u.0 + v.1 + w.2;
        let q = if trace > 0. {
            let h = (trace + 1.).sqrt() * 2.;
            Q(V((v.2 - w.1) / h, (w.0 - u.2) / h, (u.1 - v.0) / h), h / 4.)
        } else if u.0 > v.1 && u.0 > w.2 {
            let h = (1. + u.0 - v.1 - w.2).sqrt() * 2.;
            Q(V(h / 4., (v.0 + u.1) / h, (w.0 + u.2) / h), (v.2 - w.1) / h)
        } else if v.1 > w.2 {
            let h = (1. + v.1 - u.0 - w.2).sqrt() * 2.;
            Q(V((v.0 + u.1) / h, h / 4., (w.1 + v.2) / h), (w.0 - u.2) / h)
        } else {
            let h = (1. + w.2 - u.0 - v.1).sqrt() * 2.;
            Q(V((w.0 + u.2) / h, (w.1 + v.2) / h, h / 4.), (u.1 - v.0) / h)
        };
        tr(q.unit())
    }
}

pub(crate) type Projection = [[f64; 4]; 3];
pub(crate) fn projected(p: &Projection, v: V) -> Option<(f64, f64, f64)> {
    let [x, y, w] = p.map(|r| V(r[0], r[1], r[2]).dot(v) + r[3]);
    (w > 1e-10).then(|| (x / w, y / w, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: V, b: V) -> bool {
        (a - b).len() < 1e-12
    }
    #[test]
    fn decomp_preserves_surviving_axes_at_zero_scale() {
        for x in [0., 1e-20, -2.] {
            for y in [0., 3.] {
                for z in [0., -4., 4.] {
                    let m = Tr {
                        t: V(10., 20., 30.),
                        q: Q::from_euler_zyx_deg(V(20., 40., 90.)),
                        s: V(x, y, z),
                    }
                    .mat();
                    let tr = m.decomp();
                    assert!((tr.q.dot(tr.q) - 1.).abs() < 1e-12);
                    assert!(close(tr.t, m.1));
                    for (a, b) in tr.mat().0.into_iter().zip(m.0) {
                        assert!(close(a, b), "scale {x}, {y}, {z}: {a:?} vs {b:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn rot_deg_applies_x_then_y_then_z_about_fixed_axes() {
        let rot = |r: [f64; 3], v: V| Q::from_euler_zyx_deg(r.into()).rot(v);
        // Right-handed single axes.
        assert!(close(rot([90., 0., 0.], V::Y), V(0., 0., 1.)));
        assert!(close(rot([0., 90., 0.], V(0., 0., 1.)), V(1., 0., 0.)));
        assert!(close(rot([0., 0., 90.], V(1., 0., 0.)), V::Y));
        // X first: +Y -> +Z, then Z about the fixed axis leaves +Z alone (YXZ would give -X).
        assert!(close(rot([90., 0., 90.], V::Y), V(0., 0., 1.)));
        // Rz(40)·Ry(30)·Rx(20) on +X: Rx keeps +X, Ry(30) -> (c30, 0, -s30), then Rz(40).
        let (s30, c30) = 30f64.to_radians().sin_cos();
        let (s40, c40) = 40f64.to_radians().sin_cos();
        let want = V(c40 * c30, s40 * c30, -s30);
        assert!(close(rot([20., 30., 40.], V(1., 0., 0.)), want));
    }
    #[test]
    fn negative_det_winding_orient_and_normal_consistency() {
        let mirror_x = M(
            [V(-1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
            V(2., 0., 0.),
        );
        assert_eq!(mirror_x.det(), -1.);
        assert_eq!(mirror_x.winding(), -1.);
        assert_eq!(M::orient_tri(mirror_x.winding(), [0, 1, 2]), [0, 2, 1]);
        assert!(close(mirror_x.normal(V(1., 0., 0.)), V(-1., 0., 0.)));
        assert!(close(mirror_x.normal(V(0., 1., 0.)), V(0., 1., 0.)));
        assert!(close(mirror_x.normal(V(0., 0., 1.)), V(0., 0., 1.)));

        let mirror_xyz = M(
            [V(-2., 0., 0.), V(0., -3., 0.), V(0., 0., -4.)],
            V::default(),
        );
        assert_eq!(mirror_xyz.det(), -24.);
        assert_eq!(mirror_xyz.winding(), -1.);
        let tri_src = [V(0., 0., 0.), V(1., 0., 0.), V(0., 1., 0.)];
        let geo_src = (tri_src[1] - tri_src[0]).cross(tri_src[2] - tri_src[0]);
        let idx = M::orient_tri(mirror_xyz.winding(), [0, 1, 2]);
        let tri_dst = idx.map(|i| mirror_xyz.pt(tri_src[i]));
        let geo_dst = (tri_dst[1] - tri_dst[0])
            .cross(tri_dst[2] - tri_dst[0])
            .unit();
        assert!(close(geo_dst, mirror_xyz.normal(geo_src)));

        let mirror_xy = M(
            [V(-1., 0., 0.), V(0., -1., 0.), V(0., 0., 1.)],
            V::default(),
        );
        assert_eq!(mirror_xy.det(), 1.);
        assert_eq!(mirror_xy.winding(), 1.);
        assert_eq!(M::orient_tri(mirror_xy.winding(), [0, 1, 2]), [0, 1, 2]);
        assert!(close(
            mirror_xy.normal(V(1., 1., 0.)),
            V(-1., -1., 0.).unit()
        ));
    }
}

#[test]
fn arc_preserves_tilt_near_half_turn() {
    for a in [V::Y, V(1., -2., 3.).unit()] {
        for eps in [0., 1e-8, 1e-6, 1e-4, 0.001] {
            let b = (-a + a.perp() * eps).unit();
            assert!((Q::arc(a, b).rot(a) - b).len() < 1e-9);
        }
    }
}
