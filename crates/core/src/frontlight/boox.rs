use std::sync::atomic::{AtomicI32, Ordering};
use super::{Frontlight, LightLevels};

/// Global values that the JNI bridge can read.
pub static BOOX_BRIGHTNESS: AtomicI32 = AtomicI32::new(-1); // -1 = no change
pub static BOOX_WARMTH: AtomicI32 = AtomicI32::new(-1);

/// Frontlight implementation for Boox e-readers.
///
/// Stores intensity/warmth values and signals them via global atomics
/// so the JNI bridge in the main loop can forward them to the Kotlin side.
pub struct BooxFrontlight {
    intensity: f32,
    warmth: f32,
}

impl BooxFrontlight {
    pub fn new(intensity: f32, warmth: f32) -> BooxFrontlight {
        BooxFrontlight { intensity, warmth }
    }
}

impl Frontlight for BooxFrontlight {
    fn set_intensity(&mut self, value: f32) {
        self.intensity = value.clamp(0.0, 100.0);
        BOOX_BRIGHTNESS.store(self.intensity as i32, Ordering::Relaxed);
    }

    fn set_warmth(&mut self, value: f32) {
        self.warmth = value.clamp(0.0, 100.0);
        BOOX_WARMTH.store(self.warmth as i32, Ordering::Relaxed);
    }

    fn levels(&self) -> LightLevels {
        LightLevels {
            intensity: self.intensity,
            warmth: self.warmth,
        }
    }
}
