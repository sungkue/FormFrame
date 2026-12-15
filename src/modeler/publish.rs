use super::types::{Aabb, LayoutPlan, RawMesh, ResolvedMaterial, ShapeSpec, Spec};
use crate::assemble::{accessor, vector_accessor};
use crate::mesh_bvh::FlatBvh;
use crate::{R, V, fail, json::*};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

pub struct RealizedPart {
    pub name: String,
    /// Already in GLB space: part frame, mirror and pivot shift applied.
    pub mesh: Arc<RawMesh>,
    pub from_cache: bool,
}

// ponytail: at most 256 samples can miss narrow contacts; increase sampling for higher precision.
const CONTACT_SAMPLES: usize = 256;

/// Writes `spec.output` (a node per part, sockets as empty nodes) and returns the numbers-only report.
pub fn publish_glb_and_report(spec: &Spec, plan: &LayoutPlan, realized: &[RealizedPart]) -> R<J> {
    publish_glb_and_report_opts(spec, plan, realized, false)
}

pub fn publish_glb_and_report_opts(
    spec: &Spec,
    plan: &LayoutPlan,
    realized: &[RealizedPart],
    overwrite: bool,
) -> R<J> {
    let meshes: BTreeMap<&str, &RealizedPart> =
        realized.iter().map(|r| (r.name.as_str(), r)).collect();
    let used_materials: BTreeSet<&str> = spec
        .parts
        .values()
        .filter_map(|p| p.mat.as_deref())
        .collect();
    let mat_index: BTreeMap<&str, usize> = spec
        .materials
        .keys()
        .filter(|k| used_materials.contains(k.as_str()))
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let mut doc = obj([
        (
            "asset",
            obj([
                ("version", st("2.0")),
                ("generator", st("FormFrame make-model")),
            ]),
        ),
        ("buffers", arr([obj([])])),
        ("scene", num(0)),
        (
            "scenes",
            arr([obj([(
                "nodes",
                nums((0..spec.parts.len()).map(|i| i as f64)),
            )])]),
        ),
    ]);
    if !mat_index.is_empty() {
        doc["materials"] = arr(spec
            .materials
            .iter()
            .filter(|(k, _)| used_materials.contains(k.as_str()))
            .map(|(k, m)| material(k, m)));
    }
    let mesh_part_count = spec
        .parts
        .iter()
        .filter(|(n, p)| {
            !matches!(p.shape, ShapeSpec::Socket)
                && meshes.get(n.as_str()).is_some_and(|r| !r.mesh.is_empty())
        })
        .count();
    let uv_grid = (mesh_part_count as f64).sqrt().ceil().max(1.0) as usize;
    let mut uv_slot = 0usize;

    let hd = spec.units.head_m;
    let mut bin = Vec::new();
    let mut parts = BTreeMap::new();
    let mut total: Option<Aabb> = None;
    let (mut tris, mut verts, mut recomputed, mut cached) = (0, 0, 0, 0);
    for (name, part) in &spec.parts {
        let lp = plan
            .parts
            .get(name)
            .ok_or_else(|| format!("make-model: layout has no part '{name}'"))?;
        let anchors = J::Obj(
            lp.world_anchors
                .iter()
                .map(|(k, (p, _))| (k.clone(), v3(*p)))
                .collect(),
        );
        let mut tag = obj([
            ("tag", st(shape_tag(&part.shape))),
            ("anchors", anchors.clone()),
        ]);
        let mut entry = obj([("tris", num(0))]);
        if let Some(m) = &part.mat {
            entry["mat"] = st(m);
        }
        if let Some(d) = part.deform {
            entry["deform"] = st(d.as_str());
            tag["deform"] = st(d.as_str());
        }
        if let Some(b) = &part.parent_bone {
            entry["parent_bone"] = st(b);
            tag["parent_bone"] = st(b);
        }
        let mut node = obj([("name", st(name))]);
        match (&part.shape, meshes.get(name.as_str())) {
            (ShapeSpec::Socket, _) => {
                let t = lp.frame.origin + plan.world_shift;
                node["translation"] = nums(t.a());
                node["rotation"] = nums(lp.frame.rot.a());
                entry["pos"] = v3(t);
            }
            (_, Some(r)) => {
                if r.from_cache {
                    cached += 1
                } else {
                    recomputed += 1
                }
                if let Some(bb) = r.mesh.aabb().filter(|_| !r.mesh.is_empty()) {
                    let material = match &part.mat {
                        Some(m) => Some(*mat_index.get(m.as_str()).ok_or_else(|| {
                            format!("make-model: part '{name}' uses undefined material '{m}'")
                        })?),
                        None => None,
                    };
                    let tile = (uv_slot, uv_grid);
                    uv_slot += 1;
                    node["mesh"] = write_mesh(&mut doc, &mut bin, name, &r.mesh, material, tile)?;
                    entry["tris"] = num(r.mesh.tris.len());
                    entry["bbox"] = bbox(bb);
                    if let Some(hd) = hd {
                        entry["size_hd"] = in_hd(bb.size(), hd);
                    }
                    tris += r.mesh.tris.len();
                    verts += r.mesh.pos.len();
                    total = Some(total.map_or(bb, |t| t.union(bb)));
                }
            }
            // Never realized: still a named node with tris 0, so the part list never shrinks.
            (_, None) => {}
        }
        node["extras"] = obj([("formframe_part", tag)]);
        if spec.compact {
            let selected: BTreeMap<String, J> = lp
                .world_anchors
                .iter()
                .filter(|(anchor, _)| {
                    matches!(anchor.as_str(), "center" | "top" | "bottom")
                        || plan.relations.iter().any(|r| {
                            (r.part == *name && r.own_anchor == **anchor)
                                || (r.target_part.as_deref() == Some(name.as_str())
                                    && r.target
                                        .strip_prefix(name.as_str())
                                        .and_then(|s| s.strip_prefix('.'))
                                        == Some(anchor.as_str()))
                        })
                })
                .map(|(k, (p, _))| (k.clone(), v3(*p)))
                .collect();
            if !selected.is_empty() {
                entry["anchors"] = J::Obj(selected);
            }
        } else {
            entry["anchors"] = anchors;
        }
        doc["nodes"].push(node)?;
        parts.insert(name.clone(), entry);
    }

    let mut units = obj([
        ("proportion", st(spec.units.proportion.as_str())),
        ("heads", rnum(spec.units.heads, 1e3)),
    ]);
    if let Some(h) = spec.units.height_m {
        units["H"] = rnum(h, 1e5);
    }
    if let Some(h) = hd {
        units["hd"] = rnum(h, 1e5);
    }
    let measure = || contacts(spec, plan, &meshes);
    let analyze = || super::diagnostics::analyze_model(spec, plan, realized);
    let (gaps, diagnostics) = if tris > 16_000
        && let Some(permit) = crate::parallel::take_extra_permits(1).pop()
    {
        let ctx = crate::system::worker_context();
        std::thread::scope(|scope| -> R<_> {
            let worker = scope.spawn(move || {
                let _permit = permit;
                ctx.run(measure)
            });
            let diagnostics = analyze();
            Ok((
                worker.join().map_err(|_| "contact worker panicked")?,
                diagnostics,
            ))
        })?
    } else {
        (measure(), analyze())
    };
    let mut report = obj([
        ("output", st(&spec.output)),
        (
            "coords",
            obj([
                ("up", st("+Y")),
                ("front", st("+Z")),
                ("left", st("+X")),
                ("unit", st("m")),
                ("color_input", st("srgb->linear")),
            ]),
        ),
        ("units", units),
        (
            "totals",
            obj([
                ("parts", num(spec.parts.len())),
                ("tris", num(tris)),
                ("verts", num(verts)),
                ("materials", num(mat_index.len())),
                ("recomputed", num(recomputed)),
                ("cached", num(cached)),
            ]),
        ),
        ("parts", J::Obj(parts)),
        (
            "relations",
            arr(plan.relations.iter().map(|r| {
                obj([
                    ("part", st(&r.part)),
                    ("kind", st(r.kind)),
                    ("target", st(&r.target)),
                    ("own", st(&r.own_anchor)),
                    ("gap_m", rnum(r.declared_gap_m, 1e5)),
                ])
            })),
        ),
        ("contacts", gaps),
        ("diagnostics", diagnostics),
    ]);
    if let Some(b) = total {
        let mut j = bbox(b);
        j["size_m"] = v3(b.size());
        if let Some(hd) = hd {
            j["size_hd"] = in_hd(b.size(), hd);
        }
        report["bbox"] = j;
    }
    if let Some(sk) = &plan.skeleton {
        let ground = spec.skeleton.as_ref().map_or(0., |s| s.ground_y);
        report["proportions"] = obj([
            ("heads", rnum(sk.height_m / sk.head_unit_m, 1e2)),
            ("hd_m", rnum(sk.head_unit_m, 1e5)),
            (
                "joints_hd",
                J::Obj(
                    sk.joints
                        .iter()
                        .map(|(n, j)| (n.clone(), rnum((j.head.1 - ground) / sk.head_unit_m, 1e2)))
                        .collect(),
                ),
            ),
        ]);
        // The skeleton is laid out before the pivot shift, like part frames; the written vertices are after it.
        report["rig"] = obj([
            ("landmark_space", st("world")),
            (
                "landmarks",
                J::Obj(
                    sk.landmarks
                        .iter()
                        .map(|(n, p)| (n.clone(), v3(*p + plan.world_shift)))
                        .collect(),
                ),
            ),
        ]);
        let key_landmarks = [
            "head.top",
            "head.forehead",
            "head.brow.L",
            "head.brow.R",
            "head.eye.L",
            "head.eye.R",
            "head.nose",
            "head.nose_tip",
            "head.mouth",
            "head.chin",
            "head.ear.L",
            "head.ear.R",
            "neck.center",
            "chest.front",
            "pelvis.front",
            "hand.L.grip",
            "hand.R.grip",
        ];
        let surf_lm: BTreeMap<String, J> = key_landmarks
            .into_iter()
            .filter_map(|k| {
                sk.anchors
                    .get(k)
                    .map(|(p, _)| (k.to_owned(), v3(*p + plan.world_shift)))
            })
            .collect();
        if !surf_lm.is_empty() {
            report["surface_landmarks"] = J::Obj(surf_lm);
        }
    }
    // Written last so a failure above never leaves a published file behind.
    let grains: Vec<_> = mat_index.keys().map(|k| spec.materials[*k].grain).collect();
    attach_grain_normal_textures(&mut doc, &mut bin, &grains)?;
    if overwrite {
        crate::model::write_glb_replace(doc, &bin, &[], Path::new(&spec.output))?
            .finish_replace()?;
    } else {
        crate::model::write_glb(doc, &bin, &[], Path::new(&spec.output))?.finish()?;
    }
    Ok(report)
}

/// `grains[i]` belongs to `doc["materials"][i]`.
fn attach_grain_normal_textures(
    doc: &mut J,
    bin: &mut Vec<u8>,
    grains: &[Option<(super::grain::GrainKind, f64)>],
) -> R<()> {
    if grains.iter().all(Option::is_none) {
        return Ok(());
    }
    let sampler = doc["samplers"].push(obj([
        ("magFilter", num(9729)),
        ("minFilter", num(9987)),
        ("wrapS", num(10497)),
        ("wrapT", num(10497)),
    ]))?;
    let mut tex_by_kind: BTreeMap<super::grain::GrainKind, usize> = BTreeMap::new();
    for (mat_slot, &grain) in grains.iter().enumerate() {
        if doc["materials"].items()?[mat_slot]["normalTexture"] != J::Null {
            continue;
        }
        let Some((gk, gscale)) = grain else {
            continue;
        };
        let tex_idx = if let Some(&existing) = tex_by_kind.get(&gk) {
            existing
        } else {
            let png_bytes = super::grain::build_grain_normal_png(gk)?;
            let off = crate::buffers::append(bin, &png_bytes)?;
            let view = doc["bufferViews"].push(obj([
                ("buffer", num(0)),
                ("byteOffset", num(off)),
                ("byteLength", num(png_bytes.len())),
            ]))?;
            let src = doc["images"].push(obj([
                ("bufferView", num(view)),
                ("mimeType", st("image/png")),
                ("name", st(&format!("grain_{}", gk.as_str()))),
            ]))?;
            let tid =
                doc["textures"].push(obj([("source", num(src)), ("sampler", num(sampler))]))?;
            tex_by_kind.insert(gk, tid);
            tid
        };
        if let J::Arr(mat_arr) = &mut doc["materials"]
            && let Some(mat_obj) = mat_arr.get_mut(mat_slot)
        {
            mat_obj["normalTexture"] = obj([("index", num(tex_idx)), ("scale", J::Num(gscale))]);
        }
    }
    Ok(())
}

pub fn publish_script_scene(
    scene: &super::script::ScriptScene,
    output: Option<&str>,
    dry_run: bool,
    overwrite: bool,
    preview_written: Option<&str>,
) -> R<J> {
    publish_script_with_pivots(
        scene,
        output,
        dry_run,
        overwrite,
        preview_written,
        &BTreeMap::new(),
        &J::Null,
    )
}

pub(super) fn publish_script_with_pivots(
    scene: &super::script::ScriptScene,
    output: Option<&str>,
    dry_run: bool,
    overwrite: bool,
    preview_written: Option<&str>,
    pivots: &BTreeMap<String, V>,
    job: &J,
) -> R<J> {
    let maps = &job["surface_maps"];
    // Mapped parts get their own material below, so they must not pull in photo or grain images.
    let used_materials: BTreeSet<&str> = scene
        .parts
        .iter()
        .filter(|p| !p.mesh.is_empty() && maps[p.name.as_str()] == J::Null)
        .map(|p| p.mat.as_str())
        .collect();
    let mat_index: BTreeMap<&str, usize> = scene
        .materials
        .keys()
        .filter(|k| used_materials.contains(k.as_str()))
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();

    let non_empty_parts: Vec<&super::script::ScriptPart> =
        scene.parts.iter().filter(|p| !p.mesh.is_empty()).collect();
    let mut doc = obj([
        (
            "asset",
            obj([
                ("version", st("2.0")),
                ("generator", st("FormFrame make-model")),
            ]),
        ),
        ("buffers", arr([obj([])])),
        ("scene", num(0)),
        (
            "scenes",
            arr([obj([(
                "nodes",
                nums((0..non_empty_parts.len()).map(|i| i as f64)),
            )])]),
        ),
    ]);
    if !mat_index.is_empty() {
        doc["materials"] = arr(scene
            .materials
            .iter()
            .filter(|(k, _)| used_materials.contains(k.as_str()))
            .map(|(k, m)| material(k, m)));
    }

    let mut bin = Vec::new();
    let (tiled, photo) = super::surfaces::attach(
        &mut doc,
        &mut bin,
        scene,
        &mat_index,
        job,
        !dry_run && output.is_some(),
    )?;
    if maps != &J::Null {
        for (name, spec) in maps.obj()? {
            if !non_empty_parts.iter().any(|p| p.name == *name) {
                return fail(&format!("surface_maps: unknown part {name}"));
            }
            let tile = spec["tile_m"].f()?;
            if !tile.is_finite() || tile <= 0. || !matches!(spec["plane"].s()?, "xy" | "xz" | "yz")
            {
                return fail("surface_maps: use positive tile_m and plane xy, xz or yz");
            }
            if spec["base_color"] == J::Null
                && spec["normal"] == J::Null
                && spec["metallic_roughness"] == J::Null
            {
                return fail("surface_maps: provide at least one texture");
            }
        }
    }
    let uv_grid = (non_empty_parts.len() as f64).sqrt().ceil().max(1.0) as usize;
    let mut parts_json = BTreeMap::new();
    let mut total: Option<Aabb> = None;
    let (mut tris, mut verts) = (0usize, 0usize);
    let mut custom_textures = BTreeMap::new();
    let mut grains: Vec<_> = mat_index
        .keys()
        .map(|k| scene.materials[*k].grain)
        .collect();
    let mut realized_for_alerts = Vec::with_capacity(non_empty_parts.len());

    for (uv_slot, part) in non_empty_parts.iter().enumerate() {
        let bb = part
            .mesh
            .aabb()
            .ok_or_else(|| format!("make-model: part '{}' has empty bounds", part.name))?;
        let mat_idx = mat_index.get(part.mat.as_str()).copied();
        let mut node = obj([("name", st(&part.name))]);
        if !dry_run && output.is_some() {
            // glTF rotates around the node origin. Keep world geometry and the report unchanged.
            let local_mesh;
            let mesh = if let Some(&pivot) = pivots.get(&part.name) {
                node["translation"] = nums(pivot.a());
                local_mesh = super::unshift_mesh(&part.mesh, pivot);
                &local_mesh
            } else {
                &part.mesh
            };
            let spec = &maps[part.name.as_str()];
            let mut mapped;
            let (mesh, mat_idx, tile) = if *spec == J::Null {
                let tile = if mat_idx.is_some_and(|i| tiled[i]) {
                    (0, 1)
                } else {
                    (uv_slot, uv_grid)
                };
                (mesh, mat_idx, tile)
            } else {
                mapped = mesh.clone();
                let size = spec["tile_m"].f()?;
                let plane = spec["plane"].s()?;
                mapped.uv = part
                    .mesh
                    .pos
                    .iter()
                    .map(|&V(x, y, z)| {
                        let (u, v) = match plane {
                            "xy" => (x, -y),
                            "yz" => (z, -y),
                            _ => (x, z),
                        };
                        [(u / size) as f32, (v / size) as f32]
                    })
                    .collect();
                let Some(source) = scene.materials.get(&part.mat) else {
                    return fail("surface_maps requires a material on the part");
                };
                let mut mat = material(&part.name, source);
                for (key, slot) in [
                    ("base_color", "baseColorTexture"),
                    ("normal", "normalTexture"),
                    ("metallic_roughness", "metallicRoughnessTexture"),
                ] {
                    if spec[key] == J::Null {
                        continue;
                    }
                    let file = spec[key].s()?;
                    let tex = if let Some(&idx) = custom_textures.get(file) {
                        idx
                    } else {
                        let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
                        if crate::img_decode::decode_image_rgba_budget(&bytes, 256 << 20)?.is_none()
                        {
                            return fail(&format!("{file}: expected PNG or JPEG"));
                        }
                        let mime = if bytes.starts_with(&[255, 216]) {
                            "image/jpeg"
                        } else {
                            "image/png"
                        };
                        let off = crate::buffers::append(&mut bin, &bytes)?;
                        let view = doc["bufferViews"].push(obj([
                            ("buffer", num(0)),
                            ("byteOffset", num(off)),
                            ("byteLength", num(bytes.len())),
                        ]))?;
                        let src = doc["images"]
                            .push(obj([("bufferView", num(view)), ("mimeType", st(mime))]))?;
                        let tex = doc["textures"].push(obj([("source", num(src))]))?;
                        custom_textures.insert(file, tex);
                        tex
                    };
                    let target = if key == "normal" {
                        &mut mat
                    } else {
                        &mut mat["pbrMetallicRoughness"]
                    };
                    target[slot] = obj([("index", num(tex))]);
                }
                grains.push(source.grain);
                (&mapped, Some(doc["materials"].push(mat)?), (0, 1))
            };
            node["mesh"] = write_mesh(&mut doc, &mut bin, &part.name, mesh, mat_idx, tile)?;
        }
        let mut tag = obj([("tag", st("script"))]);
        let mut entry = obj([
            ("tris", num(part.mesh.tris.len())),
            ("mat", st(&part.mat)),
            ("bbox", bbox(bb)),
        ]);
        if let Some(d) = part.deform {
            entry["deform"] = st(d.as_str());
            tag["deform"] = st(d.as_str());
        }
        if let Some(b) = &part.parent_bone {
            entry["parent_bone"] = st(b);
            tag["parent_bone"] = st(b);
        }
        node["extras"] = obj([("formframe_part", tag)]);
        doc["nodes"].push(node)?;
        parts_json.insert(part.name.clone(), entry);
        tris += part.mesh.tris.len();
        verts += part.mesh.pos.len();
        total = Some(total.map_or(bb, |t| t.union(bb)));
        realized_for_alerts.push(RealizedPart {
            name: part.name.clone(),
            mesh: Arc::new(part.mesh.clone()),
            from_cache: false,
        });
    }

    if !dry_run && let Some(out_path) = output {
        attach_grain_normal_textures(&mut doc, &mut bin, &grains)?;
        if overwrite {
            crate::model::write_glb_replace(doc, &bin, &[], Path::new(out_path))?
                .finish_replace()?;
        } else {
            crate::model::write_glb(doc, &bin, &[], Path::new(out_path))?.finish()?;
        }
    }

    // Counted from the job, not `doc`, so a dry run reports the same total.
    let mapped_parts = non_empty_parts
        .iter()
        .filter(|p| maps[p.name.as_str()] != J::Null)
        .count();
    let mut report = obj([
        (
            "coords",
            obj([
                ("up", st("+Y")),
                ("front", st("+Z")),
                ("left", st("+X")),
                ("unit", st("m")),
            ]),
        ),
        (
            "totals",
            obj([
                ("parts", num(non_empty_parts.len())),
                ("tris", num(tris)),
                ("verts", num(verts)),
                ("materials", num(mat_index.len() + mapped_parts)),
            ]),
        ),
        ("parts", J::Obj(parts_json)),
    ]);
    report["photo_materials"] = photo;
    if let Some(out_path) = output.filter(|_| !dry_run) {
        report["output"] = st(out_path);
    }
    if let Some(prev) = preview_written {
        report["preview"] = st(prev);
    }
    if let Some(b) = total {
        let mut bj = bbox(b);
        bj["size_m"] = v3(b.size());
        report["bbox"] = bj;
    }
    if let Some(alerts) = super::diagnostics::compact_alerts(&realized_for_alerts) {
        report["alerts"] = alerts;
    }
    if !scene.landmarks.is_empty() {
        report["rig"] = obj([
            ("landmark_space", st("world")),
            (
                "landmarks",
                J::Obj(
                    scene
                        .landmarks
                        .iter()
                        .map(|(k, p)| (k.clone(), v3(*p)))
                        .collect(),
                ),
            ),
        ]);
    }
    Ok(report)
}

fn shape_tag(s: &ShapeSpec) -> &'static str {
    match s {
        ShapeSpec::Socket => "socket",
        ShapeSpec::Box { .. } => "box",
        ShapeSpec::Sphere { .. } => "sphere",
        ShapeSpec::Cyl { .. } => "cyl",
        ShapeSpec::Cone { .. } => "cone",
        ShapeSpec::Torus { .. } => "torus",
        ShapeSpec::Ring { .. } => "ring",
        ShapeSpec::Tube { .. } => "tube",
        ShapeSpec::Revolve { .. } => "revolve",
        ShapeSpec::Loft { .. } => "loft",
        ShapeSpec::Sweep { .. } => "sweep",
        ShapeSpec::Extrude2d { .. } => "extrude2d",
        ShapeSpec::Relief(_) => "extrude2d",
        ShapeSpec::Skin { .. } => "skin",
        ShapeSpec::Shell { .. } => "shell",
        ShapeSpec::Pattern { .. } => "pattern",
        ShapeSpec::Compound { .. } => "compound",
    }
}

fn material(name: &str, m: &ResolvedMaterial) -> J {
    let mut j = obj([
        ("name", st(name)),
        (
            "pbrMetallicRoughness",
            obj([
                ("baseColorFactor", nums(m.linear_rgba)),
                ("metallicFactor", J::Num(m.metallic)),
                ("roughnessFactor", J::Num(m.roughness)),
            ]),
        ),
        (
            "extras",
            obj([
                ("wear", J::Num(m.wear)),
                ("look", st(&m.look)),
                ("shot_preset", st(m.shot_preset)),
                ("srgb", st(&m.srgb_hex)),
            ]),
        ),
    ]);
    if m.double_sided {
        j["doubleSided"] = J::Bool(true);
    }
    if let Some(e) = m.emissive_linear {
        j["emissiveFactor"] = nums(e);
    }
    j
}

/// One primitive with no node transform: the vertices are already in GLB space.
fn write_mesh(
    doc: &mut J,
    bin: &mut Vec<u8>,
    name: &str,
    m: &RawMesh,
    material: Option<usize>,
    uv_tile: (usize, usize),
) -> R<J> {
    let n = m.pos.len();
    for (what, len) in [("normals", m.nrm.len()), ("uvs", m.uv.len())] {
        if len != 0 && len != n {
            return fail(&format!(
                "make-model: part '{name}' has {len} {what} for {n} vertices"
            ));
        }
    }
    if m.tris.iter().flatten().any(|&i| i as usize >= n) {
        return fail(&format!(
            "make-model: part '{name}' has a triangle index past its {n} vertices"
        ));
    }
    let mut attributes = obj([("POSITION", vector_accessor(doc, bin, &m.pos, true)?)]);
    if !m.nrm.is_empty() {
        attributes["NORMAL"] = vector_accessor(doc, bin, &m.nrm, false)?;
    }
    if !m.uv.is_empty() {
        let (slot, grid) = uv_tile;
        let bytes: Vec<u8> = if grid <= 1 {
            m.uv.iter()
                .flatten()
                .flat_map(|x| x.to_le_bytes())
                .collect()
        } else {
            let col = (slot % grid) as f32;
            let row = (slot / grid) as f32;
            let inv_g = 1.0 / grid as f32;
            m.uv.iter()
                .flat_map(|&[u, v]| {
                    let up = (col + 0.03 + u.clamp(0.0, 1.0) * 0.94) * inv_g;
                    let vp = (row + 0.03 + v.clamp(0.0, 1.0) * 0.94) * inv_g;
                    [up.to_le_bytes(), vp.to_le_bytes()]
                })
                .flatten()
                .collect()
        };
        attributes["TEXCOORD_0"] = accessor(doc, bin, &bytes, "VEC2", n, 5126)?;
    }
    let idx: Vec<u8> = m
        .tris
        .iter()
        .flatten()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let mut prim = obj([
        ("attributes", attributes),
        (
            "indices",
            accessor(doc, bin, &idx, "SCALAR", 3 * m.tris.len(), 5125)?,
        ),
    ]);
    if let Some(i) = material {
        prim["material"] = num(i);
    }
    Ok(num(doc["meshes"].push(obj([
        ("name", st(name)),
        ("primitives", arr([prim])),
    ]))?))
}

struct Surface<'a> {
    pos: &'a [V],
    tris: Vec<[usize; 3]>,
    bvh: FlatBvh,
    exact_closed: bool,
}

impl<'a> Surface<'a> {
    fn new(m: &'a RawMesh) -> Self {
        let stride = (m.tris.len() / 8_000).max(1);
        let tris: Vec<[usize; 3]> = m
            .tris
            .iter()
            .step_by(stride)
            .map(|t| t.map(|i| i as usize))
            .collect();
        Self {
            bvh: FlatBvh::build(&m.pos, &tris),
            pos: &m.pos,
            tris,
            exact_closed: stride == 1,
        }
    }

    /// Smallest signed distance from sampled `from` vertices to this surface; negative inside it.
    fn gap_from(&self, from: &[V]) -> f64 {
        let bb = self.bvh.root_bb();
        let samples_cap = if self.exact_closed {
            CONTACT_SAMPLES
        } else {
            96
        };
        let idx: Vec<usize> = if from.len() <= samples_cap {
            (0..from.len()).collect()
        } else {
            let mut samples: Vec<usize> = (0..samples_cap - 1)
                .map(|i| i * from.len() / (samples_cap - 1))
                .collect();
            let nearest = (0..from.len())
                .step_by((from.len() / 4_096).max(1))
                .min_by(|&a, &b| bb.dist2_point(from[a]).total_cmp(&bb.dist2_point(from[b])))
                .unwrap_or(0);
            samples.push(nearest);
            samples
        };
        idx.into_iter()
            .map(|i| {
                let (d, q, face_n) = self.bvh.nearest_surface(from[i], self.pos, &self.tris);
                let inside = if self.exact_closed {
                    self.bvh.contains_point(from[i], self.pos, &self.tris)
                } else {
                    (from[i] - q).dot(face_n) < 0.0
                };
                if inside { -d } else { d }
            })
            .fold(f64::INFINITY, f64::min)
    }
}

/// Gaps for parts placed against another part plus `measure_contacts`, each unordered pair once.
fn contacts(spec: &Spec, plan: &LayoutPlan, meshes: &BTreeMap<&str, &RealizedPart>) -> J {
    let mut seen = BTreeSet::new();
    let pairs: Vec<(&str, &str, &str)> = plan
        .relations
        .iter()
        .filter_map(|r| Some((r.part.as_str(), r.target_part.as_deref()?, r.kind)))
        .chain(
            spec.measure_contacts
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str(), "measure")),
        )
        .filter(|&(a, b, _)| seen.insert(if a < b { (a, b) } else { (b, a) }))
        .collect();
    let names: BTreeSet<&str> = pairs.iter().flat_map(|&(a, b, _)| [a, b]).collect();
    let surfaces: BTreeMap<&str, Surface> = names
        .into_iter()
        .filter_map(|n| Some((n, &*meshes.get(n)?.mesh)))
        .filter(|(_, m)| !m.is_empty())
        .map(|(n, m)| (n, Surface::new(m)))
        .collect();
    arr(pairs.into_iter().map(|(a, b, kind)| {
        let gap = match (surfaces.get(a), surfaces.get(b)) {
            (Some(sa), Some(sb)) => Some(sb.gap_from(sa.pos).min(sa.gap_from(sb.pos))),
            _ => None,
        };
        obj([
            ("pair", arr([st(a), st(b)])),
            ("kind", st(kind)),
            ("gap_m", gap.map_or(J::Null, |g| rnum(g, 1e5))),
            ("gap_cm", gap.map_or(J::Null, |g| rnum(g * 100., 1e3))),
        ])
    }))
}

/// Rounded to 1/k with -0 folded to 0; non-finite becomes null since one NaN voids the whole reply.
fn rnum(x: f64, k: f64) -> J {
    let r = (x * k).round() / k + 0.;
    if r.is_finite() { J::Num(r) } else { J::Null }
}

fn v3(v: V) -> J {
    arr(v.a().map(|x| rnum(x, 1e5)))
}

fn in_hd(size: V, hd: f64) -> J {
    arr(size.a().map(|s| rnum(s / hd, 1e3)))
}

/// Exactly `{min, max}` so `@m.result.parts.<name>.bbox` fits `collide_aabb`.
fn bbox(b: Aabb) -> J {
    obj([("min", v3(b.min)), ("max", v3(b.max))])
}

#[cfg(test)]
mod tests {
    use super::super::types::*;
    use super::*;
    use crate::{Q, model::Model};
    use std::f64::consts::FRAC_1_SQRT_2;
    use std::path::PathBuf;

    const SHIFT: V = V(0.25, 0., -0.5);

    fn tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "ff_make_model_{tag}_{}_{nanos}.glb",
            std::process::id()
        ))
    }

    /// Axis-aligned box, outward counter-clockwise faces, per-face normals and UVs.
    fn box_mesh(c: V, h: V) -> RawMesh {
        let mut m = RawMesh::default();
        let e = [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)];
        for a in 0..3 {
            for s in [-1., 1.] {
                let n = e[a] * s;
                let (u, v) = (e[(a + 1) % 3], e[(a + 2) % 3]);
                let (u, v) = if s > 0. { (u, v) } else { (v, u) };
                let base = m.pos.len() as u32;
                for (du, dv) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                    m.pos
                        .push(c + n * h.dot(n).abs() + u * (du * h.dot(u)) + v * (dv * h.dot(v)));
                    m.nrm.push(n);
                    m.uv.push([(du as f32 + 1.) / 2., (dv as f32 + 1.) / 2.]);
                }
                m.tris
                    .extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
            }
        }
        m
    }

    /// 500 triangles near `far`, except vertex `tip_at`, which sits at `tip` and makes one sliver.
    fn slivers(tip_at: usize, tip: V, far: V) -> RawMesh {
        let corner =
            |k: usize| far + V(0., f64::from(k % 3 == 1) * 0.1, f64::from(k % 3 == 2) * 0.1);
        let pos: Vec<V> = (0..1500)
            .map(|k| if k == tip_at { tip } else { corner(k) })
            .collect();
        RawMesh {
            nrm: vec![V::Y; pos.len()],
            uv: vec![[0., 0.]; pos.len()],
            tris: (0..500u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect(),
            pos,
        }
    }

    fn part(name: &str, shape: ShapeSpec, mat: Option<&str>) -> PartSpec {
        PartSpec {
            name: name.into(),
            shape,
            placement: PlacementSpec::Origin {
                pos: V::default(),
                own: None,
            },
            align: None,
            rot_deg: None,
            scale: [1.; 3],
            pivot: None,
            mat: mat.map(Into::into),
            deform: None,
            parent_bone: None,
            crease_deg: 30.,
            finish: vec![],
            mirror_x_applied: false,
            canonical_sig: String::new(),
        }
    }

    fn cube() -> ShapeSpec {
        ShapeSpec::Box {
            size: [0.1; 3],
            bevel: 0.,
            segs: 1,
        }
    }

    fn material_named(name: &str, double_sided: bool) -> ResolvedMaterial {
        ResolvedMaterial {
            name: name.into(),
            look: format!("{name}_look"),
            srgb: [0.5; 3],
            srgb_hex: "#808080".into(),
            linear_rgba: [0.214, 0.214, 0.214, 1.],
            metallic: 1.,
            roughness: 0.4,
            wear: 0.3,
            shot_preset: "brushed_steel",
            double_sided,
            emissive_linear: double_sided.then_some([0.5, 0.25, 0.]),
            grain: None,
        }
    }

    fn spec(output: &Path, parts: Vec<PartSpec>) -> Spec {
        Spec {
            output: output.to_string_lossy().into_owned(),
            compact: true,
            dry_run: false,
            units: UnitContext {
                height_m: Some(1.6),
                head_m: Some(0.2),
                proportion: ProportionPreset::Real7_5,
                heads: 8.,
            },
            skeleton: None,
            materials: BTreeMap::new(),
            parts: parts.into_iter().map(|p| (p.name.clone(), p)).collect(),
            pivot: None,
            measure_contacts: vec![],
        }
    }

    /// One identity-frame layout part per spec part.
    fn plan(spec: &Spec) -> LayoutPlan {
        LayoutPlan {
            order: spec.parts.keys().cloned().collect(),
            waves: vec![spec.parts.keys().cloned().collect()],
            parts: spec
                .parts
                .keys()
                .map(|n| {
                    let lp = LayoutPart {
                        name: n.clone(),
                        frame: PartFrame::default(),
                        local_anchors: BTreeMap::new(),
                        world_anchors: BTreeMap::new(),
                        approx_bbox: Aabb::empty(),
                        deps: vec![],
                        wave: 0,
                    };
                    (n.clone(), lp)
                })
                .collect(),
            relations: vec![],
            skeleton: None,
            world_shift: SHIFT,
            approx_total_bbox: Aabb::empty(),
        }
    }

    fn realized(meshes: Vec<(&str, RawMesh, bool)>) -> Vec<RealizedPart> {
        meshes
            .into_iter()
            .map(|(name, mesh, from_cache)| RealizedPart {
                name: name.into(),
                mesh: Arc::new(mesh),
                from_cache,
            })
            .collect()
    }

    /// base 40 x 4 x 40 cm on y = 0; knob floats 8 mm above it; peg sinks 5 mm into it; grip is a socket.
    fn fixture(output: &Path, compact: bool) -> (Spec, LayoutPlan, Vec<RealizedPart>) {
        let mut base = part("base", cube(), Some("iron"));
        base.deform = Some(DeformTag::Rigid);
        base.parent_bone = Some("hand.R".into());
        let mut s = spec(
            output,
            vec![
                base,
                part("armor/knob.L", cube(), Some("brass")),
                part("peg", cube(), None),
                part("grip", ShapeSpec::Socket, None),
            ],
        );
        s.compact = compact;
        s.materials = [("iron", false), ("brass", true)]
            .into_iter()
            .map(|(n, d)| (n.to_string(), material_named(n, d)))
            .collect();
        s.measure_contacts = [("armor/knob.L", "base"), ("peg", "base"), ("grip", "base")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .to_vec();
        s.skeleton = Some(SkeletonSpec {
            preset: "humanoid".into(),
            pose: RestPoseKind::APose,
            chest_width: None,
            pelvis_width: None,
            shoulder_width: None,
            arm_drop_deg: None,
            ground_y: 0.1,
            joint_overrides: BTreeMap::new(),
        });
        let mut p = plan(&s);
        let parts = &mut p.parts;
        parts.get_mut("base").unwrap().world_anchors =
            BTreeMap::from([("top".to_string(), (V(0., 0.04, 0.), V::Y))]);
        parts.get_mut("grip").unwrap().frame = PartFrame {
            origin: V(0.1, 0.2, 0.3),
            rot: Q(V(0., FRAC_1_SQRT_2, 0.), FRAC_1_SQRT_2),
            ..PartFrame::default()
        };
        // Larger part first, so measuring only one direction would miss the 8 mm gap.
        p.relations = vec![RelationEdge {
            part: "base".into(),
            kind: "attach",
            target: "armor/knob.L.bottom".into(),
            target_part: Some("armor/knob.L".into()),
            own_anchor: "top".into(),
            declared_gap_m: 0.008,
        }];
        let joint = |name: &str, y: f64| BoneJoint {
            name: name.into(),
            parent: None,
            head: V(0., y, 0.02),
            tail: V(0., y + 0.1, 0.02),
            radius_hint: 0.05,
        };
        p.skeleton = Some(LayoutSkeleton {
            joints: [joint("pelvis", 1.), joint("head", 1.6)]
                .map(|j| (j.name.clone(), j))
                .into(),
            order: vec!["pelvis".into(), "head".into()],
            landmarks: BTreeMap::from([("pelvis".to_string(), V(0., 1., 0.02))]),
            anchors: BTreeMap::new(),
            height_m: 1.6,
            head_unit_m: 0.2,
        });
        let r = realized(vec![
            ("base", box_mesh(V(0., 0.02, 0.), V(0.2, 0.02, 0.2)), false),
            (
                "armor/knob.L",
                box_mesh(V(-0.1, 0.078, 0.), V(0.05, 0.03, 0.05)),
                true,
            ),
            (
                "peg",
                box_mesh(V(0.1, 0.055, 0.), V(0.02, 0.02, 0.02)),
                false,
            ),
            ("grip", RawMesh::default(), false),
        ]);
        (s, p, r)
    }

    fn close(a: V, b: V) -> bool {
        (a - b).len() < 1e-6
    }

    #[test]
    fn glb_round_trips_world_vertices_uvs_sorted_materials_and_sockets() {
        let path = tmp("glb");
        let (s, p, r) = fixture(&path, true);
        publish_glb_and_report(&s, &p, &r).unwrap();
        let m = Model::load(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(
            m.names,
            ["armor/knob.L", "base", "grip", "peg"],
            "a node per part"
        );
        assert_eq!(m.meshes.len(), 3, "the socket has no mesh");
        let mesh = |name: &str| m.meshes.iter().find(|x| m.names[x.node] == name).unwrap();
        let base = mesh("base");
        assert_eq!((base.verts.len(), base.triangles.len()), (24, 12));
        let (lo, hi) = crate::model::bounds(std::slice::from_ref(&base.verts)).unwrap();
        assert!(
            close(lo, V(-0.2, 0., -0.2)) && close(hi, V(0.2, 0.04, 0.2)),
            "world-space vertices"
        );
        assert_eq!(
            m.rest[m.id("base").unwrap()].t.a(),
            [0.; 3],
            "mesh nodes carry no transform"
        );
        let (set, uv) = base.uv[0];
        assert_eq!(set, 0);
        assert_eq!(
            m.doc["accessors"].items().unwrap()[uv]["count"],
            num(24),
            "a UV per vertex"
        );

        let mats = m.doc["materials"].items().unwrap();
        let names: Vec<&str> = mats.iter().map(|x| x["name"].s().unwrap()).collect();
        assert_eq!(names, ["brass", "iron"], "materials sorted by name");
        assert_eq!(base.material, Some(1));
        assert_eq!(mesh("armor/knob.L").material, Some(0));
        assert_eq!(mesh("peg").material, None);
        let iron = &mats[1];
        assert_eq!(
            iron["pbrMetallicRoughness"]["baseColorFactor"],
            nums([0.214, 0.214, 0.214, 1.])
        );
        assert_eq!(iron["pbrMetallicRoughness"]["roughnessFactor"], J::Num(0.4));
        assert_eq!(
            iron["extras"],
            obj([
                ("look", st("iron_look")),
                ("shot_preset", st("brushed_steel")),
                ("srgb", st("#808080")),
                ("wear", J::Num(0.3)),
            ])
        );
        assert_eq!(iron["doubleSided"], J::Null);
        assert_eq!(mats[0]["doubleSided"], J::Bool(true));
        assert_eq!(mats[0]["emissiveFactor"], nums([0.5, 0.25, 0.]));

        let nodes = m.doc["nodes"].items().unwrap();
        let g = m.id("grip").unwrap();
        assert_eq!(nodes[g]["mesh"], J::Null);
        assert!(
            close(m.rest[g].t, V(0.35, 0.2, -0.2)),
            "socket at frame origin + pivot shift"
        );
        assert!(close(m.rest[g].q.0, V(0., FRAC_1_SQRT_2, 0.)));
        assert_eq!(nodes[g]["extras"]["formframe_part"]["tag"], st("socket"));
        let fp = &nodes[m.id("base").unwrap()]["extras"]["formframe_part"];
        assert_eq!(fp["tag"], st("box"));
        assert_eq!(fp["deform"], st("rigid"));
        assert_eq!(fp["parent_bone"], st("hand.R"));
        assert_eq!(fp["anchors"]["top"], nums([0., 0.04, 0.]));
    }

    #[test]
    fn report_gives_gaps_and_numbers_without_verdicts() {
        let path = tmp("report");
        let (s, p, r) = fixture(&path, true);
        let rep = publish_glb_and_report(&s, &p, &r).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(
            parse(rep.dump().as_bytes()).unwrap(),
            rep,
            "valid JSON, no NaN or inf"
        );
        for k in ["status", "pass", "passed", "ok"] {
            assert_eq!(rep[k], J::Null, "no verdict field '{k}'");
        }
        let contacts = rep["contacts"].items().unwrap();
        let gap = |a: &str, b: &str| {
            contacts
                .iter()
                .find(|c| c["pair"] == arr([st(a), st(b)]))
                .unwrap_or_else(|| panic!("no contact {a} {b}: {}", rep["contacts"].dump()))
        };
        let attach = gap("base", "armor/knob.L");
        assert_eq!(attach["kind"], st("attach"));
        assert_eq!(attach["gap_cm"], J::Num(0.8));
        assert_eq!(attach["gap_m"], J::Num(0.008));
        assert_eq!(
            gap("peg", "base")["gap_cm"],
            J::Num(-0.5),
            "overlap is negative"
        );
        assert_eq!(gap("peg", "base")["kind"], st("measure"));
        assert_eq!(
            gap("grip", "base")["gap_m"],
            J::Null,
            "a socket has no surface"
        );
        assert_eq!(
            contacts.len(),
            3,
            "the reversed duplicate pair is measured once"
        );

        let base = &rep["parts"]["base"];
        assert_eq!(
            base["bbox"],
            obj([
                ("min", nums([-0.2, 0., -0.2])),
                ("max", nums([0.2, 0.04, 0.2]))
            ])
        );
        assert_eq!(base["tris"], num(12));
        assert_eq!(base["mat"], st("iron"));
        assert_eq!(base["deform"], st("rigid"));
        assert_eq!(base["parent_bone"], st("hand.R"));
        assert_eq!(base["size_hd"], nums([2., 0.2, 2.]));
        assert_eq!(base["anchors"]["top"], nums([0., 0.04, 0.]));
        assert_eq!(rep["parts"]["grip"]["pos"], nums([0.35, 0.2, -0.2]));
        assert_eq!(rep["parts"]["grip"]["tris"], num(0));
        assert_eq!(rep["parts"]["peg"]["mat"], J::Null);
        assert_eq!(
            rep["totals"],
            obj([
                ("cached", num(1)),
                ("materials", num(2)),
                ("parts", num(4)),
                ("recomputed", num(2)),
                ("tris", num(36)),
                ("verts", num(72)),
            ])
        );
        assert_eq!(rep["bbox"]["max"], nums([0.2, 0.108, 0.2]));
        assert_eq!(rep["bbox"]["size_m"], nums([0.4, 0.108, 0.4]));
        assert_eq!(rep["units"]["H"], J::Num(1.6));
        assert_eq!(rep["coords"]["up"], st("+Y"));
        assert_eq!(rep["output"], st(&s.output));
        assert_eq!(rep["relations"].items().unwrap()[0]["gap_m"], J::Num(0.008));
        assert_eq!(rep["rig"]["landmark_space"], st("world"));
        assert_eq!(
            rep["rig"]["landmarks"]["pelvis"],
            nums([0.25, 1., -0.48]),
            "landmarks share the vertices' pivot shift"
        );
        assert_eq!(rep["proportions"]["joints_hd"]["head"], J::Num(7.5));
        assert_eq!(rep["proportions"]["heads"], J::Num(8.));

        let path = tmp("full");
        let (s, p, r) = fixture(&path, false);
        let full = publish_glb_and_report(&s, &p, &r).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(
            full["parts"]["base"]["anchors"]["top"],
            nums([0., 0.04, 0.])
        );
    }

    #[test]
    fn same_input_writes_same_bytes_and_never_overwrites() {
        let (a, b) = (tmp("same_a"), tmp("same_b"));
        for path in [&a, &b] {
            let (s, p, r) = fixture(path, true);
            publish_glb_and_report(&s, &p, &r).unwrap();
        }
        let bytes = std::fs::read(&a).unwrap();
        assert_eq!(bytes, std::fs::read(&b).unwrap());
        let (s, p, r) = fixture(&a, true);
        assert!(
            publish_glb_and_report(&s, &p, &r).is_err(),
            "existing output is kept"
        );
        assert_eq!(std::fs::read(&a).unwrap(), bytes);
        for path in [&a, &b] {
            std::fs::remove_file(path).ok();
        }
    }

    #[test]
    fn surface_maps_keep_grain_and_embed_no_unused_images() {
        use super::super::grain::{GrainKind, build_grain_normal_png};
        use super::super::script::{ScriptPart, ScriptScene};
        let (png, path) = (tmp("maps_src"), tmp("maps"));
        std::fs::write(&png, build_grain_normal_png(GrainKind::Wood).unwrap()).unwrap();
        let mat = |look: &str, grain| {
            let mut m = material_named(look, false);
            m.look = look.into();
            m.grain = grain;
            (look.to_string(), m)
        };
        let part = |name: &str, mat: &str| ScriptPart {
            name: name.into(),
            mesh: box_mesh(V::default(), V(0.1, 0.1, 0.1)),
            mat: mat.into(),
            deform: None,
            parent_bone: None,
        };
        let scene = ScriptScene {
            parts: vec![
                part("beam", "formframe:timber"),
                part("cape", "cloth"),
                part("cliff", "formframe:rock"),
            ],
            materials: BTreeMap::from([
                mat("cloth", Some((GrainKind::Cloth, 0.7))),
                mat("formframe:rock", Some((GrainKind::Hammered, 0.5))),
                mat("formframe:timber", None),
            ]),
            pivot: None,
            landmarks: BTreeMap::new(),
        };
        let file = st(&png.to_string_lossy());
        let base = [
            ("tile_m", num(1)),
            ("plane", st("xy")),
            ("base_color", file.clone()),
        ];
        let cape = obj(base.clone());
        let mut cliff = obj(base);
        cliff["normal"] = file;
        let job = obj([
            ("photo_budget_mb", num(16)),
            ("surface_maps", obj([("cape", cape), ("cliff", cliff)])),
        ]);
        let out = path.to_string_lossy();
        let publish = |dry_run| {
            publish_script_with_pivots(
                &scene,
                Some(&*out),
                dry_run,
                false,
                None,
                &BTreeMap::new(),
                &job,
            )
            .unwrap()
        };
        let dry = publish(true);
        let rep = publish(false);
        let m = Model::load(&path).unwrap();
        for p in [&png, &path] {
            std::fs::remove_file(p).ok();
        }

        assert_eq!(
            rep["photo_materials"]["mode"],
            st("full"),
            "only timber is budgeted"
        );
        let mats = m.doc["materials"].items().unwrap();
        assert_eq!(mats.len(), 3);
        assert_eq!(rep["totals"]["materials"], num(3));
        assert_eq!(dry["totals"], rep["totals"]);

        let images = m.doc["images"].items().unwrap();
        let textures = m.doc["textures"].items().unwrap();
        let mat_of = |name: &str| {
            let mesh = m.meshes.iter().find(|x| m.names[x.node] == name).unwrap();
            &mats[mesh.material.unwrap()]
        };
        let grain = mat_of("cape")["normalTexture"].clone();
        assert_eq!(grain["scale"], J::Num(0.7));
        let src = textures[grain["index"].u().unwrap()]["source"].u().unwrap();
        assert_eq!(images[src]["name"], st("grain_cloth"));
        let cliff = mat_of("cliff");
        assert_eq!(
            cliff["normalTexture"], cliff["pbrMetallicRoughness"]["baseColorTexture"],
            "an explicit normal map wins over grain"
        );

        let used: BTreeSet<usize> = ["beam", "cape", "cliff"]
            .into_iter()
            .flat_map(|name| {
                let mat = mat_of(name);
                let pbr = &mat["pbrMetallicRoughness"];
                [
                    &pbr["baseColorTexture"],
                    &pbr["metallicRoughnessTexture"],
                    &mat["normalTexture"],
                    &mat["occlusionTexture"],
                ]
            })
            .filter(|t| **t != J::Null)
            .map(|t| textures[t["index"].u().unwrap()]["source"].u().unwrap())
            .collect();
        assert_eq!(
            used.len(),
            images.len(),
            "every embedded image is referenced"
        );
    }

    #[test]
    fn large_parts_report_the_gap_at_their_one_close_vertex() {
        let path = tmp("slivers");
        let mut s = spec(
            &path,
            vec![part("a", cube(), None), part("b", cube(), None)],
        );
        s.measure_contacts = vec![("a".into(), "b".into())];
        // 1500 vertices each; the tips (prime indices, 3 mm apart) are the only close approach.
        let r = realized(vec![
            ("a", slivers(1009, V(0., 0., 0.), V(6., 0., 0.)), false),
            ("b", slivers(1013, V(0., 0.003, 0.), V(-6., 1., 0.)), false),
        ]);
        let rep = publish_glb_and_report(&s, &plan(&s), &r).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(rep["contacts"].items().unwrap()[0]["gap_m"], J::Num(0.003));
    }
}
