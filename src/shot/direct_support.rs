//! Vertical support for translation-only direct physics. Build from the bottom
//! up each substep, then pass the load back down before solving sliding friction.
//! A free pair solve followed by floor projection lets heavy loads sink through
//! light supports. Only the current contact patch may support a body.
use super::*;

#[derive(Clone, Copy, Default)]
struct Load {
    normal: f64,
    drag: V,
    base: bool,
    held: bool,
    incoming: f64,
    event: Option<usize>,
}

struct Link {
    upper: usize,
    lower: usize,
    entering: bool,
    speed: f64,
    normal: f64,
    limit: f64,
    drag: V,
}

fn bounded(v: V, limit: f64) -> V {
    if v.dot(v) <= limit * limit {
        v
    } else {
        v.unit() * limit
    }
}

pub(super) struct Stack {
    order: Vec<usize>,
    loads: Vec<Load>,
    links: Vec<Link>,
    pub(super) landing: bool,
}

impl Stack {
    pub(super) const BYTES_PER_BODY: usize = size_of::<usize>() + size_of::<Load>();

    pub(super) fn new(count: usize) -> Self {
        Self {
            order: Vec::with_capacity(count),
            loads: vec![Load::default(); count],
            links: Vec::new(),
            landing: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.order.clear();
        self.links.clear();
        self.loads.fill(Load::default());
        self.landing = false;
    }

    // Keep the actual contact even if min_speed suppressed its event. A swept
    // rebound may already be above the floor by the end of the interval.
    pub(super) fn land(&mut self, i: usize, speed: f64, event: Option<usize>) {
        if self.loads.is_empty() {
            return;
        }
        if !self.landing {
            self.clear();
            self.landing = true;
        }
        self.loads[i].base = true;
        self.loads[i].incoming = speed;
        self.loads[i].event = event;
    }

    // Never let a distant pile loosen the tolerance for a free collision.
    pub(super) fn supported(&mut self, hits: &[PairImpact]) -> bool {
        if self.order.is_empty() {
            return false;
        }
        loop {
            let mut changed = false;
            let mut free = false;
            for h in hits {
                match (self.loads[h.i].held, self.loads[h.k].held) {
                    (false, false) => free = true,
                    (true, true) => {}
                    _ => {
                        self.loads[h.i].held = true;
                        self.loads[h.k].held = true;
                        changed = true;
                    }
                }
            }
            if !free || !changed {
                return !free;
            }
        }
    }

    fn transmit(&mut self, bodies: &mut [Body], at: (usize, f64), log: &mut ImpactLog) -> R<()> {
        // With no rotation the load split across identical contact planes is
        // underdetermined. Equal shares preserve symmetry and total momentum.
        for h in self.links.iter_mut().rev() {
            let share = h.normal;
            h.normal *= self.loads[h.upper].normal;
            h.limit *= h.normal;
            self.loads[h.lower].normal += h.normal;
            // Start with each layer's own drag plus the transmitted load.
            // This solves uniform sliding exactly even in a tall stack.
            h.drag = bounded(self.loads[h.upper].drag * share, h.limit);
            if !self.loads[h.lower].base {
                self.loads[h.lower].drag = self.loads[h.lower].drag + h.drag;
            }
        }
        for &i in &self.order {
            let load = &self.loads[i];
            if !load.base || load.normal == 0. {
                continue;
            }
            // Only a new impact in this substep can absorb the transferred
            // impulse. A resting load must never create or edit older events.
            let b = &bodies[i];
            let index = if self.landing {
                load.event
            } else {
                (log.step_start..log.rows.len()).rev().find(|&idx| {
                    let row = &log.rows[idx];
                    row["actor"].s().ok() == Some(log.labels[b.id].as_str())
                        && row["other"].s().is_ok()
                        && row["pos"].numbers::<3>().is_ok_and(|pos| {
                            (pos[1] - (b.pos.1 - b.half.1)).abs() <= CONTACT_TOLERANCE * b.half.1
                        })
                })
            };
            if let Some(index) = index {
                let row = &mut log.rows[index];
                let total = row["impulse_ns"].f()? + load.normal;
                if !total.is_finite() {
                    return fail("direct.physics non-finite support impulse");
                }
                row["impulse_ns"] = J::Num(total);
            }
        }
        for h in &self.links {
            if h.entering {
                let (a, b) = (&bodies[h.lower.min(h.upper)], &bodies[h.lower.max(h.upper)]);
                log.emit(
                    at,
                    a,
                    (num(b.id), b.surface),
                    box_focus(a, b.pos, b.half),
                    h.speed,
                    h.normal,
                )?;
            }
        }
        self.slide(bodies, at.0, log)
    }

    fn slide(&mut self, bodies: &mut [Body], frame: usize, log: &mut ImpactLog) -> R<()> {
        // The base has already paid friction on its own normal impulse. The
        // remaining budget comes from the supported bodies. Project accumulated
        // tangential impulses, otherwise the last support wins by input order.
        let project = |v: V, mass: f64, limit: f64, used: &mut V| {
            let next = *used + V(v.0, 0., v.2) * mass;
            let drag = bounded(next, limit);
            drag - std::mem::replace(used, drag)
        };
        for h in &self.links {
            let a = &mut bodies[h.lower];
            a.v = a.v + h.drag * (1. / a.mass);
            let b = &mut bodies[h.upper];
            b.v = b.v - h.drag * (1. / b.mass);
        }
        for pass in 0..96 {
            let mut delta = 0_f64;
            for &i in &self.order {
                let load = &mut self.loads[i];
                if load.base && load.normal > 0. {
                    let b = &mut bodies[i];
                    let d = project(
                        b.v,
                        b.mass,
                        b.material.friction * load.normal,
                        &mut load.drag,
                    ) * (1. / b.mass);
                    b.v = b.v - d;
                    delta = delta.max(d.dot(d));
                }
            }
            for h in &mut self.links {
                let a = &bodies[h.lower];
                let b = &bodies[h.upper];
                let reduced = a.mass * (b.mass / (a.mass + b.mass));
                let drag = project(b.v - a.v, reduced, h.limit, &mut h.drag);
                let (da, db) = (drag * (1. / a.mass), drag * (1. / b.mass));
                bodies[h.lower].v = bodies[h.lower].v + da;
                bodies[h.upper].v = bodies[h.upper].v - db;
                delta = delta.max(da.dot(da)).max(db.dot(db));
            }
            if delta < 1e-24 {
                break;
            }
            crate::system::check_canceled()?;
            if pass == 95 && delta > 1e-14 {
                log.unconverged.get_or_insert(frame);
            }
        }
        Ok(())
    }
}

// Keep a previous top contact while its horizontal overlap is positive even
// when one gravity step is deeper than the width of a narrow ledge.
fn on_top(b: &Body, center: V, half: V, reach: V, dt: f64) -> bool {
    let d = b.pos - center;
    let width = (half.0 + reach.0 - d.0.abs()).min(half.2 + reach.2 - d.2.abs());
    let depth = half.1 + b.half.1 - d.1;
    let eps = CONTACT_TOLERANCE * b.half.1;
    width > 0. && d.1 > 0. && depth >= -eps && depth <= -b.v.1 * dt + eps
}

// Only an already touching load shares the rebound. Testing both footprints
// lets a sliding crate leave the support without being pulled back onto it.
fn rode_together(a: &Body, b: &Body, spherical: bool) -> bool {
    let h = a.half + b.half;
    let start = b.previous - a.previous;
    let aligned = |d: V| {
        if spherical {
            d.0 == 0. && d.2 == 0.
        } else {
            d.0.abs() < h.0 && d.2.abs() < h.2
        }
    };
    (start.1 - h.1).abs() <= CONTACT_TOLERANCE * h.1 && aligned(start) && aligned(b.pos - a.pos)
}

impl StaticSurfaces<'_> {
    pub(super) fn settle_stacks(
        &self,
        bodies: &mut [Body],
        stack: &mut Stack,
        touching: &mut [bool],
        fixed: &[bool],
        at: (usize, f64),
        log: &mut ImpactLog,
    ) -> R<usize> {
        let count = bodies.len();
        let fall = -self.gravity.1 * self.dt;
        let landing = stack.landing;
        let Stack {
            order,
            loads,
            links,
            ..
        } = stack;
        order.extend((0..count).filter(|&i| loads[i].base || bodies[i].v.1 <= 0.));
        let height = |i: usize| {
            if landing {
                bodies[i].previous.1
            } else {
                bodies[i].pos.1
            }
        };
        order.sort_unstable_by(|&i, &k| height(i).total_cmp(&height(k)));
        let mut supported = 0;
        let mut contacts = 0;
        for j in 0..order.len() {
            crate::system::check_canceled()?;
            let i = order[j];
            let b = &bodies[i];
            let eps = CONTACT_TOLERANCE * b.half.1;
            let floor = self
                .floor
                .filter(|(y, _)| touching[i] && b.pos.1 - b.half.1 <= y + eps);
            let base = || {
                floor.map(|(y, _)| y).or_else(|| {
                    let reach = if self.radius.is_some() {
                        V::default()
                    } else {
                        b.half
                    };
                    self.boxes
                        .iter()
                        .enumerate()
                        .find_map(|(k, &(center, half, ..))| {
                            (fixed[i * self.boxes.len() + k]
                                && on_top(b, center, half, reach, self.dt))
                            .then_some(center.1 + half.1)
                        })
                })
            };
            if !landing && let Some(y) = base() {
                if -b.v.1 >= 1.5 * fall {
                    continue;
                }
                let b = &mut bodies[i];
                b.pos.1 = y + b.half.1;
                b.bounce(V::Y, self.gravity, self.dt);
                loads[i].base = true;
            }
            if !loads[i].base {
                let b = &bodies[i];
                let below = &order[..supported];
                let vertical = |k: usize| {
                    let a = &bodies[k];
                    let active = touching[pair_slot(count, i, k)];
                    if landing {
                        return active
                            && (loads[k].incoming + b.v.1).abs() <= 1e-10 * loads[k].incoming
                            && rode_together(a, b, self.radius.is_some());
                    }
                    if self.radius.is_some() {
                        a.pos.0 == b.pos.0
                            && a.pos.2 == b.pos.2
                            && a.pos.1 < b.pos.1
                            && contact(a, b, true).is_some_and(|(_, depth)| active || depth > 0.)
                    } else {
                        (active && on_top(b, a.pos, a.half, b.half, self.dt))
                            || contact(a, b, false).is_some_and(|(n, depth)| n.1 > 0. && depth > 0.)
                    }
                };
                let top = |k: usize| bodies[k].pos.1 + bodies[k].half.1;
                let Some(height) = below
                    .iter()
                    .copied()
                    .filter(|&k| vertical(k))
                    .map(top)
                    .max_by(f64::total_cmp)
                else {
                    continue;
                };
                let speed = -b.v.1;
                let mut bounce = b.material.restitution;
                let first = links.len();
                for &k in below {
                    if top(k) < height - eps || !vertical(k) {
                        continue;
                    }
                    bounce = bounce.min(bodies[k].material.restitution);
                    log.reserve(links, count * (count - 1) / 2)?;
                    links.push(Link {
                        upper: i,
                        lower: k,
                        entering: false,
                        speed,
                        normal: 0.,
                        limit: (bodies[k].material.friction * b.material.friction).sqrt(),
                        drag: V::default(),
                    });
                }
                let share = 1. / (links.len() - first) as f64;
                for h in &mut links[first..] {
                    h.normal = share;
                    h.entering =
                        !std::mem::replace(&mut touching[pair_slot(count, i, h.lower)], true);
                    contacts += usize::from(h.entering);
                }
                let rebound = if landing {
                    loads[i].incoming = speed;
                    links[first..]
                        .iter()
                        .map(|h| bodies[h.lower].v.1)
                        .fold(0., f64::max)
                } else if speed < 1.5 * fall {
                    0.
                } else {
                    speed * bounce
                };
                loads[i].normal = b.mass * (speed + rebound);
                loads[i].drag = bounded(
                    V(b.v.0, 0., b.v.2) * b.mass,
                    b.material.friction * loads[i].normal,
                );
                bodies[i].pos.1 = height + b.half.1;
                bodies[i].v.1 = rebound;
                if !landing && rebound > 0. {
                    continue;
                }
            }
            loads[i].held = true;
            order[supported] = i;
            supported += 1;
        }
        order.truncate(supported);
        if !links.is_empty() {
            stack.transmit(bodies, at, log)?;
        }
        stack.landing = false;
        Ok(contacts)
    }
}
