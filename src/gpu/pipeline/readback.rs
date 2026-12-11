//! Pass 12: PBO ring streaming or synchronous readback of the finished frame.
use super::*;

/// Per-emitter fragment counts of one frame's `vfx_pass` runs; the queries go back to `pool`.
fn sum_frags(gl: &Gl, pool: &mut Vec<GLuint>, frags: Vec<(GLuint, u32)>) -> Vec<u32> {
    let mut sums = Vec::new();
    for (query, emitter) in frags {
        let e = emitter as usize;
        if sums.len() <= e {
            sums.resize(e + 1, 0);
        }
        sums[e] += gl.query_result(query);
        pool.push(query);
    }
    sums
}

/// A stream frame whose PBO and queries are done (two frames on, or at the end of the shot).
pub(super) fn collect(
    gl: &Gl,
    pbos: &[GLuint; 3],
    pool: &mut Vec<GLuint>,
    (w, h): (usize, usize),
    p: PendingFrame,
) -> GpuFrameOutput {
    let mut raw = vec![0u8; w * h * 4];
    gl.bind_buffer(GL_PIXEL_PACK_BUFFER, pbos[p.pbo]);
    gl.get_buffer_sub_data(GL_PIXEL_PACK_BUFFER, 0, &mut raw);
    GpuFrameOutput {
        frame: p.frame,
        images: Vec::new(),
        hero_mask: Vec::new(),
        vfx_cover: Vec::new(),
        z_nonzero: Vec::new(),
        is_impact_flash: p.is_impact_flash,
        slots: Vec::new(),
        emitter_frags: sum_frags(gl, pool, p.frags),
        raw_rgba: Some((w, h, raw, p.measure)),
    }
}

/// 12. 3-PBO Ring Async Streaming OR Synchronous Multi-Pass Readback
pub(super) fn readback_pass(
    gl: &Gl,
    targets: &Targets,
    pbos: &[GLuint; 3],
    pool: &mut Vec<GLuint>,
    progs: &mut Programs,
    shot: &mut ActiveShot,
    input: &GpuFrameInput,
    rts: [GLuint; 6],
    frags: Vec<(GLuint, u32)>,
) -> R<Option<GpuFrameOutput>> {
    let (w, h) = (shot.setup.w, shot.setup.h);
    let is_flash = input.impact_flash.is_some();

    if shot.setup.stream_readback {
        let cur_pbo = shot.pbo_idx;
        shot.pbo_idx = (cur_pbo + 1) % 3;

        gl.bind_framebuffer(targets.out_fbo);
        gl.read_buffer(GL_COLOR_ATTACHMENT0);
        gl.bind_buffer(GL_PIXEL_PACK_BUFFER, pbos[cur_pbo]);
        gl.read_pixels_offset(w, h, GL_RGBA, GL_UNSIGNED_BYTE, 0);
        gl.flush();

        shot.pending.push_back(PendingFrame {
            frame: input.frame,
            pbo: cur_pbo,
            is_impact_flash: is_flash,
            measure: input.measure,
            frags,
        });
        let result = if shot.pending.len() >= 3
            && let Some(prev) = shot.pending.pop_front()
        {
            Some(collect(gl, pbos, pool, (w, h), prev))
        } else {
            None
        };
        gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
        return Ok(result);
    }

    // Synchronous readback (single still / png_seq / multi-AOV passes)
    let mut images = Vec::new();
    let mut hero_mask = Vec::new();
    let mut vfx_cover = Vec::new();
    let mut z_nonzero = Vec::new();
    let mut slots = Vec::new();

    if shot.setup.has_rgb {
        let mut raw = vec![0u8; w * h * 4];
        gl.bind_framebuffer(targets.out_fbo);
        gl.read_buffer(GL_COLOR_ATTACHMENT0);
        gl.read_pixels_slice(w, h, GL_RGBA, GL_UNSIGNED_BYTE, &mut raw);
        let out = unpack_readback_rgba(input.frame, w, h, &raw, is_flash, input.measure);
        hero_mask = out.hero_mask;
        vfx_cover = out.vfx_cover;
        z_nonzero = out.z_nonzero;
        slots = out.slots;
        images.extend(out.images);
    }

    for name in &shot.setup.passes {
        if name == "rgb" {
            continue;
        }
        let mode = match name.as_str() {
            "alpha" => 0,
            "depth" => 1,
            "normal" => 2,
            "mask" => 3,
            _ => continue,
        };
        let aov_prog = progs.aov_pack(gl)?;
        gl.bind_framebuffer(targets.out_fbo);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.use_program(aov_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, rts[0]);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[4]);
        gl.u1i(aov_prog, "u_rt0", 0);
        gl.u1i(aov_prog, "u_rt1", 1);
        gl.u1i(aov_prog, "u_rt4", 2);
        gl.u1i(aov_prog, "u_mode", mode);
        gl.u2f(
            aov_prog,
            "u_range",
            [input.view.range[0] as f32, input.view.range[1] as f32],
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);

        let mut rgb = vec![0u8; w * h * 3];
        gl.read_buffer(GL_COLOR_ATTACHMENT0);
        gl.read_pixels_slice(w, h, GL_RGB, GL_UNSIGNED_BYTE, &mut rgb);
        images.push((name.clone(), Image { w, h, rgb }));
    }

    Ok(Some(GpuFrameOutput {
        frame: input.frame,
        images,
        hero_mask,
        vfx_cover,
        z_nonzero,
        is_impact_flash: is_flash,
        slots,
        emitter_frags: sum_frags(gl, pool, frags),
        raw_rgba: None,
    }))
}
