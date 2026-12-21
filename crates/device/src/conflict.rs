//! Detects Revopoint programs. Windows lets two programs open the HID channel
//! at once, so opening it does not tell us that the scanner is in use.

#![allow(unsafe_code)]

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Name of a running Revopoint scanning program, if there is one.
pub(crate) fn running_revopoint_app() -> windows::core::Result<Option<String>> {
    Ok(process_names()?.into_iter().find(|n| is_revopoint(n)))
}

fn is_revopoint(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["revoscan", "revo scan", "revometro", "revo metro"]
        .iter()
        .any(|p| name.starts_with(p))
}

fn process_names() -> windows::core::Result<Vec<String>> {
    let mut names = Vec::new();
    // SAFETY: the snapshot handle is valid until closed below, and `entry` is a
    // properly sized structure that outlives every call.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            let end = entry.szExeFile.iter().position(|&c| c == 0);
            let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
            names.push(String::from_utf16_lossy(name));
            next = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot)?;
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_revopoint_programs() {
        assert!(is_revopoint("RevoScan6.exe"));
        assert!(is_revopoint("Revo Metro.exe"));
        assert!(!is_revopoint("explorer.exe"));
        assert!(!is_revopoint("scanner.exe"));
    }

    #[test]
    fn lists_running_programs() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().into_owned();
        assert!(process_names().unwrap().contains(&me));
    }
}
