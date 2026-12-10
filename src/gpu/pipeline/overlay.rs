//! Passes drawn over the scene FBO: extension hooks (5b, 9b), fluid sheets (7b), ghost trails (8)
//! and VFX quads (9).
use super::*;

pub(super) fn ext_view_uniforms(f: &FrameCtx) -> crate::ext::RenderViewUniforms {
    let input = f.input;
    let (sw, sh) = (f.shot.setup.sw, f.shot.setup.sh);
    crate::ext::RenderViewUniforms {
        time: input.time,
        frame: input.frame,
        width: sw,
        height: sh,
        focal: input.view.focal as f32,
        near: gl_near(f),
        far: input.view.range[1] as f32,
        eye: input.view.eye.a(),
        view_right: input.view.right.a().map(|v| v as f32),
        view_up: input.view.up.a().map(|v| v as f32),
        view_back: input.view.back.a().map(|v| v as f32),
        key_dir: input.lights.dir[0],
        key_color: input.lights.color[0],
        key_intensity: input.lights.intensity[0],
        exposure: input.lights.exposure,
    }
}

/// 5b. Registered extension PreOpaque passes (e.g. Pro cosmos volumetric/planet pass)
pub(super) fn ext_pre_opaque(f: &FrameCtx, ext_view: &crate::ext::RenderViewUniforms) {
    let gl = f.gl;
    let input = f.input;
    for (idx, pass) in f.shot.ext_passes.iter().enumerate() {
        if pass.stage() == crate::ext::RenderStage::PreOpaque {
            let payload = input
                .ext_frames
                .get(idx)
                .map(|b| (&**b) as &dyn std::any::Any);
            pass.draw(gl, ext_view, payload, f.empty_vao);
        }
    }
    if let crate::film::BackgroundSource::Extension(_) = f.shot.setup.film.background_source {
        // its depth stays for the z-test, but post effects see what it painted as sky: no rt1 depth
        gl.bind_framebuffer(f.targets.scene_fbo);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT1]);
        gl.color_mask(true, true, true, true);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(GL_COLOR_BUFFER_BIT);
        gl.draw_buffers(&[
            GL_COLOR_ATTACHMENT0,
            GL_COLOR_ATTACHMENT1,
            GL_COLOR_ATTACHMENT2,
            GL_COLOR_ATTACHMENT3,
            GL_COLOR_ATTACHMENT4,
            GL_COLOR_ATTACHMENT5,
        ]);
    }
}

/// 7b. 2.5D Ground Fluid Sheet Pass (after opaque + blend geometry, before ghosts & VFX)
pub(super) fn fluid_pass(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let (sw, sh) = (f.shot.setup.sw, f.shot.setup.sh);
    if !input.fluids.is_empty() {
        let fluid_prog = progs.fluid(gl)?;
        gl.use_program(fluid_prog);
        WorkerState::set_view_uniforms(gl, fluid_prog, input, sw, sh);
        gl.u1i(fluid_prog, "u_scene_rt1", 0);
        gl.u1i(fluid_prog, "u_scene_rt2", 1);
        gl.u1i(fluid_prog, "u_gas_tex", 2);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

        gl.disable(GL_CULL_FACE);
        gl.enable(GL_BLEND);
        gl.disable(GL_DEPTH_TEST);
        gl.depth_mask(false);
        gl.bind_vao(f.dyn_vao);

        for fl in &input.fluids {
            if fl.verts.is_empty() || fl.indices.is_empty() || fl.gas_n == 0 {
                continue;
            }
            gl.active_texture(2);
            gl.bind_texture(GL_TEXTURE_2D, f.shot.fluid_tex);
            unsafe {
                gl.tex_image_2d(
                    GL_TEXTURE_2D,
                    0,
                    GL_RG32F,
                    fl.gas_n,
                    fl.gas_n,
                    GL_RG,
                    GL_FLOAT,
                    fl.gas_rg.as_ptr().cast(),
                );
            }

            gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
            gl.buffer_data_slice(GL_ARRAY_BUFFER, &fl.verts, GL_STREAM_DRAW);
            gl.vertex_attrib_f32(0, 3, 20, 0);
            gl.vertex_attrib_f32(1, 2, 20, 12);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, f.dyn_ebo);
            gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &fl.indices, GL_STREAM_DRAW);

            let ink_col = if f.shot.setup.film.pbr {
                fl.ink_color
            } else {
                fl.ink_color
                    .map(|c| crate::material::encode(f64::from(c)) as f32)
            };
            gl.u3f(fluid_prog, "u_ink_color", ink_col);
            gl.u3f(fluid_prog, "u_wash_steps", fl.wash_steps);
            gl.u1f(fluid_prog, "u_opacity", fl.opacity);
            gl.u2f(fluid_prog, "u_standing_clear", fl.standing_clear);
            gl.u1f(fluid_prog, "u_floor_y", fl.floor_y);

            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
            gl.u1i(fluid_prog, "u_cover_pass", 0);
            gl.draw_elements_u32(GL_TRIANGLES, fl.indices.len() as i32);

            if f.shot.setup.has_rgb {
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                gl.color_mask(false, false, false, true);
                gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                gl.u1i(fluid_prog, "u_cover_pass", 1);
                gl.draw_elements_u32(GL_TRIANGLES, fl.indices.len() as i32);
                gl.color_mask(true, true, true, true);
            }
        }

        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
        gl.enable(GL_DEPTH_TEST);
    }
    Ok(())
}

/// 8. Ghost Trails Pass (inv_z occlusion via u_scene_rt1.w)
pub(super) fn ghost_pass(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let (sw, sh) = (f.shot.setup.sw, f.shot.setup.sh);
    if !input.ghosts.is_empty() {
        let ghost_prog = progs.ghost(gl)?;
        gl.use_program(ghost_prog);
        WorkerState::set_view_uniforms(gl, ghost_prog, input, sw, sh);
        gl.u1i(ghost_prog, "u_scene_rt1", 0);
        gl.u1i(ghost_prog, "u_scene_rt2", 1);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

        gl.disable(GL_DEPTH_TEST);
        gl.depth_mask(false);
        gl.enable(GL_BLEND);
        gl.blend_equation(GL_FUNC_ADD);
        for g in &input.ghosts {
            let um = &f.shot.meshes[g.static_id];
            gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
            gl.buffer_data_empty(GL_ARRAY_BUFFER, g.pos_norms.len() * 24, GL_STREAM_DRAW);
            gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &g.pos_norms);
            gl.bind_vao(f.dyn_vao);
            gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
            gl.vertex_attrib_f32(0, 3, 24, 0);
            gl.vertex_attrib_f32(1, 3, 24, 12);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);

            if g.double_sided {
                gl.disable(GL_CULL_FACE);
            } else {
                gl.enable(GL_CULL_FACE);
                gl.cull_face(GL_BACK);
                gl.front_face(if g.winding >= 0.0 { GL_CCW } else { GL_CW });
            }

            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
            gl.u1i(ghost_prog, "u_cover_pass", 0);
            gl.u3f(ghost_prog, "u_tint", g.tint);
            gl.u1f(ghost_prog, "u_alpha", g.alpha);
            gl.u1f(ghost_prog, "u_rim_boost", g.rim_boost);
            gl.u1i(ghost_prog, "u_add", i32::from(g.add));
            gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);

            if f.shot.setup.has_rgb {
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                gl.color_mask(false, false, false, true);
                gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                gl.u1i(ghost_prog, "u_cover_pass", 1);
                gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                gl.color_mask(true, true, true, true);
            }
        }
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.front_face(GL_CCW);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
    }
    Ok(())
}

/// 9. VFX Quads Pass
pub(super) fn vfx_pass(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let (sw, sh) = (f.shot.setup.sw, f.shot.setup.sh);
    if !input.vfx_quads.is_empty() {
        let vfx_prog = progs.vfx(gl)?;
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_DEPTH_TEST);
        gl.depth_mask(false);
        gl.enable(GL_BLEND);
        gl.blend_equation(GL_FUNC_ADD);
        gl.use_program(vfx_prog);
        WorkerState::set_view_uniforms(gl, vfx_prog, input, sw, sh);
        gl.u1i(vfx_prog, "u_scene_rt1", 0);
        gl.u1i(vfx_prog, "u_scene_rt2", 1);
        gl.u1i(vfx_prog, "u_tex", 2);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

        let quad_idx: [u32; 6] = [0, 1, 2, 0, 2, 3];
        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, f.dyn_ebo);
        gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &quad_idx, GL_STREAM_DRAW);
        gl.bind_vao(f.dyn_vao);
        gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
        gl.vertex_attrib_f32(0, 3, 20, 0);
        gl.vertex_attrib_f32(1, 2, 20, 12);
        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, f.dyn_ebo);

        for q in &input.vfx_quads {
            let verts: [[f32; 5]; 4] = [
                [q.points[0][0], q.points[0][1], q.points[0][2], 0.0, 0.0],
                [q.points[1][0], q.points[1][1], q.points[1][2], 1.0, 0.0],
                [q.points[2][0], q.points[2][1], q.points[2][2], 1.0, 1.0],
                [q.points[3][0], q.points[3][1], q.points[3][2], 0.0, 1.0],
            ];
            gl.buffer_data_empty(
                GL_ARRAY_BUFFER,
                std::mem::size_of_val(&verts),
                GL_STREAM_DRAW,
            );
            gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &verts);

            gl.u1i(vfx_prog, "u_kind", q.kind_id);
            gl.u1f(vfx_prog, "u_streak_r", q.streak_r);
            gl.u1f(vfx_prog, "u_erosion", q.erosion);
            gl.u1f(vfx_prog, "u_ink_edge", q.ink_edge);
            gl.u3f(vfx_prog, "u_color0", q.colors[0]);
            gl.u3f(vfx_prog, "u_color1", q.colors[1]);
            gl.u2f(vfx_prog, "u_alpha", q.alpha);
            gl.u2f(vfx_prog, "u_longitudinal", q.longitudinal);
            gl.u1i(vfx_prog, "u_add", i32::from(q.add));
            gl.u1f(vfx_prog, "u_noise", q.noise);
            let ec = q.edge_color.unwrap_or([0.0; 3]);
            gl.u4f(
                vfx_prog,
                "u_edge_color",
                [
                    ec[0],
                    ec[1],
                    ec[2],
                    if q.edge_color.is_some() { 1.0 } else { 0.0 },
                ],
            );
            gl.u1f(vfx_prog, "u_age", q.age);
            gl.u1ui(vfx_prog, "u_seed", q.seed);
            gl.u1f(vfx_prog, "u_soft_depth", q.soft_depth);
            if let Some(tidx) = q.tex_idx
                && let Some(&tid) = f.shot.vfx_tex.get(&tidx)
            {
                gl.u1i(vfx_prog, "u_has_tex", 1);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, tid);
            } else {
                gl.u1i(vfx_prog, "u_has_tex", 0);
            }

            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
            gl.u1i(vfx_prog, "u_cover_pass", 0);
            gl.draw_elements_u32(GL_TRIANGLES, 6);

            if f.shot.setup.has_rgb {
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                gl.color_mask(false, false, false, true);
                gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                gl.u1i(vfx_prog, "u_cover_pass", 1);
                gl.draw_elements_u32(GL_TRIANGLES, 6);
                gl.color_mask(true, true, true, true);
            }
        }
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
    }
    Ok(())
}

/// Projection near of this frame, the `u_view_near` the scene VS used.
fn gl_near(f: &FrameCtx) -> f32 {
    let view = &f.input.view;
    f.gl.depth_mode().near(view.near, view.range[1])
}

pub(super) fn depth_source(f: &FrameCtx) -> DepthSource {
    DepthSource {
        tex: f.targets.scene_depth,
        w: f.shot.setup.sw,
        h: f.shot.setup.sh,
        near: gl_near(f),
        ortho: f.input.view.ortho,
    }
}

/// 9b. Registered extension PostVfx passes (e.g. volumetric smoke/refraction/schlieren);
/// opted-in passes draw at `volumetric_scale` and are bilateral-upsampled over the scene.
pub(super) fn ext_post_vfx(
    f: &FrameCtx,
    ext_view: &crate::ext::RenderViewUniforms,
    depth_src: &DepthSource,
) {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let sw = f.shot.setup.sw;
    let ext_payload = |idx: usize| {
        input
            .ext_frames
            .get(idx)
            .map(|b| (&**b) as &dyn std::any::Any)
    };
    let mut reduced = Vec::new();
    for (idx, pass) in f.shot.ext_passes.iter().enumerate() {
        if pass.stage() == crate::ext::RenderStage::PostVfx {
            if f.shot.vol_ext.is_some() && pass.supports_reduced_res() {
                reduced.push(idx);
            } else {
                pass.draw(gl, ext_view, ext_payload(idx), f.empty_vao);
            }
        }
    }
    if let Some(vt) = f.shot.vol_ext.as_ref().filter(|_| !reduced.is_empty()) {
        vt.begin(gl, depth_src, f.empty_vao);
        let low_view = crate::ext::RenderViewUniforms {
            width: vt.low_w,
            height: vt.low_h,
            focal: ext_view.focal * vt.low_w as f32 / sw as f32,
            ..*ext_view
        };
        for idx in reduced {
            f.shot.ext_passes[idx].draw(gl, &low_view, ext_payload(idx), f.empty_vao);
        }
        vt.composite(gl, targets.scene_fbo, depth_src, f.empty_vao);
        gl.draw_buffers(&[
            GL_COLOR_ATTACHMENT0,
            GL_COLOR_ATTACHMENT1,
            GL_COLOR_ATTACHMENT2,
            GL_COLOR_ATTACHMENT3,
            GL_COLOR_ATTACHMENT4,
            GL_COLOR_ATTACHMENT5,
        ]);
    }
}
