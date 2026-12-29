// The settings, grown out of the island (src/pet/settings.ts): what they
// show (a snapshot, pushed again as things change) and what they change.
use std::sync::atomic::Ordering;
use std::sync::Arc;

use agent_core::event::Agent;
use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, WebviewWindow};

use crate::shared::{set_display, set_out};
#[cfg(feature = "mail")]
use crate::mail;
use crate::{data, fetch, fullscreen, i18n, island, logon, now_ms, pet, plugins, shared, Shared};
use crate::agents::connection;

const REPO: &str = "https://github.com/zhoupengjie/wakuwaku";
// How to write a plugin (the Plugins page's 开发文档, under a .zip it cannot take).
const PLUGIN_DOCS: &str = "https://github.com/zhoupengjie/wakuwaku/blob/main/docs/PLUGINS.md";

// Each agent's own page, by its id (src/pet/agents.ts), for the Agent page's
// other supported tools: the only pages it may open.
const AGENT_SITES: [(&str, &str); 8] = [
    ("claude", "https://claude.com/product/claude-code"),
    ("codex", "https://developers.openai.com/codex"),
    ("agy", "https://antigravity.google/"),
    ("opencode", "https://opencode.ai/"),
    ("omp", "https://github.com/can1357/oh-my-pi"),
    ("zcode", "https://zcode.z.ai/"),
    ("dsh", "https://github.com/deepseek-ai/deepseek-harness"),
    ("reasonix", "https://github.com/esengine/DeepSeek-Reasonix"),
];

// When an agent's last event came (ms), 0 never (connection::Activity).
fn seen_at(sh: &Shared, agent: Agent) -> u64 {
    sh.services.activity.last_seen(agent)
}

// An agent's block of the snapshot (agents.ts block): how ours stands
// (connection::status; DeepSeek Harness's as dsh_view tells it), the file
// it is written into and the same as read (~ for the home folder), whether
// a copy of that was kept, whether any event of it came since she started;
// and what is its alone.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentRow {
    hooks: String,
    file: String,
    file_shown: String,
    backup: bool,
    seen: bool,
    #[serde(flatten)]
    own: Own,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Own {
    // Claude Code's: through its plugin, settings.json's hooks, both or
    // neither (connection::connection); whether it is on this computer at
    // all (its folder: the welcome offers the ones that are); the commands
    // that put the plugin in.
    #[serde(rename_all = "camelCase")]
    Claude { connection: &'static str, here: bool, plugin_commands: [&'static str; 2] },
    // Codex's: whether it trusts ours as they are (null: not known), its
    // version, and whether it runs hooks in the background (0.148 on).
    Codex {
        trusted: Option<bool>,
        version: Option<String>,
        #[serde(rename = "async")]
        runs_async: bool,
    },
    // omp's: how many agent folders of its profiles besides the first ours
    // is in too.
    Omp { more: usize },
    // Reasonix's line: "0.x" (unsupported), "1.x", "2.x"; none where nothing
    // says.
    Reasonix { line: Option<String> },
    // DeepSeek Harness's: connection/dsh.rs dsh_view's (its way, why, how it
    // loads), the plugin's file as read (shown beside the patch file) and the
    // hook bridge's list, in her data folder (the other way's).
    Dsh(Map<String, Value>),
    Nothing {},
}

fn agent_row(sh: &Shared, agent: Agent) -> AgentRow {
    let mut hooks = None;
    let own = match agent {
        Agent::Claude => Own::Claude { connection: connection::connection(sh.port), here: connection::claude_here(), plugin_commands: connection::PLUGIN_COMMANDS },
        Agent::Codex => Own::Codex {
            trusted: connection::codex_trusted(),
            version: connection::codex_version().map(|(a, b, c)| format!("{a}.{b}.{c}")),
            runs_async: connection::codex_runs_async(),
        },
        Agent::Omp => Own::Omp { more: connection::omp_files().len().saturating_sub(1) },
        Agent::Reasonix => Own::Reasonix { line: connection::reasonix_line().map(|major| format!("{major}.x")) },
        Agent::Dsh => {
            let Value::Object(mut view) = connection::dsh_view(sh.port, &sh.config().dsh_via, seen_at(sh, agent)) else { unreachable!("dsh_view is an object") };
            hooks = view.remove("hooks").and_then(|h| h.as_str().map(String::from));
            view.insert("listShown".into(), json!(connection::shown_path(&connection::dsh_plugin_file())));
            view.insert("hooksShown".into(), json!(connection::shown_path(&connection::dsh_hooks_file())));
            Own::Dsh(view)
        }
        Agent::Agy | Agent::Opencode | Agent::Zcode => Own::Nothing {},
    };
    let file = connection::file(agent);
    AgentRow {
        hooks: hooks.unwrap_or_else(|| connection::status(agent, sh.port).to_string()),
        file: file.as_ref().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
        file_shown: file.as_ref().map(|f| connection::shown_path(f)).unwrap_or_default(),
        backup: file.as_ref().is_some_and(|f| connection::backup_of(f).exists()),
        seen: seen_at(sh, agent) > 0,
        own,
    }
}

// The displays for the Look page (settings-welcome.ts screenRow, #104): each one's
// key (what homeDisplay holds), its number as Windows numbers them
// (\\.\DISPLAY2: 2; its place in the list where the name has none), its
// size in physical px, whether it is Windows' main display, and whether her
// home is on it; in the order of their numbers.
fn displays_view(sh: &Shared) -> Value {
    let screens = sh.screens();
    let hers = island::display(sh);
    let mut list: Vec<(u32, Value)> = screens
        .areas
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let n = screens.name(a.mon).and_then(crate::screen::number).unwrap_or(i as u32 + 1);
            (n, json!({ "key": screens.key(a.mon), "n": n, "w": a.mon.2, "h": a.mon.3, "main": screens.primary.is_some_and(|p| p.mon == a.mon), "hers": hers == Some(a.mon) }))
        })
        .collect();
    list.sort_by_key(|(n, _)| *n);
    Value::Array(list.into_iter().map(|(_, d)| d).collect())
}

// Everything the settings show.
pub fn snapshot(sh: &Shared) -> Value {
    // The packs installed (packs.rs): a pet that is one says where it came from.
    let packs = crate::packs::list(&sh.dir);
    let pets: Vec<Value> = data::pets(&sh.dir)
        .iter()
        // mine: in her own pets' folder (downloaded, or a pack), so the Look page can delete it.
        .map(|p| json!({ "id": p.id, "name": p.name, "author": p.author, "url": p.url(), "version": p.version, "codex": p.from_codex, "pack": crate::packs::of_pet(&packs, p), "mine": p.sheet.starts_with(sh.dir.join("pets")) }))
        .collect();
    let paper = crate::paper::now();
    let waku_runtime::Snapshot { now, sessions, .. } = sh.services.runtime.sessions.snapshot(now_ms());
    let (win_light, win_accent) = crate::wallpaper::look();
    // Whether any is connected, as the island tells it (connection/mod.rs).
    if connection::note_connected(connection::any_connected(sh.port)) {
        sh.redraw();
    }
    // The monitor's source in effect: the one chosen, else LHM while it answers.
    let lhm = crate::lhm::view();
    let lhm_status = lhm["status"].as_str().unwrap_or("").to_string();
    let monitor_source = crate::hw::Source::of(&sh.config().monitor, &sh.config().monitor_source, lhm_status == "found");
    let lhm_shown = monitor_source == crate::hw::Source::Lhm && sh.settings_open();
    let snapshot = json!({
        "settings": Value::Object(sh.config().map().clone()),
        "lang": sh.lang(),
        "pets": pets,
        "now": now,
        "sessions": sessions,
        "asks": sh.services.runtime.prompts.agent_views(),
        "isVisible": sh.is_visible(),
        "hidden": sh.hidden.load(Ordering::SeqCst),
        "shortcutsFailed": crate::shortcuts::failed(),
        // Each agent's block (agent_row), by its id.
        "agents": connection::ALL.into_iter().map(|agent| (connection::id(agent).to_string(), json!(agent_row(sh, agent)))).collect::<Map<String, Value>>(),
        // The agents' versions where a file of theirs says (connection/versions.rs
        // versions; Codex's is its block's): the Agent page shows them.
        "agentVersions": connection::versions(),
        // The displays, for the Look page's 屏幕 row and 显示在 (#104):
        // her taskbar on all of them is offered only with more than one.
        "displays": displays_view(sh),
        "loginAtStart": logon::is_open_at_login(),
        // Windows' own mode and accent colour (settings_win_look sets them).
        "winLook": { "light": win_light, "accent": crate::theme::current_accent().or(win_accent.map(|a| a.base)) },
        // The desktop's picture as it is (paper.rs).
        "winPaper": paper.clone(),
        // The pets and wallpapers installed as packs, each in use or not
        // (her pet; Windows' slideshow on its folder).
        "packs": crate::packs::view(sh, &packs, &paper),
        "version": sh.app.package_info().version.to_string(),
        // Her updates: this version, the latest, an update under way (updates.rs).
        "update": crate::updates::view(sh),
        // Her crash reports: as set, those waiting, the last sent (crash.rs).
        "crash": crate::crash::view(sh),
        "fullscreenAvailable": fullscreen::AVAILABLE,
        // Whether Windows' acrylic can go under the open island (backplate.rs).
        "plate": crate::backplate::available(),
        "widgets": sh.widgets_view(),
        // The monitor's hardware sensors: LibreHardwareMonitor found or
        // not, and its sensors (lhm.rs); the built-in ones (hw.rs); which
        // of them it shows: the one chosen, else LHM while it answers.
        "lhm": lhm,
        "hw": crate::hw::view(),
        "monitorSource": monitor_source.name(),
        // The CPU temperature/power helper's state (sensors.rs, #18 part B):
        // off / pawnioMissing / settingUp / running / notAnswering / needsUpdate.
        "cpuSensors": crate::sensors::view(&sh.dir),
        // LibreHardwareMonitor got, set up, started (lhm_setup.rs): what is
        // offered, what was found, a download under way; looked at again
        // while the settings show it.
        "lhmSetup": crate::lhm_setup::view(sh, &lhm_status, lhm_shown),
        // The plugins she runs, and where waku is for the terminal.
        "plugins": plugins::view(sh),
        // The third-party ones installed (addons/ view), and the folders
        // there whose manifest will not do, each with why.
        "addons": crate::addons::view(sh),
        "addonsBroken": crate::addons::broken_view(),
        // The market's plugins here with a newer version waiting for the
        // person (market.rs: asking for more, or all with auto-update off),
        // each with what it newly asks for.
        "marketUpdates": crate::market::updates_view(sh),
        // Windows' proxy as the web takes it (the General page's Network proxy).
        "netSystemProxy": crate::proxy::web_system_view(),
        "port": sh.port,
    });
    #[cfg(feature = "mail")]
    let snapshot = mail::with_snapshot(sh, snapshot);
    snapshot
}

pub use waku_app::preferences::{is_desk_layout, is_on_taskbar};
#[cfg(test)]
pub use waku_app::preferences::{is_board_sets, is_capsule};

// A patch from the settings: checked, with the size, the display and her
// being out through the windows, so she keeps her spot.
pub fn apply_patch(sh: &Arc<Shared>, patch: &Value) -> Value {
    let checked = waku_app::preferences::prepare(&sh.dir, &sh.config(), patch, crate::lhm::keep_password);
    if let Some(scale) = checked.scale {
        pet::resize(sh, scale);
    }
    if let Some(display) = checked.display {
        set_display(sh, &display);
    }
    if let Some(out) = checked.out {
        set_out(sh, out);
    }
    if checked.dismiss && sh.services.runtime.prompts.dismiss_all() > 0 {
        sh.push_asks();
    }
    if !checked.rest.is_empty() {
        sh.change(Value::Object(checked.rest));
    }
    // The web another way: taken at the next request.
    if checked.net_way {
        crate::proxy::set_web(&sh.config().net_proxy);
    }
    // Her home on another display (#104): everything of hers there now.
    if checked.home_display {
        island::home_display_changed(sh);
    }
    // The island at another side of the top of the screen, or along the
    // bottom of it instead (islandEdge, #105), or its capsule into Windows'
    // taskbar or out of it (islandEmbed): its window there now.
    if checked.island_pos && !checked.home_display {
        island::side_changed(sh);
    }
    // Crash reports turned on: those waiting sent now.
    if checked.crash_auto {
        crate::crash::send_now(sh);
    }
    if checked.sync_plugins && plugins::sync(sh.as_ref()) {
        sh.redraw();
    }
    // Mail kept offline for more or less: each account's sync at it now,
    // once the setting is there to be read.
    #[cfg(feature = "mail")]
    if checked.offline {
        mail::kick_all(sh.as_ref());
    }
    // Mail through another way: the accounts that follow the page's, connected again.
    #[cfg(feature = "mail")]
    if checked.mail_way && mail::sync(sh) {
        sh.redraw();
    }
    snapshot(sh)
}

#[tauri::command]
pub async fn settings_get(app: AppHandle) -> Value {
    snapshot(&shared(&app))
}

#[tauri::command]
pub async fn settings_set(app: AppHandle, patch: Value) -> Value {
    apply_patch(&shared(&app), &patch)
}

// Open them from anywhere (the tray, her double-click): on a page, or where they were.
#[tauri::command]
pub async fn settings_open(app: AppHandle, tab: Option<String>) {
    island::open_settings(&shared(&app), tab.as_deref());
}

// The page closed them: the keyboard goes back, and a risen island goes.
#[tauri::command]
pub async fn settings_closed(app: AppHandle, window: WebviewWindow) {
    let sh = shared(&app);
    island::settings_closed(&sh);
    sh.set_keyboard(&window, false);
}

#[tauri::command]
pub async fn settings_show_pet(app: AppHandle, on: bool) -> Value {
    let sh = shared(&app);
    sh.set_hidden(!on);
    snapshot(&sh)
}

// Windows' own light or dark mode, or its accent colour ("#rrggbb"), set
// as Settings → Personalization → Colors sets them (theme.rs).
#[tauri::command]
pub async fn settings_win_look(app: AppHandle, light: Option<bool>, accent: Option<String>) -> Value {
    let sh = shared(&app);
    if let Some(light) = light {
        let ok = crate::theme::set_mode(light);
        sh.log(&format!("settings: Windows' mode set {}: {ok}", if light { "light" } else { "dark" }));
    }
    if let Some(rgb) = accent.as_deref().and_then(crate::theme::parse) {
        let picked = accent.unwrap_or_default();
        let (later_sh, later_picked) = (sh.clone(), picked.clone());
        let came = crate::theme::set_accent(rgb, move |note| later_sh.log(&format!("settings: Windows' accent {later_picked}: {note}")));
        sh.log(&format!("settings: Windows' accent set {picked}: {came}"));
    }
    snapshot(&sh)
}

// The desktop's picture (paper.rs): a picture or a folder picked in Windows'
// file dialog ("picture", "folder"), a wallpaper pack's folder by its id as
// that folder picked ("pack": the Look page's 用这一包, packs.rs folder_of),
// how it is laid ("position"), the folder's turns ("every", "shuffle"), the
// next or the one before ("next", "previous"); a change of these undone
// ("undo").
#[tauri::command]
pub async fn settings_wallpaper(app: AppHandle, what: String, value: Option<String>) -> Value {
    let sh = shared(&app);
    let owner = crate::island::hwnd(&sh);
    let lang = sh.lang();
    let t = move |key: &str| crate::i18n::t(lang, key);
    let what_done = what.clone();
    let dir = sh.dir.clone();
    // What changes the picture is kept to be undone ("undo"), once picked.
    let changed = |done: bool| {
        crate::paper::remember();
        done
    };
    let done = tauri::async_runtime::spawn_blocking(move || match what.as_str() {
        "picture" => crate::paper::pick(false, &t("wallpaper.pickPicture"), &t("wallpaper.pictures"), owner).map(|p| (changed(true) && crate::paper::set_picture(&p), p)),
        "folder" => crate::paper::pick(true, &t("wallpaper.pickFolder"), "", owner).map(|p| (changed(true) && crate::paper::set_folder(&p), p)),
        "pack" => value.as_deref().and_then(|id| crate::packs::folder_of(&dir, crate::addons::Kind::Wallpaper, id)).map(|f| f.to_string_lossy().into_owned()).map(|p| (changed(true) && crate::paper::set_folder(&p), p)),
        "position" => value.map(|v| (changed(true) && crate::paper::set_position(&v), v)),
        "every" => value.map(|v| (crate::paper::set_turns(v.parse().ok(), None), v)),
        "shuffle" => value.map(|v| (crate::paper::set_turns(None, Some(v == "true")), v)),
        "next" => Some((changed(true) && crate::paper::next(), String::new())),
        "previous" => Some((changed(true) && crate::paper::previous(), String::new())),
        "undo" => Some((crate::paper::undo(), String::new())),
        _ => None,
    })
    .await
    .ok()
    .flatten();
    for line in crate::paper::notes() {
        sh.log(&format!("settings: wallpaper: {line}"));
    }
    if let Some((ok, value)) = done {
        sh.log(&format!("settings: wallpaper {what_done} {value}: {ok}"));
        // The taskbar's Mica follows the new picture: Windows says nothing
        // of a change made through IDesktopWallpaper, and the taskbar would
        // look on its own only every half minute. Looked at until the
        // picture is in place (a large one takes Windows a second or more).
        if ok {
            crate::taskbar::paper_set();
        }
    }
    snapshot(&sh)
}

#[tauri::command]
pub async fn settings_login(app: AppHandle, on: bool) -> Value {
    let sh = shared(&app);
    if let Err(err) = logon::set_open_at_login(on) {
        sh.log(&format!("start at login: {err}"));
    }
    snapshot(&sh)
}

// One agent's files written (connection::write), off the async runtime's
// threads (pnpm may take a while for DeepSeek Harness's bridge), and the
// page's answer: the snapshot after it, or why not (kind, error; for a path
// agy can't run, the folder she is in) and the snapshot as it is. The
// write's lines for her log go there, and its failure too.
async fn agent_write(sh: Arc<Shared>, agent: Agent, action: String, dsh_way: &'static str) -> Value {
    let port = sh.port;
    let waiting = i18n::t(sh.lang(), "codex.waiting");
    let (done, log) = tauri::async_runtime::spawn_blocking(move || {
        let mut log = Vec::new();
        let done = connection::write(agent, &action, &mut connection::Writing { port, waiting: &waiting, dsh_way, log: &mut log });
        (done, log)
    })
    .await
    .unwrap_or_else(|e| (Err(e.to_string()), Vec::new()));
    for line in log {
        sh.log(&line);
    }
    match done {
        Ok(()) => json!({ "ok": true, "snapshot": snapshot(&sh) }),
        Err(error) => {
            sh.log(&format!("{}: {error}", agent.tag().unwrap_or("claude")));
            let kind = connection::error_kind(&error);
            let mut got = json!({ "ok": false, "kind": kind, "error": error, "snapshot": snapshot(&sh) });
            if kind == "path" {
                got["folder"] = json!(std::env::current_exe().ok().and_then(|exe| exe.parent().map(|p| p.to_string_lossy().into_owned())).unwrap_or_default());
            }
            got
        }
    }
}

// One agent's files, by its id (agents.ts): install, remove; Claude Code's
// install-http too (no command to start her). DeepSeek Harness's go the
// way chosen (dshVia: her plugin, its folder in DSH's home and its row in
// the home-level patch file; or DSH's own hook bridge, its packages in
// DSH's profiles, its row and her hook list). "install:npmmirror": the
// bridge's packages from npmmirror, the person having picked it after the
// registry pnpm names could not be reached. "via:plugin", "via:bridge"
// (and ":npmmirror"): the way switched, the chosen one put in, then the
// other taken away (connection/dsh.rs write_dsh_hooks), the setting kept
// only once that went well. One command for them all (another costs the
// exe some 9 KB of glue).
#[tauri::command]
pub async fn settings_agent(app: AppHandle, agent: String, action: String) -> Value {
    let sh = shared(&app);
    let Some(agent) = connection::by_id(&agent) else {
        return json!({ "ok": false, "kind": "other", "error": format!("unknown agent {agent}"), "snapshot": snapshot(&sh) });
    };
    if agent != Agent::Dsh {
        return agent_write(sh, agent, action, "").await;
    }
    let Some(via) = action.strip_prefix("via:") else {
        let way = dsh_way(&sh);
        return agent_write(sh, agent, action, way).await;
    };
    let (way, mirror) = via.split_once(':').map_or((via, ""), |(w, r)| (w, r));
    let way: &'static str = match way {
        "bridge" => "bridge",
        "plugin" => "plugin",
        _ => return json!({ "ok": false, "kind": "other", "error": format!("unknown way {via}"), "snapshot": snapshot(&sh) }),
    };
    let action = if mirror == "npmmirror" { "install:npmmirror" } else { "install" };
    let got = agent_write(sh.clone(), agent, action.to_string(), way).await;
    if got["ok"] == json!(true) {
        sh.log(&format!("dsh: followed through {}", if way == "bridge" { "DSH's hook bridge" } else { "her plugin" }));
        sh.change(json!({ "dshVia": way }));
        return json!({ "ok": true, "snapshot": snapshot(&sh) });
    }
    got
}

// The way DSH is followed, as chosen or as the rows have it (connection/dsh.rs dsh_way).
fn dsh_way(sh: &Shared) -> &'static str {
    connection::dsh_rows_status(sh.port, &sh.config().dsh_via).0
}

// The CPU temperature/power helper (sensors.rs, #18 part B). She is not
// elevated, so each action launches her own exe elevated (one UAC) and
// returns at once; the switch's state follows as the helper starts (or does
// not) answering. "install": set up the task (PawnIO must be present);
// "installPawnIO": download and install PawnIO first; "remove": take the
// task away (one more UAC) and leave PawnIO installed.
#[tauri::command]
pub async fn settings_cpu_sensors(app: AppHandle, action: String) -> Value {
    let sh = shared(&app);
    let exe = data::exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let sid = crate::logon::user_sid().unwrap_or_default();
    let data_dir = sh.dir.to_string_lossy().into_owned();
    let started = if action == "remove" {
        let params = format!("{} {} \"{}\"", crate::sensors::REMOVE_FLAG, sid, data_dir);
        crate::tasks::launch_as_admin_with(&exe, &params) > 32
    } else {
        let with_pawnio = if action == "installPawnIO" { " pawnio" } else { "" };
        let params = format!("{} {} {} \"{}\"{}", crate::sensors::SETUP_FLAG, sh.port, sid, data_dir, with_pawnio);
        let ok = crate::tasks::launch_as_admin_with(&exe, &params) > 32;
        if ok {
            crate::sensors::note_setting_up();
        }
        ok
    };
    // The person turned the UAC prompt down (ShellExecute gave at most 32).
    if started {
        json!({ "ok": true, "snapshot": snapshot(&sh) })
    } else {
        json!({ "ok": false, "kind": "cancelled", "snapshot": snapshot(&sh) })
    }
}

// Download a pet from codex-pets.net: the first one, or one replacing a
// missing sprite, becomes her.
#[tauri::command]
pub async fn settings_fetch(app: AppHandle, reference: String) -> Value {
    let sh = shared(&app);
    let dir = sh.dir.join("pets");
    let got = tauri::async_runtime::spawn_blocking(move || fetch::download_pet(&reference, &dir)).await;
    let lang = sh.lang();
    match got {
        Ok(Ok(pet)) => {
            let current = sh.config().pet.clone();
            let found = data::pets(&sh.dir);
            let has_current = found.iter().any(|p| Some(p.id.as_str()) == current.as_str());
            if !has_current || found.len() == 1 {
                sh.change(json!({ "pet": pet["id"] }));
            } else {
                sh.redraw();
            }
            let warning = pet["warning"]
                .as_object()
                .map(|w| fetch::describe(lang, &fetch::PetError { code: if w["code"] == "atlas" { "atlas" } else { "unknown" }, vars: w["vars"].clone() }));
            json!({ "ok": true, "pet": pet, "warning": warning, "snapshot": snapshot(&sh) })
        }
        Ok(Err(e)) => json!({ "ok": false, "error": fetch::describe(lang, &e), "snapshot": snapshot(&sh) }),
        Err(e) => json!({ "ok": false, "error": e.to_string(), "snapshot": snapshot(&sh) }),
    }
}

#[tauri::command]
pub async fn settings_gallery(app: AppHandle, page: Option<u64>, sort: Option<String>, query: Option<String>) -> Value {
    let sh = shared(&app);
    let sort = sort.unwrap_or_default();
    let query = query.unwrap_or_default();
    let got = tauri::async_runtime::spawn_blocking(move || fetch::gallery(page.unwrap_or(1), &sort, &query)).await;
    match got {
        Ok(Ok(page)) => json!({ "ok": true, "items": page["items"], "page": page["page"], "totalPages": page["totalPages"], "total": page["total"] }),
        Ok(Err(e)) => json!({ "ok": false, "error": fetch::describe(sh.lang(), &e) }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

// Her updates, from the General page: look now, the latest release's page,
// install it (updates.rs). The snapshot as it is then (a look or an
// install goes on on its own thread, pushed as it goes).
#[tauri::command]
pub async fn settings_update(app: AppHandle, what: String) -> Value {
    let sh = shared(&app);
    match what.as_str() {
        "check" => {
            let sh = sh.clone();
            std::thread::spawn(move || crate::updates::check_now(&sh));
            // Its "looking" shown at once.
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        "page" => crate::updates::open_page(sh.as_ref()),
        "update" => crate::updates::update_now(&sh),
        _ => {}
    }
    snapshot(&sh)
}

// LibreHardwareMonitor for the monitor, from its settings (lhm_setup.rs):
// get (download, set up, start), start (one found: its web server turned
// on, started), startup and noStartup (its own task, at logon), usePort
// (hers set to the one its config says), folder (opened), look, dismiss.
// The snapshot as it is then (a job goes on on its own thread, pushed as it
// goes).
#[tauri::command]
pub async fn settings_lhm(app: AppHandle, what: String) -> Value {
    let sh = shared(&app);
    crate::lhm_setup::act(sh.as_ref(), &what);
    snapshot(&sh)
}

// The Network proxy tried (the General page's Test): GitHub reached the way
// the page has it (a manual address typed and not yet kept too), else as set
// (proxy.rs test).
#[tauri::command]
pub async fn settings_net_test(proxy: Option<Value>) -> Value {
    let via = proxy.as_ref().and_then(crate::proxy::Via::of).unwrap_or_else(crate::proxy::web_setting);
    tauri::async_runtime::spawn_blocking(move || crate::proxy::test(&via)).await.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}

// Her crash reports, from the General page: the answer to her asking
// (yes: sent from now on; no: never), sent now, or the last one's issue
// opened (crash.rs). The snapshot as it is then.
#[tauri::command]
pub async fn settings_crash(app: AppHandle, what: String) -> Value {
    let sh = shared(&app);
    match what.as_str() {
        "yes" => crate::crash::answer(&sh, true),
        "no" => crate::crash::answer(&sh, false),
        "send" => crate::crash::send_now(&sh),
        "open" => {
            if let Some(url) = crate::crash::open_last(sh.as_ref()) {
                crate::agents::jump::open_url(&url);
            }
        }
        _ => {}
    }
    snapshot(&sh)
}

// Only these places, whatever the page asks: the project, codex-pets.net,
// where a mail provider makes app passwords (the Mail page's hint; for
// Gmail also 2-Step Verification, and Gmail on the web to confirm a
// sign-in Google held back), or how
// Antigravity's command line agy is installed (the Mail page, with
// Antigravity here but not agy). Google's own pages for the address being
// added (`account`), so a browser signed in to several Google accounts
// opens that one's.
#[tauri::command]
pub async fn settings_open_site(app: AppHandle, place: String, account: Option<String>) {
    let url = site_url(&place, account.as_deref());
    // By ShellExecute, not `cmd /c start`: run from the installed pet (no
    // console), cmd got handles that were none and never started ("the
    // handle is invalid").
    if !crate::agents::jump::open_url(&url) {
        shared(&app).log(&format!("open {url}: ShellExecute failed"));
    }
}

fn site_url(place: &str, account: Option<&str>) -> String {
    let url = match place {
        "repo" => REPO,
        "pluginDocs" => PLUGIN_DOCS,
        "agyCli" => "https://antigravity.google/docs/cli/install",
        "googleAppPasswords" => "https://myaccount.google.com/apppasswords",
        "google2sv" => "https://myaccount.google.com/signinoptions/two-step-verification",
        "gmailWeb" => "https://mail.google.com/",
        "appleAppPasswords" => "https://account.apple.com/account/manage",
        "yahooAppPasswords" => "https://login.yahoo.com/account/security",
        "lhm" => "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases",
        // Where to get an agent not on this computer (the Agent page, agents.ts site).
        other => match other.strip_prefix("agent:").and_then(|id| AGENT_SITES.iter().find(|(a, _)| *a == id)) {
            Some((_, url)) => *url,
            None => fetch::SITE,
        },
    };
    // Google's account pages take whose they are as authuser: only an
    // address as one is written goes in, its @ and + escaped.
    let google = url.starts_with("https://myaccount.google.com/") || url.starts_with("https://mail.google.com/");
    match account.map(str::trim) {
        Some(a) if google && is_address(a) => format!("{url}?authuser={}", a.replace('%', "%25").replace('+', "%2B").replace('@', "%40")),
        _ => url.to_string(),
    }
}

// One local part, one @, a dotted domain; nothing a URL would read otherwise.
fn is_address(a: &str) -> bool {
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c));
    matches!(a.split_once('@'), Some((local, domain)) if ok(local) && ok(domain) && domain.contains('.') && !domain.contains('@'))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // An agent's block as agents.ts reads it: what each has, and its own
    // beside that (Codex's async by that name, Claude Code's commands as
    // pluginCommands, DeepSeek Harness's view as it is); nothing more for
    // the others.
    #[test]
    fn an_agents_block_as_the_page_reads_it() {
        use super::{AgentRow, Own};
        let row = |own| json!(AgentRow { hooks: "ok".into(), file: "C:\\a".into(), file_shown: "~\\a".into(), backup: true, seen: false, own });
        let each = json!({ "hooks": "ok", "file": "C:\\a", "fileShown": "~\\a", "backup": true, "seen": false });
        let with = |own: serde_json::Value| {
            let mut all = each.clone();
            all.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
            all
        };
        assert_eq!(row(Own::Nothing {}), each);
        assert_eq!(row(Own::Codex { trusted: None, version: Some("0.150.0".into()), runs_async: true }), with(json!({ "trusted": null, "version": "0.150.0", "async": true })));
        assert_eq!(
            row(Own::Claude { connection: "plugin", here: true, plugin_commands: ["a", "b"] }),
            with(json!({ "connection": "plugin", "here": true, "pluginCommands": ["a", "b"] }))
        );
        assert_eq!(row(Own::Omp { more: 2 }), with(json!({ "more": 2 })));
        assert_eq!(row(Own::Reasonix { line: None }), with(json!({ "line": null })));
        let view = json!({ "way": "plugin", "load": { "state": "loaded" } });
        assert_eq!(row(Own::Dsh(view.as_object().unwrap().clone())), with(view));
    }

    #[test]
    fn google_pages_open_for_the_address() {
        use super::site_url;
        assert_eq!(site_url("googleAppPasswords", Some("me+pet@gmail.com")), "https://myaccount.google.com/apppasswords?authuser=me%2Bpet%40gmail.com");
        assert_eq!(site_url("google2sv", Some(" me@example.org ")), "https://myaccount.google.com/signinoptions/two-step-verification?authuser=me%40example.org");
        assert_eq!(site_url("gmailWeb", Some("me@gmail.com")), "https://mail.google.com/?authuser=me%40gmail.com");
        // Not an address, or not Google's page: as it is.
        assert_eq!(site_url("googleAppPasswords", Some("me@gmail.com&x=1")), "https://myaccount.google.com/apppasswords");
        assert_eq!(site_url("googleAppPasswords", Some("a@b@gmail.com")), "https://myaccount.google.com/apppasswords");
        assert_eq!(site_url("googleAppPasswords", None), "https://myaccount.google.com/apppasswords");
        assert_eq!(site_url("yahooAppPasswords", Some("me@yahoo.com")), "https://login.yahoo.com/account/security");
        assert_eq!(site_url("pluginDocs", None), super::PLUGIN_DOCS);
    }
}
