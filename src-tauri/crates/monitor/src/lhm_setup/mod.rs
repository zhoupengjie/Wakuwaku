// LibreHardwareMonitor got, set up and started for the monitor (#18, part
// C): the monitor's other source (monitorSource "lhm"; lhm.rs reads it) for
// someone who does not have it, or has it with its web server off. Nothing
// here runs but on the person's click in the settings (settings_lhm), and
// LibreHardwareMonitor (LHM) stays a program of its own, with its own
// licence (MPL-2.0), in a folder they can remove it from (or she does).
//
// Not found anywhere: 下载 LibreHardwareMonitor. Its latest release on GitHub
// (the API's releases/latest), the asset that needs nothing installed (choose:
// its .NET Framework 4.7.2 build, "LibreHardwareMonitor.zip" since 0.9.5,
// "-net472.zip" before, which Windows 10 and 11 run as they are; the .NET 10
// build only if a release had no other and the .NET desktop runtime it needs
// is here), downloaded into her data folder only with the SHA-256 GitHub
// gives for it and checked against it (none given: not downloaded); then one
// step of her exe as administrator (admin, below: the one question Windows
// asks) checks it again, unpacks it (zip::extract: stored and deflated
// entries, every name checked, no path out of the folder) into
// %ProgramFiles%\LibreHardwareMonitor, a folder only administrators can
// change (DACL_SDDL), writes its config before its first start
// (config::turned_on), makes its task if asked, and starts it as
// administrator (its manifest asks for it: requireAdministrator).
//
// Its config is LibreHardwareMonitor.config beside its exe (PersistentSettings.cs:
// <configuration><appSettings><add key value/>; the exe's .config, which
// is another file than the .NET Framework's LibreHardwareMonitor.exe.config),
// read once as it starts and written again as it ends (SaveConfiguration),
// so a running LHM's is never changed. Its keys (MainForm.cs at v0.9.6):
// runWebServerMenuItem ("true": Options → Remote Web Server → Run),
// listenerPort, listenerIp (an address of the computer's own name, else "+",
// every one: 0.9.6 takes no 127.0.0.1, which it turns into "+"; LHM built
// since takes it, and so listens on this computer alone: written for an LHM
// of hers, and in place of another's set to one address 127.0.0.1 cannot
// reach), startMinMenuItem and minTrayMenuItem (started in the tray, its
// window not shown: hers only). Its Basic authentication is left as it is:
// 0.9.6 keeps its password's SHA-256 and takes that as the password the next
// time (HttpServer's Password hashed again), so one survives no restart.
// PawnIO (the driver it reads the CPU's temperatures through) has no key:
// without it (HKLM's Uninstall\PawnIO DisplayVersion, as LHM looks) or
// older than 2.0, LHM asks in a message box of its own before its web
// server starts, each time it starts; the settings say so.
//
// Its own "Run On Windows Startup" (Options): StartupManager.cs, run as
// administrator, makes the Task Scheduler's task "LibreHardwareMonitor"
// (root folder; at logon, the highest rights, the interactive user, no time
// limit, on battery too; its exe, unquoted, and its folder) and ticks the
// menu while that task runs its exe. Offered beside the download for hers
// (lhmStartup, on unless turned off): the same task (task_xml, for this
// user's logon), made in the step as administrator, which then runs it
// (logon::run); at every logon after, the task starts LHM with no question,
// and LHM's own menu can turn it off. Without it every start of LHM is a
// question of Windows'. Hers alone: a task with the highest rights must
// start an exe only administrators can change.
//
// Found (running, its task's exe, Program Files' folder for it, the Run
// value LHM writes without administrator, winget's or Scoop's folder) but
// not answering: stopped, a button turns its web server on in its config
// (hers by the step as administrator; someone's own as she may, their config
// backed up first: <config>.wakuwaku.bak) and starts it; running, the steps
// in LHM's own menu, or a button for the port its config says. Someone's own
// stays theirs: she says where it is.
//
// For tests: WAKUWAKU_LHM_RELEASE_URL, the release's JSON from elsewhere
// (its downloads then taken from anywhere); WAKUWAKU_TEST_ELEVATE=<folder>,
// what would be run as administrator written there (elevate-<pid>-<n>.json)
// and its exit code waited for (elevate-<pid>-<n>.done), for a test machine where no
// one can answer Windows' question.
#![cfg_attr(not(windows), allow(dead_code))]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::zip;
use crate::lock::Lock;

// She asks her desktop for its latest settings and the parent of the
// native confirmation dialog. The installer itself never needs a WebView.
pub trait Host: Send + Sync + 'static {
    fn host(&self) -> Arc<Self>;
    fn dir(&self) -> &Path;
    fn monitor(&self) -> Value;
    fn set_monitor(&self, monitor: Value);
    fn owner(&self) -> isize;
    fn push_settings(&self);
    fn log(&self, message: &str);
}

const LATEST: &str = "https://api.github.com/repos/LibreHardwareMonitor/LibreHardwareMonitor/releases/latest";
const DOWNLOADS: &str = "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/";
const RELEASE_TEST: &str = "WAKUWAKU_LHM_RELEASE_URL";
const ELEVATE_TEST: &str = "WAKUWAKU_TEST_ELEVATE";
// LHM's task (StartupManager.cs: nameof(LibreHardwareMonitor)).
pub const TASK: &str = "LibreHardwareMonitor";
// Hers, in Program Files (install_dir): a folder only administrators can
// change, as the one its task starts with the highest rights must be.
const FOLDER: &str = "LibreHardwareMonitor";
// In that folder, saying she put it there (admin): what she may replace,
// change and remove; one without it is someone's own.
const MARKER: &str = "wakuwaku-installed.json";
// Her exe with this, run as administrator, does that one step (admin): the
// one way she writes there.
pub const ADMIN_FLAG: &str = "--wakuwaku-lhm";
// That folder's DACL, protected from Program Files' own: SYSTEM and the
// Administrators all, Users read and run (FILE_GENERIC_READ |
// FILE_GENERIC_EXECUTE), each to its files and folders; its owner the
// Administrators (OWNER_SDDL with it, as administrator only).
pub const DACL_SDDL: &str = "D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
const OWNER_SDDL: &str = "O:BA";
// Its exe as released, and as built from its source since (the project renamed).
const EXES: [&str; 2] = ["LibreHardwareMonitor.exe", "LibreHardwareMonitor.Windows.Forms.exe"];
const MAX_ZIP: u64 = 64 << 20;
// Its web server's answer waited for after its start: its first start may
// wait on its PawnIO question.
const ANSWER_WAIT: Duration = Duration::from_secs(180);
// What is found looked at again so often while the settings show it.
const LOOK_EVERY: Duration = Duration::from_secs(5);
const LOOK_EVERY_FOUND: Duration = Duration::from_secs(30);

fn error(code: &str, detail: impl Into<String>) -> Value {
    json!({ "code": code, "detail": detail.into() })
}

// --- The release's asset --------------------------------------------------------------

// What a build needs to run: the .NET Framework (4.7.2, in Windows 10 since
// 1803 and in 11), or that major version of .NET's desktop runtime.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Runtime {
    Framework,
    Net(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    // GitHub's SHA-256 of it, lowercase hex (assets since mid-2025 have one).
    pub digest: Option<String>,
    pub runtime: Runtime,
}

// What an asset's name says it needs; None for what is not LHM's program
// (its library, sources, symbols): "LibreHardwareMonitor.NET.10.zip" .NET
// 10's, "LibreHardwareMonitor-net472.zip" and the plain
// "LibreHardwareMonitor.zip" the .NET Framework's (the release's main build,
// the one winget installs).
pub fn runtime_of(name: &str) -> Option<Runtime> {
    let n = name.to_ascii_lowercase();
    if !n.ends_with(".zip") || !n.starts_with("librehardwaremonitor") || n.starts_with("librehardwaremonitorlib") {
        return None;
    }
    if ["source", "symbols", "pdb", "debug"].iter().any(|w| n.contains(w)) {
        return None;
    }
    let mut from = 0;
    while let Some(at) = n[from..].find("net").map(|i| from + i) {
        let rest = n[at + 3..].trim_start_matches(['.', '-', '_', ' ']);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.starts_with('4') && digits.len() >= 2 {
            return Some(Runtime::Framework);
        }
        if let Some(major) = digits.parse::<u32>().ok().filter(|&m| (5..100).contains(&m)) {
            return Some(Runtime::Net(major));
        }
        from = at + 3;
    }
    Some(Runtime::Framework)
}

// The processor an asset's name is for, if it says: Rust's names.
fn arch_of(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    if n.contains("arm64") || n.contains("aarch64") {
        Some("aarch64")
    } else if n.contains("x64") || n.contains("amd64") || n.contains("x86_64") || n.contains("x86-64") {
        Some("x86_64")
    } else if n.contains("x86") {
        Some("x86")
    } else {
        None
    }
}

fn sha256_hex(h: &str) -> Option<String> {
    let h = h.trim();
    (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
}

// The asset to download from a release (GitHub's JSON): of LHM's program,
// for this processor (or any), the one that needs nothing installed first,
// else a .NET build whose desktop runtime is here (`desktop`: the major
// versions of Microsoft.WindowsDesktop.App found).
pub fn choose(release: &Value, desktop: &[u32], arch: &str) -> Option<Asset> {
    let assets = release["assets"].as_array()?;
    assets
        .iter()
        .filter_map(|a| {
            let name = a["name"].as_str()?;
            let runtime = runtime_of(name)?;
            let fits = arch_of(name);
            if fits.is_some_and(|f| f != arch) {
                return None;
            }
            let rank = match runtime {
                Runtime::Framework => 0,
                Runtime::Net(major) if desktop.contains(&major) => 1,
                Runtime::Net(_) => return None,
            };
            let asset = Asset {
                name: name.to_string(),
                url: a["browser_download_url"].as_str()?.to_string(),
                size: a["size"].as_u64().unwrap_or(0),
                digest: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).and_then(sha256_hex),
                runtime,
            };
            Some(((rank, fits.is_none()), asset))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, asset)| asset)
}

// A release's version: its tag without the v; none for a draft or a prerelease.
pub fn version_of(release: &Value) -> Option<String> {
    if release["draft"] == true || release["prerelease"] == true {
        return None;
    }
    let v = release["tag_name"].as_str()?.trim().trim_start_matches(['v', 'V']).to_string();
    (!v.is_empty()).then_some(v)
}

// --- Its config ---------------------------------------------------------------------

pub mod config;

// --- Its task ----------------------------------------------------------------------

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// LHM's own task as its StartupManager makes it (at logon, the highest
// rights, no time limit, on battery too, started late if missed; its exe
// unquoted, as LHM compares it with its own path to tick its menu), for
// this user's logon (`user`: their SID) where LHM's is anyone's.
pub fn task_xml(user: &str, exe: &str, dir: &str) -> String {
    let (user, exe, dir) = (escape_xml(user), escape_xml(exe), escape_xml(dir));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts LibreHardwareMonitor on Windows startup.</Description>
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
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

// --- What is found, and what the settings offer -------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Install {
    pub exe: PathBuf,
    // Where it was found: running, task, hers, run (the Run value), winget, scoop.
    pub from: &'static str,
    pub hers: bool,
    // Its config there, and its web server as that says.
    pub config: bool,
    pub web: config::WebServer,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub install: Option<Install>,
    pub running: bool,
    // The exe LHM's task runs.
    pub task: Option<PathBuf>,
    // PawnIO's version, if it is installed.
    pub pawnio: Option<String>,
}

impl Seen {
    // LHM's task runs this one.
    pub fn starts_at_logon(&self) -> bool {
        matches!((&self.task, &self.install), (Some(task), Some(i)) if same_path(task, &i.exe))
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_matches('"').to_lowercase();
    norm(a) == norm(b)
}

// What the settings offer, LHM being the monitor's source: busy (something
// under way), answering (its web server answers, or wants a password, or
// something else is on the port: lhm.rs says which), get (none found:
// download it), start (stopped, its web server on as hers would reach it),
// turnOn (stopped, its web server to turn on first), otherPort (running,
// its config's web server on another port), steps (running, not answering:
// what to do in LHM).
pub fn step(status: &str, busy: bool, seen: &Seen, port: u16) -> &'static str {
    if busy {
        return "busy";
    }
    if matches!(status, "found" | "auth" | "strange") {
        return "answering";
    }
    if seen.running {
        let other = seen.install.as_ref().and_then(|i| i.web.port.filter(|&p| i.web.on == Some(true) && p != port && config::reaches_loopback(i.web.ip.as_deref().unwrap_or(""))));
        return if other.is_some() { "otherPort" } else { "steps" };
    }
    match &seen.install {
        None => "get",
        Some(i) if i.web.serves(port) => "start",
        Some(_) => "turnOn",
    }
}

// The installs looked for, in order: the first found is the one (Program
// Files' own folder for LHM, hers or someone's, after a running one and
// its task's).
fn pick(running: Option<PathBuf>, task: Option<PathBuf>, program_files: Option<PathBuf>, others: Vec<(&'static str, PathBuf)>) -> Option<(PathBuf, &'static str)> {
    running
        .map(|p| (p, "running"))
        .into_iter()
        .chain(task.filter(|p| p.is_file()).map(|p| (p, "task")))
        .chain(program_files.map(|p| (p, "programFiles")))
        .chain(others.into_iter().map(|(from, p)| (p, from)))
        .next()
}

// --- Its state, for the settings -------------------------------------------------------

#[derive(Clone, Debug)]
struct Job {
    stage: &'static str,
    got: u64,
    total: u64,
    version: String,
    asset: String,
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    error: Option<Value>,
    seen: Seen,
    looked: Option<Instant>,
    looking: bool,
    // The settings drawn again for the download's progress no more often.
    pushed: Option<Instant>,
}

static STATE: Lock<Option<State>> = Lock::new("lhm_setup::STATE", None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut s = STATE.lock().unwrap();
    f(s.get_or_insert_with(State::default))
}

// Where the download waits for the step as administrator (in her data folder).
pub fn tools(sh: &impl Host) -> PathBuf {
    sh.dir().join("tools")
}

fn port(sh: &impl Host) -> u16 {
    crate::lhm::Conf::from(&sh.monitor()).port
}

// What the settings show of it: the step offered (looking, till it was
// first looked for), where hers would go, what was found, a job under way,
// what went wrong. `status`: lhm.rs's (its web server answering or not);
// `shown`: LHM the source on the open settings, so what is found is looked
// at again now and then (on a thread of its own: the processes, its task,
// its config).
pub fn view(sh: &impl Host, status: &str, shown: bool) -> Value {
    let port = port(sh);
    let (seen, job, error, stale, looking, looked) = with(|s| {
        let every = if status == "found" { LOOK_EVERY_FOUND } else { LOOK_EVERY };
        (s.seen.clone(), s.job.clone(), s.error.clone(), s.looked.is_none_or(|t| t.elapsed() >= every), s.looking, s.looked.is_some())
    });
    if shown && stale && !looking && job.is_none() {
        look_soon(sh);
    }
    let offered = step(status, job.is_some(), &seen, port);
    // LHM is Windows' alone: nothing offered elsewhere.
    let step = if !cfg!(windows) {
        "off"
    } else if !looked && !matches!(offered, "answering" | "busy") {
        "looking"
    } else {
        offered
    };
    let install = seen.install.as_ref().map(|i| {
        json!({
            "exe": i.exe.to_string_lossy(),
            "dir": i.exe.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            "shown": crate::data::shown_path(i.exe.parent().unwrap_or(&i.exe)),
            "from": i.from,
            "hers": i.hers,
            "config": i.config,
            "webServer": i.web.on,
            "port": i.web.port,
        })
    });
    json!({
        "step": step,
        // Where hers goes: Program Files' (only administrators change it).
        "dir": install_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
        "install": install,
        "running": seen.running,
        "startup": seen.starts_at_logon(),
        "taskOther": seen.task.as_ref().filter(|_| !seen.starts_at_logon()).map(|t| t.to_string_lossy().into_owned()),
        "pawnio": seen.pawnio,
        "startupWanted": sh.monitor()["lhmStartup"] != false,
        "job": job.map(|j| json!({ "stage": j.stage, "got": j.got, "total": j.total, "version": j.version, "asset": j.asset })),
        "error": error,
    })
}

// Looked at again on a thread of its own; the settings drawn again if that changed.
fn look_soon(sh: &impl Host) {
    with(|s| s.looking = true);
    let sh = sh.host();
    std::thread::spawn(move || {
        let seen = look(sh.as_ref());
        // Running and not (yet) answering: asked now, not at the monitor's
        // next try (30 s apart while not found), before the steps are shown.
        if seen.running && crate::lhm::view()["status"] != "found" {
            crate::lhm::ask_now();
        }
        let changed = with(|s| {
            s.looking = false;
            s.looked = Some(Instant::now());
            let changed = s.seen != seen;
            s.seen = seen;
            changed
        });
        if changed {
            sh.push_settings();
        }
    });
}

// What is on this computer of LHM's now.
fn look(_sh: &impl Host) -> Seen {
    let dir = install_dir();
    let running = imp::running();
    let task = crate::logon::xml(TASK).ok().flatten().map(|x| PathBuf::from(crate::logon::seen(&x).program)).filter(|p| !p.as_os_str().is_empty());
    let program_files = dir.as_ref().and_then(|d| EXES.iter().map(|e| d.join(e)).find(|p| p.is_file()));
    let found = pick(running.clone().flatten(), task.clone(), program_files, imp::elsewhere());
    let install = found.map(|(exe, from)| {
        let text = std::fs::read_to_string(exe.with_extension("config")).ok();
        let web = text.as_deref().and_then(config::read).map(|pairs| config::web_server(&pairs)).unwrap_or_default();
        // Hers: in her folder, with her marker.
        let hers = dir.as_deref().is_some_and(|d| exe.parent().is_some_and(|p| same_path(p, d)) && hers_in(d).is_some());
        Install { hers, config: text.is_some(), exe, from, web }
    });
    Seen { install, running: running.is_some(), task, pawnio: imp::pawnio() }
}

fn set_stage(sh: &impl Host, stage: &'static str) {
    with(|s| {
        if let Some(job) = s.job.as_mut() {
            job.stage = stage;
        }
    });
    sh.log(&format!("lhm: {stage}"));
    sh.push_settings();
}

// A job of the settings' (get, start, startup, noStartup, remove), on its
// own thread, one at a time; or at once: usePort, folder, look, dismiss.
pub fn act(sh: &impl Host, what: &str) {
    match what {
        "look" => return look_soon(sh),
        "dismiss" => {
            with(|s| s.error = None);
            return sh.push_settings();
        }
        "folder" => {
            if let Some(i) = with(|s| s.seen.install.clone()) {
                imp::open_folder(i.exe.parent().unwrap_or(&i.exe));
            }
            return;
        }
        "usePort" => {
            let other = with(|s| s.seen.install.as_ref().and_then(|i| i.web.port));
            if let Some(port) = other {
                let mut monitor = sh.monitor();
                if !monitor.is_object() {
                    monitor = json!({});
                }
                monitor["lhmPort"] = json!(port);
                sh.set_monitor(monitor);
                crate::lhm::ask_now();
            }
            return;
        }
        "get" | "start" | "startup" | "noStartup" | "remove" => {}
        _ => return,
    }
    let what = match what {
        "get" => "get",
        "start" => "start",
        "startup" => "startup",
        "noStartup" => "noStartup",
        _ => "remove",
    };
    let began = with(|s| {
        if s.job.is_some() {
            return false;
        }
        s.job = Some(Job { stage: if what == "get" { "release" } else { "look" }, got: 0, total: 0, version: String::new(), asset: String::new() });
        s.error = None;
        true
    });
    if !began {
        return;
    }
    sh.push_settings();
    let sh = sh.host();
    std::thread::spawn(move || {
        sh.log(&format!("lhm: {what}"));
        let done = match what {
            "get" => get(sh.as_ref()),
            "start" => start_found(sh.as_ref()),
            "startup" => startup_on(sh.as_ref()),
            "noStartup" => startup_off(sh.as_ref()),
            _ => remove(sh.as_ref()),
        };
        if let Err(e) = &done {
            sh.log(&format!("lhm: {what} failed: {e}"));
        }
        let seen = look(sh.as_ref());
        with(|s| {
            s.job = None;
            s.error = done.err();
            s.seen = seen;
            s.looked = Some(Instant::now());
        });
        sh.push_settings();
    });
}

// --- Download ------------------------------------------------------------------------

fn testing() -> bool {
    std::env::var(RELEASE_TEST).is_ok_and(|v| !v.is_empty())
}

// Through Windows' proxy first, where one is set and none is in the
// environment (ureq takes that by itself), then straight: proxy::web_ways,
// as the updates and the crash reports.
fn user_agent() -> String {
    format!("wakuwaku/{}", env!("CARGO_PKG_VERSION"))
}

fn latest() -> Result<Value, String> {
    let url = std::env::var(RELEASE_TEST).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| LATEST.to_string());
    let mut last = String::from("no way");
    for way in crate::proxy::web_ways(&url) {
        let Some(agent) = way.agent(Duration::from_secs(20)) else { continue };
        match agent.get(&url).header("user-agent", &user_agent()).header("accept", "application/vnd.github+json").call() {
            Ok(mut res) => return res.body_mut().read_json::<Value>().map_err(|e| e.to_string()),
            Err(e) => last = format!("{}: {e}", way.name()),
        }
    }
    Err(last)
}

// Downloaded to `to`, its SHA-256 as it comes; the progress for the settings.
fn download(sh: &impl Host, url: &str, to: &Path) -> Result<String, String> {
    let mut last = String::from("no way");
    for way in crate::proxy::web_ways(url) {
        let Some(agent) = way.agent(Duration::from_secs(600)) else { continue };
        let mut res = match agent.get(url).header("user-agent", &user_agent()).call() {
            Ok(res) => res,
            Err(e) => {
                last = format!("{}: {e}", way.name());
                continue;
            }
        };
        if let Some(total) = res.body().content_length() {
            with(|s| s.job.iter_mut().for_each(|j| j.total = total));
        }
        let mut reader = res.body_mut().with_config().limit(MAX_ZIP).reader();
        let mut file = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut got = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            hash.update(&buf[..n]);
            got += n as u64;
            let push = with(|s| {
                s.job.iter_mut().for_each(|j| j.got = got);
                let due = s.pushed.is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
                if due {
                    s.pushed = Some(Instant::now());
                }
                due
            });
            if push {
                sh.push_settings();
            }
        }
        file.flush().map_err(|e| e.to_string())?;
        return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect());
    }
    Err(last)
}

// The download's checks: the URL GitHub's own for LHM's releases (a test's
// from anywhere), a SHA-256 given, the file as it says.
pub fn verified(asset: &Asset, got: Option<&str>, testing: bool) -> Result<(), Value> {
    if !testing && !asset.url.starts_with(DOWNLOADS) {
        return Err(error("elsewhere", asset.url.clone()));
    }
    let Some(digest) = asset.digest.as_deref() else { return Err(error("noDigest", asset.name.clone())) };
    match got {
        None => Ok(()),
        Some(got) if got == digest => Ok(()),
        Some(got) => Err(error("digest", format!("{got} ≠ {digest}"))),
    }
}

// Download and check; then the one step as administrator (admin: checked
// again there, put in Program Files, its config, its task, started); then
// its answer waited for.
fn get(sh: &impl Host) -> Result<(), Value> {
    let release = latest().map_err(|e| error("release", e))?;
    let version = version_of(&release).unwrap_or_default();
    let asset = choose(&release, &imp::desktop_runtimes(), std::env::consts::ARCH).ok_or_else(|| error("noAsset", version.clone()))?;
    verified(&asset, None, testing())?;
    with(|s| {
        if let Some(j) = s.job.as_mut() {
            (j.version, j.asset, j.total) = (version.clone(), asset.name.clone(), asset.size);
        }
    });
    sh.log(&format!("lhm: v{version}, {} ({} bytes, {:?}) from {}", asset.name, asset.size, asset.runtime, asset.url));
    set_stage(sh, "download");
    let tools = tools(sh);
    std::fs::create_dir_all(&tools).map_err(|e| error("download", format!("{}: {e}", tools.display())))?;
    let part = tools.join("LibreHardwareMonitor.zip.part");
    let got = download(sh, &asset.url, &part).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        error("download", e)
    })?;
    set_stage(sh, "verify");
    let checked = verified(&asset, Some(&got), testing()).and_then(|_| {
        // Whole, with its exe, before anyone is asked anything.
        let bytes = std::fs::read(&part).map_err(|e| error("zip", e.to_string()))?;
        let entries = zip::entries(&bytes).map_err(|e| error("extract", e))?;
        if !entries.iter().any(|e| EXES.iter().any(|x| e.name.rsplit(['/', '\\']).next() == Some(*x))) {
            return Err(error("extract", "no LibreHardwareMonitor.exe in it"));
        }
        Ok(())
    });
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    sh.log(&format!("lhm: {} downloaded, its SHA-256 as GitHub gives it ({got})", asset.name));
    let user = crate::logon::user_sid().ok_or_else(|| error("task", "no SID"))?;
    let startup = sh.monitor()["lhmStartup"] != false;
    let asked = ask_admin(sh, &AdminAsk::Install { zip: part.clone(), sha256: got, port: port(sh), user, startup }, "install");
    let _ = std::fs::remove_file(&part);
    asked?;
    wait_answer(sh)
}

// Someone's own LHM's config, its web server turned on (kept first as
// <config>.wakuwaku.bak), as she may write it: one in a folder only
// administrators change is not (an error: the steps then).
fn write_config(exe: &Path, port: u16) -> Result<(), Value> {
    let file = exe.with_extension("config");
    let existing = std::fs::read_to_string(&file).ok();
    if existing.is_some() {
        let backup = PathBuf::from(format!("{}.wakuwaku.bak", file.display()));
        if !backup.exists() {
            std::fs::copy(&file, &backup).map_err(|e| error("config", format!("{}: {e}", backup.display())))?;
        }
    }
    std::fs::write(&file, config::turned_on(existing.as_deref(), port, false)).map_err(|e| error("config", format!("{}: {e}", file.display())))
}

// --- Its start --------------------------------------------------------------------------

// What Windows' question (UAC) came to.
#[derive(Debug, PartialEq)]
pub enum Asked {
    // Started: its exit code when waited for.
    Ran(Option<u32>),
    Declined,
    Failed(String),
}

static ASKED_N: AtomicU32 = AtomicU32::new(0);

// `file` run as administrator (Windows asks the person), waited for up to
// `wait_ms` if given; for a test, written down and its answer waited for
// (WAKUWAKU_TEST_ELEVATE).
fn elevate(sh: &impl Host, file: &Path, params: &str, dir: &Path, wait_ms: Option<u32>) -> Asked {
    sh.log(&format!("lhm: as administrator: {} {params}", file.display()));
    if let Some(test) = std::env::var_os(ELEVATE_TEST).filter(|v| !v.is_empty()) {
        // Hers alone and never used before (another run of hers left its own).
        let name = format!("{}-{}", std::process::id(), ASKED_N.fetch_add(1, Ordering::SeqCst));
        let asked = asked_by_test(Path::new(&test), &name, file, params, dir, wait_ms, Duration::from_secs(300));
        sh.log(&format!("lhm: the test answered for Windows: {asked:?}"));
        return asked;
    }
    imp::elevate(sh.owner(), file, params, dir, wait_ms)
}

// For a test machine where no one answers Windows' question: what would be
// run as administrator written to <test>/elevate-<name>.json ({ file,
// params, dir, wait }; the name her pid and a count), and the answer read
// from <test>/elevate-<name>.done once whoever runs it there has (its exit
// code, or "declined").
fn asked_by_test(test: &Path, n: &str, file: &Path, params: &str, dir: &Path, wait_ms: Option<u32>, patience: Duration) -> Asked {
    let ask = json!({ "file": file, "params": params, "dir": dir, "wait": wait_ms.is_some() });
    // Whole or not there: written aside, then named.
    let part = test.join(format!("elevate-{n}.part"));
    if let Err(e) = std::fs::write(&part, ask.to_string()).and_then(|_| std::fs::rename(&part, test.join(format!("elevate-{n}.json")))) {
        return Asked::Failed(e.to_string());
    }
    let done = test.join(format!("elevate-{n}.done"));
    let began = Instant::now();
    while began.elapsed() < patience {
        if let Ok(said) = std::fs::read_to_string(&done) {
            let said = said.trim();
            return if said == "declined" { Asked::Declined } else { Asked::Ran(said.parse().ok()) };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Asked::Failed("no answer".into())
}

// Her exe run as administrator for one step (admin), waited for; its exit
// code as an error of the settings'.
fn ask_admin(sh: &impl Host, ask: &AdminAsk, stage: &'static str) -> Result<(), Value> {
    set_stage(sh, stage);
    let exe = crate::data::exe().map_err(|e| error("start", e.to_string()))?;
    let args = admin_args(ask).ok_or_else(|| error("args", ""))?;
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    match elevate(sh, &exe, &args, &dir, Some(300_000)) {
        Asked::Ran(Some(0)) => {
            sh.log(&format!("lhm: as administrator: {} done", args.split(' ').next().unwrap_or("")));
            Ok(())
        }
        Asked::Ran(Some(code)) => Err(error(AdminFail::of(code).map_or("admin", AdminFail::code), code.to_string())),
        Asked::Ran(None) => Err(error("admin", "")),
        Asked::Declined => Err(error("declined", "")),
        Asked::Failed(e) => Err(error("start", e)),
    }
}

// Started as administrator: by its task where that runs it (no question
// then), else Windows asks (its manifest asks for administrator).
fn start(sh: &impl Host, exe: &Path) -> Result<(), Value> {
    set_stage(sh, "start");
    let task = crate::logon::xml(TASK).ok().flatten().map(|x| crate::logon::seen(&x).program);
    if task.is_some_and(|t| same_path(Path::new(&t), exe)) {
        match crate::logon::run(TASK) {
            Ok(()) => {
                sh.log("lhm: started by its task");
                return Ok(());
            }
            Err(e) => sh.log(&format!("lhm: its task would not run it ({e}): started as administrator")),
        }
    }
    let dir = exe.parent().unwrap_or(exe);
    match elevate(sh, exe, "", dir, None) {
        Asked::Ran(_) => Ok(()),
        Asked::Declined => Err(error("declined", "")),
        Asked::Failed(e) => Err(error("start", e)),
    }
}

// Found, stopped: its web server turned on where it is not (hers by the
// step as administrator, which starts it too; someone's own as she may),
// and started.
fn start_found(sh: &impl Host) -> Result<(), Value> {
    let seen = look(sh);
    let install = seen.install.ok_or_else(|| error("gone", ""))?;
    if seen.running {
        return Err(error("running", ""));
    }
    let port = port(sh);
    if install.web.serves(port) {
        start(sh, &install.exe)?;
    } else if install.hers {
        ask_admin(sh, &AdminAsk::Config { port }, "elevate")?;
    } else {
        set_stage(sh, "config");
        write_config(&install.exe, port)?;
        start(sh, &install.exe)?;
    }
    wait_answer(sh)
}

// Hers alone: its task made or taken away, or the whole of it removed.
fn hers_only(sh: &impl Host) -> Result<(), Value> {
    match look(sh).install {
        Some(i) if i.hers => Ok(()),
        _ => Err(error("gone", "")),
    }
}

fn startup_on(sh: &impl Host) -> Result<(), Value> {
    hers_only(sh)?;
    let user = crate::logon::user_sid().ok_or_else(|| error("task", "no SID"))?;
    ask_admin(sh, &AdminAsk::Startup { user }, "elevate")
}

fn startup_off(sh: &impl Host) -> Result<(), Value> {
    hers_only(sh)?;
    ask_admin(sh, &AdminAsk::NoStartup, "elevate")
}

fn remove(sh: &impl Host) -> Result<(), Value> {
    hers_only(sh)?;
    ask_admin(sh, &AdminAsk::Remove, "elevate")
}

// Its web server's answer (any: a password asked for counts), every second
// for a few minutes; then the monitor asks it at once.
fn wait_answer(sh: &impl Host) -> Result<(), Value> {
    set_stage(sh, "wait");
    let port = port(sh);
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(500))).proxy(None).build().new_agent();
    let began = Instant::now();
    while began.elapsed() < ANSWER_WAIT {
        let answered = match agent.get(&format!("http://127.0.0.1:{port}/data.json")).call() {
            Ok(_) | Err(ureq::Error::StatusCode(_)) => true,
            Err(_) => false,
        };
        if answered {
            sh.log(&format!("lhm: its web server answers on {port}, {} s after its start", began.elapsed().as_secs()));
            crate::lhm::ask_now();
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(error("noAnswer", port.to_string()))
}

// --- The step as administrator -------------------------------------------------------
//
// LHM's task starts its exe with the highest rights at every logon: an exe
// any program of the user's could replace (or put a DLL beside) would be
// theirs to start so, a way round Windows' question. So hers lives in
// %ProgramFiles%\LibreHardwareMonitor (install_dir), which only
// administrators change (DACL_SDDL, set as the folder is made and read back
// before anything goes in), and everything that writes there, or makes its
// task, is one step of her exe run as administrator (ADMIN_FLAG; the one
// question Windows asks): install (the zip read once, its SHA-256 checked
// against the one given, then unpacked from those same bytes, so nothing
// swapped meanwhile gets in; its config, the marker, its task, its start),
// config (its web server turned on, then started), startup and noStartup
// (its task, for hers alone), remove (its task and the folder). The exe it
// starts is the one in that folder, never one named on its command line;
// nothing it writes is outside it (its answer is its exit code). An LHM the
// person put elsewhere stays theirs: she says where it is, and its own
// Options → Run On Windows Startup is LHM's to offer.

// One step asked of her exe as administrator.
#[derive(Clone, Debug, PartialEq)]
pub enum AdminAsk {
    Install { zip: PathBuf, sha256: String, port: u16, user: String, startup: bool },
    Config { port: u16 },
    Startup { user: String },
    NoStartup,
    Remove,
}

// Why a step failed: its exit code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AdminFail {
    Args = 10,
    Zip = 11,
    Digest = 12,
    NotOurs = 13,
    Running = 14,
    Folder = 15,
    Extract = 16,
    Config = 17,
    Task = 18,
    Start = 19,
    Gone = 20,
}

impl AdminFail {
    const ALL: [AdminFail; 11] = [AdminFail::Args, AdminFail::Zip, AdminFail::Digest, AdminFail::NotOurs, AdminFail::Running, AdminFail::Folder, AdminFail::Extract, AdminFail::Config, AdminFail::Task, AdminFail::Start, AdminFail::Gone];

    pub fn of(exit: u32) -> Option<AdminFail> {
        AdminFail::ALL.into_iter().find(|f| *f as u32 == exit)
    }

    // As the settings' errors are named (lhm.err*).
    pub fn code(self) -> &'static str {
        match self {
            AdminFail::Args => "args",
            AdminFail::Zip => "zip",
            AdminFail::Digest => "digest",
            AdminFail::NotOurs => "notOurs",
            AdminFail::Running => "running",
            AdminFail::Folder => "folder",
            AdminFail::Extract => "extract",
            AdminFail::Config => "config",
            AdminFail::Task => "task",
            AdminFail::Start => "start",
            AdminFail::Gone => "gone",
        }
    }
}

fn is_sid(s: &str) -> bool {
    s.starts_with("S-1-") && s.len() <= 184 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b'S')
}

// Its command line after ADMIN_FLAG; None for what cannot be said there (a
// path with a quote in it).
pub fn admin_args(ask: &AdminAsk) -> Option<String> {
    Some(match ask {
        AdminAsk::Install { zip, sha256, port, user, startup } => {
            let zip = zip.to_string_lossy();
            if zip.contains('"') || zip.ends_with('\\') {
                return None;
            }
            format!("{ADMIN_FLAG} install --zip \"{zip}\" --sha256 {sha256} --port {port} --user {user}{}", if *startup { " --startup" } else { "" })
        }
        AdminAsk::Config { port } => format!("{ADMIN_FLAG} config --port {port}"),
        AdminAsk::Startup { user } => format!("{ADMIN_FLAG} startup --user {user}"),
        AdminAsk::NoStartup => format!("{ADMIN_FLAG} noStartup"),
        AdminAsk::Remove => format!("{ADMIN_FLAG} remove"),
    })
}

// The step, from what follows ADMIN_FLAG on her command line; each value checked.
pub fn admin_ask(args: &[String]) -> Result<AdminAsk, String> {
    let (action, rest) = args.split_first().ok_or("no step")?;
    let value = |name: &str| rest.iter().position(|a| a == name).and_then(|i| rest.get(i + 1)).map(String::as_str);
    let port = || value("--port").and_then(|p| p.parse::<u16>().ok()).filter(|&p| p > 0).ok_or("--port");
    let user = || value("--user").filter(|u| is_sid(u)).map(str::to_string).ok_or("--user");
    Ok(match action.as_str() {
        "install" => AdminAsk::Install {
            zip: value("--zip").filter(|z| !z.is_empty()).map(PathBuf::from).ok_or("--zip")?,
            sha256: value("--sha256").and_then(sha256_hex).ok_or("--sha256")?,
            port: port()?,
            user: user()?,
            startup: rest.iter().any(|a| a == "--startup"),
        },
        "config" => AdminAsk::Config { port: port()? },
        "startup" => AdminAsk::Startup { user: user()? },
        "noStartup" => AdminAsk::NoStartup,
        "remove" => AdminAsk::Remove,
        other => return Err(format!("no step {other:?}")),
    })
}

// Where hers goes: <Program Files>\LibreHardwareMonitor (the known folder,
// as the registry has it, not the environment's word).
pub fn install_dir() -> Option<PathBuf> {
    imp::program_files().map(|p| p.join(FOLDER))
}

// The allowed (A) entries of a security descriptor's DACL in SDDL, each
// its rights and whom, and whether it is protected (P: nothing inherited
// from above); None without a DACL. Rights as hex or as SDDL's letters.
pub fn granted(sddl: &str) -> Option<(bool, Vec<(u32, String)>)> {
    let d = sddl.find("D:")?;
    let rest = &sddl[d + 2..];
    let rest = &rest[..rest.find("S:").unwrap_or(rest.len())];
    let flags = &rest[..rest.find('(').unwrap_or(rest.len())];
    let letters = |s: &str| -> Option<u32> {
        if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            return u32::from_str_radix(hex, 16).ok();
        }
        let mut mask = 0;
        for pair in s.as_bytes().chunks(2) {
            mask |= match pair {
                b"FA" => 0x001F_01FF,
                b"FR" => 0x0012_0089,
                b"FW" => 0x0012_0116,
                b"FX" => 0x0012_00A0,
                b"GA" => 0x1000_0000,
                b"GX" => 0x2000_0000,
                b"GW" => 0x4000_0000,
                b"GR" => 0x8000_0000,
                b"SD" => 0x0001_0000,
                b"RC" => 0x0002_0000,
                b"WD" => 0x0004_0000,
                b"WO" => 0x0008_0000,
                _ => return None,
            };
        }
        Some(mask)
    };
    let mut out = Vec::new();
    for ace in rest.split('(').skip(1) {
        let parts: Vec<&str> = ace.trim_end_matches(')').split(';').collect();
        if parts.len() < 6 {
            return None;
        }
        if parts[0] == "A" {
            out.push((letters(parts[2])?, parts[5].to_string()));
        }
    }
    Some((flags.contains('P'), out))
}

// Whether a folder's DACL lets only administrators change it: protected,
// all and only to SYSTEM and the Administrators, and nothing that writes,
// deletes or changes its rights to anyone else (Users read and run).
pub fn admin_only(sddl: &str) -> bool {
    // FILE_WRITE_DATA, APPEND, WRITE_EA, DELETE_CHILD, WRITE_ATTRIBUTES,
    // DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_WRITE and GENERIC_ALL.
    const WRITES: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x0001_0000 | 0x0004_0000 | 0x0008_0000 | 0x4000_0000 | 0x1000_0000;
    let Some((protected, aces)) = granted(sddl) else { return false };
    let admins = ["SY", "BA", "S-1-5-18", "S-1-5-32-544"];
    protected && aces.iter().any(|(_, who)| admins.contains(&who.as_str())) && aces.iter().all(|(mask, who)| admins.contains(&who.as_str()) || mask & WRITES == 0)
}

// The marker she leaves in hers.
fn marker(sha256: &str) -> String {
    json!({ "installedBy": "Wakuwaku", "wakuwaku": env!("CARGO_PKG_VERSION"), "sha256": sha256, "at": crate::now_ms() }).to_string()
}

// Hers there: its exe, when the marker says she put it there.
fn hers_in(dir: &Path) -> Option<PathBuf> {
    dir.join(MARKER).is_file().then(|| EXES.iter().map(|e| dir.join(e)).find(|p| p.is_file())).flatten()
}

// The zip checked against its SHA-256 and unpacked into `dir`: the folder
// made by `make` (as administrator: only administrators may change it),
// hers before it kept as its config (one that is not hers, with anything in
// it, left alone: NotOurs); its config turned on at `port`, in the tray,
// and the marker. Its exe.
pub fn place(dir: &Path, bytes: &[u8], sha256: &str, port: u16, make: impl Fn(&Path) -> Result<(), AdminFail>) -> Result<PathBuf, AdminFail> {
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got != sha256 {
        return Err(AdminFail::Digest);
    }
    zip::entries(bytes).map_err(|_| AdminFail::Extract)?;
    let mut kept = None;
    if dir.exists() {
        let empty = std::fs::read_dir(dir).map_err(|_| AdminFail::Folder)?.next().is_none();
        if !empty && !dir.join(MARKER).is_file() {
            return Err(AdminFail::NotOurs);
        }
        kept = EXES.iter().find_map(|e| std::fs::read_to_string(dir.join(e).with_extension("config")).ok());
        std::fs::remove_dir_all(dir).map_err(|_| AdminFail::Folder)?;
    }
    make(dir)?;
    zip::extract(bytes, dir).map_err(|_| AdminFail::Extract)?;
    let exe = EXES.iter().map(|e| dir.join(e)).find(|p| p.is_file()).ok_or(AdminFail::Extract)?;
    std::fs::write(exe.with_extension("config"), config::turned_on(kept.as_deref(), port, true)).map_err(|_| AdminFail::Config)?;
    std::fs::write(dir.join(MARKER), marker(sha256)).map_err(|_| AdminFail::Folder)?;
    Ok(exe)
}

// Her exe run with ADMIN_FLAG (main.rs, before anything of hers starts): the
// step, its exit code.
pub fn admin(args: &[String]) -> i32 {
    match admin_ask(args) {
        Ok(ask) => match admin_do(&ask) {
            Ok(()) => 0,
            Err(f) => f as i32,
        },
        Err(_) => AdminFail::Args as i32,
    }
}

// The folder made as administrator with DACL_SDDL, its owner the
// Administrators, and read back: only administrators may change it.
fn make_admin_only(dir: &Path) -> Result<(), AdminFail> {
    imp::make_dir(dir, &format!("{OWNER_SDDL}{DACL_SDDL}")).map_err(|_| AdminFail::Folder)?;
    match imp::sddl_of(dir) {
        Some(sddl) if admin_only(&sddl) && sddl.contains("O:BA") => Ok(()),
        _ => {
            let _ = std::fs::remove_dir_all(dir);
            Err(AdminFail::Folder)
        }
    }
}

// LHM's task, as hers: none, or one for hers, or for an exe no longer there.
fn task_is_hers(exe: &Path) -> Result<bool, AdminFail> {
    let task = crate::logon::xml(TASK).map_err(|_| AdminFail::Task)?;
    let Some(program) = task.map(|x| PathBuf::from(crate::logon::seen(&x).program)) else { return Ok(false) };
    if same_path(&program, exe) {
        Ok(true)
    } else if program.is_file() {
        // Someone's own LHM's: not hers to change.
        Err(AdminFail::Task)
    } else {
        Ok(false)
    }
}

fn make_lhm_task(exe: &Path, user: &str) -> Result<(), AdminFail> {
    task_is_hers(exe)?;
    let dir = exe.parent().unwrap_or(exe);
    crate::logon::register(TASK, &task_xml(user, &exe.to_string_lossy(), &dir.to_string_lossy())).map_err(|_| AdminFail::Task)
}

// Started, as administrator already: by its task where it is hers, else
// itself (in its folder: it unpacks PawnIO's setup into the current one).
fn admin_start(exe: &Path) -> Result<(), AdminFail> {
    if task_is_hers(exe).unwrap_or(false) && crate::logon::run(TASK).is_ok() {
        return Ok(());
    }
    std::process::Command::new(exe).current_dir(exe.parent().unwrap_or(exe)).spawn().map(drop).map_err(|_| AdminFail::Start)
}

fn running_from(dir: &Path) -> bool {
    imp::running().flatten().is_some_and(|p| p.parent().is_some_and(|d| same_path(d, dir)))
}

fn admin_do(ask: &AdminAsk) -> Result<(), AdminFail> {
    let dir = install_dir().ok_or(AdminFail::Folder)?;
    match ask {
        AdminAsk::Install { zip, sha256, port, user, startup } => {
            let mut bytes = Vec::new();
            std::fs::File::open(zip).and_then(|f| f.take(MAX_ZIP + 1).read_to_end(&mut bytes)).map_err(|_| AdminFail::Zip)?;
            if bytes.len() as u64 > MAX_ZIP {
                return Err(AdminFail::Zip);
            }
            if running_from(&dir) {
                return Err(AdminFail::Running);
            }
            let exe = place(&dir, &bytes, sha256, *port, make_admin_only)?;
            if *startup {
                make_lhm_task(&exe, user)?;
            }
            admin_start(&exe)
        }
        AdminAsk::Config { port } => {
            let exe = hers_in(&dir).ok_or(AdminFail::Gone)?;
            if running_from(&dir) {
                return Err(AdminFail::Running);
            }
            let file = exe.with_extension("config");
            let existing = std::fs::read_to_string(&file).ok();
            std::fs::write(&file, config::turned_on(existing.as_deref(), *port, true)).map_err(|_| AdminFail::Config)?;
            admin_start(&exe)
        }
        AdminAsk::Startup { user } => make_lhm_task(&hers_in(&dir).ok_or(AdminFail::Gone)?, user),
        AdminAsk::NoStartup => {
            let exe = hers_in(&dir).ok_or(AdminFail::Gone)?;
            if task_is_hers(&exe)? {
                crate::logon::remove(TASK).map_err(|_| AdminFail::Task)?;
            }
            Ok(())
        }
        AdminAsk::Remove => {
            let exe = hers_in(&dir).ok_or(AdminFail::Gone)?;
            if running_from(&dir) {
                return Err(AdminFail::Running);
            }
            if task_is_hers(&exe).unwrap_or(false) {
                crate::logon::remove(TASK).map_err(|_| AdminFail::Task)?;
            }
            std::fs::remove_dir_all(&dir).map_err(|_| AdminFail::Folder)
        }
    }
}

// --- Windows ----------------------------------------------------------------------------

#[cfg(windows)]
#[path = "windows.rs"]
mod imp;
#[cfg(not(windows))]
#[path = "other.rs"]
mod imp;

#[cfg(test)]
mod tests;
