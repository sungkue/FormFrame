#![allow(dead_code, clippy::too_many_arguments)]
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null;

pub type GLuint = u32;
pub type GLint = i32;
pub type GLsizei = i32;
pub type GLenum = u32;
pub type GLfloat = f32;
pub type GLdouble = f64;
pub type GLbitfield = u32;
pub type GLboolean = u8;
pub type GLsizeiptr = isize;
pub type GLintptr = isize;
pub type GLubyte = u8;

pub const GL_FALSE: GLboolean = 0;
pub const GL_TRUE: GLboolean = 1;
pub const GL_NONE: GLenum = 0;
pub const GL_NO_ERROR: GLenum = 0;

pub const GL_DEPTH_BUFFER_BIT: GLbitfield = 0x0000_0100;
pub const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;

pub const GL_TRIANGLES: GLenum = 0x0004;
pub const GL_UNSIGNED_BYTE: GLenum = 0x1401;
pub const GL_INT: GLenum = 0x1404;
pub const GL_UNSIGNED_INT: GLenum = 0x1405;
pub const GL_FLOAT: GLenum = 0x1406;

pub const GL_LESS: GLenum = 0x0201;
pub const GL_LEQUAL: GLenum = 0x0203;
pub const GL_GREATER: GLenum = 0x0204;
pub const GL_GEQUAL: GLenum = 0x0206;
pub const GL_ALWAYS: GLenum = 0x0207;

pub const GL_LOWER_LEFT: GLenum = 0x8CA1;
pub const GL_NEGATIVE_ONE_TO_ONE: GLenum = 0x935E;
pub const GL_ZERO_TO_ONE: GLenum = 0x935F;
pub const GL_EXTENSIONS: GLenum = 0x1F03;
pub const GL_NUM_EXTENSIONS: GLenum = 0x821D;

pub const GL_ZERO: GLenum = 0;
pub const GL_ONE: GLenum = 1;
pub const GL_SRC_ALPHA: GLenum = 0x0302;
pub const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const GL_ONE_MINUS_SRC_COLOR: GLenum = 0x0301;
pub const GL_FUNC_ADD: GLenum = 0x8006;

pub const GL_FRONT: GLenum = 0x0404;
pub const GL_BACK: GLenum = 0x0405;
pub const GL_CW: GLenum = 0x0900;
pub const GL_CCW: GLenum = 0x0901;

pub const GL_CULL_FACE: GLenum = 0x0B44;
pub const GL_DEPTH_TEST: GLenum = 0x0B71;
pub const GL_BLEND: GLenum = 0x0BE2;
pub const GL_SCISSOR_TEST: GLenum = 0x0C11;

const GL_PACK_ROW_LENGTH: GLenum = 0x0D02;
const GL_PACK_SKIP_ROWS: GLenum = 0x0D03;
const GL_PACK_SKIP_PIXELS: GLenum = 0x0D04;
const GL_PIXEL_PACK_BUFFER_BINDING: GLenum = 0x88ED;
pub const GL_PACK_ALIGNMENT: GLenum = 0x0D05;
pub const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
pub const GL_MAX_TEXTURE_SIZE: GLenum = 0x0D33;
pub const GL_MAX_COLOR_ATTACHMENTS: GLenum = 0x8CDF;

pub const GL_VENDOR: GLenum = 0x1F00;
pub const GL_RENDERER: GLenum = 0x1F01;
pub const GL_VERSION: GLenum = 0x1F02;

pub const GL_TEXTURE_2D: GLenum = 0x0DE1;
pub const GL_TEXTURE_2D_ARRAY: GLenum = 0x8C1A;
pub const GL_TEXTURE_3D: GLenum = 0x806F;
pub const GL_TEXTURE0: GLenum = 0x84C0;
pub const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
pub const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
pub const GL_TEXTURE_WRAP_R: GLenum = 0x8072;
pub const GL_TEXTURE_MAX_LEVEL: GLenum = 0x813D;
pub const GL_NEAREST: GLenum = 0x2600;
pub const GL_LINEAR: GLenum = 0x2601;
pub const GL_LINEAR_MIPMAP_LINEAR: GLenum = 0x2703;
const GL_TEXTURE_MAX_ANISOTROPY: GLenum = 0x84FE;
const GL_MAX_TEXTURE_MAX_ANISOTROPY: GLenum = 0x84FF;
pub const GL_REPEAT: GLenum = 0x2901;
pub const GL_CLAMP_TO_EDGE: GLenum = 0x812F;
pub const GL_CLAMP_TO_BORDER: GLenum = 0x812D;
pub const GL_MIRRORED_REPEAT: GLenum = 0x8370;

pub const GL_DEPTH_COMPONENT: GLenum = 0x1902;
pub const GL_RED: GLenum = 0x1903;
pub const GL_RG: GLenum = 0x8227;
pub const GL_RGB: GLenum = 0x1907;
pub const GL_RGBA: GLenum = 0x1908;
pub const GL_R8: GLenum = 0x8229;
pub const GL_R32F: GLenum = 0x822E;
pub const GL_RG32F: GLenum = 0x8230;
pub const GL_RGB8: GLenum = 0x8051;
pub const GL_RGBA8: GLenum = 0x8058;
pub const GL_RGBA16F: GLenum = 0x881A;
pub const GL_RGB32F: GLenum = 0x8815;
pub const GL_RGBA32F: GLenum = 0x8814;
pub const GL_DEPTH_COMPONENT24: GLenum = 0x81A6;
pub const GL_DEPTH_COMPONENT32F: GLenum = 0x8CAC;

pub const GL_ARRAY_BUFFER: GLenum = 0x8892;
pub const GL_SHADER_STORAGE_BUFFER: GLenum = 0x90D2;
const GL_COMPUTE_SHADER: GLenum = 0x91B9;
pub const GL_ELEMENT_ARRAY_BUFFER: GLenum = 0x8893;
pub const GL_PIXEL_PACK_BUFFER: GLenum = 0x88EB;
pub const GL_STATIC_DRAW: GLenum = 0x88E4;
pub const GL_DYNAMIC_DRAW: GLenum = 0x88E8;
pub const GL_STREAM_DRAW: GLenum = 0x88E0;
pub const GL_STREAM_READ: GLenum = 0x88E1;
pub const GL_READ_ONLY: GLenum = 0x88B8;

pub const GL_SAMPLES_PASSED: GLenum = 0x8914;
pub const GL_QUERY_RESULT: GLenum = 0x8866;
pub const GL_QUERY_RESULT_AVAILABLE: GLenum = 0x8867;
pub const GL_TIME_ELAPSED: GLenum = 0x88BF;

pub const GL_VERTEX_SHADER: GLenum = 0x8B31;
pub const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
pub const GL_COMPILE_STATUS: GLenum = 0x8B81;
pub const GL_LINK_STATUS: GLenum = 0x8B82;
pub const GL_INFO_LOG_LENGTH: GLenum = 0x8B84;
pub const GL_PROGRAM_BINARY_RETRIEVABLE_HINT: GLenum = 0x8257;
pub const GL_PROGRAM_BINARY_LENGTH: GLenum = 0x8741;
pub const GL_NUM_PROGRAM_BINARY_FORMATS: GLenum = 0x87FE;

pub const GL_FRAMEBUFFER: GLenum = 0x8D40;
pub const GL_READ_FRAMEBUFFER: GLenum = 0x8CA8;
pub const GL_COLOR_ATTACHMENT0: GLenum = 0x8CE0;
pub const GL_COLOR_ATTACHMENT1: GLenum = 0x8CE1;
pub const GL_COLOR_ATTACHMENT2: GLenum = 0x8CE2;
pub const GL_COLOR_ATTACHMENT3: GLenum = 0x8CE3;
pub const GL_COLOR_ATTACHMENT4: GLenum = 0x8CE4;
pub const GL_COLOR_ATTACHMENT5: GLenum = 0x8CE5;
pub const GL_DEPTH_ATTACHMENT: GLenum = 0x8D00;
pub const GL_FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;

/// Scene depth convention, fixed per GL context (`Gl::depth_mode`). Both have no far plane; the
/// scene depth buffer is D32F. GLSL side: `formframe::gpu::depth_glsl(mode)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthMode {
    /// `glClipControl(LOWER_LEFT, ZERO_TO_ONE)` during scene geometry; window depth `near / z`,
    /// cleared to 0, nearer passes `GREATER`. Relative precision ~2^-23 at any distance.
    ReversedZ,
    /// No clip control (pre-4.5 without `GL_ARB_clip_control`): window depth
    /// `1 - STANDARD_DEPTH_EPS / 2 - near / z`, cleared to 1, nearer passes `LESS`. The epsilon
    /// keeps the farthest depth below the clear value; far depth order is coarse.
    StandardInfinite,
}

/// `StandardInfinite` clip-z shrink (GLSL `ff_clip_z` uses the same literal).
pub const STANDARD_DEPTH_EPS: f32 = 0.000_000_48;

impl DepthMode {
    /// `result.depth_mode` value.
    pub fn name(self) -> &'static str {
        match self {
            Self::ReversedZ => "reversed_z",
            Self::StandardInfinite => "standard_infinite",
        }
    }
    /// Depth clear value (`FF_DEPTH_EMPTY`): no geometry.
    pub fn clear(self) -> f64 {
        match self {
            Self::ReversedZ => 0.0,
            Self::StandardInfinite => 1.0,
        }
    }
    /// Depth func that keeps the nearer fragment.
    pub fn nearer(self) -> GLenum {
        match self {
            Self::ReversedZ => GL_GREATER,
            Self::StandardInfinite => GL_LESS,
        }
    }
    /// Depth func that keeps the nearer or equally near fragment (second passes over the same depth).
    pub fn nearer_or_equal(self) -> GLenum {
        match self {
            Self::ReversedZ => GL_GEQUAL,
            Self::StandardInfinite => GL_LEQUAL,
        }
    }
    /// Projection near (`u_view_near`, `RenderViewUniforms::near`) for the view's near clip and
    /// its subject far span. Standard Z keeps near >= 0.05 past a 200 m span, since its precision
    /// is `z^2 / (near * 2^24)`; reversed Z is near-independent, so it keeps the CPU near.
    pub fn near(self, view_near: f64, subject_far: f64) -> f32 {
        let near = view_near.max(crate::render_types::NEAR);
        match self {
            Self::ReversedZ => near as f32,
            Self::StandardInfinite if subject_far > 200.0 => near.max(0.05) as f32,
            Self::StandardInfinite => near as f32,
        }
    }
    /// Window depth of view depth `vz > 0` (CPU mirror of GLSL `ff_depth_encode`).
    pub fn encode(self, vz: f32, near: f32) -> f32 {
        match self {
            Self::ReversedZ => near / vz,
            Self::StandardInfinite => 1.0 - STANDARD_DEPTH_EPS * 0.5 - near / vz,
        }
    }
    /// View depth of a non-empty window depth (CPU mirror of GLSL `ff_view_z`), e.g. after `glReadPixels`.
    pub fn view_z(self, d: f32, near: f32) -> f32 {
        match self {
            Self::ReversedZ => near / d,
            Self::StandardInfinite => near / (1.0 - STANDARD_DEPTH_EPS * 0.5 - d),
        }
    }
}

fn desktop_gl_at_least(version: &str, minimum: (u32, u32)) -> bool {
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|s| s.parse::<u32>().ok());
    matches!((parts.next(), parts.next()), (Some(Some(major)), Some(Some(minor))) if (major, minor) >= minimum)
}

/// A resolved pointer alone proves nothing on WGL.
fn clip_control_supported(version: &str, has_ext: bool, has_fn: bool) -> bool {
    has_fn && (desktop_gl_at_least(version, (4, 5)) || has_ext)
}

fn material_anisotropy(version: &str, has_ext: bool, limit: impl FnOnce() -> GLint) -> GLint {
    if has_ext || desktop_gl_at_least(version, (4, 6)) {
        limit().clamp(1, 8)
    } else {
        1
    }
}

pub struct Gl {
    has_memory_info: bool,
    material_anisotropy: GLint,
    get_error: unsafe extern "system" fn() -> GLenum,
    get_integerv: unsafe extern "system" fn(GLenum, *mut GLint),
    get_string: unsafe extern "system" fn(GLenum) -> *const GLubyte,
    flush: unsafe extern "system" fn(),
    finish: unsafe extern "system" fn(),
    viewport: unsafe extern "system" fn(GLint, GLint, GLsizei, GLsizei),
    enable: unsafe extern "system" fn(GLenum),
    disable: unsafe extern "system" fn(GLenum),
    depth_func: unsafe extern "system" fn(GLenum),
    depth_mask: unsafe extern "system" fn(GLboolean),
    blend_func_separate: unsafe extern "system" fn(GLenum, GLenum, GLenum, GLenum),
    blend_equation: unsafe extern "system" fn(GLenum),
    cull_face: unsafe extern "system" fn(GLenum),
    front_face: unsafe extern "system" fn(GLenum),
    color_mask: unsafe extern "system" fn(GLboolean, GLboolean, GLboolean, GLboolean),
    pixel_store_i: unsafe extern "system" fn(GLenum, GLint),
    clear_color: unsafe extern "system" fn(GLfloat, GLfloat, GLfloat, GLfloat),
    clear_depth: unsafe extern "system" fn(GLdouble),
    clear: unsafe extern "system" fn(GLbitfield),
    draw_arrays: unsafe extern "system" fn(GLenum, GLint, GLsizei),
    draw_elements: unsafe extern "system" fn(GLenum, GLsizei, GLenum, *const c_void),
    draw_elements_instanced:
        unsafe extern "system" fn(GLenum, GLsizei, GLenum, *const c_void, GLsizei),
    draw_buffers: unsafe extern "system" fn(GLsizei, *const GLenum),
    gen_queries: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_queries: unsafe extern "system" fn(GLsizei, *const GLuint),
    begin_query: unsafe extern "system" fn(GLenum, GLuint),
    end_query: unsafe extern "system" fn(GLenum),
    get_query_object_uiv: unsafe extern "system" fn(GLuint, GLenum, *mut GLuint),
    gen_buffers: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_buffers: unsafe extern "system" fn(GLsizei, *const GLuint),
    bind_buffer: unsafe extern "system" fn(GLenum, GLuint),
    bind_buffer_base: Option<unsafe extern "system" fn(GLenum, GLuint, GLuint)>,
    dispatch_compute: Option<unsafe extern "system" fn(GLuint, GLuint, GLuint)>,
    bind_image_texture:
        Option<unsafe extern "system" fn(GLuint, GLuint, GLint, GLboolean, GLint, GLenum, GLenum)>,
    get_integer_i_v: Option<unsafe extern "system" fn(GLenum, GLuint, *mut GLint)>,
    memory_barrier: Option<unsafe extern "system" fn(GLbitfield)>,
    buffer_data: unsafe extern "system" fn(GLenum, GLsizeiptr, *const c_void, GLenum),
    buffer_sub_data: unsafe extern "system" fn(GLenum, GLintptr, GLsizeiptr, *const c_void),
    get_buffer_sub_data: unsafe extern "system" fn(GLenum, GLintptr, GLsizeiptr, *mut c_void),
    gen_vertex_arrays: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_vertex_arrays: unsafe extern "system" fn(GLsizei, *const GLuint),
    bind_vertex_array: unsafe extern "system" fn(GLuint),
    vertex_attrib_pointer:
        unsafe extern "system" fn(GLuint, GLint, GLenum, GLboolean, GLsizei, *const c_void),
    vertex_attrib_i_pointer:
        unsafe extern "system" fn(GLuint, GLint, GLenum, GLsizei, *const c_void),
    vertex_attrib_4f: unsafe extern "system" fn(GLuint, GLfloat, GLfloat, GLfloat, GLfloat),
    vertex_attrib_divisor: unsafe extern "system" fn(GLuint, GLuint),
    enable_vertex_attrib_array: unsafe extern "system" fn(GLuint),
    create_shader: unsafe extern "system" fn(GLenum) -> GLuint,
    delete_shader: unsafe extern "system" fn(GLuint),
    shader_source: unsafe extern "system" fn(GLuint, GLsizei, *const *const c_char, *const GLint),
    compile_shader: unsafe extern "system" fn(GLuint),
    get_shader_iv: unsafe extern "system" fn(GLuint, GLenum, *mut GLint),
    get_shader_info_log: unsafe extern "system" fn(GLuint, GLsizei, *mut GLsizei, *mut c_char),
    create_program: unsafe extern "system" fn() -> GLuint,
    delete_program: unsafe extern "system" fn(GLuint),
    attach_shader: unsafe extern "system" fn(GLuint, GLuint),
    link_program: unsafe extern "system" fn(GLuint),
    get_program_iv: unsafe extern "system" fn(GLuint, GLenum, *mut GLint),
    get_program_info_log: unsafe extern "system" fn(GLuint, GLsizei, *mut GLsizei, *mut c_char),
    use_program: unsafe extern "system" fn(GLuint),
    get_uniform_location: unsafe extern "system" fn(GLuint, *const c_char) -> GLint,
    uniform_1i: unsafe extern "system" fn(GLint, GLint),
    uniform_1ui: unsafe extern "system" fn(GLint, GLuint),
    uniform_4i: unsafe extern "system" fn(GLint, GLint, GLint, GLint, GLint),
    uniform_1iv: unsafe extern "system" fn(GLint, GLsizei, *const GLint),
    uniform_1f: unsafe extern "system" fn(GLint, GLfloat),
    uniform_2f: unsafe extern "system" fn(GLint, GLfloat, GLfloat),
    uniform_3f: unsafe extern "system" fn(GLint, GLfloat, GLfloat, GLfloat),
    uniform_4f: unsafe extern "system" fn(GLint, GLfloat, GLfloat, GLfloat, GLfloat),
    uniform_1fv: unsafe extern "system" fn(GLint, GLsizei, *const GLfloat),
    uniform_3fv: unsafe extern "system" fn(GLint, GLsizei, *const GLfloat),
    uniform_4fv: unsafe extern "system" fn(GLint, GLsizei, *const GLfloat),
    uniform_matrix_4fv: unsafe extern "system" fn(GLint, GLsizei, GLboolean, *const GLfloat),
    gen_textures: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_textures: unsafe extern "system" fn(GLsizei, *const GLuint),
    active_texture: unsafe extern "system" fn(GLenum),
    bind_texture: unsafe extern "system" fn(GLenum, GLuint),
    copy_tex_image_2d:
        unsafe extern "system" fn(GLenum, GLint, GLenum, GLint, GLint, GLsizei, GLsizei, GLint),
    tex_image_2d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLint,
        GLenum,
        GLenum,
        *const c_void,
    ),
    tex_sub_image_2d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLenum,
        GLenum,
        *const c_void,
    ),
    tex_image_3d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLsizei,
        GLint,
        GLenum,
        GLenum,
        *const c_void,
    ),
    tex_sub_image_3d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLsizei,
        GLenum,
        GLenum,
        *const c_void,
    ),
    tex_parameter_i: unsafe extern "system" fn(GLenum, GLenum, GLint),
    tex_parameter_f: unsafe extern "system" fn(GLenum, GLenum, GLfloat),
    generate_mipmap: unsafe extern "system" fn(GLenum),
    gen_framebuffers: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_framebuffers: unsafe extern "system" fn(GLsizei, *const GLuint),
    bind_framebuffer: unsafe extern "system" fn(GLenum, GLuint),
    framebuffer_texture_2d: unsafe extern "system" fn(GLenum, GLenum, GLenum, GLuint, GLint),
    framebuffer_texture_layer: unsafe extern "system" fn(GLenum, GLenum, GLuint, GLint, GLint),
    check_framebuffer_status: unsafe extern "system" fn(GLenum) -> GLenum,
    read_buffer: unsafe extern "system" fn(GLenum),
    read_pixels:
        unsafe extern "system" fn(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *mut c_void),
    // GL 4.1 / ARB_get_program_binary: optional so pre-4.1 contexts still load.
    get_program_binary:
        Option<unsafe extern "system" fn(GLuint, GLsizei, *mut GLsizei, *mut GLenum, *mut c_void)>,
    program_binary: Option<unsafe extern "system" fn(GLuint, GLenum, *const c_void, GLsizei)>,
    program_parameter_i: Option<unsafe extern "system" fn(GLuint, GLenum, GLint)>,
    get_stringi: Option<unsafe extern "system" fn(GLenum, GLuint) -> *const GLubyte>,
    /// GL 4.5 / ARB_clip_control; `Some` exactly when the context runs `DepthMode::ReversedZ`.
    clip_control: Option<unsafe extern "system" fn(GLenum, GLenum)>,
    uniform_cache: RefCell<HashMap<(GLuint, &'static str), GLint>>,
    dyn_uniform_cache: RefCell<HashMap<(GLuint, String), GLint>>,
    shader_cache: RefCell<crate::gpu::shader_cache::ShaderCache>,
}

// glGetIntegerv takes no output length. Only scalar states can use a single slot.
fn scalar_state(pname: GLenum) -> bool {
    matches!(
        pname,
        GL_MAX_TEXTURE_SIZE | GL_MAX_COLOR_ATTACHMENTS | GL_NUM_EXTENSIONS
        | GL_MAX_TEXTURE_MAX_ANISOTROPY | GL_NUM_PROGRAM_BINARY_FORMATS
        | GL_PACK_ALIGNMENT | GL_PACK_ROW_LENGTH | GL_PACK_SKIP_ROWS | GL_PACK_SKIP_PIXELS
        | GL_UNPACK_ALIGNMENT | GL_PIXEL_PACK_BUFFER_BINDING
        | GL_CULL_FACE | GL_DEPTH_TEST | GL_BLEND | GL_SCISSOR_TEST
        | 0x0B72 | 0x0B74 | 0x0C02 // depth mask, depth function, read buffer
        | 0x8069 | 0x806A | 0x8073 | 0x84E0 // texture bindings, 3D size limit, active texture
        | 0x821B | 0x821C // major and minor version
        | 0x8824
            ..=0x8834 // max draw buffers and draw buffers 0..15
        | 0x8894 | 0x88EF | 0x8B49 // array/unpack bindings, fragment uniform limit
        | 0x9047 | 0x9049 // NVX memory
        | 0x90DB | 0x90DD | 0x90DE // shader storage limits
    )
}

// The last row has no trailing padding. Skip and row-length overrides are rejected at the call.
fn readback_bytes(
    w: usize,
    h: usize,
    format: GLenum,
    ty: GLenum,
    alignment: GLint,
) -> Option<usize> {
    let channels = match format {
        GL_RED | GL_DEPTH_COMPONENT => 1,
        GL_RG => 2,
        GL_RGB => 3,
        GL_RGBA => 4,
        _ => return None,
    };
    let bytes = match ty {
        GL_UNSIGNED_BYTE => 1,
        GL_INT | GL_UNSIGNED_INT | GL_FLOAT => 4,
        _ => return None,
    };
    if !matches!(alignment, 1 | 2 | 4 | 8) || w > GLsizei::MAX as usize || h > GLsizei::MAX as usize
    {
        return None;
    }
    if h == 0 {
        return Some(0);
    }
    let row = w.checked_mul(channels * bytes)?;
    let stride = row.checked_next_multiple_of(alignment as usize)?;
    stride.checked_mul(h - 1)?.checked_add(row)
}

impl Gl {
    /// # Safety
    /// `get_proc` must return valid, non-aliasing OpenGL function pointers matching each symbol's ABI.
    pub(crate) unsafe fn load(
        mut get_proc: impl FnMut(&str) -> *const c_void,
    ) -> Result<Self, String> {
        unsafe fn sym<T: Copy>(
            get_proc: &mut impl FnMut(&str) -> *const c_void,
            name: &str,
        ) -> Result<T, String> {
            let ptr = get_proc(name);
            if ptr.is_null() {
                return Err(format!("missing OpenGL symbol: {name}"));
            }
            // SAFETY: The resolver contract gives a non-null function pointer with the exact ABI of T.
            Ok(unsafe { std::mem::transmute_copy(&ptr) })
        }
        unsafe fn opt_sym<T: Copy>(
            get_proc: &mut impl FnMut(&str) -> *const c_void,
            name: &str,
        ) -> Option<T> {
            let ptr = get_proc(name);
            // SAFETY: Only non-null addresses are cast to the matching function type supplied by the loader.
            (!ptr.is_null()).then(|| unsafe { std::mem::transmute_copy(&ptr) })
        }
        // SAFETY: Each symbol is paired with its GL prototype and resolved for the current context.
        let mut gl = unsafe {
            Self {
                get_error: sym(&mut get_proc, "glGetError")?,
                get_integerv: sym(&mut get_proc, "glGetIntegerv")?,
                get_string: sym(&mut get_proc, "glGetString")?,
                flush: sym(&mut get_proc, "glFlush")?,
                finish: sym(&mut get_proc, "glFinish")?,
                viewport: sym(&mut get_proc, "glViewport")?,
                enable: sym(&mut get_proc, "glEnable")?,
                disable: sym(&mut get_proc, "glDisable")?,
                depth_func: sym(&mut get_proc, "glDepthFunc")?,
                depth_mask: sym(&mut get_proc, "glDepthMask")?,
                blend_func_separate: sym(&mut get_proc, "glBlendFuncSeparate")?,
                blend_equation: sym(&mut get_proc, "glBlendEquation")?,
                cull_face: sym(&mut get_proc, "glCullFace")?,
                front_face: sym(&mut get_proc, "glFrontFace")?,
                color_mask: sym(&mut get_proc, "glColorMask")?,
                pixel_store_i: sym(&mut get_proc, "glPixelStorei")?,
                clear_color: sym(&mut get_proc, "glClearColor")?,
                clear_depth: sym(&mut get_proc, "glClearDepth")?,
                clear: sym(&mut get_proc, "glClear")?,
                draw_arrays: sym(&mut get_proc, "glDrawArrays")?,
                draw_elements: sym(&mut get_proc, "glDrawElements")?,
                draw_elements_instanced: sym(&mut get_proc, "glDrawElementsInstanced")?,
                draw_buffers: sym(&mut get_proc, "glDrawBuffers")?,
                gen_queries: sym(&mut get_proc, "glGenQueries")?,
                delete_queries: sym(&mut get_proc, "glDeleteQueries")?,
                begin_query: sym(&mut get_proc, "glBeginQuery")?,
                end_query: sym(&mut get_proc, "glEndQuery")?,
                get_query_object_uiv: sym(&mut get_proc, "glGetQueryObjectuiv")?,
                gen_buffers: sym(&mut get_proc, "glGenBuffers")?,
                delete_buffers: sym(&mut get_proc, "glDeleteBuffers")?,
                bind_buffer: sym(&mut get_proc, "glBindBuffer")?,
                bind_buffer_base: opt_sym(&mut get_proc, "glBindBufferBase"),
                dispatch_compute: opt_sym(&mut get_proc, "glDispatchCompute"),
                bind_image_texture: opt_sym(&mut get_proc, "glBindImageTexture"),
                get_integer_i_v: opt_sym(&mut get_proc, "glGetIntegeri_v"),
                memory_barrier: opt_sym(&mut get_proc, "glMemoryBarrier"),
                buffer_data: sym(&mut get_proc, "glBufferData")?,
                buffer_sub_data: sym(&mut get_proc, "glBufferSubData")?,
                get_buffer_sub_data: sym(&mut get_proc, "glGetBufferSubData")?,
                gen_vertex_arrays: sym(&mut get_proc, "glGenVertexArrays")?,
                delete_vertex_arrays: sym(&mut get_proc, "glDeleteVertexArrays")?,
                bind_vertex_array: sym(&mut get_proc, "glBindVertexArray")?,
                vertex_attrib_pointer: sym(&mut get_proc, "glVertexAttribPointer")?,
                vertex_attrib_i_pointer: sym(&mut get_proc, "glVertexAttribIPointer")?,
                vertex_attrib_4f: sym(&mut get_proc, "glVertexAttrib4f")?,
                vertex_attrib_divisor: sym(&mut get_proc, "glVertexAttribDivisor")?,
                enable_vertex_attrib_array: sym(&mut get_proc, "glEnableVertexAttribArray")?,
                create_shader: sym(&mut get_proc, "glCreateShader")?,
                delete_shader: sym(&mut get_proc, "glDeleteShader")?,
                shader_source: sym(&mut get_proc, "glShaderSource")?,
                compile_shader: sym(&mut get_proc, "glCompileShader")?,
                get_shader_iv: sym(&mut get_proc, "glGetShaderiv")?,
                get_shader_info_log: sym(&mut get_proc, "glGetShaderInfoLog")?,
                create_program: sym(&mut get_proc, "glCreateProgram")?,
                delete_program: sym(&mut get_proc, "glDeleteProgram")?,
                attach_shader: sym(&mut get_proc, "glAttachShader")?,
                link_program: sym(&mut get_proc, "glLinkProgram")?,
                get_program_iv: sym(&mut get_proc, "glGetProgramiv")?,
                get_program_info_log: sym(&mut get_proc, "glGetProgramInfoLog")?,
                use_program: sym(&mut get_proc, "glUseProgram")?,
                get_uniform_location: sym(&mut get_proc, "glGetUniformLocation")?,
                uniform_1i: sym(&mut get_proc, "glUniform1i")?,
                uniform_1ui: sym(&mut get_proc, "glUniform1ui")?,
                uniform_4i: sym(&mut get_proc, "glUniform4i")?,
                uniform_1iv: sym(&mut get_proc, "glUniform1iv")?,
                uniform_1f: sym(&mut get_proc, "glUniform1f")?,
                uniform_2f: sym(&mut get_proc, "glUniform2f")?,
                uniform_3f: sym(&mut get_proc, "glUniform3f")?,
                uniform_4f: sym(&mut get_proc, "glUniform4f")?,
                uniform_1fv: sym(&mut get_proc, "glUniform1fv")?,
                uniform_3fv: sym(&mut get_proc, "glUniform3fv")?,
                uniform_4fv: sym(&mut get_proc, "glUniform4fv")?,
                uniform_matrix_4fv: sym(&mut get_proc, "glUniformMatrix4fv")?,
                gen_textures: sym(&mut get_proc, "glGenTextures")?,
                delete_textures: sym(&mut get_proc, "glDeleteTextures")?,
                active_texture: sym(&mut get_proc, "glActiveTexture")?,
                bind_texture: sym(&mut get_proc, "glBindTexture")?,
                copy_tex_image_2d: sym(&mut get_proc, "glCopyTexImage2D")?,
                tex_image_2d: sym(&mut get_proc, "glTexImage2D")?,
                tex_sub_image_2d: sym(&mut get_proc, "glTexSubImage2D")?,
                tex_image_3d: sym(&mut get_proc, "glTexImage3D")?,
                tex_sub_image_3d: sym(&mut get_proc, "glTexSubImage3D")?,
                tex_parameter_i: sym(&mut get_proc, "glTexParameteri")?,
                tex_parameter_f: sym(&mut get_proc, "glTexParameterf")?,
                generate_mipmap: sym(&mut get_proc, "glGenerateMipmap")?,
                gen_framebuffers: sym(&mut get_proc, "glGenFramebuffers")?,
                delete_framebuffers: sym(&mut get_proc, "glDeleteFramebuffers")?,
                bind_framebuffer: sym(&mut get_proc, "glBindFramebuffer")?,
                framebuffer_texture_2d: sym(&mut get_proc, "glFramebufferTexture2D")?,
                framebuffer_texture_layer: sym(&mut get_proc, "glFramebufferTextureLayer")?,
                check_framebuffer_status: sym(&mut get_proc, "glCheckFramebufferStatus")?,
                read_buffer: sym(&mut get_proc, "glReadBuffer")?,
                read_pixels: sym(&mut get_proc, "glReadPixels")?,
                get_program_binary: opt_sym(&mut get_proc, "glGetProgramBinary"),
                program_binary: opt_sym(&mut get_proc, "glProgramBinary"),
                program_parameter_i: opt_sym(&mut get_proc, "glProgramParameteri"),
                get_stringi: opt_sym(&mut get_proc, "glGetStringi"),
                has_memory_info: false,
                material_anisotropy: 1,
                clip_control: opt_sym(&mut get_proc, "glClipControl"),
                uniform_cache: RefCell::new(HashMap::new()),
                dyn_uniform_cache: RefCell::new(HashMap::new()),
                shader_cache: RefCell::new(crate::gpu::shader_cache::ShaderCache::default()),
            }
        };
        let mut has_ext = false;
        let mut has_anisotropy = false;
        if let Some(f) = gl.get_stringi {
            for i in 0..gl.get_integer(GL_NUM_EXTENSIONS).max(0) as GLuint {
                // SAFETY: The index is below GL_NUM_EXTENSIONS and getStringi was resolved.
                let p = unsafe { f(GL_EXTENSIONS, i) };
                if !p.is_null() {
                    // SAFETY: GL owns the non-null NUL-terminated extension string for this context.
                    match unsafe { CStr::from_ptr(p.cast()) }.to_bytes() {
                        b"GL_ARB_clip_control" => has_ext = true,
                        b"GL_EXT_texture_filter_anisotropic"
                        | b"GL_ARB_texture_filter_anisotropic" => {
                            has_anisotropy = true;
                        }
                        b"GL_NVX_gpu_memory_info" => gl.has_memory_info = true,
                        _ => {}
                    }
                }
            }
        }
        let version = gl.get_string(GL_VERSION);
        gl.material_anisotropy = material_anisotropy(&version, has_anisotropy, || {
            gl.get_integer(GL_MAX_TEXTURE_MAX_ANISOTROPY)
        });
        if !clip_control_supported(&version, has_ext, gl.clip_control.is_some()) {
            gl.clip_control = None;
        }
        Ok(gl)
    }

    /// GL_NVX_gpu_memory_info returns dedicated and currently free video memory in KiB.
    pub fn video_memory(&self) -> Option<(usize, usize)> {
        if !self.has_memory_info {
            return None;
        }
        let dedicated = usize::try_from(self.get_integer(0x9047))
            .ok()?
            .checked_mul(1024)?;
        let free = usize::try_from(self.get_integer(0x9049))
            .ok()?
            .checked_mul(1024)?;
        (dedicated > 0).then_some((dedicated, free))
    }

    /// Scene depth convention of this context, decided once at load.
    pub fn depth_mode(&self) -> DepthMode {
        if self.clip_control.is_some() {
            DepthMode::ReversedZ
        } else {
            DepthMode::StandardInfinite
        }
    }

    /// Enters (`true`) or leaves the scene-geometry clip convention. Only `ReversedZ` changes
    /// state: clip control is global, so every other pass (shadows, overlays, `shell`) must run
    /// with it left off.
    pub fn scene_clip(&self, on: bool) {
        if let Some(f) = self.clip_control {
            let depth = if on {
                GL_ZERO_TO_ONE
            } else {
                GL_NEGATIVE_ONE_TO_ONE
            };
            // SAFETY: Clip control support was checked during load and both arguments are GL enums.
            unsafe { f(GL_LOWER_LEFT, depth) };
        }
    }

    /// Copy the currently bound read framebuffer to level zero of the bound 2D texture.
    pub fn copy_frame(&self, internal: GLenum, width: usize, height: usize) {
        // SAFETY: The bound framebuffer and destination texture are GL objects. No client pointer is read.
        unsafe {
            (self.copy_tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                internal,
                0,
                0,
                width as GLsizei,
                height as GLsizei,
                0,
            );
        }
    }
    pub fn get_error(&self) -> GLenum {
        // SAFETY: Current context supplies get_error with the loaded system ABI and by-value arguments.
        unsafe { (self.get_error)() }
    }
    /// Panics for unsupported queries, including states that return multiple values.
    pub fn get_integer(&self, pname: GLenum) -> GLint {
        assert!(
            scalar_state(pname),
            "unsupported scalar GL query {pname:#x}"
        );
        let mut val = 0;
        // SAFETY: Scalar state queries used here write one GLint into val.
        unsafe { (self.get_integerv)(pname, &mut val) };
        val
    }
    pub fn get_string(&self, pname: GLenum) -> String {
        // SAFETY: GL returns null or a context-owned NUL-terminated string copied before context teardown.
        unsafe {
            let p = (self.get_string)(pname);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p.cast()).to_string_lossy().into_owned()
            }
        }
    }
    pub fn flush(&self) {
        // SAFETY: Current context supplies flush with the loaded system ABI and by-value arguments.
        unsafe { (self.flush)() };
    }
    pub fn finish(&self) {
        // SAFETY: Current context supplies finish with the loaded system ABI and by-value arguments.
        unsafe { (self.finish)() };
    }
    pub fn viewport(&self, x: i32, y: i32, w: i32, h: i32) {
        // SAFETY: Current context supplies viewport with the loaded system ABI and by-value arguments.
        unsafe { (self.viewport)(x, y, w, h) };
    }
    pub fn enable(&self, cap: GLenum) {
        // SAFETY: Current context supplies enable with the loaded system ABI and by-value arguments.
        unsafe { (self.enable)(cap) };
    }
    pub fn disable(&self, cap: GLenum) {
        // SAFETY: Current context supplies disable with the loaded system ABI and by-value arguments.
        unsafe { (self.disable)(cap) };
    }
    pub fn depth_func(&self, func: GLenum) {
        // SAFETY: Current context supplies depth_func with the loaded system ABI and by-value arguments.
        unsafe { (self.depth_func)(func) };
    }
    pub fn depth_mask(&self, write: bool) {
        // SAFETY: Current context supplies depth_mask with the loaded system ABI and by-value arguments.
        unsafe { (self.depth_mask)(u8::from(write)) };
    }
    pub fn blend_func_separate(&self, srgb: GLenum, drgb: GLenum, sa: GLenum, da: GLenum) {
        // SAFETY: Current context supplies blend_func_separate with the loaded system ABI and by-value arguments.
        unsafe { (self.blend_func_separate)(srgb, drgb, sa, da) };
    }
    pub fn blend_equation(&self, mode: GLenum) {
        // SAFETY: Current context supplies blend_equation with the loaded system ABI and by-value arguments.
        unsafe { (self.blend_equation)(mode) };
    }
    pub fn cull_face(&self, mode: GLenum) {
        // SAFETY: Current context supplies cull_face with the loaded system ABI and by-value arguments.
        unsafe { (self.cull_face)(mode) };
    }
    pub fn front_face(&self, mode: GLenum) {
        // SAFETY: Current context supplies front_face with the loaded system ABI and by-value arguments.
        unsafe { (self.front_face)(mode) };
    }
    pub fn color_mask(&self, r: bool, g: bool, b: bool, a: bool) {
        // SAFETY: Current context supplies color_mask with the loaded system ABI and by-value arguments.
        unsafe { (self.color_mask)(u8::from(r), u8::from(g), u8::from(b), u8::from(a)) };
    }
    pub fn pixel_store_i(&self, pname: GLenum, param: GLint) {
        // SAFETY: Current context supplies pixel_store_i with the loaded system ABI and by-value arguments.
        unsafe { (self.pixel_store_i)(pname, param) };
    }
    pub fn clear_color(&self, r: f32, g: f32, b: f32, a: f32) {
        // SAFETY: Current context supplies clear_color with the loaded system ABI and by-value arguments.
        unsafe { (self.clear_color)(r, g, b, a) };
    }
    pub fn clear_depth(&self, depth: f64) {
        // SAFETY: Current context supplies clear_depth with the loaded system ABI and by-value arguments.
        unsafe { (self.clear_depth)(depth) };
    }
    pub fn clear(&self, mask: GLbitfield) {
        // SAFETY: Current context supplies clear with the loaded system ABI and by-value arguments.
        unsafe { (self.clear)(mask) };
    }
    pub fn draw_arrays(&self, mode: GLenum, first: GLint, count: GLsizei) {
        // SAFETY: Current context supplies draw_arrays with the loaded system ABI and by-value arguments.
        unsafe { (self.draw_arrays)(mode, first, count) };
    }
    pub fn draw_elements_u32(&self, mode: GLenum, count: GLsizei) {
        // SAFETY: With an element buffer bound, null denotes the first index, not client memory.
        unsafe { (self.draw_elements)(mode, count, GL_UNSIGNED_INT, null()) };
    }
    /// Draws `range` of the bound index buffer, counted in indices.
    pub fn draw_elements_range_u32(&self, mode: GLenum, range: std::ops::Range<usize>) {
        let offset = (range.start * 4) as *const c_void;
        // SAFETY: The byte offset addresses the bound element buffer in the core profile.
        unsafe { (self.draw_elements)(mode, range.len() as GLsizei, GL_UNSIGNED_INT, offset) };
    }
    pub fn draw_elements_instanced_u32(
        &self,
        mode: GLenum,
        count: GLsizei,
        instance_count: GLsizei,
    ) {
        // SAFETY: Null is byte offset zero in the bound element buffer for all instances.
        unsafe {
            (self.draw_elements_instanced)(mode, count, GL_UNSIGNED_INT, null(), instance_count)
        };
    }
    pub fn draw_buffers(&self, bufs: &[GLenum]) {
        // SAFETY: GL reads exactly the borrowed slice length of GLenum entries.
        unsafe { (self.draw_buffers)(bufs.len() as GLsizei, bufs.as_ptr()) };
    }

    pub fn gen_query(&self) -> GLuint {
        let mut id = 0;
        // SAFETY: A count of one writes a single object name to the live GLuint.
        unsafe { (self.gen_queries)(1, &mut id) };
        id
    }
    pub fn delete_query(&self, id: GLuint) {
        // SAFETY: A count of one reads only the borrowed object name.
        unsafe { (self.delete_queries)(1, &id) };
    }
    pub fn begin_query(&self, target: GLenum, id: GLuint) {
        // SAFETY: Current context supplies begin_query with the loaded system ABI and by-value arguments.
        unsafe { (self.begin_query)(target, id) };
    }
    pub fn end_query(&self, target: GLenum) {
        // SAFETY: Current context supplies end_query with the loaded system ABI and by-value arguments.
        unsafe { (self.end_query)(target) };
    }
    /// `GL_QUERY_RESULT` of an ended query; waits until the GPU has it.
    pub fn query_result(&self, id: GLuint) -> GLuint {
        let mut val = 0;
        // SAFETY: GL_QUERY_RESULT writes one GLuint into the live local.
        unsafe { (self.get_query_object_uiv)(id, GL_QUERY_RESULT, &mut val) };
        val
    }
    /// `GL_QUERY_RESULT` of an ended query if the GPU already has it; never waits.
    /// shortcut: 32-bit, so a `GL_TIME_ELAPSED` result tops out at 4.29 s; load glGetQueryObjectui64v if one pass can run longer.
    pub fn query_result_if_ready(&self, id: GLuint) -> Option<GLuint> {
        let mut ready = 0;
        // SAFETY: GL_QUERY_RESULT_AVAILABLE writes one GLuint into the live local.
        unsafe { (self.get_query_object_uiv)(id, GL_QUERY_RESULT_AVAILABLE, &mut ready) };
        (ready != 0).then(|| self.query_result(id))
    }

    pub fn gen_buffer(&self) -> GLuint {
        let mut id = 0;
        // SAFETY: A count of one writes a single object name to the live GLuint.
        unsafe { (self.gen_buffers)(1, &mut id) };
        id
    }
    pub fn delete_buffer(&self, id: GLuint) {
        if id != 0 {
            // SAFETY: A count of one reads only the borrowed object name.
            unsafe { (self.delete_buffers)(1, &id) };
        }
    }
    pub fn bind_buffer(&self, target: GLenum, id: GLuint) {
        // SAFETY: Current context supplies bind_buffer with the loaded system ABI and by-value arguments.
        unsafe { (self.bind_buffer)(target, id) };
    }
    pub fn buffer_data_empty(&self, target: GLenum, size: usize, usage: GLenum) {
        // SAFETY: A null data pointer requests allocation without a client memory read.
        unsafe { (self.buffer_data)(target, size as GLsizeiptr, null(), usage) };
    }
    pub fn buffer_data_slice<T>(&self, target: GLenum, data: &[T], usage: GLenum) {
        let bytes = std::mem::size_of_val(data);
        // SAFETY: The byte count covers exactly the slice storage, copied synchronously by GL.
        unsafe { (self.buffer_data)(target, bytes as GLsizeiptr, data.as_ptr().cast(), usage) };
    }
    pub fn buffer_sub_data_slice<T>(&self, target: GLenum, offset: usize, data: &[T]) {
        let bytes = std::mem::size_of_val(data);
        // SAFETY: The byte count comes from the borrowed slice and GL copies it before returning.
        unsafe {
            (self.buffer_sub_data)(
                target,
                offset as GLintptr,
                bytes as GLsizeiptr,
                data.as_ptr().cast(),
            )
        };
    }
    pub fn get_buffer_sub_data(&self, target: GLenum, offset: usize, dst: &mut [u8]) {
        // SAFETY: The write length is bounded by the exclusively borrowed destination slice.
        unsafe {
            (self.get_buffer_sub_data)(
                target,
                offset as GLintptr,
                dst.len() as GLsizeiptr,
                dst.as_mut_ptr().cast(),
            )
        };
    }

    pub fn gen_vao(&self) -> GLuint {
        let mut id = 0;
        // SAFETY: A count of one writes a single object name to the live GLuint.
        unsafe { (self.gen_vertex_arrays)(1, &mut id) };
        id
    }
    pub fn delete_vao(&self, id: GLuint) {
        if id != 0 {
            // SAFETY: A count of one reads only the borrowed object name.
            unsafe { (self.delete_vertex_arrays)(1, &id) };
        }
    }
    pub fn bind_vao(&self, id: GLuint) {
        // SAFETY: Current context supplies bind_vertex_array with the loaded system ABI and by-value arguments.
        unsafe { (self.bind_vertex_array)(id) };
    }
    pub fn vertex_attrib_f32(&self, idx: GLuint, size: GLint, stride: GLsizei, offset: usize) {
        // SAFETY: The core profile interprets the pointer as a byte offset in the bound vertex buffer.
        unsafe {
            (self.enable_vertex_attrib_array)(idx);
            (self.vertex_attrib_pointer)(
                idx,
                size,
                GL_FLOAT,
                GL_FALSE,
                stride,
                offset as *const c_void,
            );
        }
    }
    pub fn vertex_attrib_u32(&self, idx: GLuint, size: GLint, stride: GLsizei, offset: usize) {
        // SAFETY: The integer attribute offset refers to the bound vertex buffer, not client memory.
        unsafe {
            (self.enable_vertex_attrib_array)(idx);
            (self.vertex_attrib_i_pointer)(
                idx,
                size,
                GL_UNSIGNED_INT,
                stride,
                offset as *const c_void,
            );
        }
    }
    pub fn vertex_attrib_4f(&self, idx: GLuint, v: [GLfloat; 4]) {
        // SAFETY: Current context supplies vertex_attrib_4f with the loaded system ABI and by-value arguments.
        unsafe { (self.vertex_attrib_4f)(idx, v[0], v[1], v[2], v[3]) };
    }
    pub fn vertex_attrib_divisor(&self, idx: GLuint, divisor: GLuint) {
        // SAFETY: Current context supplies vertex_attrib_divisor with the loaded system ABI and by-value arguments.
        unsafe { (self.vertex_attrib_divisor)(idx, divisor) };
    }

    /// Cached front door: identical (driver, VS, FS) returns the resident program (see `shader_cache`).
    pub fn compile_program(&self, vs_src: &str, fs_src: &str) -> Result<GLuint, String> {
        crate::gpu::shader_cache::get_or_compile(self, vs_src, fs_src)
    }

    /// Always compiles and links from source; marks the program binary-retrievable when supported.
    pub fn compile_program_uncached(&self, vs_src: &str, fs_src: &str) -> Result<GLuint, String> {
        let vs = self.compile_shader(GL_VERTEX_SHADER, vs_src)?;
        let fs = match self.compile_shader(GL_FRAGMENT_SHADER, fs_src) {
            Ok(id) => id,
            Err(e) => {
                // SAFETY: Current context supplies delete_shader with the loaded system ABI and by-value arguments.
                unsafe { (self.delete_shader)(vs) };
                return Err(e);
            }
        };
        self.link_shaders(&[vs, fs])
    }
    pub fn supports_compute(&self) -> bool {
        self.dispatch_compute.is_some()
            && self.bind_buffer_base.is_some()
            && self.memory_barrier.is_some()
            && (self.get_integer(0x821B), self.get_integer(0x821C)) >= (4, 3)
    }
    pub fn compile_compute(&self, source: &str) -> Result<GLuint, String> {
        if !self.supports_compute() {
            return Err("OpenGL 4.3 compute unavailable".into());
        }
        self.link_shaders(&[self.compile_shader(GL_COMPUTE_SHADER, source)?])
    }
    /// Consecutive std430 bindings from zero. Writes are visible to the next dispatch and readback.
    pub fn dispatch(&self, groups: [GLuint; 3], buffers: &[GLuint]) -> Result<(), String> {
        let (Some(bind), Some(dispatch), Some(barrier)) = (
            self.bind_buffer_base,
            self.dispatch_compute,
            self.memory_barrier,
        ) else {
            return Err("OpenGL compute entry points unavailable".into());
        };
        // SAFETY: All compute symbols are present and take scalar group counts and buffer IDs.
        unsafe {
            for (i, &buffer) in buffers.iter().enumerate() {
                bind(GL_SHADER_STORAGE_BUFFER, i as GLuint, buffer);
            }
            dispatch(groups[0], groups[1], groups[2]);
            barrier(0x2000 | 0x0200); // SHADER_STORAGE | BUFFER_UPDATE
        }
        let err = self.get_error();
        if err == GL_NO_ERROR {
            Ok(())
        } else {
            Err(format!("OpenGL compute error 0x{err:04x}"))
        }
    }
    /// Write all layers of a level-zero RGBA32F volume through image unit 0.
    pub fn dispatch_volume(&self, groups: [GLuint; 3], texture: GLuint) -> Result<(), String> {
        let (Some(bind), Some(get), Some(dispatch), Some(barrier)) = (
            self.bind_image_texture,
            self.get_integer_i_v,
            self.dispatch_compute,
            self.memory_barrier,
        ) else {
            return Err("OpenGL volume compute entry points unavailable".into());
        };
        if texture == 0 {
            return Err("OpenGL volume texture is missing".into());
        }
        let check = || match self.get_error() {
            GL_NO_ERROR => Ok(()),
            err => Err(format!("OpenGL volume compute error 0x{err:04x}")),
        };
        // SAFETY: Each indexed image binding query writes one GLint. All compute symbols were resolved.
        unsafe {
            // GL_IMAGE_BINDING_NAME, LEVEL, LAYERED, LAYER, ACCESS, FORMAT
            let [name, level, layered, layer, access, format] =
                [0x8F3A, 0x8F3B, 0x8F3C, 0x8F3D, 0x8F3E, 0x906E].map(|key| {
                    let mut value = 0;
                    get(key, 0, &mut value);
                    value
                });
            check()?;
            bind(0, texture, 0, GL_TRUE, 0, 0x88B9, GL_RGBA32F); // WRITE_ONLY
            let bound = check();
            if bound.is_ok() {
                dispatch(groups[0], groups[1], groups[2]);
                barrier(0x0008 | 0x0020); // TEXTURE_FETCH | SHADER_IMAGE_ACCESS
            }
            bind(
                0,
                name as GLuint,
                level,
                layered as GLboolean,
                layer,
                access as GLenum,
                format as GLenum,
            );
            bound.and(check())
        }
    }
    fn link_shaders(&self, shaders: &[GLuint]) -> Result<GLuint, String> {
        // SAFETY: Status outputs are single integers and the log allocation covers the supplied length.
        unsafe {
            let prog = (self.create_program)();
            for &shader in shaders {
                (self.attach_shader)(prog, shader);
                (self.delete_shader)(shader);
            }
            if let Some(f) = self.program_parameter_i {
                f(prog, GL_PROGRAM_BINARY_RETRIEVABLE_HINT, GL_TRUE as GLint);
            }
            (self.link_program)(prog);
            let mut ok = 0;
            (self.get_program_iv)(prog, GL_LINK_STATUS, &mut ok);
            if ok == 0 {
                let mut len = 0;
                (self.get_program_iv)(prog, GL_INFO_LOG_LENGTH, &mut len);
                let mut buf = vec![0u8; (len.max(1)) as usize];
                let mut written = 0;
                (self.get_program_info_log)(prog, len, &mut written, buf.as_mut_ptr().cast());
                (self.delete_program)(prog);
                let msg = String::from_utf8_lossy(&buf[..written.max(0) as usize]);
                return Err(format!("GL program link failed: {msg}"));
            }
            Ok(prog)
        }
    }
    fn compile_shader(&self, kind: GLenum, src: &str) -> Result<GLuint, String> {
        let c_src = CString::new(src).map_err(|_| "NUL byte in GLSL source".to_string())?;
        // SAFETY: The CString lives through the source copy and the log buffer covers log_len bytes.
        unsafe {
            let sh = (self.create_shader)(kind);
            let ptr = c_src.as_ptr();
            let len = src.len() as GLint;
            (self.shader_source)(sh, 1, &ptr, &len);
            (self.compile_shader)(sh);
            let mut ok = 0;
            (self.get_shader_iv)(sh, GL_COMPILE_STATUS, &mut ok);
            if ok == 0 {
                let mut log_len = 0;
                (self.get_shader_iv)(sh, GL_INFO_LOG_LENGTH, &mut log_len);
                let mut buf = vec![0u8; (log_len.max(1)) as usize];
                let mut written = 0;
                (self.get_shader_info_log)(sh, log_len, &mut written, buf.as_mut_ptr().cast());
                (self.delete_shader)(sh);
                let msg = String::from_utf8_lossy(&buf[..written.max(0) as usize]);
                let tag = match kind {
                    GL_VERTEX_SHADER => "VS",
                    GL_COMPUTE_SHADER => "CS",
                    _ => "FS",
                };
                return Err(format!("GLSL {tag} compile failed: {msg}"));
            }
            Ok(sh)
        }
    }
    /// `GL_VENDOR|GL_RENDERER|GL_VERSION`, the driver part of the shader cache key.
    pub fn driver_id(&self) -> String {
        format!(
            "{}|{}|{}",
            self.get_string(GL_VENDOR),
            self.get_string(GL_RENDERER),
            self.get_string(GL_VERSION)
        )
    }

    pub(crate) fn shader_cache(&self) -> &RefCell<crate::gpu::shader_cache::ShaderCache> {
        &self.shader_cache
    }

    pub fn program_binary_supported(&self) -> bool {
        self.get_program_binary.is_some()
            && self.program_binary.is_some()
            && self.get_integer(GL_NUM_PROGRAM_BINARY_FORMATS) > 0
    }

    /// `(binary_format, bytes)` of a linked program, or `None` when unsupported / empty.
    pub fn get_program_binary(&self, prog: GLuint) -> Option<(GLenum, Vec<u8>)> {
        let f = self.get_program_binary?;
        let mut len = 0;
        // SAFETY: GL_PROGRAM_BINARY_LENGTH writes one GLint into len.
        unsafe { (self.get_program_iv)(prog, GL_PROGRAM_BINARY_LENGTH, &mut len) };
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let (mut written, mut fmt) = (0, 0);
        // SAFETY: The output allocation holds len bytes and written and fmt are live scalar outputs.
        unsafe { f(prog, len, &mut written, &mut fmt, buf.as_mut_ptr().cast()) };
        (written > 0).then(|| {
            buf.truncate(written as usize);
            (fmt, buf)
        })
    }

    /// Creates a program from a cached binary; `None` (program deleted) when the driver rejects it.
    pub fn load_program_binary(&self, format: GLenum, data: &[u8]) -> Option<GLuint> {
        let f = self.program_binary?;
        // SAFETY: The binary slice lives through the call with its byte count. Link status writes one GLint.
        unsafe {
            let prog = (self.create_program)();
            if let Some(hint) = self.program_parameter_i {
                hint(prog, GL_PROGRAM_BINARY_RETRIEVABLE_HINT, GL_TRUE as GLint);
            }
            f(prog, format, data.as_ptr().cast(), data.len() as GLsizei);
            let mut ok = 0;
            (self.get_program_iv)(prog, GL_LINK_STATUS, &mut ok);
            if ok == 0 {
                (self.delete_program)(prog);
                // a rejected binary may leave a GL error behind; clear it so callers don't see it
                while (self.get_error)() != GL_NO_ERROR {}
                return None;
            }
            Some(prog)
        }
    }

    pub fn delete_program(&self, id: GLuint) {
        // cache-owned programs stay resident for the context's lifetime
        if self.shader_cache.borrow().owns(id) {
            return;
        }
        if id != 0 {
            self.uniform_cache.borrow_mut().retain(|&(p, _), _| p != id);
            self.dyn_uniform_cache
                .borrow_mut()
                .retain(|&(p, _), _| p != id);
            // SAFETY: Current context supplies delete_program with the loaded system ABI and by-value arguments.
            unsafe { (self.delete_program)(id) };
        }
    }
    pub fn use_program(&self, id: GLuint) {
        // SAFETY: Current context supplies use_program with the loaded system ABI and by-value arguments.
        unsafe { (self.use_program)(id) };
    }
    pub fn uniform_loc(&self, prog: GLuint, name: &'static str) -> GLint {
        if let Some(&loc) = self.uniform_cache.borrow().get(&(prog, name)) {
            return loc;
        }
        let loc = CString::new(name)
            // SAFETY: The CString remains alive through the synchronous uniform name lookup.
            .map(|c| unsafe { (self.get_uniform_location)(prog, c.as_ptr()) })
            .unwrap_or(-1);
        self.uniform_cache.borrow_mut().insert((prog, name), loc);
        loc
    }
    pub fn u1i(&self, prog: GLuint, name: &'static str, v: GLint) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_1i with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_1i)(loc, v) };
        }
    }
    pub fn u1ui(&self, prog: GLuint, name: &'static str, v: GLuint) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_1ui with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_1ui)(loc, v) };
        }
    }
    pub fn u4i(&self, prog: GLuint, name: &'static str, v: [GLint; 4]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_4i with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_4i)(loc, v[0], v[1], v[2], v[3]) };
        }
    }
    pub fn u1iv(&self, prog: GLuint, name: &'static str, v: &[GLint]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 && !v.is_empty() {
            // SAFETY: The element count matches the contiguous slice of values copied by GL.
            unsafe { (self.uniform_1iv)(loc, v.len() as GLsizei, v.as_ptr()) };
        }
    }
    pub fn u1f(&self, prog: GLuint, name: &'static str, v: f32) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_1f with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_1f)(loc, v) };
        }
    }
    pub fn u2f(&self, prog: GLuint, name: &'static str, v: [f32; 2]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_2f with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_2f)(loc, v[0], v[1]) };
        }
    }
    pub fn u3f(&self, prog: GLuint, name: &'static str, v: [f32; 3]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_3f with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_3f)(loc, v[0], v[1], v[2]) };
        }
    }
    pub fn u4f(&self, prog: GLuint, name: &'static str, v: [f32; 4]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: Current context supplies uniform_4f with the loaded system ABI and by-value arguments.
            unsafe { (self.uniform_4f)(loc, v[0], v[1], v[2], v[3]) };
        }
    }
    pub fn u1fv(&self, prog: GLuint, name: &'static str, v: &[f32]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 && !v.is_empty() {
            // SAFETY: The element count matches the contiguous slice of values copied by GL.
            unsafe { (self.uniform_1fv)(loc, v.len() as GLsizei, v.as_ptr()) };
        }
    }
    pub fn u3fv(&self, prog: GLuint, name: &'static str, v: &[[f32; 3]]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 && !v.is_empty() {
            // SAFETY: The element count matches the contiguous slice of values copied by GL.
            unsafe { (self.uniform_3fv)(loc, v.len() as GLsizei, v.as_ptr().cast()) };
        }
    }
    pub fn u4fv(&self, prog: GLuint, name: &'static str, v: &[[f32; 4]]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 && !v.is_empty() {
            // SAFETY: The element count matches the contiguous slice of values copied by GL.
            unsafe { (self.uniform_4fv)(loc, v.len() as GLsizei, v.as_ptr().cast()) };
        }
    }
    pub fn umat4(&self, prog: GLuint, name: &'static str, m: &[f32; 16]) {
        let loc = self.uniform_loc(prog, name);
        if loc >= 0 {
            // SAFETY: One 4x4 matrix reads exactly the sixteen borrowed float components.
            unsafe { (self.uniform_matrix_4fv)(loc, 1, GL_FALSE, m.as_ptr()) };
        }
    }
    pub fn set_custom_uniform(&self, prog: GLuint, name: &str, vals: &[f32]) {
        let loc = {
            let cache = self.dyn_uniform_cache.borrow();
            cache
                .iter()
                .find(|((p, k), _)| *p == prog && k == name)
                .map(|(_, &l)| l)
        };
        let loc = match loc {
            Some(l) => l,
            None => {
                let l = CString::new(name)
                    // SAFETY: The CString remains alive through the synchronous uniform name lookup.
                    .map(|c| unsafe { (self.get_uniform_location)(prog, c.as_ptr()) })
                    .unwrap_or(-1);
                self.dyn_uniform_cache
                    .borrow_mut()
                    .insert((prog, name.to_string()), l);
                l
            }
        };
        if loc < 0 {
            return;
        }
        // SAFETY: The matched length bounds each indexed value passed by copy to the current program.
        unsafe {
            match vals.len() {
                1 => (self.uniform_1f)(loc, vals[0]),
                2 => (self.uniform_2f)(loc, vals[0], vals[1]),
                3 => (self.uniform_3f)(loc, vals[0], vals[1], vals[2]),
                4 => (self.uniform_4f)(loc, vals[0], vals[1], vals[2], vals[3]),
                _ => {}
            }
        }
    }

    pub fn gen_texture(&self) -> GLuint {
        let mut id = 0;
        // SAFETY: A count of one writes a single object name to the live GLuint.
        unsafe { (self.gen_textures)(1, &mut id) };
        id
    }
    pub fn delete_texture(&self, id: GLuint) {
        if id != 0 {
            // SAFETY: A count of one reads only the borrowed object name.
            unsafe { (self.delete_textures)(1, &id) };
        }
    }
    pub fn active_texture(&self, unit: u32) {
        // SAFETY: Current context supplies active_texture with the loaded system ABI and by-value arguments.
        unsafe { (self.active_texture)(GL_TEXTURE0 + unit) };
    }
    pub fn bind_texture(&self, target: GLenum, id: GLuint) {
        // SAFETY: Current context supplies bind_texture with the loaded system ABI and by-value arguments.
        unsafe { (self.bind_texture)(target, id) };
    }
    /// # Safety
    /// If `data` is non-null, it must point to readable pixel memory matching `w`, `h`, `format`, `ty`, and active pixel-unpack state.
    pub unsafe fn tex_image_2d(
        &self,
        target: GLenum,
        level: i32,
        internal: GLenum,
        w: usize,
        h: usize,
        format: GLenum,
        ty: GLenum,
        data: *const c_void,
    ) {
        // SAFETY: The caller guarantees pixel storage matching these dimensions, type and unpack state.
        unsafe {
            (self.tex_image_2d)(
                target,
                level,
                internal as GLint,
                w as GLsizei,
                h as GLsizei,
                0,
                format,
                ty,
                data,
            )
        };
    }
    /// # Safety
    /// If `data` is non-null, it must point to readable pixel memory matching `w`, `h`, `format`, `ty`, and active pixel-unpack state.
    pub unsafe fn tex_sub_image_2d(
        &self,
        target: GLenum,
        level: i32,
        x: i32,
        y: i32,
        w: usize,
        h: usize,
        format: GLenum,
        ty: GLenum,
        data: *const c_void,
    ) {
        // SAFETY: The caller guarantees pixel storage matching these dimensions, type and unpack state.
        unsafe {
            (self.tex_sub_image_2d)(
                target,
                level,
                x,
                y,
                w as GLsizei,
                h as GLsizei,
                format,
                ty,
                data,
            )
        };
    }
    /// # Safety
    /// If `data` is non-null, it must point to readable pixel memory matching `w`, `h`, `d`, `format`, `ty`, and active pixel-unpack state.
    pub unsafe fn tex_image_3d(
        &self,
        target: GLenum,
        level: i32,
        internal: GLenum,
        w: usize,
        h: usize,
        d: usize,
        format: GLenum,
        ty: GLenum,
        data: *const c_void,
    ) {
        // SAFETY: The caller guarantees pixel storage matching these dimensions, type and unpack state.
        unsafe {
            (self.tex_image_3d)(
                target,
                level,
                internal as GLint,
                w as GLsizei,
                h as GLsizei,
                d as GLsizei,
                0,
                format,
                ty,
                data,
            )
        };
    }
    pub fn tex_param_i(&self, target: GLenum, pname: GLenum, param: GLenum) {
        // SAFETY: Current context supplies tex_parameter_i with the loaded system ABI and by-value arguments.
        unsafe { (self.tex_parameter_i)(target, pname, param as GLint) };
    }
    pub fn tex_param_f(&self, target: GLenum, pname: GLenum, param: GLfloat) {
        // SAFETY: Current context supplies tex_parameter_f with the loaded system ABI and by-value arguments.
        unsafe { (self.tex_parameter_f)(target, pname, param) };
    }
    pub fn generate_mipmap(&self, target: GLenum) {
        // SAFETY: Current context supplies generate_mipmap with the loaded system ABI and by-value arguments.
        unsafe { (self.generate_mipmap)(target) };
    }
    /// Called on a newly uploaded material texture, never on screen or VFX images.
    pub fn filter_material_texture(&self) {
        self.generate_mipmap(GL_TEXTURE_2D);
        self.tex_param_i(
            GL_TEXTURE_2D,
            GL_TEXTURE_MIN_FILTER,
            GL_LINEAR_MIPMAP_LINEAR,
        );
        if self.material_anisotropy > 1 {
            self.tex_param_f(
                GL_TEXTURE_2D,
                GL_TEXTURE_MAX_ANISOTROPY,
                self.material_anisotropy as GLfloat,
            );
        }
    }

    pub fn gen_framebuffer(&self) -> GLuint {
        let mut id = 0;
        // SAFETY: A count of one writes a single object name to the live GLuint.
        unsafe { (self.gen_framebuffers)(1, &mut id) };
        id
    }
    pub fn delete_framebuffer(&self, id: GLuint) {
        if id != 0 {
            // SAFETY: A count of one reads only the borrowed object name.
            unsafe { (self.delete_framebuffers)(1, &id) };
        }
    }
    pub fn bind_framebuffer(&self, id: GLuint) {
        // SAFETY: Current context supplies bind_framebuffer with the loaded system ABI and by-value arguments.
        unsafe { (self.bind_framebuffer)(GL_FRAMEBUFFER, id) };
    }
    pub fn fbo_tex_2d(&self, att: GLenum, tex: GLuint) {
        // SAFETY: Current context supplies framebuffer_texture_2d with the loaded system ABI and by-value arguments.
        unsafe { (self.framebuffer_texture_2d)(GL_FRAMEBUFFER, att, GL_TEXTURE_2D, tex, 0) };
    }
    pub fn fbo_tex_layer(&self, att: GLenum, tex: GLuint, layer: i32) {
        // SAFETY: Current context supplies framebuffer_texture_layer with the loaded system ABI and by-value arguments.
        unsafe { (self.framebuffer_texture_layer)(GL_FRAMEBUFFER, att, tex, 0, layer) };
    }
    pub fn check_framebuffer(&self) -> Result<(), String> {
        // SAFETY: Current context supplies check_framebuffer_status with the loaded system ABI and by-value arguments.
        let status = unsafe { (self.check_framebuffer_status)(GL_FRAMEBUFFER) };
        if status == GL_FRAMEBUFFER_COMPLETE {
            Ok(())
        } else {
            Err(format!("incomplete OpenGL framebuffer: 0x{status:04x}"))
        }
    }
    pub fn read_buffer(&self, att: GLenum) {
        // SAFETY: Current context supplies read_buffer with the loaded system ABI and by-value arguments.
        unsafe { (self.read_buffer)(att) };
    }
    pub fn read_pixels_offset(
        &self,
        w: usize,
        h: usize,
        format: GLenum,
        ty: GLenum,
        offset: usize,
    ) {
        assert_ne!(
            self.get_integer(GL_PIXEL_PACK_BUFFER_BINDING),
            0,
            "pixel readback offset requires a bound pack buffer"
        );
        // SAFETY: The pixel pack buffer is bound for asynchronous readback, so the pointer is a byte offset.
        unsafe {
            (self.read_pixels)(
                0,
                0,
                w as GLsizei,
                h as GLsizei,
                format,
                ty,
                offset as *mut c_void,
            )
        };
    }
    pub fn read_pixels_slice(
        &self,
        w: usize,
        h: usize,
        format: GLenum,
        ty: GLenum,
        dst: &mut [u8],
    ) {
        let required = readback_bytes(w, h, format, ty, self.get_integer(GL_PACK_ALIGNMENT))
            .expect("unsupported GL readback format or dimensions");
        assert!(
            dst.len() >= required,
            "GL readback destination is too small"
        );
        for state in [
            GL_PIXEL_PACK_BUFFER_BINDING,
            GL_PACK_ROW_LENGTH,
            GL_PACK_SKIP_ROWS,
            GL_PACK_SKIP_PIXELS,
        ] {
            assert_eq!(
                self.get_integer(state),
                0,
                "unexpected GL pixel pack state {state:#x}"
            );
        }
        // SAFETY: No PBO or address overrides are active. The checked writable slice
        // covers every pixel and all inter-row padding for this context's pack alignment.
        unsafe {
            (self.read_pixels)(
                0,
                0,
                w as GLsizei,
                h as GLsizei,
                format,
                ty,
                dst.as_mut_ptr().cast(),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_guards_match_driver_output_layout() {
        assert!(!scalar_state(0x0BA2)); // GL_VIEWPORT writes four integers
        assert!(scalar_state(GL_MAX_TEXTURE_SIZE));
        assert_eq!(readback_bytes(1, 2, GL_RGB, GL_UNSIGNED_BYTE, 4), Some(7));
        assert_eq!(readback_bytes(2, 3, GL_RGBA, GL_FLOAT, 4), Some(96));
        assert_eq!(
            readback_bytes(1, 1, GL_DEPTH_COMPONENT, GL_FLOAT, 4),
            Some(4)
        );
        assert_eq!(readback_bytes(usize::MAX, 2, GL_RGBA, GL_FLOAT, 1), None);
        assert_eq!(readback_bytes(1, 1, GL_RGB, GL_UNSIGNED_BYTE, 0), None);
    }

    #[test]
    fn material_anisotropy_requires_support_and_respects_the_limit() {
        assert_eq!(material_anisotropy("4.5", false, || panic!()), 1);
        assert_eq!(material_anisotropy("4.6.0 NVIDIA", false, || 16), 8);
        assert_eq!(material_anisotropy("4.3", true, || 4), 4);
        assert_eq!(material_anisotropy("4.3", true, || 0), 1);
    }

    #[test]
    fn reversed_z_needs_the_function_and_gl45_or_the_extension() {
        assert!(clip_control_supported("4.6.0 NVIDIA 551.23", false, true));
        assert!(clip_control_supported(
            "4.5 (Core Profile) Mesa 23.2.1",
            false,
            true
        ));
        assert!(clip_control_supported("4.3.0 Build 31.0", true, true));
        assert!(!clip_control_supported("4.3.0 Build 31.0", false, true));
        assert!(!clip_control_supported(
            "3.3 (Core Profile) Mesa",
            false,
            true
        ));
        assert!(!clip_control_supported("4.6.0", true, false));
        assert!(!clip_control_supported("", true, false));
        assert!(!clip_control_supported("10.0", false, false));
        assert!(clip_control_supported("10.0", false, true));
    }

    #[test]
    fn near_rule_per_mode() {
        use DepthMode::*;
        // reversed Z keeps the camera near at any span; standard Z lifts it to 5 cm past 200 m
        assert_eq!(ReversedZ.near(0.001, 1e7), 0.001);
        assert_eq!(ReversedZ.near(0.0, 50.0), 0.001);
        assert_eq!(StandardInfinite.near(0.001, 1e7), 0.05);
        assert_eq!(StandardInfinite.near(0.001, 150.0), 0.001);
        assert_eq!(StandardInfinite.near(0.3, 1e7), 0.3);
        assert_eq!(ReversedZ.near(0.3, 1e7), 0.3);
    }

    #[test]
    fn depth_encoding_is_monotonic_with_no_far_plane() {
        for mode in [DepthMode::ReversedZ, DepthMode::StandardInfinite] {
            let near = mode.near(0.001, 1e7);
            let mut last = mode.encode(near, near);
            assert!((mode.view_z(last, near) - near).abs() < near * 1e-5);
            for vz in [1.0f32, 1e3, 1e5, 5e6, 1e7, 3e8] {
                let d = mode.encode(vz, near);
                assert!((0.0..=1.0).contains(&d), "{mode:?} {vz} -> {d}");
                assert_ne!(
                    d as f64,
                    mode.clear(),
                    "{mode:?}: {vz} m must not read as empty"
                );
                // nearer must win the mode's depth test against farther
                match mode.nearer() {
                    GL_GREATER => assert!(last > d),
                    _ => assert!(last <= d),
                }
                last = d;
            }
        }
        let n = 0.001;
        for vz in [0.5f32, 30.0, 1e3, 1e7] {
            let back = DepthMode::ReversedZ.view_z(DepthMode::ReversedZ.encode(vz, n), n);
            assert!((back - vz).abs() <= vz * 1e-6, "{vz} -> {back}");
        }
    }
}
