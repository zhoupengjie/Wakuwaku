//! The Tauri event loop, page setup and shutdown order.
use std::sync::Arc;

use serde_json::{json, Value};
use tauri::Manager;

use crate::agents::connection;
use crate::launch::Desktop;
#[cfg(feature = "mail")]
use crate::mail;
use crate::{addons, commands, crash, data, desk, embed, fetch, fullscreen, island, loops, main_wait, market, notify, packs, paper, pet, pins, proxy, server, shared, shortcuts, spawn_named, taskbar, tray, updates, Shared};

pub fn run(launch: Desktop) {
    // Tauri's async commands on two threads: its own runtime starts one for
    // each logical processor, nearly all of them idle all day (31 of 32,
    // #14). Kept for as long as she runs.
    let runtime = Box::leak(Box::new(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime")));
    tauri::async_runtime::set(runtime.handle().clone());

    commands::register(tauri::Builder::default())
        // Third-party plugins' files, for their sandboxed frames in the
        // island's page and their views in the cards (addons/ serve):
        // http://wakuplugin.localhost/<id>/… on Windows. Off the main
        // thread: a file read from the disk.
        .register_asynchronous_uri_scheme_protocol(addons::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(addons::serve(&app, &request)));
        })
        .on_menu_event(|app, event| tray::on_menu(&shared(app), event.id().as_ref()))
        .setup(move |app| setup(app, launch))
        .build(tauri::generate_context!())
        .expect("error while running wakuwaku")
        // Quitting: the bar's strip back to the other windows, and the
        // mail stopped (the plugins she runs end with her: plugins.rs).
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                let sh = shared(app);
                sh.log("quitting: the bar given back, the mail stopped");
                // Her island out of Explorer's taskbar before it goes with her.
                #[cfg(all(windows, feature = "hybrid"))]
                crate::hybrid::shutdown();
                embed::stop();
                island::release_bar(&sh);
                #[cfg(feature = "mail")]
                mail::stop_all(sh.as_ref());
                sh.log("quitting: done");
            }
        });
}

fn setup(app: &mut tauri::App, launch: Desktop) -> Result<(), Box<dyn std::error::Error>> {
    let Desktop { dir, port, listener, at_login, started_by, cleared } = launch;
    // The thread Tauri answers its getters on (main_wait.rs).
    main_wait::here();
    // On macOS she is an accessory, as a menu-bar app is: no Dock icon,
    // and the menu bar is never hers, even while her settings are open.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    let mut settings = data::load(&dir);
    // Her pet gone: the first one there is.
    let found = data::pets(&dir);
    let id = settings.get("pet").and_then(Value::as_str).unwrap_or("").to_string();
    if !found.is_empty() && !found.iter().any(|p| p.id == id) {
        settings.insert("pet".into(), json!(found[0].id));
    }
    for folder in data::pet_dirs(&dir) {
        // Codex's pets are only read, never made a folder for.
        if folder != data::codex_pets() {
            let _ = std::fs::create_dir_all(&folder);
        }
        let _ = app.asset_protocol_scope().allow_directory(&folder, true);
    }
    // The wallpaper packs' previews, for the settings (packs.rs);
    // what an install of a pack cut short left, cleared away.
    let _ = app.asset_protocol_scope().allow_directory(packs::root(&dir, addons::Kind::Wallpaper).join(".previews"), true);
    packs::start(&dir);
    // A wallpaper slideshow kept goes on turning without the settings
    // opened (a Mac's own thread; Windows' slideshow is the system's).
    paper::start();
    // A portable preview must not replace the installed app's notification icon.
    if !cfg!(all(windows, feature = "hybrid")) {
        notify::register(&dir);
    }

    let (services, hub_failed) = waku_app::Services::open(&dir, settings, &waku_platform::calendar::local_date());
    let sh = Shared::new(app.handle().clone(), dir, port, services);
    app.manage(sh.clone());
    // Her requests to the web the way the General page says (proxy.rs).
    proxy::set_web(&sh.config().net_proxy);
    sh.log(&format!("up on port {}, data in {}", sh.port, sh.dir.display()));
    // The third-party plugins here, before anything checks a setting naming one.
    addons::start(sh.as_ref());
    if let Some(e) = hub_failed {
        sh.log(&format!("agent-hub: its token not kept in her data folder ({e}): /v1 serves nobody this run"));
    }
    let cleared = cleared.as_ref().map(|note| format!("; the mark of her last quit taken away ({note})")).unwrap_or_default();
    sh.log(&format!("started by: {started_by}{cleared}"));
    sh.log(&format!("displays: {}", sh.screens().describe()));
    // How long after the logon, and start at login kept to where she is now.
    sh.keep_login(at_login);
    taskbar::recover(&sh);

    #[cfg(all(windows, feature = "hybrid"))]
    let native = crate::hybrid::requested(&sh);
    #[cfg(not(all(windows, feature = "hybrid")))]
    let native = false;
    if !native {
        pet::create(&sh)?;
    }
    // Windows' own taskbar's pinned programs, once: hers seeded from
    // them, those she kept before after them (pins.rs).
    if !sh.config().taskbar_pins_imported {
        let first = sh.clone();
        std::thread::spawn(move || pins::take_from_windows(&first));
    }
    // An app full screen as she starts, known before her home first
    // shows: the taskbar takes its strip only once it can show (one
    // taken with its window hidden keeps no room).
    // Said: her home then waits unseen, and the start looks like
    // none. The lock screen is one, as a session begins locked
    // (Windows signing in by itself to finish an update): started at
    // login, she came up behind it and took the taskbar the moment
    // it was unlocked, 170 s on, and the log said nothing of it (the
    // user's PC, 2026-10-13).
    let mut watch = fullscreen::Watch::default();
    if fullscreen::AVAILABLE && fullscreen::on(watch.covering(&[]), &sh.displays()) {
        sh.starts_full_screen();
        sh.log(&format!("an app full screen as she starts: {}; her home waits for it to go", fullscreen::front()));
    }
    #[cfg(all(windows, feature = "hybrid"))]
    if native {
        crate::hybrid::start(&sh)?;
    }
    island::apply_visibility(&sh);
    tray::create(&sh)?;
    server::serve(sh.clone(), listener);
    shortcuts::start(&sh);
    // The mail accounts that are on, watched from the start.
    #[cfg(feature = "mail")]
    mail::sync(&sh);
    // The desktop's widgets (desk/).
    if !native { desk::sync(&sh); }
    // Her updates looked for (a downloaded exe only).
    updates::start(&sh);
    // The plugin market's: what was read of it before, and its looks
    // for updates (none with none of its plugins installed).
    market::start(&sh);
    // Crashes since: their reports made, sent or asked about.
    crash::start(&sh);

    // Her threads that look every so often (loops.rs): the mouse's,
    // for both windows (click-through, her eyes, drags).
    if !native { loops::pointer(&sh); }
    // The widgets: today's from the start; the tokens' each minute
    // while they are on; a script's gone once it stops sending.
    sh.count_today(|_| {});
    if !native {
        loops::widgets(&sh);
        loops::monitor(&sh);
    }

    // Her island inside Windows' taskbar, looked after every second
    // while it is set to be there (embed.rs).
    if !native { embed::start(&sh); }
    // Another app full screen; then endings held, prompts out of
    // time, sessions gone quiet, the windows on screen.
    loops::fullscreen(&sh, watch);
    loops::ticker(&sh);

    first_run(&sh, found.is_empty(), !native);
    Ok(())
}

#[cfg(all(windows, feature = "hybrid"))]
pub(crate) fn resume_classic(sh: &Arc<Shared>, settings: Option<String>) {
    sh.log("native UI: resuming classic pages on this session");
    if let Err(e) = pet::create(sh) {
        sh.log(&format!("native UI: unable to restore pet: {e}"));
    }
    island::apply_visibility(sh);
    desk::sync(sh);
    loops::pointer(sh);
    loops::widgets(sh);
    loops::monitor(sh);
    embed::start(sh);
    if let Some(tab) = settings {
        island::open_settings(sh, (!tab.is_empty()).then_some(tab.as_str()));
    }
}

fn first_run(sh: &Arc<Shared>, no_pets: bool, welcome: bool) {
    // No pet at all yet: the default one (Claude小姐), from the exe
    // (fetch.rs seed_default_pet); written nowhere (the disk full,
    // the folder not to be written), downloaded; that failing too,
    // the settings, to pick one later.
    if no_pets {
        let first = sh.clone();
        std::thread::spawn(move || {
            let pets = first.dir.join("pets");
            let got = match fetch::seed_default_pet(&pets) {
                Ok(got) => Ok(got),
                Err(e) => {
                    first.log(&format!("default pet not written ({e}): downloading it"));
                    fetch::download_pet(fetch::DEFAULT_PET, &pets).map_err(|e| fetch::describe("en", &e))
                }
            };
            match got {
                Ok(got) => {
                    first.log(&format!("default pet in place: {}", got["id"]));
                    first.change(json!({ "pet": got["id"] }));
                }
                Err(e) => {
                    first.log(&format!("default pet: {e}"));
                    island::open_settings(&first, Some("pets"));
                }
            }
        });
    }
    // DeepSeek Harness's rows and files seen to as she starts
    // (connection/dsh.rs dsh_at_start: 0.3.2's broken bridge rows to her
    // plugin, the bridge's hook list for where she is now, her
    // plugin's files for this version); her own copy only.
    if sh.keeps_login() {
        let dsh = sh.clone();
        spawn_named("dsh at start", move || {
            for line in connection::dsh_at_start(dsh.port, &dsh.config().dsh_via) {
                dsh.log(&line);
            }
        });
    }
    // Never set up: the settings, where Claude Code or Codex gets
    // connected, once (welcomeOpened). Every start until one was
    // connected was too much for one who keeps her as a pet only,
    // with no way to stop it (the user, 2026-10-13); nor once "not
    // now" was said (connectHintOff, the welcome's or the island's).
    if welcome && !connection::look_connected(sh.port) && !sh.config().onboarded && !sh.config().welcome_opened && !sh.config().connect_hint_off {
        sh.change(json!({ "welcomeOpened": true }));
        island::open_settings(sh, Some("connect"));
    }
}
