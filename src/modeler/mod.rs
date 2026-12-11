pub mod boolean;
pub mod build;
pub mod cache;
pub mod diagnostics;
pub mod grain;
pub mod kits;
pub mod layout;
pub mod materials;
pub mod preview_render;
pub mod publish;
pub mod ref_guide;
pub mod script;
pub mod spec;
pub mod types;
pub mod units;

use crate::mesh_bvh::FlatBvh;
use crate::{J, R, V, fail_hint};
use build::{finish::finalize_part_mesh, mesh::build_analytic_shape, pattern::build_pattern, sdf};
use cache::CachedPart;
use publish::RealizedPart;
use std::collections::BTreeMap;
use std::sync::Arc;
use types::*;
use units::solve_rotation;

struct WaveState {
    /// Unshifted world-space mesh (before `plan.world_shift`), used by downstream `On` and `Pattern`.
    unshifted_mesh: Arc<RawMesh>,
    /// Final GLB-space mesh (`unshifted_mesh` + `plan.world_shift`).
    final_mesh: Arc<RawMesh>,
    geom_hash: u64,
    from_cache: bool,
    sdf_field: Option<(Arc<sdf::SdfField>, f64)>,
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
    let surf_mesh = &surf_state.unshifted_mesh;
    if surf_mesh.is_empty() {
        return Ok(lp.frame);
    }
    let tris: Vec<[usize; 3]> = surf_mesh
        .tris
        .iter()
        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
        .collect();
    let bvh = FlatBvh::build(&surf_mesh.pos, &tris);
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
    let (_, pt, surf_n) = bvh.nearest_surface(probe, &surf_mesh.pos, &tris);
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

fn find_base_sdf<'a>(
    of: &str,
    spec: &Spec,
    plan: &LayoutPlan,
    done: &'a BTreeMap<String, WaveState>,
) -> R<(Arc<sdf::SdfField>, f64)> {
    if let Some(st) = done.get(of)
        && let Some((f, off)) = &st.sdf_field
    {
        return Ok((f.clone(), *off));
    }
    // Reconstruct analytic SDF field even if the upstream `skin` / `shell` part came from static LRU cache!
    match &spec.parts.get(of).map(|p| &p.shape) {
        Some(ShapeSpec::Skin { radii, blend, .. }) => {
            let sk = plan.skeleton.as_ref().ok_or("skin requires skeleton")?;
            Ok((Arc::new(sdf::SdfField::from_skin(sk, radii, *blend)), 0.0))
        }
        Some(ShapeSpec::Shell {
            of: parent_of,
            offset,
            thickness,
            ..
        }) => {
            let (base_f, prev) = find_base_sdf(parent_of, spec, plan, done)?;
            Ok((base_f, prev + *offset + *thickness))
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
                final_mesh: empty,
                geom_hash: 0,
                from_cache: false,
                sdf_field: None,
            },
        ));
    }

    let frame = resolve_on_frame(part, lp, spec, plan, done)?;
    let upstream_hashes: Vec<u64> = lp
        .deps
        .iter()
        .filter_map(|d| done.get(d).map(|s| s.geom_hash))
        .collect();
    let key = cache::part_cache_key(
        &part.canonical_sig,
        &frame,
        plan.world_shift,
        &upstream_hashes,
    );

    if let Some(hit) = cache::get(key) {
        let unshifted = if plan.world_shift.len() > 0.0 {
            Arc::new(unshift_mesh(&hit.mesh, plan.world_shift))
        } else {
            hit.mesh.clone()
        };
        return Ok((
            name.to_owned(),
            WaveState {
                unshifted_mesh: unshifted,
                final_mesh: hit.mesh,
                geom_hash: hit.geom_hash,
                from_cache: true,
                sdf_field: None,
            },
        ));
    }

    let mut sdf_info: Option<(Arc<sdf::SdfField>, f64)> = None;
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
            sdf_info = Some((Arc::new(field), 0.0));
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
                    let est_v = (h_span / (mt as f64 / 120.0).sqrt()).clamp(*voxel, 0.022);
                    est_v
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
            sdf_info = Some((branch_f, new_outer));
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
            let target_mesh = target_name
                .and_then(|tn| done.get(tn))
                .map(|s| s.unshifted_mesh.as_ref());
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
            let pat_raw = build_pattern(mode, &item_raw, target_mesh, &resolve_y, &resolve_anchor)?;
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

    let unshifted_arc = Arc::new(unshifted_raw);
    let final_arc = if plan.world_shift.len() > 0.0 {
        Arc::new(shift_mesh(&unshifted_arc, plan.world_shift))
    } else {
        unshifted_arc.clone()
    };
    let geom_hash = cache::mesh_geom_hash(&final_arc);
    cache::insert(
        key,
        CachedPart {
            mesh: final_arc.clone(),
            geom_hash,
        },
    );

    Ok((
        name.to_owned(),
        WaveState {
            unshifted_mesh: unshifted_arc,
            final_mesh: final_arc,
            geom_hash,
            from_cache: false,
            sdf_field: sdf_info,
        },
    ))
}

fn preview_path_from_job(job: &J) -> Option<&str> {
    job["preview"]
        .s()
        .ok()
        .or_else(|| job["render"].s().ok())
        .filter(|s| !s.trim().is_empty())
}

fn execute_script_job(job: &J) -> R<J> {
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
    let dry_run = job["dry_run"] == J::Bool(true);
    let overwrite = job["overwrite"] == J::Bool(true);
    let out_opt = job["output"].s().ok().filter(|s| !s.trim().is_empty());
    if !dry_run && out_opt.is_none() {
        return fail_hint(
            "make-model: missing 'output' GLB path",
            "Provide \"output\": \"out/model.glb\" (or set \"dry_run\": true).",
        );
    }

    let mut scene = script::eval_script(&source)?;
    if scene.parts.iter().all(|p| p.mesh.is_empty()) {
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
    }

    let prev_path = preview_path_from_job(job);
    let ref_d = job["ref_depth"].s().ok().filter(|s| !s.trim().is_empty());
    let ref_n = job["ref_normal"].s().ok().filter(|s| !s.trim().is_empty());
    let ref_diff_out = job["ref_diff"].s().ok().filter(|s| !s.trim().is_empty());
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
        if let Some(pp) = prev_path {
            preview_render::render_quad_preview(&items, std::path::Path::new(pp), psize)?;
        }
        if ref_d.is_some() || ref_n.is_some() {
            ref_comparison = Some(ref_guide::compare_model_to_ref(
                &items,
                ref_d.map(std::path::Path::new),
                ref_n.map(std::path::Path::new),
                ref_diff_out.map(std::path::Path::new),
            )?);
        }
    }

    let mut rep = publish::publish_script_scene(&scene, out_opt, dry_run, overwrite, prev_path)?;
    if let Some(rc) = ref_comparison {
        rep["ref_comparison"] = rc;
    }
    if !dry_run && let Some(out_path) = out_opt {
        apply_optional_wear_and_shot(job, out_path, overwrite, &mut rep)?;
    }
    Ok(rep)
}

fn apply_optional_wear_and_shot(job: &J, out_path: &str, overwrite: bool, rep: &mut J) -> R<()> {
    let wear_strength = match &job["edge_wear"] {
        J::Num(w) if *w > 0.0 => Some(w.clamp(0.0, 1.0)),
        J::Obj(_) => Some(job["edge_wear"]["strength"].opt_f(0.6)?.clamp(0.0, 1.0)),
        _ => match &job["wear"] {
            J::Num(w) if *w > 0.0 => Some(w.clamp(0.0, 1.0)),
            _ => None,
        },
    };
    let loader = |p: &std::path::Path| -> R<Arc<crate::model::Model>> {
        Ok(Arc::new(crate::model::Model::load(p)?))
    };

    if let Some(strength) = wear_strength {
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
        let wear_size = job["wear_size"].opt_f(512.0)?.round().clamp(128.0, 2048.0);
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
        let bake_res = crate::bake::execute(&bake_job, &loader);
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
        let sres = crate::shot::execute(&shot_job, &loader);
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
    if job["script"] != J::Null || job["script_file"] != J::Null {
        return execute_script_job(job);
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
        preview_render::render_quad_preview(&items, std::path::Path::new(pp), psize)?;
    }

    let overwrite = job["overwrite"] == J::Bool(true);
    let mut rep = publish::publish_glb_and_report_opts(&sp, &plan, &realized, overwrite)?;
    if let Some(pp) = preview_path_from_job(job) {
        rep["preview"] = crate::st(pp);
    }
    apply_optional_wear_and_shot(job, &sp.output, overwrite, &mut rep)?;
    Ok(rep)
}

/// Full reference; `make-model help <name>` prints one `## ` section of it.
const SCRIPT_SPEC_DOC: &str = include_str!("../../docs/ai/make-model-ref.md");

/// Sections of the reference whose `## a | b` header names `topic`, or the list of names when none does.
fn help_text(topic: &str) -> String {
    let hits: Vec<&str> = SCRIPT_SPEC_DOC
        .split("\n## ")
        .skip(1)
        .filter(|s| {
            s.lines()
                .next()
                .is_some_and(|h| h.split('|').any(|n| n.trim() == topic))
        })
        .collect();
    if hits.is_empty() {
        let names: Vec<&str> = SCRIPT_SPEC_DOC
            .split("\n## ")
            .skip(1)
            .filter_map(|s| s.lines().next())
            .collect();
        return format!("no help for `{topic}`. Topics:\n  {}\n", names.join("\n  "));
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
            print!("{SCRIPT_SPEC_DOC}");
            Ok(())
        }
        Some("guide") => {
            let mut ref_depth: Option<String> = None;
            let mut ref_normal: Option<String> = None;
            let mut height: f64 = 1.75;
            let mut ground_y: f64 = 0.0;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--depth" | "--ref-depth" => {
                        i += 1;
                        ref_depth = Some(
                            args.get(i)
                                .ok_or("--ref-depth expects an image path")?
                                .clone(),
                        );
                    }
                    "--normal" | "--ref-normal" => {
                        i += 1;
                        ref_normal = Some(
                            args.get(i)
                                .ok_or("--ref-normal expects an image path")?
                                .clone(),
                        );
                    }
                    "-H" | "--height" => {
                        i += 1;
                        height = args
                            .get(i)
                            .ok_or("--height expects meters")?
                            .parse::<f64>()
                            .map_err(|_| "--height must be a number in meters")?;
                    }
                    "--ground-y" => {
                        i += 1;
                        ground_y = args
                            .get(i)
                            .ok_or("--ground-y expects meters")?
                            .parse::<f64>()
                            .map_err(|_| "--ground-y must be a number in meters")?;
                    }
                    "--json" | "--standalone" | "--auto-start" => {}
                    "--pipe" | "--renderer" => {
                        i += 1;
                    }
                    other => {
                        return fail_hint(
                            format!("make-model guide: unknown flag '{other}'"),
                            "Usage: formframe make-model guide --ref-depth <d.png> --ref-normal <n.png> [--height 1.75] [--ground-y 0.0]",
                        );
                    }
                }
                i += 1;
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
            let mut overwrite = true;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--out" | "--output" => {
                        i += 1;
                        out = Some(args.get(i).ok_or("--out expects a GLB path")?.clone());
                    }
                    "--preview" | "--render" => {
                        i += 1;
                        preview = Some(args.get(i).ok_or("--preview expects a PNG path")?.clone());
                    }
                    "--shot" => {
                        i += 1;
                        shot = Some(args.get(i).ok_or("--shot expects a PNG path")?.clone());
                    }
                    "--preset" | "--shot-preset" => {
                        i += 1;
                        preset = Some(args.get(i).ok_or("--preset expects a look_preset")?.clone());
                    }
                    "--wear" | "--edge-wear" => {
                        i += 1;
                        wear = Some(
                            args.get(i)
                                .ok_or("--wear expects strength 0..1")?
                                .parse::<f64>()
                                .map_err(|_| "--wear must be a number in 0..1")?,
                        );
                    }
                    "--wear-size" => {
                        i += 1;
                        wear_size = Some(
                            args.get(i)
                                .ok_or("--wear-size expects pixels")?
                                .parse::<f64>()
                                .map_err(|_| "--wear-size must be a number")?,
                        );
                    }
                    "--ref-depth" => {
                        i += 1;
                        ref_depth = Some(
                            args.get(i)
                                .ok_or("--ref-depth expects an image path")?
                                .clone(),
                        );
                    }
                    "--ref-normal" => {
                        i += 1;
                        ref_normal = Some(
                            args.get(i)
                                .ok_or("--ref-normal expects an image path")?
                                .clone(),
                        );
                    }
                    "--ref-diff" => {
                        i += 1;
                        ref_diff =
                            Some(args.get(i).ok_or("--ref-diff expects a PNG path")?.clone());
                    }
                    "--size" | "--preview-size" => {
                        i += 1;
                        size = args
                            .get(i)
                            .ok_or("--size expects pixels")?
                            .parse::<f64>()
                            .map_err(|_| "--size must be a number")?;
                    }
                    "--dry-run" => dry_run = true,
                    "--no-overwrite" => overwrite = false,
                    "--overwrite" | "--scene" | "--strict" | "--json" | "--standalone"
                    | "--auto-start" => {}
                    "--pipe" | "--view" | "--renderer" => {
                        i += 1; // gracefully ignore wrapper flags like `--pipe ab-...` or `--view quad`
                    }
                    "-h" | "--help" => {
                        print!("{SCRIPT_SPEC_DOC}");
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
                i += 1;
            }
            let script_file = file.ok_or("make-model eval: missing <script.mm> file path")?;
            if out.is_none() && preview.is_none() {
                dry_run = true;
            }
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
            let rep = execute(&job)?;
            println!("{}", rep.dump());
            Ok(())
        }
        _ => {
            print!("{SCRIPT_SPEC_DOC}");
            Ok(())
        }
    }
}
