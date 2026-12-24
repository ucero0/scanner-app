//! Finds other programs that may be using the scanner. Windows lets two programs
//! open the HID channel at once, so opening it does not tell us.

#![allow(unsafe_code)]

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Name of a running program that starts with one of `names`, if there is one.
/// They must be in small letters.
pub(crate) fn running_program(names: &[&str]) -> windows::core::Result<Option<String>> {
    Ok(process_names()?.into_iter().find(|p| is_one_of(p, names)))
}

fn is_one_of(program: &str, names: &[&str]) -> bool {
    let program = program.to_ascii_lowercase();
    names.iter().any(|name| program.starts_with(name))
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
    fn recognises_programs_by_the_start_of_their_name() {
        let names = ["revoscan", "revo metro"];
        assert!(is_one_of("RevoScan6.exe", &names));
        assert!(is_one_of("Revo Metro.exe", &names));
        assert!(!is_one_of("explorer.exe", &names));
        assert!(!is_one_of("scanner.exe", &names));
    }

    #[test]
    fn lists_running_programs() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().into_owned();
        assert!(process_names().unwrap().contains(&me));
    }
}
