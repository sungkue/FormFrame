use super::super::types::{AnchorRef, PatternMode, RawMesh, RegionBound, SinkSpec};
use super::{check_copies, copies, orient_from_y};
use crate::modeler::SurfaceIndex;
use crate::{Q, R, V};

pub fn build_pattern(
    mode: &PatternMode,
    item_mesh: &RawMesh,
    target_mesh: Option<&RawMesh>,
    resolve_y: &dyn Fn(&RegionBound) -> R<f64>,
    resolve_anchor: &dyn Fn(&AnchorRef) -> R<(V, V)>,
) -> R<RawMesh> {
    let index = target_mesh.map(SurfaceIndex::new);
    build_indexed_pattern(
        mode,
        item_mesh,
        target_mesh.zip(index.as_ref()),
        resolve_y,
        resolve_anchor,
    )
}

pub(in crate::modeler) fn build_indexed_pattern(
    mode: &PatternMode,
    item_mesh: &RawMesh,
    surface: Option<(&RawMesh, &SurfaceIndex)>,
    resolve_y: &dyn Fn(&RegionBound) -> R<f64>,
    resolve_anchor: &dyn Fn(&AnchorRef) -> R<(V, V)>,
) -> R<RawMesh> {
    let project = |p: V| surface.map_or((p, V::Y), |(mesh, index)| index.project(mesh, p));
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
            let Some((target, _)) = surface else {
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
            // Explicit counts are known up front. For spacing-driven patterns check each
            // projected row before appending it, including all earlier placements.
            if *rows == 0 || *count_per_row == Some(0) {
                return crate::fail_hint("pattern produced no instances", "increase count or rows");
            }
            check_copies(item_mesh, rows.saturating_mul(count_per_row.unwrap_or(1)))?;
            for row in 0..*rows {
                let y = if *rows == 1 {
                    (y0 + y1) * 0.5
                } else {
                    y0 + (y1 - y0) * row as f64 / (*rows - 1) as f64
                };
                let center = V(bb.center().0, y, bb.center().2);
                let radius = bb.size().0.max(bb.size().2) * 1.5;
                let samples = 360usize;
                let mut path = vec![V::default(); samples + 1];
                let sample = |start, points: &mut [V]| {
                    for (i, p) in points.iter_mut().enumerate() {
                        let a = (a0 + (a1 - a0) * (start + i) as f64 / samples as f64).to_radians();
                        *p = project(center + V(a.cos() * radius, 0.0, a.sin() * radius)).0;
                    }
                };
                if target.tris.len() > 16_000 {
                    crate::parallel::bands(&mut path, 1, &sample);
                } else {
                    sample(0, &mut path);
                }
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
                if count != 0 {
                    check_copies(item_mesh, points.len().saturating_add(count))?;
                }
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
            check_copies(item_mesh, u_count.saturating_mul(*v_count))?;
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
                        .map_or(0, |s| ((total / s).floor() as usize).saturating_add(1))
                });
                check_copies(item_mesh, n)?;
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
    Ok(copies(item_mesh, points.len(), |i, positions, normals| {
        let (p, n) = points[i];
        let n = if n.len() > 1e-12 { n.unit() } else { V::Y };
        let q = Q::arc(V::Y, n);
        for v in positions {
            *v = q.rot(*v) + p - n * depth;
        }
        for v in normals {
            *v = q.rot(*v);
        }
    })?)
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
