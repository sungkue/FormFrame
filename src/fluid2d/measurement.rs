#[cfg(test)]
mod height_measurement {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;

    const DT: f64 = 1.0 / 48.0;
    const STEPS: usize = 24;

    fn settings(n: usize, volumetric: bool) -> Fluid2dConfig {
        Fluid2dConfig {
            vel_n: n,
            gas_n: n * 2,
            volumetric,
            ..Fluid2dConfig::default()
        }
    }

    fn body(x: f64, vx: f64) -> ActiveCollider {
        ActiveCollider {
            travel: [0.; 2],
            x,
            z: 0.,
            r: 0.38,
            vx,
            vz: 0.,
            rest_push: 0.,
        }
    }

    fn timed_steps(cfg: &Fluid2dConfig) -> f64 {
        let mut grid = FluidGrid::new(cfg.vel_n, cfg.gas_n, cfg.size_m, cfg.center);
        let a = ActiveVent {
            ax: -1.3,
            az: -0.4,
            bx: -1.3,
            bz: 0.4,
            vx: 1.5,
            vz: 0.1,
            push: 0.45,
            push_steps: 1.,
            radius: 0.44,
            dose: 0.08,
            ha: 0.2,
            hb: 0.65,
            along: 0.,
        };
        let vents = [
            a,
            ActiveVent {
                ax: 1.3,
                bx: 1.3,
                vx: -1.5,
                ..a
            },
        ];
        let mut elapsed = std::time::Duration::ZERO;
        for i in 0..(STEPS + 8) {
            let cols = [body(-0.6 + i as f64 * DT, 1.)];
            let start = Instant::now();
            grid.step(cfg, DT, cfg.center, &vents, &cols, |_| None);
            if i >= 8 {
                elapsed += start.elapsed();
            }
            black_box(&grid);
        }
        elapsed.as_secs_f64() * 1000. / STEPS as f64
    }

    // Signed axial response at fixed world probes. No procedural forcing,
    // vents or background flow. Move by 6 cm in 0.25 s, then stop.
    fn trace(n: usize, volume: bool, jacobi: usize, speed: f64) -> [[f64; 2]; STEPS] {
        let cfg = Fluid2dConfig {
            jacobi,
            swirl: 0.,
            vorticity: 0.,
            ..settings(n, volume)
        };
        let mut grid = FluidGrid::new(n, n * 2, cfg.size_m, cfg.center);
        std::array::from_fn(|i| {
            let moving = i < STEPS / 2;
            let x = speed * DT * (i + 1).min(STEPS / 2) as f64;
            let cols = [body(x, if moving { speed } else { 0. })];
            grid.step(&cfg, DT, cfg.center, &[], &cols, |_| None);
            if speed == 0. {
                assert!(grid.vel.iter().all(|v| *v == [0.; 2]));
            }
            [1.5, 2.5].map(|distance| {
                let (u, v) = grid.uv_of(grid.window, distance, 0.);
                FluidGrid::sample_bilinear_zero(&grid.vel, n, u, v)[0]
            })
        })
    }

    #[test]
    #[ignore = "release benchmark, run alone with --nocapture"]
    #[allow(clippy::needless_range_loop)]
    fn measure_height_flow() {
        for n in [48, 96] {
            let mut ms = [[0.; 7]; 2];
            for i in 0..7 {
                for mode in [i % 2, 1 - i % 2] {
                    ms[mode][i] = timed_steps(&settings(n, mode == 1));
                }
            }
            for series in &mut ms {
                series.sort_by(f64::total_cmp);
            }
            println!(
                "step_ms vel={n} gas={} off={:?} on={:?} median_ratio={:.4}",
                2 * n,
                ms[0],
                ms[1],
                ms[1][3] / ms[0][3]
            );

            // A higher pressure-iteration budget on the same grid is a
            // numerical sensitivity reference, not physical ground truth.
            let k = 256 * (n / 48);
            let reference = trace(n, false, k, 0.24);
            let half = trace(n, false, k / 2, 0.24);
            for volume in [false, true] {
                let jacobi = settings(n, volume).jacobi;
                let control = trace(n, volume, jacobi, 0.);
                let moved = trace(n, volume, jacobi, 0.24);
                for p in 0..2 {
                    let signal: [f64; STEPS] = std::array::from_fn(|i| moved[i][p] - control[i][p]);
                    let rms = |values: &[f64; STEPS]| {
                        (values.iter().map(|v| v * v).sum::<f64>() / STEPS as f64).sqrt()
                    };
                    let target = reference.map(|s| s[p]);
                    let error = rms(&std::array::from_fn(|i| signal[i] - target[i]));
                    let sensitivity = rms(&std::array::from_fn(|i| half[i][p] - target[i]));
                    println!(
                        "probe vel={n} volume={volume} x={}m ref_jacobi={k} rest=0 rmse_mps={error:.7} ref_rms_mps={:.7} half_ref_rmse_mps={sensitivity:.7} trace_mps={signal:.6?} ref_mps={target:.6?}",
                        1.5 + p as f64,
                        rms(&target)
                    );
                    assert!(signal.iter().all(|v| v.is_finite()));
                    assert!(target[..STEPS / 2].iter().sum::<f64>() > 0.);
                    assert!(signal[..STEPS / 2].iter().sum::<f64>() > 0.);
                }
            }
        }
    }
}

#[cfg(test)]
mod height_transport {
    use super::*;

    #[test]
    fn mixing_conserves_both_moments_and_excludes_solids() {
        let mut g = FluidGrid::new(9, 17, 4., [0.; 2]);
        g.bands_tmp.resize(17 * 17, [0.; 4]);
        let centre = 8 * 17 + 8;
        g.gas[centre - 1] = [1., 0.65];
        // Odd grids snap their origin down by half a velocity cell.
        let (x, z) = g.world_of(g.window, 0.5, 0.5);
        let col = ActiveCollider {
            travel: [0.; 2],
            x,
            z,
            r: 0.1,
            vx: 0.,
            vz: 0.,
            rest_push: 0.,
        };
        for _ in 0..20 {
            g.diffuse_gas(0.04, &[col]);
        }
        assert_eq!(g.gas[centre], [0.; 2]);
        assert!(g.gas[centre - 2][0] > 0.);
        for k in 0..2 {
            assert!(g.gas.iter().all(|a| a[k] >= 0.));
            assert!((g.gas.iter().map(|a| a[k]).sum::<f64>() - [1., 0.65][k]).abs() < 1e-10);
        }
    }

    #[test]
    fn layer_mass_and_signed_vertical_motion() {
        let cfg = Fluid2dConfig {
            volumetric: true,
            thin: 0.,
            sink_rate: 0.,
            settle_y: 2.,
            ..Default::default()
        };
        let mut g = FluidGrid::new(8, 16, 4., [0.; 2]);
        let y = volume_centres(&cfg);
        assert!(y.windows(2).all(|a| a[1] > a[0]));
        g.gas.fill([1., f64::from(y[1])]);
        g.gas2.clone_from(&g.gas);
        g.bands.resize(256, [0., 1., 0., 0.]);
        g.bands_tmp.resize(256, [0.; 4]);
        g.air4.resize(64, [1., 0., 0., 0.]);
        g.advance_bands(0.1, &cfg);
        let raised = g.gas[128][1];
        assert!(raised > f64::from(y[1]));
        g.air4.fill([-1., 0., 0., 0.]);
        g.advance_bands(0.1, &cfg);
        assert!(g.gas[128][1] < raised);
        assert!(
            g.bands
                .iter()
                .all(|a| a.iter().all(|m| *m >= 0.) && (a.iter().sum::<f32>() - 1.).abs() < 1e-5)
        );
    }
}

#[test]
#[allow(clippy::needless_range_loop)]
fn solid_body_spin_produces_curl_without_vertical_lift() {
    let mut g = FluidGrid::new(16, 32, 4., [0.; 2]);
    let cfg = Fluid2dConfig {
        volumetric: true,
        ..Default::default()
    };
    g.air4.resize(256, [0.; 4]);
    g.air4_tmp.resize(256, [0.; 4]);
    for i in 0..256 {
        g.vel[i] = [-(i as f64 / 16.).floor() * 0.25, (i % 16) as f64 * 0.25];
    }
    g.advance_air(1. / 48., &cfg);
    let [w, lower, middle, upper] = g.air4[8 * 16 + 8];
    assert_eq!(w, 0.);
    assert!(lower * upper < 0. && middle != upper);
}
