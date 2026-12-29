//! Accès à PawnIO, le pilote signé qui exécute les modules signés de `assets/`.
//! Réservé à l'assistant administrateur.

use crate::sys;
use anyhow::{ensure, Context, Result};
use std::ffi::{c_void, CStr};

const DLL: &str = r"C:\Program Files\PawnIO\PawnIOLib.dll";

type Handle = *mut c_void;
type Open = unsafe extern "system" fn(*mut Handle) -> i32;
type Load = unsafe extern "system" fn(Handle, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(Handle, *const i8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type Close = unsafe extern "system" fn(Handle) -> i32;

pub struct Pawn {
    handle: Handle,
    execute: Execute,
    close: Close,
}

impl Pawn {
    pub fn open(module: &[u8]) -> Result<Self> {
        let get = |name: &CStr| sys::dll_proc(DLL, name).context("PawnIO n'est pas installé");
        // SAFETY : signatures de PawnIOLib.h 2.2.0.
        let (open, load, execute, close) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Open>(get(c"pawnio_open")?),
                std::mem::transmute::<*mut c_void, Load>(get(c"pawnio_load")?),
                std::mem::transmute::<*mut c_void, Execute>(get(c"pawnio_execute")?),
                std::mem::transmute::<*mut c_void, Close>(get(c"pawnio_close")?),
            )
        };
        let mut handle = std::ptr::null_mut();
        let r = unsafe { open(&mut handle) };
        ensure!(r >= 0 && !handle.is_null(), "PawnIO refuse l'accès ({r:08X})");
        let pawn = Self { handle, execute, close };
        let r = unsafe { load(handle, module.as_ptr(), module.len()) };
        ensure!(r >= 0, "module PawnIO refusé ({r:08X})");
        Ok(pawn)
    }

    pub fn call(&self, name: &CStr, input: &[u64], output: &mut [u64]) -> Result<()> {
        let mut n = 0;
        let r = unsafe { (self.execute)(self.handle, name.as_ptr().cast(), input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut n) };
        ensure!(r >= 0, "erreur PawnIO {r:08X}");
        Ok(())
    }
}

impl Drop for Pawn {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle) };
    }
}
