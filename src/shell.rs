use crate::{
    R, fail,
    gpu::{
        RendererMode,
        shell::{
            GpuShellOutputs, ShellCameraView, ShellUniforms, ShellVertex,
            render_views as gpu_render_views,
        },
    },
    image::Image,
    json::*,
    math::{M, Q, V},
    model::{Model, bounds},
    system,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 10_000.0).round() / 10_000.0
    }
}

fn round2(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 100.0).round() / 100.0
    }
}

fn fract_f32(x: f32) -> f32 {
    x - x.floor()
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Debug)]
pub struct ShellConfig {
    pub preset: Option<String>,
    pub quality_mode: &'static str, // "fast" | "balanced" | "hero"
    pub layers: usize,
    pub length: f32,
    pub density: f32,
    pub clump: f32,
    pub taper: f32,
    pub curl: f32,
    pub flow: [f32; 3],
    pub gravity: [f32; 3],
    pub ao: f32,
    pub base_color: [f32; 3],
    pub tip_color: [f32; 3],
    pub seed: u32,
    pub up_min: f32,
    pub up_softness: f32,
    pub curvature_weight: f32,
    pub curvature_mode: String,
    pub exclude_materials: Vec<String>,
    pub exclude_groups: Vec<String>,
    pub exclude_boxes: Vec<([f64; 3], [f64; 3])>,
    pub cell_size: usize,
    pub renderer: RendererMode,
    pub export_path: Option<PathBuf>,
    pub export_mode: String,
    pub max_baked_triangles: usize,
}

#[derive(Clone, Copy)]
struct PresetDefaults {
    layers: usize,
    length_ratio: f64,
    density: f32,
    clump: f32,
    taper: f32,
    curl: f32,
    flow: [f32; 3],
    gravity: [f32; 3],
    ao: f32,
    base_color: [f32; 3],
    tip_color: [f32; 3],
    up_min: f32,
    up_softness: f32,
    curvature_weight: f32,
    curvature_mode: &'static str,
}

fn preset_defaults(preset: Option<&str>) -> R<PresetDefaults> {
    match preset {
        None | Some("custom") => Ok(PresetDefaults {
            layers: 24,
            length_ratio: 0.032,
            density: 72.0,
            clump: 0.35,
            taper: 0.70,
            curl: 0.15,
            flow: [0.0, 0.0, 0.0],
            gravity: [0.0, -0.35, 0.0],
            ao: 0.65,
            base_color: [0.32, 0.28, 0.24],
            tip_color: [0.68, 0.62, 0.54],
            up_min: -1.0,
            up_softness: 0.15,
            curvature_weight: 0.0,
            curvature_mode: "both",
        }),
        Some("fur") => Ok(PresetDefaults {
            layers: 28,
            length_ratio: 0.045,
            density: 110.0,
            clump: 0.45,
            taper: 0.88,
            curl: 0.22,
            flow: [0.0, -0.15, 0.22],
            gravity: [0.0, -0.55, 0.0],
            ao: 0.72,
            base_color: [0.24, 0.16, 0.10],
            tip_color: [0.76, 0.60, 0.40],
            up_min: -1.0,
            up_softness: 0.15,
            curvature_weight: 0.0,
            curvature_mode: "both",
        }),
        Some("rug") => Ok(PresetDefaults {
            layers: 20,
            length_ratio: 0.030,
            density: 80.0,
            clump: 0.30,
            taper: 0.25,
            curl: 0.40,
            flow: [0.12, 0.0, 0.08],
            gravity: [0.0, -0.22, 0.0],
            ao: 0.68,
            base_color: [0.42, 0.18, 0.16],
            tip_color: [0.74, 0.44, 0.36],
            up_min: 0.10,
            up_softness: 0.15,
            curvature_weight: 0.0,
            curvature_mode: "both",
        }),
        Some("moss") => Ok(PresetDefaults {
            layers: 24,
            length_ratio: 0.025,
            density: 135.0,
            clump: 0.65,
            taper: 0.62,
            curl: 0.30,
            flow: [0.0, 0.05, 0.0],
            gravity: [0.0, -0.10, 0.0],
            ao: 0.78,
            base_color: [0.10, 0.22, 0.08],
            tip_color: [0.40, 0.64, 0.22],
            up_min: 0.25,
            up_softness: 0.20,
            curvature_weight: 0.45,
            curvature_mode: "crevice",
        }),
        Some(other) => fail(&format!(
            "unknown shell preset '{other}'; expected fur, rug, or moss"
        )),
    }
}

fn opt_vec3(j: &J, key: &str, default: [f32; 3]) -> R<[f32; 3]> {
    if j[key] == J::Null {
        Ok(default)
    } else {
        let v = j[key].numbers::<3>()?;
        Ok([v[0] as f32, v[1] as f32, v[2] as f32])
    }
}

fn opt_strings(j: &J, key: &str) -> R<Vec<String>> {
    if j[key] == J::Null {
        return Ok(Vec::new());
    }
    j[key]
        .items()?
        .iter()
        .map(|item| item.s().map(|s| s.to_ascii_lowercase()))
        .collect()
}

/// The shell `fields` a preset stands for (`tool preset shell <name>`). `length` scales with the model, so it
/// is given apart as `length_of_diagonal` (default length = that fraction of the bounding-box diagonal).
pub(crate) fn preset_fields(name: &str) -> R<J> {
    let d = preset_defaults(Some(name))?;
    // f32 sources print at their written precision, not as widened binary fractions.
    let f = |x: f32| J::Num((f64::from(x) * 1e6).round() / 1e6);
    let v3 = |v: [f32; 3]| arr(v.map(f));
    Ok(obj([
        (
            "fields",
            obj([
                ("layers", num(d.layers)),
                ("density", f(d.density)),
                ("clump", f(d.clump)),
                ("taper", f(d.taper)),
                ("curl", f(d.curl)),
                ("flow", v3(d.flow)),
                ("gravity", v3(d.gravity)),
                ("ao", f(d.ao)),
                ("base_color", v3(d.base_color)),
                ("tip_color", v3(d.tip_color)),
                ("up_min", f(d.up_min)),
                ("up_softness", f(d.up_softness)),
                ("curvature_weight", f(d.curvature_weight)),
                ("curvature_mode", st(d.curvature_mode)),
            ]),
        ),
        ("length_of_diagonal", J::Num(d.length_ratio)),
    ]))
}

pub fn parse_config(j: &J, diag: f64) -> R<ShellConfig> {
    let preset = match j["preset"].s() {
        Ok(s) => Some(s.to_owned()),
        Err(_) if j["preset"] == J::Null => None,
        Err(e) => return Err(e),
    };
    let d = preset_defaults(preset.as_deref())?;

    let fast = j["fast"] == J::Bool(true);
    let hero = j["hero"] == J::Bool(true);
    if fast && hero {
        return fail("shell cannot specify both 'fast' and 'hero'");
    }
    let quality_mode = if hero {
        "hero"
    } else if fast {
        "fast"
    } else {
        "balanced"
    };

    let default_layers = if hero {
        48
    } else if fast {
        12
    } else {
        d.layers
    };
    // Ranges are the shell schema's (checked at the request boundary for JSON and CLI flags alike).
    let layers = j["layers"].opt_u(default_layers)?;
    let default_cell = if hero {
        512
    } else if fast {
        256
    } else {
        384
    };
    let cell_size = j["size"].opt_u(default_cell)?;

    let default_length = (d.length_ratio * diag.max(1e-3)).clamp(0.002, 2.0);
    let length = j["length"].opt_f(default_length)? as f32;
    let density = j["density"].opt_f(d.density as f64)? as f32;
    let clump = j["clump"].opt_f(d.clump as f64)? as f32;
    let taper = j["taper"].opt_f(d.taper as f64)? as f32;
    let curl = j["curl"].opt_f(d.curl as f64)? as f32;
    let flow = opt_vec3(j, "flow", d.flow)?;
    let gravity = opt_vec3(j, "gravity", d.gravity)?;
    let ao = j["ao"].opt_f(d.ao as f64)? as f32;
    let base_color = opt_vec3(j, "base_color", d.base_color)?;
    let tip_color = opt_vec3(j, "tip_color", d.tip_color)?;
    let seed = j["seed"].opt_u(1337)? as u32;

    let up_min = j["up_min"].opt_f(d.up_min as f64)? as f32;
    let up_softness = j["up_softness"].opt_f(d.up_softness as f64)? as f32;
    let curvature_weight = j["curvature_weight"].opt_f(d.curvature_weight as f64)? as f32;
    let curvature_mode = match j["curvature_mode"].s() {
        Ok(s) if matches!(s, "crevice" | "edge" | "both") => s.to_owned(),
        Ok(other) => {
            return fail(&format!(
                "unknown curvature_mode '{other}'; expected crevice, edge, or both"
            ));
        }
        Err(_) if j["curvature_mode"] == J::Null => d.curvature_mode.to_owned(),
        Err(e) => return Err(e),
    };

    let exclude_materials = opt_strings(j, "exclude_materials")?;
    let exclude_groups = opt_strings(j, "exclude_groups")?;
    let mut exclude_boxes = Vec::new();
    if j["exclude_boxes"] != J::Null {
        for item in j["exclude_boxes"].items()? {
            let b = item.obj()?;
            let min = b
                .get("min")
                .ok_or("exclude_boxes[] requires min")?
                .numbers::<3>()?;
            let max = b
                .get("max")
                .ok_or("exclude_boxes[] requires max")?
                .numbers::<3>()?;
            exclude_boxes.push((
                [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])],
                [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])],
            ));
        }
    }

    let renderer = match j["renderer"].s() {
        Ok(s) => crate::gpu::parse_renderer_mode(s)?,
        Err(_) if j["renderer"] == J::Null => {
            crate::gpu::parse_renderer_mode(system::default_renderer())?
        }
        Err(e) => return Err(e),
    };

    let export_path = match j["export"].s() {
        Ok(s) => Some(PathBuf::from(s)),
        Err(_) if j["export"] == J::Null => None,
        Err(e) => return Err(e),
    };
    let export_mode = match j["export_mode"].s() {
        Ok(s) if matches!(s, "engine-ready" | "baked-submesh") => s.to_owned(),
        Ok(other) => {
            return fail(&format!(
                "unknown export_mode '{other}'; expected engine-ready or baked-submesh"
            ));
        }
        Err(_) if j["export_mode"] == J::Null => "engine-ready".to_owned(),
        Err(e) => return Err(e),
    };
    let max_baked_triangles = j["max_baked_triangles"].opt_u(usize::MAX)?;

    Ok(ShellConfig {
        preset,
        quality_mode,
        layers,
        length,
        density,
        clump,
        taper,
        curl,
        flow,
        gravity,
        ao,
        base_color,
        tip_color,
        seed,
        up_min,
        up_softness,
        curvature_weight,
        curvature_mode,
        exclude_materials,
        exclude_groups,
        exclude_boxes,
        cell_size,
        renderer,
        export_path,
        export_mode,
        max_baked_triangles,
    })
}

fn match_pattern(name: &str, patterns: &[String]) -> bool {
    let low = name.to_ascii_lowercase();
    patterns.iter().any(|pat| {
        if let Some(stem) = pat.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
            low.contains(stem)
        } else if let Some(suf) = pat.strip_prefix('*') {
            low.ends_with(suf)
        } else if let Some(pre) = pat.strip_suffix('*') {
            low.starts_with(pre)
        } else {
            low == *pat || low.contains(pat)
        }
    })
}

fn quantize(p: V, scale: f64) -> [i64; 3] {
    let q = |x: f64| (x * scale).clamp(-9e15, 9e15).round() as i64;
    [q(p.0), q(p.1), q(p.2)]
}

struct ShellGeometry {
    verts: Vec<ShellVertex>,
    indices: Vec<u32>,
    mesh_vert_ranges: Vec<(usize, usize)>,
    has_uv: bool,
    lo: V,
    hi: V,
    diag: f64,
    active_centroid: V,
    active_normal: V,
    active_radius: f64,
    active_mask_area_ratio: f64,
    excluded_vertex_ratio: f64,
}

fn material_name(m: &Model, mat_idx: Option<usize>) -> &str {
    mat_idx
        .and_then(|i| m.doc["materials"].items().ok()?.get(i))
        .and_then(|mat| mat["name"].s().ok())
        .unwrap_or("")
}

fn build_shell_geometry(m: &Model, cfg: &ShellConfig) -> R<ShellGeometry> {
    if m.meshes.is_empty() {
        return fail("model contains no meshes");
    }
    let world = m.world(&m.rest);
    let mut positions = Vec::with_capacity(m.meshes.len());
    let mut normals = Vec::with_capacity(m.meshes.len());
    for mesh in &m.meshes {
        positions.push(mesh.skin(&world));
        normals.push(mesh.skin_normals(&world));
    }
    let (lo, hi) = bounds(&positions)?;
    let diag = (hi - lo).len().max(1e-4);
    let weld_scale = 1e4 / diag;

    // Welded curvature estimation (mirrors mesh_qa dihedral-angle curvature)
    let mut weld_map = BTreeMap::<[i64; 3], usize>::new();
    let mut welded_verts = Vec::with_capacity(m.meshes.len());
    let mut num_welded = 0usize;
    for pts in &positions {
        let mut wids = Vec::with_capacity(pts.len());
        for &p in pts {
            let id = *weld_map.entry(quantize(p, weld_scale)).or_insert_with(|| {
                let next = num_welded;
                num_welded += 1;
                next
            });
            wids.push(id);
        }
        welded_verts.push(wids);
    }

    struct TriInfo {
        normal: V,
        centroid: V,
        area: f64,
    }
    let mut tris = Vec::new();
    let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
    for (mesh_idx, mesh) in m.meshes.iter().enumerate() {
        let pts = &positions[mesh_idx];
        let wids = &welded_verts[mesh_idx];
        for &tri in &mesh.triangles {
            let p0 = pts[tri[0]];
            let p1 = pts[tri[1]];
            let p2 = pts[tri[2]];
            let cross = (p1 - p0).cross(p2 - p0);
            let area2 = cross.len();
            let normal = if area2 > 1e-14 {
                cross * (1.0 / area2)
            } else {
                V::Y
            };
            let w = [wids[tri[0]], wids[tri[1]], wids[tri[2]]];
            let tid = tris.len();
            tris.push(TriInfo {
                normal,
                centroid: (p0 + p1 + p2) * (1.0 / 3.0),
                area: 0.5 * area2,
            });
            for k in 0..3 {
                let a = w[k];
                let b = w[(k + 1) % 3];
                if a != b {
                    edge_faces
                        .entry((a.min(b), a.max(b)))
                        .or_default()
                        .push(tid);
                }
            }
        }
    }

    let mut convex_acc = vec![0.0f64; num_welded];
    let mut crevice_acc = vec![0.0f64; num_welded];
    let mut edge_weight = vec![0.0f64; num_welded];
    for ((u, v), faces) in edge_faces {
        if faces.len() != 2 {
            continue;
        }
        let t0 = &tris[faces[0]];
        let t1 = &tris[faces[1]];
        if t0.area <= 1e-14 || t1.area <= 1e-14 {
            continue;
        }
        let ang = (t0.normal.dot(t1.normal).clamp(-1.0, 1.0)).acos() / std::f64::consts::PI;
        let is_convex = t0.normal.dot(t1.centroid - t0.centroid) <= 0.0;
        let c_val = (ang * 2.5).clamp(0.0, 1.0);
        for w_id in [u, v] {
            if is_convex {
                convex_acc[w_id] += c_val;
            } else {
                crevice_acc[w_id] += c_val;
            }
            edge_weight[w_id] += 1.0;
        }
    }

    let mut out_verts = Vec::new();
    let mut out_indices = Vec::new();
    let mut mesh_vert_ranges = Vec::with_capacity(m.meshes.len());
    let mut has_any_uv = false;
    let mut total_verts = 0usize;
    let mut excluded_verts = 0usize;
    let mut total_area = 0.0f64;
    let mut active_area = 0.0f64;
    let mut act_centroid_sum = V::default();
    let mut act_norm_sum = V::default();

    for (mesh_idx, mesh) in m.meshes.iter().enumerate() {
        let start_v = out_verts.len();
        let base_v = start_v as u32;
        let pts = &positions[mesh_idx];
        let norms = &normals[mesh_idx];
        let wids = &welded_verts[mesh_idx];
        let uvs = mesh
            .uv
            .first()
            .and_then(|&(id, _)| m.uv(id, pts.len()).ok());
        if uvs.is_some() {
            has_any_uv = true;
        }

        let mat_name = material_name(m, mesh.material);
        let group_name = m.names.get(mesh.node).map(String::as_str).unwrap_or("");
        let mesh_excluded = match_pattern(mat_name, &cfg.exclude_materials)
            || match_pattern(group_name, &cfg.exclude_groups);

        let mut local_masks = Vec::with_capacity(pts.len());
        for vi in 0..pts.len() {
            total_verts += 1;
            let p = pts[vi];
            let n = if norms[vi].len() > 1e-9 {
                norms[vi].unit()
            } else {
                V::Y
            };
            let box_excluded = cfg.exclude_boxes.iter().any(|(bmin, bmax)| {
                p.0 >= bmin[0]
                    && p.0 <= bmax[0]
                    && p.1 >= bmin[1]
                    && p.1 <= bmax[1]
                    && p.2 >= bmin[2]
                    && p.2 <= bmax[2]
            });

            let mask = if mesh_excluded || box_excluded {
                excluded_verts += 1;
                0.0
            } else {
                let up_factor = if cfg.up_min <= -0.99 {
                    1.0
                } else {
                    smoothstep(
                        (cfg.up_min - cfg.up_softness) as f64,
                        (cfg.up_min + cfg.up_softness) as f64,
                        n.1,
                    )
                };
                let wid = wids[vi];
                let denom = edge_weight[wid].max(1.0);
                let conv = (convex_acc[wid] / denom).clamp(0.0, 1.0);
                let crev = (crevice_acc[wid] / denom).clamp(0.0, 1.0);
                let raw_curv = match cfg.curvature_mode.as_str() {
                    "crevice" => crev,
                    "edge" => conv,
                    _ => conv.max(crev),
                };
                let cw = cfg.curvature_weight as f64;
                let curv_factor = 1.0 - cw + cw * raw_curv;
                (up_factor * curv_factor).clamp(0.0, 1.0)
            };

            local_masks.push(mask);
            let tan = n.perp();
            let uv = uvs
                .as_ref()
                .map_or([0.0, 0.0], |u| [u[vi][0] as f32, u[vi][1] as f32]);
            out_verts.push(ShellVertex {
                pos: [p.0 as f32, p.1 as f32, p.2 as f32],
                norm: [n.0 as f32, n.1 as f32, n.2 as f32],
                uv,
                tan: [tan.0 as f32, tan.1 as f32, tan.2 as f32],
                mask: mask as f32,
            });
        }

        for &tri in &mesh.triangles {
            let p0 = pts[tri[0]];
            let p1 = pts[tri[1]];
            let p2 = pts[tri[2]];
            let area = 0.5 * (p1 - p0).cross(p2 - p0).len();
            total_area += area;
            let avg_mask = (local_masks[tri[0]] + local_masks[tri[1]] + local_masks[tri[2]]) / 3.0;
            if avg_mask > 0.05 && area > 1e-14 {
                active_area += area * avg_mask;
                let tc = (p0 + p1 + p2) * (1.0 / 3.0);
                let tn = (p1 - p0).cross(p2 - p0);
                let tn_u = if tn.len() > 1e-14 { tn.unit() } else { V::Y };
                act_centroid_sum = act_centroid_sum + tc * (area * avg_mask);
                act_norm_sum = act_norm_sum + tn_u * (area * avg_mask);
            }
            out_indices.push(base_v + tri[0] as u32);
            out_indices.push(base_v + tri[1] as u32);
            out_indices.push(base_v + tri[2] as u32);
        }
        mesh_vert_ranges.push((start_v, out_verts.len() - start_v));
    }

    if out_verts.is_empty() || out_indices.is_empty() {
        return fail("model contains no renderable triangles");
    }

    let model_center = (lo + hi) * 0.5;
    let active_centroid = if active_area > 1e-12 {
        act_centroid_sum * (1.0 / active_area)
    } else {
        model_center
    };
    let active_normal = if act_norm_sum.len() > 1e-9 {
        act_norm_sum.unit()
    } else {
        V::Y
    };

    let mut active_radius = 0.0f64;
    for v in &out_verts {
        if v.mask > 0.05 {
            let d = (V(v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64) - active_centroid).len();
            active_radius = active_radius.max(d);
        }
    }
    if active_radius < 1e-4 {
        active_radius = diag * 0.5;
    }

    Ok(ShellGeometry {
        verts: out_verts,
        indices: out_indices,
        mesh_vert_ranges,
        has_uv: has_any_uv,
        lo,
        hi,
        diag,
        active_centroid,
        active_normal,
        active_radius,
        active_mask_area_ratio: if total_area > 1e-14 {
            (active_area / total_area).clamp(0.0, 1.0)
        } else {
            0.0
        },
        excluded_vertex_ratio: if total_verts > 0 {
            excluded_verts as f64 / total_verts as f64
        } else {
            0.0
        },
    })
}

/// Column-major OpenGL look-at * perspective projection matrix (`aspect = 1.0`).
fn look_at_proj(eye: V, target: V, up_hint: V, fov_deg: f64, near: f64, far: f64) -> [f32; 16] {
    let f = (target - eye).unit();
    let up_u = if f.dot(up_hint).abs() > 0.98 {
        f.perp()
    } else {
        up_hint.unit()
    };
    let s = f.cross(up_u).unit();
    let u = s.cross(f).unit();

    let view = [
        [s.0, u.0, -f.0, 0.0],
        [s.1, u.1, -f.1, 0.0],
        [s.2, u.2, -f.2, 0.0],
        [-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0],
    ];

    let tan_half = (fov_deg.to_radians() * 0.5).tan().max(1e-4);
    let p00 = 1.0 / tan_half;
    let p11 = 1.0 / tan_half;
    let p22 = -(far + near) / (far - near);
    let p32 = -(2.0 * far * near) / (far - near);
    let proj = [
        [p00, 0.0, 0.0, 0.0],
        [0.0, p11, 0.0, 0.0],
        [0.0, 0.0, p22, -1.0],
        [0.0, 0.0, p32, 0.0],
    ];

    let mut m = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += proj[k][r] * view[c][k];
            }
            m[c * 4 + r] = sum as f32;
        }
    }
    m
}

struct DiagnosticCameraMeta {
    grazing_dist: f64,
    grazing_fov_deg: f64,
}

/// Builds 4 deterministic views: 3/4 Overview, Top Density, Grazing Layer Inspection, Mask & Flow.
fn build_diagnostic_views(
    geom: &ShellGeometry,
    cfg: &ShellConfig,
) -> ([ShellCameraView; 4], DiagnosticCameraMeta) {
    let center = (geom.lo + geom.hi) * 0.5;
    let radius = (geom.diag * 0.5).max(1e-4) + cfg.length as f64;
    let fov_overview = 38.0;
    let dist_overview = (radius / (fov_overview * 0.5_f64).to_radians().sin()) * 1.15;

    // 1. 3/4 Overview
    let az = 35.0_f64.to_radians();
    let el = 22.0_f64.to_radians();
    let dir_34 = V(az.sin() * el.cos(), el.sin(), az.cos() * el.cos()).unit();
    let eye_34 = center + dir_34 * dist_overview;
    let mvp_34 = look_at_proj(
        eye_34,
        center,
        V::Y,
        fov_overview,
        (dist_overview * 0.05).max(0.01),
        dist_overview * 4.0,
    );

    // 2. Top / Density View
    let el_top = 78.0_f64.to_radians();
    let az_top = 12.0_f64.to_radians();
    let dir_top = V(
        az_top.sin() * el_top.cos(),
        el_top.sin(),
        az_top.cos() * el_top.cos(),
    )
    .unit();
    let eye_top = center + dir_top * dist_overview;
    let mvp_top = look_at_proj(
        eye_top,
        center,
        V::Y,
        fov_overview,
        (dist_overview * 0.05).max(0.01),
        dist_overview * 4.0,
    );

    // 3. Grazing Close-up along stable tangent to active area centroid (exposes stratification cleanly)
    let n_act = geom.active_normal;
    let t_act = n_act.perp();
    let grazing_fov_deg = 32.0;
    let grazing_target = geom.active_centroid + n_act * (cfg.length as f64 * 0.35);
    let grazing_dir = (t_act + n_act * 0.28).unit();
    let grazing_dist = (geom.active_radius * 0.45).max(cfg.length as f64 * 4.5)
        / (grazing_fov_deg * 0.5_f64).to_radians().tan();
    let eye_grazing = grazing_target + grazing_dir * grazing_dist;
    let mvp_grazing = look_at_proj(
        eye_grazing,
        grazing_target,
        n_act,
        grazing_fov_deg,
        (grazing_dist * 0.04).max(0.005),
        (grazing_dist + geom.diag * 2.0).max(2.0),
    );

    let views = [
        ShellCameraView {
            mvp: mvp_34,
            render_mode: 0,
        },
        ShellCameraView {
            mvp: mvp_top,
            render_mode: 0,
        },
        ShellCameraView {
            mvp: mvp_grazing,
            render_mode: 0,
        },
        ShellCameraView {
            mvp: mvp_34,
            render_mode: 2,
        },
    ];
    (
        views,
        DiagnosticCameraMeta {
            grazing_dist,
            grazing_fov_deg,
        },
    )
}

/// Port of the GLSL `hash22` in gpu/shell.rs: p3 += dot(p3, p3.yzx + 33.33);
/// fract((p3.xx + p3.yz) * p3.zy).
#[inline]
fn hash22_cpu(px: f32, py: f32, seed: f32) -> (f32, f32) {
    let mut x = fract_f32((px + seed * 0.137) * 0.1031);
    let mut y = fract_f32((py + seed * 0.137) * 0.1030);
    let mut z = fract_f32((px + seed * 0.137) * 0.0973);
    let d = x * (y + 33.33) + y * (z + 33.33) + z * (x + 33.33);
    x += d;
    y += d;
    z += d;
    (fract_f32((x + y) * z), fract_f32((x + z) * y))
}

#[inline]
fn hash12_cpu(px: f32, py: f32, seed: f32) -> f32 {
    let mut x = fract_f32((px + seed * 0.071) * 0.1031);
    let mut y = fract_f32((py + seed * 0.071) * 0.1031);
    let mut z = fract_f32((px + seed * 0.071) * 0.1031);
    let d = x * (z + 33.33) + y * (x + 33.33) + z * (y + 33.33);
    x += d;
    y += d;
    z += d;
    fract_f32((x + y) * z)
}

#[inline]
fn transform_clip(mvp: &[f32; 16], p: [f32; 3]) -> [f32; 4] {
    [
        mvp[0] * p[0] + mvp[4] * p[1] + mvp[8] * p[2] + mvp[12],
        mvp[1] * p[0] + mvp[5] * p[1] + mvp[9] * p[2] + mvp[13],
        mvp[2] * p[0] + mvp[6] * p[1] + mvp[10] * p[2] + mvp[14],
        mvp[3] * p[0] + mvp[7] * p[1] + mvp[11] * p[2] + mvp[15],
    ]
}

#[inline]
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn cpu_render_single_view(
    verts: &[ShellVertex],
    indices: &[u32],
    u: &ShellUniforms,
    mvp: &[f32; 16],
    render_mode: i32,
    layers: usize,
    cell: usize,
) -> (Image, usize) {
    let mut rgb = [32u8, 36, 44].repeat(cell * cell);
    let mut zbuf = vec![1.0f32; cell * cell];
    let mut cov = vec![0u8; cell * cell];
    let seed = (u.seed % 10_000) as f32;

    let key = norm3([0.55, 0.78, 0.45]);
    let clump = u.clump;
    let taper = u.taper;
    let ao_strength = u.ao;

    let layer_count = layers.max(1);
    for inst in 0..layer_count {
        let h = if layer_count <= 1 {
            0.0
        } else {
            inst as f32 / (layer_count - 1) as f32
        };

        for tri in indices.as_chunks::<3>().0 {
            let mut sx = [0.0f32; 3];
            let mut sy = [0.0f32; 3];
            let mut sz = [0.0f32; 3];
            let mut inv_w = [0.0f32; 3];
            let mut tri_verts = [ShellVertex::default(); 3];
            let mut behind = false;
            let mut any_active = false;

            for (k, &vi) in tri.iter().enumerate() {
                let v = verts[vi as usize];
                if v.mask >= 0.02 {
                    any_active = true;
                }
                let n = norm3(v.norm);
                let dot_tn = v.tan[0] * n[0] + v.tan[1] * n[1] + v.tan[2] * n[2];
                let t = norm3([
                    v.tan[0] - n[0] * dot_tn,
                    v.tan[1] - n[1] * dot_tn,
                    v.tan[2] - n[2] * dot_tn,
                ]);
                let b = [
                    n[1] * t[2] - n[2] * t[1],
                    n[2] * t[0] - n[0] * t[2],
                    n[0] * t[1] - n[1] * t[0],
                ];
                let eff_len = u.length * v.mask;
                let dot_fn = u.flow[0] * n[0] + u.flow[1] * n[1] + u.flow[2] * n[2];
                let flow_t = [
                    u.flow[0] - n[0] * dot_fn,
                    u.flow[1] - n[1] * dot_fn,
                    u.flow[2] - n[2] * dot_fn,
                ];
                let ang = u.curl * h * std::f32::consts::TAU;
                let curl_scale = u.curl.abs() * 0.22 * h * eff_len;
                let c_a = ang.cos();
                let s_a = ang.sin();
                let pos = [
                    v.pos[0]
                        + n[0] * (h * eff_len)
                        + flow_t[0] * (h * eff_len)
                        + u.gravity[0] * (h * h * eff_len)
                        + (t[0] * c_a + b[0] * s_a) * curl_scale,
                    v.pos[1]
                        + n[1] * (h * eff_len)
                        + flow_t[1] * (h * eff_len)
                        + u.gravity[1] * (h * h * eff_len)
                        + (t[1] * c_a + b[1] * s_a) * curl_scale,
                    v.pos[2]
                        + n[2] * (h * eff_len)
                        + flow_t[2] * (h * eff_len)
                        + u.gravity[2] * (h * h * eff_len)
                        + (t[2] * c_a + b[2] * s_a) * curl_scale,
                ];
                let clip = transform_clip(mvp, pos);
                if clip[3] <= 1e-4 {
                    behind = true;
                    break;
                }
                let iw = 1.0 / clip[3];
                let ndc_x = clip[0] * iw;
                let ndc_y = clip[1] * iw;
                let ndc_z = clip[2] * iw;
                sx[k] = (ndc_x * 0.5 + 0.5) * cell as f32;
                sy[k] = (0.5 - ndc_y * 0.5) * cell as f32;
                sz[k] = ndc_z * 0.5 + 0.5;
                inv_w[k] = iw;
                tri_verts[k] = v;
            }
            if behind || (inst > 0 && !any_active) {
                continue;
            }

            let area = (sx[1] - sx[0]) * (sy[2] - sy[0]) - (sy[1] - sy[0]) * (sx[2] - sx[0]);
            if area.abs() < 1e-4 {
                continue;
            }
            let min_x = sx[0].min(sx[1]).min(sx[2]).floor().max(0.0) as usize;
            let max_x = sx[0].max(sx[1]).max(sx[2]).ceil().min((cell - 1) as f32) as usize;
            let min_y = sy[0].min(sy[1]).min(sy[2]).floor().max(0.0) as usize;
            let max_y = sy[0].max(sy[1]).max(sy[2]).ceil().min((cell - 1) as f32) as usize;

            let inv_area = 1.0 / area;
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let fy = py as f32 + 0.5;
                    let w0 = ((sx[1] - fx) * (sy[2] - fy) - (sy[1] - fy) * (sx[2] - fx)) * inv_area;
                    let w1 = ((sx[2] - fx) * (sy[0] - fy) - (sy[2] - fy) * (sx[0] - fx)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let z = sz[0] * w0 + sz[1] * w1 + sz[2] * w2;
                    let pidx = py * cell + px;
                    if z < 0.0 || z > 1.0 || z > zbuf[pidx] {
                        continue;
                    }

                    // Perspective-correct interpolation weights
                    let pw0 = w0 * inv_w[0];
                    let pw1 = w1 * inv_w[1];
                    let pw2 = w2 * inv_w[2];
                    let pw_sum = (pw0 + pw1 + pw2).max(1e-8);
                    let a0 = pw0 / pw_sum;
                    let a1 = pw1 / pw_sum;
                    let a2 = pw2 / pw_sum;

                    let mask =
                        tri_verts[0].mask * a0 + tri_verts[1].mask * a1 + tri_verts[2].mask * a2;
                    if inst > 0 && mask < 0.02 {
                        continue;
                    }

                    let wn = norm3([
                        tri_verts[0].norm[0] * a0
                            + tri_verts[1].norm[0] * a1
                            + tri_verts[2].norm[0] * a2,
                        tri_verts[0].norm[1] * a0
                            + tri_verts[1].norm[1] * a1
                            + tri_verts[2].norm[1] * a2,
                        tri_verts[0].norm[2] * a0
                            + tri_verts[1].norm[2] * a1
                            + tri_verts[2].norm[2] * a2,
                    ]);
                    let base_p = [
                        tri_verts[0].pos[0] * a0
                            + tri_verts[1].pos[0] * a1
                            + tri_verts[2].pos[0] * a2,
                        tri_verts[0].pos[1] * a0
                            + tri_verts[1].pos[1] * a1
                            + tri_verts[2].pos[1] * a2,
                        tri_verts[0].pos[2] * a0
                            + tri_verts[1].pos[2] * a1
                            + tri_verts[2].pos[2] * a2,
                    ];

                    if render_mode == 1 {
                        zbuf[pidx] = z;
                        cov[pidx] = 1;
                        continue;
                    }

                    let ndl = (wn[0] * key[0] + wn[1] * key[1] + wn[2] * key[2]).max(0.0);
                    let hemi = 0.32 + 0.18 * wn[1];

                    if render_mode == 2 {
                        let base_col = if mask < 0.02 {
                            [0.14, 0.16, 0.21]
                        } else if mask < 0.5 {
                            mix3([0.12, 0.62, 0.54], [0.32, 0.86, 0.42], mask * 2.0)
                        } else {
                            mix3([0.32, 0.86, 0.42], [0.96, 0.72, 0.18], (mask - 0.5) * 2.0)
                        };
                        let wt = norm3([
                            tri_verts[0].tan[0] * a0
                                + tri_verts[1].tan[0] * a1
                                + tri_verts[2].tan[0] * a2,
                            tri_verts[0].tan[1] * a0
                                + tri_verts[1].tan[1] * a1
                                + tri_verts[2].tan[1] * a2,
                            tri_verts[0].tan[2] * a0
                                + tri_verts[1].tan[2] * a1
                                + tri_verts[2].tan[2] * a2,
                        ]);
                        let flow_len =
                            (u.flow[0] * u.flow[0] + u.flow[1] * u.flow[1] + u.flow[2] * u.flow[2])
                                .sqrt();
                        let fd = if flow_len > 1e-4 { norm3(u.flow) } else { wt };
                        let stripe = 0.88
                            + 0.12
                                * ((base_p[0] * fd[0] + base_p[1] * fd[1] + base_p[2] * fd[2])
                                    * u.coord_scale
                                    * 28.0)
                                    .sin();
                        let scale = (0.55 + 0.45 * ndl + 0.2 * hemi) * stripe;
                        zbuf[pidx] = z;
                        cov[pidx] = 1;
                        rgb[pidx * 3] = (base_col[0] * scale * 255.0).clamp(0.0, 255.0) as u8;
                        rgb[pidx * 3 + 1] = (base_col[1] * scale * 255.0).clamp(0.0, 255.0) as u8;
                        rgb[pidx * 3 + 2] = (base_col[2] * scale * 255.0).clamp(0.0, 255.0) as u8;
                        continue;
                    }

                    let col = if inst == 0 {
                        let root_col = mix3(
                            [
                                u.base_color[0] * 0.68,
                                u.base_color[1] * 0.68,
                                u.base_color[2] * 0.68,
                            ],
                            u.base_color,
                            mask,
                        );
                        let shade = (0.45 * ndl + 0.65 * hemi) * (1.0 - ao_strength * 0.55);
                        [
                            root_col[0] * shade,
                            root_col[1] * shade,
                            root_col[2] * shade,
                        ]
                    } else {
                        let (sx_c, sy_c) = if u.has_uv {
                            (
                                tri_verts[0].uv[0] * a0
                                    + tri_verts[1].uv[0] * a1
                                    + tri_verts[2].uv[0] * a2,
                                tri_verts[0].uv[1] * a0
                                    + tri_verts[1].uv[1] * a1
                                    + tri_verts[2].uv[1] * a2,
                            )
                        } else {
                            let ax = wn[0].abs();
                            let ay = wn[1].abs();
                            let az = wn[2].abs();
                            if ay >= ax && ay >= az {
                                (base_p[0] * u.coord_scale, base_p[2] * u.coord_scale)
                            } else if ax >= az {
                                (base_p[1] * u.coord_scale, base_p[2] * u.coord_scale)
                            } else {
                                (base_p[0] * u.coord_scale, base_p[1] * u.coord_scale)
                            }
                        };
                        let dens = u.density.max(2.0);
                        let mut px_c = sx_c * dens;
                        let mut py_c = sy_c * dens;
                        let rot = u.curl * h * 2.4;
                        let cr = rot.cos();
                        let sr = rot.sin();
                        let ox = 0.35 * h * u.curl.abs();
                        let oy = -0.25 * h * u.curl.abs();
                        px_c += cr * ox - sr * oy;
                        py_c += sr * ox + cr * oy;

                        let ix = px_c.floor();
                        let iy = py_c.floor();
                        let (jx, jy) = hash22_cpu(ix, iy, seed);

                        let cscale = 0.65 + (0.18 - 0.65) * clump;
                        let cx_i = (px_c * cscale).floor();
                        let cy_i = (py_c * cscale).floor();
                        let (cjx, cjy) = hash22_cpu(cx_i, cy_i, seed);
                        let cl_x = (cx_i + 0.2 + 0.6 * cjx) / cscale;
                        let cl_y = (cy_i + 0.2 + 0.6 * cjy) / cscale;

                        let fx_p =
                            (ix + 0.18 + 0.64 * jx) * (1.0 - clump * 0.72) + cl_x * (clump * 0.72);
                        let fy_p =
                            (iy + 0.18 + 0.64 * jy) * (1.0 - clump * 0.72) + cl_y * (clump * 0.72);
                        let dist = ((px_c - fx_p).powi(2) + (py_c - fy_p).powi(2)).sqrt();

                        let rh = hash12_cpu(ix + 3.1, iy + 7.7, seed);
                        let max_h = (0.28 + 0.72 * rh) * (0.25 + 0.75 * mask);
                        if h > max_h {
                            continue;
                        }
                        let base_r = 0.46 * (1.0 + 0.32 * clump);
                        let rad = (base_r * (1.0 - taper * h.powf(0.75))).max(0.035);
                        if dist > rad {
                            continue;
                        }

                        let ao = (1.0 - ao_strength) + ao_strength * h.powf(0.62);
                        let albedo = mix3(u.base_color, u.tip_color, h.powf(0.85));
                        let shade = (0.72 * ndl + 0.58 * hemi) * ao;
                        [albedo[0] * shade, albedo[1] * shade, albedo[2] * shade]
                    };

                    zbuf[pidx] = z;
                    cov[pidx] = 1;
                    rgb[pidx * 3] = (col[0] * 255.0).clamp(0.0, 255.0) as u8;
                    rgb[pidx * 3 + 1] = (col[1] * 255.0).clamp(0.0, 255.0) as u8;
                    rgb[pidx * 3 + 2] = (col[2] * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    let covered = cov.iter().filter(|&&c| c != 0).count();
    (
        Image {
            w: cell,
            h: cell,
            rgb,
        },
        covered,
    )
}

fn cpu_render_views(
    verts: &[ShellVertex],
    indices: &[u32],
    u: &ShellUniforms,
    views: &[ShellCameraView],
    cell: usize,
) -> GpuShellOutputs {
    let (_, base_silhouette_px) =
        cpu_render_single_view(verts, indices, u, &views[0].mvp, 1, 1, cell);
    let mut out = Vec::with_capacity(views.len());
    let mut shell_silhouette_px = base_silhouette_px;
    for (idx, view) in views.iter().enumerate() {
        let l = if view.render_mode == 2 { 1 } else { u.layers };
        let (img, cov) =
            cpu_render_single_view(verts, indices, u, &view.mvp, view.render_mode, l, cell);
        if idx == 0 {
            shell_silhouette_px = cov;
        }
        out.push(img);
    }
    GpuShellOutputs {
        views: out,
        base_silhouette_px,
        shell_silhouette_px,
    }
}

fn compose_diagnostic_grid(views: &[Image], cell: usize) -> Image {
    let mut grid = Image::new(cell * 2, cell * 2);
    let offsets = [(0, 0), (cell, 0), (0, cell), (cell, cell)];
    let labels = [
        "1. 3/4 OVERVIEW",
        "2. TOP / DENSITY",
        "3. GRAZING / LAYERS",
        "4. MASK & FLOW",
    ];
    for (idx, ((ox, oy), label)) in offsets.into_iter().zip(labels).enumerate() {
        if let Some(panel) = views.get(idx) {
            grid.paste(ox, oy, panel);
        }
        for y in oy..(oy + 22).min(grid.h) {
            for x in ox..(ox + cell).min(grid.w) {
                let n = (y * grid.w + x) * 3;
                grid.rgb[n] = grid.rgb[n] / 3 + 10;
                grid.rgb[n + 1] = grid.rgb[n + 1] / 3 + 12;
                grid.rgb[n + 2] = grid.rgb[n + 2] / 3 + 16;
            }
        }
        crate::text::draw(&mut grid, ox + 8, oy + 6, label);
    }
    grid
}

fn parse_f32_triplet(s: &str, flag: &str) -> R<[f64; 3]> {
    let parts: Vec<f64> = s
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.parse::<f64>()
                .map_err(|_| format!("invalid float in {flag}: '{p}'"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.len() != 3 {
        return fail(&format!("{flag} expects 3 comma-separated floats (x,y,z)"));
    }
    Ok([parts[0], parts[1], parts[2]])
}

/// Parses direct single-command CLI flags (`formframe shell model.glb --preset fur ...`) into a validated JSON job.
pub fn parse_cli(args: &[String]) -> R<J> {
    let mut map = BTreeMap::new();
    map.insert("op".to_owned(), st("shell"));
    let mut model: Option<String> = None;
    let mut exclude_boxes = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next_val = |idx: usize, flag: &str| -> R<String> {
            args.get(idx + 1)
                .cloned()
                .ok_or_else(|| format!("missing {flag} value").into())
        };
        match a {
            "--fast" => {
                map.insert("fast".to_owned(), J::Bool(true));
                i += 1;
            }
            "--hero" => {
                map.insert("hero".to_owned(), J::Bool(true));
                i += 1;
            }
            "--preset" => {
                map.insert("preset".to_owned(), st(&next_val(i, a)?));
                i += 2;
            }
            "--layers" => {
                let n: usize = next_val(i, a)?
                    .parse()
                    .map_err(|_| "invalid --layers integer")?;
                map.insert("layers".to_owned(), num(n));
                i += 2;
            }
            "--size" => {
                let n: usize = next_val(i, a)?
                    .parse()
                    .map_err(|_| "invalid --size integer")?;
                map.insert("size".to_owned(), num(n));
                i += 2;
            }
            "--seed" => {
                let n: usize = next_val(i, a)?
                    .parse()
                    .map_err(|_| "invalid --seed integer")?;
                map.insert("seed".to_owned(), num(n));
                i += 2;
            }
            "--length" | "--density" | "--clump" | "--taper" | "--curl" | "--ao" | "--up-min"
            | "--up-softness" | "--curvature-weight" => {
                let v: f64 = next_val(i, a)?
                    .parse()
                    .map_err(|_| format!("invalid float for {a}"))?;
                let key = a.trim_start_matches("--").replace('-', "_");
                map.insert(key, J::Num(v));
                i += 2;
            }
            "--flow" | "--gravity" | "--base-color" | "--tip-color" => {
                let v = parse_f32_triplet(&next_val(i, a)?, a)?;
                let key = a.trim_start_matches("--").replace('-', "_");
                map.insert(key, nums(v));
                i += 2;
            }
            "--curvature-mode" => {
                map.insert("curvature_mode".to_owned(), st(&next_val(i, a)?));
                i += 2;
            }
            "--exclude-materials" | "--exclude-groups" => {
                let list: Vec<J> = next_val(i, a)?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(st)
                    .collect();
                let key = a.trim_start_matches("--").replace('-', "_");
                map.insert(key, arr(list));
                i += 2;
            }
            "--exclude-box" => {
                let vals: Vec<f64> = next_val(i, a)?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|p| {
                        p.parse::<f64>()
                            .map_err(|_| "invalid float in --exclude-box")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if vals.len() != 6 {
                    return fail("--exclude-box expects 6 floats: minX,minY,minZ,maxX,maxY,maxZ");
                }
                exclude_boxes.push(obj([
                    ("min", nums([vals[0], vals[1], vals[2]])),
                    ("max", nums([vals[3], vals[4], vals[5]])),
                ]));
                i += 2;
            }
            "--output" | "-o" => {
                map.insert("output".to_owned(), st(&next_val(i, a)?));
                i += 2;
            }
            "--export" => {
                map.insert("export".to_owned(), st(&next_val(i, a)?));
                i += 2;
            }
            "--export-mode" => {
                map.insert("export_mode".to_owned(), st(&next_val(i, a)?));
                i += 2;
            }
            "--max-baked-triangles" => {
                let n: usize = next_val(i, a)?
                    .parse()
                    .map_err(|_| "invalid --max-baked-triangles integer")?;
                map.insert("max_baked_triangles".to_owned(), num(n));
                i += 2;
            }
            _ if !a.starts_with('-') && model.is_none() => {
                model = Some(a.to_owned());
                i += 1;
            }
            other => {
                return fail(&format!(
                    "unknown or unexpected shell CLI argument '{other}'"
                ));
            }
        }
    }
    if !exclude_boxes.is_empty() {
        map.insert("exclude_boxes".to_owned(), arr(exclude_boxes));
    }
    let m_path = model.ok_or("shell requires a model path (.glb)")?;
    map.insert("model".to_owned(), st(&m_path));
    Ok(J::Obj(map))
}

fn resolve_output_path(model_path: &str, out_field: &J) -> PathBuf {
    if let Ok(s) = out_field.s() {
        return PathBuf::from(s);
    }
    let mp = Path::new(model_path);
    mp.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(
            || PathBuf::from("shell_diagnostic_grid.png"),
            |dir| dir.join("shell_diagnostic_grid.png"),
        )
}

fn append_extra_aligned(extra: &mut Vec<u8>, bytes: &[u8]) -> usize {
    let aligned = extra.len().next_multiple_of(4);
    extra.resize(aligned, 0);
    let off = extra.len();
    extra.extend_from_slice(bytes);
    off
}

fn attach_shell_extras(doc: &mut J, shell_meta: J) {
    if doc["asset"] == J::Null {
        doc["asset"] = obj([("version", st("2.0"))]);
    }
    if doc["asset"]["extras"] == J::Null {
        doc["asset"]["extras"] = obj([]);
    }
    doc["asset"]["extras"]["formframe_shell"] = shell_meta;
}

fn pack_f32_slice(vals: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vals.len() * 4);
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn shell_export_metadata(cfg: &ShellConfig, geom: &ShellGeometry, mode: &str) -> J {
    obj([
        ("version", num(1)),
        ("export_mode", st(mode)),
        ("attribute", st("_SHELL_MASK")),
        ("preset", cfg.preset.as_deref().map_or(J::Null, st)),
        ("layers", num(cfg.layers)),
        ("length", J::Num(round4(cfg.length as f64))),
        ("density", J::Num(round2(cfg.density as f64))),
        ("clump", J::Num(round4(cfg.clump as f64))),
        ("taper", J::Num(round4(cfg.taper as f64))),
        ("curl", J::Num(round4(cfg.curl as f64))),
        (
            "flow",
            nums([cfg.flow[0] as f64, cfg.flow[1] as f64, cfg.flow[2] as f64]),
        ),
        (
            "gravity",
            nums([
                cfg.gravity[0] as f64,
                cfg.gravity[1] as f64,
                cfg.gravity[2] as f64,
            ]),
        ),
        ("ao", J::Num(round4(cfg.ao as f64))),
        (
            "base_color",
            nums([
                cfg.base_color[0] as f64,
                cfg.base_color[1] as f64,
                cfg.base_color[2] as f64,
            ]),
        ),
        (
            "tip_color",
            nums([
                cfg.tip_color[0] as f64,
                cfg.tip_color[1] as f64,
                cfg.tip_color[2] as f64,
            ]),
        ),
        ("seed", num(cfg.seed as usize)),
        ("coord_scale", J::Num(round4(1.0 / geom.diag.max(1e-4)))),
        ("has_uv", J::Bool(geom.has_uv)),
        (
            "active_mask_area_ratio",
            J::Num(round4(geom.active_mask_area_ratio)),
        ),
        (
            "excluded_vertex_ratio",
            J::Num(round4(geom.excluded_vertex_ratio)),
        ),
    ])
}

fn export_engine_ready(m: &Model, geom: &ShellGeometry, cfg: &ShellConfig, dst: &Path) -> R<J> {
    let mut doc = m.doc.clone();
    let mut extra = Vec::new();
    let base_aligned = m.bin.len().next_multiple_of(4);

    let mut prim_counter = BTreeMap::<usize, usize>::new();
    let mut written_prims = BTreeMap::<(usize, usize), usize>::new();
    let mut attached_primitives = 0usize;

    for (mesh_idx, mesh) in m.meshes.iter().enumerate() {
        let Some(&(v_start, v_len)) = geom.mesh_vert_ranges.get(mesh_idx) else {
            continue;
        };
        let node_obj = doc["nodes"]
            .items()?
            .get(mesh.node)
            .ok_or("invalid mesh node")?;
        let gltf_mesh_idx = node_obj["mesh"].u()?;
        let prim_idx = *prim_counter
            .entry(mesh.node)
            .and_modify(|c| *c += 1)
            .or_insert(0);

        let acc_idx = if let Some(&existing) = written_prims.get(&(gltf_mesh_idx, prim_idx)) {
            existing
        } else {
            let mut packed = Vec::with_capacity(v_len * 4);
            for sv in &geom.verts[v_start..v_start + v_len] {
                let n = norm3(sv.norm);
                let flow_len = (cfg.flow[0] * cfg.flow[0]
                    + cfg.flow[1] * cfg.flow[1]
                    + cfg.flow[2] * cfg.flow[2])
                    .sqrt();
                let dir = if flow_len > 1e-4 {
                    let dot_fn = cfg.flow[0] * n[0] + cfg.flow[1] * n[1] + cfg.flow[2] * n[2];
                    let proj = [
                        cfg.flow[0] - n[0] * dot_fn,
                        cfg.flow[1] - n[1] * dot_fn,
                        cfg.flow[2] - n[2] * dot_fn,
                    ];
                    let pl = (proj[0] * proj[0] + proj[1] * proj[1] + proj[2] * proj[2]).sqrt();
                    if pl > 1e-5 {
                        [proj[0] / pl, proj[1] / pl, proj[2] / pl]
                    } else {
                        norm3(sv.tan)
                    }
                } else {
                    norm3(sv.tan)
                };
                packed.extend_from_slice(&[sv.mask, dir[0], dir[1], dir[2]]);
            }
            let bytes = pack_f32_slice(&packed);
            let off = append_extra_aligned(&mut extra, &bytes);
            let bv = doc["bufferViews"].push(obj([
                ("buffer", num(0)),
                ("byteOffset", num(base_aligned + off)),
                ("byteLength", num(bytes.len())),
                ("target", num(34962)),
            ]))?;
            let acc = doc["accessors"].push(obj([
                ("bufferView", num(bv)),
                ("componentType", num(5126)),
                ("count", num(v_len)),
                ("type", st("VEC4")),
            ]))?;
            written_prims.insert((gltf_mesh_idx, prim_idx), acc);
            acc
        };

        let meshes_arr = match &mut doc["meshes"] {
            J::Arr(a) => a,
            _ => return fail("glTF missing meshes array"),
        };
        let gltf_mesh = meshes_arr
            .get_mut(gltf_mesh_idx)
            .ok_or("invalid glTF mesh index")?;
        let prims = match &mut gltf_mesh["primitives"] {
            J::Arr(a) => a,
            _ => return fail("glTF mesh missing primitives"),
        };
        let prim = prims.get_mut(prim_idx).ok_or("invalid primitive index")?;
        prim["attributes"]["_SHELL_MASK"] = num(acc_idx);
        attached_primitives += 1;
    }

    let meta = shell_export_metadata(cfg, geom, "engine-ready");
    attach_shell_extras(&mut doc, meta.clone());

    let sidecar_path = dst.with_extension("shell.json");
    let mut sidecar = crate::Output::new(&sidecar_path)?;
    use std::io::Write;
    sidecar.file.write_all(meta.dump().as_bytes())?;
    sidecar.finish()?;

    crate::model::write_glb(doc, &m.bin, &extra, dst)?.finish()?;

    Ok(obj([
        ("path", st(&dst.to_string_lossy())),
        ("mode", st("engine-ready")),
        ("sidecar_json", st(&sidecar_path.to_string_lossy())),
        ("attribute", st("_SHELL_MASK")),
        ("attached_primitives", num(attached_primitives)),
        ("preserved_rigging", J::Bool(true)),
        (
            "preserved_animations",
            J::Bool(m.doc["animations"] != J::Null),
        ),
        ("warnings", arr([])),
    ]))
}

fn build_procedural_fiber_png(cfg: &ShellConfig, dst: &Path) -> R<Vec<u8>> {
    let size = 256usize;
    let seed = (cfg.seed % 10_000) as f32;
    let clump = cfg.clump.clamp(0.0, 1.0);
    let dens = 16.0f32;
    let cscale = 0.50 + (0.25 - 0.50) * clump;

    let mut rgb_premul = vec![0u8; size * size * 3];
    let mut alpha_rgb = vec![0u8; size * size * 3];

    for py in 0..size {
        for px in 0..size {
            let u = px as f32 / size as f32;
            let v = py as f32 / size as f32;
            let sx = u * dens;
            let sy = v * dens;
            let ix = sx.floor();
            let iy = sy.floor();
            let wx = ((ix as i32).rem_euclid(16)) as f32;
            let wy = ((iy as i32).rem_euclid(16)) as f32;
            let (jx, jy) = hash22_cpu(wx, wy, seed);

            let cx_i = ((sx * cscale).floor() as i32).rem_euclid(8) as f32;
            let cy_i = ((sy * cscale).floor() as i32).rem_euclid(8) as f32;
            let (cjx, cjy) = hash22_cpu(cx_i, cy_i, seed);
            let cl_x = ((sx * cscale).floor() + 0.2 + 0.6 * cjx) / cscale;
            let cl_y = ((sy * cscale).floor() + 0.2 + 0.6 * cjy) / cscale;

            let fx_p = (ix + 0.18 + 0.64 * jx) * (1.0 - clump * 0.65) + cl_x * (clump * 0.65);
            let fy_p = (iy + 0.18 + 0.64 * jy) * (1.0 - clump * 0.65) + cl_y * (clump * 0.65);
            let dist = ((sx - fx_p).powi(2) + (sy - fy_p).powi(2)).sqrt();

            let r_max = 0.44 * (1.0 + 0.12 * clump);
            let cell_h = 0.62 + 0.38 * hash12_cpu(wx + 11.3, wy + 5.9, seed);
            let radial = (1.0 - (dist / r_max).clamp(0.0, 1.0).powf(1.35)).max(0.0);
            let alpha_f = (radial as f64) * (cell_h as f64);
            let a_u8 = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
            let tone = 0.78 + 0.22 * hash12_cpu(wx + 3.1, wy + 7.7, seed);

            let idx = (py * size + px) * 3;
            alpha_rgb[idx] = a_u8;
            alpha_rgb[idx + 1] = a_u8;
            alpha_rgb[idx + 2] = a_u8;
            // Store tile brightness weighted by white albedo (Vertex COLOR_0 supplies base/tip/AO gradient);
            // pre-multiply for Image::staged's alpha un-premultiply pass.
            let c_u8 = (tone * 255.0).round().clamp(0.0, 255.0) as u32;
            let premul = ((c_u8 * a_u8 as u32 + 127) / 255).min(255) as u8;
            rgb_premul[idx] = premul;
            rgb_premul[idx + 1] = premul;
            rgb_premul[idx + 2] = premul;
        }
    }

    let rgb_img = Image {
        w: size,
        h: size,
        rgb: rgb_premul,
    };
    let alpha_img = Image {
        w: size,
        h: size,
        rgb: alpha_rgb,
    };
    let scratch = dst.with_extension("shell_tex.bake");
    let file = rgb_img.staged(&scratch, Some(&alpha_img))?;
    let bytes = std::fs::read(&file.tmp)?;
    drop(file);
    Ok(bytes)
}

fn active_triangles(geom: &ShellGeometry) -> impl Iterator<Item = [usize; 3]> + '_ {
    // Extract ONLY active triangles (skip zero-mask excluded areas completely)
    geom.indices.as_chunks::<3>().0.iter().filter_map(|tri| {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let v0 = geom.verts[i0];
        let v1 = geom.verts[i1];
        let v2 = geom.verts[i2];
        if v0.mask <= 0.05 && v1.mask <= 0.05 && v2.mask <= 0.05 {
            return None;
        }
        let p0 = V(v0.pos[0] as f64, v0.pos[1] as f64, v0.pos[2] as f64);
        let p1 = V(v1.pos[0] as f64, v1.pos[1] as f64, v1.pos[2] as f64);
        let p2 = V(v2.pos[0] as f64, v2.pos[1] as f64, v2.pos[2] as f64);
        if (p1 - p0).cross(p2 - p0).len() <= 1e-14 {
            return None;
        }
        Some([i0, i1, i2])
    })
}

fn export_baked_submesh(
    m: &Model,
    geom: &ShellGeometry,
    cfg: &ShellConfig,
    dst: &Path,
    active_src_tris: usize,
    effective_layers: usize,
) -> R<J> {
    let mut doc = m.doc.clone();
    let mut extra = Vec::new();
    let base_aligned = m.bin.len().next_multiple_of(4);
    let mut warnings = Vec::new();

    let total_src_tris = geom.indices.len() / 3;
    let meta = shell_export_metadata(cfg, geom, "baked-submesh");
    attach_shell_extras(&mut doc, meta);

    if active_src_tris == 0 {
        warnings.push(st("no_active_triangles_to_bake"));
        crate::model::write_glb(doc, &m.bin, &extra, dst)?.finish()?;
        return Ok(obj([
            ("path", st(&dst.to_string_lossy())),
            ("mode", st("baked-submesh")),
            ("active_source_triangles", num(0)),
            ("source_triangles", num(total_src_tris)),
            ("baked_layers", num(0)),
            ("baked_triangles", num(0)),
            ("preserved_rigging", J::Bool(true)),
            ("warnings", arr(warnings)),
        ]));
    }

    let mut active_tris = Vec::with_capacity(active_src_tris);
    active_tris.extend(active_triangles(geom));
    if effective_layers < cfg.layers.saturating_sub(1) {
        warnings.push(st("baked_layers_clamped_to_max_triangles"));
    }
    let baked_triangles = active_src_tris * effective_layers;
    if baked_triangles > 100_000 {
        warnings.push(st("high_baked_triangle_count"));
    }

    // Embed procedural alpha-masked fiber texture
    let tex_png = build_procedural_fiber_png(cfg, dst)?;
    let tex_off = append_extra_aligned(&mut extra, &tex_png);
    let tex_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + tex_off)),
        ("byteLength", num(tex_png.len())),
    ]))?;
    let img_idx = doc["images"].push(obj([
        ("bufferView", num(tex_bv)),
        ("mimeType", st("image/png")),
        ("name", st("formframe_shell_fiber")),
    ]))?;
    let sampler_idx = doc["samplers"].push(obj([
        ("magFilter", num(9729)),
        ("minFilter", num(9987)),
        ("wrapS", num(10497)),
        ("wrapT", num(10497)),
    ]))?;
    let texture_idx = doc["textures"].push(obj([
        ("source", num(img_idx)),
        ("sampler", num(sampler_idx)),
    ]))?;
    let mat_idx = doc["materials"].push(obj([
        ("name", st("formframe_shell_baked")),
        (
            "pbrMetallicRoughness",
            obj([
                ("baseColorTexture", obj([("index", num(texture_idx))])),
                ("metallicFactor", J::Num(0.0)),
                ("roughnessFactor", J::Num(0.85)),
            ]),
        ),
        ("alphaMode", st("MASK")),
        ("alphaCutoff", J::Num(0.5)),
        ("doubleSided", J::Bool(true)),
    ]))?;

    let vert_total = active_src_tris * 3 * effective_layers;
    let mut pos_f32 = Vec::with_capacity(vert_total * 3);
    let mut norm_f32 = Vec::with_capacity(vert_total * 3);
    let mut uv_f32 = Vec::with_capacity(vert_total * 2);
    let mut col_f32 = Vec::with_capacity(vert_total * 4);
    let mut idx_bytes = Vec::with_capacity(vert_total * 4);
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    let uv_scale = cfg.density / 16.0;
    let coord_scale = (1.0 / geom.diag.max(1e-4)) as f32;
    let ao_strength = cfg.ao;
    let tip_alpha = (0.53 + (1.0 - cfg.taper) * 0.34).clamp(0.52, 0.90);
    let mut next_vi = 0u32;

    for layer in 1..=effective_layers {
        let h = layer as f32 / effective_layers as f32;
        let ao = (1.0 - ao_strength) + ao_strength * h.powf(0.62);
        let albedo = mix3(cfg.base_color, cfg.tip_color, h.powf(0.85));
        // Gradually lower vertex alpha toward tips so the conical PNG alpha + MASK cutoff (0.5)
        // cleanly tapers each strand down to fine tips instead of rendering solid sheets.
        let alpha_layer = (0.98 - (0.98 - tip_alpha) * h.powf(0.85)).clamp(0.05, 1.0);

        for &[i0, i1, i2] in &active_tris {
            // Compute triplanar axis ONCE per triangle so UV coordinates never jump across boundary triangles
            let fn_x = geom.verts[i0].norm[0] + geom.verts[i1].norm[0] + geom.verts[i2].norm[0];
            let fn_y = geom.verts[i0].norm[1] + geom.verts[i1].norm[1] + geom.verts[i2].norm[1];
            let fn_z = geom.verts[i0].norm[2] + geom.verts[i1].norm[2] + geom.verts[i2].norm[2];
            let tri_axis = if fn_y.abs() >= fn_x.abs() && fn_y.abs() >= fn_z.abs() {
                1u8
            } else if fn_x.abs() >= fn_z.abs() {
                0u8
            } else {
                2u8
            };
            for &vi in &[i0, i1, i2] {
                let sv = geom.verts[vi];
                let n = norm3(sv.norm);
                let dot_tn = sv.tan[0] * n[0] + sv.tan[1] * n[1] + sv.tan[2] * n[2];
                let t = norm3([
                    sv.tan[0] - n[0] * dot_tn,
                    sv.tan[1] - n[1] * dot_tn,
                    sv.tan[2] - n[2] * dot_tn,
                ]);
                let b = [
                    n[1] * t[2] - n[2] * t[1],
                    n[2] * t[0] - n[0] * t[2],
                    n[0] * t[1] - n[1] * t[0],
                ];
                let eff_len = cfg.length * sv.mask;
                let dot_fn = cfg.flow[0] * n[0] + cfg.flow[1] * n[1] + cfg.flow[2] * n[2];
                let flow_t = [
                    cfg.flow[0] - n[0] * dot_fn,
                    cfg.flow[1] - n[1] * dot_fn,
                    cfg.flow[2] - n[2] * dot_fn,
                ];
                let ang = cfg.curl * h * std::f32::consts::TAU;
                let curl_scale = cfg.curl.abs() * 0.22 * h * eff_len;
                let ca = ang.cos();
                let sa = ang.sin();

                let p = [
                    sv.pos[0]
                        + n[0] * (h * eff_len)
                        + flow_t[0] * (h * eff_len)
                        + cfg.gravity[0] * (h * h * eff_len)
                        + (t[0] * ca + b[0] * sa) * curl_scale,
                    sv.pos[1]
                        + n[1] * (h * eff_len)
                        + flow_t[1] * (h * eff_len)
                        + cfg.gravity[1] * (h * h * eff_len)
                        + (t[1] * ca + b[1] * sa) * curl_scale,
                    sv.pos[2]
                        + n[2] * (h * eff_len)
                        + flow_t[2] * (h * eff_len)
                        + cfg.gravity[2] * (h * h * eff_len)
                        + (t[2] * ca + b[2] * sa) * curl_scale,
                ];
                for c in 0..3 {
                    pos_min[c] = pos_min[c].min(p[c]);
                    pos_max[c] = pos_max[c].max(p[c]);
                }
                pos_f32.extend_from_slice(&p);
                norm_f32.extend_from_slice(&n);

                let (u0, v0) = if geom.has_uv {
                    (sv.uv[0], sv.uv[1])
                } else if tri_axis == 1 {
                    (sv.pos[0] * coord_scale, sv.pos[2] * coord_scale)
                } else if tri_axis == 0 {
                    (sv.pos[1] * coord_scale, sv.pos[2] * coord_scale)
                } else {
                    (sv.pos[0] * coord_scale, sv.pos[1] * coord_scale)
                };
                let rot = cfg.curl * h * 0.15;
                uv_f32.push(u0 * uv_scale + rot.cos() * 0.02 * cfg.curl.abs());
                uv_f32.push(v0 * uv_scale + rot.sin() * 0.02 * cfg.curl.abs());

                col_f32.extend_from_slice(&[
                    (albedo[0] * ao).clamp(0.0, 1.0),
                    (albedo[1] * ao).clamp(0.0, 1.0),
                    (albedo[2] * ao).clamp(0.0, 1.0),
                    alpha_layer * sv.mask.clamp(0.0, 1.0),
                ]);

                idx_bytes.extend_from_slice(&next_vi.to_le_bytes());
                next_vi += 1;
            }
        }
    }

    let pos_bytes = pack_f32_slice(&pos_f32);
    let pos_off = append_extra_aligned(&mut extra, &pos_bytes);
    let pos_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + pos_off)),
        ("byteLength", num(pos_bytes.len())),
        ("target", num(34962)),
    ]))?;
    let pos_acc = doc["accessors"].push(obj([
        ("bufferView", num(pos_bv)),
        ("componentType", num(5126)),
        ("count", num(vert_total)),
        ("type", st("VEC3")),
        (
            "min",
            nums([pos_min[0] as f64, pos_min[1] as f64, pos_min[2] as f64]),
        ),
        (
            "max",
            nums([pos_max[0] as f64, pos_max[1] as f64, pos_max[2] as f64]),
        ),
    ]))?;

    let norm_bytes = pack_f32_slice(&norm_f32);
    let norm_off = append_extra_aligned(&mut extra, &norm_bytes);
    let norm_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + norm_off)),
        ("byteLength", num(norm_bytes.len())),
        ("target", num(34962)),
    ]))?;
    let norm_acc = doc["accessors"].push(obj([
        ("bufferView", num(norm_bv)),
        ("componentType", num(5126)),
        ("count", num(vert_total)),
        ("type", st("VEC3")),
    ]))?;

    let uv_bytes = pack_f32_slice(&uv_f32);
    let uv_off = append_extra_aligned(&mut extra, &uv_bytes);
    let uv_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + uv_off)),
        ("byteLength", num(uv_bytes.len())),
        ("target", num(34962)),
    ]))?;
    let uv_acc = doc["accessors"].push(obj([
        ("bufferView", num(uv_bv)),
        ("componentType", num(5126)),
        ("count", num(vert_total)),
        ("type", st("VEC2")),
    ]))?;

    let col_bytes = pack_f32_slice(&col_f32);
    let col_off = append_extra_aligned(&mut extra, &col_bytes);
    let col_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + col_off)),
        ("byteLength", num(col_bytes.len())),
        ("target", num(34962)),
    ]))?;
    let col_acc = doc["accessors"].push(obj([
        ("bufferView", num(col_bv)),
        ("componentType", num(5126)),
        ("count", num(vert_total)),
        ("type", st("VEC4")),
    ]))?;

    let idx_off = append_extra_aligned(&mut extra, &idx_bytes);
    let idx_bv = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(base_aligned + idx_off)),
        ("byteLength", num(idx_bytes.len())),
        ("target", num(34963)),
    ]))?;
    let idx_acc = doc["accessors"].push(obj([
        ("bufferView", num(idx_bv)),
        ("componentType", num(5125)),
        ("count", num(vert_total)),
        ("type", st("SCALAR")),
    ]))?;

    let baked_mesh_idx = doc["meshes"].push(obj([
        ("name", st("FormFrame_Shell_Baked")),
        (
            "primitives",
            arr([obj([
                (
                    "attributes",
                    obj([
                        ("POSITION", num(pos_acc)),
                        ("NORMAL", num(norm_acc)),
                        ("TEXCOORD_0", num(uv_acc)),
                        ("COLOR_0", num(col_acc)),
                    ]),
                ),
                ("indices", num(idx_acc)),
                ("material", num(mat_idx)),
            ])]),
        ),
    ]))?;
    let baked_node_idx = doc["nodes"].push(obj([
        ("name", st("FormFrame_Shell_Baked")),
        ("mesh", num(baked_mesh_idx)),
    ]))?;

    if doc["scenes"] == J::Null {
        doc["scenes"] = arr([obj([("nodes", arr([num(baked_node_idx)]))])]);
        doc["scene"] = num(0);
    } else {
        let sc_i = doc["scene"].opt_u(0)?;
        if let J::Arr(scenes) = &mut doc["scenes"]
            && let Some(sc) = scenes.get_mut(sc_i)
        {
            sc["nodes"].push(num(baked_node_idx))?;
        }
    }

    crate::model::write_glb(doc, &m.bin, &extra, dst)?.finish()?;

    Ok(obj([
        ("path", st(&dst.to_string_lossy())),
        ("mode", st("baked-submesh")),
        ("active_source_triangles", num(active_src_tris)),
        ("source_triangles", num(total_src_tris)),
        ("baked_layers", num(effective_layers)),
        ("baked_triangles", num(baked_triangles)),
        ("preserved_rigging", J::Bool(true)),
        ("warnings", arr(warnings)),
    ]))
}

/// Preflight exactly the complete layers that will be exported, excluding masked faces.
fn check_memory(cfg: &ShellConfig, active: usize) -> R<usize> {
    const VIEW_BYTES_PER_PX: f64 = (4 * 3 + 4 * 3 + 8) as f64;
    // Position, normal, UV, colour and index in both attribute arrays and GLB.
    const BYTES_PER_BAKED_TRIANGLE: f64 = (2 * 3 * 52) as f64;
    let layers = if active == 0 {
        0
    } else {
        if cfg.max_baked_triangles < active {
            return fail(&format!(
                "shell: max_baked_triangles {} cannot fit a single active layer of {active} triangles",
                cfg.max_baked_triangles
            ));
        }
        cfg.layers
            .saturating_sub(1)
            .max(1)
            .min(cfg.max_baked_triangles / active)
    };
    let baked = (active * layers) as f64;
    if baked * (3 * 52) as f64 > u32::MAX as f64 {
        return fail("shell: baked vertex data exceeds the GLB 32-bit length field");
    }
    let px = cfg.cell_size as f64 * cfg.cell_size as f64;
    let need = px * VIEW_BYTES_PER_PX
        + baked * BYTES_PER_BAKED_TRIANGLE
        + active as f64 * size_of::<[usize; 3]>() as f64;
    let budget = system::mem_budget_bytes() as f64;
    if need > budget {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "shell: size {} px x {} px x {VIEW_BYTES_PER_PX} B + {baked:.0} baked triangles x {BYTES_PER_BAKED_TRIANGLE} B + active faces = {:.0} MB, over the {:.0} MB working-memory budget; lower size or max_baked_triangles, or raise --mem-mb",
            cfg.cell_size,
            cfg.cell_size,
            mb(need),
            mb(budget)
        ));
    }
    Ok(layers)
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let started = std::time::Instant::now();
    let world = m.world(&m.rest);
    let positions: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(&world)).collect();
    let (lo, hi) = bounds(&positions)?;
    let diag = (hi - lo).len().max(1e-4);
    let cfg = parse_config(j, diag)?;
    let geom = build_shell_geometry(m, &cfg)?;
    let active = if cfg.export_path.is_some() && cfg.export_mode == "baked-submesh" {
        active_triangles(&geom).count()
    } else {
        0
    };
    let baked_layers = check_memory(&cfg, active)?;
    let (views, cam_meta) = build_diagnostic_views(&geom, &cfg);

    let uniforms = ShellUniforms {
        layers: cfg.layers,
        length: cfg.length,
        density: cfg.density,
        clump: cfg.clump,
        taper: cfg.taper,
        curl: cfg.curl,
        flow: cfg.flow,
        gravity: cfg.gravity,
        ao: cfg.ao,
        base_color: cfg.base_color,
        tip_color: cfg.tip_color,
        coord_scale: (1.0 / geom.diag.max(1e-4)) as f32,
        seed: cfg.seed,
        has_uv: geom.has_uv,
    };

    let (exec_meta, outputs) = match cfg.renderer {
        RendererMode::Cpu => (
            crate::backend_caps::RenderExecutionMeta {
                requested: cfg.renderer,
                executed: crate::backend_caps::BackendId::Cpu,
                fallback_reason: None,
                gpu_device: None,
                depth_mode: None,
            },
            cpu_render_views(&geom.verts, &geom.indices, &uniforms, &views, cfg.cell_size),
        ),
        RendererMode::Gpu => {
            let gpu_out =
                gpu_render_views(&geom.verts, &geom.indices, &uniforms, &views, cfg.cell_size)
                    .map_err(|e| format!("shell GPU renderer unavailable: {e}"))?;
            (
                crate::backend_caps::RenderExecutionMeta {
                    requested: cfg.renderer,
                    executed: crate::backend_caps::BackendId::OpenGl,
                    fallback_reason: None,
                    gpu_device: None,
                    depth_mode: None,
                },
                gpu_out,
            )
        }
        RendererMode::Auto => {
            match gpu_render_views(&geom.verts, &geom.indices, &uniforms, &views, cfg.cell_size) {
                Ok(out) => (
                    crate::backend_caps::RenderExecutionMeta {
                        requested: cfg.renderer,
                        executed: crate::backend_caps::BackendId::OpenGl,
                        fallback_reason: None,
                        gpu_device: None,
                        depth_mode: None,
                    },
                    out,
                ),
                Err(e) => (
                    crate::backend_caps::RenderExecutionMeta {
                        requested: cfg.renderer,
                        executed: crate::backend_caps::BackendId::Cpu,
                        fallback_reason: Some(e),
                        gpu_device: None,
                        depth_mode: None,
                    },
                    cpu_render_views(&geom.verts, &geom.indices, &uniforms, &views, cfg.cell_size),
                ),
            }
        }
    };

    let grid = compose_diagnostic_grid(&outputs.views, cfg.cell_size);
    let out_path = resolve_output_path(j["model"].s()?, &j["output"]);
    grid.staged(&out_path, None)?.finish()?;

    // Pure Advisory Metrics (no Pass/Fail gating)
    let layer_step_world = if cfg.layers > 1 {
        cfg.length as f64 / (cfg.layers - 1) as f64
    } else {
        0.0
    };
    let fov_rad = cam_meta.grazing_fov_deg.to_radians();
    let px_per_world =
        cfg.cell_size as f64 / (2.0 * cam_meta.grazing_dist.max(1e-4) * (fov_rad * 0.5).tan());
    let layer_step_px_est = layer_step_world * px_per_world;
    let stratification_risk_index = (layer_step_px_est / 1.75).clamp(0.0, 2.0);
    let stratification_risk_band = if layer_step_px_est >= 1.5 {
        "elevated"
    } else if layer_step_px_est >= 0.85 {
        "moderate"
    } else {
        "low"
    };
    let overdraw_factor_est =
        1.0 + (cfg.layers.saturating_sub(1) as f64) * geom.active_mask_area_ratio * 0.55;
    let silhouette_expansion_ratio = if outputs.base_silhouette_px > 0 {
        (outputs.shell_silhouette_px as f64 / outputs.base_silhouette_px as f64) - 1.0
    } else {
        0.0
    };

    let mut notes = Vec::new();
    if layer_step_px_est >= 1.5 {
        notes.push(st("Estimated grazing layer gap >= 1.5 px; consider raising --layers or shortening --length if visible stepping appears in panel 3."));
    }
    if silhouette_expansion_ratio > 0.25 {
        notes.push(st("Shell extrusion expands silhouette >25%; check ears/muzzle proportions in panel 1 and adjust --length or --exclude-materials."));
    }
    if geom.active_mask_area_ratio < 0.05 {
        notes.push(st("Active growth mask covers <5% of surface area; check --up-min, --exclude-materials, or --exclude-groups in panel 4."));
    }
    if notes.is_empty() {
        notes.push(st("Shell parameters balanced for inspection; review 2x2 shell_diagnostic_grid.png panels directly to refine silhouette and strand clumping."));
    }

    let export_report = match cfg.export_path.as_deref() {
        Some(dst) => {
            if cfg.export_mode == "baked-submesh" {
                Some(export_baked_submesh(
                    m,
                    &geom,
                    &cfg,
                    dst,
                    active,
                    baked_layers,
                )?)
            } else {
                Some(export_engine_ready(m, &geom, &cfg, dst)?)
            }
        }
        None => None,
    };

    let mut result = obj([
        ("op", st("shell")),
        ("mode", st(cfg.quality_mode)),
        ("preset", cfg.preset.as_deref().map_or(J::Null, st)),
        ("grid_image", st(&out_path.to_string_lossy())),
        (
            "resolved_params",
            obj([
                ("layers", num(cfg.layers)),
                ("length", J::Num(round4(cfg.length as f64))),
                ("density", J::Num(round2(cfg.density as f64))),
                ("clump", J::Num(round4(cfg.clump as f64))),
                ("taper", J::Num(round4(cfg.taper as f64))),
                ("curl", J::Num(round4(cfg.curl as f64))),
                (
                    "flow",
                    nums([cfg.flow[0] as f64, cfg.flow[1] as f64, cfg.flow[2] as f64]),
                ),
                (
                    "gravity",
                    nums([
                        cfg.gravity[0] as f64,
                        cfg.gravity[1] as f64,
                        cfg.gravity[2] as f64,
                    ]),
                ),
                ("ao", J::Num(round4(cfg.ao as f64))),
                (
                    "base_color",
                    nums([
                        cfg.base_color[0] as f64,
                        cfg.base_color[1] as f64,
                        cfg.base_color[2] as f64,
                    ]),
                ),
                (
                    "tip_color",
                    nums([
                        cfg.tip_color[0] as f64,
                        cfg.tip_color[1] as f64,
                        cfg.tip_color[2] as f64,
                    ]),
                ),
                ("up_min", J::Num(round4(cfg.up_min as f64))),
                (
                    "curvature_weight",
                    J::Num(round4(cfg.curvature_weight as f64)),
                ),
                ("curvature_mode", st(&cfg.curvature_mode)),
            ]),
        ),
        (
            "mask_summary",
            obj([
                ("has_uv", J::Bool(geom.has_uv)),
                (
                    "active_mask_area_ratio",
                    J::Num(round4(geom.active_mask_area_ratio)),
                ),
                (
                    "excluded_vertex_ratio",
                    J::Num(round4(geom.excluded_vertex_ratio)),
                ),
            ]),
        ),
        (
            "advisory_metrics",
            obj([
                ("layer_step_world", J::Num(round4(layer_step_world))),
                ("layer_step_px_est", J::Num(round2(layer_step_px_est))),
                (
                    "stratification_risk_index",
                    J::Num(round4(stratification_risk_index)),
                ),
                ("stratification_risk_band", st(stratification_risk_band)),
                (
                    "active_mask_area_ratio",
                    J::Num(round4(geom.active_mask_area_ratio)),
                ),
                (
                    "excluded_vertex_ratio",
                    J::Num(round4(geom.excluded_vertex_ratio)),
                ),
                ("overdraw_factor_est", J::Num(round2(overdraw_factor_est))),
                (
                    "silhouette_expansion_ratio",
                    J::Num(round4(silhouette_expansion_ratio)),
                ),
                ("base_silhouette_px", num(outputs.base_silhouette_px)),
                ("shell_silhouette_px", num(outputs.shell_silhouette_px)),
                ("vertex_count", num(geom.verts.len())),
                ("triangle_count", num(geom.indices.len() / 3)),
                ("instanced_draw_calls", num(4)),
            ]),
        ),
        ("advisory_notes", arr(notes)),
    ]);
    if let Some(exp) = export_report {
        result["export"] = exp;
    }
    exec_meta.write_shell_fields(j["renderer"].s().ok(), &mut result);
    // every diagnostic view draws each shell layer over the source triangles
    let (triangles, views) = (geom.indices.len() / 3, outputs.views.len());
    let cost = crate::cost::entry(
        &[
            ("layers", num(cfg.layers)),
            ("triangles", num(triangles)),
            ("views", num(views)),
        ],
        (cfg.layers * triangles * views) as f64,
        "triangle_draws",
        &[("layers", 0.5)],
        Some(started.elapsed().as_secs_f64()),
    );
    crate::cost::attach(&mut result, vec![("shell", cost)]);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Tr;
    use crate::model::Mesh;

    fn test_model_two_groups() -> Model {
        // Group 0: horizontal top plate at y=0 (normal +Y), material "moss_rock"
        // Group 1: vertical side box / eye quad at x=2, material "eye"
        let doc = parse(
            br#"{
                "asset": {"version": "2.0"},
                "materials": [
                    {"name": "moss_rock"},
                    {"name": "eye"}
                ],
                "nodes": [
                    {"name": "BodyRock", "mesh": 0},
                    {"name": "EyeGeo", "mesh": 1}
                ]
            }"#,
        )
        .unwrap();

        let body = Mesh {
            targets: vec![],
            defaults: vec![],
            material: Some(0),
            double_sided: false,
            uv: vec![],
            node: 0,
            verts: vec![
                V(-0.5, 0.0, -0.5),
                V(0.5, 0.0, -0.5),
                V(0.5, 0.0, 0.5),
                V(-0.5, 0.0, 0.5),
            ],
            normals: vec![V::Y; 4],
            colors: vec![],
            shell_mask: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            weights: vec![],
            binds: vec![],
        };
        let eye = Mesh {
            targets: vec![],
            defaults: vec![],
            material: Some(1),
            double_sided: false,
            uv: vec![],
            node: 1,
            verts: vec![
                V(1.5, 0.0, -0.2),
                V(1.5, 0.4, -0.2),
                V(1.5, 0.4, 0.2),
                V(1.5, 0.0, 0.2),
            ],
            normals: vec![V(1.0, 0.0, 0.0); 4],
            colors: vec![],
            shell_mask: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            weights: vec![],
            binds: vec![],
        };

        Model {
            deps: vec![],
            doc,
            bin: vec![],
            names: vec!["BodyRock".into(), "EyeGeo".into()],
            parent: vec![None, None],
            order: vec![0, 1],
            rest: vec![Default::default(), Default::default()],
            meshes: vec![body, eye],
        }
    }

    #[test]
    fn soft_presets_allow_parameter_overrides_and_fast_hero_modes() {
        let fur_fast = parse_config(
            &obj([
                ("preset", st("fur")),
                ("fast", J::Bool(true)),
                ("taper", J::Num(0.42)),
            ]),
            2.0,
        )
        .unwrap();
        assert_eq!(fur_fast.layers, 12);
        assert_eq!(fur_fast.quality_mode, "fast");
        assert!((fur_fast.taper - 0.42).abs() < 1e-5);
        assert!((fur_fast.density - 110.0).abs() < 1e-4);

        let custom_hero = parse_config(
            &obj([
                ("hero", J::Bool(true)),
                ("layers", num(64)),
                ("clump", J::Num(0.85)),
                ("length", J::Num(0.12)),
            ]),
            2.0,
        )
        .unwrap();
        assert_eq!(custom_hero.preset, None);
        assert_eq!(custom_hero.quality_mode, "hero");
        assert_eq!(custom_hero.layers, 64);
        assert_eq!(custom_hero.cell_size, 512);
        assert!((custom_hero.clump - 0.85).abs() < 1e-5);
        assert!((custom_hero.length - 0.12).abs() < 1e-5);
    }

    #[test]
    fn growth_mask_combines_upward_normal_curvature_and_exclusions() {
        let m = test_model_two_groups();
        let cfg = parse_config(
            &obj([
                ("preset", st("moss")),
                ("exclude_materials", arr([st("eye")])),
            ]),
            2.0,
        )
        .unwrap();
        let geom = build_shell_geometry(&m, &cfg).unwrap();
        assert!(geom.excluded_vertex_ratio > 0.4);
        assert!(geom.active_mask_area_ratio > 0.4 && geom.active_mask_area_ratio < 0.99);
        assert!(geom.verts[..4].iter().all(|v| v.mask > 0.3));
        assert!(geom.verts[4..].iter().all(|v| v.mask == 0.0));
    }

    #[test]
    fn cpu_shell_rasterizer_and_advisory_metrics_are_deterministic() {
        let m = test_model_two_groups();
        let cfg = parse_config(
            &obj([
                ("preset", st("fur")),
                ("fast", J::Bool(true)),
                ("renderer", st("cpu")),
                ("exclude_groups", arr([st("Eye*")])),
            ]),
            2.0,
        )
        .unwrap();
        let geom = build_shell_geometry(&m, &cfg).unwrap();
        let (views, cam_meta) = build_diagnostic_views(&geom, &cfg);
        assert!(cam_meta.grazing_dist > 0.0 && cam_meta.grazing_dist.is_finite());

        let u = ShellUniforms {
            layers: cfg.layers,
            length: cfg.length,
            density: cfg.density,
            clump: cfg.clump,
            taper: cfg.taper,
            curl: cfg.curl,
            flow: cfg.flow,
            gravity: cfg.gravity,
            ao: cfg.ao,
            base_color: cfg.base_color,
            tip_color: cfg.tip_color,
            coord_scale: (1.0 / geom.diag) as f32,
            seed: cfg.seed,
            has_uv: geom.has_uv,
        };
        let out = cpu_render_views(&geom.verts, &geom.indices, &u, &views, 128);
        assert_eq!(out.views.len(), 4);
        assert!(out.base_silhouette_px > 0);
        assert!(out.shell_silhouette_px >= out.base_silhouette_px);
    }

    #[test]
    fn shell_bake_respects_whole_layers_and_active_memory() {
        let mut cfg = parse_config(&obj([("layers", num(5))]), 1.).unwrap();
        assert_eq!(check_memory(&cfg, 70_000).unwrap(), 4);
        cfg.max_baked_triangles = 120;
        assert_eq!(check_memory(&cfg, 50).unwrap(), 2);
        assert!(check_memory(&cfg, 121).is_err());
        assert_eq!(check_memory(&cfg, 0).unwrap(), 0);
        cfg.layers = 128;
        cfg.max_baked_triangles = 5_000_000;
        if system::mem_budget_bytes() < 1_500_000_000 {
            assert!(check_memory(&cfg, 40_000).is_err());
        }
    }

    #[test]
    fn cli_parses_export_flags_and_defaults() {
        let j = parse_cli(&[
            "beast.glb".into(),
            "--preset".into(),
            "fur".into(),
            "--export".into(),
            "beast_fur.glb".into(),
            "--export-mode".into(),
            "baked-submesh".into(),
            "--max-baked-triangles".into(),
            "12000".into(),
        ])
        .unwrap();
        let cfg = parse_config(&j, 2.0).unwrap();
        assert_eq!(cfg.export_path.as_deref(), Some(Path::new("beast_fur.glb")));
        assert_eq!(cfg.export_mode, "baked-submesh");
        assert_eq!(cfg.max_baked_triangles, 12000);

        let default_j = parse_cli(&[
            "beast.glb".into(),
            "--export".into(),
            "beast_engine.glb".into(),
        ])
        .unwrap();
        let default_cfg = parse_config(&default_j, 2.0).unwrap();
        assert_eq!(default_cfg.export_mode, "engine-ready");
        assert_eq!(default_cfg.max_baked_triangles, usize::MAX);
    }

    #[test]
    fn shell_wind_inherits_until_overridden() {
        let wind = |x| nums([x, 0., 0.]);
        let shot = obj([
            ("wind", wind(1.)),
            ("shell_dynamics", obj([("wind", wind(2.))])),
        ]);
        let base = parse_shell_dynamics(&shot, None).unwrap();
        let actor = |spec| parse_shell_dynamics(&spec, Some(base)).unwrap().wind;
        assert_eq!(actor(obj([])), [2., 0., 0.]);
        assert_eq!(actor(obj([("wind", wind(0.))])), [0.; 3]);
        assert_eq!(
            actor(obj([
                ("wind", wind(0.)),
                ("shell_dynamics", obj([("wind", wind(3.))]))
            ])),
            [3., 0., 0.]
        );
        assert!(parse_shell_dynamics(&obj([("wind", wind(1e100))]), None).is_err());
    }

    #[test]
    fn shell_resume_matches_cold_after_motion_edit_and_duration_change() {
        let mut cfg = parse_shell_dynamics(&J::Null, None).unwrap();
        let times = [0., 0.17, 0.38, 0.52, 0.9, 1.1];
        let run = |cfg: &ShellDynamicsConfig, edited: bool, count: usize, limit: usize| {
            system::begin(false);
            let frames = shell_frames(
                V(1.23, 0.7, 0.51),
                cfg,
                17,
                |t| {
                    let shift = if edited && t > 0.4 {
                        (t - 0.4) * 0.2
                    } else {
                        0.
                    };
                    Tr {
                        t: V(t * t, shift, t),
                        q: Q(V(0., t.sin(), 0.), t.cos()),
                        ..Default::default()
                    }
                    .mat()
                },
                &times[..count],
                limit,
            )
            .unwrap();
            (frames, system::end()["cache_events"].clone())
        };
        let limit = 1 << 20;
        let short = run(&cfg, false, 3, limit).0;
        let (full, events) = run(&cfg, false, 6, limit);
        assert_eq!(events["shell_resume"], num(1));
        assert_eq!(&full[..3], short.as_slice());
        assert_eq!(full, run(&cfg, false, 6, 0).0);
        let (changed, events) = run(&cfg, true, 6, limit);
        assert_eq!(events["shell_resume"], num(1));
        assert_eq!(changed, run(&cfg, true, 6, 0).0);
        assert_ne!(changed[3].inertia_lin, full[3].inertia_lin);
        cfg.material_tint = 0.7;
        let (tinted, events) = run(&cfg, true, 6, limit);
        assert_eq!(events["shell_hit"], num(1));
        assert_eq!(tinted, run(&cfg, true, 6, 0).0);
        cfg.damping = 0.65;
        let (damped, events) = run(&cfg, true, 6, limit);
        assert_eq!(events["shell_miss"], num(1));
        assert_eq!(damped, run(&cfg, true, 6, 0).0);
    }

    #[test]
    fn shell_dynamics_spring_opposes_acceleration_and_settles() {
        let mut rest_doc = parse(
            br#"{
                "nodes": [{"name": "body", "mesh": 0}],
                "meshes": [{"name": "body"}],
                "materials": [{"name": "fur"}]
            }"#,
        )
        .unwrap();
        rest_doc["asset"] = obj([(
            "extras",
            obj([(
                "formframe_shell",
                obj([
                    ("export_mode", st("engine-ready")),
                    ("layers", num(16)),
                    ("length", J::Num(0.05)),
                ]),
            )]),
        )]);
        let m = Model {
            deps: vec![],
            doc: rest_doc,
            bin: vec![],
            names: vec!["body".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: Some(0),
                double_sided: false,
                uv: vec![],
                node: 0,
                verts: vec![V(-0.3, 0.0, -0.3), V(0.3, 0.0, 0.3), V(0.0, 1.0, 0.0)],
                normals: vec![V::Y; 3],
                colors: vec![],
                shell_mask: vec![[1.0, 1.0, 0.0, 0.0]; 3],
                triangles: vec![[0, 1, 2]],
                weights: vec![],
                binds: vec![],
            }],
        };

        let meta = parse_shell_asset_meta(&m).expect("engine-ready meta");
        let cfg = parse_shell_dynamics(&J::Null, None).unwrap();
        let frame_times = [0.0, 0.10, 0.25, 0.60, 1.80];

        // Smooth jump upward (+Y) + forward surge (+Z) + right yaw spin (-Y around Y), then rest.
        let sample = |t: f64| -> M {
            let phase = (t / 0.5).clamp(0.0, 1.0);
            let s = phase * phase * (3.0 - 2.0 * phase);
            let hop = if t <= 0.3 {
                let u = t / 0.3;
                (u * u * (3.0 - 2.0 * u)) * 0.6
            } else if t <= 0.6 {
                let u = (t - 0.3) / 0.3;
                (1.0 - u * u * (3.0 - 2.0 * u)) * 0.6
            } else {
                0.0
            };
            let yaw = s * 1.2;
            let q = Q(V(0.0, (yaw * 0.5).sin(), 0.0), (yaw * 0.5).cos()).unit();
            Tr {
                t: V(0.0, hop, s * 1.2),
                q,
                s: V(1.0, 1.0, 1.0),
            }
            .mat()
        };

        let states = simulate_shell_dynamics(&m, &meta, &cfg, sample, &frame_times).unwrap();
        assert_eq!(states.len(), frame_times.len());

        // Rest at t=0 has near-zero bend
        let rest_len = (states[0].inertia_lin[0].powi(2)
            + states[0].inertia_lin[1].powi(2)
            + states[0].inertia_lin[2].powi(2))
        .sqrt();
        assert!(rest_len < 1e-4, "expected rest state ~0, got {rest_len}");

        // During early upward hop & forward motion, fur trails backward (-Z) and downward (-Y)
        assert!(
            states[1].inertia_lin[2] < -0.02,
            "expected backward -Z drag during forward surge, got {:?}",
            states[1].inertia_lin
        );
        assert!(
            states[1].inertia_lin[1] < -0.02,
            "expected downward -Y drag during upward hop, got {:?}",
            states[1].inertia_lin
        );
        // Angular spin whip opposes +Y yaw turn (-Y component)
        assert!(
            states[2].inertia_ang[1] < -0.02,
            "expected opposing -Y angular whip during +Y yaw, got {:?}",
            states[2].inertia_ang
        );

        // Long after motion ends (t=1.80s), spring settles back near 0
        let settle_lin = (states[4].inertia_lin[0].powi(2)
            + states[4].inertia_lin[1].powi(2)
            + states[4].inertia_lin[2].powi(2))
        .sqrt();
        let settle_ang = (states[4].inertia_ang[0].powi(2)
            + states[4].inertia_ang[1].powi(2)
            + states[4].inertia_ang[2].powi(2))
        .sqrt();
        assert!(
            settle_lin < 0.05,
            "expected settled linear inertia, got {settle_lin}"
        );
        assert!(
            settle_ang < 0.05,
            "expected settled angular inertia, got {settle_ang}"
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellAssetMeta {
    pub layers: usize,
    pub length: f32,
    pub density: f32,
    pub clump: f32,
    pub taper: f32,
    pub curl: f32,
    pub flow: [f32; 3],
    pub gravity: [f32; 3],
    pub ao: f32,
    pub base_color: [f32; 3],
    pub tip_color: [f32; 3],
    pub seed: u32,
    pub coord_scale: f32,
    pub has_uv: bool,
}

pub(crate) fn parse_shell_asset_meta(m: &Model) -> Option<ShellAssetMeta> {
    if !m.meshes.iter().any(|mesh| !mesh.shell_mask.is_empty()) {
        return None;
    }
    let meta = &m.doc["asset"]["extras"]["formframe_shell"];
    if *meta == J::Null {
        return None;
    }
    if meta["export_mode"].s().ok() != Some("engine-ready") {
        return None;
    }
    let num_f = |k: &str, d: f32| -> f32 { meta[k].opt_f(d as f64).unwrap_or(d as f64) as f32 };
    let trip = |k: &str, d: [f32; 3]| -> [f32; 3] {
        meta[k]
            .numbers::<3>()
            .map(|a| [a[0] as f32, a[1] as f32, a[2] as f32])
            .unwrap_or(d)
    };
    let rest_diag = {
        let world = m.world(&m.rest);
        let mut pts = Vec::new();
        for mesh in &m.meshes {
            pts.extend(mesh.skin(&world));
        }
        if let Ok((lo, hi)) = bounds(&[pts]) {
            (hi - lo).len().max(1e-4)
        } else {
            1.0
        }
    };
    // Asset extras bypass validation. Match the authoring schema when loading them.
    let ranged = |k: &str, d: f32, lo: f32, hi: f32| -> f32 {
        let v = num_f(k, d);
        let used = v.clamp(lo, hi);
        if used != v {
            system::adjusted(
                &format!("asset.extras.formframe_shell.{k}"),
                J::Num(v as f64),
                J::Num(used as f64),
                "outside_shell_range",
            );
        }
        used
    };
    let coord_scale = ranged("coord_scale", (1.0 / rest_diag) as f32, 1e-3, 100.0);
    let layers = ranged("layers", 28.0, 1.0, 128.0) as usize;
    let seed = meta["seed"].opt_u(1337).unwrap_or(1337) as u32;
    let has_uv = meta["has_uv"].flag().unwrap_or(false);

    Some(ShellAssetMeta {
        layers,
        length: ranged("length", 0.055, 0.0, 4.0),
        density: ranged("density", 110.0, 2.0, 512.0),
        clump: ranged("clump", 0.45, 0.0, 1.0),
        taper: ranged("taper", 0.88, 0.0, 0.99),
        curl: ranged("curl", 0.22, -6.0, 6.0),
        flow: trip("flow", [0.0, -0.15, 0.22]),
        gravity: trip("gravity", [0.0, -0.55, 0.0]),
        ao: ranged("ao", 0.72, 0.0, 0.98),
        base_color: trip("base_color", [0.24, 0.16, 0.10]),
        tip_color: trip("tip_color", [0.76, 0.60, 0.40]),
        seed,
        coord_scale,
        has_uv,
    })
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellDynamicsConfig {
    pub enabled: bool,
    pub stiffness_hz: f32,
    pub damping: f32,
    pub inertia_scale: f32,
    pub ang_inertia_scale: f32,
    pub max_bend: f32,
    pub wind: [f32; 3],
    pub wind_gust: f32,
    pub wind_freq: f32,
    pub material_tint: f32,
    pub layers: Option<usize>,
}

pub(crate) fn parse_shell_dynamics(
    spec: &J,
    base: Option<ShellDynamicsConfig>,
) -> R<ShellDynamicsConfig> {
    let mut cfg = base.unwrap_or(ShellDynamicsConfig {
        enabled: true,
        stiffness_hz: 6.5,
        damping: 0.38,
        inertia_scale: 1.0,
        ang_inertia_scale: 0.75,
        max_bend: 1.15,
        wind: [0.; 3],
        wind_gust: 0.35,
        wind_freq: 2.0,
        material_tint: 0.45,
        layers: None,
    });
    let j = &spec["shell_dynamics"];
    // At each level, shell-specific wind takes priority over the general wind.
    let wind = if j["wind"] == J::Null {
        &spec["wind"]
    } else {
        &j["wind"]
    };
    if *wind != J::Null {
        cfg.wind = wind.numbers::<3>()?.map(|v| v as f32);
        if !cfg.wind.into_iter().all(f32::is_finite) {
            return fail("shell wind exceeds numeric range");
        }
    }
    if *j == J::Null {
        return Ok(cfg);
    }
    if let J::Bool(enabled) = j {
        cfg.enabled = *enabled;
        return Ok(cfg);
    }
    if j["enabled"] != J::Null {
        cfg.enabled = j["enabled"].flag()?;
    }
    if j["stiffness_hz"] != J::Null {
        cfg.stiffness_hz = j["stiffness_hz"].f()? as f32;
    }
    if j["damping"] != J::Null {
        cfg.damping = j["damping"].f()? as f32;
    }
    if j["inertia_scale"] != J::Null {
        cfg.inertia_scale = j["inertia_scale"].f()? as f32;
    }
    if j["ang_inertia_scale"] != J::Null {
        cfg.ang_inertia_scale = j["ang_inertia_scale"].f()? as f32;
    }
    if j["max_bend"] != J::Null {
        cfg.max_bend = j["max_bend"].f()? as f32;
    }
    if j["wind_gust"] != J::Null {
        cfg.wind_gust = j["wind_gust"].f()? as f32;
    }
    if j["wind_freq"] != J::Null {
        cfg.wind_freq = j["wind_freq"].f()? as f32;
    }
    if j["material_tint"] != J::Null {
        cfg.material_tint = j["material_tint"].f()? as f32;
    }
    if j["layers"] != J::Null {
        cfg.layers = Some(j["layers"].u()?);
    }
    Ok(cfg)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShellFrameState {
    pub pivot: [f32; 3],
    pub rot_cols: [[f32; 3]; 3],
    pub inertia_lin: [f32; 3],
    pub inertia_ang: [f32; 3],
    pub wind: [f32; 3],
    pub wind_gust: f32,
    pub wind_freq: f32,
    pub time: f32,
    pub material_tint: f32,
    pub layers: usize,
}

fn clamp_v_len(v: V, max_len: f64) -> V {
    let l = v.len();
    if l > max_len && l > 1e-12 {
        v * (max_len / l)
    } else {
        v
    }
}

// Full precision integrator state. Render uniforms are rounded to f32 and cannot be resumed.
#[derive(Clone, Copy, Default)]
struct ShellCheckpoint {
    p: V,
    q: Q,
    velocity: V,
    lin: V,
    lin_du: V,
    ang: V,
    ang_du: V,
}

#[derive(PartialEq, Eq, Hash)]
struct ShellInputs {
    initial: [[u64; 3]; 7],
    initial_w: u64,
    spring: [u32; 5],
    // Resolved world pivot, rotation and timestep of every integration step.
    samples: Vec<[u64; 8]>,
    ends: Vec<usize>,
}

impl ShellInputs {
    fn shared_frames(&self, prior: &Self) -> usize {
        if self.initial != prior.initial
            || self.initial_w != prior.initial_w
            || self.spring != prior.spring
        {
            return 0;
        }
        let shared = self
            .samples
            .iter()
            .zip(&prior.samples)
            .take_while(|(a, b)| a == b)
            .count();
        self.ends
            .iter()
            .zip(&prior.ends)
            .take_while(|(a, b)| a == b && **a <= shared)
            .count()
    }
}

fn integrate_shell(
    cfg: &ShellDynamicsConfig,
    initial: ShellCheckpoint,
    input: &ShellInputs,
    mut frames: Vec<ShellCheckpoint>,
) -> R<Vec<ShellCheckpoint>> {
    let w = std::f64::consts::TAU * (cfg.stiffness_hz as f64);
    let zeta = cfg.damping as f64;
    let max_lin = cfg.max_bend as f64;
    let max_ang = max_lin * 1.5;
    let ShellCheckpoint {
        p: mut p_prev,
        q: mut q_prev,
        velocity: mut v_prev,
        lin: mut lin_u,
        mut lin_du,
        ang: mut ang_u,
        mut ang_du,
    } = frames.last().copied().unwrap_or(initial);
    let mut first = input.ends[..frames.len()].last().copied().unwrap_or(0);
    for &end in &input.ends[frames.len()..] {
        system::check_canceled()?;
        for sample in &input.samples[first..end] {
            let [x, y, z, qx, qy, qz, qw, h_dt] = sample.map(f64::from_bits);
            let p_now = V(x, y, z);
            let q_now = Q(V(qx, qy, qz), qw);
            let v_now = clamp_v_len((p_now - p_prev) * (1.0 / h_dt.max(1e-5)), 30.0);
            let a_now = clamp_v_len((v_now - v_prev) * (1.0 / h_dt.max(1e-5)), 80.0);

            let mut dq = q_now * q_prev.inv();
            if dq.1 < 0.0 {
                dq = Q(-dq.0, -dq.1);
            }
            let omega = clamp_v_len(dq.0 * (2.0 / h_dt.max(1e-5)), 25.0);

            let target_lin = clamp_v_len(
                (-a_now * 0.14 - v_now * 0.18) * (cfg.inertia_scale as f64),
                max_lin,
            );
            let target_ang = clamp_v_len((-omega * 0.24) * (cfg.ang_inertia_scale as f64), max_ang);

            // Semi-implicit 2nd-order damped harmonic oscillator
            let acc_lin = (target_lin - lin_u) * (w * w) - lin_du * (2.0 * zeta * w);
            lin_du = lin_du + acc_lin * h_dt;
            lin_u = clamp_v_len(lin_u + lin_du * h_dt, max_lin);

            let acc_ang = (target_ang - ang_u) * (w * w) - ang_du * (2.0 * zeta * w);
            ang_du = ang_du + acc_ang * h_dt;
            ang_u = clamp_v_len(ang_u + ang_du * h_dt, max_ang);

            p_prev = p_now;
            q_prev = q_now;
            v_prev = v_now;
        }

        first = end;
        frames.push(ShellCheckpoint {
            p: p_prev,
            q: q_prev,
            velocity: v_prev,
            lin: lin_u,
            lin_du,
            ang: ang_u,
            ang_du,
        });
    }
    Ok(frames)
}

pub(crate) fn simulate_shell_dynamics(
    m: &Model,
    meta: &ShellAssetMeta,
    cfg: &ShellDynamicsConfig,
    sample_pose: impl Fn(f64) -> M,
    frame_times: &[f64],
) -> R<Vec<ShellFrameState>> {
    let layers = cfg.layers.unwrap_or(meta.layers).clamp(1, 128);
    if frame_times.is_empty() {
        return Ok(Vec::new());
    }
    let local_center = {
        let mut pts = Vec::new();
        for mesh in &m.meshes {
            pts.extend(mesh.verts.iter().copied());
        }
        if let Ok((lo, hi)) = bounds(&[pts]) {
            lo.lerp(hi, 0.5)
        } else {
            V::default()
        }
    };

    shell_frames(
        local_center,
        cfg,
        layers,
        sample_pose,
        frame_times,
        system::cache_budget().shared,
    )
}

fn shell_frames(
    local_center: V,
    cfg: &ShellDynamicsConfig,
    layers: usize,
    sample_pose: impl Fn(f64) -> M,
    frame_times: &[f64],
    limit: usize,
) -> R<Vec<ShellFrameState>> {
    let t0 = frame_times[0];
    let place0 = sample_pose(t0);
    let mut state = ShellCheckpoint {
        p: place0.pt(local_center),
        q: place0.decomp().q,
        ..Default::default()
    };
    let make_state = |place: M, lin: V, ang: V, t: f64| -> ShellFrameState {
        let q = place.decomp().q;
        let rx = q.rot(V(1.0, 0.0, 0.0));
        let ry = q.rot(V(0.0, 1.0, 0.0));
        let rz = q.rot(V(0.0, 0.0, 1.0));
        let pv = place.pt(local_center);
        ShellFrameState {
            pivot: [pv.0 as f32, pv.1 as f32, pv.2 as f32],
            rot_cols: [
                [rx.0 as f32, rx.1 as f32, rx.2 as f32],
                [ry.0 as f32, ry.1 as f32, ry.2 as f32],
                [rz.0 as f32, rz.1 as f32, rz.2 as f32],
            ],
            inertia_lin: [lin.0 as f32, lin.1 as f32, lin.2 as f32],
            inertia_ang: [ang.0 as f32, ang.1 as f32, ang.2 as f32],
            wind: cfg.wind,
            wind_gust: cfg.wind_gust,
            wind_freq: cfg.wind_freq,
            time: t as f32,
            material_tint: cfg.material_tint,
            layers,
        }
    };

    let mut out = Vec::with_capacity(frame_times.len());
    out.push(make_state(place0, state.lin, state.ang, t0));
    let mut sim_t = t0;
    static CACHE: crate::bake_cache::BakeCache<std::sync::Arc<ShellInputs>, Vec<ShellCheckpoint>> =
        crate::bake_cache::BakeCache::new();
    // Bound temporary pose samples even for long shots. Rendering attributes are applied afresh.
    for chunk in frame_times[1..].chunks(256) {
        let mut inputs = ShellInputs {
            initial: [
                state.p,
                state.q.0,
                state.velocity,
                state.lin,
                state.lin_du,
                state.ang,
                state.ang_du,
            ]
            .map(|v| v.a().map(f64::to_bits)),
            initial_w: state.q.1.to_bits(),
            spring: [
                cfg.stiffness_hz,
                cfg.damping,
                cfg.inertia_scale,
                cfg.ang_inertia_scale,
                cfg.max_bend,
            ]
            .map(f32::to_bits),
            samples: Vec::new(),
            ends: Vec::with_capacity(chunk.len()),
        };
        let mut places = Vec::with_capacity(chunk.len());
        for &target_t in chunk {
            system::check_canceled()?;
            let end_t = target_t.max(sim_t);
            let steps = (((end_t - sim_t) / crate::physics::DT).round() as usize).max(1);
            let h = (end_t - sim_t) / steps as f64;
            for i in 1..=steps {
                let place = sample_pose(sim_t + i as f64 * h);
                let V(x, y, z) = place.pt(local_center);
                let Q(V(qx, qy, qz), qw) = place.decomp().q;
                inputs
                    .samples
                    .push([x, y, z, qx, qy, qz, qw, h].map(f64::to_bits));
            }
            inputs.ends.push(inputs.samples.len());
            places.push((sample_pose(end_t), end_t));
            sim_t = end_t;
        }
        let key = std::sync::Arc::new(inputs);
        let mut resumed = false;
        let (frames, hit) = CACHE.get_or_bake(
            key.clone(),
            limit,
            || {
                let mut frames = Vec::with_capacity(key.ends.len());
                if limit > 0 {
                    let shared = std::cell::Cell::new(0);
                    if let Some(prev) = CACHE.get_matching(|k, _| {
                        let n = key.shared_frames(k);
                        shared.set(n.max(shared.get()));
                        n
                    }) {
                        frames.extend_from_slice(&prev[..shared.get()]);
                        resumed = true;
                    }
                }
                integrate_shell(cfg, state, &key, frames)
            },
            |key, frames| {
                size_of::<ShellInputs>()
                    + 2 * size_of::<usize>()
                    + key.samples.capacity() * size_of::<[u64; 8]>()
                    + key.ends.capacity() * size_of::<usize>()
                    + frames.capacity() * size_of::<ShellCheckpoint>()
            },
        )?;
        if limit > 0 {
            system::cache_event(if hit {
                "shell_hit"
            } else if resumed {
                "shell_resume"
            } else {
                "shell_miss"
            });
        }
        for ((place, t), frame) in places.into_iter().zip(frames.iter()) {
            out.push(make_state(place, frame.lin, frame.ang, t));
            state = *frame;
        }
    }
    Ok(out)
}
