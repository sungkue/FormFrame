use super::*;

#[derive(Debug)]
struct Material {
    name: &'static str,
    preset: &'static str,
    surface: &'static str,
    density: f64,
    friction: f64,
    restitution: f64,
}

fn material(j: &J, actor: &J) -> R<Material> {
    // Nominal animation coefficients. Keep legacy dynamics for unassigned actors.
    let (name, preset, surface, density, friction, restitution) = match actor["physical_material"]
        .s()
        .or_else(|_| j["physical_material"].s())
        .ok()
    {
        Some("steel") => ("steel", "brushed_steel", "metal", 7850., 0.4, 0.5),
        Some("glass") => ("glass", "clear_glass", "glass", 2500., 0.3, 0.6),
        Some("wood") => ("wood", "warm_wood", "wood", 650., 0.5, 0.3),
        Some("stone") => ("stone", "rough_stone", "stone", 2700., 0.6, 0.2),
        Some("concrete") => ("concrete", "concrete_dry", "stone", 2400., 0.7, 0.15),
        None => ("", "", "metal", 1000., 0.2, 0.35),
        _ => return fail("unknown physical_material"),
    };
    Ok(Material {
        name,
        preset,
        surface,
        density,
        friction,
        restitution,
    })
}

pub(in crate::shot) fn physical_materials(job: &mut std::borrow::Cow<'_, J>) -> R<()> {
    let j = job.as_ref();
    let actors = j["actors"].list()?;
    if j["physical_material"] == J::Null && actors.iter().all(|a| a["physical_material"] == J::Null)
    {
        return Ok(());
    }
    let root = j["model"] != J::Null || j["mesh_sequence"] != J::Null;
    if !root && actors.is_empty() {
        return fail("physical_material requires a shot model or actors");
    }
    let mut rules = Vec::new();
    for (id, a) in root.then_some(j).into_iter().chain(actors).enumerate() {
        let m = material(j, a)?;
        if !m.preset.is_empty() {
            rules.push(obj([
                ("actor", num(id)),
                ("match", st("*")),
                ("preset", st(m.preset)),
            ]));
        }
    }
    // Later rules override individual fields while preserving the remaining defaults.
    let overrides = &mut job.to_mut()["material_overrides"];
    if let J::Arr(old) = overrides {
        rules.append(old);
    }
    *overrides = J::Arr(rules);
    Ok(())
}

fn coefficient(value: &J, default: f64) -> R<f64> {
    match value {
        J::Bool(false) => Ok(0.),
        J::Bool(true) | J::Null => Ok(default),
        _ => value.f(),
    }
}

#[derive(Debug)]
struct Body<'a> {
    id: usize,
    pos: V,
    previous: V,
    half: V,
    v: V,
    mass: f64,
    surface: &'a str,
    material: Material,
    track: Vec<V>,
}

pub(super) fn collider_bounds(c: &J) -> R<(V, V)> {
    let lo = V::from(c["min"].numbers()?);
    let hi = V::from(c["max"].numbers()?);
    let half = (hi - lo) * 0.5;
    if !half.a().into_iter().all(|x| x.is_finite() && x > 0.) {
        return fail("direct.physics.colliders requires finite min < max on all axes");
    }
    Ok((lo + half, half))
}

fn friction(v: V, n: V, dv: f64, mu: f64) -> V {
    if dv == 0. || mu == 0. {
        return n * dv;
    }
    let tangent = v - n * v.dot(n);
    n * dv - tangent.unit() * (mu * dv).min(tangent.len())
}

// Relative to the proxy dimensions. Equal translations accumulate round-off
// at different coordinates. A tiny gap keeps the latch without adding depth.
const CONTACT_TOLERANCE: f64 = 1e-9;

fn contact(a: &Body, b: &Body, spherical: bool) -> Option<(V, f64)> {
    let d = b.pos - a.pos;
    let h = a.half + b.half;
    if spherical {
        let reach = h.0 * (1. + CONTACT_TOLERANCE);
        if d.0.abs() > reach || d.1.abs() > reach || d.2.abs() > reach {
            return None;
        }
        let r = d.len();
        return (r <= reach).then(|| (if r > 1e-10 { d.unit() } else { V::Y }, (h.0 - r).max(0.)));
    }
    box_contact(d, b.previous - a.previous, h, CONTACT_TOLERANCE)
}

// Floor flags come first, followed by the lower triangle of unordered body pairs.
fn pair_slot(count: usize, i: usize, k: usize) -> usize {
    let hi = i.max(k);
    count + hi * (hi - 1) / 2 + i.min(k)
}

#[path = "direct_support.rs"]
mod support;
use support::Stack;

fn box_contact(d: V, previous: V, h: V, tolerance: f64) -> Option<(V, f64)> {
    let depths = std::array::from_fn::<_, 3, _>(|k| h.a()[k] - d.a()[k].abs());
    if depths
        .iter()
        .zip(h.a())
        .any(|(&v, radius)| v < -tolerance * radius)
    {
        return None;
    }
    let mut k = (0..3)
        .min_by(|&i, &j| depths[i].total_cmp(&depths[j]))
        .unwrap();
    let (mut sign, mut depth) = (d.a()[k].signum(), depths[k].max(0.));
    // On a narrow ledge, the smallest overlap can be sideways even for
    // a vertical fall. Use the last face entered during this substep.
    // Keep the minimum overlap for initial penetration and exact tangency.
    if depth > 0. {
        let mut least_remaining = f64::INFINITY;
        for (i, start) in previous.a().into_iter().enumerate() {
            let gap = start.abs() - h.a()[i];
            if gap < 0. {
                continue;
            }
            let distance = h.a()[i] - start.signum() * d.a()[i];
            let remaining = distance / (gap + distance);
            if remaining < least_remaining {
                least_remaining = remaining;
                k = i;
                sign = start.signum();
                depth = distance;
            }
        }
    }
    let mut normal = [0.; 3];
    normal[k] = sign;
    Some((V::from(normal), depth))
}

// After separation the intersection is the contact patch, including its zero-width normal axis.
fn box_focus(a: &Body, center: V, half: V) -> V {
    let (lo, hi) = ((a.pos - a.half).a(), (a.pos + a.half).a());
    let (other_lo, other_hi) = ((center - half).a(), (center + half).a());
    V::from(std::array::from_fn(|i| {
        (lo[i].max(other_lo[i]) + hi[i].min(other_hi[i])) * 0.5
    }))
}

fn static_contact(b: &Body, center: V, half: V, radius: Option<f64>) -> Option<(V, f64)> {
    let d = b.pos - center;
    if let Some(r) = radius {
        if d.0.abs() > half.0 + r || d.1.abs() > half.1 + r || d.2.abs() > half.2 + r {
            return None;
        }
        let near = V::from(std::array::from_fn(|i| {
            d.a()[i].clamp(-half.a()[i], half.a()[i])
        }));
        let delta = d - near;
        let length = delta.len();
        if length > 1e-10 {
            return (length <= r).then(|| (delta.unit(), r - length));
        }
    }
    let previous = if radius.is_some() {
        d
    } else {
        b.previous - center
    };
    box_contact(d, previous, half + b.half, 0.)
}

// Each face crossing changes which coordinates contribute to the squared
// distance to the box. Between crossings that distance is a quadratic.
fn sweep_box(start: V, step: V, half: V, radius: f64) -> Option<(f64, V)> {
    let mut cuts = [0.; 8];
    cuts[1] = 1.;
    let mut len = 2;
    for ((x, dx), h) in start.a().into_iter().zip(step.a()).zip(half.a()) {
        if x.min(x + dx) > h + radius || x.max(x + dx) < -h - radius {
            return None;
        }
        if dx != 0. {
            for t in [(-h - x) / dx, (h - x) / dx] {
                if t > 0. && t < 1. {
                    cuts[len] = t;
                    len += 1;
                }
            }
        }
    }
    cuts[..len].sort_unstable_by(f64::total_cmp);
    for pair in cuts[..len].windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        let mid = start + step * ((lo + hi) * 0.5);
        let mut offset = [0.; 3];
        let mut velocity = [0.; 3];
        for i in 0..3 {
            let x = mid.a()[i];
            if x.abs() > half.a()[i] {
                offset[i] = start.a()[i] + step.a()[i] * lo - x.signum() * half.a()[i];
                velocity[i] = step.a()[i];
            }
        }
        let (d, v) = (V::from(offset), V::from(velocity));
        let toward = -d.dot(v);
        if toward <= 0. {
            continue;
        }
        let c = d.dot(d) - radius * radius;
        // Keep long steps out of the subtraction and reject roundoff at tangency.
        let cross = d.cross(v);
        let scale = v.dot(v) * radius * radius;
        let disc = scale - cross.dot(cross);
        if disc <= 16. * f64::EPSILON * scale {
            continue;
        }
        let t = c.max(0.) / (toward + disc.sqrt());
        if lo + t < hi {
            let delta = d + v * t;
            return Some((lo + t, delta * (1. / delta.len())));
        }
    }
    None
}

impl Body<'_> {
    fn bounce(&mut self, normal: V, gravity: V, dt: f64) -> Option<(f64, f64)> {
        let speed = -self.v.dot(normal);
        if speed <= 0. {
            return None;
        }
        let fall = (-gravity.dot(normal)).max(0.) * dt;
        let dv = if speed < fall * 1.5 {
            speed
        } else {
            (1. + self.material.restitution) * speed
        };
        self.v = self.v + friction(self.v, normal, dv, self.material.friction);
        (speed > fall * 1.01).then_some((speed, self.mass * dv))
    }
}

struct StaticSurfaces<'a> {
    boxes: &'a [(V, V, String, &'a str)],
    floor: Option<(f64, &'a str)>,
    gravity: V,
    dt: f64,
    radius: Option<f64>,
}

impl StaticSurfaces<'_> {
    fn advance(
        &self,
        (k, b): (usize, &mut Body),
        (frame, end_time): (usize, f64),
        fixed: &mut [bool],
        grounded: &mut bool,
        impacts: &mut ImpactLog,
        stack: &mut Stack,
    ) -> R<usize> {
        let mut remaining = self.dt;
        let mut contacts = 0;
        let radius = b.half.0;
        for hit in 0..=8 {
            let step = b.v * remaining;
            let mut first = None;
            if let Some((floor, surface)) = self.floor {
                let gap = b.pos.1 - radius - floor;
                if step.1 < 0. && gap < -step.1 {
                    first = Some((gap.max(0.) / -step.1, V::Y, None, "floor", surface));
                }
            }
            for (i, (center, half, name, surface)) in self.boxes.iter().enumerate() {
                if let Some((frac, n)) = sweep_box(b.pos - *center, step, *half, radius)
                    && first.is_none_or(|(t, ..)| frac < t)
                {
                    first = Some((frac, n, Some(i), name.as_str(), *surface));
                }
            }
            let Some((frac, n, index, name, surface)) = first else {
                b.pos = b.pos + step;
                return Ok(contacts);
            };
            if hit == 8 {
                return fail(
                    "direct.physics.sweep_static exceeds 8 hits per step; increase substeps",
                );
            }
            b.pos = b.pos + step * frac;
            remaining *= 1. - frac;
            let active = match index {
                Some(i) => &mut fixed[i],
                None => &mut *grounded,
            };
            let entering = !*active || (hit > 0 && frac > 0.);
            *active = true;
            contacts += usize::from(entering);
            if let Some((speed, impulse)) = b.bounce(n, self.gravity, self.dt)
                && entering
            {
                let idx = impacts.rows.len();
                impacts.emit(
                    (frame, (end_time - remaining).max(0.)),
                    b,
                    (st(name), surface),
                    b.pos - n * radius,
                    speed,
                    impulse,
                )?;
                if n.1 == 1. {
                    stack.land(k, speed, (impacts.rows.len() > idx).then_some(idx));
                }
            }
        }
        unreachable!()
    }
}

// Preserve the relative acceleration but split it by inverse mass. Equal radii
// can have different densities, so equal accelerations would move the centre of mass.
fn fluid(
    bodies: &mut [Body],
    radius: f64,
    cohesion: f64,
    viscosity: f64,
    dt: f64,
    forces: &mut [V],
) -> R<()> {
    forces.fill(V::default());
    for (i, a) in bodies.iter().enumerate() {
        crate::system::check_canceled()?;
        for (k, b) in bodies.iter().enumerate().skip(i + 1) {
            let d = b.pos - a.pos;
            let q = d.len() / (4. * radius);
            if q >= 1. {
                continue;
            }
            let force = (d.unit() * (cohesion * 9.81 * (2. * q - 1.))
                + (b.v - a.v) * (viscosity * 20.))
                * (1. - q);
            let mass = a.mass + b.mass;
            forces[i] = forces[i] + force * (2. * (b.mass / mass));
            forces[k] = forces[k] - force * (2. * (a.mass / mass));
        }
    }
    for (b, &force) in bodies.iter_mut().zip(forces.iter()) {
        b.v = b.v + force * dt;
    }
    Ok(())
}

fn build_bodies<'a>(
    j: &'a J,
    scene: &Scene,
    moved: &[bool],
    ids: &[usize],
    radius: Option<f64>,
    v: V,
) -> R<Vec<Body<'a>>> {
    let p = &j["direct"]["physics"];
    let surfaces = p["surfaces"].list()?;
    let mut bodies = Vec::with_capacity(ids.len());
    for (index, &id) in ids.iter().enumerate() {
        let (a, b) = scene.actor_bounds[id];
        if moved[id]
            || [
                "beats",
                "motion_6dof",
                "flight_6dof",
                "mesh_sequence",
                "locomotion",
                "bounds_clamp",
            ]
            .iter()
            .any(|k| scene.specs[id][k] != J::Null)
        {
            return fail(&format!(
                "direct.physics actor {id} has another motion source"
            ));
        }
        let half = radius.map_or((b - a) * 0.5, |r| V(r, r, r));
        if !half.a().iter().all(|h| h.is_finite() && *h > 0.) {
            return fail("direct.physics needs finite 3D actor bounds");
        }
        let pos = (a + b) * 0.5;
        if !pos.a().into_iter().all(f64::is_finite) {
            return fail("direct.physics needs finite actor positions");
        }
        let track = vec![pos];
        let mut material = material(j, scene.specs[id])?;
        material.friction = coefficient(&p["friction"], material.friction)?;
        material.restitution = coefficient(&p["restitution"], material.restitution)?;
        material.density = p["density"].opt_f(material.density)?;
        let mass = radius.map_or(8. * half.0 * half.1 * half.2, |r| {
            4. * std::f64::consts::PI * r.powi(3) / 3.
        }) * material.density;
        if !mass.is_finite() || mass < 1e-12 {
            return fail("direct.physics invalid mass");
        }
        bodies.push(Body {
            id,
            pos,
            previous: pos,
            half,
            v,
            mass,
            surface: surfaces.get(index).map_or(Ok(material.surface), J::s)?,
            material,
            track,
        });
    }
    Ok(bodies)
}

struct ImpactLog<'a> {
    labels: &'a [String],
    threshold: f64,
    event: &'a str,
    unconverged: Option<usize>,
    remaining: usize,
    step_start: usize,
    rows: Vec<J>,
}

// Impacts also feed VFX before start_frame. Keep the full history, allowing
// space for the source rows and both event copies in World::write_outputs.
fn impact_bytes(row: &J, labels: &[String]) -> usize {
    let label = row["other"].u().ok().map_or(0, |id| labels[id].len());
    row.footprint()
        .saturating_mul(3)
        .saturating_add(label.saturating_mul(2))
}

impl ImpactLog<'_> {
    fn reserve<T>(&mut self, pairs: &mut Vec<T>, limit: usize) -> R<()> {
        if pairs.len() == pairs.capacity() {
            let add = pairs.capacity().max(1).min(limit - pairs.len());
            self.charge(add.saturating_mul(size_of::<T>()))?;
            pairs.try_reserve_exact(add)?;
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> R<()> {
        if bytes > self.remaining {
            return fail(
                "direct.physics impacts exceed working-memory budget; raise --mem-mb or min_speed",
            );
        }
        self.remaining -= bytes;
        Ok(())
    }

    fn emit(
        &mut self,
        (frame, time): (usize, f64),
        a: &Body,
        (other, surface): (J, &str),
        position: V,
        speed: f64,
        impulse: f64,
    ) -> R<()> {
        if speed < self.threshold || speed <= 0. {
            return Ok(());
        }
        if !speed.is_finite()
            || !impulse.is_finite()
            || !position.a().into_iter().all(f64::is_finite)
        {
            return fail("direct.physics non-finite impact");
        }
        let pair = [a.surface, surface];
        let preset = if pair.contains(&"glass") {
            "impact_glass"
        } else if pair.contains(&"metal") {
            "impact"
        } else if pair.contains(&"wood") {
            "impact_wood"
        } else {
            "impact_stone"
        };
        let row = obj([
            ("surfaces", arr(pair.into_iter().map(st))),
            ("impact_preset", st(preset)),
            ("trigger_id", st(self.event)),
            ("kind", st("impact")),
            ("actor", st(&self.labels[a.id])),
            // Keep the actor index distinct from fixed surfaces until the public report.
            ("other", other),
            ("frame", num(frame)),
            ("time_s", J::Num(time)),
            ("speed_mps", J::Num(speed)),
            ("impulse_ns", J::Num(impulse)),
            ("pos", nums(position.a())),
        ]);
        self.charge(impact_bytes(&row, self.labels))?;
        self.rows.push(row);
        Ok(())
    }
}

fn contact_onset(
    active: &mut bool,
    hit: Option<(V, f64)>,
    iteration: usize,
) -> Option<(V, f64, bool)> {
    let Some((n, depth)) = hit else {
        if iteration == 0 {
            *active = false;
        }
        return None;
    };
    if depth == 0. {
        return None;
    }
    Some((n, depth, !std::mem::replace(active, true)))
}

// A previously touching pair can accelerate when a third body hits it. Its
// impulse must use the same velocity snapshot as newly closing pairs. Only
// event emission depends on whether this is the start of a contact.
struct PairImpact {
    i: usize,
    k: usize,
    entering: bool,
    n: V,
    share: f64,
    mu: f64,
    bounce: f64,
    gap: f64,
    speed: f64,
    shift: f64,
    impulse: V,
}

fn resolve_impacts(
    hits: &mut [PairImpact],
    bodies: &mut [Body],
    surfaces: &StaticSurfaces,
    stack: &mut Stack,
    at: (usize, f64),
    log: &mut ImpactLog,
) -> R<()> {
    if hits.is_empty() {
        return Ok(());
    }
    // On supported, slow, inelastic contacts both bodies can move by the
    // 1.5 g dt settling speed. Bound iteration error to 1% of the gravity
    // increment and its travel, separately in m/s and m. Fast or elastic
    // impacts and free motion keep the tight solve.
    let single = hits.len() == 1;
    let fall = -surfaces.gravity.1 * surfaces.dt;
    let resting = !single
        && fall > 0.
        && hits.iter().all(|h| h.speed < 3. * fall && h.bounce < 1.)
        && stack.supported(hits);
    let speed_tol = if resting {
        (0.01 * fall).clamp(1e-12, 1e-4)
    } else {
        1e-12
    };
    let dist_tol = if resting {
        (speed_tol * surfaces.dt).clamp(1e-12, 1e-7)
    } else {
        1e-12
    };
    // Project accumulated impulses onto the Coulomb cone. An isolated pair
    // needs just the original closed-form bounce.
    for pass in 0..96 {
        let (mut distance, mut speed_sq) = (0_f64, 0_f64);
        for h in &mut *hits {
            let (left, right) = bodies.split_at_mut(h.k);
            let (a, b) = (&mut left[h.i], &mut right[0]);
            let share = h.share;
            // A neighbouring contact may have moved either body even on pass zero.
            let shift = (h.shift + (h.gap - (b.pos - a.pos).dot(h.n))).max(0.);
            let dx = shift - h.shift;
            a.pos = a.pos - h.n * (dx * share);
            b.pos = b.pos + h.n * (dx * (1. - share));
            h.shift = shift;
            let v = b.v - a.v - h.impulse;
            let dv = if single {
                (1. + h.bounce) * h.speed
            } else {
                (h.bounce * h.speed - v.dot(h.n)).max(0.)
            };
            let impulse = friction(v, h.n, dv, h.mu);
            let change = impulse - h.impulse;
            a.v = a.v - change * share;
            b.v = b.v + change * (1. - share);
            h.impulse = impulse;
            distance = distance.max(dx.abs());
            speed_sq = speed_sq.max(change.dot(change));
        }
        if single || (distance < dist_tol && speed_sq < speed_tol * speed_tol) {
            break;
        }
        crate::system::check_canceled()?;
        if pass == 95 && (distance > 1e-7 || speed_sq > 1e-14) {
            log.unconverged.get_or_insert(at.0);
        }
    }
    for h in hits {
        let (a, b) = (&bodies[h.i], &bodies[h.k]);
        let normal = h.impulse.dot(h.n);
        if h.entering && normal > 0. {
            let pos = if surfaces.radius.is_some() {
                a.pos + (b.pos - a.pos) * 0.5
            } else {
                box_focus(a, b.pos, b.half)
            };
            log.emit(
                at,
                a,
                (num(b.id), b.surface),
                pos,
                h.speed,
                a.mass * h.share * normal,
            )?;
        }
    }
    Ok(())
}

// The pose track stops at frame end. The integrator continues through its
// impact window, so continuation also needs the actual tail and contact flags.
struct Checkpoint {
    end: usize,
    tracks: Vec<Arc<Vec<V>>>,
    tail: Vec<(V, V)>,
    touching: Vec<bool>,
    fixed: Vec<bool>,
    contacts: usize,
    peak_step_sq: f64,
    peak_step_at: Option<(usize, usize)>,
    last_velocity: Vec<V>,
    unconverged: Option<usize>,
    step_start: usize,
    events: Vec<J>,
}

type Cache = crate::bake_cache::BakeCache<(Arc<str>, usize), Checkpoint>;

impl Checkpoint {
    fn bytes(&self) -> usize {
        self.tracks.capacity()
            * (size_of::<Arc<Vec<V>>>() + size_of::<Vec<V>>() + 2 * size_of::<usize>())
            + self
                .tracks
                .iter()
                .map(|t| t.capacity() * size_of::<V>())
                .sum::<usize>()
            + self.tail.capacity() * size_of::<(V, V)>()
            + self.touching.capacity()
            + self.fixed.capacity()
            + self.last_velocity.capacity() * size_of::<V>()
            + (self.events.capacity() - self.events.len()) * size_of::<J>()
            + self.events.iter().map(J::footprint).sum::<usize>()
    }
}

pub(super) fn solve(j: &J, scene: &mut Scene, moved: &[bool], span: f64) -> R<(f64, Vec<J>)> {
    static CACHE: Cache = Cache::new();
    solve_with(
        j,
        scene,
        moved,
        span,
        &CACHE,
        crate::system::cache_budget().shared,
    )
}

fn solve_with(
    j: &J,
    scene: &mut Scene,
    moved: &[bool],
    span: f64,
    cache: &Cache,
    limit: usize,
) -> R<(f64, Vec<J>)> {
    let p = &j["direct"]["physics"];
    let ids = selection(p, scene.actors.len())?;
    let fps = scene.fps;
    let end = j["frame"]
        .u()
        .or_else(|_| j["end_frame"].opt_u((fps * span.max(2.)).ceil() as usize))?;
    let steps = p["substeps"].opt_u(4)?;
    if steps == 0 || steps == usize::MAX {
        return fail("direct.physics requires positive, representable substeps");
    }
    let dt = 1. / (fps * steps as f64);
    let gravity = match &p["gravity"] {
        J::Bool(false) => V::default(),
        J::Bool(true) | J::Null => V(0., -9.81, 0.),
        a => V::from(a.numbers()?),
    };
    let v = V::from(p["velocity"].numbers().unwrap_or([0.; 3]));
    let floor = p["floor_y"].opt_f(scene.film.floor_y.unwrap_or(0.))?;
    let floor_enabled = p["floor"] != J::Bool(false);
    let contacts_enabled = p["contacts"] != J::Bool(false);
    let liquid = p["liquid_radius_m"].f().ok();
    let radius = liquid.or_else(|| p["sphere_radius_m"].f().ok());
    let cohesion = p["cohesion"].opt_f(0.12)?;
    let viscosity = p["viscosity"].opt_f(0.08)?;
    let count = ids.len();
    let boxes = if contacts_enabled {
        p["colliders"].list()?
    } else {
        &[]
    };
    if count == 0 {
        return fail("direct.physics requires at least one actor");
    }
    // One floor flag per body followed by one flag per unordered pair.
    // With contacts disabled, the solver only retains the floor flags.
    let pairs = if contacts_enabled {
        count.saturating_mul(count - 1) / 2
    } else {
        0
    };
    let support = pairs > 0 && liquid.is_none() && (floor_enabled || !boxes.is_empty());
    let settle = support && gravity.1 < 0.;
    let stack_slots = if support { count } else { 0 };
    let track_bytes = count
        .saturating_mul(end.saturating_add(1))
        .saturating_mul(size_of::<V>());
    let live_bytes = scene.budget.saturating_add(track_bytes);
    let need = live_bytes
        .saturating_add(count.saturating_mul(size_of::<Body>() + 4 * size_of::<V>()))
        .saturating_add(count.saturating_add(pairs))
        .saturating_add(stack_slots.saturating_mul(Stack::BYTES_PER_BODY))
        .saturating_add(count.saturating_mul(boxes.len()))
        .saturating_add(
            boxes
                .len()
                .saturating_mul(size_of::<(V, V, String, &str)>()),
        );
    if need > scene.mem_limit {
        return crate::shot::scene::over_budget("direct.physics", need, scene.mem_limit);
    }
    let impact_budget = scene.mem_limit - need;
    let colliders = boxes
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (center, half) = collider_bounds(c)?;
            Ok((
                center,
                half,
                format!("collider:{i}"),
                c["surface"].s().unwrap_or("stone"),
            ))
        })
        .collect::<R<Vec<_>>>()?;
    let ground = p["floor_surface"].s().unwrap_or("stone");
    let surfaces = StaticSurfaces {
        boxes: &colliders,
        floor: floor_enabled.then_some((floor, ground)),
        gravity,
        dt,
        radius,
    };
    let sweep = (p["sweep_static"] == J::Bool(true)).then_some(&surfaces);
    if scene.script.is_some() || j["terra_fsi"] != J::Null {
        return fail("direct.physics requires unbound actors");
    }
    let mut bodies = build_bodies(j, scene, moved, &ids, radius, v)?;
    let mut impacts = ImpactLog {
        labels: &scene.labels,
        threshold: p["min_speed"].opt_f(0.1)?,
        event: p["event"].s().unwrap_or("impact"),
        unconverged: None,
        remaining: impact_budget,
        step_start: 0,
        rows: Vec::new(),
    };
    let start = j["frame"].u().or_else(|_| j["start_frame"].opt_u(0))?;
    let measure = j["applied"] == J::Bool(true);
    // Only resolved proxies enter this solver. Bounds, material, labels and
    // the implicit scene floor can change even if the physics JSON is identical.
    let inputs: Arc<str> = if limit == 0 {
        "".into()
    } else {
        format!(
            "{:?}",
            (
                p,
                &scene.labels,
                &bodies,
                fps,
                floor,
                measure.then_some(start)
            )
        )
        .into()
    };
    let compute = || -> R<Checkpoint> {
        let mut contacts = 0usize;
        let mut peak_step_sq = 0.;
        let mut peak_step_at = None;
        // The final frame's impact window extends beyond its sampled pose. Frame 0 uses v.
        let mut last_velocity = vec![v; count];
        let pair_count = if contacts_enabled { count } else { 0 };
        let iterations = if contacts_enabled {
            3
        } else {
            usize::from(floor_enabled)
        };
        let mut forces = vec![V::default(); if liquid.is_some() { count } else { 0 }];
        // Resting contacts and repeated solver corrections are not new impacts.
        let mut touching = vec![false; count + pairs];
        let mut fixed = vec![false; count * colliders.len()];
        let mut pending = Vec::<PairImpact>::new();
        let mut stack = Stack::new(stack_slots);
        for (k, b) in bodies.iter().enumerate() {
            crate::system::check_canceled()?;
            let check_start = |surface: &str, depth: f64| -> R<()> {
                if sweep.is_some() && depth > CONTACT_TOLERANCE * b.half.0 {
                    return fail(&format!(
                        "direct.physics.sweep_static: actor {} starts inside {surface} by {depth} m",
                        b.id
                    ));
                }
                Ok(())
            };
            for (i, &(center, half, _, _)) in colliders.iter().enumerate() {
                if let Some((n, depth)) = static_contact(b, center, half, radius) {
                    check_start(&colliders[i].2, depth)?;
                    fixed[k * colliders.len() + i] = b.v.dot(n) >= 0.;
                }
            }
            if floor_enabled {
                check_start("floor", floor + b.half.1 - b.pos.1)?;
            }
            touching[k] = floor_enabled && b.pos.1 - b.half.1 <= floor && b.v.1 >= 0.;
            if !contacts_enabled {
                continue;
            }
            for (i, a) in bodies[..k].iter().enumerate() {
                touching[pair_slot(count, i, k)] = contact(a, b, radius.is_some()).is_some();
            }
        }
        for b in &mut bodies {
            b.track.reserve_exact(end);
        }
        let mut first = 0;
        if limit > 0
            && end > 0
            && let Some(old) = cache.get_matching(|(key, n), _| {
                if *n < end && *key == inputs {
                    *n + 1
                } else {
                    0
                }
            })
        {
            crate::system::cache_event("direct_resume");
            first = old.end + 1;
            for ((b, &(pos, velocity)), track) in bodies.iter_mut().zip(&old.tail).zip(&old.tracks)
            {
                b.pos = pos;
                b.v = velocity;
                b.track.extend_from_slice(&track[1..]);
            }
            fixed.clone_from(&old.fixed);
            touching.clone_from(&old.touching);
            contacts = old.contacts;
            peak_step_sq = old.peak_step_sq;
            peak_step_at = old.peak_step_at;
            impacts.unconverged = old.unconverged;
            impacts.step_start = old.step_start;
            impacts.charge(
                old.events
                    .iter()
                    .map(|e| impact_bytes(e, impacts.labels))
                    .sum(),
            )?;
            impacts.rows.clone_from(&old.events);
        }
        // A frame owns [frame/fps, (frame+1)/fps). Finish its substeps even
        // on the final frame, but only record poses at frame boundaries.
        for frame in first..=end {
            crate::system::check_canceled()?;
            let last_window = sweep.is_some() && frame == end;
            for s in usize::from(frame == 0)..steps + usize::from(last_window) {
                crate::system::check_canceled()?;
                let time = (frame as f64 + s as f64 / steps as f64) / fps;
                let at = (frame, time);
                let step_frame = frame - usize::from(sweep.is_some() && s == 0);
                // The previous final sweep already advanced this interval, but
                // never resolved pairs or sampled its right endpoint. Do those now.
                if !(sweep.is_some() && s == 0 && frame == first) {
                    impacts.step_start = impacts.rows.len();
                    if let Some(r) = liquid {
                        fluid(&mut bodies, r, cohesion, viscosity, dt, &mut forces)?;
                    }
                    for (k, b) in bodies.iter_mut().enumerate() {
                        b.previous = b.pos;
                        b.v = b.v + gravity * dt;
                        let step = b.v * dt;
                        if measure && step_frame >= start {
                            let d2 = step.dot(step);
                            if !d2.is_finite() {
                                return fail("direct.physics non-finite step distance");
                            }
                            if d2 > peak_step_sq {
                                peak_step_sq = d2;
                                peak_step_at = Some((step_frame, b.id));
                            }
                        }
                        if let Some(sweep) = &sweep {
                            crate::system::check_canceled()?;
                            let hits = sweep.advance(
                                (k, b),
                                (step_frame, time),
                                &mut fixed[k * colliders.len()..(k + 1) * colliders.len()],
                                &mut touching[k],
                                &mut impacts,
                                &mut stack,
                            )?;
                            if step_frame >= start {
                                contacts += hits;
                            }
                        } else {
                            b.pos = b.pos + step;
                        }
                    }
                    // Resolve the landing before the swept interval is cached.
                    if stack.landing {
                        surfaces.settle_stacks(
                            &mut bodies,
                            &mut stack,
                            &mut touching,
                            &fixed,
                            at,
                            &mut impacts,
                        )?;
                    }
                }
                if s == steps {
                    // Only the swept interval belongs to the last frame, not its right endpoint.
                    break;
                }
                for iteration in 0..iterations {
                    let mut corrected = false;
                    stack.clear();
                    if settle && (touching[..count].contains(&true) || fixed.contains(&true)) {
                        let hits = surfaces.settle_stacks(
                            &mut bodies,
                            &mut stack,
                            &mut touching,
                            &fixed,
                            at,
                            &mut impacts,
                        )?;
                        if frame >= start {
                            contacts += hits;
                        }
                    }
                    for k in 0..pair_count {
                        crate::system::check_canceled()?;
                        let (left, right) = bodies.split_at_mut(k);
                        let b = &mut right[0];
                        for (i, a) in left.iter_mut().enumerate() {
                            let active = &mut touching[pair_slot(count, i, k)];
                            let hit = contact(a, b, radius.is_some());
                            let Some((n, depth, entering)) = contact_onset(active, hit, iteration)
                            else {
                                continue;
                            };
                            corrected = true;
                            contacts += usize::from(entering && frame >= start);
                            let speed = -(b.v - a.v).dot(n);
                            if speed > 0. {
                                impacts.reserve(&mut pending, pairs)?;
                                pending.push(PairImpact {
                                    i,
                                    k,
                                    entering,
                                    n,
                                    share: b.mass / (a.mass + b.mass),
                                    mu: (a.material.friction * b.material.friction).sqrt(),
                                    bounce: a.material.restitution.min(b.material.restitution),
                                    gap: (b.pos - a.pos).dot(n) + depth,
                                    speed,
                                    shift: 0.,
                                    impulse: V::default(),
                                });
                                continue;
                            }
                            let share = b.mass / (a.mass + b.mass);
                            a.pos = a.pos - n * (depth * share);
                            b.pos = b.pos + n * (depth * (1. - share));
                        }
                    }
                    resolve_impacts(
                        &mut pending,
                        &mut bodies,
                        &surfaces,
                        &mut stack,
                        at,
                        &mut impacts,
                    )?;
                    pending.clear();
                    for (k, b) in bodies.iter_mut().enumerate() {
                        crate::system::check_canceled()?;
                        let mut resolve = |b: &mut Body,
                                           active: &mut bool,
                                           hit: Option<(V, f64)>,
                                           collider: Option<usize>|
                         -> R<()> {
                            let Some((n, depth, entering)) = contact_onset(active, hit, iteration)
                            else {
                                return Ok(());
                            };
                            corrected = true;
                            contacts += usize::from(entering && frame >= start);
                            b.pos = b.pos + n * depth;
                            if let Some((speed, impulse)) = b.bounce(n, gravity, dt)
                                && entering
                            {
                                let (label, surface, pos) = if let Some(i) = collider {
                                    let (center, half, name, surface) = &colliders[i];
                                    (
                                        name.as_str(),
                                        *surface,
                                        radius.map_or_else(
                                            || box_focus(b, *center, *half),
                                            |r| b.pos - n * r,
                                        ),
                                    )
                                } else {
                                    ("floor", ground, b.pos - n * b.half.1)
                                };
                                let idx = impacts.rows.len();
                                impacts.emit(at, b, (st(label), surface), pos, speed, impulse)?;
                                if n.1 == 1. {
                                    stack.land(k, speed, (impacts.rows.len() > idx).then_some(idx));
                                }
                            }
                            Ok(())
                        };
                        for (i, (center, half, ..)) in colliders.iter().enumerate() {
                            let hit = static_contact(b, *center, *half, radius);
                            resolve(b, &mut fixed[k * colliders.len() + i], hit, Some(i))?;
                        }
                        if floor_enabled {
                            let depth = floor + b.half.1 - b.pos.1;
                            resolve(
                                b,
                                &mut touching[k],
                                (depth >= 0.).then_some((V::Y, depth)),
                                None,
                            )?;
                        }
                    }
                    if stack.landing {
                        surfaces.settle_stacks(
                            &mut bodies,
                            &mut stack,
                            &mut touching,
                            &fixed,
                            at,
                            &mut impacts,
                        )?;
                    }
                    if !corrected {
                        break;
                    }
                }
                if s == 0 {
                    for (i, b) in bodies.iter_mut().enumerate() {
                        if !b.pos.len().is_finite() {
                            return fail("direct.physics non-finite position");
                        }
                        if frame == end {
                            last_velocity[i] = b.v;
                        }
                        b.track.push(b.pos);
                    }
                }
            }
        }
        let mut events = impacts.rows;
        if sweep.is_some() {
            events.sort_by(|a, b| {
                a["time_s"]
                    .f()
                    .unwrap()
                    .total_cmp(&b["time_s"].f().unwrap())
            });
        }
        Ok(Checkpoint {
            end,
            tracks: bodies
                .iter_mut()
                .map(|b| Arc::new(std::mem::take(&mut b.track)))
                .collect(),
            tail: bodies.iter().map(|b| (b.pos, b.v)).collect(),
            touching,
            fixed,
            contacts,
            peak_step_sq,
            peak_step_at,
            last_velocity,
            unconverged: impacts.unconverged,
            step_start: impacts.step_start,
            events,
        })
    };
    let (bake, hit) =
        cache.get_or_bake((inputs.clone(), end), limit, compute, |(key, _), value| {
            key.len() + 2 * size_of::<usize>() + value.bytes()
        })?;
    let event_bytes: usize = bake
        .events
        .iter()
        .map(|e| impact_bytes(e, &scene.labels))
        .sum();
    if event_bytes > impact_budget {
        return crate::shot::scene::over_budget(
            "direct.physics impacts",
            need.saturating_add(event_bytes),
            scene.mem_limit,
        );
    }
    scene.budget = live_bytes + event_bytes;
    crate::system::cache_event(if hit { "direct_hit" } else { "direct_miss" });
    if let Some(frame) = bake.unconverged {
        crate::system::input_warning(format!(
            "direct.physics: simultaneous contacts at frame {frame} did not converge; increase substeps or separate the bodies"
        ));
    }
    crate::system::check_canceled()?;
    if measure {
        let Checkpoint {
            last_velocity,
            contacts,
            peak_step_sq,
            peak_step_at,
            events,
            ..
        } = &*bake;
        let mut kinetic = Vec::with_capacity(count);
        for (b, v) in bodies.iter().zip(last_velocity) {
            let energy = 0.5 * b.mass * v.dot(*v);
            if !energy.is_finite() {
                return fail("direct.physics non-finite kinetic energy");
            }
            kinetic.push(J::Num(energy));
        }
        let impacts = events
            .iter()
            .filter(|e| e["frame"].u().is_ok_and(|f| f >= start))
            .count();
        let rows = arr(bodies.iter().map(|b| {
            let m = &b.material;
            arr([
                num(b.id),
                if m.name.is_empty() {
                    J::Null
                } else {
                    st(m.name)
                },
                st(b.surface),
                J::Num(m.density),
                J::Num(b.mass),
                J::Num(m.friction),
                J::Num(m.restitution),
            ])
        }));
        scene.physics_facts = obj([
            (
                "method",
                st(if liquid.is_some() {
                    "sphere_particles"
                } else if radius.is_some() {
                    "sphere"
                } else {
                    "aabb"
                }),
            ),
            (
                "limits",
                st(if sweep.is_some() {
                    "linear sphere sweeps against static geometry, discrete body pairs, no rotation"
                } else {
                    "discrete translation only, no rotation or swept contacts, proxy volume"
                }),
            ),
            ("frames", arr([num(start), num(end)])),
            ("substeps", num(steps)),
            ("step_s", J::Num(dt)),
            ("max_step_m", J::Num(peak_step_sq.sqrt())),
            ("gravity", nums(gravity.a())),
            ("floor_enabled", J::Bool(floor_enabled)),
            ("contacts_enabled", J::Bool(contacts_enabled)),
            ("sweep_static", J::Bool(sweep.is_some())),
            ("floor_y", J::Num(floor)),
            ("floor_surface", st(ground)),
            ("colliders", num(colliders.len())),
            ("contacts", num(*contacts)),
            ("impacts", num(impacts)),
            (
                "columns",
                arr([
                    "actor",
                    "material",
                    "surface",
                    "density_kg_m3",
                    "mass_kg",
                    "friction",
                    "restitution",
                ]
                .map(st)),
            ),
            ("bodies", rows),
            (
                "last_velocity_mps",
                arr(last_velocity.iter().map(|v| nums(v.a()))),
            ),
            ("last_kinetic_j", J::Arr(kinetic)),
        ]);
        if let Some(r) = radius {
            scene.physics_facts["radius_m"] = J::Num(r);
        }
        if let Some((frame, id)) = *peak_step_at {
            scene.physics_facts["max_step_frame"] = num(frame);
            scene.physics_facts["max_step_actor"] = num(id);
        }
    }
    for (b, track) in bodies.into_iter().zip(&bake.tracks) {
        let origin = track[0];
        let (lo, hi) = scene.actor_bounds[b.id];
        for pos in track.iter() {
            extend(scene, b.id, lo + (*pos - origin), hi + (*pos - origin));
        }
        let track = track.clone();
        scene.actors[b.id]
            .timeline
            .apply_correction(Arc::new(move |t| {
                let f = (t * fps).clamp(0., end as f64);
                let a = f.floor() as usize;
                let delta = track[a].lerp(track[(a + 1).min(end)], f - a as f64) - origin;
                Tr {
                    t: delta,
                    ..Tr::default()
                }
                .mat()
            }));
    }
    Ok((
        end as f64 / fps,
        Arc::try_unwrap(bake).map_or_else(|b| b.events.clone(), |b| b.events),
    ))
}

#[test]
fn direct_continuation_matches_full_contacts_and_impacts() -> R<()> {
    let model = Arc::new(crate::vfx_physics::builtin_model("rock")?);
    let cache = Cache::new();
    let run = |job: &J, limit: usize, event: &str| -> R<(Vec<[u64; 3]>, Vec<J>, J)> {
        let mut scene = Scene::load(job, None, &|_| Ok(model.clone()), Default::default())?;
        crate::system::begin(false);
        let result = solve_with(job, &mut scene, &[false; 2], 0., &cache, limit);
        let metrics = crate::system::end();
        let (_, rows) = result?;
        assert_eq!(metrics["cache_events"][event], num(1), "{metrics:?}");
        let mut tracks = vec![];
        for a in &scene.actors {
            for i in 0..=job["end_frame"].u()? {
                tracks.push(
                    a.timeline
                        .at(&a.model, i as f64 / scene.fps)
                        .1
                        .1
                        .a()
                        .map(f64::to_bits),
                );
            }
        }
        Ok((tracks, rows, scene.physics_facts))
    };
    let mut job=parse(br#"{"op":"shot","actors":[{"model":"rock.glb","offset":[0,1.1,0]},{"model":"rock.glb","offset":[0.1,1.75,0]}],"fps":24,"passes":[],"width":64,"height":64,"applied":true,"direct":{"physics":{"sphere_radius_m":0.15,"substeps":3,"velocity":[0,-2,0],"floor_y":0}}}"#)?;
    for sweep in [false, true] {
        job["direct"]["physics"]["sweep_static"] = J::Bool(sweep);
        job["end_frame"] = num(9);
        run(&job, 1 << 20, "direct_miss")?;
        job["end_frame"] = num(36);
        let expected = run(&job, 0, "direct_miss")?;
        assert!(!expected.1.is_empty());
        assert_eq!(expected, run(&job, 1 << 20, "direct_resume")?);
        assert_eq!(expected, run(&job, 1 << 20, "direct_hit")?);
        job["physical_material"] = st("glass");
        let changed = run(&job, 1 << 20, "direct_miss")?;
        assert_eq!(changed, run(&job, 0, "direct_miss")?);
        assert_ne!(expected.0, changed.0);
        job["physical_material"] = J::Null;
    }
    Ok(())
}

#[test]
fn direct_tracks_use_the_scene_budget_instead_of_a_frame_cap() -> R<()> {
    let model = Arc::new(crate::vfx_physics::builtin_model("rock")?);
    let job = parse(br#"{"op":"shot","actors":[{"model":"rock.glb"}],"fps":24,"passes":[],"width":64,"height":64,"end_frame":65537,"direct":{"physics":{"contacts":false,"floor":false,"gravity":false,"substeps":1}}}"#)?;
    let mut scene = Scene::load(&job, None, &|_| Ok(model.clone()), Default::default())?;
    let cache = Cache::new();
    let initial = scene.budget;
    solve_with(&job, &mut scene, &[false], 0., &cache, 0)?;
    assert!(scene.budget >= initial + 65538 * size_of::<V>());
    scene.mem_limit = scene.budget;
    assert!(solve_with(&job, &mut scene, &[false], 0., &cache, 0).is_err());
    Ok(())
}
