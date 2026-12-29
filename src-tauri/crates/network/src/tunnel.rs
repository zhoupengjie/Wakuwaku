// The way through a proxy is made here, a few lines each way as smtp.rs is:
// HTTP's CONNECT host:port, its 200, then the server's own bytes (TLS, or
// its greeting); SOCKS5 with the server's name (ATYP 3), so the proxy looks
// it up and not the DNS here (which may be poisoned). What goes wrong says
// which hop it was: the proxy not reached, not answering as a proxy of that
// kind, saying no (an HTTP one that lets CONNECT through to 443 alone: the
// page says to try SOCKS5), or not reaching the server.
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::proxy::{Kind, Proxy};

#[derive(Debug, PartialEq)]
pub enum Fail {
    ProxyDown(Hop),
    NotProxy(Hop),
    ProxyRefused(Hop),
    ProxyServer(Hop),
}

// A hop through a proxy that failed: the proxy's address, why, and what the
// page may suggest ("socks": SOCKS5; "http": HTTP; or nothing).
#[derive(Debug, PartialEq)]
pub struct Hop {
    pub at: String,
    pub why: String,
    pub hint: &'static str,
}

// What a SOCKS5 proxy says when it does not connect (RFC 1928): its words
// for the codes that mean the server was not reached.
const SOCKS_WORDS: [&str; 9] = ["", "general failure", "not allowed by its rules", "network unreachable", "host unreachable", "connection refused", "TTL expired", "command not supported", "address type not supported"];

// A host and port as a request line writes them.
fn target(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

// A connection to the proxy itself.
pub fn reach(p: &Proxy, timeout: Duration) -> Result<TcpStream, Fail> {
    let down = |why: String| Fail::ProxyDown(Hop { at: p.at(), why, hint: "" });
    let addr = (p.host.as_str(), p.port).to_socket_addrs().map_err(|e| down(e.to_string()))?.next().ok_or_else(|| down("no address".into()))?;
    TcpStream::connect_timeout(&addr, timeout).map_err(|e| down(e.to_string()))
}

// A connection to host:port through a proxy, the server's own bytes next; or
// which hop failed.
pub fn tunnel(p: &Proxy, host: &str, port: u16, timeout: Duration) -> Result<TcpStream, Fail> {
    let at = p.at();
    let mut tcp = reach(p, timeout)?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let said = match p.kind {
        Kind::Http => through_http(&mut tcp, host, port),
        Kind::Socks5 => through_socks(&mut tcp, host, port),
    };
    said.map_err(|(fail, why, hint): Said| fail(Hop { at, why, hint }))?;
    Ok(tcp)
}

// What went wrong on the way: the kind of failure, its words, a hint.
type Said = (fn(Hop) -> Fail, String, &'static str);

// A read that timed out: the proxy is still trying (an HTTP one answers
// CONNECT once it has reached the server), or is not one that answers this.
fn waited(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
}

// CONNECT host:port; its answer read a byte at a time to the blank line, as
// what comes after it is the server's (an IMAP greeting may come with it).
fn through_http(tcp: &mut TcpStream, host: &str, port: u16) -> Result<(), Said> {
    let to = target(host, port);
    let ask = format!("CONNECT {to} HTTP/1.1\r\nHost: {to}\r\nUser-Agent: wakuwaku\r\nProxy-Connection: keep-alive\r\n\r\n");
    tcp.write_all(ask.as_bytes()).map_err(|e| (Fail::ProxyDown as fn(Hop) -> Fail, e.to_string(), ""))?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut b = [0u8; 1];
        match tcp.read(&mut b) {
            // Closed at once (reset, on Windows, with our request unread):
            // something there that took "CONNECT" for nothing it speaks (a
            // SOCKS proxy does so).
            Ok(0) => return Err((Fail::NotProxy, "closed the connection".into(), if head.is_empty() { "socks" } else { "" })),
            Err(e) if head.is_empty() && matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => {
                return Err((Fail::NotProxy, "closed the connection".into(), "socks"));
            }
            // A SOCKS5 proxy's answer, from one that read on regardless.
            Ok(_) if head.is_empty() && b[0] == 5 => return Err((Fail::NotProxy, "answers as a SOCKS5 proxy".into(), "socks")),
            Ok(_) => head.push(b[0]),
            Err(e) if waited(&e) && head.is_empty() => return Err((Fail::ProxyServer, "no answer in time".into(), "")),
            Err(e) => return Err((Fail::NotProxy, e.to_string(), "")),
        }
        if head.len() > 8192 {
            return Err((Fail::NotProxy, "an answer too long".into(), ""));
        }
    }
    let text = String::from_utf8_lossy(&head);
    let status = text.lines().next().unwrap_or("").trim().to_string();
    let mut words = status.splitn(3, ' ');
    let version = words.next().unwrap_or("");
    let Some(code) = words.next().and_then(|c| c.parse::<u16>().ok()).filter(|_| version.starts_with("HTTP/1.")) else {
        return Err((Fail::NotProxy, status.chars().take(80).collect(), "socks"));
    };
    let said: String = words.next().unwrap_or("").chars().take(80).collect();
    let said = format!("{code} {said}").trim().to_string();
    match code {
        200..=299 => Ok(()),
        407 => Err((Fail::ProxyRefused, format!("{said} (it wants a password)"), "")),
        502..=504 => Err((Fail::ProxyServer, said, "")),
        // A proxy that lets CONNECT through to 443 alone (Squid's way): SOCKS5 goes anywhere.
        _ => Err((Fail::ProxyRefused, said, if port == 443 { "" } else { "socks" })),
    }
}

fn read_all(tcp: &mut TcpStream, buf: &mut [u8], waiting: fn(Hop) -> Fail) -> Result<(), Said> {
    tcp.read_exact(buf).map_err(|e| -> Said {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => (Fail::NotProxy, "closed the connection".into(), ""),
            _ if waited(&e) => (waiting, "no answer in time".into(), ""),
            _ => (Fail::NotProxy, e.to_string(), ""),
        }
    })
}

// SOCKS5 (RFC 1928): no password; CONNECT by the server's name (an IP
// address as one), for the proxy to look it up.
fn through_socks(tcp: &mut TcpStream, host: &str, port: u16) -> Result<(), Said> {
    tcp.write_all(&[5, 1, 0]).map_err(|e| (Fail::ProxyDown as fn(Hop) -> Fail, e.to_string(), ""))?;
    let mut hello = [0u8; 2];
    // An HTTP proxy waits for the rest of a request line that never comes, or says 400.
    read_all(tcp, &mut hello, Fail::NotProxy).map_err(|(f, why, _)| (f, why, "http"))?;
    if &hello == b"HT" {
        return Err((Fail::NotProxy, "answers as an HTTP proxy".into(), "http"));
    }
    if hello[0] != 5 {
        return Err((Fail::NotProxy, format!("answers {:02x} {:02x}", hello[0], hello[1]), ""));
    }
    if hello[1] == 0xff {
        return Err((Fail::ProxyRefused, "it wants a password".into(), ""));
    }
    if hello[1] != 0 {
        return Err((Fail::NotProxy, format!("asks for method {}", hello[1]), ""));
    }
    let mut ask = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ask.push(1);
            ask.extend(ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            ask.push(4);
            ask.extend(ip.octets());
        }
        Err(_) => {
            let name = host.as_bytes();
            if name.len() > 255 {
                return Err((Fail::ProxyRefused, "the server's name is too long".into(), ""));
            }
            ask.push(3);
            ask.push(name.len() as u8);
            ask.extend(name);
        }
    }
    ask.extend(port.to_be_bytes());
    tcp.write_all(&ask).map_err(|e| (Fail::ProxyDown as fn(Hop) -> Fail, e.to_string(), ""))?;
    let mut head = [0u8; 4];
    read_all(tcp, &mut head, Fail::ProxyServer)?;
    if head[0] != 5 {
        return Err((Fail::NotProxy, format!("answers {:02x}", head[0]), ""));
    }
    match head[1] {
        0 => {}
        2 | 7 | 8 => return Err((Fail::ProxyRefused, SOCKS_WORDS[head[1] as usize].into(), "")),
        1 | 3..=6 => return Err((Fail::ProxyServer, SOCKS_WORDS[head[1] as usize].into(), "")),
        n => return Err((Fail::NotProxy, format!("answers {n}"), "")),
    }
    // The address it connected from, which is nothing to us.
    let len = match head[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut n = [0u8; 1];
            read_all(tcp, &mut n, Fail::NotProxy)?;
            n[0] as usize
        }
        n => return Err((Fail::NotProxy, format!("an address of type {n}"), "")),
    };
    let mut rest = vec![0u8; len + 2];
    read_all(tcp, &mut rest, Fail::NotProxy)
}

// --- The lookups' web requests (discover.rs), through the proxy ------------------------------------

// ureq with our way through the proxy in front of its own TLS, from its
// "unversioned" connectors (not under semver: Cargo.lock holds 3.4.2). The
// proxy put in its config is only for ureq to leave the server's name to
// the proxy, as a socks5h one has it (ureq's own SOCKS is not built in, and
// is never called: ours stands where it would; without it, the name is
// looked up here, and still the connection goes through ours).
pub fn agent(proxy: Option<&Proxy>, timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_global(Some(timeout));
    match proxy {
        Some(p) => through(p, timeout, config),
        None => config.build().new_agent(),
    }
}

// An agent through `p` with this config (the web's way through one typed
// in, proxy::Way::Manual, too); `connect`: how long the way through may take.
pub fn through(p: &Proxy, connect: Duration, config: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    use ureq::unversioned::resolver::DefaultResolver;
    use ureq::unversioned::transport::{Connector, RustlsConnector};
    let config = match ureq::Proxy::new(&format!("socks5h://{}", p.at())) {
        Ok(stand_in) => config.proxy(Some(stand_in)),
        Err(_) => config,
    }
    .build();
    let connector = ().chain(Through { proxy: p.clone(), timeout: connect }).chain(RustlsConnector::default());
    ureq::Agent::with_parts(config, connector, DefaultResolver::default())
}

#[derive(Debug)]
struct Through {
    proxy: Proxy,
    timeout: Duration,
}

impl ureq::unversioned::transport::Connector<()> for Through {
    type Out = Tunnel;

    fn connect(&self, details: &ureq::unversioned::transport::ConnectionDetails, _: Option<()>) -> Result<Option<Tunnel>, ureq::Error> {
        let uri = details.uri;
        let host = uri.host().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("https") { 443 } else { 80 });
        let tcp = tunnel(&self.proxy, host, port, self.timeout).map_err(|f| ureq::Error::Io(io::Error::other(hop_words(&f))))?;
        let config = details.config;
        Ok(Some(Tunnel { tcp, buffers: ureq::unversioned::transport::LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size()) }))
    }
}

// A way through that failed, in a few words: the lookups' and the web's
// errors (an update's log, the Network proxy's Test).
fn hop_words(f: &Fail) -> String {
    match f {
        Fail::ProxyDown(h) => format!("proxy {} not reached: {}", h.at, h.why),
        Fail::NotProxy(h) => format!("{} does not answer as a proxy of this kind: {}", h.at, h.why),
        Fail::ProxyRefused(h) => format!("proxy {} said no: {}", h.at, h.why),
        Fail::ProxyServer(h) => format!("proxy {} did not reach the server: {}", h.at, h.why),
    }
}

// The connection through the proxy, as ureq reads and writes one (its own
// TcpTransport is not to be had); not kept for another request.
#[derive(Debug)]
struct Tunnel {
    tcp: TcpStream,
    buffers: ureq::unversioned::transport::LazyBuffers,
}

impl Tunnel {
    fn failed(e: io::Error, timeout: &ureq::unversioned::transport::NextTimeout) -> ureq::Error {
        if waited(&e) {
            ureq::Error::Timeout(timeout.reason)
        } else {
            e.into()
        }
    }
}

impl ureq::unversioned::transport::Transport for Tunnel {
    fn buffers(&mut self) -> &mut dyn ureq::unversioned::transport::Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: ureq::unversioned::transport::NextTimeout) -> Result<(), ureq::Error> {
        use ureq::unversioned::transport::Buffers;
        let _ = self.tcp.set_write_timeout(timeout.not_zero().map(|t| *t));
        let output = &self.buffers.output()[..amount];
        self.tcp.write_all(output).map_err(|e| Tunnel::failed(e, &timeout))
    }

    fn await_input(&mut self, timeout: ureq::unversioned::transport::NextTimeout) -> Result<bool, ureq::Error> {
        use ureq::unversioned::transport::Buffers;
        let _ = self.tcp.set_read_timeout(timeout.not_zero().map(|t| *t));
        let n = self.tcp.read(self.buffers.input_append_buf()).map_err(|e| Tunnel::failed(e, &timeout))?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }

    fn is_open(&mut self) -> bool {
        false
    }
}
