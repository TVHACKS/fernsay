//! Where a model server is, and one HTTP request to it. Plain HTTP stays inside your own network; everything else uses HTTPS.
use serde_json::Value;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const LARGEST: usize = 8 << 20; // some services list hundreds of models

#[derive(Clone, Debug)]
pub struct Place {
    pub host: String,
    pub port: u16,
    /// What comes before "/models" and "/chat/completions".
    pub path: String,
    addr: SocketAddr,
    /// In your own network, over a VPN, or on this device.
    pub home: bool,
    secure: bool,
}

pub fn bad(m: &str) -> Error {
    Error::new(ErrorKind::InvalidData, m.to_string())
}

/// Addresses that the internet does not route, and those that VPNs like Tailscale use.
fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || (a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(four) => private(four.into()),
            None => a.is_loopback() || a.segments()[0] & 0xFE00 == 0xFC00 || a.segments()[0] & 0xFFC0 == 0xFE80,
        },
    }
}

impl Place {
    /// Reads an address the way people type it. `own` is Fernsay's server program, which listens on port 8770.
    /// Without "http://" or "https://" it is HTTP at home and HTTPS anywhere else. Net.java follows the same rules.
    pub fn new(typed: &str, own: bool) -> Result<Place> {
        let t = typed.trim();
        let low = t.to_lowercase();
        let (secure, rest) = if low.starts_with("https://") { (Some(true), &t[8..]) } else if low.starts_with("http://") { (Some(false), &t[7..]) } else { (None, t) };
        let rest = rest.split(['?', '#']).next().unwrap_or("");
        let (name, path) = rest.split_once('/').map_or((rest, String::new()), |(n, p)| (n, format!("/{p}")));
        if name.is_empty() || !rest.is_ascii() || rest.contains(|c: char| c.is_whitespace() || c.is_control() || c == '@' || c == '\\') {
            return Err(bad("address"));
        }
        let path = path.trim_end_matches('/').trim_end_matches("/chat/completions").trim_end_matches("/models").trim_end_matches('/');
        let path = if own { "" } else if path.is_empty() { "/v1" } else { path }.to_string();
        let (host, port) = match name.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') || h.ends_with(']') => (h, Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| bad("address"))?)),
            _ => (name, None),
        };
        let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        let find = |port: u16| -> Result<(SocketAddr, bool)> {
            let all: Vec<SocketAddr> = (host.as_str(), port).to_socket_addrs().map_err(|_| bad("address"))?.collect();
            let home = all.iter().all(|a| private(a.ip()));
            all.into_iter().min_by_key(SocketAddr::is_ipv6).map(|a| (a, home)).ok_or_else(|| bad("address"))
        };
        let (mut addr, home) = find(port.unwrap_or(80))?;
        let secure = secure.unwrap_or(!home);
        if !secure && !home {
            return Err(bad("not safe"));
        }
        let port = port.unwrap_or(if secure { 443 } else if own { 8770 } else { 80 });
        addr.set_port(port);
        Ok(Place { host, port, path, addr, home, secure })
    }

    /// The model server that this app runs itself.
    pub fn here(addr: SocketAddr) -> Place {
        Place { host: addr.ip().to_string(), port: addr.port(), path: "/v1".into(), addr, home: true, secure: false }
    }
}

/// Sends `body` as JSON, or only asks when there is none. Anything but status 200 is an error that starts with "status".
pub fn ask(to: &Place, path: &str, key: &str, body: Option<&Value>, limit: Duration) -> Result<Value> {
    if key.contains(|c: char| c.is_control() || !c.is_ascii()) {
        return Err(bad("key"));
    }
    let (path, body) = (format!("{}{path}", to.path), body.map(Value::to_string));
    let until = Instant::now() + limit;
    let (status, reply) = if to.secure { secure(to, &path, key, body.as_deref(), until)? } else { plain(to, &path, key, body.as_deref(), until)? };
    let v = serde_json::from_slice::<Value>(&reply);
    if status != 200 {
        // Most servers say what is wrong in "error", as text or with a "message".
        let v = v.unwrap_or_default();
        let why: String = v["error"]["message"].as_str().or(v["error"].as_str()).or(v["message"].as_str()).unwrap_or("").chars().take(200).collect();
        return Err(bad(format!("status {status} {why}").trim_end()));
    }
    v.map_err(|_| bad("not JSON"))
}

fn plain(to: &Place, path: &str, key: &str, body: Option<&str>, until: Instant) -> Result<(u16, Vec<u8>)> {
    let mut s = TcpStream::connect_timeout(&to.addr, Duration::from_millis(300))?;
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(1)))?;
    let host = if to.host.contains(':') { format!("[{}]", to.host) } else { to.host.clone() };
    let mut head = format!("{} {path} HTTP/1.1\r\nHost: {host}:{}\r\nAccept: application/json\r\nConnection: close\r\n", if body.is_some() { "POST" } else { "GET" }, to.port);
    if !key.is_empty() {
        head += &format!("Authorization: Bearer {key}\r\n");
    }
    if let Some(b) = body {
        head += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len());
    }
    s.write_all((head + "\r\n" + body.unwrap_or("")).as_bytes())?;
    let (mut raw, mut buf) = (Vec::new(), [0u8; 8192]);
    loop {
        let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(ErrorKind::TimedOut)?;
        s.set_read_timeout(Some(left))?;
        match s.read(&mut buf)? {
            0 => break,
            n => raw.extend_from_slice(&buf[..n]),
        }
        if raw.len() > LARGEST {
            return Err(bad("reply too large"));
        }
    }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| bad("no reply"))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| bad("no reply"))?;
    let rest = &raw[split + 4..];
    let parts = head.lines().any(|l| l.strip_prefix("transfer-encoding:").is_some_and(|v| v.trim().ends_with("chunked")));
    Ok((status, if parts { joined(rest)? } else { rest.to_vec() }))
}

/// Puts a reply together that came in parts, each with its size before it.
fn joined(mut rest: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = rest.windows(2).position(|w| w == b"\r\n").ok_or_else(|| bad("cut off"))?;
        let size = String::from_utf8_lossy(&rest[..end]);
        let n = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16).map_err(|_| bad("cut off"))?;
        if n == 0 {
            return Ok(out);
        }
        let from = end + 2;
        let to = from.checked_add(n).filter(|to| to + 2 <= rest.len()).ok_or_else(|| bad("cut off"))?;
        out.extend_from_slice(&rest[from..to]);
        rest = &rest[to + 2..];
    }
}

#[cfg(not(windows))]
fn secure(_: &Place, _: &str, _: &str, _: Option<&str>, _: Instant) -> Result<(u16, Vec<u8>)> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(windows)]
fn secure(to: &Place, path: &str, key: &str, body: Option<&str>, until: Instant) -> Result<(u16, Vec<u8>)> {
    let mut head = String::from("Accept: application/json\r\n");
    if !key.is_empty() {
        head += &format!("Authorization: Bearer {key}\r\n");
    }
    if body.is_some() {
        head += "Content-Type: application/json\r\n";
    }
    let mut out = Vec::new();
    // The key must not follow a redirect to another address.
    let status = https::request(&to.host, to.port, path, &head, body, false, until, |_, part| {
        out.extend_from_slice(part);
        if out.len() > LARGEST { Err(bad("reply too large")) } else { Ok(()) }
    })?;
    Ok((status, out))
}

/// HTTPS as Windows does it, with its own certificates and proxy settings.
#[cfg(windows)]
pub mod https {
    use super::*;
    use crate::app::wide;
    use std::{ffi::c_void, ptr::{null, null_mut}, sync::OnceLock};
    use windows_sys::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn open(h: *mut c_void) -> Result<Handle> {
        if h.is_null() { Err(Error::last_os_error()) } else { Ok(Handle(h)) }
    }

    fn done(ok: i32) -> Result<()> {
        if ok == 0 { Err(Error::last_os_error()) } else { Ok(()) }
    }

    /// One request. `take` gets the status and each piece of the reply. No answer for 30 s, or none by `until`, is an error.
    #[allow(clippy::too_many_arguments)]
    pub fn request(host: &str, port: u16, path: &str, head: &str, body: Option<&str>, follow: bool, until: Instant, mut take: impl FnMut(u16, &[u8]) -> Result<()>) -> Result<u16> {
        // One session for all requests keeps connections open, so a second request skips the handshake.
        static SESSION: OnceLock<usize> = OnceLock::new();
        let left = || until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).map(|d| d.as_millis().clamp(1, 30_000) as i32).ok_or(Error::from(ErrorKind::TimedOut));
        unsafe {
            let session = *SESSION.get_or_init(|| WinHttpOpen(wide("Fernsay").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) as usize);
            let to = open(WinHttpConnect(session as _, wide(host).as_ptr(), port, 0))?;
            let ask = open(WinHttpOpenRequest(to.0, wide(if body.is_some() { "POST" } else { "GET" }).as_ptr(), wide(path).as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
            if !follow {
                let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
                done(WinHttpSetOption(ask.0, WINHTTP_OPTION_REDIRECT_POLICY, &never as *const u32 as _, 4))?;
            }
            let wait = left()?;
            done(WinHttpSetTimeouts(ask.0, wait.min(5000), wait.min(5000), wait, wait))?;
            let (head, body) = (wide(head), body.unwrap_or("").as_bytes());
            done(WinHttpSendRequest(ask.0, head.as_ptr(), u32::MAX, body.as_ptr() as _, body.len() as u32, body.len() as u32, 0))?;
            done(WinHttpReceiveResponse(ask.0, null_mut()))?;
            let (mut status, mut size) = (0u32, 4u32);
            done(WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut status as *mut u32 as _, &mut size, null_mut()))?;
            let mut buf = vec![0u8; 1 << 16];
            loop {
                left()?;
                let mut n = 0;
                done(WinHttpReadData(ask.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n))?;
                if n == 0 {
                    return Ok(status as u16);
                }
                take(status as u16, &buf[..n as usize])?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_the_way_people_type_them() {
        let own = |t| Place::new(t, true).map(|p| format!("{}:{}{} {}", p.host, p.port, p.path, p.secure));
        assert_eq!(own(" 127.0.0.1 ").unwrap(), "127.0.0.1:8770 false");
        assert_eq!(own("http://127.0.0.1:9/").unwrap(), "127.0.0.1:9 false");
        let any = |t| Place::new(t, false).map(|p| format!("{}:{}{} {} {}", p.host, p.port, p.path, p.secure, p.home)).map_err(|e| e.to_string());
        for (typed, means) in [
            ("192.168.1.20:11434", "192.168.1.20:11434/v1 false true"),
            ("http://10.0.0.2:1234/v1/", "10.0.0.2:1234/v1 false true"),
            ("HTTP://localhost:8080/v1/chat/completions", "localhost:8080/v1 false true"),
            ("100.101.102.103:8000", "100.101.102.103:8000/v1 false true"),
            ("[fd00::5]:8000", "fd00::5:8000/v1 false true"),
            ("https://192.168.1.20", "192.168.1.20:443/v1 true true"),
            ("8.8.8.8", "8.8.8.8:443/v1 true false"),
            ("https://8.8.8.8/api/v1", "8.8.8.8:443/api/v1 true false"),
            ("https://8.8.8.8/v1beta/openai/models", "8.8.8.8:443/v1beta/openai true false"),
        ] {
            assert_eq!(any(typed).as_deref(), Ok(means), "{typed}");
        }
        assert_eq!(any("http://8.8.8.8:8000").unwrap_err(), "not safe");
        assert_eq!(any("http://100.128.0.1").unwrap_err(), "not safe");
        for typed in ["", "not an address", "::what::", "a@127.0.0.1", "127.0.0.1:0", "127.0.0.1:99999", "http://", "127.0.0.1\r\nX: y"] {
            assert_eq!(any(typed).unwrap_err(), "address", "{typed}");
        }
    }

    #[test]
    fn puts_a_reply_in_parts_together() {
        assert_eq!(joined(b"5\r\nhello\r\n3;x=y\r\n yo\r\n0\r\n\r\n").unwrap(), b"hello yo");
        for broken in [&b"5\r\nhel"[..], b"zz\r\nhello\r\n", b"", b"ffffffffffffffff\r\nx\r\n", b"5\r\nhello\r\n"] {
            assert!(joined(broken).is_err());
        }
    }
}
