// Strain-driven horizontal fog mixing, include!d by fluid2d.rs.
// Call after maccormack_advect_and_inject_gas, when gas and vel share `window`.
impl FluidGrid {
    /// Conservative explicit diffusion of [mass, mass*height] over `dt` seconds.
    /// K = min(K_MAX, K_REST + MIX_AREA * |S|) in m²/s, |S| = sqrt(2 Sij Sij) in 1/s.
    /// Pure rotation has |S| = 0, so vortex cores only get K_REST.
    fn diffuse_gas(&mut self, dt: f64, cols: &[ActiveCollider]) {
        const K_REST: f64 = 0.0004; // m²/s
        const MIX_AREA: f64 = 0.0006; // m², (mixing length)²
        const K_MAX: f64 = 0.005; // m²/s
        // Outflow per cell is at most 10/3 * 0.12 = 0.4 of its content, so every update is
        // a convex blend: no negative mass, no new extrema, at any dt.
        const MAX_RATE: f64 = 0.12;
        // Forward half of the isotropic 9-point Laplacian; each pair is visited once.
        const PAIRS: [(isize, usize, f64); 4] = [
            (1, 0, 2.0 / 3.0),
            (0, 1, 2.0 / 3.0),
            (1, 1, 1.0 / 6.0),
            (-1, 1, 1.0 / 6.0),
        ];
        // K on the velocity grid. vel2 is scratch here: the next step rewrites it before reading.
        let vn = self.vel_n;
        let inv2h = vn as f64 / (2.0 * self.size_m);
        for y in 0..vn {
            for x in 0..vn {
                let (ix, iy) = (x as isize, y as isize);
                let l = Self::texel_clamped(&self.vel, vn, ix - 1, iy);
                let r = Self::texel_clamped(&self.vel, vn, ix + 1, iy);
                let d = Self::texel_clamped(&self.vel, vn, ix, iy - 1);
                let u = Self::texel_clamped(&self.vel, vn, ix, iy + 1);
                let sxx = (r[0] - l[0]) * inv2h;
                let szz = (u[1] - d[1]) * inv2h;
                let shear = (u[0] - d[0] + r[1] - l[1]) * inv2h;
                let strain = (2.0 * (sxx * sxx + szz * szz) + shear * shear).sqrt();
                self.vel2[y * vn + x] = [(K_REST + MIX_AREA * strain).min(K_MAX), 0.0];
            }
        }
        // K at gas centres. gas_hat is scratch for the same reason.
        let n = self.gas_n;
        for y in 0..n {
            let v = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let u = (x as f64 + 0.5) / n as f64;
                let i = y * n + x;
                let (wx, wz) = self.world_of(self.window, u, v);
                self.bands_tmp[i][0] = if Self::collider_at(cols, wx, wz).is_some() {
                    -1.0
                } else {
                    self.vel2[((v * vn as f64) as usize) * vn + (u * vn as f64) as usize][0] as f32
                };
            }
        }

        let h = self.size_m / n as f64;
        let per_h2 = dt / (h * h);
        self.gas_hat.copy_from_slice(&self.gas);
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                for (dx, dy, weight) in PAIRS {
                    let (nx, ny) = (x as isize + dx, y + dy);
                    if nx < 0 || nx >= n as isize || ny >= n {
                        continue; // zero flux through the window edge
                    }
                    let j = ny * n + nx as usize;
                    if self.bands_tmp[i][0] < 0. || self.bands_tmp[j][0] < 0. {
                        continue;
                    }
                    if self.gas[i][0] == 0. && self.gas[j][0] == 0. {
                        continue;
                    }
                    let k = 0.5 * f64::from(self.bands_tmp[i][0] + self.bands_tmp[j][0]);
                    let rate = weight * (k * per_h2).min(MAX_RATE);
                    for c in 0..2 {
                        let flux = rate * (self.gas[j][c] - self.gas[i][c]);
                        self.gas_hat[i][c] += flux;
                        self.gas_hat[j][c] -= flux;
                    }
                }
            }
        }
        std::mem::swap(&mut self.gas, &mut self.gas_hat);
    }
}
