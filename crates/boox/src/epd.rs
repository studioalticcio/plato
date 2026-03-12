/// EpdController JNI bridge for Boox devices.
///
/// This module provides the Rust side of the JNI interface to
/// Onyx's EpdController. The Kotlin/Java counterpart lives in
/// the Android project (app/src/main/java/.../EpdBridge.kt).
///
/// Reference implementation:
/// https://github.com/koreader/android-luajit-launcher/blob/master/
///   app/src/main/java/org/koreader/launcher/device/epd/qualcomm/QualcommEPDController.kt

/// Waveform modes as used by the Qualcomm EPD driver on Boox Note Air 3.
///
/// These values come from KOReader's reverse engineering of the
/// Onyx SDK's EpdController constants.
#[repr(i32)]
#[allow(dead_code)]
#[derive(Debug, Copy, Clone)]
pub enum EinkWaveformMode {
    /// Direct Update — fast, 1-bit (like A2). Good for UI elements.
    Du = 1,
    /// Grayscale Clearing 16 — full 16-level grayscale. Best quality.
    Gc16 = 2,
    /// Animation mode — fastest, lowest quality.
    A2 = 4,
}

/// Update scheme constants from Onyx SDK.
#[repr(i32)]
#[allow(dead_code)]
#[derive(Debug, Copy, Clone)]
pub enum EinkUpdateScheme {
    /// Partial update (no flash)
    Partial = 0,
    /// Full update (with flash, clears ghosting)
    Full = 32,
}

/// Quality mode constants for Onyx's EpdController.
#[allow(dead_code)]
pub mod quality {
    /// High quality — GC16, slowest
    pub const HIGH: i32 = 1;
    /// Normal quality — GLR16/REAGL
    pub const NORMAL: i32 = 2;
    /// Fast mode — DU
    pub const FAST: i32 = 3;
    /// A2 quality — binary, fastest
    pub const A2: i32 = 4;
    /// A2 with dithering
    pub const A2_DITHER: i32 = 2308;
}

// TODO: JNI implementation
//
// The actual JNI bridge will:
// 1. Get the JavaVM pointer from android_activity/ndk-glue
// 2. Find the EpdController class
// 3. Call static methods:
//    - EpdController.setViewDefaultUpdateMode(view, mode)
//    - EpdController.applyGammaCorrection(enable, value)
//    - EpdController.invalidate(view, mode)
//    - EpdController.refreshScreen(view, mode)
//
// KOReader's approach (which we'll follow):
//   val epd = QualcommEPDController()
//   epd.setEpdMode(view, EINK_WAVEFORM_MODE_GC16, 0, 0, EINK_WAVEFORM_UPDATE_FULL)
//
// From Rust via JNI:
//   let env = vm.attach_current_thread()?;
//   let class = env.find_class("android/view/View")?;
//   // ... call Onyx SDK methods
