// Her start as the user logs on, through Windows' Task Scheduler (beside
// the Run value: start at login, below), and when this session's
// logon was (her start logs how long after it she came up,
// zhoupengjie/Wakuwaku#44).
//
// The task: one for each user (the Task Scheduler's root folder is the
// whole computer's, so its name ends in the user's SID), started by this
// user's logon alone (anyone's logon would need an administrator), with this
// user's own rights, as they log on (no delay). Normal priority (a task's
// own is below normal, which her process would keep), on battery as on the
// mains (a task's own does not start on battery, and ends as the plug comes
// out), and no time limit (a task's own ends after three days). Written,
// read and removed as the Task Scheduler's XML through its COM objects
// (ITaskService): no schtasks.exe, which says its XML in the console's code
// page, not a path's every letter.
//
// Off Windows there is neither a task nor a logon read: what is here is
// Windows' (and its tests').
#![cfg_attr(not(windows), allow(dead_code))]

// The task as read: what it runs, with what, and whether it is on (anything
// in it turned off, in the Task Scheduler: the task or its trigger).
#[derive(Debug, PartialEq)]
pub struct TaskSeen {
    pub program: String,
    pub args: String,
    pub enabled: bool,
}

const DESCRIPTION: &str = "Starts Wakuwaku as you log on: her Start at login. She keeps it to where her program is, and takes it away when Start at login is turned off. 登录时启动 Wakuwaku（她的「开机自动启动」）。";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

// The task for this user (`user`: their SID), running `exe` with `args`.
pub fn task_xml(user: &str, exe: &str, args: &str) -> String {
    let (user, exe, args) = (escape(user), escape(exe), escape(args));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Wakuwaku</Author>
    <Description>{DESCRIPTION}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>{args}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

// An element's text, the first of its name (none: not there; empty as <x/>).
fn text_of(xml: &str, tag: &str) -> Option<String> {
    if xml.contains(&format!("<{tag}/>")) || xml.contains(&format!("<{tag} />")) {
        return Some(String::new());
    }
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = start + xml[start..].find(&format!("</{tag}>"))?;
    Some(unescape(xml[start..end].trim()))
}

// What a task's XML (as the Task Scheduler gives it back) runs.
pub fn seen(xml: &str) -> TaskSeen {
    let program = text_of(xml, "Command").unwrap_or_default();
    TaskSeen {
        program: program.trim_matches('"').to_string(),
        args: text_of(xml, "Arguments").unwrap_or_default(),
        enabled: !xml.contains("<Enabled>false</Enabled>"),
    }
}

// How long ago that was, as a person reads it: tenths of a second at first.
pub fn how_long(seconds: f64) -> String {
    let s = seconds.max(0.0);
    if s < 120.0 {
        format!("{s:.1} s")
    } else if s < 7200.0 {
        format!("{} min", (s / 60.0).round() as u64)
    } else {
        let m = (s / 60.0).round() as u64;
        format!("{} h {} min", m / 60, m % 60)
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use crate::win32::{Guid, CloseHandle, CoCreateInstance, CoInitializeEx, CoUninitialize, GetCurrentProcess, GetTokenInformation, LocalFree, OpenProcessToken};

    const CLSID_TASK_SCHEDULER: Guid = Guid(0x0F87_369F, 0xA4E5, 0x4CFC, [0xBD, 0x3E, 0x73, 0xE6, 0x15, 0x45, 0x72, 0xDD]);
    const IID_ITASK_SERVICE: Guid = Guid(0x2FAB_A4C7, 0x4DA9, 0x4013, [0x96, 0x97, 0x20, 0xCC, 0x3F, 0xD4, 0x0F, 0x85]);
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const TASK_CREATE_OR_UPDATE: i32 = 6;
    const TASK_LOGON_INTERACTIVE_TOKEN: i32 = 3;
    // No such task: HRESULT_FROM_WIN32 of ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND.
    const NOT_FOUND: [u32; 2] = [0x8007_0002, 0x8007_0003];
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: i32 = 1;
    const WTS_CURRENT_SESSION: u32 = 0xFFFF_FFFF;
    const WTS_SESSION_INFO: i32 = 24;

    type Bstr = *mut u16;

    // A VARIANT left empty (VT_EMPTY, all zeros): each one these calls take.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Variant {
        vt: u16,
        reserved: [u16; 3],
        data: [usize; 2],
    }

    const EMPTY: Variant = Variant { vt: 0, reserved: [0; 3], data: [0; 2] };

    #[repr(C)]
    struct Obj {
        vtbl: *const c_void,
    }

    // IUnknown's three and IDispatch's four, which each of the three begins with.
    #[repr(C)]
    struct Dispatch {
        _query_interface: usize,
        _add_ref: usize,
        release: unsafe extern "system" fn(*mut Obj) -> u32,
        _get_type_info_count: usize,
        _get_type_info: usize,
        _get_ids_of_names: usize,
        _invoke: usize,
    }

    // ITaskService, ITaskFolder, IRegisteredTask, as far as what is asked
    // of them (the rest's places kept).
    #[repr(C)]
    struct ServiceVtbl {
        _base: Dispatch,
        get_folder: unsafe extern "system" fn(*mut Obj, Bstr, *mut *mut Obj) -> i32,
        _get_running_tasks: usize,
        _new_task: usize,
        connect: unsafe extern "system" fn(*mut Obj, Variant, Variant, Variant, Variant) -> i32,
    }

    #[repr(C)]
    struct FolderVtbl {
        _base: Dispatch,
        _get_name: usize,
        _get_path: usize,
        _get_folder: usize,
        _get_folders: usize,
        _create_folder: usize,
        _delete_folder: usize,
        get_task: unsafe extern "system" fn(*mut Obj, Bstr, *mut *mut Obj) -> i32,
        _get_tasks: usize,
        delete_task: unsafe extern "system" fn(*mut Obj, Bstr, i32) -> i32,
        #[allow(clippy::type_complexity)]
        register_task: unsafe extern "system" fn(*mut Obj, Bstr, Bstr, i32, Variant, Variant, i32, Variant, *mut *mut Obj) -> i32,
    }

    #[repr(C)]
    struct TaskVtbl {
        _base: Dispatch,
        _get_name: usize,
        _get_path: usize,
        _get_state: usize,
        _get_enabled: usize,
        _put_enabled: usize,
        run: unsafe extern "system" fn(*mut Obj, Variant, *mut *mut Obj) -> i32,
        _run_ex: usize,
        _get_instances: usize,
        _get_last_run_time: usize,
        _get_last_task_result: usize,
        _get_number_of_missed_runs: usize,
        _get_next_run_time: usize,
        _get_definition: usize,
        get_xml: unsafe extern "system" fn(*mut Obj, *mut Bstr) -> i32,
    }

    // WTSINFOW: the session, its logon among the rest.
    #[repr(C)]
    struct SessionInfo {
        _state: i32,
        _session_id: u32,
        _traffic: [u32; 6],
        _station: [u16; 32],
        _domain: [u16; 17],
        _user: [u16; 21],
        _connect_time: i64,
        _disconnect_time: i64,
        _last_input_time: i64,
        logon_time: i64,
        _current_time: i64,
    }

    #[link(name = "oleaut32")]
    extern "system" {
        fn SysAllocStringLen(text: *const u16, len: u32) -> Bstr;
        fn SysFreeString(text: Bstr);
        fn SysStringLen(text: Bstr) -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimeAsFileTime(time: *mut i64);
    }

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSQuerySessionInformationW(server: isize, session: u32, class: i32, buffer: *mut *mut c_void, bytes: *mut u32) -> i32;
        fn WTSFreeMemory(memory: *mut c_void);
    }

    // A BSTR of ours, freed once let go.
    struct Text(Bstr);

    impl Text {
        fn new(text: &str) -> Self {
            let wide: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: copies the given length from our own buffer.
            Text(unsafe { SysAllocStringLen(wide.as_ptr(), wide.len() as u32) })
        }

        fn read(&self) -> String {
            if self.0.is_null() {
                return String::new();
            }
            // SAFETY: a BSTR is as long as its length says.
            unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(self.0, SysStringLen(self.0) as usize)) }
        }
    }

    impl Drop for Text {
        fn drop(&mut self) {
            // SAFETY: ours, or one given to us to free; null is allowed.
            unsafe { SysFreeString(self.0) };
        }
    }

    // One of the Task Scheduler's objects, released once let go.
    struct Held(*mut Obj);

    impl Held {
        // SAFETY (the caller's): V is this object's table.
        unsafe fn table<V>(&self) -> &V {
            &*((*self.0).vtbl as *const V)
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: ours, released once.
                unsafe { (self.table::<Dispatch>().release)(self.0) };
            }
        }
    }

    // COM up on this thread while it lives (undone only if this did it).
    struct Apartment(bool);

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: the initialization this undoes.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn check(what: &str, hr: i32) -> Result<(), String> {
        if hr < 0 {
            Err(format!("{what}: 0x{:08X}", hr as u32))
        } else {
            Ok(())
        }
    }

    // The Task Scheduler's root folder, for `f`. On a thread of its own, its
    // own COM's (whoever calls may have theirs, of another kind).
    fn in_root<T: Send>(f: impl FnOnce(&Held) -> Result<T, String> + Send) -> Result<T, String> {
        std::thread::scope(|s| {
            s.spawn(|| {
                // SAFETY: balanced by the apartment's drop, after every object here is released.
                let _apartment = Apartment(unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) } >= 0);
                let mut service = Held(null_mut());
                // SAFETY: each out-parameter ours, each object released once used (Held).
                unsafe {
                    check("the Task Scheduler", CoCreateInstance(&CLSID_TASK_SCHEDULER, null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASK_SERVICE, &mut service.0 as *mut *mut Obj as *mut *mut c_void))?;
                    let sv = service.table::<ServiceVtbl>();
                    check("the Task Scheduler's service", (sv.connect)(service.0, EMPTY, EMPTY, EMPTY, EMPTY))?;
                    let root = Text::new("\\");
                    let mut folder = Held(null_mut());
                    check("the Task Scheduler's root folder", (sv.get_folder)(service.0, root.0, &mut folder.0))?;
                    f(&folder)
                }
            })
            .join()
            .unwrap_or_else(|_| Err("the Task Scheduler's thread failed".into()))
        })
    }

    // The task's XML; none when there is no such task.
    pub fn xml(name: &str) -> Result<Option<String>, String> {
        in_root(|root| {
            let name = Text::new(name);
            let mut task = Held(null_mut());
            // SAFETY: as in_root.
            unsafe {
                let hr = (root.table::<FolderVtbl>().get_task)(root.0, name.0, &mut task.0);
                if NOT_FOUND.contains(&(hr as u32)) {
                    return Ok(None);
                }
                check("the task", hr)?;
                let mut xml = Text(null_mut());
                check("the task's XML", (task.table::<TaskVtbl>().get_xml)(task.0, &mut xml.0))?;
                Ok(Some(xml.read()))
            }
        })
    }

    // Made, or made anew (the same name).
    pub fn register(name: &str, xml: &str) -> Result<(), String> {
        in_root(|root| {
            let (name, xml) = (Text::new(name), Text::new(xml));
            let mut task = Held(null_mut());
            // SAFETY: as in_root.
            unsafe { check("the task not made", (root.table::<FolderVtbl>().register_task)(root.0, name.0, xml.0, TASK_CREATE_OR_UPDATE, EMPTY, EMPTY, TASK_LOGON_INTERACTIVE_TOKEN, EMPTY, &mut task.0)) }
        })
    }

    // Started now, as the Task Scheduler's Run does: with its own rights
    // (LibreHardwareMonitor's task, the highest: lhm_setup.rs), which its
    // author may ask for without being asked by Windows.
    pub fn run(name: &str) -> Result<(), String> {
        in_root(|root| {
            let name = Text::new(name);
            let mut task = Held(null_mut());
            // SAFETY: as in_root; the running task given back released (Held).
            unsafe {
                check("the task", (root.table::<FolderVtbl>().get_task)(root.0, name.0, &mut task.0))?;
                let mut running = Held(null_mut());
                check("the task not run", (task.table::<TaskVtbl>().run)(task.0, EMPTY, &mut running.0))
            }
        })
    }

    // Whether there was one to remove.
    pub fn remove(name: &str) -> Result<bool, String> {
        in_root(|root| {
            let name = Text::new(name);
            // SAFETY: as in_root.
            let hr = unsafe { (root.table::<FolderVtbl>().delete_task)(root.0, name.0, 0) };
            if NOT_FOUND.contains(&(hr as u32)) {
                return Ok(false);
            }
            check("the task not removed", hr).map(|_| true)
        })
    }

    // This user's SID (S-1-5-21-…), from the process's token.
    pub fn user_sid() -> Option<String> {
        // SAFETY: a token we close; TOKEN_USER written into our own aligned
        // buffer (a SID is at most 68 bytes, after a pointer and a DWORD);
        // the text Windows made, freed once read.
        unsafe {
            let mut token = 0isize;
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut buf = [0usize; 64];
            let mut needed = 0u32;
            let got = GetTokenInformation(token, TOKEN_USER, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as u32, &mut needed) != 0;
            CloseHandle(token);
            if !got || buf[0] == 0 {
                return None;
            }
            let mut text: *mut u16 = null_mut();
            if ConvertSidToStringSidW(buf[0] as *mut c_void, &mut text) == 0 || text.is_null() {
                return None;
            }
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            Some(sid)
        }
    }

    // Seconds since this session's logon (Remote Desktop Services' record of
    // it, which any user may read of their own session).
    pub fn since_logon() -> Option<f64> {
        let mut buf: *mut c_void = null_mut();
        let mut bytes = 0u32;
        // SAFETY: Windows' buffer, read as WTSINFOW only when it is as long, then freed.
        let logon = unsafe {
            if WTSQuerySessionInformationW(0, WTS_CURRENT_SESSION, WTS_SESSION_INFO, &mut buf, &mut bytes) == 0 || buf.is_null() {
                return None;
            }
            let logon = (bytes as usize >= std::mem::size_of::<SessionInfo>()).then(|| (*(buf as *const SessionInfo)).logon_time);
            WTSFreeMemory(buf);
            logon?
        };
        let mut now = 0i64;
        // SAFETY: writes the one FILETIME.
        unsafe { GetSystemTimeAsFileTime(&mut now) };
        (logon > 0 && now >= logon).then(|| (now - logon) as f64 / 1e7)
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn xml(_name: &str) -> Result<Option<String>, String> {
        Err("not on this system".into())
    }

    pub fn register(_name: &str, _xml: &str) -> Result<(), String> {
        Err("not on this system".into())
    }

    pub fn remove(_name: &str) -> Result<bool, String> {
        Ok(false)
    }

    pub fn run(_name: &str) -> Result<(), String> {
        Err("not on this system".into())
    }

    pub fn user_sid() -> Option<String> {
        None
    }

    pub fn since_logon() -> Option<f64> {
        None
    }
}

pub use imp::{register, remove, run, since_logon, user_sid, xml};
