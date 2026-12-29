// Its web server as a config has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebServer {
    pub on: Option<bool>,
    pub port: Option<u16>,
    pub ip: Option<String>,
}

impl WebServer {
    // Whether 127.0.0.1 reaches it at `port`: on, at that port, and
    // listening on every address or this computer's alone (or on one it
    // does not have, which LHM turns into every one).
    pub fn serves(&self, port: u16) -> bool {
        self.on == Some(true) && self.port.unwrap_or(crate::lhm::PORT) == port && self.ip.as_deref().is_none_or(reaches_loopback)
    }
}

// A listenerIp 127.0.0.1 can reach: LHM's "?" (never set), "+" (every
// one), 0.0.0.0 (offered by its dialog, turned into "+"), this
// computer's own. Another address is one of its network's, which a
// request to 127.0.0.1 does not match.
pub fn reaches_loopback(ip: &str) -> bool {
    matches!(ip.trim(), "" | "?" | "+" | "*" | "0.0.0.0" | "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if name.starts_with("#x") || name.starts_with("#X") => u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32),
            _ if name.starts_with('#') => name[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// As .NET's XmlDocument writes an attribute's value.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            '\t' => out.push_str("&#x9;"),
            c => out.push(c),
        }
    }
    out
}

// An element's attributes, from just after its name to its end.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(close) = after[1..].find(quote) else { break };
        out.push((name, unescape(&after[1..1 + close])));
        rest = &after[close + 2..];
    }
    out
}

// Its keys and values, in its order; None for what is not LHM's config
// (no <configuration> with an <appSettings>).
pub fn read(text: &str) -> Option<Vec<(String, String)>> {
    let mut text = text.trim_start_matches('\u{feff}').to_string();
    // Comments away (an <add> in one is not one).
    while let Some(at) = text.find("<!--") {
        let end = text[at..].find("-->").map_or(text.len(), |e| at + e + 3);
        text.replace_range(at..end, "");
    }
    let root = text.find("<configuration")?;
    let at = root + text[root..].find("<appSettings")?;
    let open_end = at + text[at..].find('>')?;
    if text[..open_end].ends_with('/') {
        return Some(Vec::new());
    }
    let close = open_end + text[open_end..].find("</appSettings>")?;
    let inside = &text[open_end + 1..close];
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut rest = inside;
    while let Some(i) = rest.find("<add") {
        let after = &rest[i + 4..];
        if !after.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            rest = after;
            continue;
        }
        let end = after.find('>').unwrap_or(after.len());
        let attrs = attributes(after[..end].trim_end_matches('/'));
        let get = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        if let (Some(key), Some(value)) = (get("key"), get("value")) {
            // LHM's Load adds each, the same key twice failing it: the first kept.
            if !pairs.iter().any(|(k, _)| *k == key) {
                pairs.push((key, value));
            }
        }
        rest = &after[end.min(after.len())..];
    }
    Some(pairs)
}

// Written as LHM writes it (PersistentSettings.Save: UTF-8 with its
// mark, indented by two).
pub fn write(pairs: &[(String, String)]) -> String {
    let mut out = String::from("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<configuration>\r\n  <appSettings>\r\n");
    for (k, v) in pairs {
        out.push_str(&format!("    <add key=\"{}\" value=\"{}\" />\r\n", escape(k), escape(v)));
    }
    out.push_str("  </appSettings>\r\n</configuration>");
    out
}

fn get<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn set(pairs: &mut Vec<(String, String)>, key: &str, value: &str) {
    match pairs.iter_mut().find(|(k, _)| k == key) {
        Some(pair) => pair.1 = value.to_string(),
        None => pairs.push((key.to_string(), value.to_string())),
    }
}

pub fn web_server(pairs: &[(String, String)]) -> WebServer {
    WebServer {
        on: get(pairs, "runWebServerMenuItem").map(|v| v == "true"),
        port: get(pairs, "listenerPort").and_then(|p| p.trim().parse().ok()).filter(|&p| p > 0),
        ip: get(pairs, "listenerIp").map(str::to_string),
    }
}

// The config with its web server on at `port` where 127.0.0.1 reaches
// it, the rest as it was (`existing`: none, or one that is not LHM's,
// which LHM itself would throw away); `hers`: an LHM she downloaded,
// started in the tray too, listening on this computer alone where LHM
// can.
pub fn turned_on(existing: Option<&str>, port: u16, hers: bool) -> String {
    let mut pairs = existing.and_then(read).unwrap_or_default();
    set(&mut pairs, "runWebServerMenuItem", "true");
    set(&mut pairs, "listenerPort", &port.to_string());
    let ip = get(&pairs, "listenerIp").map(str::to_string);
    if ip.is_none() && hers || ip.is_some_and(|ip| !reaches_loopback(&ip)) {
        set(&mut pairs, "listenerIp", "127.0.0.1");
    }
    if hers {
        set(&mut pairs, "startMinMenuItem", "true");
        set(&mut pairs, "minTrayMenuItem", "true");
    }
    write(&pairs)
}
