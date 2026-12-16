impl FluidGrid {
    /// Drag nearby air with moving limbs: pushed out ahead, drawn in behind.
    /// The source/sink pair stays local; the projection carries it further out.
    fn entrain(&mut self, dt: f64, cols: &[ActiveCollider], cfg: &Fluid2dConfig) {
        // shortcut: hand-picked coupling rate (1/s), expose in cfg if scenes need tuning.
        const RATE: f64 = 4.0;
        const REST_SPEED2: f64 = 1e-6;
        if !cfg.volumetric || dt <= 0.0 {
            return;
        }
        let n = self.vel_n;
        let cell = self.size_m / n as f64;
        for c in cols {
            let speed2 = c.vx * c.vx + c.vz * c.vz;
            if speed2 <= REST_SPEED2 || !speed2.is_finite() {
                continue;
            }
            let (px, pz) = (c.x - c.vx * dt, c.z - c.vz * dt);
            // Two cells minimum, so limbs thinner than a cell still reach the grid.
            let band = c.r.max(2.0 * cell);
            let reach = c.r + band;
            let span = |a: f64, b: f64, origin: f64| {
                let lo = (a.min(b) - reach - origin) / cell - 0.5;
                let hi = (a.max(b) + reach - origin) / cell + 0.5;
                lo.ceil().clamp(0.0, n as f64) as usize..hi.floor().clamp(0.0, n as f64) as usize
            };
            for y in span(pz, c.z, self.window[1]) {
                let wz = self.window[1] + (y as f64 + 0.5) * cell;
                for x in span(px, c.x, self.window[0]) {
                    let wx = self.window[0] + (x as f64 + 0.5) * cell;
                    let s = ((wx - px) * c.vx + (wz - pz) * c.vz) / (speed2 * dt);
                    let s = s.clamp(0.0, 1.0) * dt;
                    let d = (wx - px - c.vx * s).hypot(wz - pz - c.vz * s);
                    let q = 1.0 - (d - c.r).max(0.0) / band;
                    // Cells inside a solid already carry its velocity.
                    if q <= 0.0 || Self::collider_at(cols, wx, wz).is_some() {
                        continue;
                    }
                    let (ox, oz) = (wx - c.x, wz - c.z);
                    let r = ox.hypot(oz).max(1e-6);
                    let (nx, nz) = (ox / r, oz / r);
                    let idx = y * n + x;
                    let [mut vx, mut vz] = self.vel_hat[idx];
                    // Positive ahead, negative behind. Fill only what wind or flow lacks.
                    let want = c.vx * nx + c.vz * nz;
                    let lack = want - (vx * nx + vz * nz);
                    if lack * want <= 0.0 {
                        continue;
                    }
                    let add = -lack * (-RATE * dt * q * q).exp_m1();
                    vx += nx * add;
                    vz += nz * add;
                    let k = (cfg.max_speed / vx.hypot(vz).max(1e-6)).min(1.0);
                    if vx.is_finite() && vz.is_finite() {
                        self.vel_hat[idx] = [vx * k, vz * k];
                    }
                }
            }
        }
    }
}
