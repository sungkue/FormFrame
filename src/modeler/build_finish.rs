use super::super::types::{FinishOp, GrooveProfileKind, GrooveTarget, PartFrame, RawMesh};
use super::{mesh::ear_clip, orient_from_y};
use crate::mesh_polish::{
    GrooveKind, GrooveProfile, GrooveSpec, TriMesh, build_weighted_normals_and_split_with_map,
    engrave_grooves_manifold, slice_mesh_by_plane,
};
use crate::{R, V};
use std::collections::{BTreeMap, HashMap};

pub fn finalize_part_mesh(
    raw: RawMesh,
    finish: &[FinishOp],
    anchors: &BTreeMap<String, (V, V)>,
    crease_deg: f64,
    mirror_x: bool,
    frame: &PartFrame,
    world_shift: V,
) -> R<RawMesh> {
    if raw.is_empty() {
        return Ok(raw);
    }
    // Fast linear O(T) path for smooth organic meshes (SDF skin/shell) with no planar/groove cuts.
    if finish.is_empty() && crease_deg >= 179.0 {
        let mut nrm = vec![V::default(); raw.pos.len()];
        for &[a, b, c] in &raw.tris {
            let (ia, ib, ic) = (a as usize, b as usize, c as usize);
            let fnrm = (raw.pos[ib] - raw.pos[ia]).cross(raw.pos[ic] - raw.pos[ia]);
            nrm[ia] = nrm[ia] + fnrm;
            nrm[ib] = nrm[ib] + fnrm;
            nrm[ic] = nrm[ic] + fnrm;
        }
        // UV splits duplicate vertices. Share their face sums without welding positions or UVs.
        let mut first = HashMap::new();
        let mut copies = Vec::new();
        for (i, p) in raw.pos.iter().enumerate() {
            let key = p.a().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            let j = *first.entry(key).or_insert(i);
            if j != i && raw.uv.get(i) != raw.uv.get(j) && nrm[i].dot(nrm[j]) > 0.0 {
                nrm[j] = nrm[j] + nrm[i];
                copies.push((i, j));
            }
        }
        for (i, j) in copies {
            nrm[i] = nrm[j];
        }
        let flip = mirror_x ^ (frame.scale.iter().filter(|&&s| s < 0.0).count() % 2 == 1);
        let identity_xf = !mirror_x
            && frame.scale == [1.0, 1.0, 1.0]
            && frame.origin.len() == 0.0
            && (frame.rot.1 - 1.0).abs() < 1e-12
            && world_shift.len() == 0.0;
        let pos = if identity_xf {
            raw.pos
        } else {
            raw.pos
                .into_iter()
                .map(|p| frame.transform_local(p, mirror_x) + world_shift)
                .collect()
        };
        let nrm = nrm
            .into_iter()
            .map(|n| {
                let nu = if n.len() > 1e-15 { n.unit() } else { V::Y };
                if identity_xf {
                    nu
                } else {
                    frame.transform_dir(nu, mirror_x)
                }
            })
            .collect();
        let tris = if flip {
            raw.tris.into_iter().map(|[a, b, c]| [a, c, b]).collect()
        } else {
            raw.tris
        };
        return Ok(RawMesh {
            pos,
            nrm,
            uv: raw.uv,
            tris,
        });
    }
    let mut keys = BTreeMap::new();
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut remap = Vec::new();
    for (i, p) in raw.pos.iter().enumerate() {
        let key = (
            (p.0 * 1e9).round() as i64,
            (p.1 * 1e9).round() as i64,
            (p.2 * 1e9).round() as i64,
        );
        let id = *keys.entry(key).or_insert_with(|| {
            let id = pos.len();
            pos.push(*p);
            uv.push(raw.uv.get(i).copied().unwrap_or([0.0, 0.0]));
            id
        });
        remap.push(id);
    }
    let mut tm = TriMesh {
        pos,
        tris: raw
            .tris
            .iter()
            .map(|t| t.map(|i| remap[i as usize]))
            .collect(),
    };
    let anchor = |a: &Option<String>| -> R<Option<V>> {
        a.as_ref()
            .map(|s| {
                anchors
                    .get(s)
                    .map(|x| x.0)
                    .ok_or_else(|| format!("unknown local anchor {s}").into())
            })
            .transpose()
    };
    for op in finish {
        match op {
            FinishOp::Groove(g) => {
                let kind = match &g.target {
                    GrooveTarget::Ring {
                        at_scalar,
                        at_anchor,
                        normal,
                    } => {
                        let n = orient_from_y(V::Y, *normal);
                        GrooveKind::PlaneRing {
                            point: anchor(at_anchor)?.unwrap_or(n * at_scalar.unwrap_or(0.0)),
                            normal: n,
                        }
                    }
                    GrooveTarget::Collar {
                        at_scalar,
                        at_anchor,
                        axis,
                        radius,
                        radius_tol,
                    } => {
                        let n = orient_from_y(V::Y, *axis);
                        GrooveKind::CollarGroove {
                            center: anchor(at_anchor)?.unwrap_or(n * at_scalar.unwrap_or(0.0)),
                            axis: n,
                            radius: *radius,
                            radius_tol: *radius_tol,
                        }
                    }
                    GrooveTarget::Line {
                        from_pt,
                        from_anchor,
                        to_pt,
                        to_anchor,
                    } => {
                        let Some(start) = from_pt.or(anchor(from_anchor)?) else {
                            return crate::fail_hint(
                                "groove line has no start",
                                "provide from point or anchor",
                            );
                        };
                        let Some(end) = to_pt.or(anchor(to_anchor)?) else {
                            return crate::fail_hint(
                                "groove line has no end",
                                "provide to point or anchor",
                            );
                        };
                        GrooveKind::LineGroove { start, end }
                    }
                };
                let profile = match g.profile {
                    GrooveProfileKind::V => GrooveProfile::V,
                    GrooveProfileKind::U => GrooveProfile::U,
                    GrooveProfileKind::Square => GrooveProfile::Square,
                    GrooveProfileKind::Bevel => GrooveProfile::Bevel,
                };
                tm = engrave_grooves_manifold(
                    tm,
                    &[GrooveSpec {
                        kind,
                        part_pattern: None,
                        width: g.width,
                        depth: g.depth,
                        profile,
                    }],
                );
            }
            FinishOp::Slice(s) => {
                let p = if s.use_bbox_center {
                    super::super::types::Aabb::from_points(tm.pos.iter().copied())
                        .map_or(V::default(), |b| b.center())
                } else {
                    s.point.or(anchor(&s.anchor)?).unwrap_or_default()
                };
                let n = s
                    .normal_vec
                    .unwrap_or_else(|| {
                        orient_from_y(V::Y, s.normal_dir.unwrap_or(super::super::types::Dir::Up))
                    })
                    .unit();
                tm = slice_mesh_by_plane(tm, p, n, 1e-9);
                tm.tris
                    .retain(|t| t.iter().all(|&i| (tm.pos[i] - p).dot(n) >= -1e-8));
                if tm.tris.is_empty() {
                    return crate::fail_hint(
                        "slice removed every triangle",
                        "move the plane or reverse its normal",
                    );
                }
                if s.cap {
                    let mut edges = BTreeMap::<(usize, usize), (usize, usize, usize)>::new();
                    for t in &tm.tris {
                        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                            if (tm.pos[a] - p).dot(n).abs() < 1e-8
                                && (tm.pos[b] - p).dot(n).abs() < 1e-8
                            {
                                let e = edges.entry((a.min(b), a.max(b))).or_insert((a, b, 0));
                                e.2 += 1;
                            }
                        }
                    }
                    let mut next: BTreeMap<usize, usize> = edges
                        .values()
                        .filter(|e| e.2 == 1)
                        .map(|e| (e.1, e.0))
                        .collect();
                    while let Some((&first, _)) = next.iter().next() {
                        let mut ring = vec![first];
                        let mut cur = first;
                        while let Some(v) = next.remove(&cur) {
                            if v == first {
                                break;
                            }
                            ring.push(v);
                            cur = v;
                            if ring.len() > tm.pos.len() {
                                break;
                            }
                        }
                        if ring.len() >= 3 {
                            let u = n.perp();
                            let v = (-n).cross(u);
                            let poly: Vec<[f64; 2]> = ring
                                .iter()
                                .map(|&i| [tm.pos[i].dot(u), tm.pos[i].dot(v)])
                                .collect();
                            let Some(tris) = ear_clip(&poly) else {
                                return crate::fail_hint(
                                    "slice boundary cannot be capped",
                                    "use a simple closed cross-section",
                                );
                            };
                            for t in tris {
                                let mut t = t.map(|i| ring[i]);
                                if (tm.pos[t[1]] - tm.pos[t[0]])
                                    .cross(tm.pos[t[2]] - tm.pos[t[0]])
                                    .dot(-n)
                                    < 0.0
                                {
                                    t.swap(1, 2);
                                }
                                tm.tris.push(t);
                            }
                        }
                    }
                }
            }
        }
    }
    let original = &raw.pos;
    let uv_all: Vec<[f32; 2]> = tm
        .pos
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i < uv.len() {
                uv[i]
            } else {
                original
                    .iter()
                    .enumerate()
                    .min_by(|a, b| {
                        (*a.1 - *p)
                            .dot(*a.1 - *p)
                            .total_cmp(&(*b.1 - *p).dot(*b.1 - *p))
                    })
                    .and_then(|(j, _)| raw.uv.get(j).copied())
                    .unwrap_or([0.0, 0.0])
            }
        })
        .collect();
    let (pos, nrm, tris, map) = build_weighted_normals_and_split_with_map(&tm, crease_deg);
    let flip = mirror_x ^ (frame.scale.iter().filter(|&&s| s < 0.0).count() % 2 == 1);
    Ok(RawMesh {
        pos: pos
            .into_iter()
            .map(|p| frame.transform_local(p, mirror_x) + world_shift)
            .collect(),
        nrm: nrm
            .into_iter()
            .map(|n| {
                if frame.scale.iter().all(|&s| s > 0.0) {
                    frame.transform_dir(n, mirror_x)
                } else {
                    let x = n.0 / frame.scale[0];
                    frame
                        .rot
                        .rot(V(
                            if mirror_x { -x } else { x },
                            n.1 / frame.scale[1],
                            n.2 / frame.scale[2],
                        ))
                        .unit()
                }
            })
            .collect(),
        uv: map.iter().map(|&i| uv_all[i]).collect(),
        tris: tris
            .into_iter()
            .map(|t| {
                if flip {
                    [t[0] as u32, t[2] as u32, t[1] as u32]
                } else {
                    t.map(|i| i as u32)
                }
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::types::{Dir, ShapeSpec, SliceOp};

    #[test]
    fn periodic_patch_keeps_uv_splits_and_continuous_normals() {
        let scene = crate::modeler::script::eval_script(
            "def p(a,b) = ((3+cos(b))*cos(a),(3+cos(b))*sin(a),sin(b))\n\
             rows = [[p(i*tau/16,j*tau/12) for j in range(12)] for i in range(16)]\n\
             base = patch(rows+[rows[0]],wrap=True)\n\
             polished = base | smooth()",
        )
        .unwrap();
        assert_eq!(scene.parts.len(), 2);
        for part in scene.parts {
            let m = part.mesh;
            let check = |a: usize, b: usize| {
                assert_eq!(m.pos[a].a(), m.pos[b].a());
                assert_ne!(m.uv[a], m.uv[b]);
                assert_eq!(m.nrm[a].a(), m.nrm[b].a());
                assert!(m.nrm[a].len() > 0.999);
            };
            for j in 0..=12 {
                check(j, 16 * 13 + j);
            }
            for i in 0..=16 {
                check(i * 13, i * 13 + 12);
            }
        }
    }

    #[test]
    fn slice_and_mirror() {
        let sphere = super::super::mesh::build_analytic_shape(&ShapeSpec::Sphere {
            r: 1.0,
            scale: [1.0; 3],
            segs: 16,
            rings: 8,
        })
        .unwrap();
        let slice = FinishOp::Slice(SliceOp {
            point: Some(V::default()),
            anchor: None,
            normal_dir: Some(Dir::Up),
            normal_vec: None,
            use_bbox_center: false,
            cap: true,
        });
        let mesh = finalize_part_mesh(
            sphere,
            &[slice],
            &BTreeMap::new(),
            60.0,
            true,
            &PartFrame::default(),
            V::default(),
        )
        .unwrap();
        assert!(!mesh.is_empty());
        assert!(mesh.pos.iter().all(|p| p.1 >= -1e-8));
        assert_eq!(mesh.pos.len(), mesh.uv.len());
        for t in &mesh.tris {
            let p = t.map(|i| mesh.pos[i as usize]);
            let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
            let normal = mesh.nrm[t[0] as usize];
            assert!(geometric.dot(normal) >= -1e-8);
        }
    }
}
