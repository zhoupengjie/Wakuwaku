// Third-party plugins (addons/mod.rs). Its files: her scheme (wakuplugin://).
use super::*;

// --- Its files: her scheme -------------------------------------------------------------

// The policy each of its files is served with: scripts, styles, pictures,
// fonts and sounds from its own folder (and data:, blob:), nothing else;
// no network, no frames, no forms, no workers (a worker runs off her page's
// main thread, out of the watchdog's long-task budget: none in v1); framed
// by her pages alone.
pub fn policy(id: &str) -> String {
    let own = format!("{ORIGIN}/{id}/");
    format!(
        "default-src 'none'; script-src {own} blob: data: 'wasm-unsafe-eval'; style-src {own} blob: data: 'unsafe-inline'; img-src {own} blob: data:; font-src {own} blob: data:; media-src {own} blob: data:; worker-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors http://tauri.localhost https://tauri.localhost"
    )
}

pub(super) fn content_type(ext: &str) -> &'static str {
    match ext {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

// A plugin frame's first page: the SDK alone, which then loads its main.
pub fn host_page(id: &str) -> String {
    format!("<!doctype html>\n<html><head><meta charset=\"utf-8\"><meta name=\"referrer\" content=\"no-referrer\"><title>{id}</title></head><body><script src=\"/{id}/__waku/sdk.js\"></script></body></html>\n")
}

// Its view.html (tier 2) as a card's frame gets it: her SDK the first
// script in its head (a head made for it where it has none), so the waku
// object is there before anything of the plugin's runs; the SDK knows it is
// a view's by its page (any but __waku/main.html).
pub fn view_page(id: &str, html: &str) -> String {
    let html = html.strip_prefix('\u{feff}').unwrap_or(html);
    let tag = format!("<script src=\"/{id}/__waku/sdk.js\"></script>");
    let lower = html.to_ascii_lowercase();
    let (at, text) = match (tag_end(&lower, "<head"), tag_end(&lower, "<html"), tag_end(&lower, "<!doctype")) {
        (Some(at), _, _) => (at, tag),
        (None, Some(at), _) | (None, None, Some(at)) => (at, format!("<head>{tag}</head>")),
        (None, None, None) => (0, format!("<head>{tag}</head>")),
    };
    format!("{}{text}{}", &html[..at], &html[at..])
}

// Where the first tag of that name (`<head`, not `<header`) ends, just
// after its `>`, in markup lowered as ASCII (its places as the original's).
pub(super) fn tag_end(lower: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        if matches!(lower.as_bytes().get(at + name.len()), Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')) {
            return lower[at..].find('>').map(|j| at + j + 1);
        }
        from = at + name.len();
    }
    None
}

// A path in its folder as an address has it: each byte but letters,
// digits, - . _ ~ and / as %xx (decoded's other way).
pub fn url_path(path: &str) -> String {
    path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// %xx in a path made bytes again (UTF-8); None for one that is no text.
pub(super) fn decoded(path: &str) -> Option<String> {
    let b = path.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// serve's answer to a method and a path, her data folder known (None: she
// is not up yet); `view_of`: for a plugin here that runs, its view.html if
// it has one (None: no such plugin to serve).
pub fn respond_with_sdk(sdk: &str, dir: Option<&Path>, method: &http::Method, path: &str, view_of: impl Fn(&str) -> Option<Option<String>>) -> http::Response<Vec<u8>> {
    let head = method == http::Method::HEAD;
    if method != http::Method::GET && !head {
        return status(405, "GET only");
    }
    let Some(dir) = dir else { return status(503, "not up yet") };
    let (id, file) = path.trim_start_matches('/').split_once('/').unwrap_or((path.trim_start_matches('/'), ""));
    let id = id.to_string();
    let Some(view) = (if is_id(&id) { view_of(&id) } else { None }) else {
        return status(404, "no such plugin");
    };
    let (body, kind) = match file {
        "__waku/main.html" => (host_page(&id).into_bytes(), "text/html; charset=utf-8"),
        "__waku/sdk.js" => (sdk.as_bytes().to_vec(), "text/javascript; charset=utf-8"),
        f if f.starts_with("__waku/") => return status(404, "not found"),
        f => match own_file(&plugins_dir(&dir).join(&id), f) {
            Some((bytes, kind)) if view.is_some() && decoded(f) == view => (view_page(&id, &String::from_utf8_lossy(&bytes)).into_bytes(), kind),
            Some(found) => found,
            None => return status(404, "not found"),
        },
    };
    let mut res = http::Response::builder()
        .status(200)
        .header("content-type", kind)
        .header("content-security-policy", policy(&id))
        .header("access-control-allow-origin", "*")
        .header("x-content-type-options", "nosniff")
        .header("cache-control", "no-store")
        .header("referrer-policy", "no-referrer")
        .header("x-dns-prefetch-control", "off");
    if head {
        res = res.header("content-length", body.len().to_string());
    }
    res.body(if head { Vec::new() } else { body }).unwrap_or_else(|_| status(500, "no answer"))
}

// A file of its folder by the path asked: its parts safe, a type a package
// may hold, inside the folder when looked up whole (no link out of it).
pub(super) fn own_file(folder: &Path, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = decoded(path)?;
    let parts = zip::safe(&path)?;
    let ext = ext_of(&path);
    if !EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let file = parts.iter().fold(folder.to_path_buf(), |p, part| p.join(part));
    let (root, whole) = (folder.canonicalize().ok()?, file.canonicalize().ok()?);
    if !whole.starts_with(&root) || !whole.is_file() || std::fs::metadata(&whole).ok()?.len() > PLUGIN_ALL {
        return None;
    }
    Some((std::fs::read(&whole).ok()?, content_type(&ext)))
}

pub fn status(code: u16, words: &str) -> http::Response<Vec<u8>> {
    http::Response::builder().status(code).header("content-type", "text/plain; charset=utf-8").header("access-control-allow-origin", "*").body(words.as_bytes().to_vec()).unwrap_or_default()
}

// The pages a plugin's frame may show: its own first page (main: in the
// island's page alone), and its view.html (a card's, there or on the
// desktop), as served, nothing after them.
pub fn is_frame_page(uri: &str, main: bool) -> bool {
    read(|r| r.is_frame_page(uri, main))
}

impl Registry {
    pub fn is_frame_page(&self, uri: &str, main: bool) -> bool {
        let Some(rest) = uri.strip_prefix(ORIGIN).and_then(|r| r.strip_prefix('/')) else { return false };
        let Some((id, file)) = rest.split_once('/') else { return false };
        is_id(id) && self.manifest(id).is_some_and(|m| m.runs() && ((main && file == "__waku/main.html") || (m.view.is_some() && decoded(file) == m.view)))
    }
}

// The pages a letter's HTML is drawn in on the Mail page
// (src/pet/letter.html, without its pictures from elsewhere, and
// letter-pictures.html, with them; settings-letter.ts mailBodyHTML), in her
// island's page alone, where the settings are: exactly them, as her pages
// are served (WebView2's http, or https if asked for), no query nor
// fragment to carry anything. Hers, not a plugin's, and nothing runs in
// them: their frame's sandbox has no scripts, their own policy none either
// (zhoupengjie/Wakuwaku#129: a srcdoc was kept from loading here,
// about:srcdoc being no plugin's page, and the letter showed empty).
const LETTER_PAGES: [&str; 2] = ["/pet/letter.html", "/pet/letter-pictures.html"];

pub fn is_letter_page(uri: &str, main: bool) -> bool {
    let path = uri.strip_prefix("http://tauri.localhost").or_else(|| uri.strip_prefix("https://tauri.localhost"));
    main && path.is_some_and(|p| LETTER_PAGES.contains(&p))
}

// The pages that may ask for a card's view (addon_view): her island's, and
// the desktop's.
pub fn may_view(label: &str) -> bool {
    label == "island" || label.strip_prefix("desk-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

// A plugin's views' messages this second ((since, how many)): one more, if
// it may (ten a second).
pub fn may_send(sent: &mut (u64, u32), now: u64) -> bool {
    if now.saturating_sub(sent.0) >= 1000 {
        *sent = (now, 0);
    }
    if sent.1 >= 10 {
        return false;
    }
    sent.1 += 1;
    true
}
