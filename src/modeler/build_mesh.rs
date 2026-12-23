//! Analytic shape builders. Every builder works in the shape's local frame and returns a mesh that
//! is closed once seam duplicates are welded (open tubes/lofts excepted), wound CCW seen from
//! outside, with unit outward normals and UVs laid out as non-overlapping charts inside `[0, 1]`.

use super::super::types::{Dir, RawMesh, ShapeSpec};
use super::orient_from_y;
use crate::{R, V};
use std::f64::consts::{FRAC_PI_4, PI, TAU};
#[path = "build_mesh_relief.rs"]
mod relief;
pub(crate) use relief::extrude_layer;

pub fn build_analytic_shape(shape: &ShapeSpec) -> R<RawMesh> {
    Ok(match shape {
        ShapeSpec::Socket => RawMesh::default(),
        ShapeSpec::Relief(mesh) => (**mesh).clone(),
        ShapeSpec::Box { size, bevel, segs } => {
            if *bevel > 0.0 {
                let width = segs.saturating_add(3);
                super::check_grid(width, width.saturating_mul(6))?;
            }
            box_mesh(*size, *bevel, *segs)
        }
        ShapeSpec::Sphere {
            r,
            scale,
            segs,
            rings,
        } => {
            super::check_grid(segs.saturating_add(1), rings.saturating_add(1))?;
            scaled(sphere(*r, *segs, *rings), *scale)
        }
        ShapeSpec::Cyl {
            r_bottom,
            r_top,
            h,
            axis,
            segs,
        }
        | ShapeSpec::Cone {
            r_bottom,
            r_top,
            h,
            axis,
            segs,
        } => {
            // Two wall rings and two caps.
            super::check_grid(segs.saturating_add(1), 4)?;
            oriented(frustum(*r_bottom, *r_top, *h, *segs)?, *axis)
        }
        ShapeSpec::Torus {
            r,
            tube,
            axis,
            arc_deg,
            segs,
            tube_segs,
        } => {
            super::check_grid(tube_segs.saturating_add(1), segs.saturating_add(3))?;
            oriented(torus(*r, *tube, *arc_deg, *segs, *tube_segs), *axis)
        }
        ShapeSpec::Ring {
            r_outer,
            r_inner,
            h,
            axis,
            segs,
        } => {
            // Four wall rings and two annuli of two rings each.
            super::check_grid(segs.saturating_add(1), 8)?;
            oriented(ring(*r_outer, *r_inner, *h, *segs), *axis)
        }
        ShapeSpec::Tube {
            path,
            r_start,
            r_end,
            segs,
            cap,
        } => {
            super::check_grid(segs.saturating_add(1), path.len().saturating_add(4))?;
            tube(path, *r_start, *r_end, *segs, *cap)?
        }
        ShapeSpec::Revolve {
            profile,
            axis,
            segs,
            angle_deg,
            scale,
        } => {
            super::check_grid(segs.saturating_add(3), profile.len().saturating_add(2))?;
            scaled(
                oriented(revolve(profile, *segs, *angle_deg)?, *axis),
                *scale,
            )
        }
        ShapeSpec::Loft {
            along,
            sections,
            closed_caps,
        } => {
            let width = sections.iter().map(|s| s.1.len()).max().unwrap_or(0);
            super::check_grid(width.saturating_add(1), sections.len().saturating_add(2))?;
            oriented(loft(sections, *closed_caps)?, *along)
        }
        ShapeSpec::Sweep {
            profile,
            path,
            scale_end,
            twist_deg,
            closed_caps,
        } => {
            super::check_grid(
                profile.len().saturating_add(1),
                path.len().saturating_add(2),
            )?;
            sweep(profile, path, *scale_end, *twist_deg, *closed_caps)?
        }
        ShapeSpec::Extrude2d {
            polygon,
            from,
            to,
            axis,
        } => oriented(extrude2d(polygon, *from, *to)?, *axis),
        ShapeSpec::Compound { items } => {
            let mut sub_meshes = Vec::with_capacity(items.len());
            for sub in items {
                let mut m = build_analytic_shape(&sub.shape)?;
                let rot = super::super::units::solve_rotation(None, sub.rot_deg, V(0.0, 0.0, 1.0));
                let flip = sub.scale.iter().filter(|&&s| s < 0.0).count() % 2 == 1;
                for p in &mut m.pos {
                    let sp = V(p.0 * sub.scale[0], p.1 * sub.scale[1], p.2 * sub.scale[2]);
                    *p = sub.pos + rot.rot(sp);
                }
                for n in &mut m.nrm {
                    let sn = V(
                        n.0 / sub.scale[0].abs().max(1e-9) * sub.scale[0].signum(),
                        n.1 / sub.scale[1].abs().max(1e-9) * sub.scale[1].signum(),
                        n.2 / sub.scale[2].abs().max(1e-9) * sub.scale[2].signum(),
                    );
                    *n = rot.rot(sn).unit();
                }
                if flip {
                    for t in &mut m.tris {
                        t.swap(1, 2);
                    }
                }
                sub_meshes.push(m);
            }
            super::merge_raw_meshes(&sub_meshes)
        }
        ShapeSpec::Skin { .. } | ShapeSpec::Shell { .. } | ShapeSpec::Pattern { .. } => {
            return crate::fail(
                "build_analytic_shape: skin/shell/pattern parts are realized by build::sdf and build::pattern",
            );
        }
    })
}

// ---------------------------------------------------------------- UV atlas

/// Gap between charts so bilinear filtering never bleeds into a neighbour chart.
const PAD: f64 = 0.004;
/// Charts with caps keep the lower 3/4 of the sheet for bodies and the top strip for caps.
const CAP_V0: f64 = 0.75;

#[derive(Clone, Copy)]
struct Rect {
    u0: f64,
    v0: f64,
    u1: f64,
    v1: f64,
}

impl Rect {
    const FULL: Rect = Rect {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };
    fn at(self, u: f64, v: f64) -> [f64; 2] {
        [
            self.u0 + (self.u1 - self.u0) * u,
            self.v0 + (self.v1 - self.v0) * v,
        ]
    }
    fn inset(self) -> Rect {
        Rect {
            u0: self.u0 + PAD,
            v0: self.v0 + PAD,
            u1: self.u1 - PAD,
            v1: self.v1 - PAD,
        }
    }
}

/// `bodies` strips stacked bottom-up, `caps` cells side by side across the top strip.
fn atlas(bodies: usize, caps: usize) -> (Vec<Rect>, Vec<Rect>) {
    let top = if caps == 0 { 1.0 } else { CAP_V0 };
    let single = bodies + caps == 1;
    let fix = |r: Rect| if single { r } else { r.inset() };
    let body = (0..bodies)
        .map(|i| {
            fix(Rect {
                u0: 0.0,
                v0: top * i as f64 / bodies as f64,
                u1: 1.0,
                v1: top * (i + 1) as f64 / bodies as f64,
            })
        })
        .collect();
    let cap = (0..caps)
        .map(|i| {
            fix(Rect {
                u0: i as f64 / caps as f64,
                v0: CAP_V0,
                u1: (i + 1) as f64 / caps as f64,
                v1: 1.0,
            })
        })
        .collect();
    (body, cap)
}

/// Uniformly scales 2D points into `rect`, centered, preserving aspect.
fn fit(pts: &[[f64; 2]], rect: Rect) -> Vec<[f64; 2]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let (w, h) = ((hi[0] - lo[0]).max(1e-12), (hi[1] - lo[1]).max(1e-12));
    let s = ((rect.u1 - rect.u0) / w).min((rect.v1 - rect.v0) / h);
    let off = [
        rect.u0 + 0.5 * ((rect.u1 - rect.u0) - w * s),
        rect.v0 + 0.5 * ((rect.v1 - rect.v0) - h * s),
    ];
    pts.iter()
        .map(|p| [off[0] + (p[0] - lo[0]) * s, off[1] + (p[1] - lo[1]) * s])
        .collect()
}

// ---------------------------------------------------------------- mesh assembly

#[derive(Default)]
struct Mb(RawMesh);

impl Mb {
    fn vert(&mut self, p: V, n: V, uv: [f64; 2]) -> u32 {
        let m = &mut self.0;
        m.pos.push(p);
        m.nrm.push(n.unit());
        m.uv.push([uv[0] as f32, uv[1] as f32]);
        (m.pos.len() - 1) as u32
    }
    /// Skips triangles with coinciding corners (collapsed rings at poles, tips and pinches).
    fn tri(&mut self, a: u32, b: u32, c: u32) {
        let p = &self.0.pos;
        let (pa, pb, pc) = (p[a as usize].a(), p[b as usize].a(), p[c as usize].a());
        if pa != pb && pb != pc && pc != pa {
            self.0.tris.push([a, b, c]);
        }
    }
    /// Drops vertices no triangle uses (spare pole/seam copies), keeping index order.
    fn done(self) -> RawMesh {
        let m = self.0;
        let mut used = vec![false; m.pos.len()];
        for t in &m.tris {
            for &i in t {
                used[i as usize] = true;
            }
        }
        let mut remap = vec![0u32; m.pos.len()];
        let mut out = RawMesh::default();
        for (i, &u) in used.iter().enumerate() {
            if u {
                remap[i] = out.pos.len() as u32;
                out.pos.push(m.pos[i]);
                out.nrm.push(m.nrm[i]);
                out.uv.push(m.uv[i]);
            }
        }
        out.tris = m
            .tris
            .iter()
            .map(|t| t.map(|i| remap[i as usize]))
            .collect();
        out
    }
}

/// Rings swept along a generator: ring `i + 1` follows ring `i`. Every ring runs CCW around the
/// generator (ring frame `N x T = B`, points `N cos + B sin`), which makes each quad face outward.
struct Lathe<'a> {
    rings: &'a [Vec<V>],
    /// Per ring: one `u` per point, plus the closing `u` (1.0) when `closed`.
    u: &'a [Vec<f64>],
    v: &'a [f64],
    /// Ring loops wrap around; the seam column is duplicated for UV continuity.
    closed: bool,
    /// Apex before the first ring / after the last ring as `(position, v)`.
    start_pole: Option<(V, f64)>,
    end_pole: Option<(V, f64)>,
    rect: Rect,
}

impl Lathe<'_> {
    fn emit(&self, mb: &mut Mb) {
        let nr = self.rings.len();
        let m = self.rings[0].len();
        let cols = if self.closed { m + 1 } else { m };
        let pt = |i: usize, j: usize| self.rings[i][j % m];
        // Area-weighted normals keyed by ring point, so seam copies share one smooth normal.
        let looped = nr > 3
            && self.rings[0]
                .iter()
                .zip(&self.rings[nr - 1])
                .all(|(a, b)| a.a() == b.a());
        let key = |i: usize, j: usize| {
            let row = if looped && i == nr - 1 { 0 } else { i };
            row * m + j % m
        };
        let mut acc = vec![V::default(); nr * m];
        let mut add = |i: usize, j: usize, n: V| {
            let k = key(i, j);
            acc[k] = acc[k] + n;
        };
        for i in 0..nr - 1 {
            for j in 0..cols - 1 {
                let (a, b, c, d) = (pt(i, j), pt(i + 1, j), pt(i, j + 1), pt(i + 1, j + 1));
                let n1 = (b - a).cross(c - a);
                let n2 = (b - c).cross(d - c);
                add(i, j, n1);
                add(i + 1, j, n1 + n2);
                add(i, j + 1, n1 + n2);
                add(i + 1, j + 1, n2);
            }
        }
        let fan = |i: usize, j: usize, p: V, start: bool| {
            let (a, b) = (pt(i, j), pt(i, j + 1));
            if start {
                (a - p).cross(b - p)
            } else {
                (p - a).cross(b - a)
            }
        };
        if let Some((p, _)) = self.start_pole {
            for j in 0..cols - 1 {
                let n = fan(0, j, p, true);
                add(0, j, n);
                add(0, j + 1, n);
            }
        }
        if let Some((p, _)) = self.end_pole {
            for j in 0..cols - 1 {
                let n = fan(nr - 1, j, p, false);
                add(nr - 1, j, n);
                add(nr - 1, j + 1, n);
            }
        }
        let base = mb.0.pos.len() as u32;
        for i in 0..nr {
            for j in 0..cols {
                mb.vert(
                    pt(i, j),
                    acc[key(i, j)],
                    self.rect.at(self.u[i][j], self.v[i]),
                );
            }
        }
        let id = |i: usize, j: usize| base + (i * cols + j) as u32;
        for i in 0..nr - 1 {
            for j in 0..cols - 1 {
                mb.tri(id(i, j), id(i + 1, j), id(i, j + 1));
                mb.tri(id(i, j + 1), id(i + 1, j), id(i + 1, j + 1));
            }
        }
        // One apex copy per column so each fan triangle gets its own mid-column u.
        for (pole, ring, start) in [(self.start_pole, 0, true), (self.end_pole, nr - 1, false)] {
            let Some((p, v)) = pole else { continue };
            for j in 0..cols - 1 {
                let um = 0.5 * (self.u[ring][j] + self.u[ring][j + 1]);
                let apex = mb.vert(p, fan(ring, j, p, start), self.rect.at(um, v));
                if start {
                    mb.tri(apex, id(ring, j), id(ring, j + 1));
                } else {
                    mb.tri(id(ring, j), apex, id(ring, j + 1));
                }
            }
        }
    }
}

/// Right-handed in-plane basis `(e1, e2)` with `e1 x e2 = n`, so CCW in 2D is CCW seen from `+n`.
pub(super) fn plane_basis(n: V) -> (V, V) {
    let e1 = n.perp();
    (e1, n.unit().cross(e1))
}

pub(super) fn signed_area(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        * 0.5
}

fn area2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Ear clipping of a simple CCW polygon (concave allowed, repeated points allowed).
/// Returns CCW index triples, or `None` when no ear exists (self-intersecting outline).
pub(super) fn ear_clip(p: &[[f64; 2]]) -> Option<Vec<[usize; 3]>> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in p {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let eps = 1e-14 * span * span;
    let inside = |q: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        q != a
            && q != b
            && q != c
            && area2(a, b, q) >= 0.0
            && area2(b, c, q) >= 0.0
            && area2(c, a, q) >= 0.0
    };
    let mut idx: Vec<usize> = (0..p.len()).collect();
    let mut out = Vec::with_capacity(p.len().saturating_sub(2));
    let (mut k, mut misses) = (0usize, 0usize);
    while idx.len() > 3 {
        let m = idx.len();
        let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k % m], idx[(k + 1) % m]);
        let (a, b, c) = (p[ia], p[ib], p[ic]);
        let cr = area2(a, b, c);
        let clip = if a == b || b == c {
            // Exact duplicate vertex only: never drop distinct collinear vertices so side-wall edges match 1:1.
            true
        } else if cr > eps && !idx.iter().any(|&q| inside(p[q], a, b, c)) {
            out.push([ia, ib, ic]);
            true
        } else {
            false
        };
        if clip {
            let at = k % m;
            idx.remove(at);
            k = if at == 0 { idx.len() - 1 } else { at - 1 };
            misses = 0;
        } else {
            k = (k + 1) % m;
            misses += 1;
            if misses > m {
                return None;
            }
        }
    }
    if idx.len() == 3 && area2(p[idx[0]], p[idx[1]], p[idx[2]]) > eps {
        out.push([idx[0], idx[1], idx[2]]);
    }
    Some(out)
}

/// Planar cap over a closed loop (any winding) facing `n`, triangulated by ear clipping.
/// Collapsed loops (a tip) need no cap and emit nothing.
fn cap(mb: &mut Mb, loop3: &[V], n: V, rect: Rect) -> R<()> {
    let (e1, e2) = plane_basis(n);
    let mut order: Vec<usize> = Vec::with_capacity(loop3.len());
    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(loop3.len());
    for (i, &p) in loop3.iter().enumerate() {
        let q = [p.dot(e1), p.dot(e2)];
        if pts
            .last()
            .is_none_or(|prev| (prev[0] - q[0]).hypot(prev[1] - q[1]) > 1e-11)
        {
            pts.push(q);
            order.push(i);
        }
    }
    while pts.len() > 1
        && (pts[0][0] - pts[pts.len() - 1][0]).hypot(pts[0][1] - pts[pts.len() - 1][1]) <= 1e-11
    {
        pts.pop();
        order.pop();
    }
    let area = signed_area(&pts);
    let span = loop3
        .iter()
        .map(|&p| (p - loop3[0]).len())
        .fold(0.0, f64::max);
    if area.abs() <= 1e-12 * span * span {
        return Ok(());
    }
    if area < 0.0 {
        pts.reverse();
        order.reverse();
    }
    let Some(tris) = ear_clip(&pts) else {
        return crate::fail_hint(
            "cap outline self-intersects",
            "list profile/section/polygon points in order around the outline without crossings",
        );
    };
    let uv = fit(&pts, rect);
    let ids: Vec<u32> = (0..pts.len())
        .map(|k| mb.vert(loop3[order[k]], n, uv[k]))
        .collect();
    for [a, b, c] in tris {
        mb.tri(ids[a], ids[b], ids[c]);
    }
    Ok(())
}

/// Convex cap as a fan around `center`, facing `n`.
fn fan_cap(mb: &mut Mb, center: V, ring: &[V], n: V, rect: Rect) {
    let (e1, e2) = plane_basis(n);
    let mut pts: Vec<[f64; 2]> = vec![[center.dot(e1), center.dot(e2)]];
    pts.extend(ring.iter().map(|&p| [p.dot(e1), p.dot(e2)]));
    let uv = fit(&pts, rect);
    let c = mb.vert(center, n, uv[0]);
    let ids: Vec<u32> = ring
        .iter()
        .enumerate()
        .map(|(k, &p)| mb.vert(p, n, uv[k + 1]))
        .collect();
    let m = ids.len();
    let ccw = (ring[0] - center).cross(ring[1] - center).dot(n) > 0.0;
    for j in 0..m {
        let (a, b) = (ids[j], ids[(j + 1) % m]);
        if ccw {
            mb.tri(c, a, b);
        } else {
            mb.tri(c, b, a);
        }
    }
}

fn oriented(mut m: RawMesh, axis: Dir) -> RawMesh {
    for p in &mut m.pos {
        *p = orient_from_y(*p, axis);
    }
    for n in &mut m.nrm {
        *n = orient_from_y(*n, axis);
    }
    m
}

/// Non-uniform scale with inverse-transpose normals; a mirroring scale flips winding back outward.
fn scaled(mut m: RawMesh, s: [f64; 3]) -> RawMesh {
    let safe = s.map(|k| if k == 0.0 { 1e-12 } else { k });
    for p in &mut m.pos {
        *p = V(p.0 * s[0], p.1 * s[1], p.2 * s[2]);
    }
    for n in &mut m.nrm {
        *n = V(n.0 / safe[0], n.1 / safe[1], n.2 / safe[2]).unit();
    }
    if s[0] * s[1] * s[2] < 0.0 {
        for t in &mut m.tris {
            t.swap(1, 2);
        }
    }
    m
}

fn circle(r: f64, y: f64, m: usize, arc: f64, closed: bool) -> Vec<V> {
    let n = if closed { m } else { m + 1 };
    (0..n)
        .map(|j| {
            let th = arc * (j as f64 / m as f64);
            V(r * th.cos(), y, r * th.sin())
        })
        .collect()
}

pub(crate) fn patch(rows: &[Vec<V>], wrap: bool, area_uv: bool) -> R<RawMesh> {
    let n = rows.len();
    let m = rows.first().map_or(0, Vec::len);
    if n < 2 || m < if wrap { 3 } else { 2 } || rows.iter().any(|r| r.len() != m) {
        return crate::fail("patch needs equal-length rows, at least 2x2 (2x3 with wrap)");
    }
    if rows
        .iter()
        .flatten()
        .any(|p| !p.a().into_iter().all(f64::is_finite))
    {
        return crate::fail("patch coordinates must be finite");
    }
    let mut mb = Mb::default();
    Lathe {
        rings: rows,
        u: &uniform_u(if wrap { m } else { m - 1 }, n),
        v: &(0..n)
            .map(|i| i as f64 / (n - 1) as f64)
            .collect::<Vec<_>>(),
        closed: wrap,
        start_pole: None,
        end_pole: None,
        rect: Rect::FULL,
    }
    .emit(&mut mb);
    if area_uv {
        // The emitted grid still has its original stride here, including unused pole copies.
        let stride = m + usize::from(wrap);
        let mut bands = vec![(0.0, 0usize); n - 1];
        for &tri in &mb.0.tris {
            let [a, b, c] = tri.map(|i| mb.0.pos[i as usize]);
            let band = &mut bands[*tri.iter().min().unwrap() as usize / stride];
            band.0 += (b - a).cross(c - a).len();
            band.1 += 1;
        }
        let mut v = vec![0.0; n];
        for (i, (area, count)) in bands.into_iter().enumerate() {
            if count == 0 || !area.is_finite() || area <= 0.0 {
                return crate::fail("patch has an empty or collapsed UV band");
            }
            v[i + 1] = v[i] + area / count as f64;
        }
        for (i, uv) in mb.0.uv.iter_mut().enumerate() {
            uv[1] = (v[i / stride] / v[n - 1]) as f32;
        }
    }
    let mesh = mb.done();
    if mesh.tris.is_empty() || mesh.nrm.iter().any(|v| v.len() < 0.5) {
        return crate::fail("patch has collapsed or folded cells, check point order");
    }
    Ok(mesh)
}

fn uniform_u(m: usize, rings: usize) -> Vec<Vec<f64>> {
    vec![(0..=m).map(|j| j as f64 / m as f64).collect(); rings]
}

/// Cumulative arc-length fractions of a closed loop, `len + 1` entries ending at exactly 1.
fn loop_u(pts: &[V]) -> Vec<f64> {
    let n = pts.len();
    let mut s = vec![0.0; n + 1];
    for i in 0..n {
        s[i + 1] = s[i] + (pts[(i + 1) % n] - pts[i]).len();
    }
    let total = s[n];
    if total <= 0.0 {
        return (0..=n).map(|j| j as f64 / n as f64).collect();
    }
    s.iter_mut().for_each(|x| *x /= total);
    s[n] = 1.0;
    s
}

// ---------------------------------------------------------------- primitives

fn box_mesh(size: [f64; 3], bevel: f64, segs: usize) -> RawMesh {
    let h = size.map(|s| 0.5 * s);
    let b = bevel.clamp(0.0, h[0].min(h[1]).min(h[2]));
    let steps = segs.div_ceil(2).max(1);
    let coords: Vec<Vec<f64>> = h.iter().map(|&hk| bevel_coords(hk, b, steps)).collect();
    let inner = h.map(|hk| hk - b);
    // (normal axis, sign, in-face axes with a1 x a2 = sign * e_axis)
    const FACES: [(usize, f64, usize, usize); 6] = [
        (0, 1.0, 1, 2),
        (0, -1.0, 2, 1),
        (1, 1.0, 2, 0),
        (1, -1.0, 0, 2),
        (2, 1.0, 0, 1),
        (2, -1.0, 1, 0),
    ];
    let mut mb = Mb::default();
    for (f, &(k, s, a1, a2)) in FACES.iter().enumerate() {
        let cell = Rect {
            u0: (f % 3) as f64 / 3.0,
            v0: (f / 3) as f64 / 2.0,
            u1: (f % 3 + 1) as f64 / 3.0,
            v1: (f / 3 + 1) as f64 / 2.0,
        }
        .inset();
        let mut face_n = [0.0; 3];
        face_n[k] = s;
        let (c1, c2) = (&coords[a1], &coords[a2]);
        let base = mb.0.pos.len() as u32;
        for &x2 in c2 {
            for &x1 in c1 {
                let mut p = [0.0; 3];
                p[k] = s * h[k];
                p[a1] = x1;
                p[a2] = x2;
                let (pos, nrm) = if b > 0.0 {
                    // Rounded box: push the point out from the inner box by the bevel radius.
                    let q = V(
                        p[0].clamp(-inner[0], inner[0]),
                        p[1].clamp(-inner[1], inner[1]),
                        p[2].clamp(-inner[2], inner[2]),
                    );
                    let n = (V::from(p) - q).unit();
                    (q + n * b, n)
                } else {
                    (V::from(p), V::from(face_n))
                };
                let uv = cell.at(
                    (x1 + h[a1]) / (2.0 * h[a1]).max(1e-12),
                    (x2 + h[a2]) / (2.0 * h[a2]).max(1e-12),
                );
                mb.vert(pos, nrm, uv);
            }
        }
        let w = c1.len() as u32;
        for i2 in 0..c2.len() as u32 - 1 {
            for i1 in 0..w - 1 {
                let v00 = base + i2 * w + i1;
                let (v10, v01) = (v00 + 1, v00 + w);
                mb.tri(v00, v10, v01 + 1);
                mb.tri(v00, v01 + 1, v01);
            }
        }
    }
    mb.done()
}

/// Opt-in microbevel radius for hard-surface boxes: real manufactured edges are never knife-sharp,
/// so a small rounded edge catches a specular highlight. 2% of the shortest side, capped at 5 mm.
pub(crate) fn micro_bevel(size: [f64; 3]) -> f64 {
    (0.02 * size[0].min(size[1]).min(size[2])).min(0.005)
}

/// Face grid coordinates along one axis: rounded zones sampled at equal angles, flat zone between.
fn bevel_coords(h: f64, b: f64, steps: usize) -> Vec<f64> {
    if b <= 0.0 {
        return vec![-h, h];
    }
    let inner = h - b;
    // Each face covers half of the 90-degree edge arc; the last sample lands exactly on the edge.
    let arc = |j: usize| {
        if j == steps {
            h
        } else {
            inner + b * (FRAC_PI_4 * j as f64 / steps as f64).tan()
        }
    };
    let mut c: Vec<f64> = (1..=steps).rev().map(|j| -arc(j)).collect();
    c.push(-inner);
    if inner > 0.0 {
        c.push(inner);
    }
    c.extend((1..=steps).map(arc));
    c
}

fn sphere(r: f64, segs: usize, rings: usize) -> RawMesh {
    let (m, nb) = (segs.max(3), rings.max(2));
    let ring_pts: Vec<Vec<V>> = (1..nb)
        .map(|i| {
            let phi = PI * i as f64 / nb as f64;
            circle(r * phi.sin(), -r * phi.cos(), m, TAU, true)
        })
        .collect();
    let v: Vec<f64> = (1..nb).map(|i| i as f64 / nb as f64).collect();
    let mut mb = Mb::default();
    Lathe {
        rings: &ring_pts,
        u: &uniform_u(m, ring_pts.len()),
        v: &v,
        closed: true,
        start_pole: Some((V(0.0, -r, 0.0), 0.0)),
        end_pole: Some((V(0.0, r, 0.0), 1.0)),
        rect: Rect::FULL,
    }
    .emit(&mut mb);
    mb.done()
}

/// Cylinder or cone frustum along +Y, centered; a zero radius end becomes an apex.
fn frustum(rb: f64, rt: f64, h: f64, segs: usize) -> R<RawMesh> {
    let m = segs.max(3);
    let (y0, y1) = (-0.5 * h, 0.5 * h);
    if rb <= 0.0 && rt <= 0.0 {
        return crate::fail_hint(
            "cylinder/cone has zero radius at both ends",
            "give r_bottom or r_top a positive length",
        );
    }
    let caps = usize::from(rb > 0.0) + usize::from(rt > 0.0);
    let (body, cells) = atlas(1, caps);
    let (mut rings, mut v) = (Vec::new(), Vec::new());
    let (mut start_pole, mut end_pole) = (None, None);
    if rb > 0.0 {
        rings.push(circle(rb, y0, m, TAU, true));
        v.push(0.0);
    } else {
        start_pole = Some((V(0.0, y0, 0.0), 0.0));
    }
    if rt > 0.0 {
        rings.push(circle(rt, y1, m, TAU, true));
        v.push(1.0);
    } else {
        end_pole = Some((V(0.0, y1, 0.0), 1.0));
    }
    let mut mb = Mb::default();
    Lathe {
        rings: &rings,
        u: &uniform_u(m, rings.len()),
        v: &v,
        closed: true,
        start_pole,
        end_pole,
        rect: body[0],
    }
    .emit(&mut mb);
    let mut cell = cells.iter();
    if rb > 0.0 {
        fan_cap(
            &mut mb,
            V(0.0, y0, 0.0),
            &rings[0],
            V(0.0, -1.0, 0.0),
            *cell.next().unwrap(),
        );
    }
    if rt > 0.0 {
        fan_cap(
            &mut mb,
            V(0.0, y1, 0.0),
            rings.last().unwrap(),
            V::Y,
            *cell.next().unwrap(),
        );
    }
    Ok(mb.done())
}

/// Torus around +Y; `arc_deg < 360` leaves an open sector closed by two disc caps.
fn torus(r: f64, t: f64, arc_deg: f64, segs: usize, tube_segs: usize) -> RawMesh {
    let full = arc_deg >= 360.0 - 1e-9;
    let arc = arc_deg.min(360.0).to_radians();
    let (ns, mt) = (segs.max(3), tube_segs.max(3));
    // The full torus repeats ring 0 at the end with bit-identical positions (theta = 0).
    let theta = |i: usize| {
        if full && i == ns {
            0.0
        } else {
            arc * (i as f64 / ns as f64)
        }
    };
    let center = |th: f64| V(r * th.cos(), 0.0, r * th.sin());
    let rings: Vec<Vec<V>> = (0..=ns)
        .map(|i| {
            let th = theta(i);
            let (c, n) = (center(th), V(th.cos(), 0.0, th.sin()));
            // Ring frame: N radial, T along the circle, B = N x T = -Y.
            (0..mt)
                .map(|j| {
                    let ph = TAU * j as f64 / mt as f64;
                    c + n * (t * ph.cos()) - V::Y * (t * ph.sin())
                })
                .collect()
        })
        .collect();
    let v: Vec<f64> = (0..=ns).map(|i| i as f64 / ns as f64).collect();
    let (body, cells) = atlas(1, if full { 0 } else { 2 });
    let mut mb = Mb::default();
    Lathe {
        rings: &rings,
        u: &uniform_u(mt, rings.len()),
        v: &v,
        closed: true,
        start_pole: None,
        end_pole: None,
        rect: body[0],
    }
    .emit(&mut mb);
    if !full {
        let tangent = |th: f64| V(-th.sin(), 0.0, th.cos());
        fan_cap(&mut mb, center(0.0), &rings[0], -tangent(0.0), cells[0]);
        fan_cap(&mut mb, center(arc), &rings[ns], tangent(arc), cells[1]);
    }
    mb.done()
}

/// Annular prism along +Y: outer wall, inner wall facing the axis, two annulus caps.
fn ring(ro: f64, ri: f64, h: f64, segs: usize) -> RawMesh {
    let m = segs.max(3);
    let (y0, y1) = (-0.5 * h, 0.5 * h);
    let (body, cells) = atlas(2, 2);
    let outer = [circle(ro, y0, m, TAU, true), circle(ro, y1, m, TAU, true)];
    // Running the inner wall top-to-bottom reverses its frame, so it faces the axis.
    let inner = [circle(ri, y1, m, TAU, true), circle(ri, y0, m, TAU, true)];
    let mut mb = Mb::default();
    for (rings, rect) in [(&outer, body[0]), (&inner, body[1])] {
        Lathe {
            rings,
            u: &uniform_u(m, 2),
            v: &[0.0, 1.0],
            closed: true,
            start_pole: None,
            end_pole: None,
            rect,
        }
        .emit(&mut mb);
    }
    annulus(&mut mb, &outer[0], &inner[1], V(0.0, -1.0, 0.0), cells[0]);
    annulus(&mut mb, &outer[1], &inner[0], V::Y, cells[1]);
    mb.done()
}

fn annulus(mb: &mut Mb, outer: &[V], inner: &[V], n: V, rect: Rect) {
    let (e1, e2) = plane_basis(n);
    let pts: Vec<[f64; 2]> = outer
        .iter()
        .chain(inner)
        .map(|&p| [p.dot(e1), p.dot(e2)])
        .collect();
    let uv = fit(&pts, rect);
    let m = outer.len();
    let ids: Vec<u32> = outer
        .iter()
        .chain(inner)
        .enumerate()
        .map(|(k, &p)| mb.vert(p, n, uv[k]))
        .collect();
    let ccw = (outer[1] - inner[0]).cross(outer[0] - inner[0]).dot(n) > 0.0;
    for j in 0..m {
        let j1 = (j + 1) % m;
        let (o0, o1, i0, i1) = (ids[j], ids[j1], ids[m + j], ids[m + j1]);
        if ccw {
            mb.tri(i0, o1, o0);
            mb.tri(i0, i1, o1);
        } else {
            mb.tri(i0, o0, o1);
            mb.tri(i0, o1, i1);
        }
    }
}

// ---------------------------------------------------------------- paths

/// Parallel-transport (Bishop) frames along a polyline with arc length.
struct Frames {
    c: Vec<V>,
    t: Vec<V>,
    n: Vec<V>,
    b: Vec<V>,
    /// Arc-length fraction per point, 0 at the start and 1 at the end.
    s: Vec<f64>,
}

fn frames(path: &[V], what: &str) -> R<Frames> {
    let mut c: Vec<V> = Vec::with_capacity(path.len());
    for &p in path {
        if c.last().is_none_or(|q: &V| (p - *q).len() > 1e-12) {
            c.push(p);
        }
    }
    if c.len() < 2 {
        return crate::fail_hint(
            format!("{what} path needs at least two distinct points"),
            "give the path as two or more different [x, y, z] points",
        );
    }
    let k = c.len();
    let seg: Vec<V> = (0..k - 1).map(|i| (c[i + 1] - c[i]).unit()).collect();
    let t: Vec<V> = (0..k)
        .map(|i| {
            if i == 0 {
                seg[0]
            } else if i == k - 1 {
                seg[k - 2]
            } else {
                let avg = seg[i - 1] + seg[i];
                if avg.len() > 1e-9 {
                    avg.unit()
                } else {
                    seg[i - 1]
                }
            }
        })
        .collect();
    let mut n = vec![t[0].perp()];
    for i in 1..k {
        let carried = crate::Q::arc(t[i - 1], t[i]).rot(n[i - 1]);
        n.push((carried - t[i] * carried.dot(t[i])).unit());
    }
    let b: Vec<V> = (0..k).map(|i| n[i].cross(t[i])).collect();
    let mut s = vec![0.0; k];
    for i in 1..k {
        s[i] = s[i - 1] + (c[i] - c[i - 1]).len();
    }
    let total = s[k - 1];
    s.iter_mut().for_each(|x| *x /= total);
    Ok(Frames { c, t, n, b, s })
}

/// Circular tube along a 3D path; a zero end radius closes that end to a point.
fn tube(path: &[V], r_start: f64, r_end: f64, segs: usize, cap: bool) -> R<RawMesh> {
    let f = frames(path, "tube")?;
    let m = segs.max(3);
    let k = f.c.len();
    let radius = |i: usize| r_start + (r_end - r_start) * f.s[i];
    let lo = usize::from(r_start <= 0.0);
    let hi = k - usize::from(r_end <= 0.0);
    if lo >= hi {
        return crate::fail_hint(
            "tube has no section with a positive radius",
            "give r_start or r_end a positive length",
        );
    }
    let rings: Vec<Vec<V>> = (lo..hi)
        .map(|i| {
            (0..m)
                .map(|j| {
                    let ph = TAU * j as f64 / m as f64;
                    f.c[i] + (f.n[i] * ph.cos() + f.b[i] * ph.sin()) * radius(i)
                })
                .collect()
        })
        .collect();
    let v: Vec<f64> = (lo..hi).map(|i| f.s[i]).collect();
    let caps_at = [cap && lo == 0, cap && hi == k];
    let (body, cells) = atlas(1, caps_at.iter().filter(|&&c| c).count());
    let mut mb = Mb::default();
    Lathe {
        rings: &rings,
        u: &uniform_u(m, rings.len()),
        v: &v,
        closed: true,
        start_pole: (lo == 1).then(|| (f.c[0], 0.0)),
        end_pole: (hi == k - 1).then(|| (f.c[k - 1], 1.0)),
        rect: body[0],
    }
    .emit(&mut mb);
    let mut cell = cells.iter();
    if caps_at[0] {
        fan_cap(&mut mb, f.c[0], &rings[0], -f.t[0], *cell.next().unwrap());
    }
    if caps_at[1] {
        fan_cap(
            &mut mb,
            f.c[k - 1],
            rings.last().unwrap(),
            f.t[k - 1],
            *cell.next().unwrap(),
        );
    }
    Ok(mb.done())
}

/// Profile `[r, y]` revolved around +Y. Endpoints on the axis become poles, endpoints off the
/// axis get flat axis caps, and a partial sweep gets the profile polygon as its two side caps.
/// A profile whose last point repeats its first is a closed wall section: it keeps its hole.
fn revolve(profile: &[[f64; 2]], segs: usize, angle_deg: f64) -> R<RawMesh> {
    let mut prof: Vec<[f64; 2]> = Vec::with_capacity(profile.len());
    for p in profile {
        let q = [p[0].max(0.0), p[1]];
        if prof.last() != Some(&q) {
            prof.push(q);
        }
    }
    // Closing the profile along the axis gives the revolved region; make it CCW in (r, y).
    let mut closed = vec![[0.0, prof.first().map_or(0.0, |p| p[1])]];
    closed.extend(prof.iter().copied());
    closed.push([0.0, prof.last().map_or(0.0, |p| p[1])]);
    let area = signed_area(&closed);
    if prof.len() < 2 || area.abs() < 1e-14 {
        return crate::fail_hint(
            "revolve profile encloses no area",
            "give at least two [r, y] points with r > 0 somewhere, ordered along the outline",
        );
    }
    if area < 0.0 {
        prof.reverse();
    }
    let full = angle_deg >= 360.0 - 1e-9;
    let ang = angle_deg.min(360.0).to_radians();
    let m = segs.max(3);
    // A closed section that touches the axis has no hole. It keeps the poles and caps.
    let wall = prof.len() > 3 && prof.first() == prof.last() && prof.iter().all(|p| p[0] > 0.0);
    let first_pole = prof[0][0] == 0.0;
    let last_pole = prof[prof.len() - 1][0] == 0.0;
    let ring_range = usize::from(first_pole)..prof.len() - usize::from(last_pole);
    let mut arc = vec![0.0; prof.len()];
    for i in 1..prof.len() {
        arc[i] = arc[i - 1] + (prof[i][0] - prof[i - 1][0]).hypot(prof[i][1] - prof[i - 1][1]);
    }
    let total = arc[prof.len() - 1].max(1e-12);
    let rings: Vec<Vec<V>> = ring_range
        .clone()
        .map(|i| circle(prof[i][0], prof[i][1], m, ang, full))
        .collect();
    let v: Vec<f64> = ring_range.clone().map(|i| arc[i] / total).collect();
    let axis_caps = [!first_pole && !wall, !last_pole && !wall];
    let n_caps = axis_caps.iter().filter(|&&c| c).count() + if full { 0 } else { 2 };
    let (body, cells) = atlas(1, n_caps);
    let mut mb = Mb::default();
    let y_end = |first: bool| {
        if first {
            prof[0][1]
        } else {
            prof[prof.len() - 1][1]
        }
    };
    Lathe {
        rings: &rings,
        u: &uniform_u(m, rings.len()),
        v: &v,
        closed: full,
        start_pole: first_pole.then(|| (V(0.0, prof[0][1], 0.0), 0.0)),
        end_pole: last_pole.then(|| (V(0.0, y_end(false), 0.0), 1.0)),
        rect: body[0],
    }
    .emit(&mut mb);
    let mut cell = cells.iter();
    for (first, ring) in [(true, &rings[0]), (false, rings.last().unwrap())] {
        if !axis_caps[usize::from(!first)] {
            continue;
        }
        let center = V(0.0, y_end(first), 0.0);
        let n = V(0.0, if first { -1.0 } else { 1.0 }, 0.0);
        let rect = *cell.next().unwrap();
        if full {
            fan_cap(&mut mb, center, ring, n, rect);
        } else {
            // Pie-slice sector: fan from the axis over the open ring.
            let mut loop3 = vec![center];
            loop3.extend(ring.iter().copied());
            cap(&mut mb, &loop3, n, rect)?;
        }
    }
    if !full {
        for (th, sign) in [(0.0, -1.0), (ang, 1.0)] {
            let dir = V(th.cos(), 0.0, th.sin());
            let mut loop3: Vec<V> = Vec::new();
            if axis_caps[0] {
                loop3.push(V(0.0, prof[0][1], 0.0));
            }
            loop3.extend(
                prof.iter()
                    .skip(usize::from(wall))
                    .map(|p| dir * p[0] + V::Y * p[1]),
            );
            if axis_caps[1] {
                loop3.push(V(0.0, y_end(false), 0.0));
            }
            let n = V(-th.sin(), 0.0, th.cos()) * sign;
            cap(&mut mb, &loop3, n, *cell.next().unwrap())?;
        }
    }
    Ok(mb.done())
}

/// Removes repeated points (including a closing repeat) and orients the loop CCW.
/// Loops with fewer than three distinct points or no area collapse to their centroid.
fn clean_loop(poly: &[[f64; 2]]) -> (Vec<[f64; 2]>, bool) {
    let mut p: Vec<[f64; 2]> = Vec::with_capacity(poly.len());
    for &q in poly {
        if p.last() != Some(&q) {
            p.push(q);
        }
    }
    while p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    let area = if p.len() >= 3 { signed_area(&p) } else { 0.0 };
    if area.abs() < 1e-18 {
        let n = p.len().max(1) as f64;
        let c = p.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0], a[1] + q[1]]);
        return (vec![[c[0] / n, c[1] / n]], false);
    }
    if area < 0.0 {
        p.reverse();
    }
    (p, true)
}

/// Resamples a closed loop to `m` points at equal arc-length steps from its first point.
fn resample_loop(p: &[[f64; 2]], m: usize) -> Vec<[f64; 2]> {
    if p.len() == 1 {
        return vec![p[0]; m];
    }
    let n = p.len();
    let len = |i: usize| {
        let (a, b) = (p[i], p[(i + 1) % n]);
        (b[0] - a[0]).hypot(b[1] - a[1])
    };
    let total: f64 = (0..n).map(len).sum();
    let mut out = Vec::with_capacity(m);
    let (mut i, mut acc) = (0usize, 0.0);
    for k in 0..m {
        let target = total * k as f64 / m as f64;
        while i + 1 < n && acc + len(i) < target {
            acc += len(i);
            i += 1;
        }
        let (a, b) = (p[i], p[(i + 1) % n]);
        let t = ((target - acc) / len(i).max(1e-15)).clamp(0.0, 1.0);
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Closed 2D sections `(t, outline)` lofted along +Y (outline `[a, b]` -> local `(a, t, b)`).
/// Sections of different point counts are resampled to the largest count by arc length.
fn loft(sections: &[(f64, Vec<[f64; 2]>)], closed_caps: bool) -> R<RawMesh> {
    let mut secs: Vec<(f64, Vec<[f64; 2]>, bool)> = sections
        .iter()
        .map(|(t, poly)| {
            let (p, solid) = clean_loop(poly);
            (*t, p, solid)
        })
        .collect();
    secs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let m = secs.iter().map(|s| s.1.len()).max().unwrap_or(0);
    let (t0, t1) = (
        secs.first().map_or(0.0, |s| s.0),
        secs.last().map_or(0.0, |s| s.0),
    );
    if secs.len() < 2 || m < 3 || t1 - t0 <= 0.0 {
        return crate::fail_hint(
            "loft needs two or more sections at different heights with at least one real outline",
            "give sections as [height, [[a, b], ...]] with three or more outline points",
        );
    }
    let rings: Vec<Vec<V>> = secs
        .iter()
        .map(|(t, p, _)| {
            let p = if p.len() == m {
                p.clone()
            } else {
                resample_loop(p, m)
            };
            p.iter().map(|q| V(q[0], *t, q[1])).collect()
        })
        .collect();
    let u: Vec<Vec<f64>> = rings.iter().map(|r| loop_u(r)).collect();
    let v: Vec<f64> = secs.iter().map(|s| (s.0 - t0) / (t1 - t0)).collect();
    let caps = [
        closed_caps && secs[0].2,
        closed_caps && secs[secs.len() - 1].2,
    ];
    let (body, cells) = atlas(1, caps.iter().filter(|&&c| c).count());
    let mut mb = Mb::default();
    Lathe {
        rings: &rings,
        u: &u,
        v: &v,
        closed: true,
        start_pole: None,
        end_pole: None,
        rect: body[0],
    }
    .emit(&mut mb);
    let mut cell = cells.iter();
    if caps[0] {
        cap(&mut mb, &rings[0], V(0.0, -1.0, 0.0), *cell.next().unwrap())?;
    }
    if caps[1] {
        cap(&mut mb, rings.last().unwrap(), V::Y, *cell.next().unwrap())?;
    }
    Ok(mb.done())
}

/// Closed 2D profile swept along a 3D path, scaled from 1 to `scale_end` and twisted by
/// `twist_deg` over the path length.
fn sweep(
    profile: &[[f64; 2]],
    path: &[V],
    scale_end: f64,
    twist_deg: f64,
    closed_caps: bool,
) -> R<RawMesh> {
    let (prof, solid) = clean_loop(profile);
    if !solid {
        return crate::fail_hint(
            "sweep profile encloses no area",
            "give the profile as three or more [a, b] points around a closed outline",
        );
    }
    let f = frames(path, "sweep")?;
    let k = f.c.len();
    let rings: Vec<Vec<V>> = (0..k)
        .map(|i| {
            let sc = 1.0 + (scale_end - 1.0) * f.s[i];
            let (sn, cs) = (twist_deg.to_radians() * f.s[i]).sin_cos();
            prof.iter()
                .map(|q| {
                    let (a, b) = (q[0] * cs - q[1] * sn, q[0] * sn + q[1] * cs);
                    f.c[i] + (f.n[i] * a + f.b[i] * b) * sc
                })
                .collect()
        })
        .collect();
    let u = vec![loop_u(&rings[0]); k];
    let end_solid = scale_end.abs() > 1e-12;
    let caps = [closed_caps, closed_caps && end_solid];
    let (body, cells) = atlas(1, caps.iter().filter(|&&c| c).count());
    let mut mb = Mb::default();
    Lathe {
        rings: &rings,
        u: &u,
        v: &f.s,
        closed: true,
        start_pole: None,
        end_pole: None,
        rect: body[0],
    }
    .emit(&mut mb);
    let mut cell = cells.iter();
    if caps[0] {
        cap(&mut mb, &rings[0], -f.t[0], *cell.next().unwrap())?;
    }
    if caps[1] {
        cap(&mut mb, &rings[k - 1], f.t[k - 1], *cell.next().unwrap())?;
    }
    Ok(mb.done())
}

/// 2D polygon `[x, z]` extruded along +Y over `[from, to]`, flat walls and ear-clipped caps.
fn extrude2d(polygon: &[[f64; 2]], from: f64, to: f64) -> R<RawMesh> {
    let (lo, hi) = (from.min(to), from.max(to));
    let (poly, solid) = clean_loop(polygon);
    if !solid || hi - lo <= 0.0 {
        return crate::fail_hint(
            "extrude2d needs a polygon with area and from != to",
            "give three or more [x, z] points around the outline and a non-zero extrusion range",
        );
    }
    let (body, cells) = atlas(1, 2);
    let n = poly.len();
    let ring = |y: f64| -> Vec<V> { poly.iter().map(|q| V(q[0], y, q[1])).collect() };
    let (bottom, top) = (ring(lo), ring(hi));
    let u = loop_u(&bottom);
    let mut mb = Mb::default();
    for k in 0..n {
        let k1 = (k + 1) % n;
        let e = bottom[k1] - bottom[k];
        let nrm = V(e.2, 0.0, -e.0);
        let ids = [
            mb.vert(bottom[k], nrm, body[0].at(u[k], 0.0)),
            mb.vert(top[k], nrm, body[0].at(u[k], 1.0)),
            mb.vert(bottom[k1], nrm, body[0].at(u[k + 1], 0.0)),
            mb.vert(top[k1], nrm, body[0].at(u[k + 1], 1.0)),
        ];
        mb.tri(ids[0], ids[1], ids[2]);
        mb.tri(ids[2], ids[1], ids[3]);
    }
    cap(&mut mb, &bottom, V(0.0, -1.0, 0.0), cells[0])?;
    cap(&mut mb, &top, V::Y, cells[1])?;
    Ok(mb.done())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    #[test]
    fn micro_bevel_rounds_edges_and_zero_stays_sharp() {
        assert!((micro_bevel([0.1, 0.2, 0.3]) - 0.002).abs() < 1e-12);
        assert_eq!(micro_bevel([2.0, 3.0, 4.0]), 0.005);
        let tilted = |m: &RawMesh| {
            m.nrm
                .iter()
                .any(|n| [n.0, n.1, n.2].iter().filter(|c| c.abs() > 1e-6).count() > 1)
        };
        let size = [0.1, 0.2, 0.3];
        assert!(tilted(&box_mesh(size, micro_bevel(size), 3)));
        assert!(!tilted(&box_mesh(size, 0.0, 3)));
    }
    #[test]
    fn oversized_tessellation_is_refused() {
        // Each side is modest; only the side x side grid exceeds the budget.
        let side = (crate::system::mem_budget_bytes() as f64 / 100.0).sqrt() as usize;
        let shapes = [
            ShapeSpec::Sphere {
                r: 1.0,
                scale: [1.0, 1.0, 1.0],
                segs: side,
                rings: side,
            },
            ShapeSpec::Cyl {
                r_bottom: 1.0,
                r_top: 1.0,
                h: 1.0,
                axis: Dir::Up,
                segs: usize::MAX,
            },
            ShapeSpec::Cone {
                r_bottom: 1.0,
                r_top: 0.0,
                h: 1.0,
                axis: Dir::Up,
                segs: usize::MAX,
            },
            ShapeSpec::Torus {
                r: 1.0,
                tube: 0.2,
                axis: Dir::Up,
                arc_deg: 360.0,
                segs: side,
                tube_segs: side,
            },
            ShapeSpec::Ring {
                r_outer: 1.0,
                r_inner: 0.5,
                h: 1.0,
                axis: Dir::Up,
                segs: usize::MAX,
            },
            ShapeSpec::Revolve {
                profile: vec![[0.5, 0.0], [1.0, 1.0]],
                axis: Dir::Up,
                segs: usize::MAX,
                angle_deg: 360.0,
                scale: [1.0, 1.0, 1.0],
            },
            // One dense section sets the width of every other one.
            ShapeSpec::Loft {
                along: Dir::Up,
                sections: (0..side)
                    .map(|i| (i as f64, vec![[0.0, 0.0]; if i == 0 { side } else { 1 }]))
                    .collect(),
                closed_caps: true,
            },
            ShapeSpec::Sweep {
                profile: vec![[0.0, 0.0]; side],
                path: vec![V::default(); side],
                scale_end: 1.0,
                twist_deg: 0.0,
                closed_caps: true,
            },
        ];
        for (i, shape) in shapes.iter().enumerate() {
            let Err(e) = build_analytic_shape(shape) else {
                panic!("shape {i} ignored the budget");
            };
            let e = e.to_string();
            assert!(e.contains("mesh tessellation exceeds"), "shape {i}: {e}");
        }
    }
    #[test]
    fn analytic_shapes_are_closed_with_finite_uvs() {
        let poly: Vec<[f64; 2]> = (0..19)
            .map(|i| {
                let a = i as f64 * TAU / 19.0;
                let r = if i % 2 == 0 { 1.0 } else { 0.7 };
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let square = vec![[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        let shapes = vec![
            ShapeSpec::Box {
                size: [1.0, 1.0, 1.0],
                bevel: 0.1,
                segs: 4,
            },
            ShapeSpec::Sphere {
                r: 1.0,
                scale: [1.0, 1.0, 1.0],
                segs: 16,
                rings: 8,
            },
            ShapeSpec::Cyl {
                r_bottom: 1.0,
                r_top: 1.0,
                h: 1.0,
                axis: Dir::Up,
                segs: 16,
            },
            ShapeSpec::Cone {
                r_bottom: 1.0,
                r_top: 0.0,
                h: 1.0,
                axis: Dir::Up,
                segs: 16,
            },
            ShapeSpec::Torus {
                r: 1.0,
                tube: 0.2,
                axis: Dir::Up,
                arc_deg: 270.0,
                segs: 16,
                tube_segs: 8,
            },
            ShapeSpec::Ring {
                r_outer: 1.0,
                r_inner: 0.5,
                h: 1.0,
                axis: Dir::Up,
                segs: 16,
            },
            ShapeSpec::Tube {
                path: vec![V::default(), V(0.0, 1.0, 0.0)],
                r_start: 0.2,
                r_end: 0.2,
                segs: 16,
                cap: true,
            },
            ShapeSpec::Revolve {
                profile: vec![[0.5, 0.0], [1.0, 1.0]],
                axis: Dir::Up,
                segs: 16,
                angle_deg: 360.0,
                scale: [1.0, 1.0, 1.0],
            },
            ShapeSpec::Loft {
                along: Dir::Up,
                sections: vec![(0.0, square.clone()), (1.0, square.clone())],
                closed_caps: true,
            },
            ShapeSpec::Sweep {
                profile: square,
                path: vec![V::default(), V::Y],
                scale_end: 1.0,
                twist_deg: 0.0,
                closed_caps: true,
            },
            ShapeSpec::Extrude2d {
                polygon: poly,
                from: 0.0,
                to: 1.0,
                axis: Dir::Up,
            },
        ];
        for shape in shapes {
            let mesh = build_analytic_shape(&shape).unwrap();
            assert!(!mesh.tris.is_empty(), "{shape:?}");
            assert_eq!(mesh.pos.len(), mesh.uv.len());
            assert!(
                mesh.uv
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && *x >= 0.0 && *x <= 1.0)
            );
            let key = |p: V| {
                (
                    (p.0 * 1e7).round() as i64,
                    (p.1 * 1e7).round() as i64,
                    (p.2 * 1e7).round() as i64,
                )
            };
            let mut edges = BTreeMap::new();
            for t in &mesh.tris {
                let p = t.map(|i| mesh.pos[i as usize]);
                assert!((p[1] - p[0]).cross(p[2] - p[0]).len() > 1e-12, "{shape:?}");
                for (a, b) in [
                    (key(p[0]), key(p[1])),
                    (key(p[1]), key(p[2])),
                    (key(p[2]), key(p[0])),
                ] {
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
            assert!(
                edges.values().all(|&n| n == 2),
                "open edges for {shape:?}: {}",
                edges.values().filter(|&&n| n != 2).count()
            );
        }
    }
}
