use crate::{
    R,
    autorig::skeleton::BoneDef,
    fail,
    json::*,
    math::*,
    surface::{Surface, closest_offset},
};
use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingMode {
    Geodesic,
    Euclidean,
}

impl BindingMode {
    pub fn parse(j: &J) -> R<Self> {
        if *j == J::Null {
            return Ok(Self::Geodesic);
        }
        match j.s()? {
            "geodesic" => Ok(Self::Geodesic),
            "euclidean" => Ok(Self::Euclidean),
            other => fail(&format!("unknown binding mode '{other}'")),
        }
    }
}

pub struct VoxelGrid {
    pub origin: V,
    pub cell: f64,
    pub dims: [usize; 3],
    pub solid: Vec<bool>,
    pub passable: Vec<u32>,
    pub surface_voxels: usize,
    pub solid_voxels: usize,
}

impl VoxelGrid {
    fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }

    fn center(&self, x: usize, y: usize, z: usize) -> V {
        self.origin + V(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * self.cell
    }

    fn nearest_solid(&self, p: V) -> Option<usize> {
        self.nearest(p, true)
    }

    fn nearest(&self, p: V, global_fallback: bool) -> Option<usize> {
        let [nx, ny, nz] = self.dims;
        let gx = ((p.0 - self.origin.0) / self.cell).floor() as isize;
        let gy = ((p.1 - self.origin.1) / self.cell).floor() as isize;
        let gz = ((p.2 - self.origin.2) / self.cell).floor() as isize;
        let mut best = None;
        let mut best_d2 = f64::INFINITY;
        for rad in [1isize, 3] {
            for dz in -rad..=rad {
                for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        let (x, y, z) = (
                            gx.saturating_add(dx),
                            gy.saturating_add(dy),
                            gz.saturating_add(dz),
                        );
                        if x >= 0
                            && (x as usize) < nx
                            && y >= 0
                            && (y as usize) < ny
                            && z >= 0
                            && (z as usize) < nz
                        {
                            let id = self.idx(x as usize, y as usize, z as usize);
                            if self.solid[id] {
                                let d = self.center(x as usize, y as usize, z as usize) - p;
                                let d2 = d.dot(d);
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best = Some(id);
                                }
                            }
                        }
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        if !global_fallback {
            return None;
        }
        // Global deterministic fallback over all solid voxels
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let id = self.idx(x, y, z);
                    if self.solid[id] {
                        let d = self.center(x, y, z) - p;
                        let d2 = d.dot(d);
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best = Some(id);
                        }
                    }
                }
            }
        }
        best
    }
}

pub fn point_segment_dist(p: V, a: V, b: V) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    if l2 < 1e-14 {
        return (p - a).len();
    }
    let t = ((p - a).dot(d) / l2).clamp(0.0, 1.0);
    (p - (a + d * t)).len()
}

/// `fields` is the number of bone distance fields the grid will carry (one f64 per cell each),
/// the memory that bounds `voxel_res`.
pub fn voxelize_meshes(
    verts_world: &[Vec<V>],
    tris: &[&[[usize; 3]]],
    voxel_res: usize,
    fields: usize,
) -> R<VoxelGrid> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut all_tris = Vec::new();
    for (mv, mt) in verts_world.iter().zip(tris.iter()) {
        for &p in mv {
            for k in 0..3 {
                lo[k] = lo[k].min(p.a()[k]);
                hi[k] = hi[k].max(p.a()[k]);
            }
        }
        for &[a, b, c] in *mt {
            all_tris.push([mv[a], mv[b], mv[c]]);
        }
    }
    if all_tris.is_empty() {
        return fail("geodesic voxel binding requires triangle geometry");
    }
    let ext = [
        (hi[0] - lo[0]).max(1e-4),
        (hi[1] - lo[1]).max(1e-4),
        (hi[2] - lo[2]).max(1e-4),
    ];
    let max_ext = ext[0].max(ext[1]).max(ext[2]);
    let cell = max_ext / (voxel_res as f64);

    let pad = 2usize;
    let cap = voxel_res.saturating_add(6).max(8);
    let dims = [
        ((ext[0] / cell).ceil() as usize)
            .saturating_add(2 * pad)
            .clamp(8, cap),
        ((ext[1] / cell).ceil() as usize)
            .saturating_add(2 * pad)
            .clamp(8, cap),
        ((ext[2] / cell).ceil() as usize)
            .saturating_add(2 * pad)
            .clamp(8, cap),
    ];
    let cells = dims.iter().map(|&d| d as f64).product::<f64>();
    let need = fields.max(1) as f64 * cells * 8.0;
    let budget = crate::system::mem_budget_bytes() as f64;
    if need > budget {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "voxel_res {voxel_res}: {fields} bone fields x {cells:.0} cells x 8 B = {:.0} MB, over the {:.0} MB working-memory budget; lower voxel_res or raise --mem-mb",
            mb(need),
            mb(budget)
        ));
    }
    let origin = V(
        lo[0] - pad as f64 * cell,
        lo[1] - pad as f64 * cell,
        lo[2] - pad as f64 * cell,
    );
    let total = dims[0] * dims[1] * dims[2];

    // 1. Exact union-aware BVH interior check (never bridges narrow air gaps, handles overlapping sub-meshes)
    let bvh = Surface::build(all_tris.clone());
    let mut interior_slices = Vec::with_capacity(dims[2]);
    let fill_slice = |z: usize| -> Vec<bool> {
        let mut row = vec![false; dims[0] * dims[1]];
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let c = origin + V(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * cell;
                if bvh.contains_union(c) {
                    row[x + dims[0] * y] = true;
                }
            }
        }
        row
    };
    if cfg!(test) {
        for z in 0..dims[2] {
            interior_slices.push(fill_slice(z));
        }
    } else {
        crate::parallel::ordered(
            dims[2],
            dims[0] * dims[1] * 8,
            |z| Ok(fill_slice(z)),
            |_, row| {
                interior_slices.push(row);
                Ok(())
            },
        )?;
    }

    let mut solid = vec![false; total];
    for (z, slice) in interior_slices.into_iter().enumerate() {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                solid[x + dims[0] * (y + dims[1] * z)] = slice[x + dims[0] * y];
            }
        }
    }

    let interior_voxels = solid.iter().filter(|&&b| b).count();
    let (surface_voxels, passable) = if interior_voxels == 0 {
        // Fallback for open/sheet meshes with zero enclosed volume: shell + vertex cells
        let shell_r = 0.45 * cell;
        for &tri in &all_tris {
            let mut tlo = [f64::INFINITY; 3];
            let mut thi = [f64::NEG_INFINITY; 3];
            for p in tri {
                for k in 0..3 {
                    tlo[k] = tlo[k].min(p.a()[k]);
                    thi[k] = thi[k].max(p.a()[k]);
                }
            }
            let min_c = [
                (((tlo[0] - shell_r - origin.0) / cell).floor() as isize).max(0) as usize,
                (((tlo[1] - shell_r - origin.1) / cell).floor() as isize).max(0) as usize,
                (((tlo[2] - shell_r - origin.2) / cell).floor() as isize).max(0) as usize,
            ];
            let max_c = [
                ((((thi[0] + shell_r - origin.0) / cell).ceil() as isize) + 1)
                    .clamp(0, dims[0] as isize - 1) as usize,
                ((((thi[1] + shell_r - origin.1) / cell).ceil() as isize) + 1)
                    .clamp(0, dims[1] as isize - 1) as usize,
                ((((thi[2] + shell_r - origin.2) / cell).ceil() as isize) + 1)
                    .clamp(0, dims[2] as isize - 1) as usize,
            ];
            for z in min_c[2]..=max_c[2] {
                for y in min_c[1]..=max_c[1] {
                    for x in min_c[0]..=max_c[0] {
                        let c = origin + V(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * cell;
                        if closest_offset(c, tri).len() <= shell_r {
                            solid[x + dims[0] * (y + dims[1] * z)] = true;
                        }
                    }
                }
            }
        }
        for mv in verts_world {
            for &v in mv {
                let x = (((v.0 - origin.0) / cell).floor() as isize).clamp(0, dims[0] as isize - 1)
                    as usize;
                let y = (((v.1 - origin.1) / cell).floor() as isize).clamp(0, dims[1] as isize - 1)
                    as usize;
                let z = (((v.2 - origin.2) / cell).floor() as isize).clamp(0, dims[2] as isize - 1)
                    as usize;
                solid[x + dims[0] * (y + dims[1] * z)] = true;
            }
        }
        let cnt = solid.iter().filter(|&&b| b).count();
        let all_dir = (1u32 << 26) - 1;
        let pass = solid.iter().map(|&s| if s { all_dir } else { 0 }).collect();
        (cnt, pass)
    } else {
        // Thin-fin preservation: only add vertex cell if zero interior voxels exist in its 3x3x3 neighborhood
        let mut fin_cells = Vec::new();
        for mv in verts_world {
            for &v in mv {
                let gx =
                    (((v.0 - origin.0) / cell).floor() as isize).clamp(0, dims[0] as isize - 1);
                let gy =
                    (((v.1 - origin.1) / cell).floor() as isize).clamp(0, dims[1] as isize - 1);
                let gz =
                    (((v.2 - origin.2) / cell).floor() as isize).clamp(0, dims[2] as isize - 1);
                let mut near_interior = false;
                'nb: for dz in -1isize..=1 {
                    let z = gz + dz;
                    if z < 0 || z >= dims[2] as isize {
                        continue;
                    }
                    for dy in -1isize..=1 {
                        let y = gy + dy;
                        if y < 0 || y >= dims[1] as isize {
                            continue;
                        }
                        for dx in -1isize..=1 {
                            let x = gx + dx;
                            if x < 0 || x >= dims[0] as isize {
                                continue;
                            }
                            if solid[x as usize + dims[0] * (y as usize + dims[1] * z as usize)] {
                                near_interior = true;
                                break 'nb;
                            }
                        }
                    }
                }
                if !near_interior {
                    fin_cells.push(gx as usize + dims[0] * (gy as usize + dims[1] * gz as usize));
                }
            }
        }
        for id in fin_cells {
            solid[id] = true;
        }

        // Count boundary surface voxels
        let mut bnd_cnt = 0usize;
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let u = x + dims[0] * (y + dims[1] * z);
                    if !solid[u] {
                        continue;
                    }
                    let is_bnd = x == 0
                        || x + 1 == dims[0]
                        || y == 0
                        || y + 1 == dims[1]
                        || z == 0
                        || z + 1 == dims[2]
                        || !solid[u - 1]
                        || !solid[u + 1]
                        || !solid[u - dims[0]]
                        || !solid[u + dims[0]]
                        || !solid[u - dims[0] * dims[1]]
                        || !solid[u + dims[0] * dims[1]];
                    if is_bnd {
                        bnd_cnt += 1;
                    }
                }
            }
        }

        // Build 26-neighbor passability mask blocking air gaps narrower than a voxel step
        let all_dir = (1u32 << 26) - 1;
        let pass_slice = |z: usize| -> Vec<u32> {
            let mut row = vec![0u32; dims[0] * dims[1]];
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let u = x + dims[0] * (y + dims[1] * z);
                    if !solid[u] {
                        continue;
                    }
                    let mut all_nb_solid = x > 0
                        && x + 1 < dims[0]
                        && y > 0
                        && y + 1 < dims[1]
                        && z > 0
                        && z + 1 < dims[2];
                    if all_nb_solid {
                        'chk: for dz in -1isize..=1 {
                            for dy in -1isize..=1 {
                                for dx in -1isize..=1 {
                                    if dx == 0 && dy == 0 && dz == 0 {
                                        continue;
                                    }
                                    let v = (x as isize + dx) as usize
                                        + dims[0]
                                            * ((y as isize + dy) as usize
                                                + dims[1] * (z as isize + dz) as usize);
                                    if !solid[v] {
                                        all_nb_solid = false;
                                        break 'chk;
                                    }
                                }
                            }
                        }
                    }
                    if all_nb_solid {
                        row[x + dims[0] * y] = all_dir;
                        continue;
                    }
                    let c_u = origin + V(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * cell;
                    let u_int = bvh.contains_union(c_u);
                    let mut mask = 0u32;
                    let mut bit = 0u32;
                    for dz in -1isize..=1 {
                        let nz = z as isize + dz;
                        for dy in -1isize..=1 {
                            let ny = y as isize + dy;
                            for dx in -1isize..=1 {
                                let nx = x as isize + dx;
                                if dx == 0 && dy == 0 && dz == 0 {
                                    continue;
                                }
                                if nx >= 0
                                    && (nx as usize) < dims[0]
                                    && ny >= 0
                                    && (ny as usize) < dims[1]
                                    && nz >= 0
                                    && (nz as usize) < dims[2]
                                {
                                    let v = nx as usize
                                        + dims[0] * (ny as usize + dims[1] * nz as usize);
                                    if solid[v] {
                                        let c_v = origin
                                            + V(nx as f64 + 0.5, ny as f64 + 0.5, nz as f64 + 0.5)
                                                * cell;
                                        let ok = if u_int {
                                            bvh.contains_union((c_u + c_v) * 0.5)
                                        } else {
                                            !bvh.contains_union(c_v)
                                        };
                                        if ok {
                                            mask |= 1u32 << bit;
                                        }
                                    }
                                }
                                bit += 1;
                            }
                        }
                    }
                    row[x + dims[0] * y] = mask;
                }
            }
            row
        };
        let mut pass_slices = Vec::with_capacity(dims[2]);
        if cfg!(test) {
            for z in 0..dims[2] {
                pass_slices.push(pass_slice(z));
            }
        } else {
            crate::parallel::ordered(
                dims[2],
                dims[0] * dims[1] * 8,
                |z| Ok(pass_slice(z)),
                |_, row| {
                    pass_slices.push(row);
                    Ok(())
                },
            )?;
        }
        let mut pass = vec![0u32; total];
        for (z, slice) in pass_slices.into_iter().enumerate() {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    pass[x + dims[0] * (y + dims[1] * z)] = slice[x + dims[0] * y];
                }
            }
        }
        (bnd_cnt, pass)
    };

    let solid_voxels = solid.iter().filter(|&&b| b).count();

    Ok(VoxelGrid {
        origin,
        cell,
        dims,
        solid,
        passable,
        surface_voxels,
        solid_voxels,
    })
}

fn bone_geodesic_field(grid: &VoxelGrid, bone: &BoneDef) -> Vec<f64> {
    let total = grid.dims[0] * grid.dims[1] * grid.dims[2];
    let mut dist = vec![f64::INFINITY; total];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();

    // Clip the seed interval to the grid, including the 1.5-cell tolerance.
    // A custom bone extending far outside the model must not drive the loop count.
    let dir = bone.tail - bone.head;
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    for (i, d) in dir.a().into_iter().enumerate() {
        if d != 0. {
            let low = grid.origin.a()[i] - bone.head.a()[i];
            let a = (low - 1.5 * grid.cell) / d;
            let b = (low + (grid.dims[i] as f64 + 1.5) * grid.cell) / d;
            start = start.max(a.min(b));
            end = end.min(a.max(b));
        }
    }
    let steps = ((dir.len() * (end - start) / grid.cell).ceil() as usize)
        .clamp(16, grid.dims.iter().sum::<usize>() + 9);
    let mut seeded = false;
    for k in 0..=steps {
        if start > end {
            break;
        }
        let p = bone
            .head
            .lerp(bone.tail, start + (end - start) * (k as f64 / steps as f64));
        if let Some(vx) = grid.nearest(p, false) {
            let [nx, ny, _] = grid.dims;
            let x = vx % nx;
            let y = (vx / nx) % ny;
            let z = vx / (nx * ny);
            let vc = grid.center(x, y, z);
            if (vc - p).len() <= 1.5 * grid.cell {
                let d = point_segment_dist(vc, bone.head, bone.tail);
                if d < dist[vx] {
                    dist[vx] = d;
                    heap.push(Reverse((d.to_bits(), vx)));
                }
                seeded = true;
            }
        }
    }
    if !seeded {
        let mid = bone.head.lerp(bone.tail, 0.5);
        if let Some(vx) = grid.nearest_solid(mid) {
            let [nx, ny, _] = grid.dims;
            let vc = grid.center(vx % nx, (vx / nx) % ny, vx / (nx * ny));
            let d = point_segment_dist(vc, bone.head, bone.tail);
            dist[vx] = d;
            heap.push(Reverse((d.to_bits(), vx)));
        }
    }

    let [nx, ny, nz] = grid.dims;
    let step_costs = [
        0.0,
        grid.cell,
        grid.cell * 2.0f64.sqrt(),
        grid.cell * 3.0f64.sqrt(),
    ];

    while let Some(Reverse((bits, u))) = heap.pop() {
        let d_u = f64::from_bits(bits);
        if d_u > dist[u] {
            continue;
        }
        let pass_u = grid.passable[u];
        let ux = (u % nx) as isize;
        let uy = ((u / nx) % ny) as isize;
        let uz = (u / (nx * ny)) as isize;
        let mut bit = 0u32;
        for dz in -1isize..=1 {
            let z = uz + dz;
            for dy in -1isize..=1 {
                let y = uy + dy;
                for dx in -1isize..=1 {
                    let x = ux + dx;
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let dir_bit = bit;
                    bit += 1;
                    if (pass_u & (1u32 << dir_bit)) == 0
                        || x < 0
                        || x as usize >= nx
                        || y < 0
                        || y as usize >= ny
                        || z < 0
                        || z as usize >= nz
                    {
                        continue;
                    }
                    let v = grid.idx(x as usize, y as usize, z as usize);
                    if !grid.solid[v] {
                        continue;
                    }
                    let manhattan = dx.unsigned_abs() + dy.unsigned_abs() + dz.unsigned_abs();
                    let nd = d_u + step_costs[manhattan];
                    if nd < dist[v] {
                        dist[v] = nd;
                        heap.push(Reverse((nd.to_bits(), v)));
                    }
                }
            }
        }
    }
    dist
}

pub type VertexBoneWeights = Vec<(usize, f64)>;

// Keep raw weights immutable. Each job edits its own copy before writing the skin.
type Binding = (Option<[usize; 2]>, Vec<Vec<VertexBoneWeights>>);

pub(super) fn cached_binding(
    bones: &[BoneDef],
    verts: &[Vec<V>],
    tris: &[&[[usize; 3]]],
    mode: BindingMode,
    resolution: usize,
    falloff: f64,
    editing: bool,
) -> R<Arc<Binding>> {
    use crate::{bake_cache::BakeCache, system};
    // Include the admission parameters so a cache hit cannot bypass the working
    // memory check on large voxel grids. Keep primitive boundaries in the key.
    type GridKey = (Arc<Vec<u64>>, usize, usize, usize);
    type BoneKey = ([u64; 3], [u64; 3], bool, Option<usize>);
    type WeightKey = (GridKey, Vec<BoneKey>, BindingMode, u64, bool);
    static GRIDS: BakeCache<GridKey, VoxelGrid> = BakeCache::new();
    static WEIGHTS: BakeCache<WeightKey, Binding> = BakeCache::new();
    let limit = system::cache_budget().shared;
    if editing {
        // Editable candidates and the immutable cache copy can coexist.
        let count = verts.iter().map(Vec::len).sum::<usize>();
        crate::dynamics::check_track_size(
            "rig weight candidates",
            count as f64,
            2 * (size_of::<VertexBoneWeights>() + bones.len() * size_of::<(usize, f64)>()),
            "reduce the mesh or skeleton",
        )?;
    }
    let mut geometry = Vec::new();
    if limit != 0 {
        geometry.reserve_exact(
            verts
                .iter()
                .zip(tris)
                .map(|(vs, ts)| 2 + 3 * (vs.len() + ts.len()))
                .sum(),
        );
        for (vs, ts) in verts.iter().zip(tris) {
            geometry.extend([vs.len() as u64, ts.len() as u64]);
            geometry.extend(vs.iter().flat_map(|v| v.a().map(f64::to_bits)));
            geometry.extend(ts.iter().flatten().map(|&i| i as u64));
        }
    }
    let fields = bones.iter().filter(|b| !b.is_twist).count();
    let res = if mode == BindingMode::Geodesic {
        resolution
    } else {
        0
    };
    let grid_key = (Arc::new(geometry), res, fields, system::mem_budget_bytes());
    let segments = bones
        .iter()
        .map(|b| {
            (
                b.head.a().map(f64::to_bits),
                b.tail.a().map(f64::to_bits),
                b.is_twist,
                b.twist_source,
            )
        })
        .collect();
    let grid_bytes = |k: &GridKey| {
        k.0.capacity() * size_of::<u64>() + size_of::<Vec<u64>>() + 2 * size_of::<usize>()
    };
    let (result, hit) = WEIGHTS.get_or_bake(
        (grid_key.clone(), segments, mode, falloff.to_bits(), editing),
        limit,
        || {
            let grid = if mode == BindingMode::Geodesic {
                let (g, hit) = GRIDS.get_or_bake(
                    grid_key,
                    limit,
                    || voxelize_meshes(verts, tris, resolution, fields),
                    |key, g| {
                        grid_bytes(key)
                            + g.solid.capacity()
                            + g.passable.capacity() * size_of::<u32>()
                    },
                )?;
                system::cache_event(if hit { "rig_grid_hit" } else { "rig_grid_miss" });
                Some(g)
            } else {
                None
            };
            let weights =
                bind_weights(grid.as_deref(), bones, verts, tris, mode, falloff, editing)?;
            Ok((grid.map(|g| [g.surface_voxels, g.solid_voxels]), weights))
        },
        |(key, segments, ..), (_, weights)| {
            grid_bytes(key)
                + segments.capacity() * size_of::<BoneKey>()
                + weights.capacity() * size_of::<Vec<VertexBoneWeights>>()
                + weights
                    .iter()
                    .map(|mesh| {
                        mesh.capacity() * size_of::<VertexBoneWeights>()
                            + mesh
                                .iter()
                                .map(|v| v.capacity() * size_of::<(usize, f64)>())
                                .sum::<usize>()
                    })
                    .sum::<usize>()
        },
    )?;
    system::cache_event(if hit {
        "rig_weights_hit"
    } else {
        "rig_weights_miss"
    });
    Ok(result)
}

pub fn bind_weights(
    grid: Option<&VoxelGrid>,
    bones: &[BoneDef],
    verts_world: &[Vec<V>],
    tris_per_mesh: &[&[[usize; 3]]],
    mode: BindingMode,
    falloff_power: f64,
    editing: bool,
) -> R<Vec<Vec<VertexBoneWeights>>> {
    let primary_indices: Vec<usize> = bones
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.is_twist)
        .map(|(i, _)| i)
        .collect();
    if primary_indices.is_empty() {
        return fail("no primary deforming bones");
    }

    let (eps, max_ext) = match grid {
        Some(g) => (
            0.25 * g.cell,
            (g.dims[0].max(g.dims[1]).max(g.dims[2]) as f64) * g.cell,
        ),
        None => (0.02, 2.0),
    };

    let fields: Vec<Vec<f64>> = if mode == BindingMode::Geodesic {
        let g = grid.ok_or("geodesic binding requires a voxel grid")?;
        let mut out = Vec::with_capacity(primary_indices.len());
        if cfg!(test) {
            for &bi in &primary_indices {
                out.push(bone_geodesic_field(g, &bones[bi]));
            }
        } else {
            crate::parallel::ordered(
                primary_indices.len(),
                g.solid.len() * 16,
                |k| Ok(bone_geodesic_field(g, &bones[primary_indices[k]])),
                |_, f| {
                    out.push(f);
                    Ok(())
                },
            )?;
        }
        out
    } else {
        vec![]
    };

    // Twist lookup: source_bone_idx -> twist_bone_idx
    let twist_children: Vec<(usize, usize)> = bones
        .iter()
        .enumerate()
        .filter_map(|(tw_i, b)| b.is_twist.then_some((b.twist_source?, tw_i)))
        .collect();

    // Area-weighted vertex normals so narrow air gaps look slightly inward into the owning limb
    let mesh_normals: Vec<Vec<V>> = verts_world
        .iter()
        .zip(tris_per_mesh.iter())
        .map(|(mv, mt)| {
            let mut acc = vec![V::default(); mv.len()];
            for &[a, b, c] in *mt {
                let n = (mv[b] - mv[a]).cross(mv[c] - mv[a]);
                acc[a] = acc[a] + n;
                acc[b] = acc[b] + n;
                acc[c] = acc[c] + n;
            }
            for a in &mut acc {
                if a.dot(*a) > 1e-24 {
                    *a = a.unit();
                } else {
                    *a = V::default();
                }
            }
            acc
        })
        .collect();

    let mut per_mesh = Vec::with_capacity(verts_world.len());
    for (mi, mv) in verts_world.iter().enumerate() {
        let mut vert_weights = Vec::with_capacity(mv.len());
        let norms = &mesh_normals[mi];
        for (vi, &v) in mv.iter().enumerate() {
            let vox = if mode == BindingMode::Geodesic {
                grid.and_then(|g| {
                    let n = norms[vi];
                    let probe = if n.dot(n) > 0.5 {
                        v - n * (0.25 * g.cell)
                    } else {
                        v
                    };
                    g.nearest_solid(probe).or_else(|| g.nearest_solid(v))
                })
            } else {
                None
            };
            let vox_offset = match (grid, vox) {
                (Some(g), Some(id)) => {
                    let [nx, ny, _] = g.dims;
                    let c = g.center(id % nx, (id / nx) % ny, id / (nx * ny));
                    (v - c).len()
                }
                _ => 0.0,
            };

            let ds: Vec<f64> = primary_indices
                .iter()
                .enumerate()
                .map(|(k, &b_idx)| {
                    let d_euc = point_segment_dist(v, bones[b_idx].head, bones[b_idx].tail);
                    match (mode, vox) {
                        (BindingMode::Geodesic, Some(vx)) => {
                            let dg = fields[k][vx];
                            if dg.is_finite() {
                                dg + vox_offset
                            } else {
                                10.0 * max_ext + d_euc
                            }
                        }
                        _ => d_euc,
                    }
                })
                .collect();
            let mut raw = Vec::with_capacity(primary_indices.len() + twist_children.len());
            for (&b_idx, &d) in primary_indices.iter().zip(&ds) {
                raw.push((b_idx, 1.0 / (d + eps).powf(falloff_power)));
            }
            let s: f64 = raw.iter().map(|x| x.1).sum();
            if !(s > 0.0 && s.is_finite()) {
                // a large power over/underflows f64; the same weights up to one common factor,
                // taken relative to the nearest bone, stay in range
                let near = ds.iter().copied().fold(f64::INFINITY, f64::min) + eps;
                for (x, &d) in raw.iter_mut().zip(&ds) {
                    x.1 = (near / (d + eps)).powf(falloff_power);
                }
            }

            // Split twist source bone weight smoothly onto twist child bone
            for &(src_idx, tw_idx) in &twist_children {
                if let Some(pos) = raw.iter().position(|x| x.0 == src_idx) {
                    let total_w = raw[pos].1;
                    let d = bones[src_idx].tail - bones[src_idx].head;
                    let len2 = d.dot(d);
                    let u = if len2 > 1e-12 {
                        ((v - bones[src_idx].head).dot(d) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let s = crate::timeline::smoothstep(u);
                    raw[pos].1 = total_w * (1.0 - s);
                    raw.push((tw_idx, total_w * s));
                }
            }

            raw.retain(|x| x.1 > 0.0);
            raw.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            // Edits may promote any bone before the final JOINTS_0 selection.
            if !editing {
                // Keep the historic normalization window for unedited four-slot exports.
                raw.truncate(8);
            }
            raw.shrink_to_fit();
            let sum: f64 = raw.iter().map(|x| x.1).sum();
            for x in &mut raw {
                x.1 /= sum;
            }
            vert_weights.push(raw);
        }
        per_mesh.push(vert_weights);
    }

    Ok(per_mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_geom(lo: [f64; 3], hi: [f64; 3]) -> (Vec<V>, Vec<[usize; 3]>) {
        let [x0, y0, z0] = lo;
        let [x1, y1, z1] = hi;
        let verts = vec![
            V(x0, y0, z0),
            V(x1, y0, z0),
            V(x1, y1, z0),
            V(x0, y1, z0),
            V(x0, y0, z1),
            V(x1, y0, z1),
            V(x1, y1, z1),
            V(x0, y1, z1),
        ];
        let tris = vec![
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
        (verts, tris)
    }

    #[test]
    fn small_grids_also_check_the_field_budget() {
        let (verts, tris) = box_geom([0.; 3], [1.; 3]);
        assert!(voxelize_meshes(&[verts], &[&tris], 12, usize::MAX).is_err());
    }

    #[test]
    fn cached_skin_is_immutable_and_tracks_geometry_and_binding() -> R<()> {
        let (verts, mut tris) = box_geom([0.; 3], [1.; 3]);
        let bone = |x| BoneDef {
            name: format!("bone{x}"),
            parent: None,
            head: V(x, 0., 0.5),
            tail: V(x, 1., 0.5),
            is_twist: false,
            twist_source: None,
        };
        let mut meshes = [verts];
        let bones: Vec<_> = (0..10).map(|i| bone(i as f64 / 10.)).collect();
        for editing in [false, true] {
            let binding = cached_binding(
                &bones,
                &meshes,
                &[&tris],
                BindingMode::Euclidean,
                12,
                2.,
                editing,
            )?;
            if editing {
                assert_eq!(binding.1[0][0].len(), 10);
            }
        }
        let bind = |vs: &[Vec<V>], ts: &[[usize; 3]], x, power| {
            cached_binding(
                &[bone(0.2), bone(x)],
                vs,
                &[ts],
                BindingMode::Geodesic,
                12,
                power,
                false,
            )
        };
        let base = bind(&meshes, &tris, 0.8, 4.)?;
        let mut edited = Arc::unwrap_or_clone(base.clone());
        edited.1[0][0].clear();
        let same = bind(&meshes, &tris, 0.8, 4.)?;
        assert!(!same.1[0][0].is_empty());
        if crate::system::cache_budget().shared >= 1 << 20 {
            assert!(Arc::ptr_eq(&base, &same));
        }
        assert_ne!(base.1, bind(&meshes, &tris, 0.8, 2.)?.1);
        assert_ne!(base.1, bind(&meshes, &tris, 0.6, 4.)?.1);
        meshes[0][0].0 = 0.01;
        assert!(!Arc::ptr_eq(&base, &bind(&meshes, &tris, 0.8, 4.)?));
        meshes[0][0].0 = 0.;
        tris.clear();
        assert!(bind(&meshes, &tris, 0.8, 4.).is_err());
        Ok(())
    }

    #[test]
    fn geodesic_blocks_narrow_inner_thigh_cross_bleed() {
        // Pelvis block at top (y = 0.8..1.0), two closely spaced legs separated by 4 cm gap (x in [-0.14,-0.02] & [0.02,0.14])
        let mut verts = Vec::new();
        let mut tris = Vec::new();
        for (lo, hi) in [
            ([-0.16, 0.80, -0.08], [0.16, 1.05, 0.08]),
            ([0.02, 0.0, -0.07], [0.14, 0.82, 0.07]),
            ([-0.14, 0.0, -0.07], [-0.02, 0.82, 0.07]),
        ] {
            let base = verts.len();
            let (vs, ts) = box_geom(lo, hi);
            verts.extend(vs);
            for [a, b, c] in ts {
                tris.push([base + a, base + b, base + c]);
            }
        }
        // Add an inner-thigh probe vertex near y = 0.15 on Right leg (x = -0.02, near Left ankle/shin)
        let probe_idx = verts.len();
        verts.push(V(-0.02, 0.15, 0.0));
        let bones = vec![
            BoneDef {
                name: "pelvis".into(),
                parent: None,
                head: V(0.0, 0.85, 0.0),
                tail: V(0.0, 1.02, 0.0),
                is_twist: false,
                twist_source: None,
            },
            BoneDef {
                name: "thigh.L".into(),
                parent: Some(0),
                head: V(0.08, 0.80, 0.0),
                tail: V(0.08, 0.10, 0.0),
                is_twist: false,
                twist_source: None,
            },
            BoneDef {
                name: "thigh.R".into(),
                parent: Some(0),
                head: V(-0.08, 0.80, 0.0),
                tail: V(-0.08, 0.10, 0.0),
                is_twist: false,
                twist_source: None,
            },
        ];

        let grid = voxelize_meshes(&[verts.clone()], &[&tris], 48, bones.len()).unwrap();
        let euc = bind_weights(
            Some(&grid),
            &bones,
            &[verts.clone()],
            &[&tris],
            BindingMode::Euclidean,
            4.0,
            false,
        )
        .unwrap();
        let geo = bind_weights(
            Some(&grid),
            &bones,
            &[verts],
            &[&tris],
            BindingMode::Geodesic,
            4.0,
            false,
        )
        .unwrap();

        let left_w_euc = euc[0][probe_idx]
            .iter()
            .find(|x| x.0 == 1)
            .map_or(0.0, |x| x.1);
        let left_w_geo = geo[0][probe_idx]
            .iter()
            .find(|x| x.0 == 1)
            .map_or(0.0, |x| x.1);
        assert!(left_w_euc > 0.05, "expected euclidean leak={left_w_euc}");
        assert!(
            left_w_geo < left_w_euc * 0.15,
            "expected geodesic to block leak: geo={left_w_geo}, euc={left_w_euc}"
        );
    }
}
