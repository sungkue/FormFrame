use crate::{R, fail, math::V, model::Model};
use std::collections::BTreeMap;
type Tri = [V; 3];
#[derive(Clone, Copy)]
struct Box3 {
    lo: [f64; 3],
    hi: [f64; 3],
}
impl Box3 {
    fn around(ts: &[Tri]) -> Self {
        let mut b = Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        };
        for p in ts.iter().flatten() {
            for (i, x) in p.a().into_iter().enumerate() {
                b.lo[i] = b.lo[i].min(x);
                b.hi[i] = b.hi[i].max(x)
            }
        }
        b
    }
    fn distance(self, p: V) -> f64 {
        p.a()
            .iter()
            .enumerate()
            .map(|(i, x)| (self.lo[i] - x).max(x - self.hi[i]).max(0.).powi(2))
            .sum()
    }
    fn ray(self, p: V, d: V) -> bool {
        let a = p.a();
        let v = d.a();
        let (mut low, mut high) = (0f64, f64::INFINITY);
        for k in 0..3 {
            let t = (self.lo[k] - a[k]) / v[k];
            let u = (self.hi[k] - a[k]) / v[k];
            low = low.max(t.min(u));
            high = high.min(t.max(u))
        }
        low <= high
    }
}
enum Branch {
    Leaf(Vec<Tri>),
    Split(Box<Surface>, Box<Surface>),
}
pub struct Surface {
    bb: Box3,
    branch: Branch,
}
pub(crate) fn closest_offset(p: V, t: Tri) -> V {
    let [a, b, c] = t;
    let ab = b - a;
    let ac = c - a;
    let n = ab.cross(ac);
    let l = n.dot(n);
    let nearest = |a: V, b: V| {
        let d = b - a;
        let q = p - a - d * ((p - a).dot(d) / d.dot(d).max(1e-25)).clamp(0., 1.);
        -q
    };
    if l > 1e-22 {
        let n = n * (1. / l.sqrt());
        let proj = p - n * (p - a).dot(n);
        if (b - a).cross(proj - a).dot(n) >= 0.
            && (c - b).cross(proj - b).dot(n) >= 0.
            && (a - c).cross(proj - c).dot(n) >= 0.
        {
            return proj - p;
        }
    }
    [nearest(a, b), nearest(b, c), nearest(c, a)]
        .into_iter()
        .min_by(|a, b| a.dot(*a).total_cmp(&b.dot(*b)))
        .unwrap()
}
impl Surface {
    pub fn build(mut tris: Vec<Tri>) -> Self {
        let bb = Box3::around(&tris);
        let branch = if tris.len() <= 8 {
            Branch::Leaf(tris)
        } else {
            let axis = (0..3)
                .max_by(|&i, &j| (bb.hi[i] - bb.lo[i]).total_cmp(&(bb.hi[j] - bb.lo[j])))
                .unwrap();
            let mid = tris.len() / 2;
            tris.select_nth_unstable_by(mid, |a, b| {
                let c = |t: &Tri| (t[0] + t[1] + t[2]).a()[axis];
                c(a).total_cmp(&c(b))
            });
            let right = tris.split_off(mid);
            Branch::Split(Box::new(Self::build(tris)), Box::new(Self::build(right)))
        };
        Self { bb, branch }
    }
    fn hits(&self, p: V, d: V, out: &mut Vec<f64>) {
        if !self.bb.ray(p, d) {
            return;
        }
        match &self.branch {
            Branch::Split(a, b) => {
                a.hits(p, d, out);
                b.hits(p, d, out)
            }
            Branch::Leaf(ts) => {
                for &[a, b, c] in ts {
                    let e = b - a;
                    let f = c - a;
                    let h = d.cross(f);
                    let det = e.dot(h);
                    if det.abs() < 1e-14 {
                        continue;
                    }
                    let s = p - a;
                    let u = s.dot(h) / det;
                    let q = s.cross(e);
                    let v = d.dot(q) / det;
                    let t = f.dot(q) / det;
                    if u >= 0. && v >= 0. && u + v <= 1. && t > 1e-10 {
                        out.push(t)
                    }
                }
            }
        }
    }
    fn hits_signed(&self, p: V, d: V, out: &mut Vec<(f64, i32)>) {
        if !self.bb.ray(p, d) {
            return;
        }
        match &self.branch {
            Branch::Split(a, b) => {
                a.hits_signed(p, d, out);
                b.hits_signed(p, d, out)
            }
            Branch::Leaf(ts) => {
                for &[a, b, c] in ts {
                    let e = b - a;
                    let f = c - a;
                    let h = d.cross(f);
                    let det = e.dot(h);
                    if det.abs() < 1e-14 {
                        continue;
                    }
                    let s = p - a;
                    let u = s.dot(h) / det;
                    let q = s.cross(e);
                    let v = d.dot(q) / det;
                    let t = f.dot(q) / det;
                    if u >= 0. && v >= 0. && u + v <= 1. && t > 1e-10 {
                        out.push((t, if det < 0.0 { 1 } else { -1 }))
                    }
                }
            }
        }
    }
    fn nearest(&self, p: V, best: &mut V) {
        if self.bb.distance(p) >= best.dot(*best) {
            return;
        }
        match &self.branch {
            Branch::Leaf(ts) => {
                for &t in ts {
                    let d = closest_offset(p, t);
                    if d.dot(d) < best.dot(*best) {
                        *best = d;
                    }
                }
            }
            Branch::Split(a, b) => {
                let (a, b) = if a.bb.distance(p) <= b.bb.distance(p) {
                    (a, b)
                } else {
                    (b, a)
                };
                a.nearest(p, best);
                b.nearest(p, best)
            }
        }
    }
    fn heap_bytes(&self) -> usize {
        match &self.branch {
            Branch::Leaf(ts) => ts.capacity() * size_of::<Tri>(),
            Branch::Split(a, b) => 2 * size_of::<Self>() + a.heap_bytes() + b.heap_bytes(),
        }
    }
    pub fn penetration(&self, p: V) -> f64 {
        self.outward(p).len()
    }
    pub fn signed_distance(&self, p: V) -> f64 {
        let mut best = V(f64::INFINITY, 0., 0.);
        self.nearest(p, &mut best);
        let d = best.len();
        if self.contains_union(p) { -d } else { d }
    }
    pub fn contains_union(&self, p: V) -> bool {
        if self.bb.distance(p) > 0. {
            return false;
        }
        let mut crossings = vec![];
        self.hits_signed(p, V(1., 0.371390676, 0.172388319), &mut crossings);
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        crossings.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && a.1 == b.1);
        crossings.iter().map(|&(_, s)| s).sum::<i32>() != 0
    }
    pub fn outward(&self, p: V) -> V {
        if self.bb.distance(p) > 0. {
            return V::default();
        }
        let mut crossings = vec![];
        self.hits(p, V(1., 0.371390676, 0.172388319), &mut crossings);
        crossings.sort_by(f64::total_cmp);
        crossings.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        if crossings.len() % 2 == 0 {
            return V::default();
        }
        let mut best = V(f64::INFINITY, 0., 0.);
        self.nearest(p, &mut best);
        best
    }
}
/// The connected pieces of a triangle soup, each known to be closed or open. Distances to a closed
/// piece are signed; an open one has no inside, so nothing says how deep a point is behind it.
pub(crate) struct Shells {
    closed: Vec<(Surface, bool)>,
    open: Vec<Surface>,
}
impl Shells {
    pub(crate) fn build(verts: &[V], tris: &[[usize; 3]]) -> Self {
        let (ids, count) = crate::mesh_health::welded_vertices(verts, tris);
        let mut root: Vec<usize> = (0..count).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        // edge -> (uses, uses along minus uses against)
        let mut edges = BTreeMap::<(usize, usize), (usize, i64)>::new();
        for t in tris {
            let t = t.map(|i| ids[i]);
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                continue;
            }
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                e.0 += 1;
                e.1 += if a < b { 1 } else { -1 };
                let (a, b) = (find(&mut root, a), find(&mut root, b));
                root[a.max(b)] = a.min(b);
            }
        }
        // piece -> (closed, wound the same way all over, triangles)
        let mut pieces = BTreeMap::<usize, (bool, bool, Vec<Tri>)>::new();
        for ((a, _), (uses, turn)) in edges {
            let p = pieces
                .entry(find(&mut root, a))
                .or_insert((true, true, vec![]));
            p.0 &= uses % 2 == 0;
            p.1 &= turn == 0;
        }
        for t in tris {
            // a triangle with no edge of its own (welded to a point or line) bounds nothing
            if let Some(p) = pieces.get_mut(&find(&mut root, ids[t[0]])) {
                p.2.push(t.map(|i| verts[i]));
            }
        }
        let mut out = Shells {
            closed: vec![],
            open: vec![],
        };
        for (closed, oriented, tris) in pieces.into_values() {
            let s = Surface::build(tris);
            if closed {
                out.closed.push((s, oriented));
            } else {
                out.open.push(s);
            }
        }
        out
    }
    /// Distance from `p` to the nearest surface, negative by the depth inside a closed piece.
    pub(crate) fn signed_distance(&self, p: V) -> f64 {
        let (mut near, mut deep) = (f64::INFINITY, 0f64);
        let shells = self.closed.iter().map(|(s, o)| (s, Some(*o)));
        for (s, closed) in shells.chain(self.open.iter().map(|s| (s, None))) {
            let inside = match closed {
                Some(true) => s.contains_union(p),
                Some(false) => s.penetration(p) > 0.,
                None => false,
            };
            if !inside && s.bb.distance(p) >= near * near {
                continue;
            }
            let mut best = V(f64::INFINITY, 0., 0.);
            s.nearest(p, &mut best);
            if inside {
                deep = deep.max(best.len());
            } else {
                near = near.min(best.len());
            }
        }
        if deep > 0. { -deep } else { near }
    }
    /// Whether the box `lo..hi` reaches into the bounds of an open piece, so part of it may be behind
    /// that surface.
    pub(crate) fn may_be_behind_open(&self, lo: V, hi: V) -> bool {
        let (lo, hi) = (lo.a(), hi.a());
        self.open
            .iter()
            .any(|s| (0..3).all(|i| lo[i] <= s.bb.hi[i] && hi[i] >= s.bb.lo[i]))
    }
}
pub fn closed(model: &Model, ids: &[usize]) -> R<()> {
    let mut edges = BTreeMap::new();
    let key = |v: V| v.a().map(|x| if x == 0. { 0 } else { x.to_bits() });
    for &id in ids {
        let m = &model.meshes[id];
        for &tri in &m.triangles {
            let ps = tri.map(|i| key(m.verts[i]));
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let pair = if ps[a] < ps[b] {
                    (ps[a], ps[b])
                } else {
                    (ps[b], ps[a])
                };
                *edges.entry(pair).or_insert(0usize) += 1
            }
        }
    }
    if edges.is_empty() || edges.values().any(|&n| n != 2) {
        return fail(
            "body surface is open or non-manifold; select a closed body mesh or configure body capsules",
        );
    }
    Ok(())
}
/// Collision-resistant key for cached static triangle `Surface` BVHs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfaceBvhKey {
    pub digest: u128,
    pub tri_count: usize,
}

impl SurfaceBvhKey {
    pub(crate) fn from_triangles(tris: &[Tri]) -> Self {
        const FNV_OFFSET_128: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const FNV_PRIME_128: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut h = FNV_OFFSET_128;
        for tri in tris {
            for v in tri {
                for c in v.a() {
                    for byte in c.to_bits().to_le_bytes() {
                        h ^= u128::from(byte);
                        h = h.wrapping_mul(FNV_PRIME_128);
                    }
                }
            }
        }
        Self {
            digest: h,
            tri_count: tris.len(),
        }
    }
}

static SURFACE_BVH_CACHE: crate::bake_cache::BakeCache<SurfaceBvhKey, Surface> =
    crate::bake_cache::BakeCache::new();

/// Returns a cached static triangle `Surface` BVH (building on miss), recording
/// `bvh_hit` or `bvh_miss` in the per-request cache events.
#[allow(dead_code)]
pub(crate) fn cached_surface_bvh(triangles: Vec<Tri>) -> R<(std::sync::Arc<Surface>, bool)> {
    let key = SurfaceBvhKey::from_triangles(&triangles);
    let limit = crate::system::cache_budget().shared;
    let (surface, hit) = SURFACE_BVH_CACHE.get_or_bake(
        key,
        limit,
        || Ok(Surface::build(triangles)),
        |_, s| s.heap_bytes(),
    )?;
    crate::system::cache_event(if hit { "bvh_hit" } else { "bvh_miss" });
    Ok((surface, hit))
}

pub(crate) fn cache_usage() -> crate::system::CacheUsage {
    SURFACE_BVH_CACHE.usage()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tetrahedron_depth() {
        let a = V::default();
        let b = V(1., 0., 0.);
        let c = V::Y;
        let d = V(0., 0., 1.);
        let s = Surface::build(vec![[a, c, b], [a, b, d], [a, d, c], [b, c, d]]);
        assert!((s.penetration(V(0.1, 0.2, 0.2)) - 0.1).abs() < 1e-9);
        assert_eq!(s.penetration(V(0.8, 0.8, 0.8)), 0.);
    }

    fn cube(lo: V, s: f64) -> (Vec<V>, Vec<[usize; 3]>) {
        let v = (0..8)
            .map(|i| lo + V((i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2) as f64) * s)
            .collect();
        // outward faces: -z, +z, -y, +y, -x, +x
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let tris = quads
            .iter()
            .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
            .collect();
        (v, tris)
    }

    #[test]
    fn shells_sign_closed_pieces_and_only_measure_open_ones() {
        // two unit cubes sharing the face y = 1, one mesh
        let (mut v, mut t) = cube(V::default(), 1.);
        let (v2, t2) = cube(V::Y, 1.);
        t.extend(t2.iter().map(|t| t.map(|i| i + v.len())));
        v.extend(v2);
        let s = Shells::build(&v, &t);
        assert!(s.open.is_empty());
        assert!((s.signed_distance(V(0.5, 0.3, 0.5)) + 0.3).abs() < 1e-9);
        assert!((s.signed_distance(V(0.4, 1.7, 0.5)) + 0.3).abs() < 1e-9);
        assert!((s.signed_distance(V(0.5, 2.5, 0.5)) - 0.5).abs() < 1e-9);
        // every winding: inside out, and one face flipped
        let (v, t) = cube(V::default(), 1.);
        let flipped: Vec<_> = t.iter().map(|&[a, b, c]| [a, c, b]).collect();
        let mut mixed = t.clone();
        mixed[0].swap(1, 2);
        for t in [&flipped, &mixed] {
            let s = Shells::build(&v, t);
            assert!((s.signed_distance(V(0.5, 0.3, 0.4)) + 0.3).abs() < 1e-9);
            assert!((s.signed_distance(V(0.5, -0.2, 0.4)) - 0.2).abs() < 1e-9);
        }
        // a cube without its top is open: the same point has a distance but no depth
        let s = Shells::build(&v, &[&t[..6], &t[8..]].concat());
        assert!(s.closed.is_empty());
        let p = V(0.5, 0.3, 0.4);
        assert!((s.signed_distance(p) - 0.3).abs() < 1e-9);
        assert!(s.may_be_behind_open(p, p));
        assert!(!s.may_be_behind_open(p + V::Y, p + V::Y));
    }

    #[test]
    fn cached_surface_bvh_reuses_identical_triangles() {
        let a = V::default();
        let b = V(1.25, 0., 0.);
        let c = V(0., 1.25, 0.);
        let d = V(0., 0., 1.25);
        let tris = vec![[a, c, b], [a, b, d], [a, d, c], [b, c, d]];
        let (first, hit1) = cached_surface_bvh(tris.clone()).unwrap();
        let (second, hit2) = cached_surface_bvh(tris).unwrap();
        assert!(!hit1);
        assert!(hit2);
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(
            first.signed_distance(V(0.1, 0.2, 0.2)).to_bits(),
            second.signed_distance(V(0.1, 0.2, 0.2)).to_bits()
        );
        let mut altered = vec![[a, c, b], [a, b, d], [a, d, c], [b, c, d]];
        altered[0][1] = V(0., 1.2500001, 0.);
        let (third, hit3) = cached_surface_bvh(altered).unwrap();
        assert!(!hit3);
        assert!(!std::sync::Arc::ptr_eq(&first, &third));
    }
}
