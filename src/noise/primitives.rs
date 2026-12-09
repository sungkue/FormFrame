/// Cellular Euclidean distance or the nearest cell's signed value.
#[derive(Clone, Copy, Debug)]
pub enum CellularReturn {
    F1,
    F2,
    F2MinusF1,
    CellValue,
}
fn hash(seed: u32, c: [i32; 3]) -> u32 {
    let mut h = seed
        ^ (c[0] as u32).wrapping_mul(0x8da6b343)
        ^ (c[1] as u32).wrapping_mul(0xd8163841)
        ^ (c[2] as u32).wrapping_mul(0xcb1ab31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^ (h >> 16)
}
fn value(h: u32) -> f64 {
    (h >> 8) as f64 / 8388607.5 - 1.0
}
fn grad(h: u32, d: [f64; 3], dim: usize) -> f64 {
    if dim == 2 {
        let a = match h & 7 {
            0 => [1., 0.],
            1 => [-1., 0.],
            2 => [0., 1.],
            3 => [0., -1.],
            4 => [
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            5 => [
                -std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            6 => [
                std::f64::consts::FRAC_1_SQRT_2,
                -std::f64::consts::FRAC_1_SQRT_2,
            ],
            _ => [
                -std::f64::consts::FRAC_1_SQRT_2,
                -std::f64::consts::FRAC_1_SQRT_2,
            ],
        };
        a[0] * d[0] + a[1] * d[1]
    } else {
        let h = h % 12;
        let s = if h & 1 == 0 { 1. } else { -1. };
        let t = if h & 2 == 0 { 1. } else { -1. };
        if h < 4 {
            (s * d[0] + t * d[1]) * std::f64::consts::FRAC_1_SQRT_2
        } else if h < 8 {
            (s * d[0] + t * d[2]) * std::f64::consts::FRAC_1_SQRT_2
        } else {
            (s * d[1] + t * d[2]) * std::f64::consts::FRAC_1_SQRT_2
        }
    }
}
pub fn lattice(seed: u32, p: [f64; 3], dim: usize, gradient: bool) -> f64 {
    let mut base = [0; 3];
    let mut f = [0.; 3];
    let mut w = [0.; 3];
    for i in 0..dim {
        base[i] = p[i].floor() as i32;
        f[i] = p[i] - base[i] as f64;
        w[i] = f[i] * f[i] * f[i] * (f[i] * (f[i] * 6. - 15.) + 10.);
    }
    let mut out = 0.;
    for z in 0..if dim == 3 { 2 } else { 1 } {
        for y in 0..2 {
            for x in 0..2 {
                let o = [x, y, z];
                let mut c = base;
                let mut d = f;
                let mut weight = 1.;
                for i in 0..dim {
                    c[i] = c[i].wrapping_add(o[i]);
                    d[i] -= o[i] as f64;
                    weight *= if o[i] == 0 { 1. - w[i] } else { w[i] };
                }
                let h = hash(seed, c);
                out += weight * if gradient { grad(h, d, dim) } else { value(h) };
            }
        }
    }
    out
}
// Skewed triangular lattice in 2D and two rotated cubic lattices (BCC) in 3D.
pub fn simplex(seed: u32, p: [f64; 3], dim: usize) -> f64 {
    if dim == 2 {
        let skew = (p[0] + p[1]) * 0.366025403784439;
        let i = (p[0] + skew).floor() as i32;
        let j = (p[1] + skew).floor() as i32;
        let t = (i as f64 + j as f64) * 0.21132486540518713;
        let x = p[0] - i as f64 + t;
        let y = p[1] - j as f64 + t;
        let (a, b) = if x > y { (1, 0) } else { (0, 1) };
        let mut sum = 0.;
        for (ox, oy) in [(0, 0), (a, b), (1, 1)] {
            let t = (ox + oy) as f64 * 0.21132486540518713;
            let d = [x - ox as f64 + t, y - oy as f64 + t, 0.];
            let r = 0.5 - d[0] * d[0] - d[1] * d[1];
            if r > 0. {
                sum += r.powi(4)
                    * grad(
                        hash(seed, [i.wrapping_add(ox), j.wrapping_add(oy), 0]),
                        d,
                        2,
                    );
            }
        }
        sum * 70.
    } else {
        let r = (p[0] + p[1] + p[2]) * 2. / 3.;
        let q = [r - p[0], r - p[1], r - p[2]];
        let mut sum = 0.;
        for lattice in 0..2 {
            let shift = lattice as f64 * 0.5;
            let base = [
                (q[0] - shift).floor() as i32,
                (q[1] - shift).floor() as i32,
                (q[2] - shift).floor() as i32,
            ];
            for z in 0..2 {
                for y in 0..2 {
                    for x in 0..2 {
                        let c = [
                            base[0].wrapping_add(x),
                            base[1].wrapping_add(y),
                            base[2].wrapping_add(z),
                        ];
                        let d = [
                            q[0] - c[0] as f64 - shift,
                            q[1] - c[1] as f64 - shift,
                            q[2] - c[2] as f64 - shift,
                        ];
                        let a = 0.6 - d.iter().map(|v| v * v).sum::<f64>();
                        if a > 0. {
                            sum += a.powi(4) * grad(hash(seed.wrapping_add(lattice), c), d, 3);
                        }
                    }
                }
            }
        }
        sum * 16.
    }
}
/// Jitter is constrained to 0..=1; each feature stays in its own cell.
pub fn cellular(seed: u32, p: [f64; 3], dim: usize, jitter: f64, mode: CellularReturn) -> f64 {
    let base = [
        p[0].floor() as i32,
        p[1].floor() as i32,
        if dim == 3 { p[2].floor() as i32 } else { 0 },
    ];
    let mut first = f64::INFINITY;
    let mut second = f64::INFINITY;
    let mut cell = 0.;
    for z in if dim == 3 { -3..=3 } else { 0..=0 } {
        for y in -3..=3 {
            for x in -3..=3 {
                let c = [
                    base[0].wrapping_add(x),
                    base[1].wrapping_add(y),
                    base[2].wrapping_add(z),
                ];
                let h = hash(seed, c);
                let mut dist = 0.;
                for axis in 0..dim {
                    let v = value(hash(h, [axis as i32, 0, 0]));
                    let d = c[axis] as f64 + 0.5 + 0.5 * jitter * v - p[axis];
                    dist += d * d;
                }
                if dist < first {
                    second = first;
                    first = dist;
                    cell = value(h);
                } else if dist < second {
                    second = dist;
                }
            }
        }
    }
    match mode {
        CellularReturn::F1 => first.sqrt(),
        CellularReturn::F2 => second.sqrt(),
        CellularReturn::F2MinusF1 => second.sqrt() - first.sqrt(),
        CellularReturn::CellValue => cell,
    }
}
