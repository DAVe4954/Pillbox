//! The only `unsafe` in pillboxctl: thin wrappers around the process list and Windows' random
//! numbers.

use windows::Win32::{
    Foundation::CloseHandle,
    Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
};

/// 16 random bytes; `None` if Windows will not give any.
pub fn random() -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    // SAFETY: the buffer is a valid, writable local; no algorithm handle is needed with
    // BCRYPT_USE_SYSTEM_PREFERRED_RNG.
    unsafe { BCryptGenRandom(None, &mut out, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .is_ok()
        .then_some(out)
}

/// One running process: id, parent id, lower-case executable file name.
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

/// A snapshot of all processes; empty if Windows will not give one.
pub fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed before returning. `entry` is a local with its
    // `dwSize` set as the API requires, and the strings are read only up to their first NUL
    // within the fixed-size array.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push(Proc {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase(),
            });
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}
