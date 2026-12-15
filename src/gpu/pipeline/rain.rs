//! Rain shelter map: top-down depth of the opaque casters, sampled by `rain.glsl` (`ff_exposure`).
//! Redrawn only when a caster changes, so a static shot draws it once whatever the camera does.
use super::*;

/// Units 0-10 belong to the geometry passes (10 = planar reflection).
const UNIT: u32 = 11;
// shortcut: one map spans every caster, 2.5 cm texels at 100 m; fit it to the view for larger sets
const SIZE: usize = 4096;
/// `GpuFinishDesc::shader_id` of the rain film that `surface_rain` generates.
const RAIN_FILM: u8 = 17;

#[derive(Clone, Copy)]
pub(super) struct RainMap {
    fbo: GLuint,
    tex: GLuint,
    key: u64,
    /// Origin-relative (x, z, y) lower bound, like `u_origin_lo` of the shadow programs.
    lo: [f32; 3],
    scale: [f32; 2],
    span: f32,
}

impl RainMap {
    pub(super) fn destroy(self, gl: &Gl) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.tex);
    }
}

/// An opaque mesh of the frame: index in `GpuFrameInput::meshes`, the mesh, its alpha cutoff.
type Caster<'a> = (usize, &'a GpuMeshFrame, f32);

/// Stream geometry and rain share one scan. A normal-only change updates the VBO
/// but does not invalidate the overhead map.
pub(super) fn vertex_keys(data: &[[f32; 6]]) -> [u64; 2] {
    let mut keys = [data.len() as u64; 2];
    for p in data {
        for (h, v) in keys.iter_mut().zip(p.as_chunks::<3>().0) {
            let xy = u64::from(v[0].to_bits()) | u64::from(v[1].to_bits()) << 32;
            let z = u64::from(v[2].to_bits()) ^ 0xe703_7ed1_a0b4_28db;
            let m = u128::from(*h ^ xy ^ 0xa076_1d64_78bd_642f) * u128::from(z);
            *h = m as u64 ^ (m >> 64) as u64;
        }
    }
    keys
}

fn casters_key(origin: V, casters: &[Caster], keys: &[[u64; 2]]) -> u64 {
    let mut key = origin.a().map(f64::to_bits).to_vec();
    for (i, mf, cut) in casters {
        let m = &mf.mat_mod;
        key.push(mf.static_id as u64);
        key.push(keys[*i][0]);
        key.push(resident_cache::fingerprint_f32s(&[[
            *cut,
            m.uv_offset[0],
            m.uv_offset[1],
            m.uv_scale[0],
            m.uv_scale[1],
        ]]));
    }
    resident_cache::fingerprint_u64s(&key)
}

/// Texels per metre that keep [lo, hi] two texels inside a map of `size`.
fn fit(lo: f32, hi: f32, size: usize) -> f32 {
    (size - 4) as f32 / (hi - lo).max(0.0001)
}

fn bind_cut(gl: &Gl, prog: GLuint, shot: &ActiveShot, um: &UploadedMesh, cut: f32) {
    let paint = um.paint.as_ref().filter(|_| cut > 0.0);
    let tex = paint
        .and_then(|p| p.maps[0])
        .and_then(|m| Some((shot.gltf_tex.get(&(um.actor_idx, m.image))?.0, m.uv)));
    gl.u1f(prog, "u_alpha_cut", cut);
    gl.u4f(
        prog,
        "u_base_factor",
        paint.map_or([1.0; 4], |p| p.factor.map(|v| v as f32)),
    );
    gl.u1i(prog, "u_has_base_tex", i32::from(tex.is_some()));
    if let Some((tid, uv)) = tex {
        gl.u1i(prog, "u_base_uv_idx", uv as i32);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, tid);
    }
}

fn create(gl: &Gl, size: usize) -> R<(GLuint, GLuint)> {
    let tex = Targets::new_tex_2d(
        gl,
        GL_DEPTH_COMPONENT32F,
        size,
        size,
        GL_DEPTH_COMPONENT,
        GL_FLOAT,
        GL_NEAREST,
    );
    let fbo = gl.gen_framebuffer();
    gl.bind_framebuffer(fbo);
    gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, tex);
    gl.draw_buffers(&[GL_NONE]);
    gl.read_buffer(GL_NONE);
    if let Err(e) = gl.check_framebuffer() {
        gl.delete_framebuffer(fbo);
        gl.delete_texture(tex);
        return Err(e.into());
    }
    Ok((fbo, tex))
}

/// Brings `shot.rain` up to date; a shot without a rain film has none.
pub(super) fn shelter_pass(
    gl: &Gl,
    progs: &mut Programs,
    shot: &mut ActiveShot,
    input: &GpuFrameInput,
    slots: &mut StreamSlots,
    max_tex_size: usize,
) -> R<()> {
    let wet = shot
        .meshes
        .iter()
        .chain(shot.inst_groups.iter().flat_map(|g| &g.meshes))
        .filter_map(|m| m.paint.as_ref()?.finish)
        .any(|f| f.shader_id == RAIN_FILM && f.wetness > 0.0);
    if !wet {
        if let Some(map) = shot.rain.take() {
            map.destroy(gl);
        }
        return Ok(());
    }
    let casters: Vec<Caster> = input
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, mf)| mf.blended_indices.is_none())
        .map(|(i, mf)| {
            let paint = shot.meshes[mf.static_id].paint.as_ref();
            let cut = mf.mat_mod.alpha_cutoff;
            (
                i,
                mf,
                cut.unwrap_or_else(|| paint.map_or(0.0, |p| p.cut as f32)),
            )
        })
        .collect();
    let key = casters_key(input.origin, &casters, &slots.keys);
    if shot.rain.is_some_and(|map| map.key == key) {
        return Ok(());
    }

    // Terrain is left out: a heightfield shelters nothing, and its kilometres would cost the texels.
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut grow = |p: [f32; 3], r: f32| {
        for (i, x) in [p[0], p[2], p[1]].into_iter().enumerate() {
            lo[i] = lo[i].min(x - r);
            hi[i] = hi[i].max(x + r);
        }
    };
    for (_, mf, _) in &casters {
        for p in mf.pos_norms.iter() {
            grow([p[0], p[1], p[2]], 0.0);
        }
    }
    let origin = input.origin.a();
    for s in shot.inst_groups.iter().flat_map(|g| &g.shadow_spheres) {
        grow(
            std::array::from_fn(|i| (f64::from(s[i]) - origin[i]) as f32),
            s[3],
        );
    }
    if !lo[0].is_finite() {
        if let Some(map) = shot.rain.take() {
            map.destroy(gl);
        }
        return Ok(());
    }

    let size = SIZE.min(max_tex_size);
    let scale = [0, 1].map(|i| fit(lo[i], hi[i], size));
    let span = (hi[2] - lo[2]).max(0.0001);
    let has_instances = shot
        .inst_groups
        .iter()
        .any(|g| g.cast_shadows && g.instance_count > 0);
    let inst_prog = if has_instances {
        Some(progs.shadow_instanced(gl)?)
    } else {
        None
    };
    let (fbo, tex) = match shot.rain {
        Some(map) => (map.fbo, map.tex),
        None => create(gl, size)?,
    };

    gl.bind_framebuffer(fbo);
    gl.viewport(0, 0, size as i32, size as i32);
    gl.enable(GL_DEPTH_TEST);
    gl.depth_func(GL_LESS);
    gl.depth_mask(true);
    gl.disable(GL_CULL_FACE);
    gl.disable(GL_BLEND);
    gl.color_mask(false, false, false, false);
    gl.clear_depth(1.0);
    gl.clear(GL_DEPTH_BUFFER_BIT);

    let project = |prog: GLuint| {
        gl.use_program(prog);
        gl.u1i(prog, "u_mode", 0);
        gl.u3f(prog, "u_axis_r", [1.0, 0.0, 0.0]);
        gl.u3f(prog, "u_axis_u", [0.0, 0.0, 1.0]);
        gl.u3f(prog, "u_axis_k", [0.0, 1.0, 0.0]);
        gl.u3f(prog, "u_origin_lo", lo);
        gl.u2f(prog, "u_scale", scale);
        gl.u2f(prog, "u_size_span", [size as f32, span]);
        gl.u1i(prog, "u_base_tex", 0);
    };
    project(progs.shadow);
    for &(i, mf, cut) in &casters {
        let um = &shot.meshes[mf.static_id];
        slots.upload_pos(gl, &shot.meshes, i, mf);
        bind_cut(gl, progs.shadow, shot, um, cut);
        gl.u2f(progs.shadow, "u_uv_offset", mf.mat_mod.uv_offset);
        gl.u2f(progs.shadow, "u_uv_scale", mf.mat_mod.uv_scale);
        gl.bind_vao(um.vao);
        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
        gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
    }
    if let Some(prog) = inst_prog {
        project(prog);
        gl.u3f(prog, "u_render_origin", origin.map(|v| v as f32));
        gl.u2f(prog, "u_uv_offset", [0.0, 0.0]);
        gl.u2f(prog, "u_uv_scale", [1.0, 1.0]);
        // Wind sway is left out, or foliage would redraw the map every frame.
        gl.u4f(prog, "u_wind_params", [0.0; 4]);
        for ig in &shot.inst_groups {
            if !ig.cast_shadows || ig.instance_count == 0 {
                continue;
            }
            for um in &ig.meshes {
                let cut = um.paint.as_ref().map_or(0.0, |p| p.cut as f32);
                bind_cut(gl, prog, shot, um, cut);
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
    gl.color_mask(true, true, true, true);
    shot.rain = Some(RainMap {
        fbo,
        tex,
        key,
        lo,
        scale,
        span,
    });
    Ok(())
}

/// Uniforms and texture of `rain.glsl` for `prog`, which must be in use.
pub(super) fn bind(f: &FrameCtx, prog: GLuint) {
    let gl = f.gl;
    gl.u1f(prog, "u_rain_time", f.input.time);
    // always set: programs outlive the shot, and so do their uniforms
    gl.u1i(prog, "u_rain_tex", UNIT as i32);
    gl.u1i(prog, "u_has_rain", i32::from(f.shot.rain.is_some()));
    if let Some(map) = f.shot.rain {
        gl.u3f(prog, "u_rain_lo", map.lo);
        gl.u2f(prog, "u_rain_scale", map.scale);
        gl.u1f(prog, "u_rain_span", map.span);
        gl.active_texture(UNIT);
        gl.bind_texture(GL_TEXTURE_2D, map.tex);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(x: f32) -> GpuMeshFrame {
        GpuMeshFrame {
            static_id: 0,
            pos_norms: crate::gpu::VertexRows::new(vec![[x, 2.0, 0.0, 0.0, 1.0, 0.0]]),
            winding: 1.0,
            blended_indices: None,
            sort_depth: 0.0,
            node_offset: 0,
            mat_mod: GpuFrameMatMod {
                opacity: 1.0,
                uv_offset: [0.0; 2],
                uv_scale: [1.0; 2],
                alpha_cutoff: None,
                color: None,
                emissive: None,
                erosion: None,
                unlit: None,
                custom_uniforms: Vec::new(),
            },
            paint_override: None,
            shell_state: None,
        }
    }

    #[test]
    fn shelter_map_is_kept_until_a_caster_or_the_origin_moves() {
        let key = |m: &GpuMeshFrame, origin| {
            casters_key(origin, &[(0, m, 0.0)], &[vertex_keys(&m.pos_norms)])
        };
        let still = key(&mesh(1.0), V(0., 0., 0.));
        // the camera is no part of the key; a new frame alone keeps the map
        let mut later = mesh(1.0);
        later.sort_depth = 9.0;
        assert_eq!(still, key(&later, V(0., 0., 0.)));
        assert_ne!(still, key(&mesh(1.01), V(0., 0., 0.)));
        assert_ne!(still, key(&mesh(1.0), V(4096., 0., 0.)));
        assert_ne!(
            still,
            casters_key(
                V(0., 0., 0.),
                &[(0, &mesh(1.0), 0.5)],
                &[vertex_keys(&mesh(1.0).pos_norms)]
            )
        );
        assert_ne!(still, casters_key(V(0., 0., 0.), &[], &[]));
    }

    #[test]
    fn positions_key_sees_every_coordinate_and_vertex_but_no_normal() {
        let rest = [
            [0.0f32, 1.0, 2.0, 0.0, 1.0, 0.0],
            [3.0, 4.0, 5.0, 0.0, 1.0, 0.0],
        ];
        let positions_key = |v: &[[f32; 6]]| vertex_keys(v)[0];
        let key = positions_key(&rest);
        for v in 0..2 {
            for c in 0..6 {
                let mut moved = rest;
                moved[v][c] = f32::from_bits(moved[v][c].to_bits() + 1);
                assert_ne!(vertex_keys(&rest), vertex_keys(&moved));
                assert_eq!(
                    key == positions_key(&moved),
                    c >= 3,
                    "vertex {v}, float {c}"
                );
            }
        }
        assert_ne!(key, positions_key(&[rest[1], rest[0]]));
        assert_ne!(key, positions_key(&rest[..1]));
    }

    #[test]
    fn casters_stay_two_texels_inside_the_map() {
        let scale = fit(-3.0, 5.0, 1024);
        assert!((2.0 + (5.0 - -3.0) * scale - 1022.0).abs() < 1e-3);
        assert!(fit(1.0, 1.0, 1024).is_finite());
    }
}
