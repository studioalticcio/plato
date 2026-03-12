use std::sync::{Arc, Mutex};
use anyhow::Error;
use crate::color::Color;
use crate::geom::Rectangle;
use super::{UpdateMode, Framebuffer};

/// Waveform modes matching Onyx/Qualcomm EPD controller.
/// Reference: KOReader's QualcommEPDController.kt
#[repr(i32)]
#[allow(dead_code)]
#[derive(Debug, Copy, Clone)]
pub enum BooxWaveform {
    /// Direct Update — fast partial, 1-bit equivalent (~200ms)
    Du = 1,
    /// Grayscale Clearing 16 — full 16-level grayscale, best quality (~600ms)
    Gc16 = 2,
    /// Animation mode — fastest binary refresh (~100ms)
    A2 = 4,
    /// REGAL — Reduced Ghosting, 16-level grayscale with ghosting reduction.
    /// Best mode for reading text. Maps to UpdateMode.REGAL in Onyx SDK.
    Regal = 6,
}

/// Maps Plato's UpdateMode to Boox waveform + full-refresh flag.
fn map_update_mode(mode: UpdateMode) -> (BooxWaveform, bool) {
    match mode {
        UpdateMode::Gui => (BooxWaveform::Regal, false),
        UpdateMode::Partial => (BooxWaveform::Regal, false),
        UpdateMode::Full => (BooxWaveform::Gc16, true),
        UpdateMode::Fast => (BooxWaveform::Du, false),
        UpdateMode::FastMono => (BooxWaveform::Du, false),
    }
}

/// Raw pointer to an ANativeWindow, provided by the Android launcher.
/// This is the surface we blit pixels to on each `update()` call.
///
/// # Safety
/// The pointer must remain valid for the lifetime of the BooxFramebuffer.
/// The Android launcher is responsible for managing the window lifecycle
/// and calling `set_native_window(None)` before the surface is destroyed.
#[derive(Clone)]
pub struct NativeWindowHandle {
    /// Opaque pointer to ANativeWindow (from NDK).
    /// NULL if no surface is currently attached.
    ptr: *mut libc::c_void,
}

unsafe impl Send for NativeWindowHandle {}
unsafe impl Sync for NativeWindowHandle {}

impl NativeWindowHandle {
    pub fn null() -> Self {
        NativeWindowHandle { ptr: std::ptr::null_mut() }
    }

    pub fn from_ptr(ptr: *mut libc::c_void) -> Self {
        NativeWindowHandle { ptr }
    }

    pub fn is_valid(&self) -> bool {
        !self.ptr.is_null()
    }

    pub fn as_ptr(&self) -> *mut libc::c_void {
        self.ptr
    }
}

/// Callback interface for the Android launcher to handle surface
/// blitting and e-ink refresh requests.
///
/// The launcher implements this trait and passes it to BooxFramebuffer.
/// This decouples the framebuffer from JNI/NDK details so the core
/// library stays Android-free (all Android-specific code lives in
/// the boox crate).
pub trait SurfaceBridge: Send {
    /// Lock the ANativeWindow surface, copy the dirty region from `src_buf`
    /// into the surface buffer, and unlock it.
    ///
    /// - `src_buf`: The full RGBA pixel buffer (width * height * 4 bytes)
    /// - `stride`: Source buffer stride in bytes
    /// - `dirty`: The rectangle that was modified and needs blitting
    ///
    /// The implementation should:
    /// 1. `ANativeWindow_lock(window, &buffer, &dirty_rect)`
    /// 2. Copy rows from src_buf into buffer.bits for the dirty region
    /// 3. `ANativeWindow_unlockAndPost(window)`
    fn blit_region(&self, src_buf: &[u8], stride: u32, dirty: &Rectangle);

    /// Request an e-ink waveform refresh for the given region.
    ///
    /// The implementation should call `EpdController` via JNI:
    /// - `waveform`: One of the `BooxWaveform` values
    /// - `full_refresh`: If true, flash the entire region (clears ghosting)
    fn request_epd_update(&self, region: &Rectangle, waveform: i32, full_refresh: bool);

    /// Update the native window pointer after a window recreation event.
    /// Default no-op for platforms that don't need this.
    fn update_window(&mut self, _window_ptr: *mut libc::c_void) {}
}

/// Framebuffer implementation for Boox e-ink tablets.
///
/// Renders into an internal RGBA buffer, then blits dirty regions
/// to the ANativeWindow surface on each `update()` call. E-ink
/// waveform control is delegated to the `SurfaceBridge`.
///
/// This two-stage approach (render to buffer, then blit) is used because:
/// 1. ANativeWindow_lock() gives a temporary pointer that must be unlocked
///    quickly — we can't hold it across the entire render pass.
/// 2. Plato's rendering is incremental (many small set_pixel calls per frame),
///    so we accumulate changes in our buffer and flush once on update().
/// 3. The internal buffer also serves as a readable backing store for
///    blending operations (set_blended_pixel reads the current pixel value).
pub struct BooxFramebuffer {
    /// Internal RGBA pixel buffer. Plato renders into this.
    buf: Vec<u8>,
    width: u32,
    height: u32,
    stride: u32,
    token: u32,
    monochrome: bool,
    dithered: bool,
    inverted: bool,
    rotation: i8,
    /// Bridge to the Android surface and EPD controller.
    /// None when running without a display (testing/headless).
    bridge: Option<Arc<Mutex<dyn SurfaceBridge>>>,
}

impl BooxFramebuffer {
    /// Create a framebuffer for the given dimensions.
    /// The buffer is initialized to white (0xFF).
    pub fn new(width: u32, height: u32) -> BooxFramebuffer {
        let stride = width * 4; // RGBA
        let buf = vec![0xFFu8; (height * stride) as usize];

        BooxFramebuffer {
            buf,
            width,
            height,
            stride,
            token: 0,
            monochrome: false,
            dithered: false,
            inverted: false,
            rotation: 0,
            bridge: None,
        }
    }

    /// Attach the Android surface bridge.
    /// Called by the launcher after obtaining the ANativeWindow.
    pub fn set_bridge(&mut self, bridge: Arc<Mutex<dyn SurfaceBridge>>) {
        self.bridge = Some(bridge);
    }

    /// Detach the surface bridge (e.g., when the surface is destroyed).
    pub fn clear_bridge(&mut self) {
        self.bridge = None;
    }

    /// Direct access to the pixel buffer (for bulk operations).
    pub fn buffer(&self) -> &[u8] {
        &self.buf
    }

    /// Mutable access to the pixel buffer.
    pub fn buffer_mut(&mut self) -> &mut [u8] {
        &mut self.buf
    }

    #[inline]
    fn pixel_offset(&self, x: u32, y: u32) -> usize {
        (y * self.stride + x * 4) as usize
    }

    /// Write a gray value to a pixel (RGBA format: R=G=B=gray, A=0xFF).
    #[inline]
    fn write_gray(&mut self, offset: usize, gray: u8) {
        self.buf[offset] = gray;
        self.buf[offset + 1] = gray;
        self.buf[offset + 2] = gray;
        self.buf[offset + 3] = 0xFF;
    }

    /// Read the gray value from a pixel (uses R channel).
    #[inline]
    fn read_gray(&self, offset: usize) -> u8 {
        self.buf[offset]
    }
}

impl Framebuffer for BooxFramebuffer {
    fn set_pixel(&mut self, x: u32, y: u32, color: Color) {
        if x >= self.width || y >= self.height {
            return;
        }
        let offset = self.pixel_offset(x, y);
        let c = if self.inverted { 255 - color.gray() } else { color.gray() };
        self.write_gray(offset, c);
    }

    fn set_blended_pixel(&mut self, x: u32, y: u32, color: Color, alpha: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let offset = self.pixel_offset(x, y);
        let new_gray = color.gray() as f32;
        let old_gray = self.read_gray(offset) as f32;
        let c = (alpha * new_gray + (1.0 - alpha) * old_gray) as u8;
        let c = if self.inverted { 255 - c } else { c };
        self.write_gray(offset, c);
    }

    fn invert_region(&mut self, rect: &Rectangle) {
        for y in rect.min.y..rect.max.y {
            for x in rect.min.x..rect.max.x {
                if (x as u32) < self.width && (y as u32) < self.height {
                    let offset = self.pixel_offset(x as u32, y as u32);
                    let c = 255 - self.buf[offset];
                    self.write_gray(offset, c);
                }
            }
        }
    }

    fn shift_region(&mut self, rect: &Rectangle, drift: u8) {
        for y in rect.min.y..rect.max.y {
            for x in rect.min.x..rect.max.x {
                if (x as u32) < self.width && (y as u32) < self.height {
                    let offset = self.pixel_offset(x as u32, y as u32);
                    let c = self.buf[offset].saturating_add(drift);
                    self.write_gray(offset, c);
                }
            }
        }
    }

    fn update(&mut self, rect: &Rectangle, mode: UpdateMode) -> Result<u32, Error> {
        self.token += 1;

        if let Some(ref bridge) = self.bridge {
            let (waveform, full) = map_update_mode(mode);

            if let Ok(b) = bridge.lock() {
                // Step 1: Blit the dirty region from our buffer to ANativeWindow
                b.blit_region(&self.buf, self.stride, rect);

                // Step 2: Request e-ink waveform refresh for the region
                b.request_epd_update(rect, waveform as i32, full);
            }
        }

        Ok(self.token)
    }

    fn wait(&self, _token: u32) -> Result<i32, Error> {
        // Boox EPD updates are asynchronous from the app's perspective.
        // The e-ink controller handles synchronization internally.
        Ok(0)
    }

    fn save(&self, path: &str) -> Result<(), Error> {
        use std::fs::File;
        use std::io::BufWriter;
        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.buf)?;
        Ok(())
    }

    fn set_rotation(&mut self, n: i8) -> Result<(u32, u32), Error> {
        self.rotation = n;
        if n % 2 != 0 {
            Ok((self.height, self.width))
        } else {
            Ok((self.width, self.height))
        }
    }

    fn set_monochrome(&mut self, enable: bool) { self.monochrome = enable; }
    fn set_dithered(&mut self, enable: bool) { self.dithered = enable; }
    fn set_inverted(&mut self, enable: bool) { self.inverted = enable; }
    fn monochrome(&self) -> bool { self.monochrome }
    fn dithered(&self) -> bool { self.dithered }
    fn inverted(&self) -> bool { self.inverted }
    fn width(&self) -> u32 { self.width }
    fn height(&self) -> u32 { self.height }

    fn rotation(&self) -> i8 { self.rotation }

    fn update_bridge_window(&mut self, window_ptr: *mut libc::c_void) {
        if let Some(ref bridge) = self.bridge {
            if let Ok(mut b) = bridge.lock() {
                b.update_window(window_ptr);
            }
        }
    }
}
