//! Desktop entry point for Plato Boox (development/testing).
//!
//! The Android entry point lives in lib.rs (android_main).
//! This binary is only built for the host target.

#[cfg(not(target_os = "android"))]
mod epd;
#[cfg(not(target_os = "android"))]
mod surface;

fn main() {
    #[cfg(not(target_os = "android"))]
    {
        desktop_main().unwrap();
    }
    #[cfg(target_os = "android")]
    {
        eprintln!("This binary is for desktop testing only. On Android, use the library.");
    }
}

#[cfg(not(target_os = "android"))]
fn desktop_main() -> Result<(), plato_core::anyhow::Error> {
    use std::sync::{Arc, Mutex};
    use plato_core::anyhow::Error;
    use plato_core::framebuffer::{Framebuffer, BooxFramebuffer};
    use plato_core::device::CURRENT_DEVICE;

    std::env::set_var("PRODUCT", "boox_noteair3bw");

    let mut fb = BooxFramebuffer::new(1404, 1872);
    let bridge = Arc::new(Mutex::new(surface::StubSurfaceBridge));
    fb.set_bridge(bridge);

    eprintln!("Plato Boox (desktop stub)");
    eprintln!("Device: {}", CURRENT_DEVICE.model);
    eprintln!("Framebuffer: 1404x1872");

    Ok(())
}
