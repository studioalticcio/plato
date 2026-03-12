/// Android surface bridge implementation.
///
/// This module implements `SurfaceBridge` for Android, handling:
/// 1. Blitting pixel data to ANativeWindow via NDK
/// 2. Triggering e-ink refresh via JNI to Onyx EpdController
///
/// # Architecture
///
/// ```text
///  Plato Core (Rust)          Boox Crate (Rust)           Android (Kotlin)
///  ─────────────────          ──────────────────          ─────────────────
///  BooxFramebuffer             AndroidSurfaceBridge       MainActivity
///    │ set_pixel()               │                          │
///    │ ...renders...             │                          │
///    │ update(rect, mode)        │                          │
///    └──► blit_region() ─────────┤                          │
///         │ ANativeWindow_lock   │                          │
///         │ memcpy rows          │                          │
///         │ ANativeWindow_unlock │                          │
///         request_epd_update() ──┤                          │
///                                │ JNI call ───────────────►│
///                                │                   EpdBridge.requestUpdate()
///                                │                   EpdController.invalidate()
/// ```

#[cfg(target_os = "android")]
use std::sync::Arc;
use plato_core::framebuffer::boox::SurfaceBridge;
use plato_core::geom::Rectangle;

/// ANativeWindow function signatures (from NDK).
/// These are loaded dynamically or linked via the NDK.
#[cfg(target_os = "android")]
mod ndk_ffi {
    use std::os::raw::{c_int, c_void};

    /// Opaque ANativeWindow type
    pub type ANativeWindow = c_void;

    /// Buffer info returned by ANativeWindow_lock
    #[repr(C)]
    pub struct ANativeWindow_Buffer {
        pub width: i32,
        pub height: i32,
        pub stride: i32,       // In pixels, not bytes
        pub format: i32,
        pub bits: *mut c_void,
        pub reserved: [u32; 6],
    }

    /// ARect for dirty region
    #[repr(C)]
    pub struct ARect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    extern "C" {
        pub fn ANativeWindow_lock(
            window: *mut ANativeWindow,
            outBuffer: *mut ANativeWindow_Buffer,
            inOutDirtyBounds: *mut ARect,
        ) -> c_int;

        pub fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> c_int;

        pub fn ANativeWindow_setBuffersGeometry(
            window: *mut ANativeWindow,
            width: i32,
            height: i32,
            format: i32,
        ) -> c_int;

        pub fn ANativeWindow_getWidth(window: *mut ANativeWindow) -> i32;
        pub fn ANativeWindow_getHeight(window: *mut ANativeWindow) -> i32;
    }

    /// AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM = 1
    pub const WINDOW_FORMAT_RGBA_8888: i32 = 1;
}

/// Surface bridge for Android / Boox devices.
///
/// Holds an ANativeWindow pointer and a JNI environment reference
/// for calling the EpdController.
#[cfg(target_os = "android")]
pub struct AndroidSurfaceBridge {
    window: *mut ndk_ffi::ANativeWindow,
    /// JNI GlobalRef to the MainActivity instance (for EPD callbacks)
    activity_ref: jni::objects::GlobalRef,
    /// Cached JavaVM for attaching threads
    jvm: Arc<jni::JavaVM>,
}

#[cfg(target_os = "android")]
unsafe impl Send for AndroidSurfaceBridge {}

#[cfg(target_os = "android")]
impl AndroidSurfaceBridge {
    /// Create a new bridge with the given ANativeWindow and JNI references.
    ///
    /// # Safety
    /// `window` must be a valid ANativeWindow pointer that outlives this bridge.
    pub unsafe fn new(
        window: *mut ndk_ffi::ANativeWindow,
        jvm: Arc<jni::JavaVM>,
        activity_ref: jni::objects::GlobalRef,
    ) -> Self {
        let w = ndk_ffi::ANativeWindow_getWidth(window);
        let h = ndk_ffi::ANativeWindow_getHeight(window);
        log::info!("ANativeWindow native size: {}x{}", w, h);

        // Only set format to RGBA_8888, let the system keep native resolution.
        // Forcing a specific resolution can cause compositor scaling that blurs pixels.
        ndk_ffi::ANativeWindow_setBuffersGeometry(
            window,
            0, 0,  // 0,0 = keep native resolution
            ndk_ffi::WINDOW_FORMAT_RGBA_8888,
        );

        let w2 = ndk_ffi::ANativeWindow_getWidth(window);
        let h2 = ndk_ffi::ANativeWindow_getHeight(window);
        log::info!("ANativeWindow after format set: {}x{}", w2, h2);

        AndroidSurfaceBridge {
            window,
            activity_ref,
            jvm,
        }
    }

    /// Update the native window pointer (e.g., after EAC stop/resume cycle).
    ///
    /// # Safety
    /// `window` must be a valid ANativeWindow pointer.
    pub unsafe fn set_window(&mut self, window: *mut ndk_ffi::ANativeWindow) {
        ndk_ffi::ANativeWindow_setBuffersGeometry(
            window,
            0, 0,
            ndk_ffi::WINDOW_FORMAT_RGBA_8888,
        );
        self.window = window;
        log::info!("ANativeWindow updated: {}x{}",
            ndk_ffi::ANativeWindow_getWidth(window),
            ndk_ffi::ANativeWindow_getHeight(window));
    }
}

#[cfg(target_os = "android")]
impl SurfaceBridge for AndroidSurfaceBridge {
    fn blit_region(&self, src_buf: &[u8], src_stride: u32, dirty: &Rectangle) {
        unsafe {
            let mut buffer = std::mem::zeroed::<ndk_ffi::ANativeWindow_Buffer>();
            let mut rect = ndk_ffi::ARect {
                left: dirty.min.x,
                top: dirty.min.y,
                right: dirty.max.x,
                bottom: dirty.max.y,
            };

            let ret = ndk_ffi::ANativeWindow_lock(self.window, &mut buffer, &mut rect);
            if ret != 0 {
                log::error!("ANativeWindow_lock failed: {}", ret);
                return;
            }

            // Log buffer dimensions once
            use std::sync::atomic::{AtomicBool, Ordering};
            static LOGGED: AtomicBool = AtomicBool::new(false);
            if !LOGGED.swap(true, Ordering::Relaxed) {
                log::info!("ANativeWindow_Buffer: {}x{} stride={} format={}",
                    buffer.width, buffer.height, buffer.stride, buffer.format);
                log::info!("Source buffer: len={} stride={}", src_buf.len(), src_stride);
            }

            // Copy rows for the dirty region.
            // Source: our RGBA buffer (stride = src_stride bytes)
            // Dest: ANativeWindow buffer (stride = buffer.stride pixels * 4 bytes)
            let dst_stride = buffer.stride as u32 * 4; // Convert pixel stride to byte stride
            let dst_base = buffer.bits as *mut u8;

            let y_start = rect.top as u32;
            let y_end = rect.bottom as u32;
            let x_start = rect.left as u32;
            let x_end = rect.right as u32;
            let row_bytes = (x_end - x_start) as usize * 4;

            for y in y_start..y_end {
                let src_offset = (y * src_stride + x_start * 4) as usize;
                let dst_offset = (y * dst_stride + x_start * 4) as usize;

                if src_offset + row_bytes <= src_buf.len() {
                    std::ptr::copy_nonoverlapping(
                        src_buf.as_ptr().add(src_offset),
                        dst_base.add(dst_offset),
                        row_bytes,
                    );
                }
            }

            ndk_ffi::ANativeWindow_unlockAndPost(self.window);
        }
    }

    fn request_epd_update(&self, region: &Rectangle, waveform: i32, full_refresh: bool) {
        // Attach current thread to JVM (no-op if already attached)
        let mut env = match self.jvm.attach_current_thread() {
            Ok(env) => env,
            Err(e) => {
                log::error!("Failed to attach JVM thread: {}", e);
                return;
            }
        };

        // Call MainActivity.requestEinkUpdate(x, y, w, h, waveform, fullRefresh)
        let result = env.call_method(
            &self.activity_ref,
            "requestEinkUpdate",
            "(IIIIZI)V",
            &[
                jni::objects::JValue::Int(region.min.x),
                jni::objects::JValue::Int(region.min.y),
                jni::objects::JValue::Int(region.width() as i32),
                jni::objects::JValue::Int(region.height() as i32),
                jni::objects::JValue::Bool(full_refresh as u8),
                jni::objects::JValue::Int(waveform),
            ],
        );

        if let Err(e) = result {
            log::error!("JNI call to requestEinkUpdate failed: {}", e);
        }
    }

    fn update_window(&mut self, window_ptr: *mut libc::c_void) {
        unsafe {
            self.set_window(window_ptr as *mut ndk_ffi::ANativeWindow);
        }
    }
}

/// Stub bridge for non-Android platforms (development/testing).
/// Logs calls but doesn't actually render anything.
#[cfg(not(target_os = "android"))]
pub struct StubSurfaceBridge;

#[cfg(not(target_os = "android"))]
impl SurfaceBridge for StubSurfaceBridge {
    fn blit_region(&self, _src_buf: &[u8], _stride: u32, dirty: &Rectangle) {
        log::trace!("StubSurface: blit {}x{} at ({},{})",
            dirty.width(), dirty.height(), dirty.min.x, dirty.min.y);
    }

    fn request_epd_update(&self, region: &Rectangle, waveform: i32, full_refresh: bool) {
        log::trace!("StubSurface: EPD update waveform={} full={} at ({},{} {}x{})",
            waveform, full_refresh,
            region.min.x, region.min.y, region.width(), region.height());
    }
}
