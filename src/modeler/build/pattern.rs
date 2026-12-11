use super::super::types::{AnchorRef, PatternMode, RawMesh, RegionBound, SinkSpec};
use super::{merge_raw_meshes, orient_from_y};
use crate::mesh_bvh::FlatBvh;
use crate::{Q, R, V};

pub fn build_pattern(
    mode: &PatternMode,
    item_mesh: &RawMesh,
    target_mesh: Option<&RawMesh>,
    resolve_y: &dyn Fn(&RegionBound) -> R<f64>,
    resolve_anchor: &dyn Fn(&AnchorRef) -> R<(V, V)>,
) -> R<RawMesh> {
    let tris: Vec<[usize; 3]> = target_mesh
        .map(|m| {
            m.tris
                .iter()
                .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
                .collect()
        })
        .unwrap_or_default();
    let bvh = target_mesh.map(|m| FlatBvh::build(&m.pos, &tris));
    let project = |p: V| -> (V, V) {
        match (target_mesh, &bvh) {
            (Some(m), Some(b)) if !b.is_empty() => {
                let (_, q, n) = b.nearest_surface(p, &m.pos, &tris);
                (q, n)
            }
            _ => (p, V::Y),
        }
    };
    let mut points = Vec::new();
    let sink = match mode {
        PatternMode::Rows {
            from,
            to,
            rows,
            spacing,
            count_per_row,
            sink,
            stagger,
            angle_range_deg,
            ..
        } => {
            let Some(target) = target_mesh else {
                return crate::fail_hint(
                    "rows needs a target mesh",
                    "provide the surface named by on",
                );
            };
            let Some(bb) = target.aabb() else {
                return crate::fail_hint("rows target is empty", "provide a non-empty target mesh");
            };
            let y0 = resolve_y(from)?;
            let y1 = resolve_y(to)?;
            let [a0, a1] = angle_range_deg.unwrap_or([0.0, 360.0]);
            for row in 0..*rows {
                let y = if *rows == 1 {
                    (y0 + y1) * 0.5
                } else {
                    y0 + (y1 - y0) * row as f64 / (*rows - 1) as f64
                };
                let center = V(bb.center().0, y, bb.center().2);
                let radius = bb.size().0.max(bb.size().2) * 1.5;
                let samples = 360usize;
                let path: Vec<V> = (0..=samples)
                    .map(|i| {
                        let a = (a0 + (a1 - a0) * i as f64 / samples as f64).to_radians();
                        project(center + V(a.cos() * radius, 0.0, a.sin() * radius)).0
                    })
                    .collect();
                let mut lengths = vec![0.0; path.len()];
                for i in 1..path.len() {
                    lengths[i] = lengths[i - 1] + (path[i] - path[i - 1]).len();
                }
                let total = lengths[samples];
                let count = count_per_row.unwrap_or_else(|| {
                    if *spacing > 0.0 {
                        (total / spacing).round() as usize
                    } else {
                        0
                    }
                });
                for i in 0..count {
                    let s = total
                        * ((i as f64 + if *stagger && row % 2 == 1 { 0.5 } else { 0.0 })
                            / count as f64);
                    let j = lengths.partition_point(|x| *x < s).clamp(1, samples);
                    let t = ((s - lengths[j - 1]) / (lengths[j] - lengths[j - 1]).max(1e-12))
                        .clamp(0.0, 1.0);
                    points.push(project(path[j - 1].lerp(path[j], t)));
                }
            }
            sink
        }
        PatternMode::Grid {
            near,
            at,
            u_count,
            v_count,
            u_spacing,
            v_spacing,
            up,
            sink,
            ..
        } => {
            let origin = if let Some(a) = near {
                resolve_anchor(a)?.0
            } else {
                at.unwrap_or_default()
            };
            let u = orient_from_y(V(1.0, 0.0, 0.0), *up);
            let v = orient_from_y(V(0.0, 0.0, 1.0), *up);
            for i in 0..*u_count {
                for j in 0..*v_count {
                    points.push(project(
                        origin
                            + u * ((i as f64 - (*u_count as f64 - 1.0) * 0.5) * u_spacing)
                            + v * ((j as f64 - (*v_count as f64 - 1.0) * 0.5) * v_spacing),
                    ));
                }
            }
            sink
        }
        PatternMode::Along {
            curve,
            count,
            spacing,
            sink,
            ..
        } => {
            let mut lengths = vec![0.0; curve.len()];
            for i in 1..curve.len() {
                lengths[i] = lengths[i - 1] + (curve[i] - curve[i - 1]).len();
            }
            if let Some(&total) = lengths.last() {
                let n = count.unwrap_or_else(|| {
                    spacing
                        .filter(|s| *s > 0.0)
                        .map_or(0, |s| (total / s).floor() as usize + 1)
                });
                if curve.len() >= 2 {
                    for i in 0..n {
                        let s = if n == 1 {
                            0.0
                        } else {
                            total * i as f64 / (n - 1) as f64
                        };
                        let j = lengths
                            .partition_point(|x| *x < s)
                            .clamp(1, curve.len() - 1);
                        let t = (s - lengths[j - 1]) / (lengths[j] - lengths[j - 1]).max(1e-12);
                        points.push(project(curve[j - 1].lerp(curve[j], t)));
                    }
                }
            }
            sink
        }
    };
    if points.is_empty() || item_mesh.is_empty() {
        return crate::fail_hint(
            "pattern produced no instances",
            "provide a non-empty item and increase count, rows, or curve length",
        );
    }
    let depth = match sink {
        SinkSpec::Meters(x) => *x,
        SinkSpec::Fraction(x) => item_mesh.aabb().map_or(0.0, |b| b.size().1) * x,
    };
    let parts: Vec<RawMesh> = points
        .into_iter()
        .map(|(p, n)| {
            let n = if n.len() > 1e-12 { n.unit() } else { V::Y };
            let q = Q::arc(V::Y, n);
            let mut m = item_mesh.clone();
            for v in &mut m.pos {
                *v = q.rot(*v) + p - n * depth;
            }
            for v in &mut m.nrm {
                *v = q.rot(*v);
            }
            m
        })
        .collect();
    Ok(merge_raw_meshes(&parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::types::{Dir, ShapeSpec};
    #[test]
    fn grid_along_rows_and_empty_pattern() {
        let shape = ShapeSpec::Box {
            size: [1.0, 1.0, 1.0],
            bevel: 0.0,
            segs: 1,
        };
        let target = super::super::mesh::build_analytic_shape(&shape).unwrap();
        let item = super::super::mesh::build_analytic_shape(&ShapeSpec::Sphere {
            r: 0.05,
            scale: [1.0; 3],
            segs: 8,
            rings: 4,
        })
        .unwrap();
        let ry = |b: &RegionBound| match b {
            RegionBound::WorldY(y) => Ok(*y),
            _ => panic!("unexpected anchor"),
        };
        let ra = |_: &AnchorRef| Ok((V::default(), V::Y));
        let sink = SinkSpec::Meters(0.0);
        let modes = [
            PatternMode::Rows {
                on: "body".into(),
                from: RegionBound::WorldY(-0.2),
                to: RegionBound::WorldY(0.2),
                rows: 2,
                spacing: 0.1,
                count_per_row: Some(4),
                sink: sink.clone(),
                stagger: true,
                angle_range_deg: None,
            },
            PatternMode::Grid {
                on: "body".into(),
                near: None,
                at: Some(V(0.0, 1.0, 0.0)),
                u_count: 2,
                v_count: 2,
                u_spacing: 0.1,
                v_spacing: 0.1,
                up: Dir::Up,
                sink: sink.clone(),
            },
            PatternMode::Along {
                on: None,
                curve: vec![V::default(), V::Y],
                count: Some(3),
                spacing: None,
                sink: sink.clone(),
            },
        ];
        for mode in modes {
            assert!(
                !build_pattern(&mode, &item, Some(&target), &ry, &ra)
                    .unwrap()
                    .is_empty()
            );
        }
        let empty = PatternMode::Along {
            on: None,
            curve: vec![],
            count: None,
            spacing: None,
            sink,
        };
        assert!(build_pattern(&empty, &item, None, &ry, &ra).is_err());
    }
}
