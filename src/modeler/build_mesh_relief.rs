use super::*;
use crate::{J, fail};
use std::collections::BTreeMap;

// Clip a triangulated alpha field at 50%. Each traversed edge has one shared
// pair of cap vertices. Only the level set receives walls, including counters.
pub(crate) fn extrude_layer(layer: &J, n: usize, time: f64, size: f64, depth: f64) -> R<RawMesh> {
    if n < 16 || !(0.0..=86400.).contains(&time) {
        return fail("extrude2d.layer requires resolution >=16, time_s 0..86400");
    }
    let budget = crate::system::mem_budget_bytes();
    let pixels = n.saturating_mul(n);
    if pixels > budget / 16 {
        return fail("extrude2d.layer raster exceeds working-memory budget");
    }
    let alpha = crate::ui::mograph::alpha_mask(layer, n, time)?;
    let width = n + 2;
    let mut mask = vec![0u8; width * width];
    for y in 0..n {
        let p = (n - y) * width + 1;
        mask[p..p + n].copy_from_slice(&alpha[y * n..(y + 1) * n]);
    }
    drop(alpha);
    let mut mesh = Mb::default();
    let mut ids = BTreeMap::new();
    let point = |i: usize| {
        V(
            ((i % width) as f64 - 0.5) / n as f64 - 0.5,
            ((i / width) as f64 - 0.5) / n as f64 - 0.5,
            0.,
        ) * size
    };
    let z = V(0., 0., 1.);
    let dz = z * (depth * 0.5);
    let mut walls = vec![];
    for y in 0..=n {
        crate::system::check_canceled()?;
        for x in 0..=n {
            let p = y * width + x;
            for tri in [[p, p + 1, p + width + 1], [p, p + width + 1, p + width]] {
                if tri.iter().all(|&i| mask[i] < 128) {
                    continue;
                }
                let mut cap = [(0u32, false); 4];
                let mut count = 0;
                for k in 0..3 {
                    let (a, b) = (tri[k], tri[(k + 1) % 3]);
                    let inside = mask[a] >= 128;
                    let crossed = inside != (mask[b] >= 128);
                    for key in [
                        inside.then_some((a, a)),
                        crossed.then_some((a.min(b), a.max(b))),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let v = *ids.entry(key).or_insert_with(|| {
                            let (a, b) = key;
                            let t = if a == b {
                                0.
                            } else {
                                (127.5 - mask[a] as f64) / (mask[b] as f64 - mask[a] as f64)
                            };
                            let q = point(a).lerp(point(b), t);
                            let uv = [(q.0 / size + 0.5) * 0.49, (q.1 / size + 0.5) * 0.79];
                            let id = mesh.vert(q + dz, z, uv);
                            mesh.vert(q - dz, -z, [0.51 + uv[0], uv[1]]);
                            id
                        });
                        cap[count] = (v, key.0 != key.1);
                        count += 1;
                    }
                }
                for k in 1..count - 1 {
                    let (a, b, c) = (cap[0].0, cap[k].0, cap[k + 1].0);
                    mesh.tri(a, b, c);
                    mesh.tri(c + 1, b + 1, a + 1);
                }
                for k in 0..count {
                    let ((a, edge_a), (b, edge_b)) = (cap[k], cap[(k + 1) % count]);
                    if edge_a && edge_b {
                        walls.push((a, b));
                    }
                }
                // Count only occupied cells and contour walls. Include growth of the
                // position/normal/UV arrays, edge map, scratch normals and triangle indices.
                let vertices = mesh.0.pos.len() + walls.len() * 4;
                let triangles = mesh.0.tris.len() + walls.len() * 2;
                if vertices * 192 + triangles * 24 + mask.len() > budget
                    || vertices > u32::MAX as usize
                    || triangles > u32::MAX as usize / 3
                {
                    return fail("extrude2d.layer mesh exceeds working-memory or index budget");
                }
            }
        }
    }
    if mesh.0.tris.is_empty() {
        return fail("extrude2d.layer has no coverage above half alpha");
    }
    let mut normals = vec![V::default(); mesh.0.pos.len()];
    let mut len = 0.;
    for &(a, b) in &walls {
        let d = mesh.0.pos[b as usize] - mesh.0.pos[a as usize];
        for i in [a, b] {
            normals[i as usize] = normals[i as usize] + d.cross(z).unit();
        }
        len += d.len();
    }
    let mut u = 0.;
    for (a, b) in walls {
        let (a, b) = (a as usize, b as usize);
        let (p, q) = (mesh.0.pos[a], mesh.0.pos[b]);
        let next = u + (q - p).len() / len;
        let i = mesh.vert(p, normals[a], [u, 1.]);
        mesh.vert(p - z * depth, normals[a], [u, 0.81]);
        mesh.vert(q - z * depth, normals[b], [next, 0.81]);
        mesh.vert(q, normals[b], [next, 1.]);
        mesh.tri(i, i + 1, i + 2);
        mesh.tri(i, i + 2, i + 3);
        u = next;
    }
    Ok(mesh.done())
}
