use super::*;

// LHM 0.9.6's release as GitHub's API gives it (2026-02-14; digests as
// there, and as winget's manifest has the first), and 0.9.4's (no digest).
fn release_096() -> Value {
    json!({
        "tag_name": "v0.9.6", "draft": false, "prerelease": false,
        "assets": [
            { "name": "LibreHardwareMonitor.NET.10.zip", "size": 8889121, "digest": "sha256:29739c4959b01b348fddad87664066634bcfd4f46e9bf41e4e916c318bcfdb99",
              "browser_download_url": "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.NET.10.zip" },
            { "name": "LibreHardwareMonitor.zip", "size": 6632626, "digest": "sha256:086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001",
              "browser_download_url": "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.zip" }
        ]
    })
}

#[test]
fn the_asset_is_the_one_that_needs_nothing_installed() {
    assert_eq!(runtime_of("LibreHardwareMonitor.zip"), Some(Runtime::Framework));
    assert_eq!(runtime_of("LibreHardwareMonitor-net472.zip"), Some(Runtime::Framework));
    assert_eq!(runtime_of("LibreHardwareMonitor.NET.10.zip"), Some(Runtime::Net(10)));
    assert_eq!(runtime_of("LibreHardwareMonitor-net8.0-windows.zip"), Some(Runtime::Net(8)));
    assert_eq!(runtime_of("LibreHardwareMonitor.Windows.Forms.zip"), Some(Runtime::Framework));
    for not in ["LibreHardwareMonitorLib.0.9.6.nupkg", "LibreHardwareMonitorLib.zip", "Source code.zip", "LibreHardwareMonitor.7z", "OpenHardwareMonitor.zip"] {
        assert_eq!(runtime_of(not), None, "{not}");
    }
    // .NET 10's desktop runtime here (as on the user's PC) or not: the
    // .NET Framework's all the same.
    for desktop in [&[][..], &[8, 9, 10][..]] {
        let a = choose(&release_096(), desktop, "x86_64").unwrap();
        assert_eq!((a.name.as_str(), a.size, a.runtime), ("LibreHardwareMonitor.zip", 6632626, Runtime::Framework));
        assert_eq!(a.digest.as_deref(), Some("086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001"));
    }
    // A release with only a .NET 10 build: taken only with its runtime here.
    let only_net = json!({ "tag_name": "v1.0.0", "assets": [release_096()["assets"][0].clone()] });
    assert_eq!(choose(&only_net, &[8], "x86_64"), None);
    assert_eq!(choose(&only_net, &[10], "x86_64").map(|a| a.runtime), Some(Runtime::Net(10)));
    // Builds for each processor: this one's, else one for any.
    let arches = json!({ "assets": [
        { "name": "LibreHardwareMonitor-arm64.zip", "browser_download_url": "https://x/arm" },
        { "name": "LibreHardwareMonitor-x64.zip", "browser_download_url": "https://x/x64" },
        { "name": "LibreHardwareMonitor.zip", "browser_download_url": "https://x/any" } ] });
    assert_eq!(choose(&arches, &[], "x86_64").unwrap().url, "https://x/x64");
    assert_eq!(choose(&arches, &[], "aarch64").unwrap().url, "https://x/arm");
    assert_eq!(choose(&arches, &[], "x86").unwrap().url, "https://x/any");
    assert_eq!(version_of(&release_096()).as_deref(), Some("0.9.6"));
    assert_eq!(version_of(&json!({ "tag_name": "v0.9.7-pre", "prerelease": true })), None);
}

// Only from GitHub's downloads for LHM, only with GitHub's SHA-256, and
// only the file it is of.
#[test]
fn the_download_is_checked() {
    let a = choose(&release_096(), &[], "x86_64").unwrap();
    assert_eq!(verified(&a, None, false), Ok(()));
    assert_eq!(verified(&a, Some("086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001"), false), Ok(()));
    assert_eq!(verified(&a, Some(&"0".repeat(64)), false).unwrap_err()["code"], "digest");
    let elsewhere = Asset { url: "https://example.com/LibreHardwareMonitor.zip".into(), ..a.clone() };
    assert_eq!(verified(&elsewhere, None, false).unwrap_err()["code"], "elsewhere");
    assert_eq!(verified(&elsewhere, None, true), Ok(()));
    let r094 = json!({ "tag_name": "v0.9.4", "assets": [{ "name": "LibreHardwareMonitor-net472.zip", "size": 1930741, "digest": null,
        "browser_download_url": "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.4/LibreHardwareMonitor-net472.zip" }] });
    let old = choose(&r094, &[], "x86_64").unwrap();
    assert_eq!(verified(&old, None, false).unwrap_err()["code"], "noDigest");
}

// A config as LHM 0.9.6 leaves it (its keys as MainForm and HttpServer
// write them), a sensor's own name with the letters XML escapes.
const SAVED: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<configuration>\r\n  <appSettings>\r\n    <add key=\"startMinMenuItem\" value=\"false\" />\r\n    <add key=\"minTrayMenuItem\" value=\"true\" />\r\n    <add key=\"runWebServerMenuItem\" value=\"false\" />\r\n    <add key=\"/lpc/nct6799d/0/fan/1/name\" value=\"CPU &amp; &lt;pump&gt; &quot;1&quot;&#xA;\" />\r\n    <add key=\"listenerIp\" value=\"?\" />\r\n    <add key=\"listenerPort\" value=\"8085\" />\r\n    <add key=\"authenticationEnabled\" value=\"false\" />\r\n    <add key=\"authenticationPassword\" value=\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\" />\r\n  </appSettings>\r\n</configuration>";

#[test]
fn its_config_is_read_and_written_back_as_lhm_writes_it() {
    let pairs = config::read(SAVED).unwrap();
    assert_eq!(pairs.len(), 8);
    assert_eq!(pairs[3], ("/lpc/nct6799d/0/fan/1/name".to_string(), "CPU & <pump> \"1\"\n".to_string()));
    assert_eq!(config::write(&pairs), SAVED);
    assert_eq!(config::web_server(&pairs), config::WebServer { on: Some(false), port: Some(8085), ip: Some("?".into()) });
    // Single quotes, attributes the other way round, a comment, an empty one.
    let hand = "<configuration><!-- <add key=\"x\" value=\"y\"/> --><appSettings><add value='9000' key='listenerPort'/><add key=\"runWebServerMenuItem\" value=\"true\"></add></appSettings></configuration>";
    let pairs = config::read(hand).unwrap();
    assert_eq!(pairs, [("listenerPort".to_string(), "9000".to_string()), ("runWebServerMenuItem".to_string(), "true".to_string())]);
    assert_eq!(config::read("<configuration><appSettings /></configuration>"), Some(vec![]));
    assert_eq!(config::read("not xml"), None);
    assert_eq!(config::read("<appSettings></appSettings>"), None);
}

#[test]
fn its_web_server_is_turned_on_the_rest_kept() {
    // The person's own LHM: on, at her port, listening as before (an
    // address 127.0.0.1 reaches), nothing else touched.
    let on = config::read(&config::turned_on(Some(SAVED), 8086, false)).unwrap();
    let before = config::read(SAVED).unwrap();
    assert_eq!(on.len(), before.len());
    assert_eq!(config::web_server(&on), config::WebServer { on: Some(true), port: Some(8086), ip: Some("?".into()) });
    assert!(on.iter().zip(&before).all(|(a, b)| a.0 == b.0 && (a.1 == b.1 || ["runWebServerMenuItem", "listenerPort"].contains(&a.0.as_str()))));
    assert!(config::web_server(&on).serves(8086) && !config::web_server(&on).serves(8085));
    // Listening on one of its network's addresses alone: 127.0.0.1 put in its place.
    let lan = SAVED.replace("value=\"?\"", "value=\"192.168.1.20\"");
    assert!(!config::web_server(&config::read(&lan).unwrap()).serves(8085));
    let fixed = config::read(&config::turned_on(Some(&lan), 8085, false)).unwrap();
    assert_eq!(config::web_server(&fixed).ip.as_deref(), Some("127.0.0.1"));
    // Hers, new: in the tray, on this computer alone.
    let hers = config::read(&config::turned_on(None, 8085, true)).unwrap();
    let get = |k: &str| hers.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!((get("runWebServerMenuItem"), get("listenerPort"), get("listenerIp"), get("startMinMenuItem"), get("minTrayMenuItem")), (Some("true"), Some("8085"), Some("127.0.0.1"), Some("true"), Some("true")));
    // Not LHM's: as none.
    assert_eq!(config::turned_on(Some("garbage"), 8085, true), config::turned_on(None, 8085, true));
    for ip in ["?", "+", "0.0.0.0", "127.0.0.1"] {
        assert!(config::reaches_loopback(ip), "{ip}");
    }
    assert!(!config::reaches_loopback("10.0.0.5"));
}

use crate::zip::tests::zip_of;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wakuwaku-lhm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_zip_is_unpacked_inside_its_folder_alone() {
    let exe = b"MZ\x90\x00 an exe of sorts".repeat(200);
    let zip = zip_of(&[("LibreHardwareMonitor.exe", &exe, true), ("LibreHardwareMonitorLib.dll", b"lib", false), ("de/", b"", false), ("de/LibreHardwareMonitor.resources.dll", b"de", true), ("说明.txt", "中文".as_bytes(), true)]);
    let dir = scratch("flat");
    assert_eq!(zip::extract(&zip, &dir), Ok(4));
    assert_eq!(std::fs::read(dir.join("LibreHardwareMonitor.exe")).unwrap(), exe);
    assert_eq!(std::fs::read(dir.join("de").join("LibreHardwareMonitor.resources.dll")).unwrap(), b"de");
    assert_eq!(std::fs::read_to_string(dir.join("说明.txt")).unwrap(), "中文");
    // In one folder: its files land in the folder itself.
    let nested = zip_of(&[("LibreHardwareMonitor/", b"", false), ("LibreHardwareMonitor/LibreHardwareMonitor.exe", b"MZ", true), ("LibreHardwareMonitor/x/y.dll", b"y", false)]);
    let dir2 = scratch("nested");
    assert_eq!(zip::extract(&nested, &dir2), Ok(2));
    assert!(dir2.join("LibreHardwareMonitor.exe").is_file() && dir2.join("x").join("y.dll").is_file());
    // A name out of the folder: nothing written.
    for bad in ["../evil.exe", "/abs.exe", "C:/Windows/evil.exe", "a/../../b", "x\\..\\..\\y", "LibreHardwareMonitor.exe:stream", "NUL.txt", "con", "a/b./c", "a /b", "COM1"] {
        assert_eq!(zip::safe(bad), None, "{bad}");
        let dir3 = scratch("bad");
        assert!(zip::extract(&zip_of(&[("ok.txt", b"ok", false), (bad, b"x", false)]), &dir3).is_err(), "{bad}");
        assert!(!dir3.join("ok.txt").exists(), "{bad}");
    }
    assert_eq!(zip::safe("de/a.dll"), Some(vec!["de".to_string(), "a.dll".to_string()]));
    assert_eq!(zip::safe("COM10.txt").map(|p| p.len()), Some(1));
    // Damaged: a byte changed (its CRC), cut short, not a zip.
    // (the exe's deflated bytes begin after its 30-byte header and its name)
    let mut bad = zip.clone();
    bad[30 + "LibreHardwareMonitor.exe".len() + 4] ^= 0xFF;
    assert!(zip::extract(&bad, &scratch("crc")).is_err());
    assert!(zip::entries(&zip[..zip.len() - 30]).is_err());
    assert!(zip::entries(b"PK not really").is_err());
    for d in [dir, dir2] {
        let _ = std::fs::remove_dir_all(d);
    }
}

// Zips made by other hands: Windows' own tar.exe (bsdtar: its folder
// in it, entries stored), PowerShell 7's Compress-Archive (.NET's
// ZipArchive: the files alone, deflated, a folder's name with a slash).
#[test]
fn zips_made_by_windows_tools_unpack() {
    let exe = "MZ not a real exe ".repeat(300);
    for (file, files) in [("bsdtar.zip", 3), ("compress-archive.zip", 3)] {
        let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/fixtures/lhm").join(file)).unwrap();
        let dir = scratch(file);
        assert_eq!(zip::extract(&bytes, &dir), Ok(files), "{file}");
        assert_eq!(std::fs::read_to_string(dir.join("LibreHardwareMonitor.exe")).unwrap(), exe, "{file}");
        assert_eq!(std::fs::read_to_string(dir.join("de").join("x.resources.dll")).unwrap(), "de", "{file}");
        assert!(dir.join("LibreHardwareMonitor.exe.config").is_file(), "{file}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn its_task_is_lhms_own() {
    let xml = task_xml("S-1-5-21-1-2-3-1001", r"D:\Programme & co\张三\LibreHardwareMonitor\LibreHardwareMonitor.exe", r"D:\Programme & co\张三\LibreHardwareMonitor");
    for part in ["<RunLevel>HighestAvailable</RunLevel>", "<LogonType>InteractiveToken</LogonType>", "<UserId>S-1-5-21-1-2-3-1001</UserId>", "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>", "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>", "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>", "<StartWhenAvailable>true</StartWhenAvailable>", "Starts LibreHardwareMonitor on Windows startup."] {
        assert!(xml.contains(part), "{part}");
    }
    // Its exe unquoted, as LHM compares it with its own path.
    let seen = crate::logon::seen(&xml);
    assert_eq!(seen.program, r"D:\Programme & co\张三\LibreHardwareMonitor\LibreHardwareMonitor.exe");
    assert!(xml.contains(r"<Command>D:\Programme &amp; co\"));
}

fn install(web: config::WebServer) -> Install {
    Install { exe: PathBuf::from(r"C:\t\LibreHardwareMonitor\LibreHardwareMonitor.exe"), from: "hers", hers: true, config: true, web }
}

#[test]
fn what_is_offered_follows_what_is_found() {
    let none = Seen::default();
    assert_eq!(step("missing", false, &none, 8085), "get");
    assert_eq!(step("unread", true, &none, 8085), "busy");
    for s in ["found", "auth", "strange"] {
        assert_eq!(step(s, false, &none, 8085), "answering");
    }
    let on = config::WebServer { on: Some(true), port: Some(8085), ip: Some("+".into()) };
    let off = config::WebServer { on: Some(false), ..on.clone() };
    let stopped = |web| Seen { install: Some(install(web)), ..Seen::default() };
    assert_eq!(step("missing", false, &stopped(on.clone()), 8085), "start");
    assert_eq!(step("missing", false, &stopped(on.clone()), 9000), "turnOn");
    assert_eq!(step("missing", false, &stopped(off.clone()), 8085), "turnOn");
    assert_eq!(step("missing", false, &stopped(config::WebServer::default()), 8085), "turnOn");
    let running = |web| Seen { install: Some(install(web)), running: true, ..Seen::default() };
    assert_eq!(step("missing", false, &running(off), 8085), "steps");
    assert_eq!(step("missing", false, &running(on.clone()), 9000), "otherPort");
    assert_eq!(step("missing", false, &running(on), 8085), "steps");
    // Running where its path cannot be read: the steps.
    assert_eq!(step("missing", false, &Seen { running: true, ..Seen::default() }, 8085), "steps");
    // Its task runs this one, whatever the case of its letters.
    let mut seen = stopped(config::WebServer::default());
    seen.task = Some(PathBuf::from(r"c:\T\librehardwaremonitor\LibreHardwareMonitor.exe"));
    assert!(seen.starts_at_logon());
    seen.task = Some(PathBuf::from(r"D:\other\LibreHardwareMonitor.exe"));
    assert!(!seen.starts_at_logon());
}

#[test]
fn the_install_is_the_one_running_first() {
    let program_files = PathBuf::from(r"C:\Program Files\LibreHardwareMonitor\LibreHardwareMonitor.exe");
    let run = PathBuf::from(r"D:\LHM\LibreHardwareMonitor.exe");
    assert_eq!(pick(Some(run.clone()), None, Some(program_files.clone()), vec![]), Some((run.clone(), "running")));
    assert_eq!(pick(None, None, Some(program_files.clone()), vec![("winget", run.clone())]), Some((program_files.clone(), "programFiles")));
    assert_eq!(pick(None, None, None, vec![("winget", run.clone())]), Some((run, "winget")));
    // A task whose exe is gone is passed over.
    assert_eq!(pick(None, Some(PathBuf::from(r"Z:\gone\LibreHardwareMonitor.exe")), None, vec![]), None);
    assert_eq!(pick(None, None, None, vec![]), None);
}
// Her step's command line, as she writes it and as her exe takes it
// back (split as Windows splits it: quotes round a path with spaces).
#[test]
fn the_step_as_administrator_is_said_and_read_back() {
    let split = |line: &str| -> Vec<String> {
        let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), false);
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !word.is_empty() {
                        out.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        out.extend((!word.is_empty()).then_some(word));
        out
    };
    let sha = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001".to_string();
    let asks = [
        AdminAsk::Install { zip: PathBuf::from(r"C:\Users\张 三\AppData\Roaming\Wakuwaku\tools\LibreHardwareMonitor.zip.part"), sha256: sha.clone(), port: 8085, user: "S-1-5-21-1-2-3-1001".into(), startup: true },
        AdminAsk::Install { zip: PathBuf::from(r"C:\d\x.zip.part"), sha256: sha.clone(), port: 9000, user: "S-1-5-21-9-1001".into(), startup: false },
        AdminAsk::Config { port: 8086 },
        AdminAsk::Startup { user: "S-1-5-21-1-2-3-1001".into() },
        AdminAsk::NoStartup,
        AdminAsk::Remove,
    ];
    for ask in asks {
        let line = admin_args(&ask).unwrap();
        let words = split(&line);
        assert_eq!(words[0], ADMIN_FLAG);
        assert_eq!(admin_ask(&words[1..]), Ok(ask.clone()), "{line}");
    }
    let words = |s: &str| split(s);
    for bad in ["install --zip x --sha256 abc --port 8085 --user S-1-5-21-1", "install --zip x --sha256 SHA --port 0 --user S-1-5-21-1", "install --sha256 SHA --port 8085 --user S-1-5-21-1", "startup --user root", "config --port 70000", "uninstall", ""] {
        let bad = bad.replace("SHA", &sha);
        assert!(admin_ask(&words(&bad)).is_err(), "{bad}");
    }
    // A path Windows' command line could not hold: not asked.
    assert_eq!(admin_args(&AdminAsk::Install { zip: PathBuf::from("C:\\a\"b"), sha256: sha.clone(), port: 1, user: "S-1-5-1".into(), startup: false }), None);
    for f in AdminFail::ALL {
        assert_eq!(AdminFail::of(f as u32), Some(f));
    }
    assert_eq!((AdminFail::of(0), AdminFail::of(1)), (None, None));
    assert_eq!((AdminFail::NotOurs.code(), AdminFail::Digest as i32), ("notOurs", 12));
}

// The folder's DACL: only administrators change it; Users read and run.
#[test]
fn hers_is_a_folder_only_administrators_change() {
    let (protected, aces) = granted(DACL_SDDL).unwrap();
    assert!(protected);
    assert_eq!(aces, [(0x1F01FF, "SY".to_string()), (0x1F01FF, "BA".to_string()), (0x1200A9, "BU".to_string())]);
    assert!(admin_only(&format!("{OWNER_SDDL}{DACL_SDDL}")));
    // As Windows may write it back: the letters for read and run.
    assert!(admin_only("O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)"));
    // Program Files' own (inherited, its creator owner and TrustedInstaller
    // in it), a user's folder, Users changing it, nobody's: not that.
    assert!(!admin_only("D:AI(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;0x1200a9;;;BU)"));
    assert!(!admin_only("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-5-21-1-2-3-1001)"));
    assert!(!admin_only("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1301bf;;;BU)"));
    assert!(!admin_only("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;AU)(A;;GA;;;WD)"));
    assert!(!admin_only("D:P"));
    assert!(!admin_only("O:BA"));
    assert_eq!(granted("D:PAI(A;OICI;XX;;;SY)"), None);
}

// Placed: checked by its SHA-256, unpacked, its config and the marker;
// again over hers (its config's changes kept); never over someone's.
#[test]
fn hers_is_placed_only_where_it_is_hers() {
    let zip = zip_of(&[("LibreHardwareMonitor.exe", b"MZ", true), ("LibreHardwareMonitorLib.dll", b"lib", false)]);
    let sha: String = Sha256::digest(&zip).iter().map(|b| format!("{b:02x}")).collect();
    let make = |d: &Path| std::fs::create_dir_all(d).map_err(|_| AdminFail::Folder);
    let root = scratch("place");
    let dir = root.join("LibreHardwareMonitor");
    let exe = place(&dir, &zip, &sha, 8085, make).unwrap();
    assert_eq!(exe, dir.join("LibreHardwareMonitor.exe"));
    assert_eq!(hers_in(&dir), Some(exe.clone()));
    let config = || config::web_server(&config::read(&std::fs::read_to_string(exe.with_extension("config")).unwrap()).unwrap());
    assert_eq!(config(), config::WebServer { on: Some(true), port: Some(8085), ip: Some("127.0.0.1".into()) });
    // LHM wrote its own back (another port, a key of its own): kept, on at hers.
    std::fs::write(exe.with_extension("config"), config::write(&[("listenerPort".into(), "9001".into()), ("theme".into(), "dark".into())])).unwrap();
    place(&dir, &zip, &sha, 8086, make).unwrap();
    assert_eq!(config().port, Some(8086));
    assert!(std::fs::read_to_string(exe.with_extension("config")).unwrap().contains("\"theme\" value=\"dark\""));
    // Another file than the one checked: nothing touched.
    assert_eq!(place(&dir, &zip, &"0".repeat(64), 8085, make), Err(AdminFail::Digest));
    assert!(exe.is_file());
    // Someone's own LHM there (no marker): left alone.
    let theirs = root.join("Theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("LibreHardwareMonitor.exe"), b"theirs").unwrap();
    assert_eq!(place(&theirs, &zip, &sha, 8085, make), Err(AdminFail::NotOurs));
    assert_eq!(std::fs::read(theirs.join("LibreHardwareMonitor.exe")).unwrap(), b"theirs");
    assert_eq!(hers_in(&theirs), None);
    // An empty folder is taken; a zip with no exe is not placed.
    let empty = root.join("Empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(place(&empty, &zip, &sha, 8085, make).is_ok());
    let no_exe = zip_of(&[("readme.txt", b"hi", false)]);
    let no_exe_sha: String = Sha256::digest(&no_exe).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(place(&root.join("NoExe"), &no_exe, &no_exe_sha, 8085, make), Err(AdminFail::Extract));
    let _ = std::fs::remove_dir_all(root);
}

// Program Files as the registry has it, and a folder made with her DACL
// read back as Windows keeps it: not hers to write unless elevated.
#[cfg(windows)]
#[test]
fn a_folder_made_with_her_dacl_is_closed_to_the_user() {
    let pf = imp::program_files().unwrap();
    if let Some(env) = std::env::var_os("ProgramFiles") {
        assert!(same_path(&pf, Path::new(&env)), "{pf:?} {env:?}");
    }
    assert_eq!(install_dir().unwrap(), pf.join("LibreHardwareMonitor"));
    let dir = scratch("dacl");
    // Its owner left as whoever makes it: O:BA takes an administrator.
    imp::make_dir(&dir, DACL_SDDL).unwrap();
    assert!(imp::make_dir(&dir, DACL_SDDL).is_err(), "not made over one there");
    let sddl = imp::sddl_of(&dir).unwrap();
    println!("{sddl}");
    assert!(admin_only(&sddl), "{sddl}");
    assert!(sddl.contains("OICI"), "{sddl}");
    let wrote = std::fs::write(dir.join("planted.dll"), b"x");
    assert_eq!(wrote.is_ok(), imp::is_elevated(), "{wrote:?}");
    let _ = std::fs::remove_file(dir.join("planted.dll"));
    std::fs::remove_dir(&dir).unwrap();
}

// This machine looked at as the settings look, read-only: its processes,
// LHM's task, the Run value, winget's and Scoop's folders, PawnIO, the
// .NET desktop runtimes; and ShellExecuteEx's struct as Windows sizes it.
#[cfg(windows)]
#[test]
fn this_machine_is_looked_at() {
    assert_eq!(imp::exec_info_size(), if cfg!(target_pointer_width = "64") { 112 } else { 60 });
    let running = imp::running();
    let task = crate::logon::xml(TASK);
    println!("running: {running:?}; task: {:?}; elsewhere: {:?}; PawnIO: {:?}; desktop runtimes: {:?}", task.as_ref().map(|t| t.as_ref().map(|x| crate::logon::seen(x).program)), imp::elsewhere(), imp::pawnio(), imp::desktop_runtimes());
    assert!(task.is_ok(), "{task:?}");
    assert!(imp::elsewhere().iter().all(|(_, p)| p.is_file()));
}

// Windows' question answered by a test (WAKUWAKU_TEST_ELEVATE): what
// would be run written down, its exit code (or a no) read back; no
// answer in time, failed.
#[test]
fn the_question_can_be_answered_by_a_test() {
    let dir = scratch("elevate");
    std::fs::create_dir_all(&dir).unwrap();
    let answer = |n: &'static str, said: &'static str| {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let ask = dir.join(format!("elevate-{n}.json"));
            for _ in 0..100 {
                if let Some(v) = std::fs::read_to_string(&ask).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
                    std::fs::write(dir.join(format!("elevate-{n}.done")), said).unwrap();
                    return v;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("not asked");
        })
    };
    let patience = Duration::from_secs(5);
    let t = answer("7-0", "0\r\n");
    assert_eq!(asked_by_test(&dir, "7-0", Path::new(r"C:\w\wakuwaku.exe"), &format!("{ADMIN_FLAG} noStartup"), &dir, Some(60_000), patience), Asked::Ran(Some(0)));
    let v = t.join().unwrap();
    assert_eq!((v["params"].as_str(), v["wait"].as_bool()), (Some("--wakuwaku-lhm noStartup"), Some(true)));
    assert!(v["file"].as_str().unwrap().ends_with("wakuwaku.exe"));
    let t = answer("7-1", "declined");
    assert_eq!(asked_by_test(&dir, "7-1", Path::new(r"C:\x\LibreHardwareMonitor.exe"), "", &dir, None, patience), Asked::Declined);
    assert_eq!(t.join().unwrap()["wait"], false);
    assert_eq!(asked_by_test(&dir, "7-2", Path::new("x.exe"), "", &dir, None, Duration::from_millis(200)), Asked::Failed("no answer".into()));
    let _ = std::fs::remove_dir_all(dir);
}
