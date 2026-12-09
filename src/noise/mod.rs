//! Deterministic, composable noise. Coordinates are in lattice units.
mod primitives;
#[cfg(test)]
mod tests;
/// GLSL 330 functions matching the CPU lattice noise.
pub const GLSL: &str = include_str!("noise.glsl");
pub use primitives::CellularReturn;

/// A noise graph. Value, Perlin, OpenSimplex2 and CellValue are approximately [-1, 1].
/// Cellular distances are nonnegative. Jitter must be in 0..=1; fractals
/// require at least one octave and nonnegative gain. Coordinates must be finite
/// and within the i32 lattice range. Ridged ranges depend on offset and weighting.
#[derive(Clone, Debug)]
pub enum Node {
    OpenSimplex2,
    Perlin,
    Value,
    Cellular {
        mode: CellularReturn,
        jitter: f64,
    },
    Fbm {
        source: Box<Node>,
        octaves: u32,
        lacunarity: f64,
        gain: f64,
    },
    Ridged {
        source: Box<Node>,
        octaves: u32,
        lacunarity: f64,
        gain: f64,
        offset: f64,
        weighting: f64,
    },
    Billow {
        source: Box<Node>,
        octaves: u32,
        lacunarity: f64,
        gain: f64,
    },
    DomainWarp {
        source: Box<Node>,
        warp: Box<Node>,
        steps: u32,
        amplitude: f64,
    },
    Scale {
        source: Box<Node>,
        frequency: f64,
    },
}
impl Node {
    /// Evaluate a 2D point.
    pub fn eval2(&self, seed: u32, p: [f64; 2]) -> f64 {
        self.eval(seed, [p[0], p[1], 0.0], 2)
    }
    /// Evaluate a 3D point.
    pub fn eval3(&self, seed: u32, p: [f64; 3]) -> f64 {
        self.eval(seed, p, 3)
    }
    fn eval(&self, seed: u32, mut p: [f64; 3], dim: usize) -> f64 {
        match self {
            Self::Value => primitives::lattice(seed, p, dim, false),
            Self::Perlin => primitives::lattice(seed, p, dim, true),
            Self::OpenSimplex2 => primitives::simplex(seed, p, dim),
            Self::Cellular { mode, jitter } => primitives::cellular(seed, p, dim, *jitter, *mode),
            Self::Scale { source, frequency } => {
                for x in &mut p {
                    *x *= frequency;
                }
                source.eval(seed, p, dim)
            }
            Self::DomainWarp {
                source,
                warp,
                steps,
                amplitude,
            } => {
                for step in 0..*steps {
                    let mut delta = [0.0; 3];
                    for (i, d) in delta.iter_mut().enumerate().take(dim) {
                        *d = warp.eval(
                            seed.wrapping_add(step.wrapping_mul(3))
                                .wrapping_add(i as u32 + 1),
                            p,
                            dim,
                        ) * amplitude;
                    }
                    for i in 0..dim {
                        p[i] += delta[i];
                    }
                }
                source.eval(seed, p, dim)
            }
            Self::Fbm {
                source,
                octaves,
                lacunarity,
                gain,
            }
            | Self::Billow {
                source,
                octaves,
                lacunarity,
                gain,
            }
            | Self::Ridged {
                source,
                octaves,
                lacunarity,
                gain,
                ..
            } => {
                let (mut sum, mut norm, mut amp, mut weight) = (0.0, 0.0, 1.0, 1.0);
                for i in 0..*octaves {
                    let v = source.eval(seed.wrapping_add(i), p, dim);
                    let v = match self {
                        Self::Billow { .. } => 2.0 * v.abs() - 1.0,
                        Self::Ridged {
                            offset, weighting, ..
                        } => {
                            let ridge = (offset - v.abs()).max(0.0).powi(2) * weight;
                            weight = (ridge * weighting).clamp(0.0, 1.0);
                            2.0 * ridge - 1.0
                        }
                        _ => v,
                    };
                    sum += v * amp;
                    norm += amp;
                    amp *= gain;
                    for x in &mut p {
                        *x *= lacunarity;
                    }
                }
                if norm == 0.0 { 0.0 } else { sum / norm }
            }
        }
    }
    /// Evaluate points in parallel while retaining input order.
    pub fn eval3_batch(&self, seed: u32, points: &[[f64; 3]]) -> Vec<f64> {
        if points.is_empty() {
            return Vec::new();
        }
        let mut out = vec![0.0; points.len()];
        let lanes = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(points.len());
        let chunk = points.len().div_ceil(lanes);
        std::thread::scope(|s| {
            for (o, p) in out.chunks_mut(chunk).zip(points.chunks(chunk)) {
                s.spawn(move || {
                    for (v, &p) in o.iter_mut().zip(p) {
                        *v = self.eval3(seed, p);
                    }
                });
            }
        });
        out
    }
    /// Curl of three independently seeded scalar potentials; epsilon must be positive.
    pub fn curl3(&self, seed: u32, p: [f64; 3], epsilon: f64) -> [f64; 3] {
        let derivative = |component: u32, axis: usize| {
            let mut a = p;
            let mut b = p;
            a[axis] += epsilon;
            b[axis] -= epsilon;
            (self.eval3(seed.wrapping_add(component), a)
                - self.eval3(seed.wrapping_add(component), b))
                / (2.0 * epsilon)
        };
        [
            derivative(2, 1) - derivative(1, 2),
            derivative(0, 2) - derivative(2, 0),
            derivative(1, 0) - derivative(0, 1),
        ]
    }
}
