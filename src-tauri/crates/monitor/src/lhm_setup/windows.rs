use std::ffi::c_void;
use std::path::{Path, PathBuf};

use super::Asked;
use crate::win32::{Guid, Handle, ProcessEntry, CloseHandle, CoInitializeEx, CoTaskMemFree, CoUninitialize, ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSecurityDescriptorToSecurityDescriptorW, CreateToolhelp32Snapshot, GetExitCodeProcess, GetLastError, LocalFree, OpenProcess, Process32FirstW, Process32NextW, QueryFullProcessImageNameW, ShellExecuteW, WaitForSingleObject};
#[cfg(test)]
use crate::win32::{GetCurrentProcess, GetTokenInformation, OpenProcessToken};

// SHELLEXECUTEINFOW.
#[repr(C)]
struct ExecInfo {
    size: u32,
    mask: u32,
    hwnd: isize,
    verb: *const u16,
    file: *const u16,
    params: *const u16,
    dir: *const u16,
    show: i32,
    inst_app: isize,
    id_list: *mut c_void,
    class: *const u16,
    class_key: isize,
    hot_key: u32,
    icon_or_monitor: isize,
    process: Handle,
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteExW(info: *mut ExecInfo) -> i32;
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Handle, path: *mut *mut u16) -> i32;
}

// FOLDERID_ProgramFiles.
const PROGRAM_FILES: Guid = Guid(0x905E_63B6, 0xC1BF, 0x494E, [0xB2, 0x9C, 0x65, 0xB7, 0x32, 0xD3, 0xD2, 0x1A]);

// SECURITY_ATTRIBUTES.
#[repr(C)]
struct SecurityAttributes {
    size: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateDirectoryW(path: *const u16, attributes: *const SecurityAttributes) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn GetNamedSecurityInfoW(name: *const u16, kind: u32, info: u32, owner: *mut *mut c_void, group: *mut *mut c_void, dacl: *mut *mut c_void, sacl: *mut *mut c_void, descriptor: *mut *mut c_void) -> u32;
}

const SDDL_REVISION_1: u32 = 1;
const SE_FILE_OBJECT: u32 = 1;
const OWNER_SECURITY_INFORMATION: u32 = 0x1;
const DACL_SECURITY_INFORMATION: u32 = 0x4;
#[cfg(test)]
const TOKEN_QUERY: u32 = 0x8;
#[cfg(test)]
const TOKEN_ELEVATION: i32 = 20;

// Program Files, as the registry knows it (64-bit Windows' own for her 64-bit exe).
pub fn program_files() -> Option<PathBuf> {
    let mut path: *mut u16 = std::ptr::null_mut();
    // SAFETY: Windows' string, read up to its end and freed once.
    unsafe {
        let ok = SHGetKnownFolderPath(&PROGRAM_FILES, 0, 0, &mut path) >= 0 && !path.is_null();
        let out = ok.then(|| {
            let len = (0..).take_while(|&i| *path.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(path, len)))
        });
        CoTaskMemFree(path.cast());
        out
    }
}

// A folder made with this security descriptor (SDDL), not one there already.
pub fn make_dir(dir: &Path, sddl: &str) -> std::io::Result<()> {
    let (path, sddl) = (wide(&dir.to_string_lossy()), wide(sddl));
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: the descriptor Windows made from our string, freed once used.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let attributes = SecurityAttributes { size: std::mem::size_of::<SecurityAttributes>() as u32, descriptor, inherit: 0 };
        let made = CreateDirectoryW(path.as_ptr(), &attributes) != 0;
        let e = std::io::Error::last_os_error();
        LocalFree(descriptor);
        if made { Ok(()) } else { Err(e) }
    }
}

// A file's or folder's owner and DACL, in SDDL, as Windows reads them.
pub fn sddl_of(path: &Path) -> Option<String> {
    let path = wide(&path.to_string_lossy());
    let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let (mut owner, mut dacl, mut descriptor) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the descriptor and the text Windows made, each freed once read.
    unsafe {
        if GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, info, &mut owner, std::ptr::null_mut(), &mut dacl, std::ptr::null_mut(), &mut descriptor) != 0 {
            return None;
        }
        let mut text: *mut u16 = std::ptr::null_mut();
        let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, info, &mut text, std::ptr::null_mut()) != 0 && !text.is_null();
        let out = ok.then(|| {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        });
        if !text.is_null() {
            LocalFree(text.cast());
        }
        LocalFree(descriptor);
        out
    }
}

// Whether this process runs as administrator (its token elevated).
#[cfg(test)]
pub fn is_elevated() -> bool {
    // SAFETY: a token we close; TOKEN_ELEVATION is one DWORD.
    unsafe {
        let mut token = 0;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let (mut elevated, mut needed) = (0u32, 0u32);
        let ok = GetTokenInformation(token, TOKEN_ELEVATION, (&mut elevated as *mut u32).cast(), 4, &mut needed) != 0;
        CloseHandle(token);
        ok && elevated != 0
    }
}

const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
const SEE_MASK_NOASYNC: u32 = 0x100;
const SEE_MASK_FLAG_NO_UI: u32 = 0x400;
const SW_HIDE: i32 = 0;
const SW_SHOWNORMAL: i32 = 1;
const ERROR_CANCELLED: u32 = 1223;
const WAIT_OBJECT_0: u32 = 0;
const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// A running LHM: Some(its exe) (None inside: running, its path not ours to read), or None.
pub fn running() -> Option<Option<PathBuf>> {
    let names: Vec<String> = super::EXES.iter().map(|e| e.to_lowercase()).collect();
    let mut found = None;
    // SAFETY: a snapshot we close; the entry sized as the API asks; a
    // process handle closed once its path is read into our buffer.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == 0 || snap == -1 {
            return None;
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            if names.contains(&String::from_utf16_lossy(&e.exe[..len]).to_lowercase()) {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.pid);
                let mut path = None;
                if process != 0 {
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut size) != 0 {
                        path = Some(PathBuf::from(String::from_utf16_lossy(&buf[..size as usize])));
                    }
                    CloseHandle(process);
                }
                found = Some(path);
                break;
            }
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    found
}

// LHM where else it is put: the Run value it writes without
// administrator's rights, winget's portable packages (the user's and the
// computer's), Scoop's.
pub fn elsewhere() -> Vec<(&'static str, PathBuf)> {
    use winreg::enums::HKEY_CURRENT_USER;
    let mut out = Vec::new();
    let run = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run").and_then(|k| k.get_value::<String, _>("LibreHardwareMonitor"));
    if let Ok(path) = run {
        let path = PathBuf::from(path.trim().trim_matches('"'));
        if path.is_file() {
            out.push(("run", path));
        }
    }
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    for root in [env("LOCALAPPDATA").map(|d| d.join(r"Microsoft\WinGet\Packages")), env("ProgramFiles").map(|d| d.join(r"WinGet\Packages"))].into_iter().flatten() {
        let Ok(dirs) = std::fs::read_dir(&root) else { continue };
        for d in dirs.flatten() {
            if d.file_name().to_string_lossy().to_lowercase().starts_with("librehardwaremonitor.librehardwaremonitor_") {
                if let Some(exe) = super::EXES.iter().map(|e| d.path().join(e)).find(|p| p.is_file()) {
                    out.push(("winget", exe));
                }
            }
        }
    }
    let scoop = env("SCOOP").or_else(|| env("USERPROFILE").map(|h| h.join("scoop")));
    if let Some(exe) = scoop.and_then(|s| super::EXES.iter().map(|e| s.join(r"apps\librehardwaremonitor\current").join(e)).find(|p| p.is_file())) {
        out.push(("scoop", exe));
    }
    out
}

// PawnIO's version, as LHM looks for it (Uninstall\PawnIO's DisplayVersion).
pub fn pawnio() -> Option<String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO").and_then(|k| k.get_value::<String, _>("DisplayVersion")).ok().filter(|v| !v.trim().is_empty())
}

// The .NET desktop runtimes here, by major version (their folders).
pub fn desktop_runtimes() -> Vec<u32> {
    let root = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let Ok(dirs) = std::fs::read_dir(root.join(r"dotnet\shared\Microsoft.WindowsDesktop.App")) else { return Vec::new() };
    let mut out: Vec<u32> = dirs.flatten().filter_map(|d| d.file_name().to_string_lossy().split('.').next()?.parse().ok()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

// SHELLEXECUTEINFOW's size as Windows checks it (cbSize).
#[cfg(test)]
pub fn exec_info_size() -> usize {
    std::mem::size_of::<ExecInfo>()
}

pub fn open_folder(dir: &Path) {
    let dir = wide(&dir.to_string_lossy());
    // SAFETY: strings of our own, null-terminated.
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), dir.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

// Run as administrator: ShellExecuteEx's "runas", Windows asking first
// over `owner`; waited for when asked to (hidden then: her step).
pub fn elevate(owner: isize, file: &Path, params: &str, dir: &Path, wait_ms: Option<u32>) -> Asked {
    let (verb, file_w, params_w, dir_w) = (wide("runas"), wide(&file.to_string_lossy()), wide(params), wide(&dir.to_string_lossy()));
    let mut info = ExecInfo {
        size: std::mem::size_of::<ExecInfo>() as u32,
        mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner,
        verb: verb.as_ptr(),
        file: file_w.as_ptr(),
        params: if params.is_empty() { std::ptr::null() } else { params_w.as_ptr() },
        dir: dir_w.as_ptr(),
        show: if wait_ms.is_some() { SW_HIDE } else { SW_SHOWNORMAL },
        inst_app: 0,
        id_list: std::ptr::null_mut(),
        class: std::ptr::null(),
        class_key: 0,
        hot_key: 0,
        icon_or_monitor: 0,
        process: 0,
    };
    // SAFETY: COM up on this thread for ShellExecuteEx (as it asks),
    // undone if this did it; the struct sized as the API asks, its
    // strings ours and alive through the call; the process handle
    // closed below.
    unsafe {
        let com = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) >= 0;
        let ran = ShellExecuteExW(&mut info) != 0;
        let e = GetLastError();
        if com {
            CoUninitialize();
        }
        if !ran {
            return if e == ERROR_CANCELLED { Asked::Declined } else { Asked::Failed(format!("error {e}")) };
        }
        let mut code = None;
        if info.process != 0 {
            if let Some(ms) = wait_ms {
                if WaitForSingleObject(info.process, ms) == WAIT_OBJECT_0 {
                    let mut c = 0u32;
                    if GetExitCodeProcess(info.process, &mut c) != 0 {
                        code = Some(c);
                    }
                }
            }
            CloseHandle(info.process);
        }
        Asked::Ran(code)
    }
}
