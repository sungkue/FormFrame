// Network topology comes from the rewrite system. Only the continuous
// elevation field is retained for mesh, shadow, erosion and scatter queries.
use super::{SplitMix, fbm2, ridged_fbm2};

const N: usize = 65;
const MID: usize = N / 2;
// B land, W channel, T tributary, H active head. Each head extends away
// from its parent. Requiring clear banks keeps neighbouring gullies apart.
const DRAINAGE: &str = r#"<sequence values="BWTH" origin="True">
  <one in="W/B" out="*/W" symmetry="(y)"/>
  <one in="*BBB/*BBB/WBBB/*BBB/*BBB" out="****/****/*TTH/****/****" symmetry="(x)" steps="13"/>
  <one symmetry="(x)(y)" steps="184">
    <rule in="**B*/THBB/**B*" out="****/*TH*/****"/>
    <rule in="**BB*/THBBB/*BBBB/**BB*" out="*****/*TT**/**TH*/*****"/>
  </one>
  <one in="TTT/BBB/BBB/BBB" out="***/*T*/*H*/***" steps="12"/>
  <one in="**B*/THBB/**B*" out="****/*TH*/****" steps="100"/>
</sequence>"#;

#[derive(Clone, Debug)]
pub(super) struct Landscape {
    heights: Vec<f32>,
    filtered: Vec<f32>,
    lateral: [f64; N],
    axial: [f64; N],
}

impl Landscape {
    pub(super) fn build(seed: f64) -> Result<Self, String> {
        let mut rng = SplitMix::new(seed.to_bits());
        let assets = crate::mjcore::Assets::new(std::path::Path::new("."));
        let mut program = crate::mjcore::Program::load(DRAINAGE, [N, N, 1], &assets)?;
        let channels = &program.run(rng.next_u64() as i32, 384, false)?.grid.state;
        let warp = 150. * rng.f64() + 1.;
        Ok(Self::banks(channels, warp))
    }

    fn banks(channels: &[u8], warp: f64) -> Self {
        let floor = |x: usize, z: usize| {
            0.044 * (1. - z as f32 / (N - 1) as f32) + 0.62 * x.abs_diff(MID) as f32 / MID as f32
        };
        let mut heights = vec![1f32; N * N];
        // A valley floor climbs upstream. The lower envelope of its banks
        // forms divides, with shoulders between tributaries, not isolated cones.
        for (i, &kind) in channels.iter().enumerate() {
            if kind == 0 {
                continue;
            }
            let (cx, cz) = (i % N, i / N);
            let base = floor(cx, cz);
            let slope = if kind == 1 { 0.051 } else { 0.078 };
            let r = ((1. - base) / slope).ceil() as usize;
            for z in cz.saturating_sub(r)..=(cz + r).min(N - 1) {
                let dz = z.abs_diff(cz) as f32;
                for x in cx.saturating_sub(r)..=(cx + r).min(N - 1) {
                    let dx = x.abs_diff(cx) as f32;
                    let h = &mut heights[z * N + x];
                    *h = h.min(base + slope * (dx * dx + dz * dz).sqrt());
                }
            }
        }
        // A broad asymmetric mountain range, with smaller crags only at altitude.
        for (i, h) in heights.iter_mut().enumerate() {
            let x = (i % N) as f64 / MID as f64 - 1.;
            let z = (i / N) as f64 / MID as f64 - 1.;
            let massif = fbm2(x * 2.1 + warp, z * 1.8 - warp);
            let detail = ridged_fbm2(x * 5. - warp, z * 4. + warp);
            let bed = floor(i % N, i / N);
            *h = bed + (*h - bed) * (0.15 + 0.55 * massif + 0.30 * detail) as f32;
        }
        // Blur under-resolved tributaries, preserving the main channel elevation.
        let blur = |src: &[f32], stride: usize| {
            (0..N * N)
                .map(|i| {
                    let at = |k: isize| {
                        let t = (i / stride % N) as isize;
                        let d = (t + k).clamp(0, (N - 1) as isize) - t;
                        src[i.wrapping_add_signed(d * stride as isize)]
                    };
                    (at(-2) + 4. * at(-1) + 6. * at(0) + 4. * at(1) + at(2)) / 16.
                })
                .collect::<Vec<_>>()
        };
        let mut filtered = blur(&blur(&heights, 1), N);
        for i in (MID..N * N).step_by(N) {
            filtered[i] = heights[i];
        }
        // Two separable shears. Axial displacement vanishes on the channel,
        // so every point on its continuous centreline keeps its bed height.
        let coords = |i: usize| i as f64 / MID as f64 - 1.;
        let lateral = std::array::from_fn(|i| {
            0.29 * (fbm2(warp, coords(i) * 2.8 - warp) - fbm2(warp, -warp))
        });
        let axial =
            std::array::from_fn(|i| 0.23 * (fbm2(warp, coords(i) * 3.2 + warp) - fbm2(warp, warp)));
        Self {
            heights,
            filtered,
            lateral,
            axial,
        }
    }

    fn taps(t: f64) -> ([usize; 4], f64) {
        let x = ((1. + t) * MID as f64).clamp(0., (N - 1) as f64);
        let i = (x as usize).min(N - 2);
        (
            [i.saturating_sub(1), i, i + 1, (i + 2).min(N - 1)],
            x - i as f64,
        )
    }

    fn displacement(table: &[f64; N], t: f64) -> f64 {
        let (ids, f) = Self::taps(t);
        Self::cubic(ids.map(|i| table[i]), f)
    }

    fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
        b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
    }

    pub(super) fn sample_filtered(&self, u: f64, v: f64, spacing: f64) -> f64 {
        let x = u + Self::displacement(&self.lateral, v);
        let z = v + (1. - v * v).max(0.) * Self::displacement(&self.axial, x);
        let (cols, tx) = Self::taps(x);
        let (rows, tz) = Self::taps(z);
        let amount = super::smoothstep(0.65, 2.4, spacing * MID as f64);
        // Catmull-Rom interpolation keeps the slope continuous at grid boundaries.
        let interpolate = |h: &[f32]| {
            Self::cubic(
                rows.map(|j| Self::cubic(cols.map(|i| h[j * N + i] as f64), tx)),
                tz,
            )
        };
        let value = if amount <= 0. {
            interpolate(&self.heights)
        } else if amount >= 1. {
            interpolate(&self.filtered)
        } else {
            interpolate(&self.heights) * (1. - amount) + interpolate(&self.filtered) * amount
        };
        value.clamp(0., 1.)
    }
}

#[test]
#[allow(clippy::chunks_exact_to_as_chunks)]
fn watershed_is_seeded_and_open() {
    let a = Landscape::build(22.).unwrap();
    assert_eq!(a.heights, Landscape::build(22.).unwrap().heights);
    assert_ne!(a.heights, Landscape::build(23.).unwrap().heights);
    assert!(
        a.heights
            .chunks_exact(N)
            .all(|row| row.iter().any(|&h| h < 0.08))
    );
    assert!(a.heights.iter().any(|&v| v > 0.65));
    assert!(a.sample_filtered(0., 0., 0.) < 0.08);
    let e = 1e-6;
    for i in 1..N - 1 {
        let u = i as f64 / MID as f64 - 1.;
        let second = a.sample_filtered(u + e, 0.3, 0.) + a.sample_filtered(u - e, 0.3, 0.)
            - 2. * a.sample_filtered(u, 0.3, 0.);
        assert!(second.abs() / e < 0.001);
    }
}

#[test]
fn tributaries_branch_without_joining_neighbouring_basins() {
    let assets = crate::mjcore::Assets::new(std::path::Path::new("."));
    let mut p = crate::mjcore::Program::load(DRAINAGE, [N, N, 1], &assets).unwrap();
    for seed in 0..64 {
        let g = &p.run(seed, 384, false).unwrap().grid.state;
        let banks = Landscape::banks(g, seed as f64);
        assert!((1..N).all(|z| banks.heights[z * N + MID] <= banks.heights[(z - 1) * N + MID]));
        assert!(banks.heights.iter().all(|&v| v < 1.));
        let mut seen = vec![false; N * N];
        let mut groups = 0;
        let mut fork = false;
        for i in 0..g.len() {
            if g[i] < 2 || seen[i] {
                continue;
            }
            groups += 1;
            let mut stack = vec![i];
            seen[i] = true;
            while let Some(j) = stack.pop() {
                let mut degree = 0;
                for k in [j - 1, j + 1, j - N, j + N] {
                    if g[k] >= 2 {
                        degree += 1;
                        if !seen[k] {
                            stack.push(k);
                            seen[k] = true;
                        }
                    }
                }
                fork |= degree >= 3;
            }
        }
        assert_eq!(groups, 13, "seed {seed}");
        assert!(fork, "seed {seed}");
    }
}

#[test]
fn warped_channel_drains_and_distant_detail_is_filtered() {
    let mut sharp = 0.;
    let mut blurred = 0.;
    for seed in 0..64 {
        let a = Landscape::build(seed as f64).unwrap();
        let mut prev = 1.;
        for i in 0..=256 {
            let v = i as f64 / 128. - 1.;
            let u = -Landscape::displacement(&a.lateral, v);
            let h = a.sample_filtered(u, v, v.abs() * 0.08);
            assert!(h <= prev + 1e-6);
            prev = h;
            let variation =
                |s| (a.sample_filtered(0.7, v, s) - a.sample_filtered(0.7, v + 0.01, s)).powi(2);
            sharp += variation(0.);
            blurred += variation(0.08);
        }
    }
    assert!(blurred < sharp);
}
