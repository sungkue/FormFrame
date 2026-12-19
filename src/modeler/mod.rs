mod bark_uv;
mod board;
pub mod boolean;
mod branch_join;
pub mod build;
pub mod cache;
pub mod diagnostics;
mod generators;
pub mod grain;
mod grain_uv;
pub mod kits;
pub mod korean;
pub mod layout;
pub(crate) mod leaf_lod;
pub mod materials;
pub mod preview_render;
pub mod publish;
pub mod ref_guide;
mod rock;
pub mod script;
pub mod spec;
mod surfaces;
pub mod types;
pub mod units;

use crate::mesh_bvh::FlatBvh;
use crate::{J, R, V, fail_hint};
use build::{
    finish::finalize_part_mesh, mesh::build_analytic_shape, pattern::build_indexed_pattern, sdf,
};
use publish::RealizedPart;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use types::*;
use units::solve_rotation;

struct WaveState {
    /// Unshifted world-space mesh (before `plan.world_shift`), used by downstream `On` and `Pattern`.
    unshifted_mesh: Arc<RawMesh>,
    surface_index: OnceLock<SurfaceIndex>,
    /// Final GLB-space mesh (`unshifted_mesh` + `plan.world_shift`).
    final_mesh: Arc<RawMesh>,
    geom_hash: u64,
    from_cache: bool,
    sdf_field: Option<(Arc<sdf::SdfField>, f64)>,
}

struct SurfaceIndex {
    tris: Vec<[usize; 3]>,
    bvh: FlatBvh,
}

impl SurfaceIndex {
    fn new(mesh: &RawMesh) -> Self {
        let tris: Vec<_> = mesh.tris.iter().map(|t| t.map(|i| i as usize)).collect();
        let bvh = FlatBvh::build(&mesh.pos, &tris);
        Self { tris, bvh }
    }

    fn project(&self, mesh: &RawMesh, p: V) -> (V, V) {
        let (_, q, n) = self.bvh.nearest_surface(p, &mesh.pos, &self.tris);
        (q, n)
    }
}

impl WaveState {
    // A placement and a pattern may query the same unshifted surface concurrently.
    fn surface(&self) -> (&RawMesh, &SurfaceIndex) {
        let mesh = &self.unshifted_mesh;
        (
            mesh,
            self.surface_index.get_or_init(|| SurfaceIndex::new(mesh)),
        )
    }
}

fn shift_mesh(raw: &RawMesh, delta: V) -> RawMesh {
    if delta.0 == 0.0 && delta.1 == 0.0 && delta.2 == 0.0 {
        return raw.clone();
    }
    RawMesh {
        pos: raw.pos.iter().map(|&p| p + delta).collect(),
        nrm: raw.nrm.clone(),
        uv: raw.uv.clone(),
        tris: raw.tris.clone(),
    }
}

fn unshift_mesh(raw: &RawMesh, delta: V) -> RawMesh {
    shift_mesh(raw, -delta)
}

fn resolve_on_frame(
    part: &PartSpec,
    lp: &LayoutPart,
    spec: &Spec,
    plan: &LayoutPlan,
    done: &BTreeMap<String, WaveState>,
) -> R<PartFrame> {
    let PlacementSpec::On {
        surface,
        near,
        at,
        dir,
        own,
        sink,
        align_normal,
    } = &part.placement
    else {
        return Ok(lp.frame);
    };
    let Some(surf_state) = done.get(surface) else {
        return Ok(lp.frame);
    };
    if surf_state.unshifted_mesh.is_empty() {
        return Ok(lp.frame);
    }
    let (surf_mesh, index) = surf_state.surface();
    let query = if let Some(p) = at {
        *p
    } else if let Some(nref) = near {
        let (pw, _) = layout::lookup_world_anchor(
            nref,
            spec,
            plan.skeleton.as_ref(),
            &plan.parts,
            &format!("parts.{}.on.near", part.name),
        )?;
        pw - plan.world_shift
    } else {
        surf_mesh.aabb().map_or(V::default(), |b| {
            V(b.center().0, b.center().1, b.max.2 + 0.1)
        })
    };
    let probe = if let Some(d) = dir {
        let dv = d.resolve(V(0.0, 0.0, 1.0));
        query + dv * 0.25
    } else if near.as_ref().is_some_and(|n| {
        n.target == "head"
            && !n.anchor.contains(".L")
            && !n.anchor.contains(".R")
            && !matches!(n.anchor.as_str(), "left" | "right" | "back" | "top")
    }) {
        // Cranial ellipsoid is narrower in X than Z: bias probe +Z so centerline head `on` hits the face, not the ear!
        query + V(0.0, 0.0, 0.18)
    } else {
        query
    };
    let (pt, surf_n) = index.project(surf_mesh, probe);
    let n = if surf_n.len() > 1e-12 {
        surf_n.unit()
    } else {
        V(0.0, 0.0, 1.0)
    };
    let own_s = own.as_deref().or(part.pivot.as_deref()).unwrap_or("bottom");
    let own_pos = lp.local_anchors.get(own_s).map_or(V::default(), |x| x.0);
    let auto_align = (*align_normal && part.align.is_none()).then_some(AlignSpec {
        primary_own: Dir::Up,
        primary_to: Dir::Out,
        secondary: None,
        twist_deg: 0.0,
    });
    let rot = solve_rotation(part.align.as_ref().or(auto_align.as_ref()), part.rot_deg, n);
    let mut f = PartFrame {
        origin: V::default(),
        rot,
        scale: part.scale,
        out_normal: n,
    };
    f.origin = (pt - n * *sink) - f.transform_local(own_pos, part.mirror_x_applied);
    Ok(f)
}

fn find_base_sdf(
    of: &str,
    spec: &Spec,
    plan: &LayoutPlan,
    done: &BTreeMap<String, WaveState>,
) -> R<(Arc<sdf::SdfField>, f64)> {
    if let Some(st) = done.get(of)
        && let Some((f, off)) = &st.sdf_field
    {
        return Ok((f.clone(), *off));
    }
    // A cached mesh has no analytic field. Reconstruct the same filtered branch as on a miss.
    match &spec.parts.get(of).map(|p| &p.shape) {
        Some(ShapeSpec::Skin { radii, blend, .. }) => {
            let sk = plan.skeleton.as_ref().ok_or("skin requires skeleton")?;
            Ok((Arc::new(sdf::SdfField::from_skin(sk, radii, *blend)), 0.0))
        }
        Some(ShapeSpec::Shell {
            of: parent_of,
            from,
            to,
            offset,
            thickness,
            ..
        }) => {
            let (base_f, prev) = find_base_sdf(parent_of, spec, plan, done)?;
            Ok((
                Arc::new(base_f.filtered_for_shell(from, to)),
                prev + *offset + *thickness,
            ))
        }
        _ => fail_hint(
            format!("shell base part '{of}' is not a skin or shell part"),
            "Set shell.of to a part built with 'skin' or 'shell'.",
        ),
    }
}

fn realize_single_part(
    name: &str,
    spec: &Spec,
    plan: &LayoutPlan,
    done: &BTreeMap<String, WaveState>,
) -> R<(String, WaveState)> {
    let part = &spec.parts[name];
    let lp = &plan.parts[name];
    if matches!(part.shape, ShapeSpec::Socket) {
        let empty = Arc::new(RawMesh::default());
        return Ok((
            name.to_owned(),
            WaveState {
                unshifted_mesh: empty.clone(),
                surface_index: OnceLock::new(),
                final_mesh: empty,
                geom_hash: cache::part_cache_key(
                    &part.canonical_sig,
                    &lp.frame,
                    plan.world_shift,
                    &[],
                ),
                from_cache: false,
                sdf_field: None,
            },
        ));
    }

    let frame = resolve_on_frame(part, lp, spec, plan, done)?;
    let mut upstream_hashes: Vec<u64> = lp
        .deps
        .iter()
        .filter_map(|d| done.get(d).map(|s| s.geom_hash))
        .collect();
    // Skin and region geometry can change with pose even when the part frame stays put.
    if matches!(
        part.shape,
        ShapeSpec::Skin { .. } | ShapeSpec::Shell { .. } | ShapeSpec::Pattern { .. }
    ) && let Some(sk) = &plan.skeleton
    {
        for (name, j) in &sk.joints {
            upstream_hashes.push(crate::gpu::resident_cache::fingerprint(name.as_bytes()));
            upstream_hashes.extend(j.head.a().into_iter().chain(j.tail.a()).map(f64::to_bits));
            upstream_hashes.push(j.radius_hint.to_bits());
        }
    }
    let key = cache::part_cache_key(
        &part.canonical_sig,
        &frame,
        plan.world_shift,
        &upstream_hashes,
    );

    // Store original coordinates so downstream placements see exactly the same
    // vertices on hits, without a lossy shift and inverse shift.
    let mut sdf_field = None;
    let (cached, from_cache) = cache::get_or_build(key, || {
        build_unshifted(name, spec, plan, done, frame, &mut sdf_field)
    })?;
    let final_mesh = if plan.world_shift.len() > 0.0 {
        Arc::new(shift_mesh(&cached.mesh, plan.world_shift))
    } else {
        cached.mesh.clone()
    };
    Ok((
        name.to_owned(),
        WaveState {
            unshifted_mesh: cached.mesh.clone(),
            surface_index: OnceLock::new(),
            final_mesh,
            geom_hash: cached.geom_hash,
            from_cache,
            sdf_field,
        },
    ))
}

fn build_unshifted(
    name: &str,
    spec: &Spec,
    plan: &LayoutPlan,
    done: &BTreeMap<String, WaveState>,
    frame: PartFrame,
    sdf_info: &mut Option<(Arc<sdf::SdfField>, f64)>,
) -> R<RawMesh> {
    let part = &spec.parts[name];
    let lp = &plan.parts[name];
    let unshifted_raw = match &part.shape {
        ShapeSpec::Socket => RawMesh::default(),
        ShapeSpec::Skin {
            radii,
            blend,
            voxel,
            max_tris,
        } => {
            let sk = plan
                .skeleton
                .as_ref()
                .ok_or("internal error: skin without skeleton")?;
            let (raw, field) = sdf::build_skin(sk, radii, *blend, *voxel)?;
            let raw = match *max_tris {
                Some(mt) => sdf::simplify_raw_mesh(raw, mt),
                None => raw,
            };
            *sdf_info = Some((Arc::new(field), 0.0));
            finalize_part_mesh(
                raw,
                &part.finish,
                &lp.local_anchors,
                part.crease_deg,
                false,
                &PartFrame::default(),
                V::default(),
            )?
        }
        ShapeSpec::Shell {
            of,
            from,
            to,
            offset,
            thickness,
            flare,
            openings,
            voxel,
            max_tris,
        } => {
            let (base_f, prev_off) = find_base_sdf(of, spec, plan, done)?;
            let branch_f = Arc::new(base_f.filtered_for_shell(from, to));
            let y_from = layout::resolve_region_y(from, plan, &format!("parts.{name}.shell.from"))?;
            let y_to = layout::resolve_region_y(to, plan, &format!("parts.{name}.shell.to"))?;
            // For double-walled shells, adapt voxel size to `max_tris` instead of post-hoc QEM
            // (post-hoc QEM across thin inner/outer shell walls causes pockmarks!).
            let eff_voxel = match *max_tris {
                Some(mt) if mt > 0 => {
                    let h_span = (y_to - y_from).abs().max(0.1);
                    (h_span / (mt as f64 / 120.0).sqrt())
                        .max(*voxel)
                        .min((*thickness / 2.25).max(*voxel))
                }
                _ => *voxel,
            };
            let (raw, new_outer) = sdf::build_shell(
                &branch_f,
                prev_off,
                y_from,
                y_to,
                *offset,
                *thickness,
                *flare,
                openings,
                plan.skeleton.as_ref(),
                plan,
                eff_voxel,
            )?;
            *sdf_info = Some((branch_f, new_outer));
            finalize_part_mesh(
                raw,
                &part.finish,
                &lp.local_anchors,
                part.crease_deg,
                false,
                &PartFrame::default(),
                V::default(),
            )?
        }
        ShapeSpec::Pattern { mode, item } => {
            let item_raw = build_analytic_shape(item)?;
            let target_name = match mode {
                PatternMode::Rows { on, .. } | PatternMode::Grid { on, .. } => Some(on.as_str()),
                PatternMode::Along { on, .. } => on.as_deref(),
            };
            let target = target_name
                .and_then(|tn| done.get(tn))
                .map(WaveState::surface);
            let resolve_y = |b: &RegionBound| {
                layout::resolve_region_y(b, plan, &format!("parts.{name}.pattern"))
            };
            let resolve_anchor = |a: &AnchorRef| -> R<(V, V)> {
                let (pw, nw) = layout::lookup_world_anchor(
                    a,
                    spec,
                    plan.skeleton.as_ref(),
                    &plan.parts,
                    &format!("parts.{name}.pattern"),
                )?;
                Ok((pw - plan.world_shift, nw))
            };
            let pat_raw =
                build_indexed_pattern(mode, &item_raw, target, &resolve_y, &resolve_anchor)?;
            finalize_part_mesh(
                pat_raw,
                &part.finish,
                &lp.local_anchors,
                part.crease_deg,
                false,
                &PartFrame::default(),
                V::default(),
            )?
        }
        analytic => {
            let local_raw = build_analytic_shape(analytic)?;
            finalize_part_mesh(
                local_raw,
                &part.finish,
                &lp.local_anchors,
                part.crease_deg,
                part.mirror_x_applied,
                &frame,
                V::default(),
            )?
        }
    };

    Ok(unshifted_raw)
}

fn preview_path_from_job(job: &J) -> Option<&str> {
    job["preview"]
        .s()
        .ok()
        .or_else(|| job["render"].s().ok())
        .filter(|s| !s.trim().is_empty())
}

/// Compare existing inputs and not-yet-created outputs through the nearest existing ancestor.
fn path_key(p: &std::path::Path) -> R<std::path::PathBuf> {
    let absolute = std::path::absolute(p)?;
    // Canonicalizing a Windows named pipe connects to the sole script reader's endpoint.
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = absolute.components().next()
        && let std::path::Prefix::DeviceNS(name) | std::path::Prefix::Verbatim(name) = prefix.kind()
        && name.eq_ignore_ascii_case("pipe")
    {
        return Ok(absolute);
    }
    for base in absolute.ancestors() {
        if let Ok(mut key) = base.canonicalize() {
            for part in absolute.strip_prefix(base)?.components() {
                if part == std::path::Component::ParentDir {
                    key.pop();
                } else {
                    key.push(part);
                }
            }
            #[cfg(windows)]
            let key = std::path::PathBuf::from(key.to_string_lossy().to_lowercase());
            return Ok(key);
        }
    }
    Ok(absolute)
}

pub(crate) fn check_outputs(job: &J) -> R<()> {
    check_outputs_with_report(job, None)
}

fn check_outputs_with_report(job: &J, summary: Option<&str>) -> R<()> {
    let path = |k: &str| job[k].s().ok().map(std::path::Path::new);
    if path("preview").is_some() && path("render").is_some() {
        return crate::fail("make-model: render is an alias for preview; supply only one");
    }
    let reference = path("ref_depth").is_some() || path("ref_normal").is_some();
    if path("ref_diff").is_some() && !reference {
        return crate::fail("make-model: ref_diff requires ref_depth or ref_normal");
    }
    if reference && job["script"] == J::Null && job["script_file"] == J::Null {
        return crate::fail("make-model: ref_depth and ref_normal require script or script_file");
    }
    let mut paths = BTreeMap::new();
    for key in ["script_file", "ref_depth", "ref_normal"] {
        if let Some(p) = path(key) {
            paths.insert(path_key(p)?, key);
        }
    }
    if job["surface_maps"] != J::Null {
        if job["script"] == J::Null && job["script_file"] == J::Null && job["generators"] == J::Null
        {
            return crate::fail("surface_maps requires a modeling script");
        }
        for spec in job["surface_maps"].obj()?.values() {
            for key in ["base_color", "normal", "metallic_roughness"] {
                if spec[key] != J::Null {
                    paths.insert(path_key(std::path::Path::new(spec[key].s()?))?, key);
                }
            }
        }
    }
    for (key, p) in ["output", "preview", "render", "ref_diff", "shot"]
        .into_iter()
        .map(|key| (key, path(key)))
        .chain([("summary", summary.map(std::path::Path::new))])
    {
        let Some(p) = p else { continue };
        if p.file_name().is_none() || p.is_dir() {
            return crate::fail(&format!(
                "make-model.{key}: expected a file path: {}",
                p.display()
            ));
        }
        let target = path_key(p)?;
        for (other, field) in &paths {
            if target.starts_with(other) || other.starts_with(&target) {
                return crate::fail(&format!(
                    "make-model.{key}: output path conflicts with {field}: {}",
                    p.display()
                ));
            }
        }
        paths.insert(target, key);
        if job["overwrite"] != J::Bool(true) {
            crate::validate::new_output(job, p)?;
        }
    }
    Ok(())
}

fn script_anchor(scene: &script::ScriptScene, pivots: &BTreeMap<String, V>, raw: &str) -> R<V> {
    let anchor = spec::parse_anchor_ref(raw, "pivot")?;
    let bb = scene
        .parts
        .iter()
        .find(|p| p.name == anchor.target)
        .and_then(|p| p.mesh.aabb())
        .ok_or_else(|| format!("pivot: unknown part '{}'", anchor.target))?;
    if anchor.anchor == "origin" {
        return Ok(pivots
            .get(&anchor.target)
            .copied()
            .unwrap_or_else(|| bb.center()));
    }
    let anchors = layout::bbox_anchors(bb);
    if let Some(t) = anchor.anchor.strip_prefix('@')
        && let Ok(t) = t.parse::<f64>()
        && (0.0..=1.0).contains(&t)
    {
        return Ok(anchors["bottom"].0.lerp(anchors["top"].0, t));
    }
    anchors
        .get(&anchor.anchor)
        .map(|a| a.0)
        .ok_or_else(|| format!("pivot: unknown anchor '{raw}'").into())
}

fn execute_script_job(job: &J, surface: Option<&std::path::Path>, images_only: bool) -> R<J> {
    let dry_run = job["dry_run"] == J::Bool(true);
    let overwrite = job["overwrite"] == J::Bool(true);
    let out_opt = job["output"].s().ok().filter(|s| !s.trim().is_empty());
    if !dry_run && out_opt.is_none() {
        return fail_hint(
            "make-model: missing 'output' GLB path",
            "Provide \"output\": \"out/model.glb\" (or set \"dry_run\": true).",
        );
    }

    let mut pivots = BTreeMap::new();
    let mut scene = if job["generators"] != J::Null {
        generators::generate(job)?
    } else {
        let source = if let Ok(inline) = job["script"].s() {
            inline.to_owned()
        } else if let Ok(path) = job["script_file"].s() {
            std::fs::read_to_string(path)
                .map_err(|e| format!("make-model: failed to read script_file '{path}': {e}"))?
        } else {
            return fail_hint(
                "make-model: expected 'script' or 'script_file'",
                "Pass \"script_file\": \"work/model.mm\" or inline \"script\": \"...\".",
            );
        };
        script::eval_with_surface(&source, surface, &mut pivots)?
    };
    let measuring = surface.is_some()
        && dry_run
        && !scene.landmarks.is_empty()
        && preview_path_from_job(job).is_none();
    if !measuring && scene.parts.iter().all(|p| p.mesh.is_empty()) {
        return fail_hint(
            "make-model: script produced 0 non-empty parts",
            "Assign at least one variable (not starting with '_') to a mesh, e.g. `blade = box(0.05, 1.0, 0.01) | mat(\"steel\")`.",
        );
    }

    // Apply pivot shift if requested by `set_pivot(...)` or `job["pivot"]`.
    let pivot_shift = if let Some(pv) = scene.pivot {
        -pv
    } else if job["pivot"].s().ok() == Some("ground") {
        let total = scene
            .parts
            .iter()
            .filter_map(|p| p.mesh.aabb())
            .reduce(Aabb::union);
        total.map_or(V::default(), |b| -V(b.center().0, b.min.1, b.center().2))
    } else if let Ok(anchor) = job["pivot"].s() {
        -script_anchor(&scene, &pivots, anchor)?
    } else if let Ok(arr3) = job["pivot"].numbers::<3>() {
        -V(arr3[0], arr3[1], arr3[2])
    } else {
        V::default()
    };
    if pivot_shift.len() > 1e-12 {
        for part in &mut scene.parts {
            for p in &mut part.mesh.pos {
                *p = *p + pivot_shift;
            }
        }
        for lm in scene.landmarks.values_mut() {
            *lm = *lm + pivot_shift;
        }
        for pivot in pivots.values_mut() {
            *pivot = *pivot + pivot_shift;
        }
    }

    if job["generators"] == J::Null {
        for p in &mut scene.parts {
            if let Some(m) = scene.materials.get(&p.mat) {
                surfaces::place(&mut p.mesh, m, 1., 0);
            }
        }
    }
    // Before any image or GLB is written, so a refused request can be sent again unchanged.
    if !images_only && wear_strength(job)?.is_some() {
        check_wear_uvs(&scene, job)?;
    }

    let write_images = !dry_run || images_only;
    let prev_path = preview_path_from_job(job).filter(|_| write_images);
    let ref_d = job["ref_depth"].s().ok().filter(|s| !s.trim().is_empty());
    let ref_n = job["ref_normal"].s().ok().filter(|s| !s.trim().is_empty());
    let ref_diff_out = job["ref_diff"]
        .s()
        .ok()
        .filter(|s| write_images && !s.trim().is_empty());
    let mut ref_comparison: Option<J> = None;
    if prev_path.is_some() || ref_d.is_some() || ref_n.is_some() {
        let psize = job["preview_size"].opt_f(768.0)?.round() as usize;
        let items: Vec<preview_render::PreviewMesh<'_>> = scene
            .parts
            .iter()
            .filter(|p| !p.mesh.is_empty())
            .map(|p| {
                let (srgb, metallic, roughness) = scene
                    .materials
                    .get(&p.mat)
                    .map_or(([0.55, 0.55, 0.56], 0.05, 0.55), |m| {
                        (m.srgb, m.metallic, m.roughness)
                    });
                preview_render::PreviewMesh {
                    name: &p.name,
                    mesh: &p.mesh,
                    srgb,
                    metallic,
                    roughness,
                }
            })
            .collect();
        if ref_d.is_some() || ref_n.is_some() {
            ref_comparison = Some(ref_guide::compare_model_to_ref_opts(
                &items,
                ref_d.map(std::path::Path::new),
                ref_n.map(std::path::Path::new),
                ref_diff_out.map(std::path::Path::new),
                overwrite,
            )?);
        }
        if let Some(pp) = prev_path {
            preview_render::render_quad_preview_opts(
                &items,
                std::path::Path::new(pp),
                psize,
                overwrite,
            )?;
        }
    }

    let mut rep = publish::publish_script_with_pivots(
        &scene, out_opt, dry_run, overwrite, prev_path, &pivots, job,
    )?;
    if let Some(rc) = ref_comparison {
        rep["ref_comparison"] = rc;
    }
    if !dry_run && let Some(out_path) = out_opt {
        apply_optional_wear_and_shot(job, out_path, overwrite, &mut rep)?;
    }
    attach_script_affordances(&scene, &mut rep);
    Ok(rep)
}

fn wear_strength(job: &J) -> R<Option<f64>> {
    Ok(match &job["edge_wear"] {
        J::Num(w) if *w > 0.0 => Some(w.clamp(0.0, 1.0)),
        J::Obj(_) => Some(job["edge_wear"]["strength"].opt_f(0.6)?.clamp(0.0, 1.0)),
        _ => match &job["wear"] {
            J::Num(w) if *w > 0.0 => Some(w.clamp(0.0, 1.0)),
            _ => None,
        },
    })
}

/// Edge wear bakes every part into one 0..1 atlas. Repeating textures, and physical-role UVs that
/// the atlas would clamp, cannot share it.
fn check_wear_uvs(scene: &script::ScriptScene, job: &J) -> R<()> {
    const HINT: &str = "Remove edge_wear/wear, or remove surface_maps, generators and mat(role=...) from the worn model.";
    if job["surface_maps"].obj().is_ok_and(|m| !m.is_empty()) {
        return fail_hint(
            "make-model: edge_wear cannot be combined with surface_maps",
            HINT,
        );
    }
    let parts = || scene.parts.iter().filter(|p| !p.mesh.is_empty());
    let mut indices: BTreeMap<&str, usize> = BTreeMap::new();
    for p in parts().filter(|p| scene.materials.contains_key(&p.mat)) {
        let next = indices.len();
        indices.entry(&p.mat).or_insert(next);
    }
    // write=false: only resolves which materials tile under photo_materials and its budget.
    let (tiled, photo) =
        surfaces::attach(&mut J::Null, &mut Vec::new(), scene, &indices, job, false)?;
    let fallback = photo["fallback_roles"].list()?;
    for p in parts() {
        let Some(&idx) = indices.get(p.mat.as_str()) else {
            continue;
        };
        let role = scene.materials[&p.mat].look.strip_prefix("formframe:");
        let clamped = fallback.iter().any(|r| r.s().ok() == role)
            && p.mesh
                .uv
                .iter()
                .flatten()
                .any(|x| !(-1e-3..=1.001).contains(x));
        if tiled[idx] || clamped {
            return fail_hint(
                format!(
                    "make-model: edge_wear cannot bake part '{}': material role '{}' uses repeating UVs",
                    p.name,
                    role.unwrap_or_default()
                ),
                HINT,
            );
        }
    }
    Ok(())
}

/// `shot_camera` meets the same schema and rules as a shot's own camera, before the model is built.
pub(crate) fn check_shot_camera(job: &J) -> R<()> {
    // a batch `@step` value is checked when the step runs
    if job["shot_camera"] == J::Null || !crate::batch::dependencies(&job["shot_camera"]).is_empty()
    {
        return Ok(());
    }
    // Placeholder paths: the request check reads names, not files.
    crate::validate::request(&crate::obj([
        ("op", crate::st("shot")),
        ("model", crate::st("model.glb")),
        ("output", crate::st("shot.png")),
        ("frame", J::Num(0.0)),
        ("camera", job["shot_camera"].clone()),
    ]))
    .map_err(|e| {
        e.to_string()
            .replace("shot.camera", "make-model.shot_camera")
            .into()
    })
}

fn apply_optional_wear_and_shot(job: &J, out_path: &str, overwrite: bool, rep: &mut J) -> R<()> {
    let loader = |p: &std::path::Path| -> R<Arc<crate::model::Model>> {
        Ok(Arc::new(crate::model::Model::load(p)?))
    };

    if let Some(strength) = wear_strength(job)? {
        let out_p = std::path::Path::new(out_path);
        let pid = std::process::id();
        let fname = out_p
            .file_name()
            .ok_or("invalid output path")?
            .to_string_lossy();
        let raw_tmp = out_p.with_file_name(format!(".{fname}.{pid}.unbaked.glb"));
        let baked_tmp = out_p.with_file_name(format!(".{fname}.{pid}.baked.glb"));
        let _ = std::fs::remove_file(&raw_tmp);
        let _ = std::fs::remove_file(&baked_tmp);
        std::fs::copy(out_p, &raw_tmp)?;
        let wear_size = job["wear_size"].opt_f(512.0)?.round().max(128.0);
        let ew_obj = if matches!(job["edge_wear"], J::Obj(_)) {
            job["edge_wear"].clone()
        } else {
            crate::obj([("strength", J::Num(strength))])
        };
        let bake_job = crate::obj([
            ("op", crate::st("bake-maps")),
            ("high", crate::st(&raw_tmp.to_string_lossy())),
            ("low", crate::st(&raw_tmp.to_string_lossy())),
            ("output", crate::st(&baked_tmp.to_string_lossy())),
            ("size", J::Num(wear_size)),
            // No AO map: the shot's own SSAO already shades contact, and a baked full-range AO
            // would darken whole parts (legs under a coat, studs sunk into it), which is not wear.
            (
                "maps",
                crate::arr([crate::st("base_color"), crate::st("normal")]),
            ),
            ("edge_wear", ew_obj),
        ]);
        let bake_res = crate::bake::execute(&bake_job, loader);
        let _ = std::fs::remove_file(&raw_tmp);
        bake_res?;
        crate::system::publish_replace(&baked_tmp, out_p)?;
        rep["edge_wear_baked"] = J::Num(strength);
    }

    if let Ok(shot_str) = job["shot"].s()
        && !shot_str.trim().is_empty()
    {
        let shot_p = std::path::Path::new(shot_str);
        if let Some(parent) = shot_p.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let preset = job["shot_preset"].s().unwrap_or("studio_pbr");
        let w = job["shot_width"].opt_f(896.0)?.round();
        let h = job["shot_height"].opt_f(1024.0)?.round();
        let pid = std::process::id();
        let sname = shot_p
            .file_name()
            .ok_or("invalid shot path")?
            .to_string_lossy();
        let target_shot = if overwrite && shot_p.exists() {
            let tmp = shot_p.with_file_name(format!(".{sname}.{pid}.shot_stage.png"));
            let _ = std::fs::remove_file(&tmp);
            Some(tmp)
        } else {
            None
        };
        let actual_out = target_shot
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| shot_str.to_owned());
        let mut shot_job = crate::obj([
            ("op", crate::st("shot")),
            ("model", crate::st(out_path)),
            ("output", crate::st(&actual_out)),
            ("frame", J::Num(0.0)),
            ("width", J::Num(w)),
            ("height", J::Num(h)),
            ("look_preset", crate::st(preset)),
            ("quality", crate::st("high")),
        ]);
        if job["shot_camera"] != J::Null {
            shot_job["camera"] = job["shot_camera"].clone();
        }
        let sres = crate::shot::execute(&shot_job, loader);
        if let Some(tmp) = target_shot {
            if sres.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            sres?;
            crate::system::publish_replace(&tmp, shot_p)?;
        } else {
            sres?;
        }
        rep["shot"] = crate::st(shot_str);
    }
    Ok(())
}

pub fn execute(job: &J) -> R<J> {
    // Batch dry runs check their own receipts and may legitimately name cached outputs.
    if job["dry_run"] != J::Bool(true) {
        check_outputs(job)?;
    }
    if job["script"] != J::Null || job["script_file"] != J::Null || job["generators"] != J::Null {
        return execute_script_job(job, None, false);
    }
    let sp = spec::parse_spec(job)?;
    let plan = layout::compute_layout(&sp)?;
    if sp.dry_run {
        return Ok(layout::preview_json(&sp, &plan));
    }

    let mut done: BTreeMap<String, WaveState> = BTreeMap::new();
    for wave in &plan.waves {
        let wave_results = if wave.len() <= 1 {
            let mut single = Vec::with_capacity(wave.len());
            for name in wave {
                single.push(realize_single_part(name, &sp, &plan, &done)?);
            }
            single
        } else {
            crate::parallel::collect(wave.len(), 8 << 20, |idx| {
                realize_single_part(&wave[idx], &sp, &plan, &done)
            })?
        };
        for (name, state) in wave_results {
            done.insert(name, state);
        }
    }

    let realized: Vec<RealizedPart> = sp
        .parts
        .keys()
        .filter_map(|name| {
            done.get(name).map(|st| RealizedPart {
                name: name.clone(),
                mesh: st.final_mesh.clone(),
                from_cache: st.from_cache,
            })
        })
        .collect();
    drop(done);

    let overwrite = job["overwrite"] == J::Bool(true);
    if let Some(pp) = preview_path_from_job(job) {
        let psize = job["preview_size"].opt_f(768.0)?.round() as usize;
        let items: Vec<preview_render::PreviewMesh<'_>> = realized
            .iter()
            .filter(|r| !r.mesh.is_empty())
            .map(|r| {
                let mat_opt = sp
                    .parts
                    .get(&r.name)
                    .and_then(|ps| ps.mat.as_deref())
                    .and_then(|mn| sp.materials.get(mn));
                let (srgb, metallic, roughness) = mat_opt
                    .map_or(([0.55, 0.55, 0.56], 0.05, 0.55), |m| {
                        (m.srgb, m.metallic, m.roughness)
                    });
                preview_render::PreviewMesh {
                    name: &r.name,
                    mesh: &r.mesh,
                    srgb,
                    metallic,
                    roughness,
                }
            })
            .collect();
        preview_render::render_quad_preview_opts(
            &items,
            std::path::Path::new(pp),
            psize,
            overwrite,
        )?;
    }

    let mut rep = publish::publish_glb_and_report_opts(&sp, &plan, &realized, overwrite)?;
    if let Some(pp) = preview_path_from_job(job) {
        rep["preview"] = crate::st(pp);
    }
    apply_optional_wear_and_shot(job, &sp.output, overwrite, &mut rep)?;
    attach_spec_affordances(job, &sp, &mut rep);
    Ok(rep)
}

fn has_non_empty_alert(alerts: &J) -> bool {
    let Ok(map) = alerts.obj() else { return false };
    ["open_edge_parts", "non_manifold_parts", "completely_buried"]
        .iter()
        .any(|&k| match map.get(k) {
            Some(J::Obj(o)) => !o.is_empty(),
            Some(J::Arr(a)) => !a.is_empty(),
            _ => false,
        })
}

fn has_diagnostic_alert(diag: &J) -> bool {
    if diag["completely_buried"]
        .list()
        .is_ok_and(|a| !a.is_empty())
    {
        return true;
    }
    diag["mesh_facts"].obj().is_ok_and(|facts| {
        facts.values().any(|f| {
            matches!(f["open_edges"], J::Num(n) if n > 0.0)
                || matches!(f["non_manifold_edges"], J::Num(n) if n > 0.0)
        })
    })
}

fn is_transparent_hint(name: &str, look: &str, alpha: f64) -> bool {
    if alpha < 0.999 {
        return true;
    }
    let has_word = |s: &str| {
        let l = s.to_ascii_lowercase();
        ["glass", "crystal", "transparent", "translucent", "water"]
            .iter()
            .any(|kw| l.contains(kw))
    };
    has_word(name) || has_word(look)
}

fn push_modeler_affordances(
    has_alerts: bool,
    has_weapon: bool,
    has_cloth: bool,
    is_static_photoreal: bool,
    rep: &mut J,
) {
    let mut cands = Vec::with_capacity(7);
    if has_alerts {
        cands.push("mesh-qa");
        cands.push("mesh-polish");
    }
    if has_weapon {
        cands.push("shot.vfx_trails");
        cands.push("trigger:on_hitstop");
    }
    if has_cloth {
        cands.push("shot.cloth_sway");
        cands.push("clip-edit.bake_physics");
    }
    if is_static_photoreal {
        cands.push("shot --photoreal on");
    }
    if let Some(aff) = crate::spec::capability::pack_affordances(&cands) {
        rep["affordances"] = aff;
    }
}

fn is_unrigged(rep: &J) -> bool {
    rep["rig"] == J::Null || rep["rig"].obj().is_ok_and(|o| o.is_empty())
}

fn attach_spec_affordances(job: &J, sp: &types::Spec, rep: &mut J) {
    let has_alerts =
        has_non_empty_alert(&rep["alerts"]) || has_diagnostic_alert(&rep["diagnostics"]);
    let has_weapon = sp.parts.keys().any(|k| crate::inspect::is_weapon_name(k));
    let mut has_cloth = false;
    let mut has_transparent = false;
    for (name, part) in &sp.parts {
        has_cloth |=
            crate::inspect::is_cloth_name(name) || part.deform == Some(types::DeformTag::Cloth);
        if let Some(mn) = part.mat.as_deref() {
            has_cloth |= crate::inspect::is_cloth_name(mn);
            if let Some(m) = sp.materials.get(mn) {
                let explicit_look = job["materials"][mn]["look"] != J::Null;
                has_cloth |= explicit_look && crate::inspect::is_cloth_name(&m.look);
                has_transparent |= is_transparent_hint(mn, &m.look, m.linear_rgba[3]);
            }
        }
    }
    let is_static_photoreal = is_unrigged(rep) && !has_transparent;
    push_modeler_affordances(has_alerts, has_weapon, has_cloth, is_static_photoreal, rep);
}

fn attach_script_affordances(scene: &script::ScriptScene, rep: &mut J) {
    let has_alerts = has_non_empty_alert(&rep["alerts"]);
    let mut has_weapon = false;
    let mut has_cloth = false;
    let mut has_transparent = false;
    for part in &scene.parts {
        has_weapon |= crate::inspect::is_weapon_name(&part.name);
        has_cloth |=
            crate::inspect::is_cloth_name(&part.name) || crate::inspect::is_cloth_name(&part.mat);
        if let Some(m) = scene.materials.get(&part.mat) {
            has_cloth |=
                crate::inspect::is_cloth_name(&m.name) || crate::inspect::is_cloth_name(&m.look);
            has_transparent |= is_transparent_hint(&m.name, &m.look, m.linear_rgba[3]);
        }
    }
    let is_static_photoreal = is_unrigged(rep) && !has_transparent;
    push_modeler_affordances(has_alerts, has_weapon, has_cloth, is_static_photoreal, rep);
}

/// The open-edge alert already lists every affected part and count. Keep that
/// information once, without duplicating each part's bbox and material. Retain
/// detailed rows for other diagnostics and unrealized non-socket parts.
pub(crate) fn summarize_parts(report: &mut J) {
    let mut keep = std::collections::BTreeSet::new();
    let mut names = |j: &J| match j {
        J::Arr(a) => keep.extend(a.iter().filter_map(|n| n.s().ok().map(str::to_owned))),
        J::Obj(o) => keep.extend(o.keys().cloned()),
        _ => {}
    };
    for k in [
        "non_manifold_parts",
        "completely_buried",
        "edge_checks_over_budget",
    ] {
        names(&report["alerts"][k]);
    }
    for k in ["completely_buried", "front_hidden"] {
        names(&report["diagnostics"][k]);
    }
    if let J::Obj(facts) = &report["diagnostics"]["mesh_facts"] {
        for (name, f) in facts {
            let bad = |k: &str| matches!(f[k], J::Num(n) if n > 0.0);
            if bad("open_edges") || bad("non_manifold_edges") {
                keep.insert(name.clone());
            }
        }
    }
    let J::Obj(root) = report else { return };
    let Some(J::Obj(parts)) = root.get_mut("parts") else {
        return;
    };
    let before = parts.len();
    parts
        .retain(|name, p| keep.contains(name) || (p["tris"] == J::Num(0.0) && p["pos"] == J::Null));
    let (left, omitted) = (parts.len(), before - parts.len());
    if left == 0 {
        root.remove("parts");
    }
    if omitted > 0 {
        root.insert("parts_omitted".to_owned(), J::Num(omitted as f64));
    }
}

#[test]
fn summary_retains_open_edge_counts_without_repeating_bounds() {
    let mut report = crate::json::parse(br#"{"parts":{"leaf":{"tris":12},"broken":{"tris":7}},"alerts":{"open_edge_parts":{"leaf":4},"non_manifold_parts":{"broken":1}}}"#).unwrap();
    let alerts = report["alerts"].clone();
    summarize_parts(&mut report);
    assert_eq!(report["alerts"], alerts);
    assert_eq!(report["parts_omitted"], J::Num(1.));
    assert_eq!(report["parts"]["leaf"], J::Null);
    assert_eq!(report["parts"]["broken"]["tris"], J::Num(7.));
}

/// Compact signatures for the .mm builtins. A heading groups aliases or related calls.
fn script_spec() -> String {
    let materials = materials::VOCAB.map(|v| v.0).join(", ");
    r#"FormFrame .mm API. Use make-model help NAME for one topic. Brackets mark optional arguments.
## eval | cli | run
formframe make-model eval FILE.mm [-o OUT.glb] [--preview P.png] [--size N] [--shot JOB.json] [--preset NAME] [--surface BASE.glb] [--wear N] [--wear-size N] [--dry-run] [--overwrite]
No replacement by default. Without -o, only requested images may be written.
## guide | ref
formframe make-model guide [--depth D.png] [--normal N.png] [-H METRES] [--ground-y Y] --json
eval accepts --ref-depth D.png, --ref-normal N.png and --ref-diff DIFF.png. A diff needs a reference.
## coords | units | language
Metres, +Y up, +Z front. Indented def/return, for/in, if/else. A | f(x) passes A first.
base = box(.2,.1,.3) | move(0,.05,0) | mat("steel")
## export | part | hide | del
Global meshes export unless prefixed _. export(name,mesh) = part(name,mesh). hide(name,...) = del(name,...).
## bounds
mesh.xmin/xmax, ymin/ymax, zmin/zmax, width, height, depth, center, size, top, bottom, front, back, left, right.
## range | zip | enumerate | len
range(end), range(start,end,step=1), enumerate(items,start=0), zip(a,b,...), len(items)
## sin | cos | tan | asin | acos | atan2 | rad | deg | pi | tau
Trig in radians. atan2(y,x), rad(degrees), deg(radians), pi, tau.
## sqrt | abs | floor | ceil | round | int | float | min | max | clamp | lerp
Unary scalar functions, min(a,b,...), max(a,b,...), clamp(x,lo,hi), lerp(a,b,t)
## circ | circle | ellipse | ngon
circ(r,segs=24), ellipse(rx,rz,segs=24), ngon(r,sides=6)
## rect2d | square | diamond2d
rect2d(w,d,bevel=0), rect2d(w,w) for a square, diamond2d(w,d,fuller=0[,fuller_w])
## pleated2d | pleated_circ | poly2d
pleated2d(r,folds=12,depth=.008[,segs,rz]), poly2d([(x,z),...])
## box
box(w,h,d,bevel=0,segs=3) or box(size=(w,h,d)); bevel="micro" = JSON micro_bevel
## sphere
sphere(r,scale=(1,1,1),segs=24,rings=16)
## cyl | cone
cyl(r,h[,r_top,segs,axis]), cone(r_bottom,h) or cone(r_bottom,r_top,h,segs=24,axis="y")
## capsule | capsule_chain
capsule(a,b,ra[,rb,segs]), capsule_chain([(x,y,z,r),...],segs=20,smooth=5)
## torus
torus(r,tube,arc_deg=360,segs=32,tube_segs=12,axis="y"). Y sectors accept facing, start_deg or center_deg.
## ring | pipe
ring(r_outer,r_inner,h,segs=32,axis="y")
## tube
tube(points,r[,r_end,segs,smooth,cap]). points = [(x,y,z),...].
## tube_on
tube_on(target,points,r[,r_end,sink,segs,smooth,cap]). Default sink=.35.
## surface_hit | --surface
surface_hit(origin,dir) returns (point,normal) on --surface BASE.glb. Nonzero dir required. Miss raises an error.
## revolve | lathe
revolve([(r,y),...],segs=36,angle_deg=360,axis="y",scale=(1,1,1))
## patch
patch(rows,wrap=False). rows is a rectangular grid of (x,y,z) points.
## loft
loft([(y,section),...],closed_caps=True,axis="y")
## sweep
sweep(section,path,scale_end=1,twist_deg=0,smooth=4,closed_caps=True)
## extrude | extrude2d
extrude(polygon,depth,axis="z") or extrude(polygon,from_v,to_v,axis="z")
## move | translate | at | rot | rot_x | rot_y | rot_z | scale
move(mesh,x,y,z), rot(mesh,rx,ry,rz), rot_x/y/z(mesh,deg), scale(mesh,sx[,sy,sz]). Rotations in degrees.
## aim
aim(mesh,source_vector,target_vector)
## snap_to | on_surface
snap_to(mesh,target[,dir,sink,align_normal]). Default sink=.002 m, align_normal=False.
## align_ymin | align_ymax | align_z0 | on_top_of | below | center_xz
align_ymin(mesh,y), align_ymax(mesh,y), align_z0(mesh,z=0), on_top_of(mesh,target,gap=0), below(mesh,target,gap=0), center_xz(mesh)
## mirror_x | mirror_z | flip_x
mirror_x(mesh,keep=True), mirror_z(mesh,keep=True), flip_x(mesh)
## radial | linear_array | grid_array
radial(mesh,n,r,arc_deg=360,start_deg=0), linear_array(mesh,n,dx,dy,dz), grid_array(mesh,nx,nz,dx,dz,centered=True)
## project_rows
project_rows(mesh,on[,y_from,y_to,rows,spacing,count,sink,stagger,angle_range])
## project_along
project_along(mesh,curve[,on,count,spacing,sink])
## add | cut | intersect | union_all | merge
add(a,b), cut(a,b), intersect(a,b) are boolean operations. merge([a,b,...]) and union_all([a,b,...]) concatenate geometry.
## blend | smooth_union
blend(mesh,other,r=.025[,voxel])
## slice
slice(mesh,normal,point,cap=True)
## groove_ring | groove_line
groove_ring(mesh,y,width,depth,profile="v",axis="y"), groove_line(mesh,p0,p1,width,depth,profile="v")
## normals | smooth
normals(mesh,crease_deg=52), smooth(mesh,crease_deg=179.5)
## equalize_uv_density | TEXEL_DENSITY_CV
equalize_uv_density() requests cross-part UV density scaling.
## mat | color
mat(mesh,name[,color,metallic,roughness,double_sided,grain,grain_scale]), color(mesh,color[,metallic,roughness,double_sided])
Materials: {materials}
## tag
tag(mesh,deform,parent_bone). deform accepts "cloth", "skin", "rigid" or None.
## set_pivot
set_pivot((x,y,z)) sets the scene pivot. set_pivot(mesh,(x,y,z)) returns a mesh.
## humanoid_landmarks | set_landmark | set_landmarks
humanoid_landmarks(H=1.75,ground_y=0), set_landmark(name,pos), set_landmarks({name:pos,...})
"#
    .replace("{materials}", &materials)
}
const MODEL_FIELDS: &str = "
## brief
Inputs: model.mm. Units: metres. Axes: +Y up, +Z front.
## form
formframe make-model eval model.mm -o model.glb --no-overwrite
## evidence
mesh-qa: passed, gate.failed_checks, topology.part_issues, surface_flow.normal_seams, uv_qa.
## accept
Verdict and unavailable checks: result.passed, result.gate.not_applicable.
## repair
No edits applied by QA. A new request supplies any changed geometry and output path.";
pub(crate) const WORKFLOW_CMD: &str = "formframe make-model help workflow --json";

/// Sections of the reference whose `## a | b` header names `topic`, or the list of names when none does.
fn help_text(topic: &str) -> String {
    if topic == "workflow" {
        return r#"{"start":"brief","help":"formframe make-model help <step>","steps":{
            "brief":{"next":"form"},
            "form":{"run":"formframe make-model eval model.mm -o model.glb --no-overwrite","next":"evidence"},
            "evidence":{"run":"formframe submit --standalone --json -","jobs":{"mesh":{"op":"mesh-qa","model":"model.glb","stage":4}},"next":"accept"},
            "accept":{"if_failed":"repair"},
            "repair":{"next":"form","automatic":false}
        }}"#.to_owned();
    }
    let spec = script_spec();
    let sections = [spec.as_str(), MODEL_FIELDS]
        .into_iter()
        .flat_map(|doc| doc.split("\n## ").skip(1));
    let hits: Vec<&str> = sections
        .clone()
        .filter(|s| {
            s.lines()
                .next()
                .is_some_and(|h| h.split('|').any(|n| n.trim() == topic))
        })
        .collect();
    if hits.is_empty() {
        let names: Vec<&str> = sections.filter_map(|s| s.lines().next()).collect();
        let prefix = if topic.is_empty() {
            String::new()
        } else {
            format!("no help for `{topic}`. ")
        };
        return format!(
            "{prefix}{WORKFLOW_CMD}\nTopics:\n  {}\n",
            names.join("\n  ")
        );
    }
    hits.iter()
        .map(|s| format!("## {}\n", s.trim_end()))
        .collect()
}

pub fn cli(args: &[String]) -> R<()> {
    match args.first().map(String::as_str) {
        Some("help") => {
            print!("{}", help_text(args.get(1).map_or("", String::as_str)));
            Ok(())
        }
        Some("spec") => {
            print!("{}", script_spec());
            Ok(())
        }
        Some("guide") => {
            let mut ref_depth: Option<String> = None;
            let mut ref_normal: Option<String> = None;
            let mut height: f64 = 1.75;
            let mut ground_y: f64 = 0.0;
            let mut flags = args[1..].iter();
            while let Some(flag) = flags.next() {
                let mut value = || crate::cli::option_value(flag, flags.next());
                match flag.as_str() {
                    "--depth" | "--ref-depth" => {
                        ref_depth = Some(value()?.clone());
                    }
                    "--normal" | "--ref-normal" => {
                        ref_normal = Some(value()?.clone());
                    }
                    "-H" | "--height" => {
                        height = value()?
                            .parse::<f64>()
                            .map_err(|_| "--height must be a number in meters")?;
                    }
                    "--ground-y" => {
                        ground_y = value()?
                            .parse::<f64>()
                            .map_err(|_| "--ground-y must be a number in meters")?;
                    }
                    "--json" | "--standalone" | "--auto-start" => {}
                    "--pipe" | "--renderer" => {
                        value()?;
                    }
                    other => {
                        return fail_hint(
                            format!("make-model guide: unknown flag '{other}'"),
                            "Usage: formframe make-model guide --ref-depth <d.png> --ref-normal <n.png> [--height 1.75] [--ground-y 0.0]",
                        );
                    }
                }
            }
            let rep = ref_guide::extract_ref_guide(
                ref_depth.as_deref().map(std::path::Path::new),
                ref_normal.as_deref().map(std::path::Path::new),
                height,
                ground_y,
            )?;
            println!("{}", rep.dump());
            Ok(())
        }
        Some("eval") => {
            let mut file: Option<String> = None;
            let mut surface = None;
            let mut out: Option<String> = None;
            let mut preview: Option<String> = None;
            let mut shot: Option<String> = None;
            let mut preset: Option<String> = None;
            let mut wear: Option<f64> = None;
            let mut wear_size: Option<f64> = None;
            let mut ref_depth: Option<String> = None;
            let mut ref_normal: Option<String> = None;
            let mut ref_diff: Option<String> = None;
            let mut size: f64 = 768.0;
            let mut dry_run = false;
            let mut overwrite = false;
            let mut summary: Option<String> = None;
            let mut flags = args[1..].iter();
            while let Some(flag) = flags.next() {
                let mut value = || crate::cli::option_value(flag, flags.next());
                match flag.as_str() {
                    "-o" | "--out" | "--output" => {
                        out = Some(value()?.clone());
                    }
                    "--summary" => {
                        if summary.is_some() {
                            return crate::fail("make-model eval: --summary given more than once");
                        }
                        summary = Some(value()?.clone());
                    }
                    "--surface" => {
                        surface = Some(std::path::Path::new(value()?));
                    }
                    "--preview" | "--render" => {
                        preview = Some(value()?.clone());
                    }
                    "--shot" => {
                        shot = Some(value()?.clone());
                    }
                    "--preset" | "--shot-preset" => {
                        preset = Some(value()?.clone());
                    }
                    "--wear" | "--edge-wear" => {
                        wear = Some(
                            value()?
                                .parse::<f64>()
                                .map_err(|_| "--wear must be a number in 0..1")?,
                        );
                    }
                    "--wear-size" => {
                        wear_size = Some(
                            value()?
                                .parse::<f64>()
                                .map_err(|_| "--wear-size must be a number")?,
                        );
                    }
                    "--ref-depth" => {
                        ref_depth = Some(value()?.clone());
                    }
                    "--ref-normal" => {
                        ref_normal = Some(value()?.clone());
                    }
                    "--ref-diff" => {
                        ref_diff = Some(value()?.clone());
                    }
                    "--size" | "--preview-size" => {
                        size = value()?
                            .parse::<f64>()
                            .map_err(|_| "--size must be a number")?;
                    }
                    "--dry-run" => dry_run = true,
                    "--no-overwrite" => overwrite = false,
                    "--overwrite" => overwrite = true,
                    "--scene" | "--strict" | "--json" | "--standalone" | "--auto-start" => {}
                    "--pipe" | "--view" | "--renderer" => {
                        value()?;
                    }
                    "-h" | "--help" => {
                        print!("{}", script_spec());
                        return Ok(());
                    }
                    s if !s.starts_with('-') && file.is_none() => {
                        file = Some(s.to_owned());
                    }
                    other => {
                        return fail_hint(
                            format!("make-model eval: unknown flag '{other}'"),
                            "Usage: formframe make-model eval <script.mm> -o <out.glb> [--preview <quad.png>] [--wear 0.6] [--shot <hero.png>]",
                        );
                    }
                }
            }
            let script_file = file.ok_or("make-model eval: missing <script.mm> file path")?;
            let images_only =
                !dry_run && out.is_none() && (preview.is_some() || ref_diff.is_some());
            let mut job = crate::obj([
                ("op", crate::st("make-model")),
                ("script_file", crate::st(&script_file)),
                ("dry_run", J::Bool(dry_run)),
                ("overwrite", J::Bool(overwrite)),
                ("preview_size", J::Num(size)),
            ]);
            if let Some(o) = &out {
                job["output"] = crate::st(o);
            } else {
                job["dry_run"] = J::Bool(true);
            }
            if let Some(p) = &preview {
                job["preview"] = crate::st(p);
            }
            if let Some(s) = &shot {
                job["shot"] = crate::st(s);
            }
            if let Some(pr) = &preset {
                job["shot_preset"] = crate::st(pr);
            }
            if let Some(w) = wear {
                job["edge_wear"] = J::Num(w);
            }
            if let Some(ws) = wear_size {
                job["wear_size"] = J::Num(ws);
            }
            if let Some(rd) = &ref_depth {
                job["ref_depth"] = crate::st(rd);
            }
            if let Some(rn) = &ref_normal {
                job["ref_normal"] = crate::st(rn);
            }
            if let Some(rdf) = &ref_diff {
                job["ref_diff"] = crate::st(rdf);
            }
            if let Some(base) = surface {
                let source = base.canonicalize()?;
                for path in [&out, &preview, &shot, &ref_diff, &summary]
                    .into_iter()
                    .flatten()
                {
                    if std::fs::canonicalize(path).is_ok_and(|p| p == source) {
                        return crate::fail("make-model cannot overwrite the reference surface");
                    }
                }
            }
            check_outputs_with_report(&job, summary.as_deref().filter(|_| !dry_run))?;
            let report = summary
                .map(|p| {
                    (!dry_run)
                        .then(|| {
                            let path = std::path::Path::new(&p);
                            if overwrite {
                                crate::Output::staged_replace(path, "part")
                            } else {
                                crate::Output::new(path)
                            }
                        })
                        .transpose()
                })
                .transpose()?;
            let mut rep = execute_script_job(&job, surface, images_only)?;
            if let Some(file) = report {
                crate::cli::summarize(&mut rep, file, "make-model", overwrite)?;
            }
            println!("{}", rep.dump());
            Ok(())
        }
        _ => {
            print!("{}", script_spec());
            Ok(())
        }
    }
}
