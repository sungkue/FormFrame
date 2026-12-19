#[path = "build_finish.rs"]
pub mod finish;
#[path = "build_mesh.rs"]
pub mod mesh;
#[path = "build_pattern.rs"]
pub mod pattern;
#[path = "build_sdf.rs"]
pub mod sdf;

use super::types::{Dir, RawMesh};
use crate::V;
use std::mem::size_of_val;

pub(super) fn check_grid(width: usize, height: usize) -> Result<(), String> {
    // Position, normal, UV, two triangles per vertex and a copy at export.
    let bytes = 2 * (2 * size_of::<V>() + size_of::<[f32; 2]>() + 2 * size_of::<[u32; 3]>());
    if width.saturating_mul(height)
        > (crate::system::mem_budget_bytes() / bytes).min(u32::MAX as usize / 6)
    {
        return Err("mesh tessellation exceeds the index or working-memory budget".into());
    }
    Ok(())
}

// Include the output plus a live copy during script evaluation or GLB export.
pub(super) fn check_copies(mesh: &RawMesh, count: usize) -> Result<(), String> {
    let bytes = size_of_val(mesh.pos.as_slice())
        + size_of_val(mesh.nrm.as_slice())
        + size_of_val(mesh.uv.as_slice())
        + size_of_val(mesh.tris.as_slice());
    if mesh.is_empty() || count == 0 {
        return Err("array needs a nonempty mesh and a positive count".into());
    }
    if count > u32::MAX as usize / mesh.pos.len()
        || count > u32::MAX as usize / 3 / mesh.tris.len()
        || count > crate::system::mem_budget_bytes() / (bytes * 2 + size_of::<(V, V)>())
    {
        return Err(format!(
            "{count} copies exceed the mesh index or working-memory budget"
        ));
    }
    Ok(())
}

pub(super) fn copies(
    mesh: &RawMesh,
    count: usize,
    transform: impl Fn(usize, &mut [V], &mut [V]),
) -> Result<RawMesh, String> {
    check_copies(mesh, count)?;
    let mut out = RawMesh {
        pos: Vec::with_capacity(mesh.pos.len() * count),
        nrm: Vec::with_capacity(mesh.nrm.len() * count),
        uv: Vec::with_capacity(mesh.uv.len() * count),
        tris: Vec::with_capacity(mesh.tris.len() * count),
    };
    for i in 0..count {
        let base = out.pos.len();
        let n = out.nrm.len();
        out.pos.extend_from_slice(&mesh.pos);
        out.nrm.extend_from_slice(&mesh.nrm);
        transform(i, &mut out.pos[base..], &mut out.nrm[n..]);
        out.uv.extend_from_slice(&mesh.uv);
        out.tris
            .extend(mesh.tris.iter().map(|t| t.map(|k| k + base as u32)));
    }
    Ok(out)
}

pub fn merge_raw_meshes(parts: &[RawMesh]) -> RawMesh {
    let mut out = RawMesh::default();
    for p in parts {
        let base = out.pos.len() as u32;
        out.pos.extend_from_slice(&p.pos);
        out.nrm.extend_from_slice(&p.nrm);
        out.uv.extend_from_slice(&p.uv);
        for &[a, b, c] in &p.tris {
            out.tris.push([base + a, base + b, base + c]);
        }
    }
    out
}

pub fn orient_from_y(p: V, axis: Dir) -> V {
    match axis {
        Dir::Up | Dir::Out => p,
        Dir::Down | Dir::In => V(p.0, -p.1, -p.2),
        Dir::Front => V(p.0, -p.2, p.1),
        Dir::Back => V(p.0, p.2, -p.1),
        Dir::Left => V(p.1, -p.0, p.2),
        Dir::Right => V(-p.1, p.0, p.2),
    }
}
