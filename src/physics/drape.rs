//! Loose sheets (`actors[].drape`): a blanket, towel or tablecloth that falls on, rests on, slides
//! over and is carried by the other actors. Extended position-based dynamics in small steps on the
//! CPU. Constraints run in a fixed order on one thread and only the contact search is split, so the
//! result does not depend on the thread count.
use super::{DT, opt};
use crate::{
    R, fail,
    json::*,
    math::*,
    mesh_bvh::FlatBvh,
    model::{Model, World},
    surface::closest_offset,
};
use std::{collections::HashMap, sync::Arc};

/// Solver steps per 120 Hz tick.
const SUB: usize = 6;
const H: f64 = DT / SUB as f64;
const G: f64 = 9.81;
/// kg/m²: a light blanket. Contact and friction do not depend on it, only the fabric springs do.
const DENSITY: f64 = 0.5;
/// A point never travels faster than this, or than the body or wind that throws it (m/s).
const V_MAX: f64 = 4.;
/// Half the air density times the drag coefficient of a flat sheet, per kg/m² of it (1/m).
const AIR: f64 = 0.5 * 1.2 * 1.2 / DENSITY;
/// Bodies go at most this far between two contact searches (m), down to one search per solver step.
const STRIDE: f64 = 0.03;
/// Fastest push out of a body a point is already inside of (m/s): it comes out without a jolt.
const V_OUT: f64 = 0.5;
/// A probe and a surface that moved less than this against each other keep their contact (m).
const STILL: f64 = 0.001;

/// The sheet's topology: mesh vertices at one position are one point, across all meshes of the model.
pub(super) struct Sheet {
    weld: Vec<Vec<u32>>,
    points: usize,
    tris: Vec<[u32; 3]>,
    thickness: f64,
    friction: f64,
    stiffness: f64,
    settle: f64,
}
/// Displacement and unit normal of each point on one frame.
#[derive(Clone, Debug)]
pub(super) struct Posed {
    pub offsets: Vec<V>,
    pub normals: Vec<V>,
}

fn weld(points: impl Iterator<Item = V>) -> (Vec<u32>, usize) {
    let mut seen = HashMap::new();
    let map = points
        .map(|p| {
            let next = seen.len() as u32;
            *seen
                .entry(p.a().map(|c| (c * 1e5).round() as i64))
                .or_insert(next)
        })
        .collect();
    (map, seen.len())
}

impl Sheet {
    pub(super) fn new(c: &J, m: &Model, rest: &World) -> R<Self> {
        let skins: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(rest)).collect();
        let (flat, points) = weld(skins.iter().flatten().copied());
        let mut from = flat.into_iter();
        let weld: Vec<Vec<u32>> = skins
            .iter()
            .map(|s| from.by_ref().take(s.len()).collect())
            .collect();
        let mut tris = Vec::new();
        for (mesh, ids) in m.meshes.iter().zip(&weld) {
            for &t in &mesh.triangles {
                let t = t.map(|i| ids[i]);
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    tris.push(t);
                }
            }
        }
        if tris.is_empty() {
            return fail("drape: the actor's model has no triangles");
        }
        Ok(Self {
            weld,
            points,
            tris,
            thickness: opt(c, "thickness_m", 0.012, 0.002)?,
            friction: opt(c, "friction", 0.6, 0.)?,
            stiffness: opt(c, "stiffness", 0.3, 0.)?.min(1.),
            settle: opt(c, "settle_s", 3., 0.)?,
        })
    }
    pub(super) fn bytes(&self) -> usize {
        2 * self.points * size_of::<V>() + size_of::<Posed>()
    }
    pub(super) fn apply(&self, mid: usize, s: &Posed, verts: &mut [V]) {
        for (v, &i) in verts.iter_mut().zip(&self.weld[mid]) {
            *v = *v + s.offsets[i as usize];
        }
    }
    pub(super) fn normals<'a>(&'a self, mid: usize, s: &'a Posed) -> impl Iterator<Item = V> + 'a {
        self.weld[mid].iter().map(|&i| s.normals[i as usize])
    }
    /// One position per point from the placed vertices of every mesh.
    fn gather(&self, placed: &[Vec<V>]) -> Vec<V> {
        let mut out = vec![V::default(); self.points];
        for (ids, verts) in self.weld.iter().zip(placed) {
            for (&i, &v) in ids.iter().zip(verts) {
                out[i as usize] = v;
            }
        }
        out
    }
}

/// What a sheet touches: the posed triangles of the other actors, one group per actor.
pub(crate) struct Colliders {
    groups: Vec<Group>,
    weld: Vec<u32>,
    welded: usize,
}
struct Group {
    /// By vertex ids into the list the pose function fills.
    tris: Vec<[usize; 3]>,
    tree: FlatBvh,
    /// Per tree node, for `Group::encloses`: summed area vector, centre and squared radius.
    far: Vec<(V, V, f64)>,
}
impl Group {
    fn aim(&mut self, pose: &[V]) {
        let nodes = &self.tree.nodes;
        self.far.resize(nodes.len(), Default::default());
        // children come after their parent
        for i in (0..nodes.len()).rev() {
            let n = nodes[i];
            let mid = (V::from(n.bb.lo) + V::from(n.bb.hi)) * 0.5;
            let half = (V::from(n.bb.hi) - mid).len();
            let sum = if n.count > 0 {
                let own = n.start as usize..(n.start + n.count) as usize;
                self.tree.tri_order[own].iter().fold(V::default(), |s, &t| {
                    let [a, b, c] = self.tris[t as usize].map(|i| pose[i]);
                    s + (b - a).cross(c - a) * 0.5
                })
            } else {
                self.far[n.left as usize].0 + self.far[n.right as usize].0
            };
            self.far[i] = (sum, mid, half * half);
        }
    }
    /// Whether the surface as a whole wraps around `p` (generalized winding number). Unlike the side
    /// of the nearest triangle this holds for hair cards, linings and open clothes.
    fn encloses(&self, p: V, pose: &[V]) -> bool {
        let mut angle = 0.;
        let mut open = vec![0u32];
        while let Some(i) = open.pop() {
            let n = self.tree.nodes[i as usize];
            let (sum, mid, radius2) = self.far[i as usize];
            let to = mid - p;
            let d2 = to.dot(to);
            if d2 > 4. * radius2 {
                angle += sum.dot(to) / (d2 * d2.sqrt());
            } else if n.count == 0 {
                open.extend([n.left, n.right]);
            } else {
                let own = n.start as usize..(n.start + n.count) as usize;
                for &t in &self.tree.tri_order[own] {
                    let [a, b, c] = self.tris[t as usize].map(|i| pose[i] - p);
                    let (la, lb, lc) = (a.len(), b.len(), c.len());
                    let down = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
                    angle += 2. * a.dot(b.cross(c)).atan2(down);
                }
            }
        }
        angle > std::f64::consts::TAU
    }
}
impl Colliders {
    pub(crate) fn new(groups: Vec<Vec<[usize; 3]>>, first: &[V]) -> Self {
        let (weld, welded) = weld(first.iter().copied());
        let groups = groups
            .into_iter()
            .map(|tris| {
                let tree = FlatBvh::build(first, &tris);
                let mut group = Group {
                    tris,
                    tree,
                    far: vec![],
                };
                group.aim(first);
                group
            })
            .collect();
        Self {
            groups,
            weld,
            welded,
        }
    }
    /// Makes the search trees hold every pose between two.
    fn sweep(&mut self, a: &[V], b: &[V]) {
        for g in &mut self.groups {
            g.tree.refit_swept(a, b, &g.tris);
        }
    }
    /// The longest way any vertex of each group goes in one of `ticks` steps.
    fn fastest(&self, a: &[V], b: &[V], ticks: usize) -> Vec<f64> {
        let longest = |g: &Group| {
            let ways = g.tris.iter().flatten().map(|&i| (b[i] - a[i]).len());
            ways.fold(0., f64::max) / ticks as f64
        };
        self.groups.iter().map(longest).collect()
    }
    fn normals(&self, at: &[V]) -> Vec<V> {
        let tris = self.groups.iter().flat_map(|g| g.tris.iter().copied());
        smooth(tris, |i| self.weld[i] as usize, at, self.welded)
    }
}

/// A point the sheet is tested at: a mesh point or a place on an edge or triangle between them.
#[derive(Clone, Copy)]
struct Probe {
    at: [u32; 3],
    w: [f64; 3],
}
#[derive(Clone, Copy)]
struct Touch {
    probe: u32,
    /// Where the touched place is at the start and the end of the tick.
    from: V,
    to: V,
    n: V,
    /// The probe was inside the body when the tick began.
    inside: bool,
}
/// How the bodies and the air move in one tick.
struct Motion {
    /// The furthest way of any vertex of each actor.
    moved: Vec<f64>,
    /// The same in the tick before.
    before: Vec<f64>,
    wind: V,
    drag: f64,
    /// Speed limit of the sheet's points.
    cap: f64,
    steps: usize,
}
/// What the last search around a probe found.
#[derive(Clone, Copy)]
enum Seen {
    /// Nothing within the distance of this place.
    Nothing(V, f64),
    /// This triangle, the place on it, and the way there from the probe.
    Triangle(u32, [f64; 3], V),
}
struct Spring {
    a: u32,
    b: u32,
    rest: f64,
    /// XPBD compliance over H²; 0 holds the length.
    soft: f64,
}
#[derive(Default)]
struct Extremes {
    stretch: f64,
    gap: f64,
    inside: usize,
    /// Output frames of the largest `stretch` and `inside`.
    at: [usize; 2],
}
struct Solver<'a> {
    sheet: &'a Sheet,
    x: Vec<V>,
    v: Vec<V>,
    old: Vec<V>,
    inv: Vec<f64>,
    springs: Vec<Spring>,
    /// how many of `springs`, from the front, are fabric threads (the rest shear and bend)
    threads: usize,
    probes: Vec<Probe>,
    rest: Vec<V>,
    apart: f64,
}

impl<'a> Solver<'a> {
    fn new(sheet: &'a Sheet, start: Vec<V>) -> R<Self> {
        let x = start;
        let p = |i: u32| x[i as usize];
        let mut mass = vec![0.; x.len()];
        // edge -> its triangles' opposite corners
        let mut edges: HashMap<(u32, u32), Vec<(u32, bool)>> = HashMap::new();
        let mut order = Vec::new();
        let mut probes: Vec<Probe> = (0..x.len() as u32)
            .map(|i| Probe {
                at: [i; 3],
                w: [1., 0., 0.],
            })
            .collect();
        let gap = sheet.thickness;
        for &t in &sheet.tris {
            let area = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).len() * 0.5;
            for i in t {
                mass[i as usize] += area * DENSITY / 3.;
            }
            let len: [f64; 3] = std::array::from_fn(|k| (p(t[(k + 1) % 3]) - p(t[k])).len());
            let round: f64 = len.iter().sum();
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let longest = (0..3).all(|o| o == k || len[k] > 1.15 * len[o]);
                let key = (a.min(b), a.max(b));
                edges
                    .entry(key)
                    .or_insert_with(|| {
                        order.push(key);
                        vec![]
                    })
                    .push((t[(k + 2) % 3], longest));
            }
            // the sheet's thickness hides what comes between closer probes
            if 2. * area > gap * round {
                probes.push(Probe {
                    at: t,
                    w: [1. / 3.; 3],
                });
            }
        }
        if mass.iter().any(|m| *m <= 0. || !m.is_finite()) {
            return fail("drape: the sheet has loose points or collapsed triangles");
        }
        let total: f64 = mass.iter().sum();
        let mean = total / mass.len() as f64;
        // even point masses keep the solver stable on uneven meshes
        let inv: Vec<f64> = mass
            .iter()
            .map(|m| 1. / m.clamp(mean * 0.3, mean * 3.))
            .collect();
        let soft = |k: f64| 1. / (k * H * H);
        let bend = soft(0.05 + 40. * sheet.stiffness * sheet.stiffness);
        let shear = soft(20.);
        let mut threads = Vec::new();
        let mut rest_of = Vec::new();
        let mut lengths = 0.;
        for key in &order {
            let sides = &edges[key];
            let rest = (p(key.0) - p(key.1)).len();
            lengths += rest;
            let diagonal = sides.len() > 1 && sides.iter().all(|s| s.1);
            let spring = |a, b, soft| Spring {
                a,
                b,
                rest: (p(a) - p(b)).len(),
                soft,
            };
            if diagonal {
                rest_of.push(spring(key.0, key.1, shear));
            } else {
                threads.push(spring(key.0, key.1, 0.));
            }
            if let [s, t] = sides[..] {
                rest_of.push(spring(s.0, t.0, if diagonal { shear } else { bend }));
            }
            let between = (rest / (2.4 * gap)).floor().min(3.) as usize;
            for k in 1..=between {
                let u = k as f64 / (between + 1) as f64;
                probes.push(Probe {
                    at: [key.0, key.1, key.1],
                    w: [1. - u, u, 0.],
                });
            }
        }
        let count = threads.len();
        threads.extend(rest_of);
        Ok(Self {
            sheet,
            v: vec![V::default(); x.len()],
            old: x.clone(),
            rest: x.clone(),
            inv,
            springs: threads,
            threads: count,
            probes,
            apart: (2. * gap).min(0.9 * lengths / order.len() as f64),
            x,
        })
    }
    fn at(&self, p: &Probe) -> V {
        let [a, b, c] = p.at.map(|i| i as usize);
        self.x[a] * p.w[0] + self.x[b] * p.w[1] + self.x[c] * p.w[2]
    }
    /// The closest contact of each probe with each actor, for the coming tick. `memory` holds the last
    /// search per probe and actor: as long as the two moved less than `STILL` against each other, the
    /// same triangle (or the same absence of one) still holds. The search is in the pose at the start of
    /// the tick: the side a point is on there is the side it came from, however fast the body is.
    fn touches(
        &self,
        c: &Colliders,
        (was, pose): (&[V], &[V]),
        normals: &[V],
        motion: &Motion,
        memory: &mut Vec<Seen>,
    ) -> Vec<Touch> {
        let (moved, before) = (&motion.moved, &motion.before);
        let groups = c.groups.len();
        memory.resize(self.probes.len() * groups, Seen::Nothing(V::default(), 0.));
        let seen = &*memory;
        let parts = split(self.probes.len(), |range| {
            let mut out: Vec<Touch> = vec![];
            let mut next = Vec::with_capacity(range.len() * groups);
            for i in range {
                let probe = &self.probes[i];
                let p = self.at(probe);
                let speed = probe
                    .at
                    .iter()
                    .fold(0f64, |v, &i| v.max(self.v[i as usize].len()));
                let near = self.sheet.thickness + 0.004 + (speed + 0.3).min(motion.cap) * DT;
                for (group, g) in c.groups.iter().enumerate() {
                    let reach = near + moved[group];
                    let (o, t) = match seen[i * groups + group] {
                        Seen::Nothing(at, room)
                            if (p - at).len() + reach < room - before[group] =>
                        {
                            next.push(Seen::Nothing(at, room - before[group]));
                            continue;
                        }
                        Seen::Triangle(t, w, off)
                            if (mix(was, g.tris[t as usize], w) - p - off).len() < STILL =>
                        {
                            next.push(seen[i * groups + group]);
                            (closest_offset(p, g.tris[t as usize].map(|i| was[i])), t)
                        }
                        old => {
                            let hint = match old {
                                Seen::Triangle(t, ..) => Some(t),
                                Seen::Nothing(..) => None,
                            };
                            let room = reach + 4. * STILL;
                            let Some((o, t)) = g.tree.nearest_within(p, was, &g.tris, room, hint)
                            else {
                                next.push(Seen::Nothing(p, room));
                                continue;
                            };
                            let tri = g.tris[t as usize];
                            next.push(Seen::Triangle(
                                t,
                                barycentric(p + o, tri.map(|i| was[i])),
                                o,
                            ));
                            (o, t)
                        }
                    };
                    let dist = o.len();
                    if dist > reach {
                        continue;
                    }
                    let tri = g.tris[t as usize];
                    let bary = barycentric(p + o, tri.map(|i| was[i]));
                    let round = tri.iter().zip(bary).fold(V::default(), |s, (&i, w)| {
                        s + normals[c.weld[i] as usize] * w
                    });
                    let outside = -o.dot(round) >= 0. || !g.encloses(p, was);
                    let n = if dist > 1e-6 {
                        o * (if outside { -1. } else { 1. } / dist)
                    } else {
                        round.unit()
                    };
                    if n.len() < 0.5 {
                        continue;
                    }
                    out.push(Touch {
                        probe: i as u32,
                        from: mix(was, tri, bary),
                        to: mix(pose, tri, bary),
                        n,
                        inside: !outside,
                    });
                }
            }
            (out, next)
        });
        memory.clear();
        let mut touches = vec![];
        for (out, next) in parts {
            touches.extend(out);
            memory.extend(next);
        }
        touches
    }
    /// Point pairs of different folds that come close.
    fn folds(&self) -> Vec<(u32, u32)> {
        let reach = self.apart * 1.5;
        let cell = |p: V| p.a().map(|c| (c / reach).floor() as i32);
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (i, p) in self.x.iter().enumerate() {
            cells.entry(cell(*p)).or_default().push(i as u32);
        }
        let parts = split(self.x.len(), |range| {
            let mut out = vec![];
            for i in range {
                let p = self.x[i];
                let [x, y, z] = cell(p);
                let first = out.len();
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            for &j in cells.get(&[x + dx, y + dy, z + dz]).into_iter().flatten() {
                                if j as usize > i
                                    && (self.x[j as usize] - p).len() < reach
                                    && (self.rest[j as usize] - self.rest[i]).len() > 2. * reach
                                {
                                    out.push((i as u32, j));
                                }
                            }
                        }
                    }
                }
                out[first..].sort_unstable();
            }
            out
        });
        parts.into_iter().flatten().collect()
    }
    fn hold(&mut self, s: usize) {
        let Spring { a, b, rest, soft } = self.springs[s];
        let (a, b) = (a as usize, b as usize);
        let d = self.x[b] - self.x[a];
        let len = d.len();
        let (wa, wb) = (self.inv[a], self.inv[b]);
        // threads and folds give way under pressure instead of standing up like wire
        if len < 1e-9 || soft == 0. && len < rest * 0.98 {
            return;
        }
        let push = d * ((len - rest) / (len * (wa + wb + soft)));
        self.x[a] = self.x[a] + push * wa;
        self.x[b] = self.x[b] - push * wb;
    }
    fn tick(&mut self, touches: &[Touch], folds: &[(u32, u32)], floor: f64, motion: &Motion) {
        let (thick, grip) = (self.sheet.thickness, self.sheet.friction);
        let &Motion {
            wind, cap, steps, ..
        } = motion;
        let keep = (-motion.drag * H).exp();
        let faces = if wind.len() == 0. {
            vec![]
        } else {
            self.normals()
        };
        for s in 0..steps {
            for (v, n) in self.v.iter_mut().zip(&faces) {
                let blow = (wind - *v).dot(*n);
                *v = *v + *n * (blow * (AIR * blow.abs() * H).min(1.));
            }
            for ((x, v), old) in self.x.iter_mut().zip(&mut self.v).zip(&mut self.old) {
                *old = *x;
                *v = *v * keep;
                v.1 -= G * H;
                let speed = v.len();
                if speed > cap {
                    *v = *v * (cap / speed);
                }
                *x = *x + *v * H;
            }
            // sweep both ways in turn, so the fixed order does not pull the sheet to one side
            if s % 2 == 0 {
                (0..self.springs.len()).for_each(|i| self.hold(i));
                (0..self.threads).rev().for_each(|i| self.hold(i));
            } else {
                (0..self.springs.len()).rev().for_each(|i| self.hold(i));
                (0..self.threads).for_each(|i| self.hold(i));
            }
            for &(a, b) in folds {
                let (a, b) = (a as usize, b as usize);
                let d = self.x[b] - self.x[a];
                let len = d.len();
                if len < self.apart && len > 1e-9 {
                    let miss = (self.apart - len).min(V_OUT * H);
                    let push = d * (miss * 0.5 / len);
                    self.x[a] = self.x[a] - push;
                    self.x[b] = self.x[b] + push;
                }
            }
            for t in touches {
                let probe = self.probes[t.probe as usize];
                let place = t.from.lerp(t.to, (s + 1) as f64 / steps as f64);
                let now = self.at(&probe);
                let gap = (now - place).dot(t.n) - thick;
                if gap >= 0. {
                    continue;
                }
                let ids = probe.at.map(|i| i as usize);
                let was = self.old[ids[0]] * probe.w[0]
                    + self.old[ids[1]] * probe.w[1]
                    + self.old[ids[2]] * probe.w[2];
                let slip = (now - was) - (t.to - t.from) * (1. / steps as f64);
                let into = -slip.dot(t.n);
                let lift = (-gap).min(into.max(0.) + V_OUT * H);
                let side = slip + t.n * into;
                let along = side.len();
                let hold = (grip * lift / along.max(1e-12)).min(1.);
                self.shift(&probe, t.n * lift - side * hold);
            }
            for (x, old) in self.x.iter_mut().zip(&self.old) {
                let gap = x.1 - floor - thick;
                if gap < 0. {
                    let side = V(x.0 - old.0, 0., x.2 - old.2);
                    let hold = (grip * -gap / side.len().max(1e-12)).min(1.);
                    *x = *x - side * hold;
                    x.1 -= gap;
                }
            }
            for ((x, v), old) in self.x.iter().zip(&mut self.v).zip(&self.old) {
                *v = (*x - *old) * (1. / H);
            }
        }
    }
    /// Moves the probe by `by`, shared by the points that carry it.
    fn shift(&mut self, p: &Probe, by: V) {
        let share: f64 = (0..3)
            .map(|k| p.w[k] * p.w[k] * self.inv[p.at[k] as usize])
            .sum();
        for k in 0..3 {
            if p.w[k] > 0. {
                let i = p.at[k] as usize;
                self.x[i] = self.x[i] + by * (p.w[k] * self.inv[i] / share);
            }
        }
    }
    /// How many points are inside each actor.
    fn caught(&self, c: &Colliders, pose: &[V]) -> Vec<usize> {
        let count = |g: &Group| {
            let parts = split(self.x.len(), |range| {
                self.x[range]
                    .iter()
                    .filter(|p| g.encloses(**p, pose))
                    .count()
            });
            parts.iter().sum()
        };
        c.groups.iter().map(count).collect()
    }
    fn middle(&self) -> V {
        self.x.iter().fold(V::default(), |s, p| s + *p) * (1. / self.x.len() as f64)
    }
    fn normals(&self) -> Vec<V> {
        let tris = self.sheet.tris.iter().map(|t| t.map(|i| i as usize));
        smooth(tris, |i| i, &self.x, self.x.len())
    }
    /// Root mean square and largest speed since the points were at `before`, `span` seconds ago.
    fn pace(&self, before: &[V], span: f64) -> (f64, f64) {
        let ways = || self.x.iter().zip(before).map(|(a, b)| (*a - *b).len());
        let mean = (ways().map(|w| w * w).sum::<f64>() / self.x.len() as f64).sqrt();
        (mean / span, ways().fold(0., f64::max) / span)
    }
    fn measure(&self, touches: &[Touch], frame: usize, out: &mut Extremes) {
        let threads = self.springs[..self.threads].iter();
        let mut longer: Vec<f64> = threads
            .map(|s| (self.x[s.a as usize] - self.x[s.b as usize]).len() / s.rest - 1.)
            .collect();
        // one crease over a fingertip says nothing about the sheet: 99 of 100 threads stay below this
        let k = longer.len() * 99 / 100;
        let (_, stretch, _) = longer.select_nth_unstable_by(k, f64::total_cmp);
        if *stretch > out.stretch {
            (out.stretch, out.at[0]) = (*stretch, frame);
        }
        for t in touches {
            // after the tick that dealt with the contact
            let gap = (self.at(&self.probes[t.probe as usize]) - t.to).dot(t.n);
            out.gap = out.gap.min(gap);
        }
    }
}

fn mix(at: &[V], tri: [usize; 3], w: [f64; 3]) -> V {
    at[tri[0]] * w[0] + at[tri[1]] * w[1] + at[tri[2]] * w[2]
}

fn barycentric(p: V, [a, b, c]: [V; 3]) -> [f64; 3] {
    let (u, v, w) = (b - a, c - a, p - a);
    let (uu, uv, vv, wu, wv) = (u.dot(u), u.dot(v), v.dot(v), w.dot(u), w.dot(v));
    let det = uu * vv - uv * uv;
    if det <= 1e-24 {
        return [1., 0., 0.];
    }
    let y = ((vv * wu - uv * wv) / det).clamp(0., 1.);
    let z = ((uu * wv - uv * wu) / det).clamp(0., 1. - y);
    [1. - y - z, y, z]
}

/// Runs `work` over 0..n in ordered parts on the free cores.
fn split<T: Send>(n: usize, work: impl Fn(std::ops::Range<usize>) -> T + Sync) -> Vec<T> {
    let permits = crate::parallel::take_extra_permits((n / 1024).min(crate::system::threads()));
    let lanes = permits.len() + 1;
    let part = |k: usize| n * k / lanes..n * (k + 1) / lanes;
    if lanes == 1 {
        return vec![work(0..n)];
    }
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..lanes)
            .map(|k| {
                scope.spawn({
                    let work = &work;
                    move || work(part(k))
                })
            })
            .collect();
        std::iter::once(work(part(0)))
            .chain(others.into_iter().map(|h| h.join().expect("drape worker")))
            .collect()
    })
}

fn smooth(
    tris: impl Iterator<Item = [usize; 3]>,
    id: impl Fn(usize) -> usize,
    at: &[V],
    n: usize,
) -> Vec<V> {
    let mut out = vec![V::default(); n];
    for t in tris {
        let [a, b, c] = t.map(|i| at[i]);
        let face = (b - a).cross(c - a);
        for i in t {
            let o = &mut out[id(i)];
            *o = *o + face;
        }
    }
    out.iter_mut().for_each(|v| *v = v.unit());
    out
}

/// What the shot knows and the solver asks for.
pub(crate) struct Stage<'a> {
    /// Output times on the actors' clock, ascending.
    pub times: &'a [f64],
    /// 120 Hz ticks between two collider poses.
    pub interval: usize,
    /// What the messages call each collider group.
    pub names: &'a [String],
    pub floor: f64,
    /// The air at a time and place (m/s), when it moves.
    pub wind: Option<&'a dyn Fn(f64, V) -> V>,
    /// The sheet's placement mirrors it.
    pub mirrored: bool,
    /// The sheet's own vertices at a time, per mesh, without the simulation.
    pub placed: &'a dyn Fn(f64) -> Vec<Vec<V>>,
    /// The colliders' vertices at a time.
    pub pose: &'a dyn Fn(f64) -> Vec<V>,
}

impl super::Physics {
    pub(crate) fn has_sheet(&self) -> bool {
        self.sheet.is_some()
    }
    /// Simulates this actor's sheet into `snapshots` (one per output time) and returns its report and
    /// what went wrong with it, each with the index of the output time where it was worst.
    pub(crate) fn drape(
        &self,
        colliders: &mut Colliders,
        stage: &Stage<'_>,
        snapshots: &mut [super::State],
    ) -> R<(J, Vec<(usize, String)>)> {
        let Some(sheet) = &self.sheet else {
            return Ok((J::Null, vec![]));
        };
        let still = self.wind.len() == 0. && self.coupled_air.is_none();
        let air = |t: f64, at: V| (self.coupled_air.as_ref()).map_or(self.wind, |f| f(t, at));
        let stage = Stage {
            wind: (!still).then_some(&air),
            ..*stage
        };
        let (posed, row, faults) = run(sheet, colliders, &stage)?;
        for (s, p) in snapshots.iter_mut().zip(posed) {
            s.sheet = Some(p);
        }
        Ok((row, faults))
    }
}

type Outcome = (Vec<Arc<Posed>>, J, Vec<(usize, String)>);
/// One result per output time, the report row, and what went wrong.
fn run(sheet: &Sheet, colliders: &mut Colliders, stage: &Stage<'_>) -> R<Outcome> {
    let &Stage {
        times,
        interval,
        floor,
        wind,
        mirrored,
        placed,
        pose,
        names,
    } = stage;
    let started = std::time::Instant::now();
    let mut s = Solver::new(sheet, sheet.gather(&placed(0.)))?;
    let interval = interval.max(1);
    let mut from = pose(0.);
    let (mut was, mut now) = (Vec::new(), from.clone());
    // the bodies wait in their first pose while the sheet comes to rest
    let mut round = colliders.normals(&from);
    let mut memory = vec![];
    let mut folds = vec![];
    let mut motion = Motion {
        moved: vec![0.; colliders.groups.len()],
        before: vec![0.; colliders.groups.len()],
        wind: V::default(),
        drag: 3.,
        cap: V_MAX,
        steps: SUB,
    };
    let span = interval as f64 * DT;
    let quiet = |(mean, most): (f64, f64)| mean < 0.002 && most < 0.02;
    if let Some((group, n)) = s
        .caught(colliders, &from)
        .into_iter()
        .enumerate()
        .find(|g| g.1 > 0)
    {
        return fail(&format!(
            "drape: {n} of {} points start inside {}; lay the sheet flat above everything it should cover",
            s.x.len(),
            names[group]
        ));
    }
    let settle = (sheet.settle / DT).ceil() as usize;
    let mut before = s.x.clone();
    let mut speed = 0.;
    for k in 0..settle {
        if k % interval == 0 && k > 0 {
            crate::system::check_canceled()?;
            let pace = s.pace(&before, span);
            speed = pace.0;
            if k * 4 > 120 && quiet(pace) {
                break;
            }
            before.clone_from(&s.x);
            folds = s.folds();
        }
        let touches = s.touches(colliders, (&from, &from), &round, &motion, &mut memory);
        s.tick(&touches, &folds, floor, &motion);
    }
    let mut worst = Extremes {
        gap: f64::INFINITY,
        ..Extremes::default()
    };
    let mut out = Vec::with_capacity(times.len());
    let mut tick = 0;
    let mut to = from.clone();
    let mut touches = vec![];
    let mut parts = 1;
    // key intervals in a row without any movement of the bodies or the sheet
    let mut calm = 0;
    motion.drag = 1.;
    for (frame, &t) in times.iter().enumerate() {
        let last = (t * 120. + 1e-6).floor() as usize;
        while tick < last {
            let k = tick % interval;
            if k == 0 {
                crate::system::check_canceled()?;
                std::mem::swap(&mut from, &mut to);
                to = pose((tick + interval) as f64 * DT);
                let ways = colliders.fastest(&from, &to, interval);
                let fastest = ways.iter().fold(0., |m: f64, w| m.max(*w));
                calm = if fastest == 0. && wind.is_none() && quiet(s.pace(&before, span)) {
                    calm + 1
                } else {
                    0
                };
                before.clone_from(&s.x);
                // whole divisors of the solver steps
                let fine = |p: &usize| fastest <= STRIDE * *p as f64;
                parts = [1, 2, 3].into_iter().find(fine).unwrap_or(SUB);
                motion.steps = SUB / parts;
                motion.moved = ways.iter().map(|w| w / parts as f64).collect();
                let air = wind.map_or(V::default(), |f| f(tick as f64 * DT, s.middle()));
                motion.wind = air;
                motion.cap = V_MAX.max(1.2 * fastest / DT).max(air.len()).min(40.);
                if calm < 2 {
                    round = colliders.normals(&to);
                    colliders.sweep(&from, &to);
                    folds = s.folds();
                }
            }
            tick += 1;
            if calm >= 2 {
                continue;
            }
            for part in 1..=parts {
                let u = (k as f64 + part as f64 / parts as f64) / interval as f64;
                std::mem::swap(&mut was, &mut now);
                now.clear();
                now.extend(from.iter().zip(&to).map(|(a, b)| a.lerp(*b, u)));
                touches = s.touches(colliders, (&was, &now), &round, &motion, &mut memory);
                motion.before.clone_from(&motion.moved);
                s.tick(&touches, &folds, floor, &motion);
                colliders.groups.iter_mut().for_each(|g| g.aim(&now));
                let inside = touches.iter().filter(|t| t.inside).count();
                if inside > worst.inside {
                    (worst.inside, worst.at[1]) = (inside, frame);
                }
            }
        }
        s.measure(&touches, frame, &mut worst);
        let base = sheet.gather(&placed(t));
        let mut normals = s.normals();
        if mirrored {
            normals.iter_mut().for_each(|n| *n = -*n);
        }
        out.push(Arc::new(Posed {
            offsets: s.x.iter().zip(&base).map(|(a, b)| *a - *b).collect(),
            normals,
        }));
    }
    if s.x.iter().any(|p| !p.len().is_finite()) {
        return fail("drape: the sheet left the numeric range");
    }
    let caught = s.caught(colliders, &now).iter().sum();
    if caught > worst.inside {
        (worst.inside, worst.at[1]) = (caught, times.len() - 1);
    }
    let mut faults = vec![];
    if speed > 0.05 && sheet.settle > 0. {
        faults.push((
            0,
            format!("it still moved at {speed:.2} m/s when the shot began; raise drape.settle_s"),
        ));
    }
    if worst.inside > 0 {
        faults.push((
            worst.at[1],
            format!(
                "{} places on it were inside an actor; slow that motion or give the sheet a finer grid",
                worst.inside
            ),
        ));
    }
    if worst.stretch > 0.1 {
        faults.push((
            worst.at[0],
            format!(
                "it is stretched by {:.0} %: caught between bodies, or they move too fast for it",
                worst.stretch * 100.
            ),
        ));
    }
    let mm = |v: f64| J::Num((v * 1e4).round() / 10.);
    let row = obj([
        ("points", num(s.x.len())),
        ("rest_speed_mps", J::Num((speed * 1e3).round() / 1e3)),
        ("stretch_pct", J::Num((worst.stretch * 1e3).round() / 10.)),
        (
            "min_gap_mm",
            if worst.gap.is_finite() {
                mm(worst.gap)
            } else {
                J::Null
            },
        ),
        ("inside_max", num(worst.inside)),
        (
            "sim_s",
            J::Num((started.elapsed().as_secs_f64() * 100.).round() / 100.),
        ),
    ]);
    Ok((out, row, faults))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An even sheet of 2.5 cm cells, `size` m wide, centred over the origin at height `y`.
    fn sheet(size: f64, y: f64, friction: f64) -> (Sheet, Vec<V>) {
        let n = (size / 0.025).round() as usize;
        let at = |i: usize| (i as f64 / n as f64 - 0.5) * size;
        let points: Vec<V> = (0..=n)
            .flat_map(|z| (0..=n).map(move |x| V(at(x), y, at(z))))
            .collect();
        let mut tris = vec![];
        for z in 0..n as u32 {
            for x in 0..n as u32 {
                let (a, w) = (z * (n as u32 + 1) + x, n as u32 + 1);
                tris.extend([[a, a + w, a + 1], [a + 1, a + w, a + w + 1]]);
            }
        }
        let sheet = Sheet {
            weld: vec![(0..points.len() as u32).collect()],
            points: points.len(),
            tris,
            thickness: 0.012,
            friction,
            stiffness: 0.3,
            settle: 3.,
        };
        (sheet, points)
    }
    /// A box with outward faces, from `lo` to `hi`.
    fn block(lo: V, hi: V) -> (Vec<V>, Vec<[usize; 3]>) {
        let c = |i: usize| {
            let pick = |bit: usize, a: f64, b: f64| if i >> bit & 1 == 0 { a } else { b };
            V(
                pick(0, lo.0, hi.0),
                pick(1, lo.1, hi.1),
                pick(2, lo.2, hi.2),
            )
        };
        let quads = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ];
        let tris = quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        ((0..8).map(c).collect(), tris.collect())
    }
    /// Sheet positions at `times` over `solid`, which has moved by `path(t)`.
    fn fall(
        (sheet, start): (Sheet, Vec<V>),
        (verts, tris): (Vec<V>, Vec<[usize; 3]>),
        path: impl Fn(f64) -> V,
        times: &[f64],
    ) -> (Vec<Vec<V>>, J) {
        let pose = |t: f64| verts.iter().map(|v| *v + path(t)).collect::<Vec<V>>();
        let mut colliders = Colliders::new(vec![tris], &pose(0.));
        let stage = Stage {
            times,
            interval: 5,
            names: &["solid".to_owned()],
            floor: 0.,
            wind: None,
            mirrored: false,
            placed: &|_| vec![start.clone()],
            pose: &pose,
        };
        let (posed, row, _) = run(&sheet, &mut colliders, &stage).unwrap();
        let moved = |p: &Arc<Posed>| start.iter().zip(&p.offsets).map(|(a, b)| *a + *b).collect();
        (posed.iter().map(moved).collect(), row)
    }
    fn middle(points: &[V]) -> V {
        points[points.len() / 2]
    }

    #[test]
    fn a_sheet_lies_on_a_box_hangs_over_its_sides_and_stays_outside() {
        let solid = block(V(-0.15, 0., -0.15), V(0.15, 0.3, 0.15));
        let (at, row) = fall(sheet(0.6, 0.5, 0.6), solid, |_| V::default(), &[0., 0.5]);
        assert!(
            (middle(&at[0]).1 - 0.312).abs() < 0.003,
            "{:?}",
            middle(&at[0])
        );
        assert!(at[0][0].1 < 0.2, "the corner hangs: {:?}", at[0][0]);
        assert!(at[0].iter().all(|p| p.1 > 0.011), "above the floor");
        let inside = |p: &V| p.0.abs() < 0.149 && p.2.abs() < 0.149 && p.1 < 0.299;
        assert!(!at.iter().flatten().any(inside));
        assert_eq!(row["inside_max"], J::Num(0.));
        assert!(row["stretch_pct"].f().unwrap() < 5., "{row:?}");
        let drift = at[0].iter().zip(&at[1]).map(|(a, b)| (*a - *b).len());
        assert!(
            drift.fold(0., f64::max) < 0.012,
            "it stays put once at rest"
        );
    }

    #[test]
    fn friction_carries_a_sheet_along() {
        let slab = || block(V(-2., 0., -2.), V(2., 0.3, 2.));
        // 0.2 m to the side within a second, starting and ending gently
        let path = |t: f64| V(0.2 * (t * t * (3. - 2. * t)), 0., 0.);
        let ride = |friction| {
            let (at, _) = fall(sheet(0.5, 0.35, friction), slab(), path, &[0., 1.]);
            middle(&at[1]).0 - middle(&at[0]).0
        };
        assert!((ride(0.6) - 0.2).abs() < 0.01, "{}", ride(0.6));
        assert!(ride(0.).abs() < 0.01, "{}", ride(0.));
    }

    /// Hair cards and linings show their back to the sheet. Taking the back of the nearest triangle for
    /// the inside of the body threw the sheet off a sleeper.
    #[test]
    fn the_back_of_an_open_surface_is_not_an_inside() {
        let (mut verts, mut tris) = block(V(-0.15, 0., -0.15), V(0.15, 0.3, 0.15));
        let first = verts.len();
        for (x, z) in [(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)] {
            verts.push(V(x, 0.31, z));
        }
        let card = [[0, 1, 2], [0, 2, 3]].map(|t: [usize; 3]| t.map(|i| first + i));
        let [a, b, c] = card[0].map(|i| verts[i]);
        assert!((b - a).cross(c - a).1 < 0., "the card faces down");
        tris.extend(card);
        let (at, row) = fall(
            sheet(0.6, 0.5, 0.6),
            (verts, tris),
            |_| V::default(),
            &[0., 0.5],
        );
        assert_eq!(row["inside_max"], J::Num(0.));
        assert!(
            (middle(&at[1]).1 - 0.322).abs() < 0.003,
            "{:?}",
            middle(&at[1])
        );
        assert!(row["stretch_pct"].f().unwrap() < 5., "{row:?}");
    }

    /// A body faster than the sheet's own speed limit once went through it between two searches, and the
    /// report said nothing came through.
    #[test]
    fn a_fast_body_takes_the_sheet_with_it() {
        for speed in [5., 20.] {
            let solid = block(V(-0.15, 0., -0.15), V(0.15, 0.3, 0.15));
            let path = move |t: f64| V(0., speed * t.min(0.1), 0.);
            let times: Vec<f64> = (0..8).map(|f| f as f64 / 24.).collect();
            let (at, row) = fall(sheet(0.6, 0.5, 0.6), solid, path, &times);
            for (p, t) in at.iter().zip(&times) {
                let top = path(*t).1 + 0.3;
                assert!(middle(p).1 > top, "{speed} m/s at {t} s: {:?}", middle(p));
            }
            assert_eq!(row["inside_max"], J::Num(0.), "{speed} m/s: {row:?}");
        }
    }

    #[test]
    fn wind_lifts_a_sheet_off_its_bed_only_when_it_is_stronger_than_its_weight() {
        let blown = |wind: V| {
            let (sheet, start) = sheet(0.5, 0.35, 0.6);
            let (verts, tris) = block(V(-2., 0., -2.), V(2., 0.3, 2.));
            let mut colliders = Colliders::new(vec![tris], &verts);
            let stage = Stage {
                times: &[0., 0.5],
                interval: 5,
                names: &["bed".to_owned()],
                floor: 0.,
                wind: Some(&|_, _| wind),
                mirrored: false,
                placed: &|_| vec![start.clone()],
                pose: &|_| verts.clone(),
            };
            let (posed, _, _) = run(&sheet, &mut colliders, &stage).unwrap();
            let height = |p: &Posed| {
                let all = start.iter().zip(&p.offsets).map(|(a, b)| (*a + *b).1);
                all.sum::<f64>() / start.len() as f64
            };
            height(&posed[1]) - height(&posed[0])
        };
        // weight 4.9 N/m2, air 0.72 v2 N/m2
        assert!(blown(V(0., 2., 0.)).abs() < 0.002);
        assert!(blown(V(0., 4., 0.)) > 0.1);
    }

    #[test]
    fn a_sheet_that_starts_inside_is_refused() {
        let (verts, tris) = block(V(-0.5, 0., -0.5), V(0.5, 0.3, 0.5));
        let (sheet, start) = sheet(0.4, 0.2, 0.6);
        let mut colliders = Colliders::new(vec![tris], &verts);
        let stage = Stage {
            times: &[0.],
            interval: 5,
            names: &["bed".to_owned()],
            floor: -1.,
            wind: None,
            mirrored: false,
            placed: &|_| vec![start.clone()],
            pose: &|_| verts.clone(),
        };
        let e = run(&sheet, &mut colliders, &stage).unwrap_err().to_string();
        assert!(e.contains("289 of 289 points start inside bed"), "{e}");
    }

    /// The box jumps up by 0.15 m between two frames, faster than the sheet may move.
    #[test]
    fn a_sheet_hit_from_below_stays_outside_and_flies_no_higher_than_it_was_hit() {
        let solid = block(V(-0.5, 0., -0.5), V(0.5, 0.3, 0.5));
        let jump = |t: f64| V(0., 0.15 * (t * 24. - 2.).clamp(0., 1.), 0.);
        let times: Vec<f64> = (0..25).map(|f| f as f64 / 24.).collect();
        let (at, row) = fall(sheet(0.4, 0.4, 0.6), solid, jump, &times);
        assert_eq!(row["inside_max"], J::Num(0.), "{row:?}");
        assert!(
            (middle(&at[24]).1 - 0.462).abs() < 0.003,
            "{:?}",
            middle(&at[24])
        );
        let top = at.iter().flatten().fold(0f64, |m, p| m.max(p.1));
        let hit = 0.15 * 24.;
        assert!(top < 0.462 + hit * hit / (2. * G), "{top}");
    }
}
