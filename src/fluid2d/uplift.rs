// Included by fluid2d.rs. air4 = [w (m/s), psi1, psi2, psi3 (m^2/s)], ported from mist.comp passes 1 and 5.

/// Horizontal speed of each height band relative to the solved layer.
const AIR_TRACE: [f64; 3] = [0.55, 1.0, 1.35];
/// Signed share of the shear vorticity that each height band receives.
const AIR_SHEAR: [f64; 3] = [-0.5, 0.1, 0.5];

/// Bilinear fetch at texel coordinates (cell centres at integers); still air outside the window.
#[inline]
fn air_sample(buf: &[[f32; 4]], n: usize, tx: f64, ty: f64) -> [f64; 4] {
    let edge = n as f64 - 0.5;
    if !(-0.5..=edge).contains(&tx) || !(-0.5..=edge).contains(&ty) {
        return [0.0; 4];
    }
    let last = n as f64 - 1.0;
    let (tx, ty) = (tx.clamp(0.0, last), ty.clamp(0.0, last));
    let (x0, y0) = (tx as usize, ty as usize);
    let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
    let (fx, fy) = (tx - x0 as f64, ty - y0 as f64);
    let (a, b) = (&buf[y0 * n + x0], &buf[y0 * n + x1]);
    let (c, d) = (&buf[y1 * n + x0], &buf[y1 * n + x1]);
    let mut out = [0.0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        let lo = f64::from(a[k]) + f64::from(b[k] - a[k]) * fx;
        let hi = f64::from(c[k]) + f64::from(d[k] - c[k]) * fx;
        *o = lo + (hi - lo) * fy;
    }
    out
}

impl FluidGrid {
    /// Advances vertical velocity and the three height-band stream functions.
    /// Runs after `project_hat_to_vel`: `div` must still hold the pre-projection divergence.
    fn advance_air(&mut self, dt: f64, cfg: &Fluid2dConfig) {
        if !cfg.volumetric {
            return;
        }
        let n = self.vel_n;
        let h = self.size_m / n as f64;
        let h2 = h * h;
        let inv2h = 0.5 / h;
        let to_cells = dt / h;
        // Cells the window moved since the last step.
        let move_x = (self.window[0] - self.was_window[0]) / h;
        let move_z = (self.window[1] - self.was_window[1]) / h;

        // Transport. A band's own curl never moves its psi, so only the carrier wind appears here.
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                let (sx, sz) = (self.vel[i][0] * to_cells, self.vel[i][1] * to_cells);
                let (px, pz) = (x as f64 + move_x, y as f64 + move_z);
                let [low, mid, high] =
                    AIR_TRACE.map(|k| air_sample(&self.air4, n, px - sx * k, pz - sz * k));
                self.air4_tmp[i] = [mid[0] as f32, low[1] as f32, mid[2] as f32, high[3] as f32];
            }
        }

        // Sources, smoothing and damping.
        let blend = (0.8 * dt / h2).min(1.0);
        let rim = (0.1 * self.size_m).min(0.9);
        let pad = |c: usize| {
            let c = c as f64 + 0.5;
            smoothstep(0.0, rim, c.min(n as f64 - c) * h)
        };
        for y in 0..n {
            let (ym, yp) = (y.saturating_sub(1), (y + 1).min(n - 1));
            let pad_z = pad(y);
            for x in 0..n {
                let (xm, xp) = (x.saturating_sub(1), (x + 1).min(n - 1));
                let i = y * n + x;
                let (l, r) = (y * n + xm, y * n + xp);
                let (d, u) = (ym * n + x, yp * n + x);
                let vel = &self.vel;
                let spin = (vel[r][1] - vel[l][1] - vel[u][0] + vel[d][0]) * inv2h;
                let air = &self.air4_tmp;

                // Damped Jacobi step of -lap(psi) = c * shear. The air above is taken at rest, so shear = -spin.
                let keep = (-dt * (0.7 + 30.0 * (1.0 - pad(x) * pad_z))).exp();
                let mut next = [0.0f64; 4];
                #[allow(clippy::needless_range_loop)]
                for k in 0..3 {
                    let c = k + 1;
                    let near = 0.25
                        * (f64::from(air[l][c])
                            + f64::from(air[r][c])
                            + f64::from(air[d][c])
                            + f64::from(air[u][c]));
                    let goal = near - 0.25 * h2 * spin * AIR_SHEAR[k];
                    let here = f64::from(air[i][c]);
                    next[c] = (here + (goal - here) * blend) * keep;
                }

                // A rigidly rotating patch has curl but no strain. Only the
                // symmetric shear produces unresolved mixing. Scale the rate
                // by the local velocity difference (1/s * m/s -> m/s²).
                let shear = (vel[r][1] - vel[l][1] + vel[u][0] - vel[d][0]) * inv2h;
                let stretch = (vel[r][0] - vel[l][0] - vel[u][1] + vel[d][1]) * inv2h;
                let strain2 = shear * shear + stretch * stretch;
                let speed_jump = (h * strain2.sqrt()).min(cfg.max_speed.max(0.));
                let force = -self.div[i] * (h * self.div[i].abs()).min(cfg.max_speed.max(0.))
                    + 0.12 * speed_jump * strain2.sqrt();
                let free = f64::from(air[i][0]) + dt * force;
                next[0] = free / (1.0 + dt * (1.5 + free.abs()));

                self.air4[i] = if next.iter().all(|v| v.is_finite()) {
                    next.map(|v| v as f32)
                } else {
                    [0.0; 4]
                };
            }
        }
    }
}
