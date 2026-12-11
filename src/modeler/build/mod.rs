pub mod finish;
pub mod mesh;
pub mod pattern;
pub mod sdf;

use super::types::{Dir, RawMesh};
use crate::V;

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
