use super::gl::{GL_MAX_COLOR_ATTACHMENTS, GL_MAX_TEXTURE_SIZE, GL_RENDERER, GL_VERSION, Gl};
use crate::gpu::GpuCaps;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

// SAFETY: these signatures match the POSIX dynamic loader with opaque pointer handles.
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

type EglDisplay = *mut c_void;
type EglConfig = *mut c_void;
type EglSurface = *mut c_void;
type EglContext = *mut c_void;
type EglDevice = *mut c_void;

pub(crate) struct PlatformContext {
    lib_egl: *mut c_void,
    lib_gl: *mut c_void,
    display: EglDisplay,
    surface: EglSurface,
    context: EglContext,
    egl_make_current: unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32,
    egl_destroy_surface: unsafe extern "C" fn(EglDisplay, EglSurface) -> u32,
    egl_destroy_context: unsafe extern "C" fn(EglDisplay, EglContext) -> u32,
    egl_terminate: unsafe extern "C" fn(EglDisplay) -> u32,
}

impl Drop for PlatformContext {
    fn drop(&mut self) {
        // SAFETY: this guard owns the EGL resources and keeps the library loaded until termination.
        unsafe {
            if !self.display.is_null() {
                (self.egl_make_current)(self.display, null_mut(), null_mut(), null_mut());
                if !self.context.is_null() {
                    (self.egl_destroy_context)(self.display, self.context);
                }
                if !self.surface.is_null() {
                    (self.egl_destroy_surface)(self.display, self.surface);
                }
                (self.egl_terminate)(self.display);
            }
            if !self.lib_gl.is_null() {
                dlclose(self.lib_gl);
            }
            if !self.lib_egl.is_null() {
                dlclose(self.lib_egl);
            }
        }
    }
}

unsafe fn open_any(names: &[&CStr]) -> *mut c_void {
    const RTLD_NOW: i32 = 2;
    for &n in names {
        // SAFETY: n is a live NUL-terminated library name and RTLD_NOW is valid on Linux.
        let h = unsafe { dlopen(n.as_ptr(), RTLD_NOW) };
        if !h.is_null() {
            return h;
        }
    }
    null_mut()
}

pub(crate) fn create_context() -> Result<(Gl, GpuCaps, PlatformContext), String> {
    // SAFETY: checked EGL symbols use their C signatures. Attribute arrays end in EGL_NONE,
    // output counts match stack capacity and the context guard retains both libraries.
    unsafe {
        let lib_egl = open_any(&[c"libEGL.so.1", c"libEGL.so"]);
        if lib_egl.is_null() {
            return Err("libEGL.so.1 could not be loaded".into());
        }
        let lib_gl = open_any(&[c"libGL.so.1", c"libGL.so", c"libOpenGL.so.0"]);
        if lib_gl.is_null() {
            dlclose(lib_egl);
            return Err("libGL.so.1 / libOpenGL.so.0 could not be loaded".into());
        }

        macro_rules! egl_sym {
            ($name:literal, $ty:ty) => {{
                let p = dlsym(lib_egl, $name.as_ptr());
                if p.is_null() {
                    dlclose(lib_gl);
                    dlclose(lib_egl);
                    return Err(concat!("missing EGL symbol: ", stringify!($name)).into());
                }
                std::mem::transmute::<*mut c_void, $ty>(p)
            }};
        }

        let egl_get_proc: unsafe extern "C" fn(*const c_char) -> *const c_void =
            egl_sym!(c"eglGetProcAddress", _);
        let egl_get_display: unsafe extern "C" fn(*mut c_void) -> EglDisplay =
            egl_sym!(c"eglGetDisplay", _);
        let egl_initialize: unsafe extern "C" fn(EglDisplay, *mut i32, *mut i32) -> u32 =
            egl_sym!(c"eglInitialize", _);
        let egl_choose_config: unsafe extern "C" fn(
            EglDisplay,
            *const i32,
            *mut EglConfig,
            i32,
            *mut i32,
        ) -> u32 = egl_sym!(c"eglChooseConfig", _);
        let egl_create_pbuffer: unsafe extern "C" fn(
            EglDisplay,
            EglConfig,
            *const i32,
        ) -> EglSurface = egl_sym!(c"eglCreatePbufferSurface", _);
        let egl_bind_api: unsafe extern "C" fn(u32) -> u32 = egl_sym!(c"eglBindAPI", _);
        let egl_create_context: unsafe extern "C" fn(
            EglDisplay,
            EglConfig,
            EglContext,
            *const i32,
        ) -> EglContext = egl_sym!(c"eglCreateContext", _);
        let egl_make_current: unsafe extern "C" fn(
            EglDisplay,
            EglSurface,
            EglSurface,
            EglContext,
        ) -> u32 = egl_sym!(c"eglMakeCurrent", _);
        let egl_destroy_surface: unsafe extern "C" fn(EglDisplay, EglSurface) -> u32 =
            egl_sym!(c"eglDestroySurface", _);
        let egl_destroy_context: unsafe extern "C" fn(EglDisplay, EglContext) -> u32 =
            egl_sym!(c"eglDestroyContext", _);
        let egl_terminate: unsafe extern "C" fn(EglDisplay) -> u32 = egl_sym!(c"eglTerminate", _);

        let mut display = null_mut();
        let query_devs_ptr = egl_get_proc(c"eglQueryDevicesEXT".as_ptr());
        let get_plat_ptr = egl_get_proc(c"eglGetPlatformDisplayEXT".as_ptr());
        if !query_devs_ptr.is_null() && !get_plat_ptr.is_null() {
            let query_devs: unsafe extern "C" fn(i32, *mut EglDevice, *mut i32) -> u32 =
                std::mem::transmute(query_devs_ptr);
            let get_plat: unsafe extern "C" fn(u32, *mut c_void, *const i32) -> EglDisplay =
                std::mem::transmute(get_plat_ptr);
            let mut devs = [null_mut(); 8];
            let mut count = 0i32;
            const EGL_PLATFORM_DEVICE_EXT: u32 = 0x313F;
            if query_devs(8, devs.as_mut_ptr(), &mut count) != 0 {
                for &dev in &devs[..count.max(0) as usize] {
                    let d = get_plat(EGL_PLATFORM_DEVICE_EXT, dev, null());
                    if !d.is_null() && egl_initialize(d, null_mut(), null_mut()) != 0 {
                        display = d;
                        break;
                    }
                }
            }
        }
        if display.is_null() {
            let d = egl_get_display(null_mut());
            if !d.is_null() && egl_initialize(d, null_mut(), null_mut()) != 0 {
                display = d;
            }
        }
        if display.is_null() {
            dlclose(lib_gl);
            dlclose(lib_egl);
            return Err("EGL display initialization failed".into());
        }

        const EGL_NONE: i32 = 0x3038;
        const EGL_RED_SIZE: i32 = 0x3024;
        const EGL_GREEN_SIZE: i32 = 0x3023;
        const EGL_BLUE_SIZE: i32 = 0x3022;
        const EGL_SURFACE_TYPE: i32 = 0x3033;
        const EGL_PBUFFER_BIT: i32 = 0x0001;
        const EGL_RENDERABLE_TYPE: i32 = 0x3040;
        const EGL_OPENGL_BIT: i32 = 0x0008;
        const EGL_WIDTH: i32 = 0x3057;
        const EGL_HEIGHT: i32 = 0x3056;
        const EGL_OPENGL_API: u32 = 0x30A2;
        const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
        const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
        const EGL_CONTEXT_OPENGL_PROFILE_MASK: i32 = 0x30FD;
        const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: i32 = 0x0000_0001;

        let cfg_attribs = [
            EGL_SURFACE_TYPE,
            EGL_PBUFFER_BIT,
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_BIT,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_NONE,
        ];
        let mut config = null_mut();
        let mut num_cfg = 0;
        if egl_choose_config(display, cfg_attribs.as_ptr(), &mut config, 1, &mut num_cfg) == 0
            || num_cfg < 1
        {
            egl_terminate(display);
            dlclose(lib_gl);
            dlclose(lib_egl);
            return Err("eglChooseConfig failed for OpenGL Pbuffer".into());
        }
        let pb_attribs = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
        let surface = egl_create_pbuffer(display, config, pb_attribs.as_ptr());
        if surface.is_null() || egl_bind_api(EGL_OPENGL_API) == 0 {
            if !surface.is_null() {
                egl_destroy_surface(display, surface);
            }
            egl_terminate(display);
            dlclose(lib_gl);
            dlclose(lib_egl);
            return Err("EGL Pbuffer/OpenGL API setup failed".into());
        }

        let mut context = null_mut();
        for (major, minor) in [(4, 3), (3, 3)] {
            let ctx_attribs = [
                EGL_CONTEXT_MAJOR_VERSION,
                major,
                EGL_CONTEXT_MINOR_VERSION,
                minor,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ];
            let c = egl_create_context(display, config, null_mut(), ctx_attribs.as_ptr());
            if !c.is_null() {
                context = c;
                break;
            }
        }
        if context.is_null() || egl_make_current(display, surface, surface, context) == 0 {
            if !context.is_null() {
                egl_destroy_context(display, context);
            }
            egl_destroy_surface(display, surface);
            egl_terminate(display);
            dlclose(lib_gl);
            dlclose(lib_egl);
            return Err("OpenGL 3.3 Core EGL context creation failed".into());
        }

        let guard = PlatformContext {
            lib_egl,
            lib_gl,
            display,
            surface,
            context,
            egl_make_current,
            egl_destroy_surface,
            egl_destroy_context,
            egl_terminate,
        };

        let gl = Gl::load(|name| {
            let Ok(c) = CString::new(name) else {
                return null();
            };
            let p = egl_get_proc(c.as_ptr());
            if !p.is_null() {
                p
            } else {
                dlsym(lib_gl, c.as_ptr())
            }
        })?;

        let renderer = gl.get_string(GL_RENDERER);
        let version = gl.get_string(GL_VERSION);
        let max_tex_size = gl.get_integer(GL_MAX_TEXTURE_SIZE).max(0) as usize;
        let max_color_attachments = gl.get_integer(GL_MAX_COLOR_ATTACHMENTS).max(0) as usize;

        let lower = renderer.to_ascii_lowercase();
        let is_software = lower.contains("llvmpipe") || lower.contains("softpipe");
        if is_software {
            return Err(format!("software OpenGL renderer detected ({renderer})"));
        }
        if max_color_attachments < 6 {
            return Err(format!(
                "OpenGL GPU supports only {max_color_attachments} color attachments (need >= 6)"
            ));
        }

        let caps = GpuCaps {
            renderer,
            version,
            max_tex_size,
            depth_mode: gl.depth_mode(),
        };
        Ok((gl, caps, guard))
    }
}
