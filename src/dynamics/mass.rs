use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, World},
};
use std::{collections::BTreeMap, f64::consts::PI};

const BASE_DENSITY_KG_M3: f64 = 1000.0;
/// A segment mass from volume x density is clamped into this range (a kg override is not).
const MASS_RANGE_KG: [f64; 2] = [0.005, 5000.0];
/// heavy_weapon on a rig without a prop segment: a bare hand stands in for the weapon with at
/// least this volume (m^3) and squared gyration radius (m^2), its centre of mass this far (m)
/// down the forearm-to-hand direction.
const BARE_HAND_WEAPON: [f64; 3] = [0.0025, 0.12, 0.45];
const PROP_NAMES: &[&str] = &[
    "sword",
    "blade",
    "weapon",
    "axe",
    "hammer",
    "mace",
    "spear",
    "staff",
    "dagger",
    "katana",
    "greatsword",
    "club",
    "shield",
    "prop",
    "halberd",
    "scythe",
    "lance",
];
const HAND_NAMES: &[&str] = &["hand", "wrist", "grip", "palm"];

/// What a density rule matches on a segment's lowercase node name (substring match).
#[derive(Clone, Copy)]
enum Match {
    /// a rigid prop mesh or a PROP_NAMES name
    Prop,
    /// a HAND_NAMES name on a rig with no prop segment
    BareHand,
    Name(&'static [&'static str]),
}

/// Density multiplier of BASE_DENSITY_KG_M3 per preset: the first matching rule wins, else 1.
const DENSITY_RULES: [(MassPreset, &[(Match, f64)]); 4] = [
    (
        MassPreset::Unarmed,
        &[
            (Match::Prop, 1.2),
            (
                Match::Name(&[
                    "head", "skull", "thigh", "shin", "calf", "leg", "foot", "ankle",
                ]),
                1.05,
            ),
            (
                Match::Name(&["arm", "shoulder", "elbow", "wrist", "hand"]),
                0.95,
            ),
        ],
    ),
    (
        MassPreset::LightBlade,
        &[(Match::Prop, 2.5), (Match::BareHand, 1.8)],
    ),
    (
        MassPreset::HeavyWeapon,
        &[
            (Match::Prop, 7.8),
            (Match::BareHand, 6.0),
            (Match::Name(&["arm", "shoulder", "elbow"]), 1.15),
        ],
    ),
    (
        MassPreset::QuadrupedBeast,
        &[
            (
                Match::Name(&[
                    "head", "skull", "neck", "jaw", "chest", "front", "fore", "withers",
                ]),
                1.35,
            ),
            (Match::Name(&["tail"]), 0.70),
            (
                Match::Name(&["pelvis", "hips", "back", "hind", "rear"]),
                0.95,
            ),
        ],
    ),
];

/// The built-in mass model as data: base density, density rules per preset, name lists and
/// clamps, for discovery to print.
pub(crate) fn density_table() -> J {
    let names = |t: &[&str]| arr(t.iter().map(|s| st(s)));
    let presets = DENSITY_RULES.iter().map(|(preset, rules)| {
        let rows = arr(rules.iter().map(|&(when, k)| {
            let mut row = match when {
                Match::Prop => obj([("when", st("prop"))]),
                Match::BareHand => obj([("when", st("bare_hand"))]),
                Match::Name(t) => obj([("when", st("name_contains")), ("names", names(t))]),
            };
            row["multiplier"] = J::Num(k);
            row
        }));
        (preset.name().to_owned(), rows)
    });
    obj([
        ("base_density_kg_m3", J::Num(BASE_DENSITY_KG_M3)),
        ("default_multiplier", J::Num(1.0)),
        ("rules", J::Obj(presets.collect())),
        ("prop_names", names(PROP_NAMES)),
        ("hand_names", names(HAND_NAMES)),
        ("mass_range_kg", nums(MASS_RANGE_KG)),
        (
            "heavy_weapon_bare_hand",
            obj([
                ("min_volume_m3", J::Num(BARE_HAND_WEAPON[0])),
                ("min_gyration_sq_m2", J::Num(BARE_HAND_WEAPON[1])),
                ("com_offset_m", J::Num(BARE_HAND_WEAPON[2])),
            ]),
        ),
    ])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MassPreset {
    #[default]
    Unarmed,
    LightBlade,
    HeavyWeapon,
    QuadrupedBeast,
}

impl MassPreset {
    pub fn parse(j: &J) -> R<Self> {
        if *j == J::Null {
            return Ok(Self::Unarmed);
        }
        match j.s()? {
            "unarmed" => Ok(Self::Unarmed),
            "light_blade" => Ok(Self::LightBlade),
            "heavy_weapon" => Ok(Self::HeavyWeapon),
            "quadruped_beast" => Ok(Self::QuadrupedBeast),
            other => fail(&format!("unknown mass_preset '{other}'")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Unarmed => "unarmed",
            Self::LightBlade => "light_blade",
            Self::HeavyWeapon => "heavy_weapon",
            Self::QuadrupedBeast => "quadruped_beast",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BoneMass {
    pub node: usize,
    pub volume_m3: f64,
    pub density_kg_m3: f64,
    pub mass_kg: f64,
    pub local_com: V,
    pub inertia_pivot: f64,
    pub gyration_sq: f64,
    pub is_prop: bool,
    pub fallback_used: bool,
}

#[derive(Clone, Debug)]
pub struct MassModel {
    pub preset: MassPreset,
    pub total_mass_kg: f64,
    pub prop_mass_kg: f64,
    pub bones: BTreeMap<usize, BoneMass>,
    pub fallback_mesh_count: usize,
}

fn invertible(m: M) -> bool {
    let [x, y, z] = m.0;
    let det = x.dot(y.cross(z));
    det.is_finite() && det.abs() > 1e-12
}

fn name_has(name: &str, terms: &[&str]) -> bool {
    let n = name.to_ascii_lowercase();
    terms.iter().any(|t| n.contains(t))
}

pub fn is_weapon_or_prop_name(name: &str) -> bool {
    name_has(name, PROP_NAMES)
}

fn is_distal_hand_name(name: &str) -> bool {
    name_has(name, HAND_NAMES)
}

fn bone_density_multiplier(
    preset: MassPreset,
    name: &str,
    is_prop: bool,
    has_any_prop_or_weapon: bool,
) -> f64 {
    let rules = DENSITY_RULES
        .iter()
        .find(|(p, _)| *p == preset)
        .map_or(&[][..], |(_, r)| *r);
    rules
        .iter()
        .find(|(when, _)| match when {
            Match::Prop => is_prop || is_weapon_or_prop_name(name),
            Match::BareHand => !has_any_prop_or_weapon && is_distal_hand_name(name),
            Match::Name(terms) => name_has(name, terms),
        })
        .map_or(1.0, |&(_, k)| k)
}

/// The request's mass model choices: `mass_preset`, `density_overrides` (node -> multiplier of
/// the 1000 kg/m^3 base density) and `mass_overrides_kg` (node -> segment mass in kg, used as is),
/// each value with the request key that named the node (a name or `#index`).
#[derive(Clone, Debug, Default)]
pub struct MassOptions {
    pub preset: MassPreset,
    pub density: BTreeMap<usize, (String, f64)>,
    pub mass_kg: BTreeMap<usize, (String, f64)>,
}

impl MassOptions {
    pub fn read(m: &Model, j: &J) -> R<Self> {
        let by_node = |field: &str| -> R<BTreeMap<usize, (String, f64)>> {
            let mut out = BTreeMap::new();
            if j[field] != J::Null {
                for (name, v) in j[field].obj()? {
                    out.insert(m.id(name)?, (name.clone(), v.f()?));
                }
            }
            Ok(out)
        };
        let (density, mass_kg) = (by_node("density_overrides")?, by_node("mass_overrides_kg")?);
        for (_, (key, v)) in density.iter().filter(|(n, _)| mass_kg.contains_key(n)) {
            crate::system::adjusted(
                &format!("density_overrides.{key}"),
                J::Num(*v),
                J::Null,
                "mass_overrides_kg_set",
            );
        }
        Ok(Self {
            preset: MassPreset::parse(&j["mass_preset"])?,
            density,
            mass_kg,
        })
    }
}

// Validate winding locally and label disconnected shells during the same edge scan.
#[allow(clippy::manual_is_multiple_of, clippy::chunks_exact_to_as_chunks)]
fn closed_shells(triangles: &[[usize; 3]], n: usize) -> Option<Vec<usize>> {
    if triangles.is_empty() || triangles.len() % 2 != 0 || n > 1 << 31 {
        return None;
    }
    let mut edges = Vec::with_capacity(3 * triangles.len());
    for &[a, b, c] in triangles {
        if a == b || b == c || a == c || a.max(b).max(c) >= n {
            return None;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            // Pack both indices and the orientation into one sortable word.
            edges.push((u.min(v) as u64) << 32 | (u.max(v) as u64) << 1 | (u < v) as u64);
        }
    }
    edges.sort_unstable();
    let mut parent: Vec<_> = (0..n).collect();
    fn root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for pair in edges.chunks_exact(2) {
        if pair[0] & 1 != 0 || pair[1] != pair[0] + 1 {
            return None;
        }
        let a = root(&mut parent, (pair[0] >> 32) as usize);
        let v = (pair[0] as u32 >> 1) as usize;
        if parent[v] != a {
            let b = root(&mut parent, v);
            parent[b] = a;
        }
    }
    let first = root(&mut parent, triangles[0][0]);
    let mut single = true;
    for i in 0..n {
        parent[i] = root(&mut parent, i);
        single &= parent[i] == first;
    }
    if single {
        parent.clear();
    }
    Some(parent)
}

// A disconnected solid has independent winding. A cavity, however, must
// keep its winding relative to the enclosing solid, even if both are reversed.
fn shell_signs(verts: &[V], tris: &[[usize; 3]], labels: &[usize]) -> Vec<f64> {
    use crate::mesh_bvh::FlatBvh;
    let mut signs = vec![0.; labels.len()];
    for &[a, b, c] in tris {
        let id = labels[a];
        let p = verts[id];
        signs[id] += (verts[a] - p).dot((verts[b] - p).cross(verts[c] - p));
    }
    // Exclude disjoint shells by their x intervals before building any BVH.
    let mut slots = vec![usize::MAX; labels.len()];
    let mut spans = Vec::new();
    for (&id, p) in labels.iter().zip(verts) {
        if slots[id] == usize::MAX {
            slots[id] = spans.len();
            spans.push((p.0, p.0, id, signs[id]));
        }
        let span = &mut spans[slots[id]];
        span.0 = span.0.min(p.0);
        span.1 = span.1.max(p.0);
    }
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for (i, &(_, max, id, v)) in spans.iter().enumerate() {
        let mut tree = None;
        for &(min_b, max_b, j, w) in &spans[i + 1..] {
            if min_b > max {
                break;
            }
            if max_b > max || w == 0. || v.abs() <= signs[j].abs() {
                continue;
            }
            let bvh = tree.get_or_insert_with(|| {
                let faces: Vec<_> = tris
                    .iter()
                    .enumerate()
                    .filter_map(|(t, tri)| (labels[tri[0]] == id).then_some(t as u32))
                    .collect();
                FlatBvh::build_subset(verts, tris, &faces)
            });
            if bvh.contains_point(verts[j], verts, tris) {
                signs[j] = v;
            }
        }
    }
    for (_, _, id, _) in spans {
        signs[id] = signs[id].signum();
    }
    signs
}

#[derive(Default)]
struct Accum {
    volume: f64,
    weighted_com: V,
    com_weight: f64,
    pts: Vec<(V, f64)>,
    is_prop: bool,
    fallback_used: bool,
}

fn capsule_volume_from_points(pts: &[(V, f64)], axis_hint: V, min_radius: f64) -> (f64, V, f64) {
    let mut w_sum = 0.0;
    let mut mean = V::default();
    for &(p, w) in pts {
        mean = mean + p * w;
        w_sum += w;
    }
    if w_sum <= 1e-12 {
        let r = min_radius.max(0.01);
        let vol = (4.0 / 3.0) * PI * r.powi(3);
        return (vol, V::default(), 0.4 * r * r);
    }
    mean = mean * (1.0 / w_sum);

    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut var_total = 0.0;
    for &(p, w) in pts {
        let d = p - mean;
        var_total += w * d.dot(d);
        for k in 0..3 {
            lo[k] = lo[k].min(p.a()[k]);
            hi[k] = hi[k].max(p.a()[k]);
        }
    }
    let ext = [
        (hi[0] - lo[0]).max(min_radius * 2.0),
        (hi[1] - lo[1]).max(min_radius * 2.0),
        (hi[2] - lo[2]).max(min_radius * 2.0),
    ];
    let axis = if axis_hint.len() > 1e-6 {
        axis_hint.unit()
    } else if ext[0] >= ext[1] && ext[0] >= ext[2] {
        V(1.0, 0.0, 0.0)
    } else if ext[1] >= ext[2] {
        V(0.0, 1.0, 0.0)
    } else {
        V(0.0, 0.0, 1.0)
    };

    let (mut t_min, mut t_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut perp_sq_sum = 0.0;
    for &(p, w) in pts {
        let d = p - mean;
        let along = d.dot(axis);
        t_min = t_min.min(along);
        t_max = t_max.max(along);
        let perp = d - axis * along;
        perp_sq_sum += w * perp.dot(perp);
    }
    let length = (t_max - t_min).max(min_radius * 2.0);
    let r_rms = (perp_sq_sum / w_sum).sqrt().max(min_radius);
    let cyl_h = (length - 2.0 * r_rms).max(0.0);
    let cap_vol = PI * r_rms * r_rms * cyl_h + (4.0 / 3.0) * PI * r_rms.powi(3);
    let aabb_vol = ext[0] * ext[1] * ext[2];
    let vol = if aabb_vol > 1e-9 {
        cap_vol.min(0.85 * aabb_vol).max(1e-7)
    } else {
        cap_vol.max(1e-7)
    };
    let gyration_sq = (var_total / w_sum).max((3.0 * r_rms * r_rms + length * length) / 12.0);
    (vol, mean, gyration_sq)
}

pub fn estimate(m: &Model, rest: &World, opts: &MassOptions) -> MassModel {
    let preset = opts.preset;
    let n_nodes = m.names.len();
    let mut children = vec![Vec::new(); n_nodes];
    for (i, parent) in m.parent.iter().enumerate().take(n_nodes) {
        if let Some(p) = *parent {
            children[p].push(i);
        }
    }

    let mut accums: BTreeMap<usize, Accum> = BTreeMap::new();
    let mut fallback_mesh_count = 0usize;

    for mesh in &m.meshes {
        if mesh.verts.is_empty() {
            continue;
        }
        let skinned = !mesh.binds.is_empty();
        let verts: Vec<V> = if skinned {
            mesh.skin(rest)
        } else {
            mesh.verts.iter().map(|&v| rest[mesh.node].pt(v)).collect()
        };

        let is_rigid_prop = !skinned
            && (m.parent[mesh.node].is_some() || is_weapon_or_prop_name(&m.names[mesh.node]));
        let mut closed_handled = false;

        if let Some(labels) = closed_shells(&mesh.triangles, verts.len()) {
            let signs = if labels.is_empty() {
                Vec::new()
            } else {
                shell_signs(&verts, &mesh.triangles, &labels)
            };
            let winding = |a: usize| {
                if labels.is_empty() {
                    1.
                } else {
                    signs[labels[a]]
                }
            };
            let mut centroid = V::default();
            for &p in &verts {
                centroid = centroid + p;
            }
            centroid = centroid * (1.0 / verts.len().max(1) as f64);

            // Integrate volume and first moment in the same local frame.
            // Exterior tetrahedra must cancel before normalizing the winding.
            let mut moment = V::default();
            let mut total_signed = 0.0;
            for &[a, b, c] in &mesh.triangles {
                let va = verts[a] - centroid;
                let vb = verts[b] - centroid;
                let vc = verts[c] - centroid;
                let volume = winding(a) * va.dot(vb.cross(vc)) / 6.0;
                total_signed += volume;
                moment = moment + (va + vb + vc) * (volume * 0.25);
            }
            let sign = if total_signed >= 0.0 { 1.0 } else { -1.0 };
            if total_signed.abs() > 1e-8 && total_signed.is_finite() {
                let weighted = centroid * total_signed.abs() + moment * sign;
                closed_handled = true;
                if skinned {
                    let mut bone_vols: BTreeMap<usize, f64> = BTreeMap::new();
                    let mut bone_coms: BTreeMap<usize, V> = BTreeMap::new();
                    let mut bone_w_vol: BTreeMap<usize, f64> = BTreeMap::new();
                    for &[a, b, c] in &mesh.triangles {
                        // Keep per-bone tetrahedra local to the shell. A common
                        // origin between solids biases unsigned patch weights.
                        let origin = if labels.is_empty() {
                            centroid
                        } else {
                            verts[labels[a]]
                        };
                        let va = verts[a] - origin;
                        let vb = verts[b] - origin;
                        let vc = verts[c] - origin;
                        let tet_v = sign * winding(a) * va.dot(vb.cross(vc)) / 6.0;
                        let tet_c = (verts[a] + verts[b] + verts[c] + origin) * 0.25;
                        let mut tri_weights: BTreeMap<usize, f64> = BTreeMap::new();
                        let mut w_tot = 0.0;
                        for idx in [a, b, c] {
                            for &(j, w) in mesh.weights.get(idx).into_iter().flatten() {
                                if let Some(&(bone, _)) = mesh.binds.get(j)
                                    && w > 0.0
                                {
                                    *tri_weights.entry(bone).or_default() += w;
                                    w_tot += w;
                                }
                            }
                        }
                        if w_tot > 1e-12 {
                            for (bone, w) in tri_weights {
                                let frac = w / w_tot;
                                let contrib = tet_v * frac;
                                *bone_vols.entry(bone).or_default() += contrib;
                                let abs_c = contrib.abs();
                                *bone_w_vol.entry(bone).or_default() += abs_c;
                                let e = bone_coms.entry(bone).or_default();
                                *e = *e + tet_c * abs_c;
                            }
                        } else {
                            let bone = mesh.node;
                            *bone_vols.entry(bone).or_default() += tet_v;
                            let abs_c = tet_v.abs();
                            *bone_w_vol.entry(bone).or_default() += abs_c;
                            let e = bone_coms.entry(bone).or_default();
                            *e = *e + tet_c * abs_c;
                        }
                    }
                    // A single bone owns a closed surface. Individual patches
                    // of a multi-bone skin still need nonnegative local weights.
                    let single = bone_vols.len() == 1;
                    for (bone, vol) in bone_vols {
                        let pos_vol = vol.abs().max(1e-7);
                        let entry = accums.entry(bone).or_default();
                        entry.volume += pos_vol;
                        let cw = bone_w_vol.get(&bone).copied().unwrap_or(0.0);
                        if single {
                            entry.weighted_com = entry.weighted_com + weighted;
                            entry.com_weight += total_signed.abs();
                        } else if cw > 1e-12 {
                            entry.weighted_com = entry.weighted_com + bone_coms[&bone];
                            entry.com_weight += cw;
                        }
                    }
                    for (vi, &p) in verts.iter().enumerate() {
                        let ws = mesh.weights.get(vi).map(Vec::as_slice).unwrap_or(&[]);
                        if ws.is_empty() {
                            accums.entry(mesh.node).or_default().pts.push((p, 1.0));
                        } else {
                            for &(j, w) in ws {
                                if let Some(&(bone, _)) = mesh.binds.get(j)
                                    && w > 0.0
                                {
                                    accums.entry(bone).or_default().pts.push((p, w));
                                }
                            }
                        }
                    }
                } else {
                    let entry = accums.entry(mesh.node).or_default();
                    entry.volume += total_signed.abs();
                    entry.weighted_com = entry.weighted_com + weighted;
                    entry.com_weight += total_signed.abs();
                    entry.is_prop |= is_rigid_prop;
                    for &p in &verts {
                        entry.pts.push((p, 1.0));
                    }
                }
            }
        }

        if !closed_handled {
            fallback_mesh_count += 1;
            let mut fallback_pts: BTreeMap<usize, Vec<(V, f64)>> = BTreeMap::new();
            for (vi, &p) in verts.iter().enumerate() {
                if skinned {
                    let ws = mesh.weights.get(vi).map(Vec::as_slice).unwrap_or(&[]);
                    if ws.is_empty() {
                        fallback_pts.entry(mesh.node).or_default().push((p, 1.0));
                    } else {
                        for &(j, w) in ws {
                            if let Some(&(bone, _)) = mesh.binds.get(j)
                                && w > 0.05
                            {
                                fallback_pts.entry(bone).or_default().push((p, w));
                            }
                        }
                    }
                } else {
                    fallback_pts.entry(mesh.node).or_default().push((p, 1.0));
                }
            }
            for (bone, pts) in fallback_pts {
                let axis_hint = children
                    .get(bone)
                    .and_then(|cs| cs.first())
                    .map(|&c| rest[c].1 - rest[bone].1)
                    .unwrap_or(V::Y);
                let min_r = if is_rigid_prop || is_weapon_or_prop_name(&m.names[bone]) {
                    0.015
                } else {
                    0.01
                };
                let (vol, mean, _) = capsule_volume_from_points(&pts, axis_hint, min_r);
                let entry = accums.entry(bone).or_default();
                entry.volume += vol;
                entry.weighted_com = entry.weighted_com + mean * vol;
                entry.com_weight += vol;
                entry.is_prop |= is_rigid_prop;
                entry.fallback_used = true;
                entry.pts.extend(pts);
            }
        }
    }

    // Skeleton-only fallback when no mesh vertices contributed volume (or bones without mesh)
    if accums.is_empty() {
        for &i in &m.order {
            if let Some(p) = m.parent[i] {
                let len = (rest[i].1 - rest[p].1).len();
                if len > 1e-4 {
                    let r = (0.08 * len).clamp(0.015, 0.12);
                    let cyl_h = (len - 2.0 * r).max(0.0);
                    let vol = PI * r * r * cyl_h + (4.0 / 3.0) * PI * r.powi(3);
                    let mid = (rest[p].1 + rest[i].1) * 0.5;
                    let is_leaf = children[i].is_empty();
                    let p_share = if is_leaf { 0.7 } else { 1.0 };
                    let e = accums.entry(p).or_default();
                    e.volume += vol * p_share;
                    e.weighted_com = e.weighted_com + mid * (vol * p_share);
                    e.com_weight += vol * p_share;
                    e.fallback_used = true;
                    e.pts.push((rest[p].1, 0.5));
                    e.pts.push((rest[i].1, 0.5));
                    if is_leaf {
                        let l_share = 0.3;
                        let le = accums.entry(i).or_default();
                        le.volume += vol * l_share;
                        le.weighted_com = le.weighted_com + rest[i].1 * (vol * l_share);
                        le.com_weight += vol * l_share;
                        le.fallback_used = true;
                        le.pts.push((mid, 0.5));
                        le.pts.push((rest[i].1, 0.5));
                    }
                }
            }
        }
    }

    let has_any_prop = accums
        .iter()
        .any(|(&id, a)| a.is_prop || is_weapon_or_prop_name(&m.names[id]));

    let mut bones = BTreeMap::new();
    let mut total_mass_kg = 0.0;
    let mut prop_mass_kg = 0.0;

    for (node, acc) in accums {
        let name = &m.names[node];
        let is_prop = acc.is_prop || is_weapon_or_prop_name(name);
        let mut vol = acc.volume.max(1e-6);
        let mult = opts
            .density
            .get(&node)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| bone_density_multiplier(preset, name, is_prop, has_any_prop));
        let density = mult * BASE_DENSITY_KG_M3;

        // If preset is HeavyWeapon and node is a distal hand without an attached weapon mesh,
        // synthesize a realistic heavy blade/hammer moment arm so bare-rig tests remain accurate.
        let mut world_com = if acc.com_weight > 1e-12 {
            acc.weighted_com * (1.0 / acc.com_weight)
        } else {
            rest[node].1
        };
        let (_, _, mut gyration_sq) = capsule_volume_from_points(
            &acc.pts,
            children
                .get(node)
                .and_then(|cs| cs.first())
                .map(|&c| rest[c].1 - rest[node].1)
                .unwrap_or(V::Y),
            0.015,
        );
        if preset == MassPreset::HeavyWeapon
            && (is_prop || (!has_any_prop && is_distal_hand_name(name)))
        {
            vol = vol.max(BARE_HAND_WEAPON[0]);
            gyration_sq = gyration_sq.max(BARE_HAND_WEAPON[1]);
            if !has_any_prop
                && is_distal_hand_name(name)
                && let Some(p) = m.parent[node]
            {
                let limb = (rest[node].1 - rest[p].1).unit();
                world_com = rest[node].1 + limb * BARE_HAND_WEAPON[2];
            }
        }

        let (mass_kg, density) = match opts.mass_kg.get(&node) {
            Some(&(_, kg)) => (kg, kg / vol),
            None => (
                (vol * density).clamp(MASS_RANGE_KG[0], MASS_RANGE_KG[1]),
                density,
            ),
        };
        let local_com = if invertible(rest[node]) {
            rest[node].inv_dir(world_com - rest[node].1)
        } else {
            V::default()
        };
        let inertia_pivot = mass_kg * (gyration_sq + local_com.dot(local_com));
        total_mass_kg += mass_kg;
        if is_prop {
            prop_mass_kg += mass_kg;
        }
        bones.insert(
            node,
            BoneMass {
                node,
                volume_m3: vol,
                density_kg_m3: density,
                mass_kg,
                local_com,
                inertia_pivot,
                gyration_sq,
                is_prop,
                fallback_used: acc.fallback_used,
            },
        );
    }
    for (field, by_node) in [
        ("density_overrides", &opts.density),
        ("mass_overrides_kg", &opts.mass_kg),
    ] {
        for (_, (key, v)) in by_node.iter().filter(|(n, _)| !bones.contains_key(n)) {
            crate::system::adjusted(
                &format!("{field}.{key}"),
                J::Num(*v),
                J::Null,
                "no_mass_segment",
            );
        }
    }

    MassModel {
        preset,
        total_mass_kg,
        prop_mass_kg,
        bones,
        fallback_mesh_count,
    }
}

impl MassModel {
    /// Mass-weighted centre of mass of the pose `w`; with no mass segments, the mean position of
    /// the `fallback` nodes.
    pub fn com(&self, w: &World, fallback: &[usize]) -> V {
        if self.bones.is_empty() {
            let sum = fallback.iter().fold(V::default(), |s, &b| s + w[b].1);
            return sum * (1.0 / fallback.len().max(1) as f64);
        }
        let sum = self.bones.iter().fold(V::default(), |s, (&b, bm)| {
            s + w[b].pt(bm.local_com) * bm.mass_kg
        });
        sum * (1.0 / self.total_mass_kg.max(1e-6))
    }

    /// `heaviest_bones`: the 6 heaviest segments; with `detail`, also `segments`: every segment
    /// in node order.
    pub fn summary_json(&self, m: &Model, detail: bool) -> J {
        let row = |b: &BoneMass| {
            obj([
                ("bone", st(&m.names[b.node])),
                ("mass_kg", J::Num(b.mass_kg)),
                ("volume_m3", J::Num(b.volume_m3)),
                ("density_kg_m3", J::Num(b.density_kg_m3)),
                ("inertia_kg_m2", J::Num(b.inertia_pivot)),
                ("is_prop", J::Bool(b.is_prop)),
                ("fallback_used", J::Bool(b.fallback_used)),
            ])
        };
        let mut sorted: Vec<_> = self.bones.values().collect();
        sorted.sort_by(|a, b| b.mass_kg.total_cmp(&a.mass_kg).then(a.node.cmp(&b.node)));
        sorted.truncate(6);
        let mut out = obj([
            ("preset", st(self.preset.name())),
            ("total_mass_kg", J::Num(self.total_mass_kg)),
            ("prop_mass_kg", J::Num(self.prop_mass_kg)),
            ("bone_count", num(self.bones.len())),
            ("fallback_meshes", num(self.fallback_mesh_count)),
            ("heaviest_bones", arr(sorted.into_iter().map(&row))),
        ]);
        if detail {
            out["segments"] = arr(self.bones.values().map(row));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mesh, Model};

    fn cube_model(size: f64, open: bool, prop_node: bool) -> Model {
        let h = size * 0.5;
        let verts = vec![
            V(-h, -h, -h),
            V(h, -h, -h),
            V(h, h, -h),
            V(-h, h, -h),
            V(-h, -h, h),
            V(h, -h, h),
            V(h, h, h),
            V(-h, h, h),
        ];
        let mut tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ];
        if open {
            tris.pop();
        }
        let (names, parent, order, rest, node, binds, weights) = if prop_node {
            (
                vec!["hand.R".into(), "great_sword".into()],
                vec![None, Some(0)],
                vec![0, 1],
                vec![
                    Tr::default(),
                    Tr {
                        t: V(0.5, 0., 0.),
                        ..Tr::default()
                    },
                ],
                1,
                vec![],
                vec![],
            )
        } else {
            (
                vec!["hips".into()],
                vec![None],
                vec![0],
                vec![Tr::default()],
                0,
                vec![(
                    0,
                    M([V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)], V::default()),
                )],
                vec![vec![(0, 1.0)]; 8],
            )
        };
        Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names,
            parent,
            order,
            rest,
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node,
                verts,
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: tris,
                weights,
                binds,
            }],
        }
    }

    fn preset(preset: MassPreset) -> MassOptions {
        MassOptions {
            preset,
            ..MassOptions::default()
        }
    }

    #[test]
    fn closed_cube_volume_is_exact() {
        let m = cube_model(1.0, false, false);
        let rest = m.world(&m.rest);
        let mm = estimate(&m, &rest, &MassOptions::default());
        let b = &mm.bones[&0];
        assert!((b.volume_m3 - 1.0).abs() < 1e-6, "vol={}", b.volume_m3);
        assert_eq!(mm.fallback_mesh_count, 0);
        assert!((mm.total_mass_kg - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn closed_shells_use_signed_first_moments_in_both_windings() {
        for prop in [false, true] {
            let mut m = cube_model(1., false, prop);
            let mesh = &mut m.meshes[0];
            for p in &mut mesh.verts {
                *p = *p + V(0.5, 0.5, 0.5);
            }
            for i in 0..8 {
                mesh.verts.push(mesh.verts[i] * 2. + V(3., 0., 0.));
            }
            for i in 0..12 {
                mesh.triangles.push(mesh.triangles[i].map(|k| k + 8));
            }
            if !prop {
                mesh.weights.extend_from_within(..);
            }
            let node = mesh.node;
            let rest = m.world(&m.rest);
            for turn in 0..4 {
                let mm = estimate(&m, &rest, &MassOptions::default());
                let b = &mm.bones[&node];
                assert!((b.volume_m3 - 9.).abs() < 1e-9);
                assert!((b.local_com - V(32.5, 8.5, 8.5) * (1. / 9.)).len() < 1e-9);
                for tri in &mut m.meshes[0].triangles[if turn % 2 == 0 { 0 } else { 12 }..] {
                    tri.swap(0, 1);
                }
            }
            m.meshes[0].triangles[0].swap(0, 1);
            assert_eq!(
                estimate(&m, &rest, &MassOptions::default()).fallback_mesh_count,
                1
            );
        }
    }

    #[test]
    fn opposite_inner_shell_remains_a_cavity() {
        let mut m = cube_model(2., false, false);
        let mesh = &mut m.meshes[0];
        for i in 0..8 {
            mesh.verts.push(mesh.verts[i] * 0.5 + V(0.25, 0., 0.));
        }
        for i in 0..12 {
            let [a, b, c] = mesh.triangles[i];
            mesh.triangles.push([8 + b, 8 + a, 8 + c]);
        }
        mesh.weights.extend_from_within(..);
        let mm = estimate(&m, &m.world(&m.rest), &MassOptions::default());
        let b = &mm.bones[&0];
        assert!((b.volume_m3 - 7.).abs() < 1e-9);
        assert!((b.local_com.0 + 0.25 / 7.).abs() < 1e-9);
    }

    #[test]
    fn open_mesh_uses_capsule_fallback() {
        let m = cube_model(0.4, true, false);
        let rest = m.world(&m.rest);
        let mm = estimate(&m, &rest, &MassOptions::default());
        assert_eq!(mm.fallback_mesh_count, 1);
        assert!(mm.bones[&0].fallback_used);
        assert!(mm.bones[&0].volume_m3 > 0.01 && mm.bones[&0].volume_m3 < 0.07);
    }

    #[test]
    fn rigid_prop_and_presets_scale_mass_deterministically() {
        let m = cube_model(0.2, false, true);
        let rest = m.world(&m.rest);
        let unarmed = estimate(&m, &rest, &preset(MassPreset::Unarmed));
        let light = estimate(&m, &rest, &preset(MassPreset::LightBlade));
        let heavy = estimate(&m, &rest, &preset(MassPreset::HeavyWeapon));
        assert!(unarmed.prop_mass_kg > 0.0);
        assert!(light.prop_mass_kg > unarmed.prop_mass_kg * 1.9);
        assert!(heavy.prop_mass_kg > light.prop_mass_kg * 2.5);
        let custom = estimate(
            &m,
            &rest,
            &MassOptions {
                density: BTreeMap::from([(1usize, ("prop".to_owned(), 10.0))]),
                ..MassOptions::default()
            },
        );
        assert!(custom.prop_mass_kg > heavy.prop_mass_kg);
        // a kg override is the segment mass as given, past the volume clamp
        let kg = estimate(
            &m,
            &rest,
            &MassOptions {
                mass_kg: BTreeMap::from([(1usize, ("prop".to_owned(), 9000.0))]),
                ..MassOptions::default()
            },
        );
        assert_eq!(kg.bones[&1].mass_kg, 9000.0);
        assert_eq!(kg.prop_mass_kg, 9000.0);
    }

    #[test]
    fn density_table_lists_every_preset() {
        let t = density_table();
        for p in ["unarmed", "light_blade", "heavy_weapon", "quadruped_beast"] {
            assert!(!t["rules"][p].items().unwrap().is_empty(), "{p}");
        }
        assert_eq!(
            t["rules"]["heavy_weapon"].items().unwrap()[0]["multiplier"],
            J::Num(7.8)
        );
    }
}
