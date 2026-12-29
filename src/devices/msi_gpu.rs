//! MSI RTX 3080 Gaming X Trio, via l'I2C du pilote NVIDIA (NVAPI).
//! Protocole : OpenRGB, MSIGPUController (GPL-2.0-or-later).

use super::{sys, RgbDevice, Zone};
use crate::effects::{EffectConfig, Kind};
use crate::types::Rgb;
use anyhow::{bail, ensure, Context, Result};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::Duration;

const PCI_DEVICE: u32 = 0x2206_10DE;
const PCI_SUBSYSTEM: u32 = 0x3892_1462;
const I2C_ADDR: u8 = 0x68;

#[repr(C)]
struct I2cInfo {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    dev_address: u8,
    reg_address: *mut u8,
    reg_size: u32,
    data: *mut u8,
    size: u32,
    speed: u32,
    speed_khz: u32,
    port_id: u8,
    is_port_id_set: u32,
}

#[repr(C)]
#[derive(Default)]
struct ThermalSettings {
    version: u32,
    count: u32,
    sensors: [[i32; 5]; 3],
}

type Query = unsafe extern "C" fn(u32) -> *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type EnumGpus = unsafe extern "C" fn(*mut *mut c_void, *mut i32) -> i32;
type PciIds = unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
type I2c = unsafe extern "C" fn(*mut c_void, *mut I2cInfo, *mut u32) -> i32;
type Thermal = unsafe extern "C" fn(*mut c_void, u32, *mut ThermalSettings) -> i32;

pub struct NvGpu {
    handle: *mut c_void,
    i2c_read: I2c,
    i2c_write: I2c,
    thermal: Option<Thermal>,
    pub device: u32,
    pub subsystem: u32,
}
unsafe impl Send for NvGpu {}

impl NvGpu {
    pub fn first() -> Result<Self> {
        let q = sys::system_proc("nvapi64.dll", c"nvapi_QueryInterface").context("pilote NVIDIA absent")?;
        // SAFETY : signatures publiques de NVAPI, pointeurs nuls vérifiés avant usage.
        unsafe {
            let q: Query = std::mem::transmute(q);
            let get = |id: u32| {
                let p = q(id);
                (!p.is_null()).then_some(p)
            };
            let init: Init = std::mem::transmute(get(0x0150_E828).context("NVAPI init")?);
            ensure!(init() == 0, "NVAPI : initialisation refusée");
            let enum_gpus: EnumGpus = std::mem::transmute(get(0xE5AC_921F).context("NVAPI enum")?);
            let pci: PciIds = std::mem::transmute(get(0x2DDF_B66E).context("NVAPI pci")?);
            let i2c_read: I2c = std::mem::transmute(get(0x4D7B_0709).context("NVAPI i2c")?);
            let i2c_write: I2c = std::mem::transmute(get(0x283A_C65A).context("NVAPI i2c")?);
            let thermal = get(0xE364_0A56).map(|p| std::mem::transmute::<*mut c_void, Thermal>(p));
            let mut handles = [std::ptr::null_mut(); 64];
            let mut n = 0;
            ensure!(enum_gpus(handles.as_mut_ptr(), &mut n) == 0 && n > 0, "aucun GPU NVIDIA");
            let (mut device, mut subsystem, mut rev, mut ext) = (0, 0, 0, 0);
            ensure!(pci(handles[0], &mut device, &mut subsystem, &mut rev, &mut ext) == 0, "NVAPI : identifiant illisible");
            Ok(Self { handle: handles[0], i2c_read, i2c_write, thermal, device, subsystem })
        }
    }

    pub fn temperature(&self) -> Option<f32> {
        let mut t = ThermalSettings { version: std::mem::size_of::<ThermalSettings>() as u32 | (2 << 16), ..Default::default() };
        let r = unsafe { (self.thermal?)(self.handle, 15, &mut t) };
        (r == 0 && t.count > 0).then(|| t.sensors[0][3] as f32)
    }

    /// Le bus I2C du GPU est partagé avec le pilote : une collision se retente.
    fn transfer(&self, write: bool, reg: u8, value: u8) -> Result<u8> {
        for _ in 0..4 {
            if let Ok(v) = self.transfer_once(write, reg, value) {
                return Ok(v);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        self.transfer_once(write, reg, value)
    }

    fn transfer_once(&self, write: bool, reg: u8, value: u8) -> Result<u8> {
        let (mut reg, mut data) = (reg, [value; 4]);
        let mut info = I2cInfo {
            version: std::mem::size_of::<I2cInfo>() as u32 | (3 << 16),
            display_mask: 0,
            is_ddc_port: 0,
            dev_address: I2C_ADDR << 1,
            reg_address: &mut reg,
            reg_size: 1,
            data: data.as_mut_ptr(),
            size: 1,
            speed: 0xFFFF,
            speed_khz: 0,
            port_id: 1,
            is_port_id_set: 1,
        };
        let mut unknown = 0;
        let f = if write { self.i2c_write } else { self.i2c_read };
        let r = unsafe { f(self.handle, &mut info, &mut unknown) };
        if r != 0 {
            bail!("GPU : erreur I2C {r}");
        }
        Ok(data[0])
    }

    pub fn read(&self, reg: u8) -> Result<u8> {
        self.transfer(false, reg, 0)
    }
}

pub struct Gpu {
    nv: NvGpu,
    ready: bool,
    /// Luminosité et vitesse de l'arc-en-ciel intégré, s'il tourne.
    rainbow: Option<(u8, u8)>,
}

/// État d'origine, lu une seule fois : une reconnexion ne doit pas l'écraser.
static BEFORE: OnceLock<Vec<(u8, u8)>> = OnceLock::new();

/// Registres modifiés : luminosité, vitesse, couleur 1, puis mode (en dernier).
const TOUCHED: [u8; 6] = [0x36, 0x38, 0x30, 0x31, 0x32, 0x22];

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let nv = NvGpu::first()?;
    ensure!(
        nv.device == PCI_DEVICE && nv.subsystem == PCI_SUBSYSTEM,
        "carte non reconnue ({:08X}/{:08X}), écriture refusée",
        nv.device,
        nv.subsystem
    );
    let before = TOUCHED.iter().map(|r| Ok((*r, nv.read(*r)?))).collect::<Result<_>>()?;
    BEFORE.get_or_init(|| before);
    Ok(Box::new(Gpu { nv, ready: false, rainbow: None }))
}

impl RgbDevice for Gpu {
    fn zones(&self) -> Vec<Zone> {
        vec![Zone { id: "gpu".into(), name: "Carte graphique".into(), leds: vec![[0.5, 0.5]], default_rect: [150.0, 98.0, 100.0, 16.0] }]
    }

    fn details(&self) -> String {
        "1 zone de couleur, arc-en-ciel intégré".into()
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        let c = colors.first().copied().unwrap_or_default();
        if !self.ready {
            self.nv.transfer(true, 0x36, 100)?;
            self.nv.transfer(true, 0x22, 0x13)?;
            self.ready = true;
            self.rainbow = None;
        }
        self.nv.transfer(true, 0x26, 0x00)?;
        for (reg, v) in [(0x30, c.r), (0x31, c.g), (0x32, c.b)] {
            self.nv.transfer(true, reg, v)?;
        }
        Ok(())
    }

    /// En pilotage direct la carte n'a qu'une couleur pour toutes ses LED ; seul
    /// son mode intégré affiche un vrai arc-en-ciel.
    fn native(&mut self, effect: &EffectConfig, level: f32) -> Result<bool> {
        if effect.kind != Kind::Rainbow || level <= 0.0 {
            return Ok(false);
        }
        let speed = match effect.speed {
            s if s < 0.33 => 0x04,
            s if s < 0.67 => 0x02,
            _ => 0x01,
        };
        // même courbe que les autres LED : 50 % à l'œil = 22 % de puissance
        let want = ((level.powf(2.2) * 100.0).ceil().min(100.0) as u8, speed);
        if self.rainbow != Some(want) {
            self.nv.transfer(true, 0x36, want.0)?;
            self.nv.transfer(true, 0x38, want.1)?;
            self.nv.transfer(true, 0x22, 0x08)?;
            self.rainbow = Some(want);
            self.ready = false;
        }
        Ok(true)
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(100)
    }

    fn refresh_interval(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn release(&mut self) {
        for (r, v) in BEFORE.get().into_iter().flatten() {
            let _ = self.nv.transfer(true, *r, *v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_sizes_match_nvapi() {
        assert_eq!(std::mem::size_of::<I2cInfo>(), 64);
        assert_eq!(std::mem::size_of::<ThermalSettings>(), 68);
    }
}
