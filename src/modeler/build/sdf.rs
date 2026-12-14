use super::super::types::{
    Aabb, AnchorRef, FlareSpec, LayoutPlan, LayoutSkeleton, RawMesh, RegionBound, ShellOpening,
};
use super::orient_from_y;
use crate::{R, V};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
enum PrimKind {
    Capsule {
        a: [f32; 3],
        ab: [f32; 3],
        inv_ab2: f32,
        ra: f32,
        dr: f32,
    },
    Ellipsoid {
        c: [f32; 3],
        inv_r: [f32; 3],
    },
}

#[derive(Clone, Copy, Debug)]
struct SdfPrim {
    kind: PrimKind,
    lo: [f32; 3],
    hi: [f32; 3],
    /// Bitmask: 1 = torso/head/legs, 2 = left arm (.L), 4 = right arm (.R)
    branch: u8,
}

impl SdfPrim {
    fn capsule(a: V, b: V, ra: f64, rb: f64, branch: u8) -> Self {
        let r = ra.max(rb);
        let ab = b - a;
        let ab2 = ab.dot(ab);
        Self {
            kind: PrimKind::Capsule {
                a: [a.0 as f32, a.1 as f32, a.2 as f32],
                ab: [ab.0 as f32, ab.1 as f32, ab.2 as f32],
                inv_ab2: if ab2 > 1e-16 { (1.0 / ab2) as f32 } else { 0.0 },
                ra: ra as f32,
                dr: (rb - ra) as f32,
            },
            lo: [
                (a.0.min(b.0) - r) as f32,
                (a.1.min(b.1) - r) as f32,
                (a.2.min(b.2) - r) as f32,
            ],
            hi: [
                (a.0.max(b.0) + r) as f32,
                (a.1.max(b.1) + r) as f32,
                (a.2.max(b.2) + r) as f32,
            ],
            branch,
        }
    }

    fn ellipsoid(c: V, rx: f64, ry: f64, rz: f64, branch: u8) -> Self {
        let rx = rx.max(1e-4);
        let ry = ry.max(1e-4);
        let rz = rz.max(1e-4);
        Self {
            kind: PrimKind::Ellipsoid {
                c: [c.0 as f32, c.1 as f32, c.2 as f32],
                inv_r: [(1.0 / rx) as f32, (1.0 / ry) as f32, (1.0 / rz) as f32],
            },
            lo: [(c.0 - rx) as f32, (c.1 - ry) as f32, (c.2 - rz) as f32],
            hi: [(c.0 + rx) as f32, (c.1 + ry) as f32, (c.2 + rz) as f32],
            branch,
        }
    }

    #[inline(always)]
    fn eval_f32(&self, px: f32, py: f32, pz: f32) -> f32 {
        match self.kind {
            PrimKind::Capsule {
                a,
                ab,
                inv_ab2,
                ra,
                dr,
            } => {
                let dx = px - a[0];
                let dy = py - a[1];
                let dz = pz - a[2];
                let t = if inv_ab2 > 0.0 {
                    ((dx * ab[0] + dy * ab[1] + dz * ab[2]) * inv_ab2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let qx = dx - ab[0] * t;
                let qy = dy - ab[1] * t;
                let qz = dz - ab[2] * t;
                (qx * qx + qy * qy + qz * qz).sqrt() - (ra + dr * t)
            }
            PrimKind::Ellipsoid { c, inv_r } => {
                let qx = (px - c[0]) * inv_r[0];
                let qy = (py - c[1]) * inv_r[1];
                let qz = (pz - c[2]) * inv_r[2];
                let k0 = (qx * qx + qy * qy + qz * qz).sqrt();
                if k0 < 1e-6 {
                    return -1.0 / inv_r[0].max(inv_r[1]).max(inv_r[2]);
                }
                let gx = qx * inv_r[0];
                let gy = qy * inv_r[1];
                let gz = qz * inv_r[2];
                let k1 = (gx * gx + gy * gy + gz * gz).sqrt().max(1e-8);
                k0 * (k0 - 1.0) / k1
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SdfField {
    prims: Vec<SdfPrim>,
    blend: f64,
}

impl SdfField {
    pub fn from_skin(skel: &LayoutSkeleton, radii: &BTreeMap<String, f64>, blend: f64) -> Self {
        let mut prims = Vec::with_capacity(skel.joints.len() + 6);
        for j in skel.joints.values() {
            let is_arm = j.name.starts_with("upper_arm.")
                || j.name.starts_with("forearm.")
                || j.name.starts_with("hand.");
            let is_leg = j.name.starts_with("thigh.")
                || j.name.starts_with("shin.")
                || j.name.starts_with("foot.");
            let branch = if is_arm && j.name.ends_with(".L") {
                2u8
            } else if is_arm && j.name.ends_with(".R") {
                4u8
            } else if is_leg && j.name.ends_with(".L") {
                8u8
            } else if is_leg && j.name.ends_with(".R") {
                16u8
            } else {
                1u8
            };
            let ra = radii.get(&j.name).copied().unwrap_or(j.radius_hint);
            // Head gets a clean anatomical cranial ellipsoid instead of a blunt cylinder capsule
            if j.name == "head" {
                let mid = j.head.lerp(j.tail, 0.50);
                let half_h = ((j.tail.1 - j.head.1) * 0.52).max(ra * 1.05);
                prims.push(SdfPrim::ellipsoid(mid, ra * 0.90, half_h, ra * 1.02, 1));
                continue;
            }
            // Torso segments get elliptical ribcage/pelvis shaping + connecting tapered capsules
            if j.name == "chest" {
                let mid = j.head.lerp(j.tail, 0.45);
                let half_h = ((j.tail.1 - j.head.1) * 0.62).max(ra * 0.65);
                prims.push(SdfPrim::ellipsoid(mid, ra, half_h, ra * 0.68, 1));
                continue;
            }
            if j.name == "pelvis" || j.name == "spine" {
                let mid = j.head.lerp(j.tail, 0.5);
                let half_h = ((j.tail.1 - j.head.1) * 0.72).max(ra * 0.55);
                prims.push(SdfPrim::ellipsoid(mid, ra * 0.94, half_h, ra * 0.66, 1));
                continue;
            }
            // Hands get slightly flattened palm ellipsoids
            if j.name == "hand.L" || j.name == "hand.R" {
                let mid = j.head.lerp(j.tail, 0.5);
                let len = (j.tail - j.head).len() * 0.55;
                prims.push(SdfPrim::capsule(
                    j.head,
                    j.tail,
                    ra * 0.85,
                    ra * 0.62,
                    branch,
                ));
                prims.push(SdfPrim::ellipsoid(
                    mid,
                    ra * 0.85,
                    len.max(ra * 0.8),
                    ra * 0.58,
                    branch,
                ));
                continue;
            }
            let rb = skel
                .joints
                .values()
                .find(|c| c.parent.as_deref() == Some(&j.name) && !c.name.starts_with("upper_arm"))
                .map(|c| radii.get(&c.name).copied().unwrap_or(c.radius_hint))
                .unwrap_or(ra * 0.78);
            prims.push(SdfPrim::capsule(j.head, j.tail, ra, rb, branch));

            // Bridge shoulder & hip sockets into torso smoothly
            if (j.name.starts_with("upper_arm.") || j.name.starts_with("thigh."))
                && let Some(p_name) = &j.parent
                && let Some(pj) = skel.joints.get(p_name)
            {
                let anchor = pj
                    .head
                    .lerp(pj.tail, if p_name == "chest" { 0.65 } else { 0.25 });
                prims.push(SdfPrim::capsule(anchor, j.head, ra * 1.15, ra, branch));
            }
        }
        Self {
            prims,
            blend: blend.max(0.0),
        }
    }

    /// Selects anatomical branch primitives matching a shell's `from`..`to` bounds:
    /// - Single-limb shells (`boot.L`: `foot.L..shin.L`, `sleeve.L`: `upper_arm.L..forearm.L`) wrap only that limb.
    /// - Torso/coat shells (`neck..shin.L@0.4` or `pelvis..chest`) wrap torso + legs (`1 | 8 | 16`) without swallowing arms.
    pub fn filtered_for_shell(&self, from: &RegionBound, to: &RegionBound) -> Self {
        let bound_kind = |b: &RegionBound| -> u8 {
            let RegionBound::AnchorOffset { anchor, .. } = b else {
                return 0;
            };
            let t = anchor.target.as_str();
            if t.starts_with("upper_arm.") || t.starts_with("forearm.") || t.starts_with("hand") {
                if t.ends_with(".L") {
                    2
                } else if t.ends_with(".R") {
                    4
                } else {
                    6
                }
            } else if t.starts_with("thigh.")
                || t.starts_with("shin.")
                || t.starts_with("foot")
                || t.starts_with("toe")
            {
                if t.ends_with(".L") {
                    8
                } else if t.ends_with(".R") {
                    16
                } else {
                    24
                }
            } else if matches!(
                t,
                "pelvis" | "spine" | "chest" | "neck" | "head" | "head_tip"
            ) {
                1
            } else {
                0
            }
        };
        let (k0, k1) = (bound_kind(from), bound_kind(to));
        let mask = if (k0 == 2 || k0 == 4) && (k1 == 0 || k1 == k0) {
            k0
        } else if (k1 == 2 || k1 == 4) && (k0 == 0 || k0 == k1) {
            k1
        } else if (k0 == 8 || k0 == 16) && (k1 == 0 || k1 == k0) {
            k0
        } else if (k1 == 8 || k1 == 16) && (k0 == 0 || k0 == k1) {
            k1
        } else if ((k0 | k1) & 6) != 0 && ((k0 | k1) & 1) == 0 {
            (k0 | k1) & 6
        } else {
            // Torso / full surcoat: torso + both legs, excluding outstretched arms!
            1 | 8 | 16
        };
        let filtered: Vec<SdfPrim> = self
            .prims
            .iter()
            .copied()
            .filter(|p| (p.branch & mask) != 0)
            .collect();
        if filtered.is_empty() {
            self.clone()
        } else {
            Self {
                prims: filtered,
                blend: self.blend,
            }
        }
    }

    pub fn eval(&self, p: V) -> f64 {
        eval_prims_f32(
            &self.prims,
            &(0..self.prims.len()).collect::<Vec<_>>(),
            p.0 as f32,
            p.1 as f32,
            p.2 as f32,
            self.blend as f32,
        ) as f64
    }

    pub fn bounds(&self, extra_pad: f64) -> Aabb {
        let mut bb = Aabb::empty();
        let pad = self.blend + extra_pad;
        for pr in &self.prims {
            bb.include(V(
                pr.lo[0] as f64 - pad,
                pr.lo[1] as f64 - pad,
                pr.lo[2] as f64 - pad,
            ));
            bb.include(V(
                pr.hi[0] as f64 + pad,
                pr.hi[1] as f64 + pad,
                pr.hi[2] as f64 + pad,
            ));
        }
        bb
    }
}

#[inline(always)]
fn eval_prims_f32(
    prims: &[SdfPrim],
    active: &[usize],
    px: f32,
    py: f32,
    pz: f32,
    blend: f32,
) -> f32 {
    let mut d = 1e6_f32;
    if blend > 1e-6 {
        let inv_b = 1.0 / blend;
        for &idx in active {
            let v = prims[idx].eval_f32(px, py, pz);
            let h = ((blend - (d - v).abs()).max(0.0)) * inv_b;
            d = d.min(v) - h * h * blend * 0.25;
        }
    } else {
        for &idx in active {
            d = d.min(prims[idx].eval_f32(px, py, pz));
        }
    }
    d
}

pub(in crate::modeler) fn grid_dims(size: V, voxel: f64) -> Result<([usize; 3], usize), String> {
    if !voxel.is_finite() || voxel <= 0. || size.a().iter().any(|s| !s.is_finite() || *s < 0.) {
        return Err("SDF needs finite bounds and a positive voxel size".into());
    }
    let dims = size
        .a()
        .map(|s| ((s / voxel).ceil() as usize).saturating_add(1));
    let count = dims.into_iter().fold(1usize, usize::saturating_mul);
    // One f32 scalar and u32 cell index per site, plus the same space for surface scratch.
    if count > crate::system::mem_budget_bytes() / 16 || count > u32::MAX as usize {
        return Err(format!(
            "SDF grid {dims:?} exceeds the working-memory or index budget. Increase voxel size or raise --mem-mb"
        ));
    }
    Ok((dims, count))
}

fn eval_grid_and_extract<F, G>(
    bb: Aabb,
    voxel: f64,
    field: &SdfField,
    pad: f64,
    taubin_iters: usize,
    post: Option<F>,
) -> R<RawMesh>
where
    F: Fn(f64) -> G + Sync,
    G: Fn(V, f32) -> f32,
{
    if voxel <= 0.0 || !voxel.is_finite() || field.prims.is_empty() {
        return crate::fail_hint(
            "invalid SDF grid or empty skeleton",
            "Provide skeleton joints with positive radii and a positive voxel size (e.g. \"5mm\").",
        );
    }
    let size = bb.size();
    let (dims, count) = grid_dims(size, voxel)?;
    let [nx, ny, _] = dims;
    let far_pos = (voxel * 4.0) as f32;
    let mut phi = vec![far_pos; count];
    let prims = field.prims.as_slice();
    let blend_f = field.blend as f32;
    let margin = (field.blend + pad) as f32;
    let min_x = bb.min.0 as f32;
    let min_y = bb.min.1 as f32;
    let min_z = bb.min.2 as f32;
    let vox_f = voxel as f32;
    let inv_vox = 1.0 / vox_f;

    crate::parallel::rows(&mut phi, nx, |row, values| {
        let iy = row % ny;
        let iz = row / ny;
        let py = min_y + iy as f32 * vox_f;
        let pz = min_z + iz as f32 * vox_f;

        let mut stack_buf = [0usize; 64];
        let mut n_act = 0usize;
        let mut x_lo = f32::INFINITY;
        let mut x_hi = f32::NEG_INFINITY;

        for (i, pr) in prims.iter().enumerate() {
            if py >= pr.lo[1] - margin
                && py <= pr.hi[1] + margin
                && pz >= pr.lo[2] - margin
                && pz <= pr.hi[2] + margin
            {
                if n_act < stack_buf.len() {
                    stack_buf[n_act] = i;
                    n_act += 1;
                }
                x_lo = x_lo.min(pr.lo[0] - margin);
                x_hi = x_hi.max(pr.hi[0] + margin);
            }
        }
        if n_act == 0 {
            return;
        }
        let active = &stack_buf[..n_act];
        let ix0 = (((x_lo - min_x) * inv_vox).floor() as isize).clamp(0, nx as isize - 1) as usize;
        let ix1 = (((x_hi - min_x) * inv_vox).ceil() as isize).clamp(0, nx as isize - 1) as usize;

        if let Some(ref prepare_row) = post {
            let py64 = bb.min.1 + iy as f64 * voxel;
            let post_fn = prepare_row(py64);
            let pz64 = bb.min.2 + iz as f64 * voxel;
            let skip_band = 5.5 * vox_f;
            let mut dx = 0usize;
            let span_len = ix1 - ix0 + 1;
            let sub = &mut values[ix0..=ix1];
            while dx < span_len {
                let ix = ix0 + dx;
                let px = min_x + ix as f32 * vox_f;
                let d_base = eval_prims_f32(prims, active, px, py, pz, blend_f);
                let p64 = V(bb.min.0 + ix as f64 * voxel, py64, pz64);
                let val = post_fn(p64, d_base);
                sub[dx] = val;
                if val.abs() > skip_band && dx + 3 < span_len {
                    sub[dx + 1] = val;
                    sub[dx + 2] = val;
                    dx += 3;
                } else {
                    dx += 1;
                }
            }
        } else {
            let skip_band = 5.0 * vox_f;
            let mut dx = 0usize;
            let span_len = ix1 - ix0 + 1;
            let sub = &mut values[ix0..=ix1];
            while dx < span_len {
                let px = min_x + (ix0 + dx) as f32 * vox_f;
                let val = eval_prims_f32(prims, active, px, py, pz, blend_f);
                sub[dx] = val;
                if val.abs() > skip_band && dx + 3 < span_len {
                    sub[dx + 1] = val;
                    sub[dx + 2] = val;
                    dx += 3;
                } else {
                    dx += 1;
                }
            }
        }
    });

    let tm = crate::mesh_polish::extract_surface_nets_f32(bb.min, voxel, dims, &phi, taubin_iters);
    let height = size.1.max(voxel);
    let uv = tm
        .pos
        .iter()
        .map(|p| {
            [
                ((p.0.atan2(p.2) / std::f64::consts::TAU + 0.5).clamp(0.0, 1.0)) as f32,
                ((p.1 - bb.min.1) / height).clamp(0.0, 1.0) as f32,
            ]
        })
        .collect();
    Ok(RawMesh {
        pos: tm.pos,
        nrm: Vec::new(),
        uv,
        tris: tm
            .tris
            .into_iter()
            .map(|t| [t[0] as u32, t[1] as u32, t[2] as u32])
            .collect(),
    })
}

pub fn build_skin(
    skel: &LayoutSkeleton,
    radii: &BTreeMap<String, f64>,
    blend: f64,
    voxel: f64,
) -> R<(RawMesh, SdfField)> {
    let field = SdfField::from_skin(skel, radii, blend);
    if field.prims.is_empty() {
        return crate::fail_hint("empty skeleton", "Provide at least one skeleton joint.");
    }
    let pad = voxel * 2.5;
    let mesh = eval_grid_and_extract::<fn(f64) -> fn(V, f32) -> f32, _>(
        field.bounds(pad),
        voxel,
        &field,
        pad,
        2,
        None,
    )?;
    Ok((mesh, field))
}

/// Fast QEM edge-collapse decimation preserving vertex UVs and smooth silhouettes (`max_tris == 0` disables).
pub fn simplify_raw_mesh(raw: RawMesh, max_tris: usize) -> RawMesh {
    if max_tris == 0 || raw.tris.len() <= max_tris {
        return raw;
    }
    let faces: Vec<[usize; 3]> = raw
        .tris
        .iter()
        .map(|&[a, b, c]| [a as usize, b as usize, c as usize])
        .collect();
    let locked = vec![false; raw.pos.len()];
    // Allow up to 4mm geometric deviation so organic skin & garment shells simplify cleanly to max_tris.
    let (new_faces, _) = crate::mesh_simplify::simplify(&raw.pos, &faces, &locked, max_tris, 0.004);
    if new_faces.is_empty() {
        return raw;
    }
    let mut remap = vec![u32::MAX; raw.pos.len()];
    let mut pos = Vec::with_capacity(new_faces.len());
    let mut uv = Vec::with_capacity(new_faces.len());
    let mut tris = Vec::with_capacity(new_faces.len());
    for [a, b, c] in new_faces {
        let mut tri = [0u32; 3];
        for (slot, vid) in [a, b, c].into_iter().enumerate() {
            if remap[vid] == u32::MAX {
                remap[vid] = pos.len() as u32;
                pos.push(raw.pos[vid]);
                uv.push(raw.uv.get(vid).copied().unwrap_or([0.0, 0.0]));
            }
            tri[slot] = remap[vid];
        }
        tris.push(tri);
    }
    RawMesh {
        pos,
        nrm: Vec::new(),
        uv,
        tris,
    }
}

fn anchor_pos(a: &AnchorRef, skel: Option<&LayoutSkeleton>, plan: &LayoutPlan) -> R<V> {
    if let Some(lp) = plan.parts.get(&a.target) {
        if let Some(p) = lp.world_anchors.get(&a.anchor) {
            return Ok(p.0 - plan.world_shift);
        }
        if let Some(t_str) = a.anchor.strip_prefix('@')
            && let Ok(t) = t_str.parse::<f64>()
            && let (Some(bot), Some(top)) =
                (lp.world_anchors.get("bottom"), lp.world_anchors.get("top"))
        {
            return Ok(bot.0.lerp(top.0, t.clamp(0.0, 1.0)) - plan.world_shift);
        }
    }
    if let Some(sk) = skel.or(plan.skeleton.as_ref()) {
        let key = if a.anchor == "origin" {
            a.target.clone()
        } else {
            format!("{}.{}", a.target, a.anchor)
        };
        if let Some(p) = sk.anchors.get(&key) {
            return Ok(p.0);
        }
        if let Some(t_str) = a.anchor.strip_prefix('@')
            && let Ok(t) = t_str.parse::<f64>()
            && let Some(b) = sk.joints.get(&a.target)
        {
            return Ok(b.head.lerp(b.tail, t.clamp(0.0, 1.0)));
        }
    }
    crate::fail_hint(
        format!("unknown shell opening anchor '{}'", a.raw),
        "Use a known part or skeleton anchor.",
    )
}

fn bound_y(b: &RegionBound, skel: Option<&LayoutSkeleton>, plan: &LayoutPlan) -> R<f64> {
    if let Ok(y) = crate::modeler::layout::resolve_region_y(b, plan, "shell.openings") {
        return Ok(y);
    }
    match b {
        RegionBound::WorldY(y) => Ok(*y),
        RegionBound::AnchorOffset { anchor, dy } => Ok(anchor_pos(anchor, skel, plan)?.1 + dy),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_shell(
    base: &SdfField,
    prev_outer_offset: f64,
    y_from: f64,
    y_to: f64,
    offset: f64,
    thickness: f64,
    flare: Option<FlareSpec>,
    openings: &[ShellOpening],
    skel: Option<&LayoutSkeleton>,
    plan: &LayoutPlan,
    voxel: f64,
) -> R<(RawMesh, f64)> {
    if thickness <= 0.0 {
        return crate::fail_hint(
            "shell thickness must be positive",
            "Supply a positive thickness such as \"1.2cm\".",
        );
    }
    let outer = prev_outer_offset + offset + thickness;
    // Enforce wall thickness >= 2.25 * voxel inward from `outer` so Surface Nets never perforates thin walls.
    let eff_thickness = thickness.max(voxel * 2.25);
    let lo = y_from.min(y_to);
    let hi = y_from.max(y_to);
    let base_bb = base.bounds(0.0);
    let max_span = base_bb.size().0.max(base_bb.size().2).min(0.75);
    let flare_max = flare.map_or(0.0, |f| (f.scale - 1.0).abs() * 0.45 * max_span);
    let expansion = outer.abs() + flare_max + voxel * 3.0;
    let mut bb = base.bounds(expansion);
    // Keep torso/coat shells tightly bounded horizontally unless spanning full arms
    bb.min.1 = lo - voxel * 2.5;
    bb.max.1 = hi + voxel * 2.5;

    let mut cuts = Vec::new();
    for o in openings {
        match o {
            ShellOpening::Slit {
                dir,
                width,
                from,
                to,
            } => cuts.push((
                0u8,
                orient_from_y(V::Y, *dir),
                V(
                    *width,
                    from.as_ref()
                        .map(|b| bound_y(b, skel, plan))
                        .transpose()?
                        .unwrap_or(lo - voxel),
                    to.as_ref()
                        .map(|b| bound_y(b, skel, plan))
                        .transpose()?
                        .unwrap_or(hi + voxel),
                ),
                V::default(),
            )),
            ShellOpening::Box {
                center,
                anchor,
                size,
            } => cuts.push((
                1u8,
                center
                    .or(anchor
                        .as_ref()
                        .map(|a| anchor_pos(a, skel, plan))
                        .transpose()?)
                    .unwrap_or_default(),
                V(size[0], size[1], size[2]) * 0.5,
                V::default(),
            )),
            ShellOpening::Cyl {
                center,
                anchor,
                axis,
                r,
                length,
            } => cuts.push((
                2u8,
                center
                    .or(anchor
                        .as_ref()
                        .map(|a| anchor_pos(a, skel, plan))
                        .transpose()?)
                    .unwrap_or_default(),
                orient_from_y(V::Y, *axis),
                V(*r, *length * 0.5, 0.0),
            )),
        }
    }

    let mid_offset = (outer - eff_thickness * 0.5) as f32;
    let half_t = (eff_thickness * 0.5) as f32;
    let inv_h = 1.0 / (hi - lo).max(1e-9);
    let down_is_end = y_to <= y_from;
    let cuts = cuts.as_slice();

    let mesh = eval_grid_and_extract(
        bb,
        voxel,
        base,
        expansion,
        2,
        Some(|y: f64| {
            // The flare and height limits are constant along a voxel row.
            let t_up = ((y - lo) * inv_h).clamp(0.0, 1.0);
            let t_prog = if down_is_end { 1.0 - t_up } else { t_up };
            let extra = flare.map_or(0.0_f32, |f| {
                let tf = if f.at_end { t_prog } else { 1.0 - t_prog };
                ((f.scale - 1.0) * tf.powf(f.power) * 0.42 * max_span) as f32
            });
            let mid = mid_offset + extra;
            let height_limit = ((lo - y) as f32).max((y - hi) as f32);
            move |p: V, d_base: f32| {
                let mut val = ((d_base - mid).abs() - half_t).max(height_limit);
                for &(kind, a, b, c) in cuts {
                    let cut = match kind {
                        0 => {
                            let forward = p.dot(a);
                            let side = V(a.2, 0.0, -a.0);
                            (p.dot(side).abs() - b.0 * 0.5)
                                .max(b.1.min(b.2) - p.1)
                                .max(p.1 - b.1.max(b.2))
                                .max(-forward) as f32
                        }
                        1 => {
                            let q = p - a;
                            (q.0.abs() - b.0).max(q.1.abs() - b.1).max(q.2.abs() - b.2) as f32
                        }
                        _ => {
                            let q = p - a;
                            let axial = q.dot(b);
                            (((q - b * axial).len() - c.0).max(axial.abs() - c.1)) as f32
                        }
                    };
                    val = val.max(-cut);
                }
                val
            }
        }),
    )?;
    Ok((mesh, outer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::types::{BoneJoint, Dir, LayoutSkeleton};

    #[test]
    fn grid_covers_long_axes_and_checks_overflow_before_allocating() {
        let (dims, count) = grid_dims(V(200., 4., 4.), 1.).unwrap();
        assert_eq!(dims, [201, 5, 5]);
        assert_eq!(count, 201 * 25);
        assert!(grid_dims(V(1., 1., 1.), 1e-100).is_err());
        assert!(grid_dims(V(1., 1., 1.), 0.).is_err());
    }

    #[test]
    fn full_body_five_mm_timing_and_shell_with_slit() {
        let mut joints = BTreeMap::new();
        for (name, parent, a, b, r) in [
            ("pelvis", None, V(0.0, 0.92, 0.0), V(0.0, 1.08, 0.0), 0.12),
            (
                "spine",
                Some("pelvis"),
                V(0.0, 1.08, 0.0),
                V(0.0, 1.32, 0.0),
                0.13,
            ),
            (
                "chest",
                Some("spine"),
                V(0.0, 1.32, 0.0),
                V(0.0, 1.48, 0.0),
                0.15,
            ),
            (
                "neck",
                Some("chest"),
                V(0.0, 1.48, 0.0),
                V(0.0, 1.56, 0.0),
                0.055,
            ),
            (
                "head",
                Some("neck"),
                V(0.0, 1.56, 0.0),
                V(0.0, 1.78, 0.0),
                0.105,
            ),
            (
                "upper_arm.L",
                Some("chest"),
                V(0.20, 1.44, 0.0),
                V(0.42, 1.26, 0.0),
                0.058,
            ),
            (
                "forearm.L",
                Some("upper_arm.L"),
                V(0.42, 1.26, 0.0),
                V(0.60, 1.08, 0.02),
                0.048,
            ),
            (
                "hand.L",
                Some("forearm.L"),
                V(0.60, 1.08, 0.02),
                V(0.69, 0.99, 0.03),
                0.042,
            ),
            (
                "upper_arm.R",
                Some("chest"),
                V(-0.20, 1.44, 0.0),
                V(-0.42, 1.26, 0.0),
                0.058,
            ),
            (
                "forearm.R",
                Some("upper_arm.R"),
                V(-0.42, 1.26, 0.0),
                V(-0.60, 1.08, 0.02),
                0.048,
            ),
            (
                "hand.R",
                Some("forearm.R"),
                V(-0.60, 1.08, 0.02),
                V(-0.69, 0.99, 0.03),
                0.042,
            ),
            (
                "thigh.L",
                Some("pelvis"),
                V(0.10, 0.89, 0.0),
                V(0.11, 0.49, 0.01),
                0.082,
            ),
            (
                "shin.L",
                Some("thigh.L"),
                V(0.11, 0.49, 0.01),
                V(0.11, 0.08, 0.0),
                0.060,
            ),
            (
                "foot.L",
                Some("shin.L"),
                V(0.11, 0.08, 0.0),
                V(0.11, 0.02, 0.13),
                0.048,
            ),
            (
                "thigh.R",
                Some("pelvis"),
                V(-0.10, 0.89, 0.0),
                V(-0.11, 0.49, 0.01),
                0.082,
            ),
            (
                "shin.R",
                Some("thigh.R"),
                V(-0.11, 0.49, 0.01),
                V(-0.11, 0.08, 0.0),
                0.060,
            ),
            (
                "foot.R",
                Some("shin.R"),
                V(-0.11, 0.08, 0.0),
                V(-0.11, 0.02, 0.13),
                0.048,
            ),
        ] {
            joints.insert(
                name.to_owned(),
                BoneJoint {
                    name: name.to_owned(),
                    parent: parent.map(str::to_owned),
                    head: a,
                    tail: b,
                    radius_hint: r,
                },
            );
        }
        let skel = LayoutSkeleton {
            joints,
            order: Vec::new(),
            landmarks: BTreeMap::new(),
            anchors: BTreeMap::new(),
            height_m: 1.78,
            head_unit_m: 1.78 / 7.5,
        };
        let _job = crate::parallel::enter_job();
        let start = std::time::Instant::now();
        let (mesh, field) = build_skin(&skel, &BTreeMap::new(), 0.03, 0.005).unwrap();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "5mm full body SDF: {ms:.2} ms, {} triangles",
            mesh.tris.len()
        );
        assert!(!mesh.is_empty());
        let limit_ms = if cfg!(debug_assertions) {
            2500.0
        } else {
            400.0
        };
        assert!(
            ms <= limit_ms,
            "5mm build_skin exceeded {limit_ms} ms: {ms:.2} ms"
        );

        let empty_plan = LayoutPlan {
            order: Vec::new(),
            waves: Vec::new(),
            parts: BTreeMap::new(),
            relations: Vec::new(),
            skeleton: None,
            world_shift: V::default(),
            approx_total_bbox: Aabb::empty(),
        };
        let (shell_mesh, outer) = build_shell(
            &field,
            0.0,
            1.45,
            0.45,
            0.015,
            0.006,
            Some(FlareSpec {
                at_end: true,
                scale: 1.3,
                power: 1.4,
            }),
            &[ShellOpening::Slit {
                dir: Dir::Front,
                width: 0.05,
                from: Some(RegionBound::WorldY(0.45)),
                to: Some(RegionBound::WorldY(0.95)),
            }],
            Some(&skel),
            &empty_plan,
            0.008,
        )
        .unwrap();
        assert!(!shell_mesh.is_empty());
        assert!((outer - 0.021).abs() < 1e-9);
    }
}
