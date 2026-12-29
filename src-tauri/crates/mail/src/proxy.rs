// How mail reaches its servers: through Windows' proxy (the default, and
// straight when none is set), through one typed in, or straight. The Mail
// page sets it for every account ("mailProxy"), and an account may have its
// own ("proxy" in it; null follows the page): { mode: system | manual |
// none, kind: http | socks5, address: "host:port" }. IMAP (its IDLE too),
// SMTP and the lookups (the autoconfig files over HTTPS, the guesses over
// IMAP and SMTP) all go the same way; the domain's MX records are asked of
// Windows as before (no proxy carries DNS).
//
// The web and mail share the same tunnel in waku-network.
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{json, Value};

use super::imap::Fail;
pub use waku_network::tunnel::agent;
pub use waku_network::proxy::{Proxy, Via};
use waku_network::proxy::Kind;
use crate::Host;

// The way set on the Mail page: the General page's Network proxy (netProxy,
// Windows' unless set) while it follows that ("follow", and unset: since
// zhoupengjie/Wakuwaku#68; one set before keeps its way), else its own.
pub fn setting(sh: &impl Host) -> Via {
    let page = sh.config().mail_proxy.clone();
    if follows(&page) {
        return Via::of(&sh.config().net_proxy).unwrap_or_default();
    }
    Via::of(&page).unwrap_or_default()
}

fn follows(page: &Value) -> bool {
    page.is_null() || page["mode"] == "follow"
}

// What the Mail page may keep: a way, or "follow" (a manual one's kind and
// address kept beside it, as with the others).
pub fn is_page_way(v: &Value) -> bool {
    if v.get("mode").and_then(Value::as_str) != Some("follow") {
        return Via::of(v).is_some();
    }
    v.as_object().is_some_and(|m| m.iter().all(|(k, x)| match k.as_str() {
        "mode" => true,
        "kind" => x.as_str().and_then(Kind::parse).is_some(),
        "address" => x.is_string(),
        _ => false,
    }))
}

// The way for one asked from the page: its own, or (null) the page's.
pub fn chosen(sh: &impl Host, own: &Value) -> Option<Via> {
    if own.is_null() {
        Some(setting(sh))
    } else {
        Via::of(own)
    }
}

// The proxy on the way to a host: Windows' (unless its list says to reach
// that host straight), the one typed in, or none.
pub fn route(via: &Via, host: &str) -> Option<Proxy> {
    match via {
        Via::System => waku_network::proxy::system().filter(|s| !s.bypasses(host)).and_then(|s| s.for_mail()),
        Via::Manual(p) => Some(p.clone()),
        Via::Straight => None,
    }
}

// Windows' proxy as mail would take it, for the page: { kind, address }, or null.
pub fn system_view() -> Value {
    waku_network::proxy::system().and_then(|s| s.for_mail()).map_or(Value::Null, |p| json!({ "kind": p.kind.name(), "address": p.at() }))
}

impl From<waku_network::tunnel::Fail> for Fail {
    fn from(error: waku_network::tunnel::Fail) -> Self {
        use waku_network::tunnel::Fail as Tunnel;
        match error {
            Tunnel::ProxyDown(h) => Fail::ProxyDown(h),
            Tunnel::NotProxy(h) => Fail::NotProxy(h),
            Tunnel::ProxyRefused(h) => Fail::ProxyRefused(h),
            Tunnel::ProxyServer(h) => Fail::ProxyServer(h),
        }
    }
}

pub fn reach(p: &Proxy, timeout: Duration) -> Result<TcpStream, Fail> {
    waku_network::tunnel::reach(p, timeout).map_err(Fail::from)
}

pub fn tunnel(p: &Proxy, host: &str, port: u16, timeout: Duration) -> Result<TcpStream, Fail> {
    waku_network::tunnel::tunnel(p, host, port, timeout).map_err(Fail::from)
}

#[cfg(test)]
mod tests {
    use crate::lock::Lock;
    use super::*;
    use crate::imap::Session;
    use crate::smtp::Smtp;
    use crate::{Auth, Security, Server};
    use std::io::{self, BufRead, BufReader, Read, Write};
    use waku_network::proxy::Kind;
    use std::net::{Shutdown, TcpListener};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Instant;

    // The name the proxies here take to the server behind them; any other,
    // they cannot reach.
    const NAME: &str = "mail.example.test";
    const WAIT: Duration = Duration::from_secs(5);

    // A server on this computer that says a greeting and answers each line
    // as `answer` says (None: it closes): the mail server behind the proxies.
    fn server(greeting: &'static str, answer: fn(&str) -> Option<String>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut out = conn.try_clone().unwrap();
                    let _ = out.write_all(greeting.as_bytes());
                    for line in BufReader::new(conn).lines().map_while(Result::ok) {
                        match answer(&line) {
                            Some(said) => {
                                let _ = out.write_all(said.as_bytes());
                            }
                            None => return,
                        }
                    }
                });
            }
        });
        port
    }

    // One that echoes each line.
    fn echo() -> u16 {
        server("* OK hello\r\n", |line| Some(format!("{line}\r\n")))
    }

    // Bytes both ways until either side closes.
    fn pipe(a: TcpStream, b: TcpStream) {
        let (mut a2, mut b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
        let (mut a, mut b) = (a, b);
        thread::spawn(move || {
            let _ = io::copy(&mut a2, &mut b2);
            let _ = b2.shutdown(Shutdown::Both);
        });
        let _ = io::copy(&mut b, &mut a);
        let _ = a.shutdown(Shutdown::Both);
    }

    // A little HTTP proxy: CONNECT to NAME (the server here), 502 for any
    // other; or, as Squid by default, 403 for any port but 443.
    fn http_proxy(server: u16, only_443: bool) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut conn = conn;
                    let mut head = Vec::new();
                    let mut b = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && conn.read(&mut b).unwrap_or(0) == 1 {
                        head.push(b[0]);
                    }
                    let text = String::from_utf8_lossy(&head).to_string();
                    let to = text.split(' ').nth(1).unwrap_or("").to_string();
                    let (host, port) = to.rsplit_once(':').unwrap_or(("", ""));
                    if only_443 && port != "443" {
                        let _ = conn.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
                        return;
                    }
                    if host != NAME {
                        let _ = conn.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
                        return;
                    }
                    let up = TcpStream::connect(("127.0.0.1", server)).unwrap();
                    // The server's greeting is there before the 200: they may well come together.
                    thread::sleep(Duration::from_millis(50));
                    let _ = conn.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
                    pipe(conn, up);
                });
            }
        });
        port
    }

    // What a little SOCKS5 proxy keeps: what it was asked, and the
    // connections it took (to be cut, as a proxy restarted cuts them).
    #[derive(Default, Clone)]
    struct Kept {
        asked: Arc<Mutex<Vec<u8>>>,
        conns: Arc<Mutex<Vec<TcpStream>>>,
    }

    // The proxy: CONNECT by name to NAME, nothing else.
    fn socks_proxy(server: u16, kept: Kept) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let kept = kept.clone();
                thread::spawn(move || {
                    let mut conn = conn;
                    // Not SOCKS5 ("CONNECT …"): closed, as a SOCKS5 proxy does.
                    let mut hello = [0u8; 3];
                    if conn.read_exact(&mut hello).is_err() || hello[0] != 5 {
                        return;
                    }
                    conn.write_all(&[5, 0]).unwrap();
                    let mut head = [0u8; 5];
                    conn.read_exact(&mut head).unwrap();
                    let mut name = vec![0u8; head[4] as usize + 2];
                    conn.read_exact(&mut name).unwrap();
                    *kept.asked.lock().unwrap() = head.iter().chain(&name).copied().collect();
                    if head[3] != 3 || &name[..name.len() - 2] != NAME.as_bytes() {
                        conn.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
                        return;
                    }
                    let up = TcpStream::connect(("127.0.0.1", server)).unwrap();
                    conn.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0x1f, 0x90]).unwrap();
                    kept.conns.lock().unwrap().push(conn.try_clone().unwrap());
                    pipe(conn, up);
                });
            }
        });
        port
    }

    fn proxy(kind: Kind, port: u16) -> Proxy {
        Proxy { kind, host: "127.0.0.1".into(), port }
    }

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    // The server's greeting, then a line echoed: the tunnel carries both ways.
    fn talks(mut tcp: TcpStream) {
        let mut got = [0u8; 12];
        tcp.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"* OK hello\r\n");
        tcp.write_all(b"a1 NOOP\r\n").unwrap();
        let mut back = [0u8; 9];
        tcp.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"a1 NOOP\r\n");
    }

    #[test]
    fn through_an_http_proxy() {
        let http = http_proxy(echo(), false);
        talks(tunnel(&proxy(Kind::Http, http), NAME, 993, WAIT).unwrap());
        // It could not reach the server: that hop.
        let Err(Fail::ProxyServer(hop)) = tunnel(&proxy(Kind::Http, http), "imap.nowhere.test", 993, WAIT) else { panic!() };
        assert_eq!((hop.at, hop.why.as_str()), (format!("127.0.0.1:{http}"), "502 Bad Gateway"));
        // One that lets CONNECT through to 443 alone: try SOCKS5.
        let squid = http_proxy(echo(), true);
        let Err(Fail::ProxyRefused(hop)) = tunnel(&proxy(Kind::Http, squid), NAME, 993, WAIT) else { panic!() };
        assert_eq!((hop.why.as_str(), hop.hint), ("403 Forbidden", "socks"));
    }

    #[test]
    fn through_a_socks5_proxy_by_name() {
        let kept = Kept::default();
        let socks = socks_proxy(echo(), kept.clone());
        talks(tunnel(&proxy(Kind::Socks5, socks), NAME, 993, WAIT).unwrap());
        // CONNECT, by name (ATYP 3), port 993.
        let mut want = vec![5, 1, 0, 3, NAME.len() as u8];
        want.extend(NAME.as_bytes());
        want.extend([3, 0xe1]);
        assert_eq!(*kept.asked.lock().unwrap(), want);
        let Err(Fail::ProxyServer(hop)) = tunnel(&proxy(Kind::Socks5, socks), "imap.nowhere.test", 993, WAIT) else { panic!() };
        assert_eq!(hop.why, "host unreachable");
    }

    #[test]
    fn each_hop_says_what_went_wrong() {
        // Nothing there.
        let free = free_port();
        let Err(Fail::ProxyDown(hop)) = tunnel(&proxy(Kind::Http, free), NAME, 993, WAIT) else { panic!() };
        assert_eq!(hop.at, format!("127.0.0.1:{free}"));
        assert_eq!(Fail::ProxyDown(hop).json()["proxy"], format!("127.0.0.1:{free}"));
        // The kind mixed up: a SOCKS5 proxy spoken HTTP to closes; an HTTP one
        // spoken SOCKS5 to waits for the rest of a request line, or says 400.
        let socks = socks_proxy(echo(), Kept::default());
        let Err(Fail::NotProxy(hop)) = tunnel(&proxy(Kind::Http, socks), NAME, 993, WAIT) else { panic!() };
        assert_eq!(hop.hint, "socks");
        let http = http_proxy(echo(), false);
        let Err(Fail::NotProxy(hop)) = tunnel(&proxy(Kind::Socks5, http), NAME, 993, Duration::from_millis(500)) else { panic!() };
        assert_eq!(hop.hint, "http");
        // A mail server is no proxy.
        let Err(Fail::NotProxy(hop)) = tunnel(&proxy(Kind::Http, echo()), NAME, 993, WAIT) else { panic!() };
        assert_eq!(hop.why, "* OK hello");
    }

    #[test]
    fn the_way_is_kept_as_set() {
        assert_eq!(Via::of(&json!({ "mode": "system" })), Some(Via::System));
        // The page may follow the General page's (a manual one's kept beside it); an account may not.
        assert!(is_page_way(&json!({ "mode": "follow" })));
        assert!(is_page_way(&json!({ "mode": "follow", "kind": "socks5", "address": "127.0.0.1:10808" })));
        assert!(!is_page_way(&json!({ "mode": "follow", "kind": "ftp" })));
        assert!(!is_page_way(&json!({ "mode": "follow", "other": 1 })));
        assert!(is_page_way(&json!({ "mode": "none" })));
        assert!(follows(&Value::Null) && follows(&json!({ "mode": "follow" })) && !follows(&json!({ "mode": "system" })));
        assert_eq!(Via::of(&json!({ "mode": "none" })), Some(Via::Straight));
        let manual = Via::of(&json!({ "mode": "manual", "kind": "socks5", "address": " 127.0.0.1:10808" })).unwrap();
        assert_eq!(manual, Via::Manual(proxy(Kind::Socks5, 10808)));
        assert_eq!(Via::of(&manual.json()), Some(manual));
        assert_eq!(Via::of(&json!({ "mode": "manual", "address": "127.0.0.1:7890" })), Some(Via::Manual(proxy(Kind::Http, 7890))));
        assert_eq!(Via::of(&json!({ "mode": "manual", "kind": "http", "address": "" })), None);
        assert_eq!(Via::of(&json!({ "mode": "manual", "kind": "ftp", "address": "127.0.0.1:21" })), None);
        assert_eq!(Via::of(&json!({ "mode": "system", "extra": 1 })), None);
        assert_eq!(Via::of(&json!("system")), None);
        assert_eq!(route(&Via::Straight, "imap.gmail.com"), None);
        assert_eq!(route(&Via::Manual(proxy(Kind::Http, 7890)), "127.0.0.1"), Some(proxy(Kind::Http, 7890)));
    }

    fn via(kind: Kind, port: u16, server_port: u16) -> Server {
        Server { host: NAME.into(), port: server_port, security: Security::Plain, username: "me".into(), auth: Auth::Auto, via: Via::Manual(proxy(kind, port)) }
    }

    // SMTP through the HTTP proxy: its greeting, come before the proxy's
    // 200, is not lost.
    #[test]
    fn smtp_goes_through_it() {
        let smtp = server("220 hi\r\n", |line| match line.split(' ').next().unwrap_or("") {
            "EHLO" => Some("250-hi\r\n250 SIZE 1000\r\n".into()),
            "QUIT" => None,
            _ => Some("500 what\r\n".into()),
        });
        let http = http_proxy(smtp, false);
        let s = Smtp::open(&via(Kind::Http, http, 587), WAIT).unwrap();
        assert!(s.has("SIZE"));
        s.quit();
    }

    // The little of an IMAP server an IDLE needs: its greeting (IDLE among
    // what it can do), IDLE and DONE, LOGOUT; the IDLEs counted.
    static IDLES: AtomicUsize = AtomicUsize::new(0);
    static IDLE_TAG: Lock<String> = Lock::new("mail::proxy::IDLE_TAG", String::new());

    fn imap() -> u16 {
        server("* OK [CAPABILITY IMAP4rev1 IDLE] ready\r\n", |line| {
            let tag = line.split(' ').next().unwrap_or("").to_string();
            let command = line.split(' ').nth(1).unwrap_or("").to_ascii_uppercase();
            Some(match command.as_str() {
                _ if tag.eq_ignore_ascii_case("DONE") => format!("{} OK IDLE done\r\n", IDLE_TAG.lock().unwrap()),
                "IDLE" => {
                    IDLES.fetch_add(1, Ordering::SeqCst);
                    *IDLE_TAG.lock().unwrap() = tag;
                    "+ idling\r\n".into()
                }
                "LOGOUT" => format!("* BYE\r\n{tag} OK bye\r\n"),
                _ => format!("{tag} OK\r\n"),
            })
        })
    }

    // Through a proxy an IDLE is renewed now and then, quiet as the server
    // is; and when the proxy goes (restarted), the IDLE ends at once, a
    // failure, for the sync to connect again (through the new one).
    #[test]
    fn imap_idles_through_it_and_sees_it_go() {
        let kept = Kept::default();
        let socks = socks_proxy(imap(), kept.clone());
        let mut s = Session::open(&via(Kind::Socks5, socks, 143), WAIT).unwrap();
        assert_eq!(s.proxy.as_ref().map(Proxy::at), Some(format!("127.0.0.1:{socks}")));
        assert!(s.has("IDLE"));
        s.renew_every(Duration::from_millis(300));
        let kick = Arc::new(AtomicBool::new(false));
        let kicker = kick.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1100));
            kicker.store(true, Ordering::SeqCst);
        });
        assert_eq!(s.idle(Duration::from_secs(9 * 60), &kick), Ok(false));
        assert!(IDLES.load(Ordering::SeqCst) >= 3, "{} IDLEs", IDLES.load(Ordering::SeqCst));
        kick.store(false, Ordering::SeqCst);
        let cut = kept.conns.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            for conn in cut.lock().unwrap().drain(..) {
                let _ = conn.shutdown(Shutdown::Both);
            }
        });
        let started = Instant::now();
        assert!(s.idle(Duration::from_secs(9 * 60), &kick).is_err());
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        Session::open(&via(Kind::Socks5, socks, 143), WAIT).unwrap().logout();
    }

    // An HTTPS lookup through the proxy (the TLS is the server's, end to
    // end): here the server is no web server, so the request fails past the
    // proxy, in the TLS; with the proxy down, before it.
    #[test]
    fn the_lookups_go_through_it_too() {
        let http = http_proxy(echo(), false);
        let err = agent(Some(&proxy(Kind::Http, http)), WAIT).get(&format!("https://{NAME}/mail/config-v1.1.xml")).call().unwrap_err().to_string();
        assert!(!err.contains("proxy"), "{err}");
        let port = free_port();
        let err = agent(Some(&proxy(Kind::Socks5, port)), WAIT).get(&format!("https://{NAME}/")).call().unwrap_err().to_string();
        assert!(err.contains(&format!("proxy 127.0.0.1:{port} not reached: ")), "{err}");
    }
}
