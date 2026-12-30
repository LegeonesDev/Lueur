//! Consommation de la carte graphique, par la bibliothèque de mesure de NVIDIA (NVML).

use super::sys::system_proc;
use std::ffi::c_void;

const DLL: &str = "nvml.dll";

pub struct Power {
    card: *mut c_void,
    usage: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
}

impl Power {
    pub fn open() -> Option<Self> {
        // SAFETY : signatures publiques de nvml.h.
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(system_proc(DLL, c"nvmlInit_v2")?);
            let find: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32 = std::mem::transmute(system_proc(DLL, c"nvmlDeviceGetHandleByIndex_v2")?);
            let usage = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut u32) -> i32>(system_proc(DLL, c"nvmlDeviceGetPowerUsage")?);
            let mut card = std::ptr::null_mut();
            (init() == 0 && find(0, &mut card) == 0).then_some(Self { card, usage })
        }
    }

    pub fn watts(&self) -> Option<f32> {
        let mut mw = 0;
        (unsafe { (self.usage)(self.card, &mut mw) } == 0).then_some(mw as f32 / 1000.0)
    }
}
