mod calibrate;
mod fit;
mod hull;
mod mask;
mod parts;
mod raster;
mod report;
mod solver;
mod stabilize;
pub use calibrate::calibrate;
pub use fit::fit;
pub(crate) use mask::{
    Reference, calibration, dist_map_wh, foreground, iou, packed, pyramid, raster,
};
pub use parts::Anatomy;
pub use report::Report;
#[cfg(test)]
mod tests {
    use crate::{json::*, math::*, model::*};

    use super::fit::proxy;
    use super::mask::*;
    #[test]
    fn robust_panel_downweights_outlier() {
        assert_eq!(
            super::report::reliability(&[0.91, 0.93, 0.2], true),
            [1., 1., 0.25]
        );
        assert_eq!(super::report::reliability(&[0.9, 0.1], true), [1., 1.]);
    }
    #[test]
    fn centroid_shift_and_pyramid_validation() {
        let mut a = vec![0; 32 * 32];
        let mut b = a.clone();
        a[10 * 32 + 12] = 1;
        b[8 * 32 + 15] = 1;
        assert_eq!(shift(&packed(&a), &packed(&b), 32, (0.5, 0.25)), [-6., 8.]);
        assert_eq!(
            pyramid(&obj([("work_size", num(512))])).unwrap(),
            [96, 256, 512]
        );
        assert_eq!(
            pyramid(&obj([("pyramid", arr([num(96), num(1024)]))])).unwrap(),
            [96, 1024]
        );
        for invalid in [vec![], vec![31], vec![32768], vec![96, 96], vec![256, 96]] {
            assert!(pyramid(&obj([("pyramid", arr(invalid.into_iter().map(num)))])).is_err())
        }
    }
    #[test]
    fn dense_proxy_three_panel_raster() {
        let side = 81usize;
        let verts = (0..side * side)
            .map(|i| V((i % side) as f64, (i / side) as f64, 0.))
            .collect::<Vec<_>>();
        let mut triangles = vec![];
        for y in 0..side - 1 {
            for x in 0..side - 1 {
                let i = y * side + x;
                triangles.extend([[i, i + 1, i + side], [i + 1, i + side + 1, i + side]]);
            }
        }
        let original = Mesh {
            weights: vec![vec![(0, 1.)]; verts.len()],
            binds: vec![(0, Tr::default().mat())],
            node: 0,
            verts,
            triangles,
            defaults: vec![],
            targets: vec![],
            normals: vec![],
            colors: vec![],
            shell_mask: vec![],
            uv: vec![],
            material: None,
            double_sided: false,
        };
        let reduced = proxy(&original, 2500);
        assert!(reduced.triangles.len() <= 2500);
        let world = World {
            nodes: vec![Tr::default().mat()],
            ..Default::default()
        };
        let project = |x: f64| [[x, 0., 0., 5.], [0., 1., 0., 5.], [0., 0., 0., 1.]];
        let view = [project(0.4), project(0.7), project(1.)];
        let render = |mesh: &Mesh| {
            let verts = [mesh.skin(&world)];
            view.map(|p| raster(std::slice::from_ref(mesh), &verts, &p, 96, [0, 0, 96, 96]))
        };
        let reference = render(&original);
        for (expected, actual) in reference.iter().zip(render(&reduced)) {
            assert!(iou(&packed(expected), &packed(&actual)) > 0.95);
        }
        let targets = reference.each_ref().map(|m| Target::new(&packed(m), 96));
        let timer = std::time::Instant::now();
        for _ in 0..100 {
            let masks = render(&reduced);
            for (mask, target) in masks.iter().zip(&targets) {
                std::hint::black_box(target.score(mask, 96));
            }
        }
        println!(
            "Three 96px panels, {} -> {} triangles, mean {:.3} ms (skin, raster, IoU and Chamfer)",
            original.triangles.len(),
            reduced.triangles.len(),
            timer.elapsed().as_secs_f64() * 10.
        );
    }
    #[test]
    fn chamfer_and_iou_metrics() {
        let mut a = vec![0; 64];
        a[18] = 1;
        let target = Target::new(&packed(&a), 8);
        assert_eq!(target.dist[36], 4);
        assert_eq!(target.score(&a, 8), 1.);
        let mut b = vec![0; 64];
        b[19] = 1;
        assert_eq!(iou(&packed(&a), &packed(&b)), 0.);
        let near = target.score(&b, 8);
        b[19] = 0;
        b[36] = 1;
        assert!(near > target.score(&b, 8));
        b[18] = 1;
        assert_eq!(iou(&packed(&a), &packed(&b)), 0.5);
    }
}
