use super::FluidGrid;

impl FluidGrid {
    /// Overwrites the pressure guess with a 4x4-block coarse solve of div(vel_hat).
    /// Jacobi alone carries pressure one cell per sweep; this supplies the far field.
    /// `p` is a velocity potential (dt * P / rho), so no dt appears here. Rebuilding it
    /// each step also drops guesses left over from another dt or window position.
    pub(super) fn seed_pressure(&mut self, solid: &[bool]) {
        let n = self.vel_n;
        if n < 4 {
            self.p.fill(0.);
            return;
        }
        let m = n.div_ceil(4);
        let half_h = 0.5 * self.size_m / n as f64;
        let width = |i: usize| (n - 4 * i).min(4) as f64;
        // Finite volumes: sum div * h^2 per block, and conductance over open faces only.
        // Reuse the corrected wind scratch until the next advection pass.
        let len = m * m;
        let tmp = self.vel2.as_flattened_mut();
        let (rhs, tmp) = tmp.split_at_mut(len);
        let (diag, tmp) = tmp.split_at_mut(len);
        let (gx, tmp) = tmp.split_at_mut(len);
        let (gy, tmp) = tmp.split_at_mut(len);
        let c = &mut tmp[..len];
        rhs.fill(0.);
        diag.fill(0.);
        gx.fill(0.);
        gy.fill(0.);
        c.fill(0.);
        for y in 0..n {
            for x in 0..n {
                let idx = y * n + x;
                if solid[idx] {
                    continue;
                }
                let b = y / 4 * m + x / 4;
                rhs[b] += self.div[idx] * (4.0 * half_h * half_h);
                for (a, g, fine, coarse) in [(x, &mut *gx, 1, 1), (y, &mut *gy, n, m)] {
                    let w = width(a / 4);
                    // The fine solver holds p = 0 one cell outside the window.
                    let edges = usize::from(a == 0) + usize::from(a + 1 == n);
                    diag[b] += edges as f64 / (0.5 * w + 0.5);
                    if a % 4 == 3 && a + 1 < n && !solid[idx + fine] {
                        let k = 2.0 / (w + width(a / 4 + 1));
                        g[b] += k;
                        diag[b] += k;
                        diag[b + coarse] += k;
                    }
                }
            }
        }

        let omega = 2.0 / (1.0 + (std::f64::consts::PI / (m + 1) as f64).sin());

        for _ in 0..2 * m {
            for b in (0..m * m).filter(|&b| diag[b] > 0.0) {
                let (i, j) = (b % m, b / m);
                let mut s = -rhs[b];
                s += if i > 0 { gx[b - 1] * c[b - 1] } else { 0.0 };
                s += if i + 1 < m { gx[b] * c[b + 1] } else { 0.0 };
                s += if j > 0 { gy[b - m] * c[b - m] } else { 0.0 };
                s += if j + 1 < m { gy[b] * c[b + m] } else { 0.0 };
                c[b] += omega * (s / diag[b] - c[b]);
            }
        }

        // Bilinear prolongation. Solid blocks are skipped; the -0.6 ghost puts p = 0 at cell -1.
        // shortcut: assumes full edge blocks, refine if vel_n % 4 != 0 shows an edge seam.
        let axis = |x: usize| {
            let t = (x as f64 + 0.5) / 4.0 - 0.5;
            let i = t.floor();
            [(i, 1.0 - (t - i)), (i + 1.0, t - i)].map(|(i, w)| {
                let k = i.clamp(0.0, (m - 1) as f64);
                (k as usize, w, if k == i { 1.0 } else { -0.6 })
            })
        };
        for (idx, p) in self.p.iter_mut().enumerate() {
            let (mut sum, mut weight) = (0.0, 0.0);
            for (j, wy, sy) in axis(idx / n) {
                for (i, wx, sx) in axis(idx % n) {
                    if diag[j * m + i] > 0.0 {
                        sum += wx * wy * sx * sy * c[j * m + i];
                        weight += wx * wy;
                    }
                }
            }
            *p = if weight > 0.0 { sum / weight } else { 0.0 };
        }
    }
}
