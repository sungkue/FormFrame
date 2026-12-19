use super::gl::{GL_MAX_COLOR_ATTACHMENTS, GL_MAX_TEXTURE_SIZE, GL_RENDERER, GL_VERSION, Gl};
use crate::gpu::GpuCaps;
use std::ffi::{CString, c_char, c_void};
use std::ptr::{null, null_mut};

type Hmodule = *mut c_void;
type Hwnd = *mut c_void;
type Hdc = *mut c_void;
type Hglrc = *mut c_void;

#[repr(C)]
struct PixelFormatDescriptor {
    n_size: u16,
    n_version: u16,
    dw_flags: u32,
    i_pixel_type: u8,
    c_color_bits: u8,
    c_red_bits: u8,
    c_red_shift: u8,
    c_green_bits: u8,
    c_green_shift: u8,
    c_blue_bits: u8,
    c_blue_shift: u8,
    c_alpha_bits: u8,
    c_alpha_shift: u8,
    c_accum_bits: u8,
    c_accum_red_bits: u8,
    c_accum_green_bits: u8,
    c_accum_blue_bits: u8,
    c_accum_alpha_bits: u8,
    c_depth_bits: u8,
    c_stencil_bits: u8,
    c_aux_buffers: u8,
    i_layer_type: u8,
    b_reserved: u8,
    dw_layer_mask: u32,
    dw_visible_mask: u32,
    dw_damage_mask: u32,
}

#[link(name = "kernel32")]
// SAFETY: Win32 system ABI with pointer-sized handles and borrowed C arguments.
unsafe extern "system" {
    fn LoadLibraryA(name: *const c_char) -> Hmodule;
    fn FreeLibrary(module: Hmodule) -> i32;
    fn GetProcAddress(module: Hmodule, proc_name: *const c_char) -> *const c_void;
}

#[link(name = "user32")]
// SAFETY: Win32 system ABI with pointer-sized handles and borrowed C arguments.
unsafe extern "system" {
    fn CreateWindowExA(
        ex_style: u32,
        class_name: *const c_char,
        window_name: *const c_char,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> Hwnd;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
}

#[link(name = "gdi32")]
// SAFETY: Win32 system ABI with pointer-sized handles and borrowed C arguments.
unsafe extern "system" {
    fn ChoosePixelFormat(hdc: Hdc, ppfd: *const PixelFormatDescriptor) -> i32;
    fn SetPixelFormat(hdc: Hdc, format: i32, ppfd: *const PixelFormatDescriptor) -> i32;
}

pub(crate) struct PlatformContext {
    opengl32: Hmodule,
    hwnd: Hwnd,
    hdc: Hdc,
    hglrc: Hglrc,
    wgl_make_current: unsafe extern "system" fn(Hdc, Hglrc) -> i32,
    wgl_delete_context: unsafe extern "system" fn(Hglrc) -> i32,
}

impl Drop for PlatformContext {
    fn drop(&mut self) {
        // SAFETY: this thread owns the HGLRC, DC and window. Release them before unloading WGL.
        unsafe {
            (self.wgl_make_current)(null_mut(), null_mut());
            if !self.hglrc.is_null() {
                (self.wgl_delete_context)(self.hglrc);
            }
            if !self.hdc.is_null() && !self.hwnd.is_null() {
                ReleaseDC(self.hwnd, self.hdc);
            }
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
            }
            if !self.opengl32.is_null() {
                FreeLibrary(self.opengl32);
            }
        }
    }
}

// Some WGL drivers return small integers or -1 for unsupported procedures.
fn invalid_wgl_proc(p: *const c_void) -> bool {
    matches!(p as usize, 0..=3 | usize::MAX)
}

pub(crate) fn create_context() -> Result<(Gl, GpuCaps, PlatformContext), String> {
    // SAFETY: symbol names are NUL-terminated and checked addresses match WGL system signatures.
    // Successful handles transfer to the thread-local guard, keeping the DLL loaded for GL calls.
    unsafe {
        let opengl32 = LoadLibraryA(c"opengl32.dll".as_ptr());
        if opengl32.is_null() {
            return Err("opengl32.dll could not be loaded".into());
        }

        let wgl_create_context: unsafe extern "system" fn(Hdc) -> Hglrc = {
            let p = GetProcAddress(opengl32, c"wglCreateContext".as_ptr());
            if p.is_null() {
                FreeLibrary(opengl32);
                return Err("missing wglCreateContext".into());
            }
            std::mem::transmute(p)
        };
        let wgl_make_current: unsafe extern "system" fn(Hdc, Hglrc) -> i32 = {
            let p = GetProcAddress(opengl32, c"wglMakeCurrent".as_ptr());
            if p.is_null() {
                FreeLibrary(opengl32);
                return Err("missing wglMakeCurrent".into());
            }
            std::mem::transmute(p)
        };
        let wgl_delete_context: unsafe extern "system" fn(Hglrc) -> i32 = {
            let p = GetProcAddress(opengl32, c"wglDeleteContext".as_ptr());
            if p.is_null() {
                FreeLibrary(opengl32);
                return Err("missing wglDeleteContext".into());
            }
            std::mem::transmute(p)
        };
        let wgl_get_proc_address: unsafe extern "system" fn(*const c_char) -> *const c_void = {
            let p = GetProcAddress(opengl32, c"wglGetProcAddress".as_ptr());
            if p.is_null() {
                FreeLibrary(opengl32);
                return Err("missing wglGetProcAddress".into());
            }
            std::mem::transmute(p)
        };

        const WS_POPUP: u32 = 0x8000_0000;
        let hwnd = CreateWindowExA(
            0,
            c"STATIC".as_ptr(),
            c"FormFrameGL".as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if hwnd.is_null() {
            FreeLibrary(opengl32);
            return Err("CreateWindowExA failed for headless WGL context".into());
        }

        let hdc = GetDC(hwnd);
        if hdc.is_null() {
            DestroyWindow(hwnd);
            FreeLibrary(opengl32);
            return Err("GetDC failed for headless WGL context".into());
        }

        let pfd = PixelFormatDescriptor {
            n_size: std::mem::size_of::<PixelFormatDescriptor>() as u16,
            n_version: 1,
            dw_flags: 0x0000_0004 | 0x0000_0020 | 0x0000_0001, // DRAW_TO_WINDOW | SUPPORT_OPENGL | DOUBLEBUFFER
            i_pixel_type: 0,
            c_color_bits: 32,
            c_red_bits: 0,
            c_red_shift: 0,
            c_green_bits: 0,
            c_green_shift: 0,
            c_blue_bits: 0,
            c_blue_shift: 0,
            c_alpha_bits: 8,
            c_alpha_shift: 0,
            c_accum_bits: 0,
            c_accum_red_bits: 0,
            c_accum_green_bits: 0,
            c_accum_blue_bits: 0,
            c_accum_alpha_bits: 0,
            c_depth_bits: 24,
            c_stencil_bits: 0,
            c_aux_buffers: 0,
            i_layer_type: 0,
            b_reserved: 0,
            dw_layer_mask: 0,
            dw_visible_mask: 0,
            dw_damage_mask: 0,
        };
        let fmt = ChoosePixelFormat(hdc, &pfd);
        if fmt == 0 || SetPixelFormat(hdc, fmt, &pfd) == 0 {
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            FreeLibrary(opengl32);
            return Err("SetPixelFormat failed for WGL context".into());
        }

        let dummy = wgl_create_context(hdc);
        if dummy.is_null() || wgl_make_current(hdc, dummy) == 0 {
            if !dummy.is_null() {
                wgl_delete_context(dummy);
            }
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            FreeLibrary(opengl32);
            return Err("legacy WGL context creation failed".into());
        }

        let create_attribs_ptr = wgl_get_proc_address(c"wglCreateContextAttribsARB".as_ptr());
        if invalid_wgl_proc(create_attribs_ptr) {
            wgl_make_current(null_mut(), null_mut());
            wgl_delete_context(dummy);
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            FreeLibrary(opengl32);
            return Err("OpenGL 3.3+ WGL_ARB_create_context unavailable".into());
        }
        let wgl_create_attribs: unsafe extern "system" fn(Hdc, Hglrc, *const i32) -> Hglrc =
            std::mem::transmute(create_attribs_ptr);

        const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
        const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
        const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
        const WGL_CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x0000_0001;

        let mut hglrc = null_mut();
        for (major, minor) in [(4, 3), (3, 3)] {
            let attribs = [
                WGL_CONTEXT_MAJOR_VERSION_ARB,
                major,
                WGL_CONTEXT_MINOR_VERSION_ARB,
                minor,
                WGL_CONTEXT_PROFILE_MASK_ARB,
                WGL_CONTEXT_CORE_PROFILE_BIT_ARB,
                0,
            ];
            let c = wgl_create_attribs(hdc, null_mut(), attribs.as_ptr());
            if !c.is_null() {
                hglrc = c;
                break;
            }
        }
        if hglrc.is_null() || wgl_make_current(hdc, hglrc) == 0 {
            if !hglrc.is_null() {
                wgl_delete_context(hglrc);
            }
            wgl_make_current(null_mut(), null_mut());
            wgl_delete_context(dummy);
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            FreeLibrary(opengl32);
            return Err("OpenGL 3.3 Core WGL context creation failed".into());
        }
        wgl_delete_context(dummy);

        let guard = PlatformContext {
            opengl32,
            hwnd,
            hdc,
            hglrc,
            wgl_make_current,
            wgl_delete_context,
        };

        let gl = Gl::load(|name| {
            let Ok(c) = CString::new(name) else {
                return null();
            };
            let p = wgl_get_proc_address(c.as_ptr());
            if invalid_wgl_proc(p) {
                GetProcAddress(opengl32, c.as_ptr())
            } else {
                p
            }
        })?;

        let renderer = gl.get_string(GL_RENDERER);
        let version = gl.get_string(GL_VERSION);
        let max_tex_size = gl.get_integer(GL_MAX_TEXTURE_SIZE).max(0) as usize;
        let max_color_attachments = gl.get_integer(GL_MAX_COLOR_ATTACHMENTS).max(0) as usize;

        let lower = renderer.to_ascii_lowercase();
        let is_software = lower.contains("gdi generic")
            || lower.contains("llvmpipe")
            || lower.contains("softpipe")
            || lower.contains("microsoft basic render");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wgl_failure_sentinels_before_casting() {
        for address in [0, 1, 2, 3, usize::MAX] {
            assert!(invalid_wgl_proc(std::ptr::without_provenance(address)));
        }
        assert!(!invalid_wgl_proc(create_context as *const c_void));
    }
}
