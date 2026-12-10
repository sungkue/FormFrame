use super::Lights;
use crate::math::*;

pub(crate) const NEAR: f64 = 0.001;

#[derive(Clone, Copy)]
pub struct View {
    pub target: V,
    pub shake: V,
    pub fov: f64,
    pub lights: Option<Lights>,
    pub eye: V,
    pub right: V,
    pub up: V,
    pub back: V,
    pub focal: f64,
    pub w: usize,
    pub h: usize,
    pub range: [f64; 2],
    pub near: f64,
    pub focus: f64,
    pub ortho: bool,
}

impl View {
    pub(crate) fn space(self, p: V) -> V {
        let d = p - self.eye;
        V(d.dot(self.right), d.dot(self.up), -d.dot(self.back))
    }

    pub(crate) fn project(self, v: V) -> V {
        if self.ortho {
            return V(
                self.w as f64 * 0.5 + v.0 * self.focal,
                self.h as f64 * 0.5 - v.1 * self.focal,
                v.2,
            );
        }
        V(
            self.w as f64 * 0.5 + v.0 * self.focal / v.2,
            self.h as f64 * 0.5 - v.1 * self.focal / v.2,
            1. / v.2,
        )
    }

    pub(crate) fn px_world(self, p: V) -> f64 {
        if self.ortho {
            1.0 / self.focal.max(1e-6)
        } else {
            self.space(p).2.max(0.01) / self.focal.max(1e-6)
        }
    }

    pub(crate) fn world_normal(self, n: V) -> V {
        self.right * n.0 + self.up * n.1 + self.back * n.2
    }

    pub(crate) fn key(self) -> V {
        self.lights.map_or_else(
            || self.world_normal(V(-0.5, 0.75, 0.45)).unit(),
            |l| l.dir[0],
        )
    }

    pub(crate) fn normal(self, n: V) -> V {
        V(n.dot(self.right), n.dot(self.up), n.dot(self.back))
    }

    /// Depth where the directional shadow fit ends: twice the focus distance, inside the view range.
    pub(crate) fn shadow_far(self) -> f64 {
        (2. * self.focus).min(self.range[1]).max(NEAR)
    }

    pub(crate) fn shadow_region(self) -> [V; 8] {
        let far = self.shadow_far();
        std::array::from_fn(|i| {
            let d = if i & 4 == 0 { NEAR } else { far };
            let scale = if self.ortho { 1. } else { d } / (2. * self.focal);
            let x = if i & 1 == 0 { -1. } else { 1. };
            let y = if i & 2 == 0 { -1. } else { 1. };
            self.eye - self.back * d
                + self.right * (x * self.w as f64 * scale)
                + self.up * (y * self.h as f64 * scale)
        })
    }

    pub(crate) fn basis(self) -> M {
        M([self.right, self.up, self.back], V::default())
    }
}
