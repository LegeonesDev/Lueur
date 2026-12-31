//! Carte graphique : puissance, charge et mémoire, par la bibliothèque de mesure de
//! NVIDIA (NVML).

use super::sys::system_proc;
use std::ffi::{c_void, CStr};

const DLL: &str = "nvml.dll";

type Read<T> = unsafe extern "C" fn(*mut c_void, *mut T) -> i32;

/// Fonction de NVML qui remplit une valeur ; absente d'un vieux pilote, elle ne sert pas.
///
/// SAFETY : `T` doit avoir la forme écrite par `name` dans nvml.h.
unsafe fn reader<T>(name: &CStr) -> Option<Read<T>> {
    system_proc(DLL, name).map(|p| std::mem::transmute::<*mut c_void, Read<T>>(p))
}

pub struct Card {
    card: *mut c_void,
    power: Option<Read<u32>>,
    load: Option<Read<[u32; 2]>>,
    memory: Option<Read<[u64; 3]>>,
    brakes: Option<Read<u64>>,
}

/// Ce qui empêche la carte d'aller plus vite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Brakes {
    pub heat: bool,
    pub power: bool,
}

impl Brakes {
    fn from(bits: u64) -> Self {
        Self { heat: bits & (0x20 | 0x40) != 0, power: bits & (0x04 | 0x80) != 0 }
    }
}

impl Card {
    pub fn open() -> Option<Self> {
        // SAFETY : signatures publiques de nvml.h.
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(system_proc(DLL, c"nvmlInit_v2")?);
            let find: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32 = std::mem::transmute(system_proc(DLL, c"nvmlDeviceGetHandleByIndex_v2")?);
            let mut card = std::ptr::null_mut();
            (init() == 0 && find(0, &mut card) == 0).then(|| Self {
                card,
                power: reader(c"nvmlDeviceGetPowerUsage"),
                load: reader(c"nvmlDeviceGetUtilizationRates"),
                memory: reader(c"nvmlDeviceGetMemoryInfo"),
                brakes: reader(c"nvmlDeviceGetCurrentClocksThrottleReasons"),
            })
        }
    }

    fn get<T: Default>(&self, f: Option<Read<T>>) -> Option<T> {
        let mut v = T::default();
        (unsafe { f?(self.card, &mut v) } == 0).then_some(v)
    }

    pub fn watts(&self) -> Option<f32> {
        self.get(self.power).map(|mw| mw as f32 / 1000.0)
    }

    /// Charge en %.
    pub fn load(&self) -> Option<f32> {
        self.get(self.load).map(|l| l[0] as f32)
    }

    /// Mémoire prise et totale, en octets.
    pub fn memory(&self) -> Option<(u64, u64)> {
        self.get(self.memory).map(|[total, _, used]| (used, total)).filter(|m| m.1 > 0)
    }

    pub fn brakes(&self) -> Brakes {
        self.get(self.brakes).map(Brakes::from).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brakes_are_told_apart() {
        assert_eq!([0, 1, 4, 0x20, 0x44].map(Brakes::from).map(|b| (b.heat, b.power)), [(false, false), (false, false), (false, true), (true, false), (true, true)]);
    }
}
