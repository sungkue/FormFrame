//! Shared, meter-scaled GLB materials. Embedded resources keep exported jobs offline.
use super::types::{RawMesh, ResolvedMaterial};
use crate::{J, R, fail, json::*};
use std::collections::BTreeMap;
type Trio = [&'static [u8]; 3];
struct Set {
    meters: [f32; 2],
    rough: f64,
    images: Trio,
}
macro_rules! images {
    ($role:literal,$level:literal) => {
        [
            include_bytes!(concat!("surfaces/", $role, "_albedo_", $level, ".jpg")),
            include_bytes!(concat!("surfaces/", $role, "_normal_", $level, ".jpg")),
            include_bytes!(concat!("surfaces/", $role, "_mr_", $level, ".jpg")),
        ]
    };
}
// Patch UVs run from the base to the tip. Keep them independent of world size.
fn leaf_map(m: &ResolvedMaterial) -> Option<&'static str> {
    if role(m) != "foliage" {
        return None;
    }
    if m.name.starts_with("grass_leaf_") || m.name.starts_with("leaf_pine_") {
        Some("blade")
    } else if m.name.starts_with("leaf_broadleaf_") || m.name.starts_with("leaf_shrub_") {
        Some("lamina")
    } else {
        None
    }
}
fn library(role: &str, small: bool) -> Option<Set> {
    macro_rules! asset {
        ($id:literal,$w:expr,$h:expr,$rough:expr) => {
            Set {
                meters: [$w, $h],
                rough: $rough,
                images: if small {
                    images!($id, "2")
                } else {
                    images!($id, "1")
                },
            }
        };
    }
    macro_rules! leaf {
        ($id:literal) => {
            Set {
                meters: [1.; 2],
                rough: 0.68,
                images: [
                    include_bytes!(concat!("surfaces/", $id, "_albedo.jpg")),
                    include_bytes!(concat!("surfaces/", $id, "_normal.jpg")),
                    include_bytes!(concat!("surfaces/", $id, "_mr.jpg")),
                ],
            }
        };
    }
    Some(match role {
        "blade" => leaf!("blade"),
        "lamina" => leaf!("lamina"),
        "timber" => asset!("timber", 2., 2., 0.73),
        "rock" => asset!("rock", 1.39, 1.39, 0.80),
        "bark" => asset!("bark", 1., 2., 0.85),
        "tile" => asset!("tile", 3., 3., 0.52),
        "metal" => asset!("metal", 2., 2., 0.63),
        "concrete" => asset!("concrete", 2.16, 2.16, 0.83),
        "plaster" => asset!("plaster", 1., 1., 0.84),
        _ => return None,
    })
}
pub(super) fn valid(role: &str) -> bool {
    !matches!(role, "blade" | "lamina") && library(role, false).is_some()
        || matches!(role, "glass" | "interior_window" | "foliage")
}
fn role(m: &ResolvedMaterial) -> &str {
    m.look.strip_prefix("formframe:").unwrap_or("")
}
/// Planar box UVs from each triangle's dominant face axis. Vertices shared by
/// triangles on different charts are duplicated (position and smooth normal kept),
/// so every triangle samples one consistent projection. Winding is untouched.
pub(super) fn project(mesh: &mut RawMesh, mut local: Option<Vec<crate::V>>) {
    let has_nrm = mesh.nrm.len() == mesh.pos.len();
    // chart = axis * 2 + negative; u8::MAX marks a vertex no triangle has claimed yet.
    let mut chart = vec![u8::MAX; mesh.pos.len()];
    let mut split: BTreeMap<(u32, u8), u32> = BTreeMap::new();
    for t in 0..mesh.tris.len() {
        let [a, b, c] = mesh.tris[t].map(|i| local.as_ref().unwrap_or(&mesh.pos)[i as usize]);
        // At a collapsed pole roundoff can flip the dominant axis after a translation.
        let ab = b - a;
        let ac = c - a;
        let area = ab.cross(ac);
        let max_edge2 = ab.dot(ab).max(ac.dot(ac));
        let n = if area.dot(area) <= (max_edge2 * 16. * f64::EPSILON).powi(2) {
            [0., 1., 0.]
        } else {
            area.a()
        };
        let [x, y, z] = n.map(f64::abs);
        let axis = if y >= x.max(z) {
            1
        } else if x >= z {
            0
        } else {
            2
        };
        let k = axis as u8 * 2 + (n[axis] < 0.) as u8;
        for corner in 0..3 {
            let i = mesh.tris[t][corner];
            let owner = &mut chart[i as usize];
            if *owner == u8::MAX {
                *owner = k;
            }
            if *owner == k {
                continue;
            }
            let j = *split.entry((i, k)).or_insert_with(|| {
                mesh.pos.push(mesh.pos[i as usize]);
                if has_nrm {
                    mesh.nrm.push(mesh.nrm[i as usize]);
                }
                if let Some(coords) = &mut local {
                    coords.push(coords[i as usize]);
                }
                chart.push(k);
                (mesh.pos.len() - 1) as u32
            });
            mesh.tris[t][corner] = j;
        }
    }
    mesh.uv = local
        .as_ref()
        .unwrap_or(&mesh.pos)
        .iter()
        .zip(&chart)
        .map(|(p, &k)| {
            let [x, y, z] = p.a().map(|v| v as f32);
            let s = if k & 1 == 1 { -1. } else { 1. };
            match k / 2 {
                0 => [-z * s, -y],
                1 => [x, z * s],
                _ => [x * s, -y],
            }
        })
        .collect();
}
pub(super) fn place(mesh: &mut RawMesh, m: &ResolvedMaterial, scale: f64, seed: u32) {
    let Some(set) = library(role(m), false) else {
        return;
    };
    // Bark relief is already sculpted under these UVs: any extra offset or scale slides the photo off it.
    let (scale, seed) = if role(m) == "bark" {
        (1., 0)
    } else {
        (scale, seed)
    };
    let hash = seed.wrapping_mul(2654435761);
    let phase = [(hash & 65535) as f32 / 65536., (hash >> 16) as f32 / 65536.];
    // Timber and bark UVs are authored along the grain and carry their own seeds.
    let pieces = if matches!(role(m), "timber" | "bark") {
        vec![[0.; 2]; mesh.pos.len()]
    } else {
        piece_phases(mesh)
    };
    for (uv, piece) in mesh.uv.iter_mut().zip(pieces) {
        for i in 0..2 {
            uv[i] = uv[i] * scale as f32 / set.meters[i] + phase[i] + piece[i];
        }
    }
}
/// One texture offset per connected piece, so copies of a part show different areas of the scan.
/// A pure UV offset keeps the scale and moves albedo, normal and MR together.
// shortcut: one surface larger than the scan still repeats, needs stochastic sampling in the shader.
fn piece_phases(mesh: &RawMesh) -> Vec<[f32; 2]> {
    fn find(root: &mut [u32], mut i: u32) -> u32 {
        while root[i as usize] != i {
            root[i as usize] = root[root[i as usize] as usize];
            i = root[i as usize];
        }
        i
    }
    fn join(root: &mut [u32], a: u32, b: u32) {
        let (a, b) = (find(root, a), find(root, b));
        root[a.max(b) as usize] = a.min(b);
    }
    let mut root: Vec<u32> = (0..mesh.pos.len() as u32).collect();
    // Chart and hard-edge splits duplicate positions: weld them so a piece never gains a new seam.
    let mut welded = std::collections::HashMap::new();
    for (i, p) in mesh.pos.iter().enumerate() {
        let key = p.a().map(|v| (v * 1e5).round() as i64);
        let first = *welded.entry(key).or_insert(i as u32);
        join(&mut root, first, i as u32);
    }
    for &[a, b, c] in &mesh.tris {
        join(&mut root, a, b);
        join(&mut root, a, c);
    }
    let mut low = vec![[f64::INFINITY; 3]; root.len()];
    for (i, p) in mesh.pos.iter().enumerate() {
        let r = find(&mut root, i as u32) as usize;
        for (l, v) in low[r].iter_mut().zip(p.a()) {
            *l = l.min(v);
        }
    }
    (0..root.len() as u32)
        .map(|i| {
            // Seeded by the piece's minimum corner in millimeters: stable across rebuilds.
            let h = low[find(&mut root, i) as usize]
                .iter()
                .fold(0x811c9dc5u32, |h, v| {
                    (h ^ (v * 1e3).round() as i64 as u32).wrapping_mul(16777619)
                });
            let h = (h ^ h >> 15).wrapping_mul(2654435761);
            let h = h ^ h >> 16;
            [(h & 65535) as f32 / 65536., (h >> 16) as f32 / 65536.]
        })
        .collect()
}
pub(super) fn attach(
    doc: &mut J,
    bin: &mut Vec<u8>,
    scene: &super::script::ScriptScene,
    indices: &BTreeMap<&str, usize>,
    job: &J,
    write: bool,
) -> R<(Vec<bool>, J)> {
    let mode = if job["photo_materials"] == J::Null {
        "auto"
    } else {
        job["photo_materials"].s()?
    };
    if !matches!(mode, "off" | "auto" | "compact" | "full") {
        return fail("photo_materials: expected off, auto, compact, full");
    }
    let mut tiled = vec![false; indices.len()];
    let roles: std::collections::BTreeSet<_> = indices
        .keys()
        .map(|k| {
            let m = &scene.materials[*k];
            leaf_map(m).unwrap_or_else(|| role(m))
        })
        .filter(|r| library(r, false).is_some())
        .collect();
    // Three RGBA8 images per set, including 1/3 mip overhead. Cedar is 1:2.
    let leaves = roles
        .iter()
        .filter(|&&r| matches!(r, "blade" | "lamina"))
        .count();
    let full: usize = roles
        .iter()
        .map(|r| match *r {
            "bark" => 32,
            "blade" | "lamina" => 0,
            _ => 16,
        })
        .sum();
    let budget = job["photo_budget_mb"].opt_u(crate::system::mem_budget_bytes() / (16 << 20))?;
    let small = mode == "compact" || mode == "auto" && full + leaves > budget;
    let cost = leaves + if small { full / 4 } else { full };
    let enabled = mode != "off" && cost <= budget;
    let mut cache: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for (&name, &idx) in indices {
        let m = &scene.materials[name];
        let r = leaf_map(m).unwrap_or_else(|| role(m));
        if role(m) == "foliage" {
            tiled[idx] = true;
        }
        let Some(set) = library(r, small) else {
            continue;
        };
        if !enabled {
            continue;
        }
        tiled[idx] = true;
        if !write {
            continue;
        }
        let ids = if let Some(ids) = cache.get(r) {
            *ids
        } else {
            let mut ids = [0; 3];
            for (i, bytes) in set.images.into_iter().enumerate() {
                let off = crate::buffers::append(bin, bytes)?;
                let view = doc["bufferViews"].push(obj([
                    ("buffer", num(0)),
                    ("byteOffset", num(off)),
                    ("byteLength", num(bytes.len())),
                ]))?;
                let src = doc["images"].push(obj([
                    ("bufferView", num(view)),
                    ("mimeType", st("image/jpeg")),
                    ("name", st(&format!("{r}_{i}"))),
                ]))?;
                ids[i] = doc["textures"].push(obj([("source", num(src))]))?;
            }
            cache.insert(r, ids);
            ids
        };
        let J::Arr(mats) = &mut doc["materials"] else {
            return fail("missing GLB materials");
        };
        let mat = &mut mats[idx];
        let pbr = &mut mat["pbrMetallicRoughness"];
        pbr["baseColorTexture"] = obj([("index", num(ids[0]))]);
        pbr["metallicRoughnessTexture"] = obj([("index", num(ids[2]))]);
        let [a, b, c, d] = m.linear_rgba;
        let [a, b, c] = tint([a, b, c]);
        pbr["baseColorFactor"] = nums([a, b, c, d]);
        pbr["roughnessFactor"] = J::Num((m.roughness / set.rough).clamp(0., 1.));
        if r != "metal" {
            pbr["metallicFactor"] = J::Num(0.);
        }
        if matches!(r, "timber" | "bark" | "rock") {
            mat["occlusionTexture"] = obj([("index", num(ids[2])), ("strength", J::Num(0.65))]);
        }
        mat["normalTexture"] = obj([
            ("index", num(ids[1])),
            (
                "scale",
                J::Num(if r == "metal" {
                    0.16
                } else if r == "timber" {
                    1.5
                } else if r == "plaster" {
                    0.44
                } else {
                    0.83
                }),
            ),
        ]);
    }
    let report = obj([
        ("roles", arr(roles.iter().map(|r| st(r)))),
        (
            "fallback_roles",
            arr(roles.iter().filter(|_| !enabled).map(|r| st(r))),
        ),
        (
            "maps_per_role",
            arr([
                "baseColorTexture",
                "normalTexture",
                "metallicRoughnessTexture",
            ]
            .map(st)),
        ),
        (
            "mode",
            st(if !enabled || roles.is_empty() {
                "off"
            } else if small {
                "compact"
            } else {
                "full"
            }),
        ),
        ("estimated_mip_mib", num(if enabled { cost } else { 0 })),
        (
            "image_count",
            num(if enabled { roles.len() * 3 } else { 0 }),
        ),
        ("budget_mib", num(budget)),
        (
            "reason",
            st(if roles.is_empty() {
                "no supported roles"
            } else if mode == "off" {
                "disabled"
            } else if !enabled {
                "budget exceeded: fallback to base materials"
            } else if small && mode == "auto" {
                "downscaled to budget"
            } else {
                "shared embedded PBR maps"
            }),
        ),
    ]);
    Ok((tiled, report))
}
/// Colour factor over a photo texture of mean 0.43. A factor cannot exceed 1, so a brighter colour
/// is dimmed as a whole: clipping each channel alone would turn cream and pink into the same grey.
fn tint(linear: [f64; 3]) -> [f64; 3] {
    let peak = linear.iter().fold(0.43, |m, v| v.max(m));
    linear.map(|v| (v / peak).clamp(0.01, 1.))
}

#[test]
fn bright_tints_keep_their_hue() {
    assert_eq!(tint([1.; 3]), [1.; 3]);
    assert_eq!(tint([0.215, 0.043, 0.]), [0.5, 0.043 / 0.43, 0.01]);
    let [r, g, b] = tint([0.578, 0.352, 0.117]);
    assert!(r == 1. && (g - 0.352 / 0.578).abs() < 1e-9 && (b - 0.117 / 0.578).abs() < 1e-9);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::V;
    fn sphere(c: V) -> RawMesh {
        let (rings, segs) = (12u32, 24u32);
        let mut m = RawMesh::default();
        for r in 0..=rings {
            for s in 0..=segs {
                let (th, ph) = (
                    r as f64 / rings as f64 * std::f64::consts::PI,
                    // Phase offset keeps faces off exact 45° axis ties, so rounding cannot flip charts.
                    0.123 + s as f64 / segs as f64 * std::f64::consts::TAU,
                );
                let n = V(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin());
                m.pos.push(V(c.0 + n.0, c.1 + n.1, c.2 + n.2));
                m.nrm.push(n);
            }
        }
        for r in 0..rings {
            for s in 0..segs {
                let a = r * (segs + 1) + s;
                let b = a + segs + 1;
                m.tris.push([a, b, a + 1]);
                m.tris.push([a + 1, b, b + 1]);
            }
        }
        m
    }
    fn area(t: [u32; 3], m: &RawMesh) -> (f64, f64) {
        let [a, b, c] = t.map(|i| m.pos[i as usize]);
        let n = (b - a).cross(c - a).a();
        let [p, q, r] = t.map(|i| m.uv[i as usize].map(f64::from));
        let uv = (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
        (
            (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.,
            uv.abs() / 2.,
        )
    }
    #[test]
    fn curved_surface_has_one_axis_per_triangle() {
        let src = sphere(V(0., 0., 0.));
        let mut m = src.clone();
        project(&mut m, None);
        assert_eq!(m.tris.len(), src.tris.len());
        assert!(
            m.pos.len() > src.pos.len(),
            "seams must split shared vertices"
        );
        assert_eq!((m.nrm.len(), m.uv.len()), (m.pos.len(), m.pos.len()));
        for (t, o) in m.tris.iter().zip(&src.tris) {
            for k in 0..3 {
                let (i, j) = (t[k] as usize, o[k] as usize);
                assert_eq!(m.pos[i].a(), src.pos[j].a());
                assert_eq!(m.nrm[i].a(), src.nrm[j].a(), "smooth normal kept");
            }
            // Dominant-axis projection keeps between 1/sqrt(3) and 1 of the area;
            // mixed per-vertex axes would shear or collapse triangles.
            let (a3, a2) = area(*t, &m);
            if a3 > 1e-9 {
                let r = a2 / a3;
                assert!((0.57..=1.0001).contains(&r), "uv/area ratio {r}");
            }
        }
    }
    #[test]
    fn translation_only_offsets_uv() {
        let (mut a, mut b) = (sphere(V(0., 0., 0.)), sphere(V(3.7, -1.2, 5.1)));
        project(&mut a, None);
        project(&mut b, None);
        assert_eq!((a.tris.clone(), a.pos.len()), (b.tris.clone(), b.pos.len()));
        for t in &a.tris {
            let d = |m: &RawMesh, k: usize| {
                let (p, q) = (m.uv[t[0] as usize], m.uv[t[k] as usize]);
                [q[0] - p[0], q[1] - p[1]]
            };
            for k in 1..3 {
                let (x, y) = (d(&a, k), d(&b, k));
                assert!((x[0] - y[0]).abs() < 1e-4 && (x[1] - y[1]).abs() < 1e-4);
            }
        }
    }
    #[test]
    fn copies_show_different_scan_areas_at_the_same_scale() {
        let uvs = |role: &str, meters: f32| {
            let mat = format!(r##"mat("m",color="#808080",role="{role}")"##);
            let src = format!("a = box(1,1,1) | {mat}\nb = box(1,1,1) | move(3,0,0) | {mat}\n");
            let mut scene = super::super::script::eval_script(&src).unwrap();
            assert_eq!(scene.parts.len(), 2);
            let mut out = vec![];
            for p in &mut scene.parts {
                let before = p.mesh.uv.clone();
                place(&mut p.mesh, &scene.materials[&p.mat], 1., 0);
                // Every vertex of a piece moves by one offset, so scale and continuity hold.
                let shift = |i: usize| [0, 1].map(|k| p.mesh.uv[i][k] - before[i][k] / meters);
                let first = shift(0);
                for i in 0..before.len() {
                    let s = shift(i);
                    assert!((0..2).all(|k| (s[k] - first[k]).abs() < 1e-5), "{role}");
                }
                out.push(first);
            }
            out
        };
        let concrete = uvs("concrete", 2.16);
        assert!((0..2).any(|k| (concrete[0][k] - concrete[1][k]).abs() > 1e-3));
        assert_eq!(concrete, uvs("concrete", 2.16));
        // Authored grain UVs are only scaled.
        assert!(uvs("timber", 2.).iter().flatten().all(|s| s.abs() < 1e-5));
    }
    #[test]
    fn cube_corners_split_per_face() {
        let mut m = RawMesh::default();
        for i in 0..8 {
            m.pos
                .push(V((i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2 & 1) as f64));
        }
        m.nrm = m
            .pos
            .iter()
            .map(|p| V(p.0 - 0.5, p.1 - 0.5, p.2 - 0.5))
            .collect();
        m.tris = vec![
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6], // z-, z+
            [0, 1, 4],
            [1, 5, 4],
            [2, 6, 3],
            [3, 6, 7], // y-, y+
            [0, 4, 2],
            [2, 4, 6],
            [1, 3, 5],
            [3, 7, 5], // x-, x+
        ];
        project(&mut m, None);
        assert_eq!(m.pos.len(), 24);
        for t in &m.tris {
            let (a3, a2) = area(*t, &m);
            assert!(
                (a3 - a2).abs() < 1e-6,
                "axis-aligned face maps isometrically"
            );
        }
    }
}
