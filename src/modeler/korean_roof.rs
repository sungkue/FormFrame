//! Low domestic roofs. The ridge runs along X and the yard faces +Z.
use super::{Frame, R, Roof, V};

const WOOD: u32 = 0x694932;

fn hand(seed: u32, i: usize) -> f64 {
    let n = seed.wrapping_add((i as u32).wrapping_mul(0x9e3779b9));
    ((n ^ (n >> 16)).wrapping_mul(0x7feb352d) >> 16) as f64 / 65535. - 0.5
}

impl Frame {
    pub(super) fn roof(
        &mut self,
        eave: V,
        w: f64,
        d: f64,
        rise: f64,
        kind: Roof,
        seed: u32,
    ) -> R<()> {
        // Set the ceiling back from the drip line, leaving the rafter tails exposed.
        self.block(
            eave - V::Y * 0.046,
            [2. * w - 0.60, 0.086, 2. * d - 0.60],
            WOOD,
        )?;
        if kind == Roof::Straw {
            return self.thatch(eave, w, d, rise, seed);
        }
        let tile = kind == Roof::Tile;
        let bark = kind == Roof::Bark;
        let colors = if tile {
            [0x53565a, 0x515357, 0x4c5054, 0x56595c]
        } else if bark {
            [0x67503e, 0x775b44, 0x715842, 0x5f4a3b]
        } else {
            [0x85715b, 0x94816a, 0x786b59, 0x8e795d]
        };
        let cap = if tile { 0x3f4144 } else { 0x5b4430 };
        let cols = (2. * w
            / if tile {
                0.205
            } else if bark {
                0.38
            } else {
                0.295
            })
        .round() as usize;
        let steps = if tile {
            8
        } else if bark {
            4
        } else {
            6
        };
        let pitch = 2. * w / cols as f64;
        let sweep = if tile {
            0.155 + 0.05 * hand(seed, 0)
        } else {
            0.038
        };
        for s in [-1., 1.] {
            // The tile pans and raised seams are one continuous surface.
            let p = |x: f64, t: f64| {
                eave + V(
                    s * x,
                    rise * (1. - t) * (1. - if tile { 0.32 * t } else { 0. })
                        + sweep * (x / w).powi(2) * (0.33 + 0.67 * t),
                    s * t * (d + 0.09 * (x / w).powi(2)),
                )
            };
            for j in 0..steps {
                let t = j as f64 / steps as f64;
                let u = (j + 1) as f64 / steps as f64;
                let mut x = -w;
                for i in 0..cols {
                    let next = if i + 1 == cols {
                        w
                    } else {
                        x + pitch
                            + if !tile && i == 0 && j % 2 == 1 {
                                pitch * 0.38
                            } else {
                                0.
                            }
                    };
                    let hash = seed
                        .wrapping_add((i + 37 * j) as u32)
                        .wrapping_mul(0x9e3779b9);
                    let cut = hand(seed, i + 41 * j);
                    let lip = if tile { 0.015 } else { 0.036 + 0.024 * cut };
                    let section = |at: f64, level: f64| {
                        let profile: &[(f64, f64)] = if tile {
                            &[
                                (0., 0.049),
                                (0.12, 0.033),
                                (0.18, 0.008),
                                (0.5, 0.),
                                (0.82, 0.008),
                                (0.88, 0.033),
                                (1., 0.049),
                            ]
                        } else {
                            &[(0., 0.), (0.035, 0.012), (0.94, 0.012), (1., 0.)]
                        };
                        profile
                            .iter()
                            .map(|&(f, h)| {
                                let mut v = p(x + (next - x) * f, at) + V::Y * (h + level);
                                if !tile && at == u {
                                    v.2 += s * (0.026 + 0.048 * cut + 0.008 * f);
                                }
                                v
                            })
                            .collect::<Vec<_>>()
                    };
                    self.patch(
                        &[
                            section(t, 0.),
                            section(u, lip),
                            section(u, if j + 1 == steps { -0.095 } else { 0. }),
                        ],
                        colors[(hash >> 30) as usize],
                    )?;
                    if tile && j + 1 == steps && i > 0 {
                        let tip = p(x, 1.) + V::Y * 0.019;
                        self.rod(
                            tip - V(0., 0., s * 0.056),
                            tip + V(0., 0., s * 0.031),
                            0.058,
                            cap,
                        )?;
                    }
                    x = next;
                }
                for edge in [-w, w] {
                    self.beam(
                        p(edge, t) - V::Y * 0.044,
                        p(edge, u) - V::Y * 0.044,
                        0.119,
                        WOOD,
                    )?;
                }
            }
            // Solid earthen gable under each verge. Stop just shy of the apex
            // so the ridge cap closes the narrow end without a degenerate row.
            let mut rows = Vec::new();
            for j in 0..=steps {
                let t = (j as f64 / steps as f64).max(0.008);
                let a = p(w - 0.27, t);
                rows.push(vec![a, V(a.0, a.1, 2. * eave.2 - a.2)]);
            }
            let mut base = rows.last().unwrap().clone();
            for corner in &mut base {
                corner.1 = eave.1 - 0.024;
            }
            rows.push(base);
            self.patch(&rows, 0xc4ac87)?;
            let gable = eave + V(s * (w - 0.22), 0., 0.);
            self.beam(gable - V(0., 0., d), gable + V(0., 0., d), 0.125, WOOD)?;
            for t in [-0.55_f64, 0., 0.55] {
                let foot = gable + V(0., 0., t * d);
                self.beam(foot, V(foot.0, p(w - 0.22, t.abs()).1, foot.2), 0.094, WOOD)?;
            }
            let n = (w * 8.).round() as usize;
            let fascia = |x| p(x, 1.) - V::Y * 0.088;
            for k in 0..n {
                let x = (2. * k as f64 / n as f64 - 1.) * w;
                self.beam(fascia(x), fascia(x + 2. * w / n as f64), 0.083, WOOD)?;
                let mid = x + w / n as f64;
                self.rod(
                    p(mid, 0.66) - V::Y * 0.118,
                    fascia(mid) + V(0., -0.054, 0.024 * s),
                    0.048,
                    0x996e48,
                )?;
            }
            if !tile {
                // Korean split shakes and bark are held down with logs and stones.
                for t in [0.31, 0.72] {
                    self.rod(
                        p(-w + 0.04, t) + V::Y * 0.059,
                        p(w - 0.04, t) + V::Y * 0.059,
                        0.047,
                        WOOD,
                    )?;
                    let count = (w * 1.6).ceil() as usize;
                    for i in 0..count {
                        let drift = hand(seed, i + (t * 100.) as usize);
                        let x = w * ((i as f64 + 0.5 + 0.53 * drift) * 2. / count as f64 - 1.);
                        let at = p(x, t + (0.165 + 0.052 * drift) / d);
                        self.stone(
                            at + V::Y * 0.078,
                            [0.165 + 0.082 * drift, 0.088, 0.132 + 0.044 * drift],
                            if i % 2 == 0 { 0x857f72 } else { 0x999083 },
                        )?;
                    }
                }
            }
        }
        let crest = |u: f64| eave + V(w * u, rise + 0.03 + 0.33 * sweep * u * u, 0.);
        for j in -6..6 {
            let a = crest(j as f64 / 6.);
            let b = crest((j + 1) as f64 / 6.);
            self.rod(a, b, if tile { 0.094 } else { 0.071 }, cap)?;
            if tile {
                self.rod(a + V::Y * 0.080, b + V::Y * 0.080, 0.061, colors[0])?;
            }
        }
        Ok(())
    }

    #[allow(clippy::approx_constant)]
    fn thatch(&mut self, eave: V, w: f64, d: f64, rise: f64, seed: u32) -> R<()> {
        let ridge = (w - d * (0.72 + 0.21 * hand(seed, 8))).max(w * 0.32);
        let phase = 6.28 * hand(seed, 17);
        let swell = |x: f64| 0.052 * (x / w).powi(2) + 0.031 * (x * 2.2 + phase).sin();
        // Rounded hips broaden from a short straw roll to a soft rectangular skirt.
        let ring = |t: f64| {
            let a = ridge + (w - ridge) * t;
            let b = 0.044 + (d - 0.044) * t;
            let h = rise * (1. - t.powf(1.80));
            let r = (0.60 * t + 0.025).min(b * 0.68).min(a * 0.45);
            let mut points = Vec::new();
            for (sx, sz) in [(1., 1.), (1., -1.), (-1., -1.), (-1., 1.)] {
                for j in 0..=4 {
                    let k = if sx * sz > 0. { j } else { 4 - j };
                    let angle = k as f64 * std::f64::consts::FRAC_PI_8;
                    let x = sx * (a - r + r * angle.sin());
                    let z = sz * (b - r + r * angle.cos());
                    points.push(eave + V(x, h, z));
                }
                let p = *points.last().unwrap();
                let q = if sx * sz > 0. {
                    V(p.0, p.1, 2. * eave.2 - p.2)
                } else {
                    V(2. * eave.0 - p.0, p.1, p.2)
                };
                let n = if sx * sz > 0. { 6 } else { 12 };
                for j in 1..n {
                    points.push(p.lerp(q, j as f64 / n as f64));
                }
            }
            for (i, point) in points.iter_mut().enumerate() {
                let v = *point - eave;
                point.1 +=
                    swell(v.0) + t * (0.031 * (3.5 * v.2 + phase).cos() + 0.052 * hand(seed, i));
                point.0 += t * (0.067 * hand(seed, 90 + i) + 0.064 * (3. * v.2 + phase).sin());
                point.2 += t * (0.071 * hand(seed, 200 + i) + 0.059 * (2.6 * v.0 - phase).cos());
            }
            points.push(points[0]);
            points
        };
        let mut last = ring(0.);
        let gold = [0xcba769, 0xd0ad70, 0xc6a05e, 0xc39e5e];
        for j in 1..=10 {
            let next = ring(j as f64 / 10.);
            let lip = if j == 10 { 0.207 } else { 0.017 };
            let under = next.iter().map(|&p| p - V::Y * lip).collect::<Vec<_>>();
            self.patch(
                &[last.clone(), next.clone(), under.clone()],
                gold[(j + seed as usize) % 4],
            )?;
            for i in 0..next.len() - 1 {
                if i % 2 == 0 {
                    self.beam(
                        last[i] + V::Y * if j == 1 { 0.009 } else { 0.026 },
                        next[i] + V::Y * 0.009,
                        0.026,
                        0x79603d,
                    )?;
                }
                if matches!(j, 3 | 6 | 8 | 10) {
                    self.beam(
                        next[i] + V::Y * 0.011,
                        next[i + 1] + V::Y * 0.011,
                        0.027,
                        0x745c3a,
                    )?;
                }
                if j == 10 {
                    let edge = next[i + 1] - next[i];
                    let n = (edge.len() / 0.062).ceil() as usize;
                    for k in 0..n {
                        let tuft = hand(seed, i * 32 + k);
                        let a = next[i].lerp(next[i + 1], (k as f64 + 0.5) / n as f64);
                        let out = V(a.0 - eave.0, 0., a.2 - eave.2);
                        self.beam(
                            a,
                            a + out * 0.019 - V::Y * (lip + 0.018 + 0.096 * tuft),
                            0.046,
                            if tuft < 0. { 0xb28b50 } else { 0xd5af6f },
                        )?;
                    }
                    if i % 2 == 0 {
                        let a = under[i];
                        let inward = V(eave.0 - a.0, 0., eave.2 - a.2);
                        self.rod(a, a + inward * 0.31 + V::Y * 0.167, 0.044, WOOD)?;
                    }
                }
            }
            last = under;
        }
        // Lapped straw roll along the ridge. Each binding spans the same curved centreline.
        let top = |x: f64| eave + V(x, rise + swell(x) + 0.021, 0.);
        let n = (ridge * 6.).ceil() as usize;
        for j in 0..n {
            let x = ridge * (2. * j as f64 / n as f64 - 1.);
            let a = top(x);
            self.rod(
                a,
                top(x + 2. * ridge / n as f64),
                0.134 + 0.023 * hand(seed, j),
                gold[j % 4],
            )?;
            self.rod(a - V(0.016, 0., 0.), a + V(0.016, 0., 0.), 0.151, 0x866438)?;
        }
        Ok(())
    }
}
