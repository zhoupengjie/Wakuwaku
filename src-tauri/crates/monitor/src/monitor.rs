use serde_json::{json, Value};
use waku_widgets::rate;
use crate::lock::Lock;

// --- The machine: CPU and memory ----------------------------------------------------------

// Only interface counters for a native, low-power taskbar. No GPU sensors.
#[cfg(windows)]
pub use sys::Net;

// A network adapter's MIB_IFROW that counts: Ethernet (6) or Wi-Fi (71),
// up (5), with an address of its own: its MAC, bytes in and out (32 bits).
#[cfg_attr(not(windows), allow(dead_code))]
fn counted_row(row: &[u8]) -> Option<([u8; 8], u32, u32)> {
    let dword = |at: usize| row.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (kind, state) = (dword(516)?, dword(544)?);
    let mac: [u8; 8] = row.get(532..540)?.try_into().ok()?;
    ((kind == 6 || kind == 71) && state == 5 && mac != [0; 8]).then_some((mac, dword(552)?, dword(576)?))
}

// Each adapter once, by its MAC (the most its rows say), summed.
#[cfg_attr(not(windows), allow(dead_code))]
fn by_adapter(rows: impl IntoIterator<Item = ([u8; 8], u32, u32)>) -> (u64, u64) {
    let mut by_mac: Vec<([u8; 8], u32, u32)> = Vec::new();
    for (mac, got, sent) in rows {
        match by_mac.iter_mut().find(|m| m.0 == mac) {
            Some(m) => (m.1, m.2) = (m.1.max(got), m.2.max(sent)),
            None => by_mac.push((mac, got, sent)),
        }
    }
    by_mac.iter().fold((0, 0), |(a, b), &(_, got, sent)| (a + u64::from(got), b + u64::from(sent)))
}

#[cfg(windows)]
mod sys {
    use crate::win32::{FileTime, MemoryStatus, GlobalMemoryStatusEx};

    #[repr(C)]
    #[derive(Default)]
    struct PowerStatus {
        ac_line: u8,
        battery_flag: u8,
        percent: u8,
        saver: u8,
        life_secs: u32,
        full_life_secs: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
    }

    // Windows' callback for an IP interface that came, went or changed.
    type InterfaceChanged = extern "system" fn(context: *mut std::ffi::c_void, row: *mut std::ffi::c_void, kind: i32);

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIfTable(table: *mut u8, size: *mut u32, order: i32) -> u32;
        fn GetIfEntry(row: *mut u8) -> u32;
        fn GetNumberOfInterfaces(count: *mut u32) -> u32;
        fn NotifyIpInterfaceChange(family: u16, callback: InterfaceChanged, context: *mut std::ffi::c_void, initial: u8, handle: *mut isize) -> u32;
    }

    // The battery as Windows' quick settings show it, or None without a
    // battery. Its state unknown (255), the level still counts.
    pub fn power() -> Option<super::Power> {
        let mut p = PowerStatus::default();
        // SAFETY: fills our own struct.
        if unsafe { GetSystemPowerStatus(&mut p) } == 0 || (p.battery_flag != 255 && p.battery_flag & 128 != 0) || p.percent > 100 {
            return None;
        }
        let plugged = p.ac_line == 1;
        let known = p.battery_flag != 255;
        Some(super::Power {
            percent: p.percent,
            plugged,
            charging: known && p.battery_flag & 8 != 0,
            saver: p.saver & 1 != 0,
            critical: known && p.battery_flag & 4 != 0,
            left: (p.life_secs != u32::MAX && !plugged).then_some(p.life_secs),
        })
    }

    // Windows' own battery glyphs (SysBatt Fluent Icons), the font its
    // taskbar draws the battery in, from where Windows keeps it; None before
    // Windows 11 has it.
    pub fn battery_font() -> Option<Vec<u8>> {
        let windows = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
        [r"SystemApps\MicrosoftWindows.Client.Core_cw5n1h2txyewy\SystemTray\Assets\Sysbatt.ttf", r"SystemResources\Windows.UI.ControlCenter\Assets\Sysbatt.ttf"]
            .iter()
            .find_map(|at| std::fs::read(windows.join(at)).ok())
    }

    // Windows' "Battery percentage" (Settings > System > Power & battery):
    // the percentage beside the battery on the taskbar.
    pub fn battery_percent_shown() -> bool {
        use winreg::enums::HKEY_CURRENT_USER;
        winreg::RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced")
            .and_then(|k| k.get_value::<u32, _>("IsBatteryPercentageEnabled"))
            .is_ok_and(|on| on != 0)
    }

    // (percent, charging, seconds left if known), or None without a battery.
    pub fn battery() -> Option<(u8, bool, Option<u32>)> {
        let mut p = PowerStatus::default();
        // SAFETY: fills our own struct.
        if unsafe { GetSystemPowerStatus(&mut p) } == 0 || p.battery_flag & 128 != 0 || p.battery_flag == 255 || p.percent > 100 {
            return None;
        }
        let is_charging = p.ac_line == 1;
        Some((p.percent, is_charging, (p.life_secs != u32::MAX && !is_charging).then_some(p.life_secs)))
    }

    // MIB_IFROW: 860 bytes; its index at 512, the type at 516, the MAC at
    // 532 (8), the state at 544, bytes in at 552, bytes out at 576.
    const ROW: usize = 860;
    const NET_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

    // Set as Windows says an IP interface came, went or changed (a link up
    // or down): the table read whole at the next turn.
    static NET_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

    extern "system" fn net_changed(_context: *mut std::ffi::c_void, _row: *mut std::ffi::c_void, _kind: i32) {
        NET_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    // The network's bytes in and out, over the adapters that are up: each
    // adapter once (Windows lists one several times, through its filters:
    // 65 rows on the user's PC, 8 of them counted). GetIfTable asks every
    // row's counters of the drivers (2.2 ms there, and it was asked twice,
    // for its size first: 4.5 ms a turn); so the whole table is read only
    // every minute, when the number of interfaces changes, when Windows says
    // one changed (NotifyIpInterfaceChange) or when a row counted is no
    // longer, and in between only the rows counted (GetIfEntry: 0.25 ms),
    // the same rows and the same numbers.
    pub struct Net {
        buf: Vec<u8>,
        // The rows counted at the last whole reading, by their index.
        rows: Vec<u32>,
        interfaces: u32,
        looked: Option<std::time::Instant>,
    }

    impl Net {
        pub fn new() -> Net {
            static WATCHED: std::sync::Once = std::sync::Once::new();
            WATCHED.call_once(|| {
                let mut handle = 0isize;
                // SAFETY: a callback that only sets a flag, for every family
                // (AF_UNSPEC), kept for her whole run (never cancelled).
                unsafe { NotifyIpInterfaceChange(0, net_changed, std::ptr::null_mut(), 0, &mut handle) };
            });
            Net { buf: Vec::new(), rows: Vec::new(), interfaces: 0, looked: None }
        }

        // Bytes in and out so far, and whether the adapters counted changed
        // since the last reading (a rate across that would be wrong: one come
        // up adds its whole count, one gone takes it away).
        pub fn read(&mut self) -> Option<(u64, u64, bool)> {
            let mut interfaces = 0u32;
            // SAFETY: fills our own count.
            unsafe { GetNumberOfInterfaces(&mut interfaces) };
            let changed = NET_CHANGED.swap(false, std::sync::atomic::Ordering::SeqCst);
            let due = self.looked.is_none_or(|t| t.elapsed() >= NET_EVERY);
            if !(due || changed || interfaces != self.interfaces) {
                if let Some(bytes) = self.rows_again() {
                    return Some((bytes.0, bytes.1, false));
                }
            }
            let (bytes, rows) = self.whole()?;
            let first = self.looked.is_none();
            let other = rows != self.rows;
            (self.rows, self.interfaces, self.looked) = (rows, interfaces, Some(std::time::Instant::now()));
            Some((bytes.0, bytes.1, other && !first))
        }

        // The rows counted last time, each asked again; None should one not
        // be there or not count any more.
        fn rows_again(&self) -> Option<(u64, u64)> {
            let mut row = [0u8; ROW];
            let mut counted = Vec::with_capacity(self.rows.len());
            for &index in &self.rows {
                row[512..516].copy_from_slice(&index.to_le_bytes());
                // SAFETY: a MIB_IFROW of our own, its index set.
                if unsafe { GetIfEntry(row.as_mut_ptr()) } != 0 {
                    return None;
                }
                counted.push(super::counted_row(&row)?);
            }
            Some(super::by_adapter(counted))
        }

        // The whole table (its buffer kept, so asked once), and the rows
        // that count, by their index.
        fn whole(&mut self) -> Option<((u64, u64), Vec<u32>)> {
            for _ in 0..3 {
                let mut size = self.buf.len() as u32;
                // SAFETY: a buffer of `size` bytes; one too small is told
                // how large it must be (ERROR_INSUFFICIENT_BUFFER).
                let status = unsafe { GetIfTable(if self.buf.is_empty() { std::ptr::null_mut() } else { self.buf.as_mut_ptr() }, &mut size, 0) };
                if status == 122 {
                    self.buf.resize(size as usize + 4 * ROW, 0);
                    continue;
                }
                if status != 0 {
                    return None;
                }
                let count = u32::from_le_bytes(self.buf[..4].try_into().ok()?) as usize;
                let rows: Vec<&[u8]> = (0..count).map(|i| 4 + i * ROW).take_while(|&at| at + ROW <= self.buf.len()).map(|at| &self.buf[at..at + ROW]).collect();
                let counted: Vec<_> = rows.iter().filter(|r| super::counted_row(r).is_some()).collect();
                let indexes = counted.iter().map(|r| u32::from_le_bytes(r[512..516].try_into().unwrap())).collect();
                return Some((super::by_adapter(counted.iter().filter_map(|r| super::counted_row(r))), indexes));
            }
            None
        }
    }

    fn n(t: FileTime) -> u64 {
        (u64::from(t.high) << 32) | u64::from(t.low)
    }

    // (idle, busy) time so far, all cores. Not what Task Manager shows on
    // every machine: on some Windows 11 22H2 and 23H2 ones the idle time it
    // is made of (NtQuerySystemInformation's SystemProcessorPerformanceInformation)
    // grows while the cores are busy, and a CPU at 45% read 1 to 3% (#51);
    // HWiNFO and MSI Afterburner moved off it for the same. Only where
    // Windows' own count (Counter) is not to be had.
    pub fn times() -> Option<(u64, u64)> {
        let (mut idle, mut kernel, mut user) = (FileTime::default(), FileTime::default(), FileTime::default());
        // SAFETY: fills our own structs.
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0;
        // Kernel time includes the idle time.
        ok.then(|| (n(idle), n(kernel) + n(user) - n(idle)))
    }

    pub fn memory_load() -> Option<u32> {
        memory().map(|m| m.0)
    }

    // The memory's load (%), its total and what is available (bytes).
    pub fn memory() -> Option<(u32, u64, u64)> {
        // SAFETY: a struct of the size the call asks for.
        unsafe {
            let mut s: MemoryStatus = std::mem::zeroed();
            s.length = std::mem::size_of::<MemoryStatus>() as u32;
            (GlobalMemoryStatusEx(&mut s) != 0).then_some((s.load, s.total_phys, s.avail_phys))
        }
    }

    // How long Windows has been up (ms).
    pub fn up_ms() -> u64 {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTickCount64() -> u64;
        }
        // SAFETY: no arguments.
        unsafe { GetTickCount64() }
    }

    // Windows' build (26100 for 24H2), or 0 when it cannot be read.
    pub fn windows_build() -> u32 {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
            .ok()
            .and_then(|b| b.trim().parse().ok())
            .unwrap_or(0)
    }

    // One of Windows' counters, by its English path (the same whatever
    // Windows' language), in a query of its own (hw.rs pdh): opened once
    // (the counters' names looked up then: ~0.3 s on this thread, ~4 MB
    // that PDH keeps), collected each turn (~0.2 ms).
    pub struct Counter(crate::hw::pdh::Query);

    impl Counter {
        pub fn open(path: &str) -> Option<Counter> {
            crate::hw::pdh::Query::open(&[path]).map(Counter)
        }

        // Its value since the last time, or None when Windows has none to
        // give (too soon after the first sample, or the counter failed).
        pub fn value(&mut self) -> Option<f64> {
            if !self.0.collect() {
                return None;
            }
            self.0.value(0, crate::hw::pdh::DOUBLE)
        }
    }
}

// A Mac's own counters: CPU time (Mach host_statistics), memory
// (host_statistics64 and hw.memsize), uptime (kern.boottime), the network's
// bytes (route's interface list, NET_RT_IFLIST2), the battery (IOKit's
// power sources), and Low Power Mode (NSProcessInfo).
#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct HostCpuLoadInfo {
        cpu_ticks: [u32; 4], // user, system, idle, nice
    }

    #[repr(C)]
    #[derive(Default)]
    struct VmStatistics64 {
        free_count: u32,
        active_count: u32,
        inactive_count: u32,
        wire_count: u32,
        zero_fill_count: u64,
        reactivations: u64,
        pageins: u64,
        pageouts: u64,
        faults: u64,
        cow_faults: u64,
        lookups: u64,
        hits: u64,
        purges: u64,
        purgeable_count: u32,
        speculative_count: u32,
        decompressions: u64,
        compressions: u64,
        swapins: u64,
        swapouts: u64,
        compressor_page_count: u32,
        throttled_count: u32,
        external_page_count: u32,
        internal_page_count: u32,
        total_uncompressed_pages_in_compressor: u64,
    }

    #[link(name = "System")]
    extern "system" {
        fn mach_host_self() -> u32;
        fn host_statistics(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
        fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }

    const HOST_CPU_LOAD_INFO: i32 = 3;
    const HOST_VM_INFO64: i32 = 4;

    // (idle, busy) CPU ticks so far, all cores: the same shape as Windows'
    // GetSystemTimes.
    pub fn times() -> Option<(u64, u64)> {
        let mut info = HostCpuLoadInfo::default();
        let mut count = (std::mem::size_of::<HostCpuLoadInfo>() / 4) as u32;
        // SAFETY: our own buffer, its size the count says.
        let ok = unsafe { host_statistics(mach_host_self(), HOST_CPU_LOAD_INFO, &mut info as *mut _ as *mut i32, &mut count) } == 0;
        if !ok {
            return None;
        }
        let [user, system, idle, nice] = info.cpu_ticks;
        Some((u64::from(idle), u64::from(user) + u64::from(system) + u64::from(nice)))
    }

    fn page_size() -> u64 {
        // SAFETY: a constant name, no pointers.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if size > 0 {
            size as u64
        } else {
            16384
        }
    }

    fn sysctl_number(name: &str) -> Option<u64> {
        let mut value: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        let key = format!("{name}\0");
        // SAFETY: our own buffer and its length; the name is NUL-ended.
        let ok = unsafe { libc::sysctlbyname(key.as_ptr() as *const libc::c_char, &mut value as *mut _ as *mut c_void, &mut len, std::ptr::null_mut(), 0) };
        (ok == 0 && len == std::mem::size_of::<u64>()).then_some(value)
    }

    // The memory's load (%), its total and what is available (bytes): free
    // and inactive pages count as available, as Activity Monitor has it
    // (free_count already includes the speculative pages: XNU counts them
    // there, so adding speculative_count would count them twice).
    pub fn memory() -> Option<(u32, u64, u64)> {
        let total = sysctl_number("hw.memsize")?;
        if total == 0 {
            return None;
        }
        let mut vm = VmStatistics64::default();
        let mut count = (std::mem::size_of::<VmStatistics64>() / 4) as u32;
        // SAFETY: our own buffer, its size the count says.
        let ok = unsafe { host_statistics64(mach_host_self(), HOST_VM_INFO64, &mut vm as *mut _ as *mut i32, &mut count) } == 0;
        if !ok {
            return None;
        }
        let page = page_size();
        let free = (u64::from(vm.free_count) + u64::from(vm.inactive_count)).saturating_mul(page);
        let available = free.min(total);
        let load = (((total - available) as f64) * 100.0 / total as f64).round().clamp(0.0, 100.0) as u32;
        Some((load, total, available))
    }

    pub fn memory_load() -> Option<u32> {
        memory().map(|m| m.0)
    }

    // How long the Mac has been up (ms), from kern.boottime.
    pub fn up_ms() -> u64 {
        let mut tv: libc::timeval = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::timeval>();
        // SAFETY: our own timeval and its length; the name is NUL-ended.
        let ok = unsafe { libc::sysctlbyname(b"kern.boottime\0".as_ptr() as *const libc::c_char, &mut tv as *mut _ as *mut c_void, &mut len, std::ptr::null_mut(), 0) };
        if ok != 0 || tv.tv_sec <= 0 {
            return 0;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        now.saturating_sub(tv.tv_sec as u64) * 1000
    }

    // Low Power Mode (Control Center's), through NSProcessInfo.
    fn low_power() -> bool {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: NSProcessInfo's singleton; the getter answers a BOOL.
        unsafe {
            let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
            if info.is_null() {
                return false;
            }
            let on: bool = msg_send![info, isLowPowerModeEnabled];
            on
        }
    }

    // The battery through IOKit's power sources (IOPowerSources.h): the
    // internal battery's level, whether the wall feeds her, whether it is
    // charging, and the minutes left on the battery.
    pub fn power() -> Option<super::Power> {
        use core_foundation::array::CFArray;
        use core_foundation::base::{CFType, TCFType};
        use core_foundation::boolean::CFBoolean;
        use core_foundation::dictionary::CFDictionary;
        use core_foundation::number::CFNumber;
        use core_foundation::string::CFString;

        #[link(name = "IOKit", kind = "framework")]
        extern "C" {
            fn IOPSCopyPowerSourcesInfo() -> core_foundation::base::CFTypeRef;
            fn IOPSCopyPowerSourcesList(blob: core_foundation::base::CFTypeRef) -> core_foundation::array::CFArrayRef;
            fn IOPSGetPowerSourceDescription(blob: core_foundation::base::CFTypeRef, source: core_foundation::base::CFTypeRef) -> core_foundation::dictionary::CFDictionaryRef;
        }

        // SAFETY: the CF objects returned are ours and released with
        // TCFType; a source's description is borrowed while the info lives.
        unsafe {
            let info = IOPSCopyPowerSourcesInfo();
            if info.is_null() {
                return None;
            }
            let blob = CFType::wrap_under_create_rule(info);
            let list_ptr = IOPSCopyPowerSourcesList(blob.as_CFTypeRef());
            if list_ptr.is_null() {
                return None;
            }
            let list = CFArray::<CFType>::wrap_under_create_rule(list_ptr);
            for item in &list {
                let desc_ptr = IOPSGetPowerSourceDescription(blob.as_CFTypeRef(), item.as_CFTypeRef());
                if desc_ptr.is_null() {
                    continue;
                }
                let desc: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_get_rule(desc_ptr);
                let text = |key: &str| desc.find(&CFString::new(key)).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string());
                if text("Type").as_deref() != Some("InternalBattery") {
                    continue;
                }
                let number = |key: &str| desc.find(&CFString::new(key)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i32());
                let (Some(current), Some(max)) = (number("Current Capacity"), number("Max Capacity")) else { continue };
                if max <= 0 {
                    continue;
                }
                let percent = ((current as f64) * 100.0 / max as f64).round().clamp(0.0, 100.0) as u8;
                let plugged = text("Power Source State").as_deref() == Some("AC Power");
                let charging = desc.find(&CFString::new("Is Charging")).and_then(|v| v.downcast::<CFBoolean>()).is_some_and(|b| bool::from(b));
                let left = (!plugged).then(|| number("Time to Empty").filter(|&m| m > 0).map(|m| m as u32 * 60)).flatten();
                return Some(super::Power { percent, plugged, charging, saver: low_power(), critical: percent <= 5, left });
            }
            None
        }
    }

    // (percent, plugged in, seconds left if known), or None without a battery.
    pub fn battery() -> Option<(u8, bool, Option<u32>)> {
        let p = power()?;
        Some((p.percent, p.plugged, p.left))
    }

    pub fn battery_font() -> Option<Vec<u8>> {
        None
    }

    pub fn battery_percent_shown() -> bool {
        false
    }

    // The network's bytes so far, all adapters but loopback, from route's
    // interface list (sysctl NET_RT_IFLIST2). The third answer is "the
    // adapters counted changed": never known here, false.
    pub struct Net;

    impl Net {
        pub fn new() -> Net {
            Net
        }

        pub fn read(&mut self) -> Option<(u64, u64, bool)> {
            const CTL_NET: i32 = 4;
            const PF_ROUTE: i32 = 17;
            const NET_RT_IFLIST2: i32 = 6;
            const RTM_IFINFO2: u8 = 0x12;
            const IFF_LOOPBACK: i32 = 0x8;
            let mut mib: [i32; 6] = [CTL_NET, PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0];
            let mut len: usize = 0;
            // SAFETY: a size query; no buffer yet.
            if unsafe { libc::sysctl(mib.as_mut_ptr(), 6, std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) } != 0 || len == 0 {
                return None;
            }
            let mut buf = vec![0u8; len];
            // SAFETY: our own buffer of the size just asked.
            if unsafe { libc::sysctl(mib.as_mut_ptr(), 6, buf.as_mut_ptr() as *mut c_void, &mut len, std::ptr::null_mut(), 0) } != 0 {
                return None;
            }
            let (mut got, mut sent) = (0u64, 0u64);
            let mut at = 0usize;
            while at + 4 <= len {
                let msglen = u16::from_ne_bytes([buf[at], buf[at + 1]]) as usize;
                if msglen == 0 || at + msglen > len {
                    break;
                }
                // if_msghdr2: type at 3, flags at 8, if_data64 at 32, its
                // ibytes at 64 and obytes at 72 (so 96 and 104 here).
                if buf[at + 3] == RTM_IFINFO2 && msglen >= 112 {
                    let flags = i32::from_ne_bytes(buf[at + 8..at + 12].try_into().unwrap());
                    if flags & IFF_LOOPBACK == 0 {
                        got += u64::from_ne_bytes(buf[at + 96..at + 104].try_into().unwrap());
                        sent += u64::from_ne_bytes(buf[at + 104..at + 112].try_into().unwrap());
                    }
                }
                at += msglen;
            }
            Some((got, sent, false))
        }
    }

    pub fn windows_build() -> u32 {
        0
    }

    pub struct Counter;
    impl Counter {
        pub fn open(_path: &str) -> Option<Counter> {
            None
        }
        pub fn value(&mut self) -> Option<f64> {
            None
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod sys {
    pub fn times() -> Option<(u64, u64)> {
        None
    }
    pub fn memory_load() -> Option<u32> {
        None
    }
    pub fn memory() -> Option<(u32, u64, u64)> {
        None
    }
    pub fn up_ms() -> u64 {
        0
    }
    pub fn battery() -> Option<(u8, bool, Option<u32>)> {
        None
    }
    pub fn power() -> Option<super::Power> {
        None
    }
    pub fn battery_font() -> Option<Vec<u8>> {
        None
    }
    pub fn battery_percent_shown() -> bool {
        false
    }
    pub struct Net;
    impl Net {
        pub fn new() -> Net {
            Net
        }
        pub fn read(&mut self) -> Option<(u64, u64, bool)> {
            None
        }
    }
    pub fn windows_build() -> u32 {
        0
    }
    pub struct Counter;
    impl Counter {
        pub fn open(_path: &str) -> Option<Counter> {
            None
        }
        pub fn value(&mut self) -> Option<f64> {
            None
        }
    }
}

// The counter Task Manager's CPU figure is, by Windows' build. Its
// Performance and Processes pages showed "% Processor Utility" from
// Windows 8 on: the work done, against the cores' base speed, so past
// 100% (held at 100) while they run faster. Windows 11 24H2 (26100) went
// over to the share of time busy, "% Processor Time", in its May 2025
// update (KB5058411): tried on 26300 here, Task Manager 56% with two of
// four cores busy at 4.5 GHz, % Processor Time 55%, % Processor Utility 101%.
pub fn processor_counter(build: u32) -> &'static str {
    if build >= 26100 {
        r"\Processor Information(_Total)\% Processor Time"
    } else {
        r"\Processor Information(_Total)\% Processor Utility"
    }
}

// The processor's use, 0 to 100: Windows' count when one was read (Task
// Manager's figure; past 100 under Utility, held at 100), else the share
// of time busy between two readings of GetSystemTimes, (idle, busy) passed;
// None with neither.
fn cpu_share(counted: Option<f64>, between: Option<(u64, u64)>) -> Option<u64> {
    if let Some(p) = counted.filter(|p| p.is_finite()) {
        return Some(p.round().clamp(0.0, 100.0) as u64);
    }
    let (idle, busy) = between?;
    Some(if idle + busy == 0 { 0 } else { (busy * 100 + (idle + busy) / 2) / (idle + busy) })
}

// The battery: its level, plugged in, charging (a battery kept from charging
// while plugged in, as a laptop's battery care does at 80%, is plugged in and
// not charging), the battery saver on, critically low, the seconds left when
// Windows knows them.
pub struct Power {
    percent: u8,
    plugged: bool,
    charging: bool,
    saver: bool,
    critical: bool,
    left: Option<u32>,
}

// The battery for the taskbar's quick settings, beside the network and the
// volume as Windows' own shows it there on a laptop (taskbar/win/keys.rs keys_loop,
// island-right.ts showBattery), with whether Windows shows its percentage beside
// it; null without a battery (a desktop), and none is shown.
pub fn battery_state() -> Value {
    match sys::power() {
        Some(p) => json!({
            "percent": p.percent,
            "plugged": p.plugged,
            "charging": p.charging,
            "saver": p.saver,
            "critical": p.critical,
            "left": p.left,
            "shown": sys::battery_percent_shown(),
        }),
        None => Value::Null,
    }
}

// Windows' battery font (taskbar_battery_font), or nothing to have it from.
pub fn battery_font() -> Vec<u8> {
    sys::battery_font().unwrap_or_default()
}

// The machine as a plugin reads it (addons/, waku.hardware), when it asks
// and on no thread of its own: the CPU's share of time busy and the
// network's pace since the asking before (GetSystemTimes and the adapters'
// counters, as the monitor reads them where Windows' own count is not to be
// had), and the memory's load. Asked for the first time, or after a long
// while, it reads twice a third of a second apart. The graphics card's use
// is null: its readings (hw.rs) need a query of Windows' counters, some 4 MB
// and a third of a second to open, which only the monitor keeps.
pub fn reading_now() -> Value {
    struct Last {
        at: std::time::Instant,
        times: Option<(u64, u64)>,
        bytes: Option<(u64, u64)>,
        net: sys::Net,
    }
    static LAST: Lock<Option<Last>> = Lock::new("widgets::LAST", None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    // (times, bytes, whether the adapters counted changed, when).
    let take = |net: &mut sys::Net| {
        let read = net.read();
        (sys::times(), read.map(|(a, b, _)| (a, b)), read.is_some_and(|r| r.2), std::time::Instant::now())
    };
    if last.as_ref().is_none_or(|l| l.at.elapsed() > std::time::Duration::from_secs(30)) {
        let mut net = last.take().map_or_else(sys::Net::new, |l| l.net);
        let (times, bytes, _, at) = take(&mut net);
        *last = Some(Last { at, times, bytes, net });
        std::thread::sleep(std::time::Duration::from_millis(330));
    }
    let Some(l) = last.as_mut() else { return Value::Null };
    let (times, bytes, other, at) = take(&mut l.net);
    let secs = at.duration_since(l.at).as_secs_f64().max(0.1);
    let cpu = times.zip(l.times).and_then(|(now, then)| cpu_share(None, Some((now.0.saturating_sub(then.0), now.1.saturating_sub(then.1)))));
    // The counters are 32 bits: they come round again after 4 GB.
    let pace = |a: u64, b: u64| ((a as u32).wrapping_sub(b as u32) as f64 / secs).round();
    let net = bytes.zip(l.bytes).filter(|_| !other).map(|(now, then)| (pace(now.0, then.0), pace(now.1, then.1)));
    (l.at, l.times, l.bytes) = (at, times, bytes);
    json!({ "cpu": cpu, "memory": sys::memory_load(), "gpu": null, "netDown": net.map(|n| n.0), "netUp": net.map(|n| n.1) })
}

// The monitor's settings: which parts are on, and how often it reads; the
// hardware's sensors, built in (hw.rs) or from LibreHardwareMonitor
// (lhm.rs), by the source chosen ("monitorSource"; none chosen, decided as
// it reads, hw::Source::in_effect); whether nobody is at the keyboard, and
// whether the settings are open (their list of sensors then read whole)
// (its thread says, loops.rs).
pub struct Watching {
    pub cpu: bool,
    pub memory: bool,
    pub net: bool,
    pub battery: bool,
    pub every: u64,
    // The source chosen, if one was; LHM's old switch turned off.
    pub chosen: Option<crate::hw::Source>,
    pub lhm_off: bool,
    pub hw: crate::hw::Conf,
    pub lhm: crate::lhm::Conf,
    pub quiet: bool,
    pub listing: bool,
    // The pointer on her home (its card may be looked at): the hardware its
    // card shows read too (the cards' GPU, drives and CPU speed), not only
    // what is picked; never while nobody is.
    pub looking: bool,
}

impl Watching {
    // The "monitor" setting and "monitorSource".
    pub fn from(v: &Value, source: &Value) -> Watching {
        let on = |k: &str| v[k] != false;
        let chosen = crate::hw::Source::chosen(source);
        Watching {
            cpu: on("cpu"),
            memory: on("mem"),
            net: on("net"),
            battery: on("battery"),
            every: v["every"].as_u64().unwrap_or(2).clamp(1, 10),
            chosen,
            lhm_off: v["lhm"] == false,
            hw: crate::hw::Conf::from(v),
            // Asked while it is the source chosen, whatever its old switch
            // said, or while none is (to know whether it is running).
            lhm: crate::lhm::Conf { on: crate::hw::Source::asks_lhm(v, source), ..crate::lhm::Conf::from(v) },
            quiet: false,
            listing: false,
            looking: false,
        }
    }
}

// The last minute of a reading, for a curve.
#[derive(Default)]
struct Minute(std::collections::VecDeque<(std::time::Instant, f64)>);

impl Minute {
    const SPAN: std::time::Duration = std::time::Duration::from_secs(60);

    fn push(&mut self, v: f64) {
        let now = std::time::Instant::now();
        while self.0.front().is_some_and(|(at, _)| now.duration_since(*at) > Minute::SPAN) {
            self.0.pop_front();
        }
        self.0.push_back((now, v));
    }

    fn points(&self) -> Vec<f64> {
        self.0.iter().map(|(_, v)| (v * 10.0).round() / 10.0).collect()
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

// What the monitor widget's larger sizes show, as read this turn: the CPU's
// use (and over the last minute), speed and cores; the memory's load, in
// use and total; the busiest card (its use, name, temperature) and drive
// (its time busy, model), while they are read (Watching::looking); the
// network's pace down and up (down over the last minute); how long Windows
// has been up.
#[derive(Default)]
pub struct Seen {
    pub cpu: Option<u64>,
    pub cpu_minute: Vec<f64>,
    pub mhz: Option<f64>,
    pub cores: Option<(u64, u64)>,
    pub memory: Option<(u32, u64, u64)>,
    pub gpu: Option<(f64, String, Option<f64>)>,
    pub disk: Option<(f64, String)>,
    pub net: Option<(f64, f64)>,
    pub down_minute: Vec<f64>,
    pub up_ms: u64,
}

// Its detail (detail_of's shape): the CPU's minute as the series (0 to
// 100); a row for each of what was read, by its kind (cpu, memory, gpu,
// disk, net, uptime), its value in words as the island has them; one not
// read is left out, and its card says it has no data.
pub fn monitor_detail(s: &Seen) -> Value {
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    let mut rows = Vec::new();
    if let Some(cpu) = s.cpu {
        let mut row = json!({ "kind": "cpu", "value": format!("{cpu}%") });
        if let Some(mhz) = s.mhz {
            row["text"] = json!(format!("{:.1} GHz", mhz / 1000.0));
        }
        if let Some((cores, threads)) = s.cores {
            (row["name"], row["unit"]) = (json!(cores.to_string()), json!(threads.to_string()));
        }
        rows.push(row);
    }
    if let Some((load, total, avail)) = s.memory {
        rows.push(json!({ "kind": "memory", "value": format!("{load}%"), "text": format!("{:.1} / {:.0} GB", gb(total.saturating_sub(avail)), gb(total)) }));
    }
    if let Some((load, name, temp)) = &s.gpu {
        // Its model without its maker's names (RTX 4080 Laptop GPU).
        let model = ["NVIDIA ", "GeForce ", "AMD ", "Intel(R) "].iter().fold(name.trim(), |n, p| n.strip_prefix(p).unwrap_or(n));
        let mut row = json!({ "kind": "gpu", "value": format!("{:.0}%", load), "name": waku_widgets::device_name(model) });
        if let Some(t) = temp {
            row["text"] = json!(format!("{t:.0}°"));
        }
        rows.push(row);
    }
    if let Some((busy, model)) = &s.disk {
        rows.push(json!({ "kind": "disk", "value": format!("{:.0}%", busy), "name": waku_widgets::device_name(model) }));
    }
    if let Some((down, up)) = s.net {
        rows.push(json!({ "kind": "net", "value": rate(down), "text": rate(up), "points": s.down_minute }));
    }
    if s.up_ms > 0 {
        rows.push(json!({ "kind": "uptime", "value": (s.up_ms / 60_000 * 60).to_string() }));
    }
    let mut detail = json!({ "sizes": ["s", "m", "l"], "rows": rows });
    if !s.cpu_minute.is_empty() {
        detail["series"] = json!({ "points": s.cpu_minute, "unit": "%", "hi": 100, "lo": 0 });
    }
    detail
}

// Of the built-in source's last turn, what the monitor widget's card shows:
// the CPU's speed and cores, the card with a temperature (a discrete one)
// else the busiest, the busiest drive; and the ids to read for them next
// turn while it may be looked at (each card's use and temperature, each
// drive's time busy, the CPU's speed).
fn card_hardware(round: &crate::hw::Round) -> (Option<f64>, Option<(u64, u64)>, Option<(f64, String, Option<f64>)>, Option<(f64, String)>, Vec<String>) {
    use crate::hw::Class;
    let value = |id: &str| round.readings.iter().find(|r| r.id == id).and_then(|r| r.value);
    let mhz = value("/cpu/0/clock/0");
    let cores = round.hardware.iter().find(|h| h.class == Class::Cpu).and_then(|h| Some((h.about["vars"]["cores"].as_u64()?, h.about["vars"]["threads"].as_u64()?)));
    let mut also = vec!["/cpu/0/clock/0".to_string()];
    let mut gpus = Vec::new();
    let mut disks = Vec::new();
    for h in &round.hardware {
        match h.class {
            Class::Gpu => {
                also.extend([format!("{}/load/0", h.id), format!("{}/temperature/0", h.id)]);
                if let Some(load) = value(&format!("{}/load/0", h.id)) {
                    gpus.push((load, h.name.clone(), value(&format!("{}/temperature/0", h.id))));
                }
            }
            Class::Disk => {
                also.push(format!("{}/load/0", h.id));
                if let Some(busy) = value(&format!("{}/load/0", h.id)) {
                    disks.push((busy, h.name.clone()));
                }
            }
            _ => {}
        }
    }
    let gpu = gpus.iter().find(|g| g.2.is_some()).or_else(|| gpus.iter().max_by(|a, b| a.0.total_cmp(&b.0))).cloned();
    let disk = disks.into_iter().max_by(|a, b| a.0.total_cmp(&b.0));
    (mhz, cores, gpu, disk, also)
}

// The machine as the monitor reads it: CPU use and the network's pace
// between two readings, memory in use, the battery.
pub struct Monitor {
    times: Option<(u64, u64)>,
    // Windows' own count of the CPU's use (processor_counter), while the CPU
    // part is on: opened at its first reading, tried again only once it is
    // turned off and on. Given up after three readings in a row without a
    // value; GetSystemTimes then, as where it could not be opened.
    counter: Option<sys::Counter>,
    counter_tried: bool,
    misses: u8,
    // The network's adapters, read once it is first on.
    adapters: Option<sys::Net>,
    bytes: Option<(u64, u64, std::time::Instant)>,
    // The last CPU use and pace read: kept for a reading that fails once,
    // so a part on stays in sight (pinned, the island keeps its width).
    cpu: Option<u64>,
    net: Option<(f64, f64)>,
    lhm: crate::lhm::Lhm,
    hw: crate::hw::Hw,
    // The hardware's source in effect at the last reading.
    source: crate::hw::Source,
    // The widget's larger sizes (monitor_detail): the last minute of CPU use
    // and of the pace down, the hardware its card asks to read while it may
    // be looked at, and its detail as last read.
    cpu_minute: Minute,
    down_minute: Minute,
    also: Vec<String>,
    detail: Value,
}

impl Monitor {
    pub fn new() -> Self {
        Monitor {
            times: None,
            counter: None,
            counter_tried: false,
            misses: 0,
            adapters: None,
            bytes: None,
            cpu: None,
            net: None,
            lhm: crate::lhm::Lhm::new(),
            hw: crate::hw::Hw::new(),
            source: crate::hw::Source::Builtin,
            cpu_minute: Minute::default(),
            down_minute: Minute::default(),
            also: Vec::new(),
            detail: Value::Null,
        }
    }

    // What the widget's larger sizes show, as last read (monitor_detail).
    pub fn detail(&self) -> Value {
        self.detail.clone()
    }

    // Turned off: the hardware's counters and handles let go of (opened
    // again when it is turned on), LibreHardwareMonitor no longer asked.
    pub fn rest(&mut self) {
        self.hw.stop();
        self.lhm.turn(&crate::lhm::Conf { on: false, ..crate::lhm::Conf::from(&Value::Null) }, false);
        self.cpu_minute.clear();
        self.down_minute.clear();
        self.detail = Value::Null;
    }

    // The hardware's source in effect at the last reading.
    pub fn source(&self) -> crate::hw::Source {
        self.source
    }

    // What the built-in source found, for the dump (hw.rs).
    pub fn seen(&self) -> Value {
        self.hw.seen()
    }

    // The parts that are on, as icon and number: cpu 12%, memory 45%, down
    // 1.2M and up 80K a second, battery (a bolt while charging) 85%; then
    // the hardware's sensors picked, with their kind too: { icon: "gpu",
    // kind: "temp", text: "58°" }, from the source chosen (hw.rs, lhm.rs);
    // a drive's temperature with its own warning: { …, warn: 84 }. A part
    // needing two readings shows from its second, and keeps its last when a
    // reading fails. None with nothing to show.
    pub fn read(&mut self, w: &Watching) -> Option<Value> {
        let mut parts = Vec::new();
        let mut basics = crate::hw::Basics::default();
        let mut part = |icon: &str, text: String| parts.push(json!({ "icon": icon, "text": text }));
        if w.cpu && !self.counter_tried {
            self.counter_tried = true;
            self.counter = sys::Counter::open(processor_counter(sys::windows_build()));
        }
        let counted = self.counter.as_mut().and_then(sys::Counter::value);
        if self.counter.is_some() {
            self.misses = if counted.is_some() { 0 } else { self.misses + 1 };
            if self.misses >= 3 {
                self.counter = None;
            }
        }
        // GetSystemTimes each turn all the same (a call of nothing), so it
        // has a reading to go on from should the counter be given up.
        let times = if w.cpu { sys::times() } else { None };
        let between = times.zip(self.times).map(|(now, (idle, busy))| (now.0.saturating_sub(idle), now.1.saturating_sub(busy)));
        // With the counter open, its value or the last one kept (its first
        // sample has none): never a turn of the other way's.
        if let Some(share) = cpu_share(counted, if self.counter.is_some() { None } else { between }) {
            self.cpu = Some(share);
        }
        if !w.cpu {
            self.cpu = None;
            self.counter = None;
            self.counter_tried = false;
            self.misses = 0;
        }
        if times.is_some() || !w.cpu {
            self.times = times;
        }
        if let Some(cpu) = self.cpu {
            part("cpu", format!("{cpu}%"));
            basics.cpu = Some(cpu as f64);
        }
        let memory = w.memory.then(sys::memory).flatten();
        if let Some((load, _, _)) = memory {
            part("memory", format!("{load}%"));
            basics.memory = Some(f64::from(load));
        }
        let read = if w.net { self.adapters.get_or_insert_with(sys::Net::new).read() } else { None };
        // The adapters counted changed: no pace across that (the last kept).
        let other = read.is_some_and(|r| r.2);
        let bytes = read.map(|(a, b, _)| (a, b, std::time::Instant::now()));
        if let (Some((got, sent, now)), Some((g, s, at)), false) = (bytes, self.bytes, other) {
            let secs = now.duration_since(at).as_secs_f64().max(0.5);
            // The counters are 32 bits: they come round again after 4 GB.
            let d = |a: u64, b: u64| (a as u32).wrapping_sub(b as u32) as f64 / secs;
            self.net = Some((d(got, g), d(sent, s)));
        }
        if !w.net {
            self.net = None;
        }
        if bytes.is_some() || !w.net {
            self.bytes = bytes;
        }
        if let Some((down, up)) = self.net {
            part("down", rate(down));
            part("up", rate(up));
            basics.net = Some((down, up));
        }
        // The battery for its row in the settings even while its part is off.
        let battery = (w.battery || w.listing).then(sys::battery).flatten();
        if let Some((percent, is_charging, _)) = battery {
            if w.battery {
                part(if is_charging { "bolt" } else { "battery" }, format!("{percent}%"));
            }
            basics.battery = Some((percent, is_charging));
        }
        // LibreHardwareMonitor asked only while it is the source chosen, or
        // none is (else its view says off); the source in effect then
        // decided, and only its readings read.
        self.lhm.turn(&w.lhm, w.quiet);
        self.source = crate::hw::Source::in_effect(w.chosen, w.lhm_off, self.lhm.found());
        if self.source == crate::hw::Source::Lhm {
            parts.extend(self.lhm.parts(&w.lhm));
        }
        let mut seen = Seen { cpu: self.cpu, memory, net: self.net, up_ms: sys::up_ms(), ..Seen::default() };
        if self.source == crate::hw::Source::Builtin {
            // The card's hardware too while it may be looked at (found at the
            // turn before: every card and drive is listed, read or not).
            let toggles = [w.cpu, w.memory, w.net, w.battery];
            if w.looking {
                self.hw.turn_also(&w.hw, w.listing, &self.also, &basics, toggles);
            } else {
                self.hw.turn(&w.hw, w.listing, &basics, toggles);
            }
            parts.extend(self.hw.parts(&w.hw));
            (seen.mhz, seen.cores, seen.gpu, seen.disk, self.also) = card_hardware(self.hw.round());
        } else {
            self.hw.stop();
        }
        // The widget's curves, a point a reading.
        if let Some(cpu) = self.cpu {
            self.cpu_minute.push(cpu as f64);
        }
        if let Some((down, _)) = self.net {
            self.down_minute.push(down);
        }
        (seen.cpu_minute, seen.down_minute) = (self.cpu_minute.points(), self.down_minute.points());
        self.detail = monitor_detail(&seen);
        (!parts.is_empty()).then(|| json!({ "parts": parts }))
    }
}

// One whole reading of the built-in source, as the open settings have it,
// for her exe's hw::DUMP_FLAG (main.rs): read twice a second apart (rates
// need two), every part and every sensor on, nothing else of her started;
// with what was found (every display adapter, kept or not; the drives) and
// what each group of readings cost the second time.
pub fn hw_dump() -> Value {
    let mut w = Watching::from(&json!({}), &json!("builtin"));
    w.listing = true;
    let mut m = Monitor::new();
    let t = std::time::Instant::now();
    m.read(&w);
    let first = t.elapsed();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let t = std::time::Instant::now();
    let island = m.read(&w);
    let second = t.elapsed();
    // The monitor's own readings, each timed once more (µs).
    let mut net = sys::Net::new();
    let us = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed().as_micros() as u64
    };
    let basics = json!({
        "cpuCounter": us(&mut || {
            let _ = m.counter.as_mut().map(sys::Counter::value);
        }),
        "systemTimes": us(&mut || {
            let _ = sys::times();
        }),
        "memoryLoad": us(&mut || {
            let _ = sys::memory_load();
        }),
        // The adapters' whole table (a new reader: its buffer sized first),
        // then a turn's rows alone.
        "networkWhole": us(&mut || {
            let _ = net.read();
        }),
        "network": us(&mut || {
            let _ = net.read();
        }),
        "battery": us(&mut || {
            let _ = sys::battery();
        }),
    });
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "windowsBuild": sys::windows_build(),
        "cpuCounter": processor_counter(sys::windows_build()),
        "readMs": [first.as_secs_f64() * 1000.0, second.as_secs_f64() * 1000.0],
        "source": m.source().name(),
        "basicsUs": basics,
        // The island's parts for someone who never picked (the defaults).
        "island": island,
        "seen": m.seen(),
        "view": crate::hw::view(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watching_follows_the_selected_source() {
        let all = Watching::from(&json!({ "every": 99 }), &Value::Null);
        assert_eq!((all.cpu, all.battery, all.every), (true, true, 10));
        // None chosen: LibreHardwareMonitor asked, to know whether it runs;
        // chosen, asked while it is the one, whatever its old switch said.
        assert_eq!((all.chosen, all.lhm.on), (None, true));
        let theirs = Watching::from(&json!({ "lhm": false, "sensors": ["/amdcpu/0/temperature/2"] }), &json!("lhm"));
        assert_eq!((theirs.chosen, theirs.lhm.on, theirs.lhm.sensors.map(|s| s.len())), (Some(crate::hw::Source::Lhm), true, Some(1)));
        let built_in = Watching::from(&json!({}), &json!("builtin"));
        assert_eq!((built_in.chosen, built_in.lhm.on), (Some(crate::hw::Source::Builtin), false));
    }

    // The network's rows (MIB_IFROW) as the user's PC has them: an adapter
    // listed four times through its filters (each once), one up and one
    // down of each kind, the loopback and one without an address not counted.
    #[test]
    fn the_network_counts_each_adapter_up_once() {
        let row = |kind: u32, state: u32, mac: u8, got: u32, sent: u32| {
            let mut r = vec![0u8; 860];
            r[516..520].copy_from_slice(&kind.to_le_bytes());
            r[544..548].copy_from_slice(&state.to_le_bytes());
            if mac > 0 {
                r[532..538].copy_from_slice(&[0x04, 0x7c, 0x16, 0, 0, mac]);
            }
            r[552..556].copy_from_slice(&got.to_le_bytes());
            r[576..580].copy_from_slice(&sent.to_le_bytes());
            r
        };
        let realtek = (0..4).map(|_| row(6, 5, 1, 4_085_686_149, 843_917_867));
        let hyper_v = (0..3).map(|_| row(6, 5, 2, 1_069_205_980, 3_285_133_868)).chain([row(6, 5, 2, 1_069_205_990, 3_285_133_800)]);
        let others = [row(6, 0, 3, 0, 0), row(71, 2, 4, 9, 9), row(24, 5, 5, 7, 7), row(6, 5, 0, 7, 7)];
        let rows: Vec<Vec<u8>> = realtek.chain(hyper_v).chain(others).collect();
        assert_eq!(rows.iter().filter(|r| counted_row(r).is_some()).count(), 8);
        assert_eq!(counted_row(&row(71, 5, 4, 9, 8)), Some(([0x04, 0x7c, 0x16, 0, 0, 4, 0, 0], 9, 8)));
        assert_eq!(counted_row(&[0u8; 100]), None);
        // The most each adapter's rows say, summed.
        assert_eq!(by_adapter(rows.iter().filter_map(|r| counted_row(r))), (4_085_686_149 + 1_069_205_990, 843_917_867 + 3_285_133_868));
    }

    // On this machine: the whole table first, then the rows counted alone,
    // the adapters the same.
    #[cfg(windows)]
    #[test]
    fn the_network_is_read_again_by_its_rows() {
        let mut net = sys::Net::new();
        let (got, sent, _) = net.read().expect("the table");
        let (again, again_sent, other) = net.read().expect("its rows");
        assert!(!other);
        assert!(again.abs_diff(got) < 1 << 30 && again_sent.abs_diff(sent) < 1 << 30, "{got} {again}");
    }

    // A LibreHardwareMonitor answering and none chosen: its sensors, the
    // source in effect LHM's (nothing saved); none answering: the built-in
    // one; the built-in one chosen: never asked.
    #[test]
    fn none_chosen_is_lhm_while_it_answers() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = include_str!("../../../../test/fixtures/lhm/data.json");
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            }
        });
        let parts = |v: Option<Value>| v.map(|v| v["parts"].as_array().unwrap().iter().map(|p| format!("{}:{}", p["icon"].as_str().unwrap(), p["kind"].as_str().unwrap_or(""))).collect::<Vec<_>>()).unwrap_or_default();
        let settings = json!({ "cpu": false, "mem": false, "net": false, "battery": false, "lhmPort": port, "builtinSensors": [] });
        let mut m = Monitor::new();
        assert_eq!(parts(m.read(&Watching::from(&settings, &Value::Null))), ["cpu:temp", "gpu:temp", "gpu:load"]);
        assert_eq!(m.source(), crate::hw::Source::Lhm);
        // The built-in one chosen: LHM not asked again, none of its sensors.
        let before = asked.load(std::sync::atomic::Ordering::SeqCst);
        assert!(parts(m.read(&Watching::from(&settings, &json!("builtin")))).is_empty());
        assert_eq!((m.source(), asked.load(std::sync::atomic::Ordering::SeqCst)), (crate::hw::Source::Builtin, before));
        // Nobody on the port: the built-in one.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut m = Monitor::new();
        let nobody = json!({ "cpu": false, "mem": false, "net": false, "battery": false, "lhmPort": free, "builtinSensors": [] });
        assert!(parts(m.read(&Watching::from(&nobody, &Value::Null))).is_empty());
        assert_eq!(m.source(), crate::hw::Source::Builtin);
    }

    // On this machine: the second reading has CPU use and the network's pace.
    // Windows' counters (sys): elsewhere there is nothing to read yet. No
    // hardware's sensor picked: none of them.
    #[cfg(windows)]
    #[test]
    fn the_monitor_reads_this_machine() {
        let all = Watching::from(&json!({ "every": 99, "builtinSensors": [] }), &json!("builtin"));
        let mut m = Monitor::new();
        let _ = m.read(&all);
        let icons = |v: Option<Value>| v.map(|v| v["parts"].as_array().unwrap().iter().map(|p| p["icon"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
        let second = icons(m.read(&all));
        assert!(second.starts_with(&["cpu".into(), "memory".into()]), "{second:?}");
        let only = Watching::from(&json!({ "cpu": false, "net": false, "battery": false, "builtinSensors": [] }), &json!("builtin"));
        assert_eq!(icons(m.read(&only)), ["memory"]);
        // The CPU's speed picked: a clock after the machine's own.
        let speed = Watching::from(&json!({ "net": false, "battery": false, "builtinSensors": ["/cpu/0/clock/0"] }), &json!("builtin"));
        let _ = m.read(&speed);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let parts = m.read(&speed).unwrap();
        assert_eq!(parts["parts"].as_array().unwrap().last().unwrap()["kind"], "clock", "{parts}");
    }

    // The CPU's use as Task Manager has it: Windows' count, rounded and held
    // at 100; without it, the time busy between two readings.
    #[test]
    fn the_cpu_is_windows_count_else_the_time_busy() {
        assert_eq!(cpu_share(Some(44.6), Some((990, 10))), Some(45));
        assert_eq!(cpu_share(Some(173.2), None), Some(100));
        assert_eq!(cpu_share(Some(-0.4), None), Some(0));
        // No count (none read yet, the counter given up, or not a number):
        // the time busy, rounded.
        assert_eq!(cpu_share(None, Some((550, 450))), Some(45));
        assert_eq!(cpu_share(Some(f64::NAN), Some((1, 2))), Some(67));
        assert_eq!(cpu_share(None, Some((0, 0))), Some(0));
        assert_eq!(cpu_share(None, None), None);
        // Utility before 24H2, the time busy from it on.
        assert!(processor_counter(22631).ends_with(r"\% Processor Utility"));
        assert!(processor_counter(19045).ends_with(r"\% Processor Utility"));
        assert!(processor_counter(26100).ends_with(r"\% Processor Time"));
        assert!(processor_counter(26300).starts_with(r"\Processor Information(_Total)\"));
    }

    // Windows' counter on this machine: opened (its first sample taken),
    // a share of 0 to 100 at its second; one Windows has not, never opened.
    #[cfg(windows)]
    #[test]
    fn windows_counts_this_machines_cpu() {
        assert!(sys::windows_build() >= 10240);
        let mut counter = sys::Counter::open(processor_counter(sys::windows_build())).expect("the processor's counter");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let share = cpu_share(counter.value(), None).expect("a value at the second sample");
        assert!(share <= 100, "{share}");
        assert!(sys::Counter::open(r"\Processor Information(_Total)\% No Such Counter").is_none());
    }

    // The monitor widget's detail: a row for each thing read, by its kind,
    // none for what was not (its card says it has no data); the CPU's minute
    // as the series.
    #[test]
    fn the_monitors_detail_has_what_was_read() {
        let gb = 1_073_741_824u64;
        let seen = Seen {
            cpu: Some(17),
            cpu_minute: vec![12.0, 17.0],
            mhz: Some(3_456.0),
            cores: Some((16, 32)),
            memory: Some((44, 32 * gb, 18 * gb)),
            gpu: Some((23.4, "NVIDIA GeForce RTX 4080 Laptop GPU".into(), Some(52.4))),
            disk: Some((61.0, "Samsung SSD 990 PRO 2TB".into())),
            net: Some((7_400.0, 337_000.0)),
            down_minute: vec![7_400.0],
            up_ms: 273_600_123,
        };
        let d = monitor_detail(&seen);
        let row = |kind: &str| d["rows"].as_array().unwrap().iter().find(|r| r["kind"] == kind).cloned().unwrap_or(Value::Null);
        assert_eq!(row("cpu"), json!({ "kind": "cpu", "value": "17%", "text": "3.5 GHz", "name": "16", "unit": "32" }));
        assert_eq!(row("memory"), json!({ "kind": "memory", "value": "44%", "text": "14.0 / 32 GB" }));
        assert_eq!(row("gpu"), json!({ "kind": "gpu", "value": "23%", "name": "RTX 4080 Laptop GPU", "text": "52°" }));
        assert_eq!(row("disk")["value"], "61%");
        assert_eq!(row("net"), json!({ "kind": "net", "value": "7.4K", "text": "337K", "points": [7400.0] }));
        // Up for 3 days and 4 hours, to the minute.
        assert_eq!(row("uptime")["value"], "273600");
        assert_eq!(d["series"], json!({ "points": [12.0, 17.0], "unit": "%", "hi": 100, "lo": 0 }));
        // Nothing but the CPU read: no rows for the rest, no series yet.
        let alone = monitor_detail(&Seen { cpu: Some(5), ..Seen::default() });
        assert_eq!(alone, json!({ "sizes": ["s", "m", "l"], "rows": [{ "kind": "cpu", "value": "5%" }] }));
    }

    // Of the built-in source's turn, the card's hardware: the card with a
    // temperature (a discrete one) before a busier one without, the busiest
    // drive; and what to read for them, every card and drive.
    #[test]
    fn the_monitors_card_takes_the_discrete_card_and_the_busiest_drive() {
        use crate::hw::{Class, Hardware, Reading, Round};
        use crate::lhm::Kind;
        let hw = |id: &str, class, name: &str| Hardware { id: id.into(), class, name: name.into(), about: Value::Null, health: None };
        let reading = |id: &str, hardware_id: &str, kind, value| Reading { id: id.into(), hardware_id: hardware_id.into(), label: "hw.load", kind, value, of: None, warn: None, toggle: None, info: false };
        let mut cpu = hw("/cpu/0", Class::Cpu, "AMD Ryzen 9 9955HX");
        cpu.about = json!({ "key": "hw.cores", "vars": { "cores": 16, "threads": 32 } });
        let round = Round {
            hardware: vec![cpu, hw("/gpu-amd/0", Class::Gpu, "AMD Radeon(TM) 610M"), hw("/gpu-nvidia/0", Class::Gpu, "RTX 4080"), hw("/disk/0", Class::Disk, "WD"), hw("/disk/1", Class::Disk, "Samsung")],
            readings: vec![
                reading("/cpu/0/clock/0", "/cpu/0", Kind::Clock, Some(3_656.0)),
                reading("/gpu-amd/0/load/0", "/gpu-amd/0", Kind::Load, Some(40.0)),
                reading("/gpu-nvidia/0/load/0", "/gpu-nvidia/0", Kind::Load, Some(15.0)),
                reading("/gpu-nvidia/0/temperature/0", "/gpu-nvidia/0", Kind::Temperature, Some(40.4)),
                reading("/disk/0/load/0", "/disk/0", Kind::Load, Some(3.0)),
                reading("/disk/1/load/0", "/disk/1", Kind::Load, Some(61.0)),
            ],
        };
        let (mhz, cores, gpu, disk, also) = card_hardware(&round);
        assert_eq!((mhz, cores), (Some(3_656.0), Some((16, 32))));
        assert_eq!(gpu, Some((15.0, "RTX 4080".to_string(), Some(40.4))));
        assert_eq!(disk, Some((61.0, "Samsung".to_string())));
        assert_eq!(also, ["/cpu/0/clock/0", "/gpu-amd/0/load/0", "/gpu-amd/0/temperature/0", "/gpu-nvidia/0/load/0", "/gpu-nvidia/0/temperature/0", "/disk/0/load/0", "/disk/1/load/0"]);
        // Nothing read yet: none of them, the CPU's speed still asked for.
        let (_, _, gpu, disk, also) = card_hardware(&Round::default());
        assert_eq!((gpu, disk, also), (None, None, vec!["/cpu/0/clock/0".to_string()]));
    }

    // A Mac's own counters: the CPU's ticks grow, memory and uptime read,
    // the network's counters are there, and a laptop's battery is a level.
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_counters_read() {
        let (idle, busy) = sys::times().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (idle2, busy2) = sys::times().unwrap();
        assert!(idle2 >= idle && busy2 >= busy && idle2 + busy2 > idle + busy);
        let (load, total, available) = sys::memory().unwrap();
        assert!(total > 0 && available <= total && load <= 100);
        assert!(sys::up_ms() > 60_000);
        let mut net = sys::Net::new();
        let (got, sent, _) = net.read().unwrap();
        assert!(got > 0 || sent > 0);
        if let Some(p) = sys::power() {
            assert!(p.percent <= 100);
        }
    }
}
