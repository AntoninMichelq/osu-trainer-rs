//! Accès au processus osu! sous Windows (lecture seule).

use std::ffi::c_void;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{
    VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use crate::{ProcessMemory, Region, RegionKind};

const STILL_ACTIVE: u32 = 259;

/// PID d'osu!.exe s'il tourne.
pub fn find_osu_process() -> Option<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if is_osu_exe(&entry.szExeFile[..len]) {
                found = Some(entry.th32ProcessID);
                break;
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        found
    }
}

/// Compare sans allouer : appelé pour chaque processus du PC tant qu'osu! n'est pas lancé.
fn is_osu_exe(name: &[u16]) -> bool {
    let lower = |c: u16| u8::try_from(c).map_or(c, |b| b.to_ascii_lowercase().into());
    name.iter().map(|&c| lower(c)).eq("osu!.exe".encode_utf16())
}

/// Processus ouvert en lecture.
pub struct WindowsProcess {
    handle: HANDLE,
    pub pid: u32,
}

// Le handle n'est utilisé qu'en lecture ; Windows autorise son usage depuis n'importe quel thread.
unsafe impl Send for WindowsProcess {}
unsafe impl Sync for WindowsProcess {}

impl WindowsProcess {
    pub fn open(pid: u32) -> std::io::Result<Self> {
        let handle = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { handle, pid })
    }

    /// Chemin complet d'osu!.exe (pour trouver le dossier d'osu! et sa config).
    pub fn exe_path(&self) -> Option<PathBuf> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(self.handle, 0, buf.as_mut_ptr(), &mut len) } != 0;
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

impl ProcessMemory for WindowsProcess {
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                self.handle,
                addr as usize as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut read,
            )
        } != 0;
        ok && read == buf.len()
    }

    fn regions(&self) -> Vec<Region> {
        let mut out = Vec::new();
        let mut addr: u64 = 0x10000;
        while addr < 0xFFFF_0000 {
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let n = unsafe {
                VirtualQueryEx(
                    self.handle,
                    addr as usize as *const c_void,
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if n == 0 || info.RegionSize == 0 {
                break;
            }
            let start = info.BaseAddress as u64;
            let readable = info.State == MEM_COMMIT && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0;
            let exec = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
            // Les zones énormes (> 64 Mo) ne contiennent pas le code d'osu! et rendraient la recherche lente.
            if readable && start + (info.RegionSize as u64) <= 0xFFFF_FFFF && info.RegionSize <= 64 << 20 {
                let kind = match (info.Protect & exec != 0, info.Type == MEM_IMAGE) {
                    (false, _) => RegionKind::Data,
                    (true, true) => RegionKind::Image,
                    (true, false) => RegionKind::Jit,
                };
                out.push(Region { start: start as u32, size: info.RegionSize, kind });
            }
            addr = start + info.RegionSize as u64;
        }
        out
    }

    fn is_alive(&self) -> bool {
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(self.handle, &mut code) != 0 && code == STILL_ACTIVE }
    }
}

impl Drop for WindowsProcess {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_du_processus() {
        let is_osu = |s: &str| is_osu_exe(&s.encode_utf16().collect::<Vec<_>>());
        assert!(is_osu("osu!.exe") && is_osu("OSU!.EXE"));
        assert!(!is_osu("osu!.exe2") && !is_osu("osu.exe") && !is_osu(""));
    }
}
