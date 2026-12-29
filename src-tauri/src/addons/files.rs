// Assets compiled by her desktop build and the native navigation guard.
use super::*;

// The SDK, the waku object of main.js (docs/PLUGINS.md): src/addon/sdk.ts
// as scripts/build-pages.mjs writes it (build.rs runs it first).
pub(super) const SDK: &str = include_str!("../../../dist/addon/sdk.js");

// A plugin's file for its frame, by her scheme: /<id>/<path> from its own
// folder (the types a package may hold, inside it), its view.html with her
// SDK in it (view_page), or her own two (__waku/main.html, __waku/sdk.js);
// each with the plugin's policy.
pub fn serve(app: &AppHandle, req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let dir = app.try_state::<Arc<Shared>>().map(|s| s.dir.clone());
    respond(dir.as_deref(), req.method(), req.uri().path(), view_file)
}

pub(super) fn respond(dir: Option<&Path>, method: &tauri::http::Method, path: &str, view_of: impl Fn(&str) -> Option<Option<String>>) -> tauri::http::Response<Vec<u8>> {
    respond_with_sdk(SDK, dir, method, path, view_of)
}

// A page's frames kept where they were put: a frame (a plugin's) sent
// anywhere but a plugin's own page (is_frame_page; main: the island's,
// which runs their main.js too, the desktop's only views) is not, so one
// cannot leave its sandbox's rules by going to another address, nor carry
// what it knows there in the address. The island's page may also show a
// letter in her own letter pages (is_letter_page). Said in her log, once in
// a while.
#[cfg(windows)]
pub fn guard_frames(sh: &Arc<Shared>, window: &WebviewWindow, main: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NavigationStartingEventArgs;
    use webview2_com::NavigationStartingEventHandler;
    let sh = sh.clone();
    let _ = window.with_webview(move |view| {
        // SAFETY: WebView2's own objects, on its thread, as it hands them.
        unsafe {
            let Ok(core) = view.controller().CoreWebView2() else { return };
            let said = Lock::new("addons::files::navigation said", None::<std::time::Instant>);
            let handler = NavigationStartingEventHandler::create(Box::new(move |_, args: Option<ICoreWebView2NavigationStartingEventArgs>| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = windows_core::PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = webview2_com::take_pwstr(uri);
                if !is_letter_page(&uri, main) && !is_frame_page(&uri, main) {
                    args.SetCancel(true)?;
                    let mut last = said.lock().unwrap_or_else(|e| e.into_inner());
                    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                        *last = Some(std::time::Instant::now());
                        let shown: String = uri.chars().take(80).collect();
                        sh.log(&format!("addons: a frame sent to {shown} was kept where it was"));
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = core.add_FrameNavigationStarting(&handler, &mut token);
        }
    });
}

#[cfg(not(windows))]
pub fn guard_frames(_sh: &Arc<Shared>, _window: &WebviewWindow, _main: bool) {}

