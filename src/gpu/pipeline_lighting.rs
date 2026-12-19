//! Passes 2-4: environment mips, directional shadow map, local shadow map array.
use super::*;

/// 2. Static HDR panoramas upload once per shot, studio mips only when lights change.
pub(super) fn upload_env_mips(gl: &Gl, shot: &mut ActiveShot, input: &GpuFrameInput) {
    let hdri = shot.setup.film.hdri.as_ref();
    let mut key = input.lights;
    key.exposure = 1.; // exposure is applied after lighting
    let moving = shot
        .setup
        .film
        .atmosphere
        .and_then(|a| a.clouds)
        .is_some_and(|c| c.speed != 0.);
    if shot.last_lights.is_none() || (hdri.is_none() && (moving || shot.last_lights != Some(key))) {
        let levels = hdri.map(|h| &h.image.levels).or(input.env_levels.as_ref());
        if let Some(levels) = levels
            && !levels.is_empty()
        {
            gl.bind_texture(GL_TEXTURE_2D, shot.env_tex);
            for (lvl, (lw, lh, px)) in levels.iter().enumerate() {
                // SAFETY: Each mip supplies lw * lh tightly packed RGB float triples for the duration of upload.
                unsafe {
                    gl.tex_image_2d(
                        GL_TEXTURE_2D,
                        lvl as i32,
                        GL_RGB32F,
                        *lw,
                        *lh,
                        GL_RGB,
                        GL_FLOAT,
                        px.as_ptr().cast(),
                    );
                }
            }
            shot.env_max_lod = (levels.len() - 1) as f32;
            gl.tex_param_i(
                GL_TEXTURE_2D,
                GL_TEXTURE_MAX_LEVEL,
                (levels.len() - 1) as u32,
            );
            gl.tex_param_i(
                GL_TEXTURE_2D,
                GL_TEXTURE_MIN_FILTER,
                GL_LINEAR_MIPMAP_LINEAR,
            );
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        } else {
            shot.env_max_lod = 0.0;
        }
        shot.last_lights = Some(key);
    }
}

/// Exact light-space extents for unchanged geometry. Camera clipping and
/// instance selection below remain per-view, including reflected views.
#[derive(Default)]
pub(super) struct CasterBounds {
    keys: Vec<[u64; 2]>,
    direction: [f64; 3],
    lo: [f64; 3],
    hi: [f64; 3],
}

struct ShadowCasters<'a> {
    meshes: Vec<(usize, &'a GpuMeshFrame)>,
    terrain: &'a [usize],
    instances: Vec<&'a UploadedInstanceGroup>,
}

fn shadow_casters<'a>(shot: &'a ActiveShot, input: &'a GpuFrameInput) -> ShadowCasters<'a> {
    ShadowCasters {
        meshes: input
            .meshes
            .iter()
            .enumerate()
            .filter(|(_, mesh)| mesh.blended_indices.is_none())
            .collect(),
        terrain: &shot.setup.terrain_mesh_ids,
        instances: shot
            .inst_groups
            .iter()
            .filter(|group| group.cast_shadows && group.instance_count > 0)
            .collect(),
    }
}

fn draw_shadow_instances(
    gl: &Gl,
    shot: &ActiveShot,
    input: &GpuFrameInput,
    casters: &ShadowCasters<'_>,
    sh_inst: GLuint,
    local: bool,
) {
    for ig in &casters.instances {
        gl.u4f(
            sh_inst,
            "u_wind_params",
            [
                ig.wind_sway,
                input.time,
                1.8,
                (ig.crown_center_ext[3] * 2.0).max(0.5),
            ],
        );
        gl.u4f(sh_inst, "u_crown_ext", ig.crown_center_ext);
        for um in &ig.meshes {
            if local
                && um.paint.as_ref().is_some_and(|p| {
                    p.finish
                        .and_then(|f| f.emission)
                        .unwrap_or(p.emission)
                        .iter()
                        .any(|&e| e > 0.0)
                })
            {
                continue;
            }
            let cut = um.paint.as_ref().map_or(0.0, |p| p.cut as f32);
            gl.u1f(sh_inst, "u_alpha_cut", cut);
            if cut > 0.0
                && let Some(ref paint) = um.paint
            {
                gl.u4f(sh_inst, "u_base_factor", paint.factor.map(|v| v as f32));
                if let Some(m) = paint.maps[0]
                    && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                {
                    gl.u1i(sh_inst, "u_has_base_tex", 1);
                    gl.u1i(sh_inst, "u_base_uv_idx", m.uv as i32);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                } else {
                    gl.u1i(sh_inst, "u_has_base_tex", 0);
                }
            } else {
                gl.u1i(sh_inst, "u_has_base_tex", 0);
            }
            gl.bind_vao(um.vao);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_instanced_u32(
                GL_TRIANGLES,
                um.index_count as i32,
                ig.instance_count as i32,
            );
        }
    }
}

/// 3. Directional Shadow Map
pub(super) fn dir_shadow_pass(
    gl: &Gl,
    progs: &mut Programs,
    targets: &Targets,
    shot: &ActiveShot,
    input: &GpuFrameInput,
    slots: &mut StreamSlots,
) -> R<Option<DirShadow>> {
    let film = &shot.setup.film;
    let casters = shadow_casters(shot, input);
    Ok(if film.shadow > 0 {
        let sz = film.shadow;
        let key = input.view.key();
        let right = if key.1.abs() > 0.999999 {
            V(1., 0., 0.)
        } else {
            V::Y
        }
        .cross(key)
        .unit();
        let up = key.cross(right);
        // meshes are relative to the render origin, so the camera region is built from the relative eye
        let rel_view = crate::render_types::View {
            eye: input.view.eye - input.origin,
            ..input.view
        };
        let region = rel_view.shadow_region();
        let mut rlo = [f64::INFINITY; 2];
        let mut rhi = [f64::NEG_INFINITY; 2];
        for (i, axis) in [right, up].iter().enumerate() {
            for p in &region {
                let v = p.dot(*axis);
                rlo[i] = rlo[i].min(v);
                rhi[i] = rhi[i].max(v);
            }
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut cache = shot.shadow_bounds.borrow_mut();
        let keys = || casters.meshes.iter().map(|(i, _)| slots.keys[*i]);
        if cache.direction == key.a() && keys().eq(cache.keys.iter().copied()) {
            lo = cache.lo;
            hi = cache.hi;
        } else {
            for (_, mf) in &casters.meshes {
                for pn in mf.pos_norms.iter() {
                    let p = V(pn[0] as f64, pn[1] as f64, pn[2] as f64);
                    for (i, a) in [right, up, key].iter().enumerate() {
                        let x = p.dot(*a);
                        lo[i] = lo[i].min(x);
                        hi[i] = hi[i].max(x);
                    }
                }
            }
            cache.keys.clear();
            cache.keys.extend(keys());
            cache.direction = key.a();
            cache.lo = lo;
            cache.hi = hi;
        }
        drop(cache);
        for &sid in casters.terrain {
            if let Some(positions) = &shot.setup.meshes[sid].static_pos_norms {
                for pn in positions {
                    let p = V(pn[0] as f64, pn[1] as f64, pn[2] as f64) - input.origin;
                    for (i, axis) in [right, up, key].iter().enumerate() {
                        let x = p.dot(*axis);
                        lo[i] = lo[i].min(x);
                        hi[i] = hi[i].max(x);
                    }
                }
            }
        }
        for ig in &casters.instances {
            for sp in &ig.shadow_spheres {
                let p = V(f64::from(sp[0]), f64::from(sp[1]), f64::from(sp[2])) - input.origin;
                let rad = f64::from(sp[3]);
                let x = p.dot(right);
                let y = p.dot(up);
                if x + rad >= rlo[0] && x - rad <= rhi[0] && y + rad >= rlo[1] && y - rad <= rhi[1]
                {
                    let z = p.dot(key);
                    lo[0] = lo[0].min(x - rad);
                    hi[0] = hi[0].max(x + rad);
                    lo[1] = lo[1].min(y - rad);
                    hi[1] = hi[1].max(y + rad);
                    lo[2] = lo[2].min(z - rad);
                    hi[2] = hi[2].max(z + rad);
                }
            }
        }
        for i in 0..2 {
            lo[i] = lo[i].max(rlo[i]);
            hi[i] = hi[i].min(rhi[i]);
        }
        let z_span = (hi[2] - lo[2]).max(0.0001);
        let scale = [0, 1].map(|i| (sz - 4) as f64 / (hi[i] - lo[i]).max(0.0001));
        let texel = 1.0 / scale[0].min(scale[1]);

        gl.bind_framebuffer(targets.dir_shadow_fbo);
        gl.viewport(0, 0, sz as i32, sz as i32);
        gl.enable(GL_DEPTH_TEST);
        gl.depth_func(GL_LESS);
        gl.depth_mask(true);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        gl.color_mask(false, false, false, false);
        gl.clear_depth(1.0);
        gl.clear(GL_DEPTH_BUFFER_BIT);

        gl.use_program(progs.shadow);
        gl.u1i(progs.shadow, "u_mode", 0);
        gl.u3f(progs.shadow, "u_axis_r", right.a().map(|v| v as f32));
        gl.u3f(progs.shadow, "u_axis_u", up.a().map(|v| v as f32));
        gl.u3f(progs.shadow, "u_axis_k", key.a().map(|v| v as f32));
        gl.u3f(progs.shadow, "u_origin_lo", lo.map(|v| v as f32));
        gl.u2f(progs.shadow, "u_scale", [scale[0] as f32, scale[1] as f32]);
        gl.u2f(progs.shadow, "u_size_span", [sz as f32, z_span as f32]);
        gl.u1i(progs.shadow, "u_base_tex", 0);

        for &(mf_idx, mf) in &casters.meshes {
            slots.upload_pos(gl, &shot.meshes, mf_idx, mf);
            let um = &shot.meshes[mf.static_id];
            let cut = mf
                .mat_mod
                .alpha_cutoff
                .unwrap_or_else(|| um.paint.as_ref().map_or(0.0, |p| p.cut as f32));
            gl.u1f(progs.shadow, "u_alpha_cut", cut);
            gl.u2f(progs.shadow, "u_uv_offset", mf.mat_mod.uv_offset);
            gl.u2f(progs.shadow, "u_uv_scale", mf.mat_mod.uv_scale);
            if cut > 0.0
                && let Some(ref paint) = um.paint
            {
                gl.u4f(
                    progs.shadow,
                    "u_base_factor",
                    paint.factor.map(|v| v as f32),
                );
                if let Some(m) = paint.maps[0]
                    && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                {
                    gl.u1i(progs.shadow, "u_has_base_tex", 1);
                    gl.u1i(progs.shadow, "u_base_uv_idx", m.uv as i32);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                } else {
                    gl.u1i(progs.shadow, "u_has_base_tex", 0);
                }
            } else {
                gl.u1i(progs.shadow, "u_has_base_tex", 0);
            }
            gl.bind_vao(um.vao);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
        }
        gl.u1f(progs.shadow, "u_alpha_cut", 0.0);
        gl.u1i(progs.shadow, "u_has_base_tex", 0);
        gl.u3f(
            progs.shadow,
            "u_origin_lo",
            [
                (lo[0] + input.origin.dot(right)) as f32,
                (lo[1] + input.origin.dot(up)) as f32,
                (lo[2] + input.origin.dot(key)) as f32,
            ],
        );
        for &sid in casters.terrain {
            let um = &shot.meshes[sid];
            gl.bind_vao(um.vao);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
        }
        if !casters.instances.is_empty() {
            let sh_inst = progs.shadow_instanced(gl)?;
            gl.use_program(sh_inst);
            gl.u1i(sh_inst, "u_mode", 0);
            gl.u3f(sh_inst, "u_axis_r", right.a().map(|v| v as f32));
            gl.u3f(sh_inst, "u_axis_u", up.a().map(|v| v as f32));
            gl.u3f(sh_inst, "u_axis_k", key.a().map(|v| v as f32));
            gl.u3f(sh_inst, "u_origin_lo", lo.map(|v| v as f32));
            gl.u3f(
                sh_inst,
                "u_render_origin",
                input.origin.a().map(|v| v as f32),
            );
            gl.u2f(sh_inst, "u_scale", [scale[0] as f32, scale[1] as f32]);
            gl.u2f(sh_inst, "u_size_span", [sz as f32, z_span as f32]);
            gl.u1i(sh_inst, "u_base_tex", 0);
            gl.u2f(sh_inst, "u_uv_offset", [0.0, 0.0]);
            gl.u2f(sh_inst, "u_uv_scale", [1.0, 1.0]);
            draw_shadow_instances(gl, shot, input, &casters, sh_inst, false);
        }
        gl.color_mask(true, true, true, true);
        Some((
            right,
            up,
            key,
            lo,
            scale,
            sz as f32,
            z_span as f32,
            texel as f32,
        ))
    } else {
        None
    })
}

/// A spot light (cos outer angle >= 0.35) gets one perspective shadow layer, every other light six.
fn is_spot_shadow(light: &GpuLocalLightConfig) -> bool {
    light.cone.is_some_and(|[_, oc]| oc >= 0.35)
}

/// First shadow layer of each local light the GPU draws (the first `MAX_LOCAL_LIGHTS`), in list
/// order: a light that casts shadows gets its 1 or 6 layers while `MAX_SHADOW_LAYERS` has room,
/// else `None`; all `None` without film pbr, which draws no local shadows.
pub(super) fn shadow_layer_starts(lights: &[GpuLocalLightConfig], pbr: bool) -> Vec<Option<usize>> {
    let mut used = 0;
    lights
        .iter()
        .take(shaders::MAX_LOCAL_LIGHTS)
        .map(|l| {
            let needed = if is_spot_shadow(l) { 1 } else { 6 };
            if pbr && l.casts_shadow() && used + needed <= shaders::MAX_SHADOW_LAYERS {
                used += needed;
                Some(used - needed)
            } else {
                None
            }
        })
        .collect()
}

/// A local light's shadow layers: (start layer or -1, is-point, size scale).
type ShadowStart = (i32, f32, f32);

/// 4. Local Shadow Map Array (`MAX_SHADOW_LAYERS` layers, `shadow_starts` from
///    `shadow_layer_starts`); returns the layers and each light's `ShadowStart`.
pub(super) fn local_shadow_pass(
    gl: &Gl,
    progs: &mut Programs,
    targets: &Targets,
    shot: &ActiveShot,
    input: &GpuFrameInput,
    slots: &mut StreamSlots,
    shadow_starts: &[Option<usize>],
) -> R<(LocalShadowLayers, Vec<ShadowStart>)> {
    let film = &shot.setup.film;
    let casters = shadow_casters(shot, input);
    let inst_prog = if film.pbr && !casters.instances.is_empty() {
        Some(progs.shadow_instanced(gl)?)
    } else {
        None
    };
    let mut ls_right_tan = Vec::with_capacity(shaders::MAX_SHADOW_LAYERS);
    let mut ls_up_focal = Vec::with_capacity(shaders::MAX_SHADOW_LAYERS);
    let mut ls_fwd_near = Vec::with_capacity(shaders::MAX_SHADOW_LAYERS);
    let mut ls_origin_range = Vec::with_capacity(shaders::MAX_SHADOW_LAYERS);
    let mut ll_shadow_start = vec![(-1i32, 0.0f32, 1.0f32); shadow_starts.len()];

    if film.pbr {
        const CUBE_DIRS: [V; 6] = [
            V(1., 0., 0.),
            V(-1., 0., 0.),
            V(0., 1., 0.),
            V(0., -1., 0.),
            V(0., 0., 1.),
            V(0., 0., -1.),
        ];
        gl.bind_framebuffer(targets.local_shadow_fbo);
        gl.enable(GL_DEPTH_TEST);
        gl.depth_func(GL_LESS);
        gl.depth_mask(true);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        gl.color_mask(false, false, false, false);
        gl.clear_depth(1.0);
        gl.use_program(progs.shadow);
        gl.u1i(progs.shadow, "u_mode", 1);
        gl.u1i(progs.shadow, "u_base_tex", 0);

        for (li, (light, start)) in input.local_lights.iter().zip(shadow_starts).enumerate() {
            let Some(start_layer) = *start else {
                continue;
            };
            let is_spot = is_spot_shadow(light);
            // the array was grown to the largest shadow_size drawn (render_frame_inner)
            let lsz = light.shadow_size;
            let tan_h = if let Some([_, outer_cos]) = light.cone
                && is_spot
            {
                let oc = outer_cos as f64;
                ((1.0 - oc * oc).max(0.0).sqrt() / oc).max(0.05) * 1.04
            } else {
                1.03
            };
            let near = (light.range as f64 * 0.015).clamp(0.03, 0.12);
            let spot_dir = V::from(light.dir.map(f64::from));
            let dirs: &[V] = if is_spot {
                std::slice::from_ref(&spot_dir)
            } else {
                &CUBE_DIRS
            };
            ll_shadow_start[li] = (
                start_layer as i32,
                if is_spot { 0.0 } else { 1.0 },
                lsz as f32 / targets.local_shadow_size as f32,
            );

            for &d in dirs {
                let layer = ls_right_tan.len() as i32;
                let fwd = d.unit();
                let ref_up = if fwd.1.abs() > 0.99 {
                    V(1., 0., 0.)
                } else {
                    V::Y
                };
                let rax = ref_up.cross(fwd).unit();
                let uax = fwd.cross(rax);

                ls_right_tan.push([rax.0 as f32, rax.1 as f32, rax.2 as f32, tan_h as f32]);
                ls_up_focal.push([uax.0 as f32, uax.1 as f32, uax.2 as f32, lsz as f32]);
                ls_fwd_near.push([fwd.0 as f32, fwd.1 as f32, fwd.2 as f32, near as f32]);
                ls_origin_range.push([light.pos[0], light.pos[1], light.pos[2], light.range]);

                gl.fbo_tex_layer(GL_DEPTH_ATTACHMENT, targets.local_shadow_tex, layer);
                gl.viewport(0, 0, lsz as i32, lsz as i32);
                gl.clear(GL_DEPTH_BUFFER_BIT);

                gl.u3f(progs.shadow, "u_axis_r", rax.a().map(|v| v as f32));
                gl.u3f(progs.shadow, "u_axis_u", uax.a().map(|v| v as f32));
                gl.u3f(progs.shadow, "u_axis_k", fwd.a().map(|v| v as f32));
                gl.u3f(progs.shadow, "u_origin_lo", light.pos);
                gl.u2f(progs.shadow, "u_size_span", [tan_h as f32, light.range]);
                gl.u1f(progs.shadow, "u_near", near as f32);

                for &(mf_idx, mf) in &casters.meshes {
                    let um = &shot.meshes[mf.static_id];
                    if um.paint.as_ref().is_some_and(|p| {
                        p.finish
                            .and_then(|f| f.emission)
                            .unwrap_or(p.emission)
                            .iter()
                            .any(|&e| e > 0.0)
                    }) {
                        continue;
                    }
                    slots.upload_pos(gl, &shot.meshes, mf_idx, mf);
                    let cut = mf
                        .mat_mod
                        .alpha_cutoff
                        .unwrap_or_else(|| um.paint.as_ref().map_or(0.0, |p| p.cut as f32));
                    gl.u1f(progs.shadow, "u_alpha_cut", cut);
                    gl.u2f(progs.shadow, "u_uv_offset", mf.mat_mod.uv_offset);
                    gl.u2f(progs.shadow, "u_uv_scale", mf.mat_mod.uv_scale);
                    if cut > 0.0
                        && let Some(ref paint) = um.paint
                    {
                        gl.u4f(
                            progs.shadow,
                            "u_base_factor",
                            paint.factor.map(|v| v as f32),
                        );
                        if let Some(m) = paint.maps[0]
                            && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                        {
                            gl.u1i(progs.shadow, "u_has_base_tex", 1);
                            gl.u1i(progs.shadow, "u_base_uv_idx", m.uv as i32);
                            gl.active_texture(0);
                            gl.bind_texture(GL_TEXTURE_2D, tid);
                        } else {
                            gl.u1i(progs.shadow, "u_has_base_tex", 0);
                        }
                    } else {
                        gl.u1i(progs.shadow, "u_has_base_tex", 0);
                    }
                    gl.bind_vao(um.vao);
                    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                    gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                }
                gl.u1f(progs.shadow, "u_alpha_cut", 0.0);
                gl.u1i(progs.shadow, "u_has_base_tex", 0);
                gl.u3f(
                    progs.shadow,
                    "u_origin_lo",
                    [
                        light.pos[0] + input.origin.0 as f32,
                        light.pos[1] + input.origin.1 as f32,
                        light.pos[2] + input.origin.2 as f32,
                    ],
                );
                for &sid in casters.terrain {
                    let um = &shot.meshes[sid];
                    gl.bind_vao(um.vao);
                    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                    gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                }
                if let Some(sh_inst) = inst_prog {
                    gl.use_program(sh_inst);
                    gl.u1i(sh_inst, "u_mode", 1);
                    gl.u3f(sh_inst, "u_axis_r", rax.a().map(|v| v as f32));
                    gl.u3f(sh_inst, "u_axis_u", uax.a().map(|v| v as f32));
                    gl.u3f(sh_inst, "u_axis_k", fwd.a().map(|v| v as f32));
                    gl.u3f(sh_inst, "u_origin_lo", light.pos);
                    gl.u3f(
                        sh_inst,
                        "u_render_origin",
                        input.origin.a().map(|v| v as f32),
                    );
                    gl.u2f(sh_inst, "u_size_span", [tan_h as f32, light.range]);
                    gl.u1f(sh_inst, "u_near", near as f32);
                    gl.u1i(sh_inst, "u_base_tex", 0);
                    gl.u2f(sh_inst, "u_uv_offset", [0.0, 0.0]);
                    gl.u2f(sh_inst, "u_uv_scale", [1.0, 1.0]);
                    draw_shadow_instances(gl, shot, input, &casters, sh_inst, true);
                    gl.use_program(progs.shadow);
                }
            }
        }
        gl.color_mask(true, true, true, true);
    }
    Ok((
        LocalShadowLayers {
            right_tan: ls_right_tan,
            up_focal: ls_up_focal,
            fwd_near: ls_fwd_near,
            origin_range: ls_origin_range,
        },
        ll_shadow_start,
    ))
}

pub(super) fn local_light_uniforms(
    input: &GpuFrameInput,
    ll_shadow_start: &[ShadowStart],
) -> LocalLightUniforms {
    let num_local = input.local_lights.len().min(shaders::MAX_LOCAL_LIGHTS);
    let mut ll_pos_range = Vec::with_capacity(num_local);
    let mut ll_color_int = Vec::with_capacity(num_local);
    let mut ll_dir_inner = Vec::with_capacity(num_local);
    let mut ll_axis_len = Vec::with_capacity(num_local);
    let mut ll_shadow_outer = Vec::with_capacity(num_local);
    let mut ll_scatter = Vec::with_capacity(num_local);
    let mut ies = vec![];
    for (i, l) in input.local_lights.iter().take(num_local).enumerate() {
        if let Some(values) = l.ies {
            ies.resize(i * 4, [-1.; 4]);
            for k in 0..4 {
                ies.push(std::array::from_fn(|j| values[4 * k + j]));
            }
        }
        ll_pos_range.push([l.pos[0], l.pos[1], l.pos[2], l.range]);
        ll_color_int.push([l.color[0], l.color[1], l.color[2], l.intensity]);
        let [inner, outer] = l.cone.unwrap_or([0.0, -2.0]);
        ll_dir_inner.push([l.dir[0], l.dir[1], l.dir[2], inner]);
        ll_axis_len.push([l.axis[0], l.axis[1], l.axis[2], l.length]);
        let (sl, ip, sc) = ll_shadow_start[i];
        ll_shadow_outer.push([outer, sl as f32, ip, sc]);
        ll_scatter.push([l.scatter, l.glow[0], l.glow[1]]);
    }
    LocalLightUniforms {
        ies,
        pos_range: ll_pos_range,
        color_int: ll_color_int,
        dir_inner: ll_dir_inner,
        axis_len: ll_axis_len,
        shadow_outer: ll_shadow_outer,
        scatter_glow: ll_scatter,
    }
}
