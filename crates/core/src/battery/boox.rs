use anyhow::Error;
use super::{Battery, Status};

/// Battery implementation for Android/Boox using BatteryManager via JNI.
///
/// Values are polled from the main loop via JNI calls to
/// `MainActivity.getBatteryCapacity()` and `getBatteryStatus()`.
/// The atomics are set by the main loop after each JNI call.
use std::sync::atomic::{AtomicI32, Ordering};

/// Battery capacity percentage (0-100), set by JNI bridge in main loop.
/// -1 means not yet polled.
pub static BOOX_BATTERY_CAPACITY: AtomicI32 = AtomicI32::new(-1);

/// Battery status from Android BatteryManager, set by JNI bridge.
/// Values: 0=Unknown, 1=Charging, 2=Discharging, 3=NotCharging, 4=Full
pub static BOOX_BATTERY_STATUS: AtomicI32 = AtomicI32::new(0);

pub struct BooxBattery;

impl BooxBattery {
    pub fn new() -> Result<BooxBattery, Error> {
        Ok(BooxBattery)
    }
}

impl Battery for BooxBattery {
    fn capacity(&mut self) -> Result<Vec<f32>, Error> {
        let cap = BOOX_BATTERY_CAPACITY.load(Ordering::Relaxed);
        if cap >= 0 {
            Ok(vec![cap as f32])
        } else {
            // Not yet polled — return placeholder
            Ok(vec![50.0])
        }
    }

    fn status(&mut self) -> Result<Vec<Status>, Error> {
        let raw = BOOX_BATTERY_STATUS.load(Ordering::Relaxed);
        let status = match raw {
            1 => Status::Charging,       // BATTERY_STATUS_CHARGING
            4 => Status::Charged,        // BATTERY_STATUS_FULL
            2 | 3 => Status::Discharging, // DISCHARGING or NOT_CHARGING
            _ => Status::Discharging,
        };
        Ok(vec![status])
    }
}
