use crate::{
    R, fail,
    json::*,
    material::Materials,
    math::{M, Q, Tr, V},
    model::{Mesh, Model},
};
use std::path::Path;
use std::sync::Arc;

mod erosion;
mod forest;
mod landscape;

/// The relief a terrain preset draws; only `preset` picks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainShape {
    Alpine,
    Canyon,
    Valley,
    Dunes,
}

#[derive(Clone, Debug)]
pub struct TerrainConfig {
    erosion: Option<erosion::Grid>,
    landscape: Option<landscape::Landscape>,
    pub radius: f64,
    pub rings: usize,
    pub sectors: usize,
    pub height: f64,
    pub flat_radius: f64,
    pub base_y: f64,
    pub seed: f64,
    pub ridge_power: f64,
    pub strata: f64,
    pub snow_line: Option<f64>,
    pub ground_color: [f64; 3],
    pub rock_color: [f64; 3],
    pub bake_shadows: bool,
    pub shape: TerrainShape,
}

impl TerrainConfig {
    pub fn preset(name: &str) -> R<Self> {
        match name {
            "alpine" => Ok(Self {
                radius: 2600.0,
                rings: 80,
                sectors: 96,
                height: 280.0,
                flat_radius: 10.0,
                base_y: 0.0,
                seed: 1.0,
                ridge_power: 1.9,
                strata: 0.55,
                snow_line: Some(155.0),
                ground_color: [0.22, 0.25, 0.16],
                rock_color: [0.28, 0.27, 0.26],
                bake_shadows: true,
                erosion: None,
                landscape: None,
                shape: TerrainShape::Alpine,
            }),
            "canyon" => Ok(Self {
                radius: 2400.0,
                rings: 180,
                sectors: 160,
                height: 220.0,
                flat_radius: 12.0,
                base_y: 0.0,
                seed: 2.0,
                ridge_power: 1.65,
                strata: 0.90,
                snow_line: None,
                ground_color: [0.42, 0.27, 0.17],
                rock_color: [0.46, 0.23, 0.14],
                bake_shadows: true,
                erosion: None,
                landscape: None,
                shape: TerrainShape::Canyon,
            }),
            "valley" => Ok(Self {
                radius: 2000.0,
                rings: 72,
                sectors: 96,
                height: 180.0,
                flat_radius: 10.0,
                base_y: 0.0,
                seed: 1.0,
                ridge_power: 1.8,
                strata: 0.65,
                snow_line: Some(145.0),
                ground_color: [0.25, 0.27, 0.18],
                rock_color: [0.34, 0.30, 0.25],
                bake_shadows: true,
                erosion: None,
                landscape: None,
                shape: TerrainShape::Valley,
            }),
            "dunes" => Ok(Self {
                radius: 1800.0,
                rings: 72,
                sectors: 96,
                height: 55.0,
                flat_radius: 8.0,
                base_y: 0.0,
                seed: 3.0,
                ridge_power: 1.25,
                strata: 0.15,
                snow_line: None,
                ground_color: [0.58, 0.46, 0.30],
                rock_color: [0.50, 0.38, 0.24],
                bake_shadows: true,
                erosion: None,
                landscape: None,
                shape: TerrainShape::Dunes,
            }),
            _ => fail("unknown terrain preset; expected alpine, canyon, valley, or dunes"),
        }
    }

    /// The `terrain` fields a preset stands for (`tool preset terrain <name>`). The relief shape has no field
    /// of its own: the fields carry `preset`, which picks it.
    pub(crate) fn preset_fields(name: &str) -> R<J> {
        let c = Self::preset(name)?;
        Ok(obj([(
            "fields",
            obj([
                ("preset", st(name)),
                ("radius", J::Num(c.radius)),
                ("rings", num(c.rings)),
                ("sectors", num(c.sectors)),
                ("height", J::Num(c.height)),
                ("flat_radius", J::Num(c.flat_radius)),
                ("base_y", J::Num(c.base_y)),
                ("seed", J::Num(c.seed)),
                ("ridge_power", J::Num(c.ridge_power)),
                ("strata", J::Num(c.strata)),
                ("snow_line", J::Num(c.snow_line.unwrap_or(0.0))),
                ("ground_color", nums(c.ground_color)),
                ("rock_color", nums(c.rock_color)),
                ("bake_shadows", J::Bool(c.bake_shadows)),
            ]),
        )]))
    }

    pub fn parse(j: &J) -> R<Option<Self>> {
        match j {
            J::Null | J::Bool(false) => Ok(None),
            J::Bool(true) => Ok(Some(Self::preset("valley")?)),
            J::Obj(_) => {
                let mut cfg = Self::preset(j["preset"].s().unwrap_or("valley"))?;
                if j["radius"] != J::Null {
                    cfg.radius = j["radius"].f()?;
                }
                if j["rings"] != J::Null {
                    cfg.rings = j["rings"].u()?;
                }
                if j["sectors"] != J::Null {
                    cfg.sectors = j["sectors"].u()?;
                }
                if j["height"] != J::Null {
                    cfg.height = j["height"].f()?;
                }
                if j["flat_radius"] != J::Null {
                    cfg.flat_radius = j["flat_radius"].f()?;
                }
                if j["base_y"] != J::Null {
                    cfg.base_y = j["base_y"].f()?;
                }
                if j["seed"] != J::Null {
                    cfg.seed = j["seed"].f()?;
                }
                if j["ridge_power"] != J::Null {
                    cfg.ridge_power = j["ridge_power"].f()?;
                }
                if j["strata"] != J::Null {
                    cfg.strata = j["strata"].f()?;
                }
                if j["snow_line"] != J::Null {
                    let s = j["snow_line"].f()?;
                    if !s.is_finite() || !(0.0..=5000.0).contains(&s) {
                        return fail("terrain.snow_line must be 0..=5000");
                    }
                    cfg.snow_line = (s > 0.0).then_some(s);
                }
                if j["ground_color"] != J::Null {
                    cfg.ground_color = j["ground_color"].numbers::<3>()?;
                }
                if j["rock_color"] != J::Null {
                    cfg.rock_color = j["rock_color"].numbers::<3>()?;
                }
                if j["bake_shadows"] != J::Null {
                    cfg.bake_shadows = j["bake_shadows"].flag()?;
                }
                if ![
                    cfg.radius,
                    cfg.height,
                    cfg.flat_radius,
                    cfg.base_y,
                    cfg.seed,
                ]
                .iter()
                .all(|v| v.is_finite())
                {
                    return fail(
                        "terrain radius, height, flat_radius, base_y and seed must be finite",
                    );
                }
                if j["layout"] != J::Null {
                    if j["layout"].s()? != "rules" || cfg.shape != TerrainShape::Alpine {
                        return fail("terrain.layout rules requires the alpine preset");
                    }
                    cfg.landscape = Some(landscape::Landscape::build(cfg.seed)?);
                }
                cfg.erosion = erosion::Grid::build(&cfg, &j["erosion"])?;
                Ok(Some(cfg))
            }
            _ => fail("terrain must be boolean or object"),
        }
    }

    pub fn height_at(&self, x: f64, z: f64, center_xz: [f64; 2]) -> f64 {
        let dx = x - center_xz[0];
        let dz = z - center_xz[1];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist <= self.flat_radius {
            return self.base_y;
        }
        let blend = smoothstep(
            self.flat_radius,
            self.flat_radius
                + self.radius
                    * if self.landscape.is_some() {
                        0.08
                    } else if self.shape == TerrainShape::Alpine {
                        0.50
                    } else {
                        0.35
                    },
            dist,
        );
        let u = dx / self.radius;
        let v = dz / self.radius;
        let seed = self.seed * 0.71;
        let shape = if let Some(field) = &self.landscape {
            let angular = std::f64::consts::TAU / self.sectors as f64;
            let radial = (self.radius / (0.35 * self.flat_radius.max(3.))).ln() / self.rings as f64;
            field
                .sample_filtered(u, v, angular.max(radial) * dist / self.radius)
                .powf(self.ridge_power / 1.9)
        } else {
            match self.shape {
                TerrainShape::Dunes => {
                    let bend = (fbm2(v * 2.0 + seed, u * 0.4 - seed) - 0.5) * 0.22;
                    let cycles = (self.radius * (5.5 * 55.0 / 1800.0) / self.height.max(1.0))
                        .min(self.sectors as f64 * 0.25);
                    let phase = (u * cycles + bend + seed).rem_euclid(1.0);
                    let rise = 0.72;
                    let dune = if phase < rise {
                        phase / rise
                    } else {
                        (1.0 - phase) / (1.0 - rise)
                    };
                    let e = 0.09;
                    let rounded = if dune < e {
                        let q = dune / e;
                        e * q * q * (2.0 - q)
                    } else if dune > 1.0 - e {
                        let q = (1.0 - dune) / e;
                        1.0 - e * q * q * (2.0 - q)
                    } else {
                        dune
                    };
                    rounded.powf(self.ridge_power / 1.25)
                }
                TerrainShape::Canyon => {
                    let river = 0.08 * (v * 4.0 + seed).sin() - 0.08 * seed.sin();
                    let channel = (u - river).abs();
                    let terraces = 0.06 * smoothstep(0.12, 0.15, channel)
                        + 0.08 * smoothstep(0.19, 0.22, channel)
                        + 0.68 * smoothstep(0.30, 0.310, channel);
                    let mx = (u - river - 0.19) / 0.10;
                    let mz = (v - 0.48) / 0.15;
                    let mesa1 = 1.0 - smoothstep(0.72, 1.0, (mx * mx + mz * mz).sqrt());
                    let mx2 = (u - river + 0.19) / 0.10;
                    let mz2 = (v + 0.48) / 0.15;
                    let mesa2 = 1.0 - smoothstep(0.72, 1.0, (mx2 * mx2 + mz2 * mz2).sqrt());
                    let bed = (1.0 - smoothstep(0.030, 0.045, channel)) * 0.08;
                    terraces
                        .max(0.82 * mesa1.max(mesa2) * (1.0 - smoothstep(0.23, 0.31, channel)))
                        .clamp(0.0, 1.0)
                        .powf(self.ridge_power / 1.65)
                        - bed
                }
                TerrainShape::Alpine => {
                    let wx = u * 9.5 + seed;
                    let wz = v * 9.5 - seed * 0.6;
                    let warp_x = wx + (fbm2(wx * 0.7 + 3.1, wz * 0.7 - 2.7) - 0.5) * 0.8;
                    let warp_z = wz + (fbm2(wx * 0.7 - 5.2, wz * 0.7 + 4.4) - 0.5) * 0.8;
                    // Fade detail below the angular mesh spacing, including the cusp
                    // of the main ridge. Keep the same field for shadows and scatter.
                    let angular = std::f64::consts::TAU / self.sectors as f64;
                    let radial =
                        (self.radius / (0.35 * self.flat_radius.max(3.))).ln() / self.rings as f64;
                    let footprint = 9.5 * angular.max(radial) * dist / self.radius;
                    alpine_ridges(warp_x, warp_z, footprint).powf(self.ridge_power)
                }
                TerrainShape::Valley => {
                    let center = 0.08 * (v * 3.0 + seed).sin() - 0.08 * seed.sin();
                    let side = (u - center).abs();
                    let valley = smoothstep(0.06, 0.25, side);
                    let ridges = 0.90
                        + 0.10 * ridged_fbm2(u * 4.0 + seed, v * 4.0 - seed).powf(self.ridge_power);
                    valley * ridges
                }
            }
        };
        let original = self.base_y + self.height * blend * shape;
        match &self.erosion {
            Some(grid) => original + grid.offset(dx, dz, dist, self),
            None => original,
        }
    }

    pub fn normal_at(&self, x: f64, z: f64, center_xz: [f64; 2], eps: f64) -> V {
        let e = eps.max(0.25);
        let h_l = self.height_at(x - e, z, center_xz);
        let h_r = self.height_at(x + e, z, center_xz);
        let h_d = self.height_at(x, z - e, center_xz);
        let h_u = self.height_at(x, z + e, center_xz);
        V(h_l - h_r, 2.0 * e, h_d - h_u).unit()
    }

    pub fn sun_shadow_at(
        &self,
        x: f64,
        y: f64,
        z: f64,
        center_xz: [f64; 2],
        sun_dir: [f32; 3],
        dist_from_center: f64,
    ) -> f32 {
        if !self.bake_shadows {
            return 1.0;
        }
        let sd = V(
            f64::from(sun_dir[0]),
            f64::from(sun_dir[1]).max(0.05),
            f64::from(sun_dir[2]),
        )
        .unit();
        let mut vis = 1.0f64;
        for step in 0..14 {
            let t = 8.0 * (1.42f64).powi(step);
            if t > self.radius * 0.85 {
                break;
            }
            let sx = x + sd.0 * t;
            let sy = y + sd.1 * t;
            let sz = z + sd.2 * t;
            let th = self.height_at(sx, sz, center_xz);
            let penumbra = (sy - th) / (t * 0.14).max(1.0);
            vis = vis.min(penumbra.clamp(0.0, 1.0));
        }
        let far = smoothstep(self.radius * 0.35, self.radius * 0.95, dist_from_center);
        let softened = vis + (0.35 + 0.65 * vis - vis) * far;
        softened.clamp(0.22, 1.0) as f32
    }
}

pub struct TerrainBuilt {
    pub model: Model,
    pub paint: Materials,
}

impl TerrainBuilt {
    // Scatter against the actual polygon, not the unsampled peaks between its vertices.
    fn surface(&self, cfg: &TerrainConfig, x: f64, z: f64) -> Option<(f64, V)> {
        let mesh = &self.model.meshes[0];
        let v = &mesh.verts;
        let n = cfg.sectors;
        let p = V(x, 0., z);
        let faces = if cfg.shape == TerrainShape::Dunes {
            // Interior rows have constant X. The two curved end caps use the end strips.
            let mut row = 0;
            let mut hi = cfg.rings - 1;
            while row + 1 < hi {
                let mid = (row + hi) / 2;
                if x < v[1 + mid * n].0 {
                    hi = mid;
                } else {
                    row = mid;
                }
            }
            // The center quad is split into four faces instead of two.
            let start = |i: usize| 2 * (i * (n - 1) + usize::from(i >= cfg.rings / 2));
            &mesh.triangles[start(row)..start(row + 1)]
        } else {
            let d = p - v[0];
            let tau = std::f64::consts::TAU;
            let sector = ((d.2.atan2(d.0).rem_euclid(tau) * n as f64 / tau) as usize) % n;
            let mut lo = 0;
            let mut hi = cfg.rings;
            // Search the chords, not the nominal radii. The outer polygon is inscribed.
            while lo < hi {
                let mid = (lo + hi) / 2;
                let base = 1 + mid * n;
                let a = v[base + sector];
                let b = v[base + (sector + 1) % n];
                if (b - a).cross(p - a).1 > 0. {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            if lo == cfg.rings {
                return None;
            }
            if lo == 0 {
                &mesh.triangles[sector..sector + 1]
            } else {
                let i = n + 2 * ((lo - 1) * n + sector);
                &mesh.triangles[i..i + 2]
            }
        };
        for &[i, j, k] in faces {
            let (a, b, c) = (v[i], v[j], v[k]);
            let normal = (b - a).cross(c - a);
            let u = (p - a).cross(c - a).1 / normal.1;
            let w = (b - a).cross(p - a).1 / normal.1;
            if u >= -1e-9 && w >= -1e-9 && u + w <= 1. + 1e-9 {
                return Some((a.1 + u * (b.1 - a.1) + w * (c.1 - a.1), normal));
            }
        }
        None
    }
}

pub fn build_terrain_mesh(
    cfg: &TerrainConfig,
    center_xz: [f64; 2],
    sun_dir: [f32; 3],
) -> TerrainBuilt {
    let rings = cfg.rings;
    let sectors = cfg.sectors;
    let r_start = cfg.flat_radius.max(3.0) * 0.35;
    let ratio = (cfg.radius / r_start).max(1.01);

    let total_verts = 1 + rings * sectors;
    let mut verts = Vec::with_capacity(total_verts);
    let mut normals = Vec::with_capacity(total_verts);
    let mut colors = Vec::with_capacity(total_verts);

    let y0 = cfg.height_at(center_xz[0], center_xz[1], center_xz);
    verts.push(V(center_xz[0], y0, center_xz[1]));
    normals.push(cfg.normal_at(center_xz[0], center_xz[1], center_xz, 0.6));
    let c0 = cfg.sun_shadow_at(center_xz[0], y0, center_xz[1], center_xz, sun_dir, 0.0);
    colors.push([c0, c0, c0, 1.0]);

    for ri in 1..=rings {
        let u = ri as f64 / rings as f64;
        let r = r_start * ratio.powf(u);
        for si in 0..sectors {
            let (x, z, r) = if cfg.shape == TerrainShape::Dunes {
                let row = (ri - 1) as f64
                    + if rings % 2 == 1 && ri - 1 == rings / 2 {
                        0.25
                    } else {
                        0.0
                    };
                let edge = ri == 1 || ri == rings;
                let interior_row = if ri == 1 {
                    1.0
                } else if ri == rings {
                    (rings - 2) as f64
                } else {
                    row
                };
                let inner_x = cfg.radius * (2.0 * interior_row / (rings - 1) as f64 - 1.0);
                let half = (cfg.radius * cfg.radius - inner_x * inner_x)
                    .max(0.0)
                    .sqrt();
                let col = si as f64
                    + if sectors % 2 == 1 && si == sectors / 2 {
                        0.25
                    } else {
                        0.0
                    };
                let dz = half
                    * (2.0 * col / (sectors - 1) as f64 - 1.0)
                    * if edge {
                        (sectors - 2) as f64 / (sectors - 1) as f64
                    } else {
                        1.0
                    };
                let dx = if edge {
                    (cfg.radius * cfg.radius - dz * dz).max(0.0).sqrt()
                        * if ri == 1 { -1.0 } else { 1.0 }
                } else {
                    inner_x
                };
                (center_xz[0] + dx, center_xz[1] + dz, dx.hypot(dz))
            } else {
                let ang = (si as f64 / sectors as f64) * std::f64::consts::TAU;
                (
                    center_xz[0] + r * ang.cos(),
                    center_xz[1] + r * ang.sin(),
                    r,
                )
            };
            let eps = (r * 0.035).clamp(0.5, 16.0);
            let y = cfg.height_at(x, z, center_xz);
            verts.push(V(x, y, z));
            normals.push(cfg.normal_at(x, z, center_xz, eps));
            let s = cfg.sun_shadow_at(x, y, z, center_xz, sun_dir, r);
            colors.push([s, s, s, 1.0]);
        }
    }

    let mut triangles = Vec::with_capacity(sectors + (rings - 1) * sectors * 2);
    if cfg.shape == TerrainShape::Dunes {
        for ri in 1..rings {
            let base0 = 1 + (ri - 1) * sectors;
            let base1 = 1 + ri * sectors;
            for si in 0..sectors - 1 {
                let a = base0 + si;
                let b = a + 1;
                let c = base1 + si;
                let d = c + 1;
                if ri == rings / 2 && si == sectors / 2 - 1 {
                    triangles.extend([[a, b, 0], [b, d, 0], [d, c, 0], [c, a, 0]]);
                } else {
                    triangles.extend([[a, b, d], [a, d, c]]);
                }
            }
        }
    } else {
        for si in 0..sectors {
            let a = 1 + si;
            let b = 1 + (si + 1) % sectors;
            triangles.push([0, b, a]);
        }
        for ri in 1..rings {
            let base0 = 1 + (ri - 1) * sectors;
            let base1 = 1 + ri * sectors;
            for si in 0..sectors {
                let sn = (si + 1) % sectors;
                let a = base0 + si;
                let b = base0 + sn;
                let c = base1 + si;
                let d = base1 + sn;
                triangles.push([a, b, d]);
                triangles.push([a, d, c]);
            }
        }
    }

    let mesh = Mesh {
        targets: Vec::new(),
        defaults: Vec::new(),
        material: Some(0),
        double_sided: false,
        uv: Vec::new(),
        node: 0,
        verts,
        normals,
        colors,
        shell_mask: Vec::new(),
        triangles,
        weights: Vec::new(),
        binds: Vec::new(),
    };
    let model = Model {
        deps: Vec::new(),
        doc: parse(br#"{"nodes":[{"name":"terrain","mesh":0}],"meshes":[{"name":"terrain"}],"materials":[{"name":"terrain"}]}"#).unwrap(),
        bin: Vec::new(),
        names: vec!["terrain".to_string()],
        parent: vec![None],
        order: vec![0],
        rest: vec![Tr::default()],
        meshes: vec![mesh],
    };
    let paint = Materials::for_terrain(
        1,
        cfg.ground_color,
        cfg.rock_color,
        cfg.strata,
        cfg.snow_line.unwrap_or(0.0),
    );
    TerrainBuilt { model, paint }
}

#[derive(Clone, Copy)]
pub struct InstanceItem {
    pub mat: [f32; 16],      // column-major 4x4 transform
    pub tint_seed: [f32; 4], // linear RGB tint + seed in 0..1
}

pub struct InstanceGroupBuilt {
    pub model: Arc<Model>,
    pub paint: Option<Materials>,
    pub items: Vec<InstanceItem>,
    pub wind_sway: f32,
    pub crown_shadow: bool,
    pub cast_shadows: bool,
    pub crown_center_ext: [f32; 4],
}

pub fn parse_instance_groups(
    j: &J,
    terrain: Option<(&TerrainConfig, &TerrainBuilt)>,
    center_xz: [f64; 2],
    load: &mut impl FnMut(&Path) -> R<Arc<Model>>,
    mem_limit: usize,
    budget: &mut usize,
) -> R<Vec<InstanceGroupBuilt>> {
    let groups_j = j["instances"].list()?;
    if groups_j.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(groups_j.len());
    let mut textures = crate::material::InstanceTextures::default();
    let over = |what: String, need: usize| {
        let mb = |b: usize| b as f64 / (1 << 20) as f64;
        format!(
            "{what} brings the scene to {:.0} MB, over the {:.0} MB working-memory budget; use a lighter model or raise --mem-mb",
            mb(need),
            mb(mem_limit)
        )
    };
    for (gi, g) in groups_j.iter().enumerate() {
        let mpath = Path::new(g["model"].s()?);
        let model = load(mpath)?;
        *budget += model.footprint()
            + model
                .meshes
                .iter()
                .map(|m| m.verts.len() * 64)
                .sum::<usize>();
        if *budget > mem_limit {
            return fail(&over(
                format!("instances[{gi}] model {}", mpath.display()),
                *budget,
            ));
        }

        let ov_holder = if g["material_overrides"] != J::Null {
            let mut root = j.clone();
            root["material_overrides"] = g["material_overrides"].clone();
            Some(root)
        } else {
            None
        };
        let mat_src = ov_holder.as_ref().unwrap_or(j);
        let paint = if j["appearance"].s().unwrap_or("material") == "material" {
            let mat = if groups_j.len() == 1 {
                Materials::load_budget(&model, mat_src, mem_limit - *budget)?
            } else {
                textures.load(&model, mat_src, mem_limit - *budget)?
            };
            *budget += mat.footprint();
            if *budget > mem_limit {
                return fail(&over(format!("instances[{gi}] textures"), *budget));
            }
            Some(mat)
        } else {
            None
        };

        let world = model.world(&model.rest);
        let mut bmin = [f64::INFINITY; 3];
        let mut bmax = [f64::NEG_INFINITY; 3];
        for mesh in &model.meshes {
            for p in mesh.skin(&world) {
                let a = p.a();
                for k in 0..3 {
                    bmin[k] = bmin[k].min(a[k]);
                    bmax[k] = bmax[k].max(a[k]);
                }
            }
        }
        let crown_center_ext = if bmin[0].is_finite() {
            let cx = 0.5 * (bmin[0] + bmax[0]);
            let cy = 0.5 * (bmin[1] + bmax[1]);
            let cz = 0.5 * (bmin[2] + bmax[2]);
            let ex = (0.5 * (bmax[0] - bmin[0]))
                .max(0.5 * (bmax[1] - bmin[1]))
                .max(0.5 * (bmax[2] - bmin[2]))
                .max(0.15);
            [cx as f32, cy as f32, cz as f32, ex as f32]
        } else {
            [0.0, 0.5, 0.0, 0.5]
        };

        let wind_sway = g["wind_sway"].opt_f(0.0)?;
        if !wind_sway.is_finite() || !(0.0..=2.0).contains(&wind_sway) {
            return fail("instances.wind_sway must be in 0..=2");
        }
        let crown_shadow = if g["crown_shadow"] == J::Null {
            false
        } else {
            g["crown_shadow"].flag()?
        };
        let cast_shadows = if g["cast_shadows"] == J::Null {
            true
        } else {
            g["cast_shadows"].flag()?
        };

        let transforms = g["transforms"].list()?;
        let scatter_count = if g["scatter"] == J::Null {
            0
        } else {
            let count = g["scatter"]["count"].u()?;
            if count == 0 {
                return fail("instances.scatter.count must be positive");
            }
            count
        };
        let target = transforms.len().saturating_add(scatter_count);
        let bytes = target.saturating_mul(size_of::<InstanceItem>());
        *budget = budget.saturating_add(bytes);
        if *budget > mem_limit {
            return fail(&over(format!("instances[{gi}] transforms"), *budget));
        }
        let mut items = Vec::with_capacity(target);
        for tr in transforms {
            let pos = tr["pos"].numbers::<3>()?;
            let rot_deg = if tr["rot_deg"] == J::Null {
                [0.0; 3]
            } else {
                tr["rot_deg"].numbers::<3>()?
            };
            let scale = match &tr["scale"] {
                J::Null => [1.0; 3],
                J::Num(s) => [*s; 3],
                J::Arr(_) => tr["scale"].numbers::<3>()?,
                _ => return fail("invalid instance scale"),
            };
            if scale.iter().any(|&s| !s.is_finite() || s <= 0.0) {
                return fail("instance scale must be positive");
            }
            let tint = if tr["tint"] == J::Null {
                [1.0; 3]
            } else {
                tr["tint"].numbers::<3>()?
            };
            items.push(InstanceItem {
                mat: compose_trs(pos, rot_deg, scale),
                tint_seed: [
                    tint[0] as f32,
                    tint[1] as f32,
                    tint[2] as f32,
                    SplitMix::new(pos[0].to_bits() ^ pos[2].to_bits().rotate_left(32)).f64() as f32,
                ],
            });
        }

        if g["scatter"] != J::Null {
            let sc = &g["scatter"];
            let generated_tree = model.doc["materials"]
                .list()?
                .iter()
                .any(|m| matches!(m["name"].s(), Ok("bark_pine_0" | "bark_broadleaf_0")));
            let variation = sc["shape_variation"].opt_f(if generated_tree { 1. } else { 0. })?;
            if !(0.0..=1.0).contains(&variation) {
                return fail("scatter.shape_variation must be in 0..=1");
            }
            let radius = sc["radius"].opt_f(40.0)?;
            let min_radius = sc["min_radius"].opt_f(0.0)?;
            if !radius.is_finite()
                || !(0.5..=20000.0).contains(&radius)
                || !min_radius.is_finite()
                || min_radius < 0.0
                || min_radius >= radius
            {
                return fail("invalid scatter radius/min_radius");
            }
            let sc_center = if sc["center"] == J::Null {
                center_xz
            } else {
                sc["center"].numbers::<2>()?
            };
            let seed_f = sc["seed"].opt_f(1.0)?;
            let scale_range = if sc["scale_range"] == J::Null {
                [0.85, 1.25]
            } else {
                sc["scale_range"].numbers::<2>()?
            };
            if scale_range[0] <= 0.0 || scale_range[1] < scale_range[0] {
                return fail("invalid scatter.scale_range");
            }
            let yaw_random = if sc["yaw_random"] == J::Null {
                true
            } else {
                sc["yaw_random"].flag()?
            };
            let tilt_deg = sc["tilt_deg"].opt_f(0.0)?;
            let align_to_terrain = if sc["align_to_terrain"] == J::Null {
                terrain.is_some()
            } else {
                sc["align_to_terrain"].flag()?
            };
            let min_slope = sc["min_slope_deg"].opt_f(0.0)?;
            let max_slope = sc["max_slope_deg"].opt_f(90.0)?;
            let min_h = sc["min_height"].f().ok();
            let max_h = sc["max_height"].f().ok();
            let tint_lo = if sc["tint_lo"] == J::Null {
                [1.0; 3]
            } else {
                sc["tint_lo"].numbers::<3>()?
            };
            let tint_hi = if sc["tint_hi"] == J::Null {
                [1.0; 3]
            } else {
                sc["tint_hi"].numbers::<3>()?
            };

            let spacing = sc["min_spacing_m"].opt_f(0.)?;
            if !(0.0..=40000.).contains(&spacing) {
                return fail("instances.scatter.min_spacing_m must be 0..40000");
            }
            let zones = sc["exclude_xz"].list()?;
            if zones.len() > 64 {
                return fail("instances.scatter.exclude_xz allows at most 64 rectangles");
            }
            let zones = zones
                .iter()
                .map(|v| {
                    let [a, b, c, d] = v.numbers::<4>()?;
                    if a > c || b > d {
                        return fail("exclude_xz expects [xmin,zmin,xmax,zmax]");
                    }
                    Ok([a, b, c, d])
                })
                .collect::<R<Vec<_>>>()?;
            let wet = if sc["wetness"] == J::Null {
                None
            } else {
                let [lo, hi] = sc["wetness"].numbers::<2>()?;
                if !align_to_terrain
                    || terrain.is_none()
                    || !(0.0..=1.).contains(&lo)
                    || !(lo..=1.).contains(&hi)
                {
                    return fail("scatter.wetness needs aligned terrain and [min,max] within 0..1");
                }
                Some([lo, hi])
            };
            // Each cell points into the transform array. Only its eight neighbours can overlap.
            let slots = if spacing > 0. { scatter_count } else { 0 };
            let scratch = slots.saturating_mul(96);
            if budget.saturating_add(scratch) > mem_limit {
                return fail(&over(
                    format!("instances[{gi}] spacing grid"),
                    budget.saturating_add(scratch),
                ));
            }
            let mut heads = std::collections::HashMap::<(i64, i64), usize>::with_capacity(slots);
            let mut prev = Vec::<usize>::with_capacity(slots);
            let limited_slope = min_slope > 0. || max_slope < 90.;
            let mut rng = SplitMix::new(seed_f.to_bits() ^ 0x9e37_79b9_7f4a_7c15);
            let forest = if sc["layout"] == J::Null {
                None
            } else {
                if sc["layout"].s()? != "rules" {
                    return fail("scatter.layout must be rules");
                }
                Some(forest::Forest::build(seed_f)?)
            };
            let mut density = SplitMix::new(seed_f.to_bits() ^ 0x5adb_b16c_2af1_9982);
            let r0_2 = min_radius * min_radius;
            let r1_2 = radius * radius;
            // Cluster masks discard candidates before terrain and spacing queries.
            let max_attempts = scatter_count.saturating_mul(if forest.is_some() { 12 } else { 6 });
            let mut attempts = 0usize;
            while items.len() < target && attempts < max_attempts {
                #[allow(clippy::manual_is_multiple_of)]
                if attempts % 1024 == 0 {
                    crate::tick()?;
                }
                attempts += 1;
                let u_r = rng.f64();
                let u_a = rng.f64();
                let r = (r0_2 + u_r * (r1_2 - r0_2)).sqrt();
                let ang = u_a * std::f64::consts::TAU;
                let x = sc_center[0] + r * ang.cos();
                let z = sc_center[1] + r * ang.sin();
                #[allow(clippy::collapsible_if)]
                if let Some(f) = &forest {
                    if !f.accept(
                        (x - sc_center[0]) / radius,
                        (z - sc_center[1]) / radius,
                        density.f64(),
                    ) {
                        continue;
                    }
                }
                // Compare stored f32 positions, including at exclusion boundaries.
                let px = x as f32 as f64;
                let pz = z as f32 as f64;
                if zones
                    .iter()
                    .any(|&[a, b, c, d]| a <= px && px <= c && b <= pz && pz <= d)
                {
                    continue;
                }
                let cell = if spacing > 0. {
                    let step = spacing.max(1e-6);
                    let ix = (px / step).floor() as i64;
                    let iz = (pz / step).floor() as i64;
                    let mut blocked = false;
                    'near: for u in ix.saturating_sub(1)..=ix.saturating_add(1) {
                        for v in iz.saturating_sub(1)..=iz.saturating_add(1) {
                            let Some(&first) = heads.get(&(u, v)) else {
                                continue;
                            };
                            let mut idx = first;
                            while idx != usize::MAX {
                                let m = &items[idx].mat;
                                let dx = px - m[12] as f64;
                                let dz = pz - m[14] as f64;
                                if dx * dx + dz * dz < (spacing * spacing).max(f64::MIN_POSITIVE) {
                                    blocked = true;
                                    break 'near;
                                }
                                idx = prev[idx - transforms.len()];
                            }
                        }
                    }
                    if blocked {
                        continue;
                    }
                    Some((ix, iz))
                } else {
                    None
                };
                let (y, normal) = if let Some((t, built)) = terrain.filter(|_| align_to_terrain) {
                    let Some(surface) = built.surface(t, px, pz) else {
                        continue;
                    };
                    if let Some([lo, hi]) = wet {
                        // Sample the same continuous field at all five points for concavity.
                        let e = t.erosion.as_ref().map_or(0.8, |grid| grid.cell.max(0.8));
                        let [l, r, b, f] = [(x - e, z), (x + e, z), (x, z - e), (x, z + e)]
                            .map(|(u, v)| t.height_at(u, v, center_xz));
                        let h = t.height_at(x, z, center_xz);
                        let w = (((l + r + b + f) * 0.25 - h) / (0.25 * e)).clamp(0., 1.);
                        if w < lo || w > hi {
                            continue;
                        }
                    }
                    surface
                } else {
                    (0., V::Y)
                };
                if min_h.is_some_and(|mh| y < mh) || max_h.is_some_and(|mh| y > mh) {
                    continue;
                }
                if limited_slope {
                    let slope = normal.unit().1.abs().min(1.).acos().to_degrees();
                    if slope < min_slope || slope > max_slope {
                        continue;
                    }
                }
                if let Some(key) = cell {
                    prev.push(heads.insert(key, items.len()).unwrap_or(usize::MAX));
                }
                let s = scale_range[0] + rng.f64() * (scale_range[1] - scale_range[0]);
                let yaw = if yaw_random { rng.f64() * 360.0 } else { 0.0 };
                let rx = if tilt_deg > 0.0 {
                    (rng.f64() * 2.0 - 1.0) * tilt_deg
                } else {
                    0.0
                };
                let rz = if tilt_deg > 0.0 {
                    (rng.f64() * 2.0 - 1.0) * tilt_deg
                } else {
                    0.0
                };
                let tf = rng.f64();
                let seed_u = rng.f64() as f32;
                let tint: [f32; 3] =
                    std::array::from_fn(|k| (tint_lo[k] + (tint_hi[k] - tint_lo[k]) * tf) as f32);
                // Independent stream keeps the placement, tint and seed of every later tree intact.
                let mut scale = [s; 3];
                let mut rot = [rx, yaw, rz];
                if variation > 0. {
                    let mut shape = SplitMix::new(u64::from(seed_u.to_bits()));
                    for axis in [0, 2] {
                        scale[axis] *= 1. + variation * 0.14 * (2. * shape.f64() - 1.);
                        if sc["tilt_deg"] == J::Null {
                            rot[axis] += variation * 2.5 * (2. * shape.f64() - 1.);
                        }
                    }
                }
                items.push(InstanceItem {
                    mat: compose_trs([x, y, z], rot, scale),
                    tint_seed: [tint[0], tint[1], tint[2], seed_u],
                });
            }
            if items.len() < target
                && (forest.is_some() || spacing > 0. || wet.is_some() || !zones.is_empty())
            {
                crate::system::input_warning(format!(
                    "instances[{gi}].scatter placed {} of {scatter_count} after {attempts} attempts; relax the filters or spacing",
                    items.len() - transforms.len()
                ));
            }
        }

        if items.is_empty() {
            return fail("instance group produced zero instances");
        }
        out.push(InstanceGroupBuilt {
            model,
            paint,
            items,
            wind_sway: wind_sway as f32,
            crown_shadow,
            cast_shadows,
            crown_center_ext,
        });
    }
    Ok(out)
}

/// Column-major instance matrix; `rot_deg` uses the actor convention ([`Q::from_euler_zyx_deg`]).
fn compose_trs(pos: [f64; 3], rot_deg: [f64; 3], scale: [f64; 3]) -> [f32; 16] {
    let M([x, y, z], t) = Tr {
        t: pos.into(),
        q: Q::from_euler_zyx_deg(rot_deg.into()),
        s: scale.into(),
    }
    .mat();
    let cols =
        [(x, 0.), (y, 0.), (z, 0.), (t, 1.)].map(|(v, w)| [v.0 as f32, v.1 as f32, v.2 as f32, w]);
    std::array::from_fn(|i| cols[i / 4][i % 4])
}

struct SplitMix(u64);
impl SplitMix {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15))
    }
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let span = (e1 - e0).max(1e-9);
    let t = ((x - e0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash2(ix: i64, iz: i64) -> f64 {
    let mut h = (ix as u64).wrapping_mul(0x8da6_b343_1234_5679)
        ^ (iz as u64).wrapping_mul(0xcb1a_b31f_9e37_79b9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    (h & 0x00ff_ffff) as f64 / 16_777_215.0
}

fn noise2(x: f64, z: f64) -> f64 {
    let fx = x.floor();
    let fz = z.floor();
    let ix = fx as i64;
    let iz = fz as i64;
    let ux = x - fx;
    let uz = z - fz;
    let sx = ux * ux * (3.0 - 2.0 * ux);
    let sz = uz * uz * (3.0 - 2.0 * uz);
    let a = hash2(ix, iz);
    let b = hash2(ix + 1, iz);
    let c = hash2(ix, iz + 1);
    let d = hash2(ix + 1, iz + 1);
    let x0 = a + (b - a) * sx;
    let x1 = c + (d - c) * sx;
    x0 + (x1 - x0) * sz
}

fn fbm2(x: f64, z: f64) -> f64 {
    (noise2(x, z) + 0.5 * noise2(x * 2.03, z * 2.03) + 0.25 * noise2(x * 4.11, z * 4.11)) / 1.75
}

fn ridged2(x: f64, z: f64) -> f64 {
    let t = 1.0 - (2.0 * noise2(x, z) - 1.0).abs();
    t * t
}

fn alpine_ridges(x: f64, z: f64, step: f64) -> f64 {
    let ridge = |x, z, freq| {
        let mix = smoothstep(0.12, 0.55, step * freq);
        if mix >= 1. {
            0.55
        } else {
            ridged2(x, z) * (1. - mix) + 0.55 * mix
        }
    };
    let d = (2. * noise2(x, z) - 1.).abs();
    // Average the sharp apex across a fraction of the sample footprint.
    let width = (step * 0.6).min(0.45);
    let d = if d < width {
        (width + d * d / width) * 0.5
    } else {
        d
    };
    // Preserve crest height when filtering, so the snow line still crosses peaks.
    (((1. - d) / (1. - 0.5 * width)).powi(2)
        + 0.5 * ridge(x * 2.13 + 3.7, z * 2.13 - 1.9, 2.13)
        + 0.25 * ridge(x * 4.31 - 1.2, z * 4.31 + 4.1, 4.31))
        / 1.75
}

fn ridged_fbm2(x: f64, z: f64) -> f64 {
    (ridged2(x, z)
        + 0.5 * ridged2(x * 2.13 + 3.7, z * 2.13 - 1.9)
        + 0.25 * ridged2(x * 4.31 - 1.2, z * 4.31 + 4.1))
        / 1.75
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_height_flat_center_and_mountain_relief_outside() {
        let j = parse(br#"{"preset":"alpine","radius":1500,"height":240,"flat_radius":12,"bake_shadows":true}"#)
            .unwrap();
        let cfg = TerrainConfig::parse(&j).unwrap().unwrap();
        assert_eq!(cfg.height_at(0.0, 0.0, [0.0, 0.0]), 0.0);
        assert_eq!(cfg.height_at(5.0, -4.0, [0.0, 0.0]), 0.0);
        let far_h = cfg.height_at(700.0, -500.0, [0.0, 0.0]);
        assert!(
            far_h > 25.0,
            "expected mountain relief outside flat_radius, got {far_h}"
        );

        let built = build_terrain_mesh(&cfg, [0.0, 0.0], [-0.5, 0.25, -0.8]);
        assert_eq!(built.model.meshes.len(), 1);
        let m = &built.model.meshes[0];
        assert_eq!(m.verts.len(), m.colors.len());
        assert!(m.normals.iter().all(|n| n.1 > 0.0));
        let min_sh = m.colors.iter().map(|c| c[0]).fold(1.0f32, f32::min);
        let max_sh = m.colors.iter().map(|c| c[0]).fold(0.0f32, f32::max);
        assert!(max_sh > min_sh, "baked shadows should vary across terrain");
    }

    #[test]
    fn filtered_alpine_preserves_snow_and_suppresses_subcell_noise() {
        let cfg = TerrainConfig::preset("alpine").unwrap();
        let built = build_terrain_mesh(&cfg, [0.; 2], [0., 1., 0.]);
        assert!(
            built.model.meshes[0]
                .verts
                .iter()
                .any(|p| p.1 > cfg.snow_line.unwrap())
        );
        let variation = |step| {
            (0..100)
                .map(|i| {
                    let x = i as f64 * 0.1;
                    (alpine_ridges(x, 1., step) - alpine_ridges(x + 0.05, 1., step)).abs()
                })
                .sum::<f64>()
        };
        assert!(variation(0.6) < variation(0.));
    }

    #[test]
    fn terrain_mesh_is_deterministic_and_dune_slopes_survive_scale_changes() {
        use std::hash::Hasher;
        for name in ["alpine", "canyon", "valley", "dunes"] {
            let cfg = TerrainConfig::preset(name).unwrap();
            let digest = || {
                let built = build_terrain_mesh(&cfg, [0.0, 0.0], [-0.5, 0.25, -0.8]);
                let mesh = &built.model.meshes[0];
                assert_eq!(mesh.verts.len(), 1 + cfg.rings * cfg.sectors);
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                for p in mesh.verts.iter().chain(&mesh.normals) {
                    for value in [p.0, p.1, p.2] {
                        hash.write(&value.to_le_bytes());
                    }
                }
                for color in &mesh.colors {
                    for value in color {
                        hash.write(&value.to_le_bytes());
                    }
                }
                for triangle in &mesh.triangles {
                    for &index in triangle {
                        hash.write(&(index as u64).to_le_bytes());
                    }
                }
                hash.finish()
            };
            let first = digest();
            assert_eq!(first, digest(), "{name} mesh changed with the same seed");
            println!("{name} mesh byte hash {first:016x}");
        }
        for (rings, sectors) in [
            (12, 24),
            (13, 25),
            (72, 96),
            (73, 95),
            (73, 96),
            (72, 95),
            (220, 256),
        ] {
            let mut cfg = TerrainConfig::preset("dunes").unwrap();
            cfg.rings = rings;
            cfg.sectors = sectors;
            cfg.bake_shadows = false;
            let terrain = build_terrain_mesh(&cfg, [0.0, 0.0], [-0.5, 0.25, -0.8]);
            let mesh = &terrain.model.meshes[0];
            assert_eq!(mesh.verts.len(), 1 + rings * sectors);
            for &[a, b, c] in &mesh.triangles {
                let area = (mesh.verts[b] - mesh.verts[a])
                    .cross(mesh.verts[c] - mesh.verts[a])
                    .1;
                assert!(
                    area > 1e-9,
                    "invalid dune triangle at {rings}/{sectors}: {area}"
                );
            }
        }
        for (radius, height) in [
            (1800.0, 55.0),
            (1200.0, 100.0),
            (2000.0, 180.0),
            (3000.0, 300.0),
        ] {
            let mut cfg = TerrainConfig::preset("dunes").unwrap();
            cfg.radius = radius;
            cfg.height = height;
            let mut slopes = [Vec::new(), Vec::new()];
            for iz in -32..=32 {
                for ix in -32..=32 {
                    let x = radius * f64::from(ix) / 32.0;
                    let z = radius * f64::from(iz) / 32.0;
                    let dist = x.hypot(z);
                    let h = cfg.height_at(x, z, [0.0, 0.0]);
                    if dist < radius * 0.4 || dist > radius || h < height * 0.2 || h > height * 0.8
                    {
                        continue;
                    }
                    let dx = cfg.height_at(x + 0.5, z, [0.0, 0.0])
                        - cfg.height_at(x - 0.5, z, [0.0, 0.0]);
                    slopes[usize::from(dx < 0.0)].push(dx.abs().atan().to_degrees());
                }
            }
            for side in &mut slopes {
                side.sort_by(f64::total_cmp);
                assert!(!side.is_empty());
            }
            let windward = slopes[0][slopes[0].len() / 2];
            let lee = slopes[1][slopes[1].len() / 2];
            assert!(
                (10.0..=15.0).contains(&windward),
                "windward {windward} at {radius}/{height}"
            );
            assert!(
                (30.0..=34.0).contains(&lee),
                "lee {lee} at {radius}/{height}"
            );
        }
    }

    #[test]
    fn canyon_has_cliffs_and_an_incised_channel() {
        let mut cfg = TerrainConfig::preset("canyon").unwrap();
        cfg.bake_shadows = false;
        let built = build_terrain_mesh(&cfg, [0.0, 0.0], [-0.5, 0.25, -0.8]);
        let mesh = &built.model.meshes[0];
        let mut total = 0.0;
        let mut steep = 0.0;
        let mut highest = 0.0_f64;
        for &[a, b, c] in &mesh.triangles {
            let cross = (mesh.verts[b] - mesh.verts[a]).cross(mesh.verts[c] - mesh.verts[a]);
            let area = cross.1.abs();
            let angle = cross.0.hypot(cross.2).atan2(area).to_degrees();
            total += area;
            if angle >= 60.0 {
                steep += area;
            }
            highest = highest.max(angle);
        }
        assert!(steep / total > 0.01, "cliff area: {}", steep / total);
        assert!(highest >= 80.0, "maximum cliff angle: {highest}");
        for seed in [2.0, 7.0, 17.0, 42.0] {
            cfg.seed = seed;
            let phase = seed * 0.71;
            for i in 0..=40 {
                let v = 0.4 + 0.4 * f64::from(i) / 40.0;
                let river = 0.08 * (v * 4.0 + phase).sin() - 0.08 * phase.sin();
                let x = cfg.radius * river;
                let z = cfg.radius * v;
                let bed = cfg.height_at(x, z, [0.0, 0.0]);
                for side in [-1.0, 1.0] {
                    let bank = cfg.height_at(x + side * cfg.radius * 0.06, z, [0.0, 0.0]);
                    assert!(
                        bank - bed > cfg.height * 0.05,
                        "channel seed {seed} at {v}: {}",
                        bank - bed
                    );
                }
            }
            let v = -0.48;
            let river = 0.08 * (v * 4.0 + phase).sin() - 0.08 * phase.sin();
            let x = cfg.radius * (river - 0.19);
            let z = cfg.radius * v;
            let top = cfg.height_at(x, z, [0.0, 0.0]);
            for dx in [-0.01, 0.01] {
                let nearby = cfg.height_at(x + cfg.radius * dx, z, [0.0, 0.0]);
                assert!(
                    (top - nearby).abs() < 1e-6,
                    "mesa seed {seed}: {top} vs {nearby}"
                );
            }
        }
    }

    fn dummy_model() -> Arc<Model> {
        Arc::new(Model {
            deps: Vec::new(),
            doc: parse(br#"{"nodes":[{"name":"bush","mesh":0}],"meshes":[{"name":"bush"}],"materials":[]}"#).unwrap(),
            bin: Vec::new(),
            names: vec!["bush".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![Mesh {
                targets: Vec::new(),
                defaults: Vec::new(),
                material: None,
                double_sided: false,
                uv: Vec::new(),
                node: 0,
                verts: vec![V(-0.3, 0.0, -0.3), V(0.3, 1.0, 0.3)],
                normals: vec![V::Y, V::Y],
                colors: Vec::new(),
                shell_mask: Vec::new(),
                triangles: Vec::new(),
                weights: Vec::new(),
                binds: Vec::new(),
            }],
        })
    }

    #[test]
    fn instance_rot_deg_matches_actor_rot_deg() {
        let req = parse(
            br#"{"appearance":"clay","instances":[{"model":"bush.glb","transforms":[{"pos":[1,2,3],"rot_deg":[90,0,90]},{"pos":[0,0,0],"rot_deg":[20,30,40],"scale":[1,2,3]}]}]}"#,
        )
        .unwrap();
        let mut bytes = 0usize;
        let groups = parse_instance_groups(
            &req,
            None,
            [0.0, 0.0],
            &mut |_| Ok(dummy_model()),
            1 << 28,
            &mut bytes,
        )
        .unwrap();
        let items = &groups[0].items;
        let col =
            |m: &[f32; 16], c: usize| V(m[4 * c].into(), m[4 * c + 1].into(), m[4 * c + 2].into());
        // X first, then Z about the fixed axis: local +Y -> +Z (the old YXZ order gave -X).
        assert!((col(&items[0].mat, 1) - V(0., 0., 1.)).len() < 1e-6);
        assert!((col(&items[0].mat, 3) - V(1., 2., 3.)).len() < 1e-6);
        // Same rot_deg and scale as an actor give the same basis.
        let actor = crate::assemble::transform(
            &parse(br#"{"rot_deg":[20,30,40],"scale":[1,2,3]}"#).unwrap(),
        )
        .unwrap()
        .mat();
        for (c, axis) in actor.0.iter().enumerate() {
            assert!((col(&items[1].mat, c) - *axis).len() < 1e-6);
        }
    }

    #[test]
    fn scatter_adds_to_explicit_transforms_within_the_working_budget() {
        let model = dummy_model();
        let req = parse(
            br#"{"appearance":"clay","instances":[{"model":"bush.glb",
                  "transforms":[{"pos":[0,0,0]}],"scatter":{"count":50001}}]}"#,
        )
        .unwrap();
        let build = |limit| {
            parse_instance_groups(
                &req,
                None,
                [0.0, 0.0],
                &mut |_| Ok(Arc::clone(&model)),
                limit,
                &mut 0,
            )
        };
        assert_eq!(build(1 << 28).unwrap()[0].items.len(), 50002);
        assert!(build(1 << 20).is_err());
    }

    #[test]
    fn scatter_shape_only_changes_generated_linear_transforms() {
        let model = dummy_model();
        let mut req = parse(
            br#"{"appearance":"clay","instances":[{"model":"bush.glb",
            "transforms":[{"pos":[1,2,3]}],"scatter":{"count":8,"seed":23}}]}"#,
        )
        .unwrap();
        let build = |j: &J| {
            parse_instance_groups(
                j,
                None,
                [0.; 2],
                &mut |_| Ok(Arc::clone(&model)),
                1 << 26,
                &mut 0,
            )
            .unwrap()
            .remove(0)
            .items
        };
        let base = build(&req);
        let J::Arr(groups) = &mut req["instances"] else {
            unreachable!()
        };
        groups[0]["scatter"]["shape_variation"] = crate::json::num(1);
        let shaped = build(&req);
        assert_eq!(base[0].mat, shaped[0].mat);
        assert_ne!(base[1].mat, shaped[1].mat);
        for ((a, b), again) in base.iter().zip(shaped).zip(build(&req)) {
            assert_eq!(a.tint_seed, b.tint_seed);
            assert_eq!(a.mat[12..], b.mat[12..]);
            assert_eq!(b.mat, again.mat);
        }
    }

    #[test]
    fn scatter_spacing_and_exclusion() {
        let dummy = dummy_model();
        let req=parse(br#"{"appearance":"clay","instances":[{"model":"tree.glb","transforms":[{"pos":[0,0,0]}],"scatter":{"count":300,"radius":30,"min_spacing_m":1.8,"exclude_xz":[[-2,-30,2,30]]}}]}"#).unwrap();
        let build = || {
            parse_instance_groups(
                &req,
                None,
                [0.; 2],
                &mut |_| Ok(Arc::clone(&dummy)),
                1 << 28,
                &mut 0,
            )
            .unwrap()
            .remove(0)
            .items
        };
        let items = build();
        assert_eq!(items.len(), 301);
        for (i, a) in items.iter().enumerate().skip(1) {
            assert!(a.mat[12].abs() > 2.);
            for b in &items[1..i] {
                assert!((a.mat[12] - b.mat[12]).hypot(a.mat[14] - b.mat[14]) >= 1.799999);
            }
        }
        assert!(items.iter().zip(build()).all(|(a, b)| a.mat == b.mat));
    }

    #[test]
    fn scatter_contacts_every_mesh_strip() {
        for preset in ["alpine", "dunes", "canyon", "valley"] {
            for (rings, sectors) in [(12, 24), (13, 25)] {
                let mut cfg = TerrainConfig::preset(preset).unwrap();
                cfg.rings = rings;
                cfg.sectors = sectors;
                let built = build_terrain_mesh(&cfg, [17., -31.], [0., 1., 0.]);
                let mesh = &built.model.meshes[0];
                for &[a, b, c] in &mesh.triangles {
                    let v = &mesh.verts;
                    let p = (v[a] + v[b] + v[c]) * (1. / 3.);
                    let (y, _) = built.surface(&cfg, p.0, p.2).unwrap();
                    assert!((y - p.1).abs() < 1e-6, "{preset} {p:?}");
                }
                assert!(built.surface(&cfg, cfg.radius * 2., 0.).is_none());
            }
        }
    }

    #[test]
    fn rule_layout_with_erosion_and_cluster_filters() {
        let invalid = parse(br#"{"preset":"canyon","layout":"rules"}"#).unwrap();
        assert!(TerrainConfig::parse(&invalid).is_err());
        let params=parse(br#"{"preset":"alpine","layout":"rules","seed":22,"erosion":{},"radius":140,"height":24,"rings":40,"sectors":64}"#).unwrap();
        let terrain = TerrainConfig::parse(&params).unwrap().unwrap();
        let built = build_terrain_mesh(&terrain, [0.; 2], [0., 1., 0.]);
        let dummy = dummy_model();
        let req=parse(br#"{"appearance":"clay","instances":[{"model":"tree.glb","scatter":{"layout":"rules","count":300,"radius":110,"exclude_xz":[[-110,-110,36,110]]}}]}"#).unwrap();
        let run = || {
            parse_instance_groups(
                &req,
                Some((&terrain, &built)),
                [0.; 2],
                &mut |_| Ok(Arc::clone(&dummy)),
                1 << 28,
                &mut 0,
            )
            .unwrap()
            .remove(0)
            .items
        };
        let items = run();
        assert_eq!(items.len(), 300);
        for (a, b) in items.iter().zip(run()) {
            assert_eq!(a.mat, b.mat);
            assert!(a.mat[12] > 36.);
            let (h, _) = built
                .surface(&terrain, a.mat[12] as f64, a.mat[14] as f64)
                .unwrap();
            assert_eq!(h as f32, a.mat[13]);
        }
    }
    #[test]
    fn scatter_impossible_spacing_and_wetness() {
        let dummy = dummy_model();
        let terrain = TerrainConfig::preset("alpine").unwrap();
        let built = build_terrain_mesh(&terrain, [0.; 2], [0., 1., 0.]);
        let req = parse(br#"{"appearance":"clay","instances":[{"model":"tree.glb","scatter":{"count":20,"radius":10,"min_spacing_m":30,"wetness":[0,1]}}]}"#).unwrap();
        let build = |ground| {
            parse_instance_groups(
                &req,
                ground,
                [0.; 2],
                &mut |_| Ok(Arc::clone(&dummy)),
                1 << 28,
                &mut 0,
            )
        };
        assert!(build(None).is_err());
        assert_eq!(build(Some((&terrain, &built))).unwrap()[0].items.len(), 1);
    }

    #[test]
    fn scatter_determinism_and_slope_filter() {
        let dummy = dummy_model();
        let terrain = TerrainConfig::preset("alpine").unwrap();
        let built = build_terrain_mesh(&terrain, [0.; 2], [0., 1., 0.]);
        let req = parse(
            br#"{
                "op":"shot",
                "appearance":"clay",
                "instances":[{
                    "model":"bush.glb",
                    "wind_sway":0.5,
                    "crown_shadow":true,
                    "scatter":{"count":120,"radius":300,"min_radius":8,"seed":7,"max_slope_deg":28}
                }]
            }"#,
        )
        .unwrap();
        let mut b1 = 0usize;
        let g1 = parse_instance_groups(
            &req,
            Some((&terrain, &built)),
            [0.0, 0.0],
            &mut |_| Ok(Arc::clone(&dummy)),
            1 << 28,
            &mut b1,
        )
        .unwrap();
        let mut b2 = 0usize;
        let g2 = parse_instance_groups(
            &req,
            Some((&terrain, &built)),
            [0.0, 0.0],
            &mut |_| Ok(Arc::clone(&dummy)),
            1 << 28,
            &mut b2,
        )
        .unwrap();
        assert_eq!(g1.len(), 1);
        assert_eq!(g1[0].items.len(), g2[0].items.len());
        assert!(!g1[0].items.is_empty());
        assert_eq!(g1[0].items[0].mat, g2[0].items[0].mat);
    }
}
