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

/// 7b. 2.5D fluid sheets and gas volumes (after opaque + blend geometry, before ghosts & VFX)
pub(super) fn fluid_pass(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    if !input.fluids.is_empty() {
        let fluid_prog = progs.fluid(gl)?;
        gl.use_program(fluid_prog);
        f.set_view_uniforms(fluid_prog);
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
            if (!fl.volumetric && (fl.verts.is_empty() || fl.indices.is_empty()))
                || fl.gas_n == 0
                || fl.gas_rg.len() != fl.gas_n.saturating_mul(fl.gas_n)
            {
                continue;
            }
            gl.active_texture(2);
            gl.bind_texture(GL_TEXTURE_2D, f.shot.fluid_tex);
            // A single linear texture for either the four vertical masses or
            // the legacy density/height pair. No separate 3D optical grid.
            let bands = fl
                .bands
                .as_ref()
                .filter(|b| fl.volumetric && b.len() == fl.gas_rg.len());
            let (format, channels, data) = if let Some(b) = bands {
                (GL_RGBA32F, GL_RGBA, b.as_ptr().cast())
            } else {
                (GL_RG32F, GL_RG, fl.gas_rg.as_ptr().cast())
            };
            // SAFETY: The length checks above guarantee gas_n squared RG or RGBA float vectors.
            unsafe {
                gl.tex_image_2d(
                    GL_TEXTURE_2D,
                    0,
                    format,
                    fl.gas_n,
                    fl.gas_n,
                    channels,
                    GL_FLOAT,
                    data,
                );
            }

            gl.u1i(fluid_prog, "u_volume", i32::from(fl.volumetric));
            if fl.volumetric {
                // Clip the ray to nonempty columns plus the linear filter footprint.
                let cell = fl.size_m / fl.gas_n as f32;
                let centres = fl.band_centres;
                let sigma = if bands.is_some() {
                    0.5 * (centres[2] - centres[1])
                } else {
                    cell.max(centres[0].abs() * 0.45)
                };
                let mut lo = [fl.gas_n; 2];
                let mut hi = [0; 2];
                let mut top = 0.0_f32;
                for (z, row) in fl.gas_rg.chunks_exact(fl.gas_n).enumerate() {
                    for (x, &[mass, moment]) in row.iter().enumerate() {
                        if mass > 0.0 {
                            lo = [lo[0].min(x), lo[1].min(z)];
                            hi = [hi[0].max(x), hi[1].max(z)];
                            top = top.max(moment / mass);
                        }
                    }
                }
                if lo[0] == fl.gas_n {
                    continue;
                }
                let left = lo.map(|i| i.saturating_sub(1) as f32 * cell);
                let right = hi.map(|i| (i + 2).min(fl.gas_n) as f32 * cell);
                gl.u4f(
                    fluid_prog,
                    "u_band_centres",
                    if bands.is_some() { centres } else { [0.; 4] },
                );
                if bands.is_some() {
                    top = centres[0].max(centres[3]);
                }
                gl.u3f(fluid_prog, "u_gas_min", [left[0], 0., left[1]]);
                gl.u3f(
                    fluid_prog,
                    "u_gas_max",
                    [right[0], top + 3.0 * sigma, right[1]],
                );
                gl.u2f(fluid_prog, "u_window", fl.window_xz);
                gl.u2f(fluid_prog, "u_column", [fl.size_m, sigma]);
                let l = &input.lights;
                gl.u3f(fluid_prog, "u_gas_dir", l.dir[0]);
                gl.u3f(
                    fluid_prog,
                    "u_gas_key",
                    l.color[0].map(|c| c * l.intensity[0]),
                );
                gl.u3f(fluid_prog, "u_gas_ambient", l.ambient);
                gl.bind_vao(f.empty_vao);
            } else {
                gl.bind_vao(f.dyn_vao);
                gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
                gl.buffer_data_slice(GL_ARRAY_BUFFER, &fl.verts, GL_STREAM_DRAW);
                gl.vertex_attrib_f32(0, 3, 20, 0);
                gl.vertex_attrib_f32(1, 2, 20, 12);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, f.dyn_ebo);
                gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &fl.indices, GL_STREAM_DRAW);
            }
            let draw = || {
                if fl.volumetric {
                    gl.draw_arrays(GL_TRIANGLES, 0, 3);
                } else {
                    gl.draw_elements_u32(GL_TRIANGLES, fl.indices.len() as i32);
                }
            };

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
            draw();

            if f.shot.setup.has_rgb {
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                gl.color_mask(false, false, false, true);
                gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                gl.u1i(fluid_prog, "u_cover_pass", 1);
                draw();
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
    if !input.ghosts.is_empty() {
        let ghost_prog = progs.ghost(gl)?;
        gl.use_program(ghost_prog);
        f.set_view_uniforms(ghost_prog);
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

/// One `VFX_VS` vertex: a quad corner and every value of its quad (attribute location = field order).
#[repr(C)]
#[derive(Clone, Copy)]
struct VfxVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    /// kind, add, seed, `VFX_*` flags (lit 1, cracks 2, flipbook 4, premul 8)
    ints: [u32; 4],
    /// streak_r, erosion, ink_edge, noise
    shape: [f32; 4],
    /// colors[0], age
    color0: [f32; 4],
    /// colors[1], soft_depth
    color1: [f32; 4],
    /// alpha, longitudinal
    ramp: [f32; 4],
    /// edge rgb, 1 when the quad has an edge
    edge: [f32; 4],
    /// beam core, beam scroll, occlusion, tail_fade
    fx: [f32; 4],
    /// flipbook cell rect
    cell: [f32; 4],
    /// next cell origin, cell mix, crack radius / cell_m
    cell_next: [f32; 4],
    /// wrap, curvature, bump, scatter
    lit: [f32; 4],
    /// right axis, scatter_g
    axis_r: [f32; 4],
    /// up axis, crack width
    axis_u: [f32; 4],
    /// emission, crack radial
    emission: [f32; 4],
}

/// Points `vao`'s attributes at `vbo` laid out as `VfxVertex`; once per GL context.
pub(super) fn vfx_vertex_layout(gl: &Gl, vao: GLuint, vbo: GLuint) {
    use std::mem::offset_of;
    const STRIDE: GLsizei = std::mem::size_of::<VfxVertex>() as GLsizei;
    gl.bind_vao(vao);
    gl.bind_buffer(GL_ARRAY_BUFFER, vbo);
    gl.vertex_attrib_f32(0, 3, STRIDE, offset_of!(VfxVertex, pos));
    gl.vertex_attrib_f32(1, 2, STRIDE, offset_of!(VfxVertex, uv));
    gl.vertex_attrib_u32(2, 4, STRIDE, offset_of!(VfxVertex, ints));
    let vec4s = [
        offset_of!(VfxVertex, shape),
        offset_of!(VfxVertex, color0),
        offset_of!(VfxVertex, color1),
        offset_of!(VfxVertex, ramp),
        offset_of!(VfxVertex, edge),
        offset_of!(VfxVertex, fx),
        offset_of!(VfxVertex, cell),
        offset_of!(VfxVertex, cell_next),
        offset_of!(VfxVertex, lit),
        offset_of!(VfxVertex, axis_r),
        offset_of!(VfxVertex, axis_u),
        offset_of!(VfxVertex, emission),
    ];
    for (loc, offset) in (3..).zip(vec4s) {
        gl.vertex_attrib_f32(loc, 4, STRIDE, offset);
    }
    gl.bind_vao(0);
}

/// The two triangles (0, 1, 2), (0, 2, 3) of a quad, each vertex carrying the quad's values.
fn vfx_vertices(q: &GpuVfxQuad) -> [VfxVertex; 6] {
    let flags = u32::from(q.lit.is_some())
        | u32::from(q.cracks.is_some()) << 1
        | u32::from(q.cell.is_some()) << 2
        | u32::from(q.occlusion.is_some()) << 3;
    let [wrap, curvature, bump, scatter, scatter_g] = q.lit.unwrap_or_default();
    let [crack_k, crack_width, crack_radial] = q
        .cracks
        .map_or([0.0; 3], |[radius, cell_m, width, radial]| {
            [radius / cell_m, width, radial]
        });
    let (cell, next, cell_mix) = q.cell.unwrap_or_default();
    let [r, u] = q.axes;
    let [c0, c1] = q.colors;
    let e = q.edge_color.unwrap_or_default();
    let m = q.emission;
    let quad = VfxVertex {
        pos: [0.0; 3],
        uv: [0.0; 2],
        ints: [q.kind_id.cast_unsigned(), u32::from(q.add), q.seed, flags],
        shape: [q.streak_r, q.erosion, q.ink_edge, q.noise],
        color0: [c0[0], c0[1], c0[2], q.age],
        color1: [c1[0], c1[1], c1[2], q.soft_depth],
        ramp: [q.alpha[0], q.alpha[1], q.longitudinal[0], q.longitudinal[1]],
        edge: [
            e[0],
            e[1],
            e[2],
            if q.edge_color.is_some() { 1.0 } else { 0.0 },
        ],
        fx: [
            q.beam[0],
            q.beam[1],
            q.occlusion.unwrap_or(1.0),
            q.tail_fade,
        ],
        cell,
        cell_next: [next[0], next[1], cell_mix, crack_k],
        lit: [wrap, curvature, bump, scatter],
        axis_r: [r[0], r[1], r[2], scatter_g],
        axis_u: [u[0], u[1], u[2], crack_width],
        emission: [m[0], m[1], m[2], crack_radial],
    };
    [0, 1, 2, 0, 2, 3].map(|corner| VfxVertex {
        pos: q.points[corner],
        uv: q.uv[corner],
        ..quad
    })
}

/// A quad needs `VfxProgram::Full` when it uses any of its features.
fn needs_full(q: &GpuVfxQuad) -> bool {
    q.lit.is_some()
        || q.cracks.is_some()
        || q.cell.is_some()
        || q.occlusion.is_some()
        || q.tail_fade != 0.0
        || q.beam != [0.0; 2]
        || q.emission != [0.0; 3]
}

/// 9. VFX Quads Pass: one vertex buffer per frame and one draw per run of quads with the same
///    texture (and, on `measure` frames, the same emitter), in quad order, so every target sees the
///    primitives of a draw per quad. Returns each `measure` run's `GL_SAMPLES_PASSED` query and emitter.
pub(super) fn vfx_pass(
    f: &FrameCtx,
    progs: &mut Programs,
    pool: &mut Vec<GLuint>,
) -> R<Vec<(GLuint, u32)>> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let quads = &input.vfx_quads;
    if quads.is_empty() {
        return Ok(Vec::new());
    }
    let program = if quads.iter().any(needs_full) {
        shaders::VfxProgram::Full
    } else {
        shaders::VfxProgram::Base
    };
    let vfx_prog = progs.vfx(gl, program)?;
    gl.disable(GL_CULL_FACE);
    gl.disable(GL_DEPTH_TEST);
    gl.depth_mask(false);
    gl.enable(GL_BLEND);
    gl.blend_equation(GL_FUNC_ADD);
    gl.use_program(vfx_prog);
    match program {
        shaders::VfxProgram::Base => f.set_view_uniforms(vfx_prog),
        shaders::VfxProgram::Full => {
            f.bind_lighting(vfx_prog);
            gl.u1i(vfx_prog, "u_dir_shadow_tex", 3);
            gl.u1i(vfx_prog, "u_env_tex", 4);
            gl.u1i(vfx_prog, "u_local_shadow_tex", 5);
            gl.active_texture(3);
            gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
            gl.active_texture(4);
            gl.bind_texture(GL_TEXTURE_2D, f.shot.env_tex);
            gl.active_texture(5);
            gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
        }
    }
    gl.u1i(vfx_prog, "u_scene_rt1", 0);
    gl.u1i(vfx_prog, "u_scene_rt2", 1);
    gl.u1i(vfx_prog, "u_tex", 2);
    gl.active_texture(0);
    gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
    gl.active_texture(1);
    gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

    let verts: Vec<VfxVertex> = quads.iter().flat_map(vfx_vertices).collect();
    gl.bind_vao(f.vfx_vao);
    gl.bind_buffer(GL_ARRAY_BUFFER, f.vfx_vbo);
    gl.buffer_data_slice(GL_ARRAY_BUFFER, &verts, GL_STREAM_DRAW);

    // a texture index without an uploaded texture draws untextured, as with a uniform per quad
    let key = |q: &GpuVfxQuad| {
        (
            q.tex_idx.and_then(|t| f.shot.vfx_tex.get(&t).copied()),
            input.measure.then_some(q.emitter),
        )
    };
    let mut runs = Vec::new(); // (first vertex, vertex count, texture, emitter)
    let mut first = 0;
    for run in quads.chunk_by(|a, b| key(a) == key(b)) {
        let (tex, emitter) = key(&run[0]);
        let count = 6 * run.len();
        runs.push((first as GLint, count as GLsizei, tex, emitter));
        first += count;
    }
    let bind_tex = |tex: Option<GLuint>| match tex {
        Some(id) => {
            gl.u1i(vfx_prog, "u_has_tex", 1);
            gl.active_texture(2);
            gl.bind_texture(GL_TEXTURE_2D, id);
        }
        None => gl.u1i(vfx_prog, "u_has_tex", 0),
    };

    let mut frags = Vec::new();
    gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
    gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
    gl.u1i(vfx_prog, "u_cover_pass", 0);
    for &(first, count, tex, emitter) in &runs {
        bind_tex(tex);
        let Some(emitter) = emitter else {
            gl.draw_arrays(GL_TRIANGLES, first, count);
            continue;
        };
        let query = pool.pop().unwrap_or_else(|| gl.gen_query());
        gl.begin_query(GL_SAMPLES_PASSED, query);
        gl.draw_arrays(GL_TRIANGLES, first, count);
        gl.end_query(GL_SAMPLES_PASSED);
        frags.push((query, emitter));
    }
    if f.shot.setup.has_rgb {
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
        gl.color_mask(false, false, false, true);
        gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
        gl.u1i(vfx_prog, "u_cover_pass", 1);
        for &(first, count, tex, _) in &runs {
            bind_tex(tex);
            gl.draw_arrays(GL_TRIANGLES, first, count);
        }
        gl.color_mask(true, true, true, true);
    }
    gl.disable(GL_BLEND);
    gl.depth_mask(true);
    // the passes after this one found dyn_vao and dyn_vbo bound when the quads were drawn through them
    gl.bind_vao(f.dyn_vao);
    gl.bind_buffer(GL_ARRAY_BUFFER, f.dyn_vbo);
    Ok(frags)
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
