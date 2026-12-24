//! The little of HTTP/1.1 a preview needs: one request a connection, on
//! this computer's own address only.
//!
//! Who may ask: whoever has the address `flashtex preview` printed. It has
//! 128 random bits in it, so another program or another user of the machine
//! cannot guess it, and a request must also name this computer (`Host:`),
//! so a web page whose name was made to point here is refused.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub struct Request {
    pub method: String,
    /// Without the query, not decoded: what this server hands out has
    /// nothing to decode in it.
    pub path: String,
    query: String,
    pub host: String,
}

impl Request {
    /// Reads one request's head; `None` for what is not one.
    pub fn read(s: &mut TcpStream) -> Option<Request> {
        s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
        let mut head = Vec::new();
        let mut buf = [0u8; 2048];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            if head.len() > 32 * 1024 {
                return None;
            }
            match s.read(&mut buf) {
                Ok(n) if n > 0 => head.extend_from_slice(&buf[..n]),
                _ => return None,
            }
        }
        Request::parse(std::str::from_utf8(&head).ok()?)
    }

    fn parse(head: &str) -> Option<Request> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target) = (first.next()?, first.next()?);
        if !first.next()?.starts_with("HTTP/1.") || !target.starts_with('/') {
            return None;
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let host = lines
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default();
        Some(Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            host,
        })
    }

    /// The request names this computer (any port: `ssh -L` may use another).
    pub fn for_this_computer(&self) -> bool {
        let name = match self.host.rsplit_once(':') {
            Some((n, port)) if port.bytes().all(|b| b.is_ascii_digit()) => n,
            _ => &self.host,
        };
        ["localhost", "127.0.0.1", "[::1]"]
            .iter()
            .any(|h| name.eq_ignore_ascii_case(h))
    }

    /// A number of the query.
    pub fn number(&self, key: &str) -> Option<f64> {
        self.query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.parse().ok())
            .filter(|v: &f64| v.is_finite())
    }
}

pub fn reply(s: &mut TcpStream, status: &str, kind: &str, more: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Connection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n{more}\r\n",
        body.len()
    );
    let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
    let _ = s
        .write_all(head.as_bytes())
        .and_then(|()| s.write_all(body));
}

/// Bits nobody outside this process can tell: `RandomState` is keyed by the
/// system's random numbers.
pub fn secret() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..2u8)
        .map(|n| format!("{:016x}", RandomState::new().hash_one(n)))
        .collect()
}

/// Whether two secrets are the same, in a time that does not say how much is.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(host: &str) -> Request {
        Request::parse(&format!(
            "GET /k/page?x=1.5&y=no&page=3 HTTP/1.1\r\nhost: {host}\r\nAccept: */*\r\n\r\n"
        ))
        .unwrap()
    }

    #[test]
    fn a_request_is_read() {
        let r = asked("localhost:4000");
        assert_eq!((&*r.method, &*r.path), ("GET", "/k/page"));
        assert_eq!(r.number("x"), Some(1.5));
        assert_eq!(r.number("page"), Some(3.0));
        assert_eq!(r.number("y"), None);
        assert_eq!(r.number("z"), None);
        assert!(Request::parse("GET http://other/ HTTP/1.1\r\n\r\n").is_none());
        assert!(Request::parse("nonsense").is_none());
    }

    #[test]
    fn only_this_computers_names_are_answered() {
        for h in [
            "localhost:4000",
            "127.0.0.1:81",
            "LOCALHOST",
            "[::1]:9",
            "[::1]",
        ] {
            assert!(asked(h).for_this_computer(), "{h}");
        }
        for h in [
            "evil.example:4000",
            "localhost.evil.example",
            "",
            "127.0.0.1.evil.example:80",
            "192.168.1.5:80",
        ] {
            assert!(!asked(h).for_this_computer(), "{h}");
        }
    }

    #[test]
    fn secrets_are_long_and_differ() {
        let (a, b) = (secret(), secret());
        assert_eq!(a.len(), 32);
        assert!(a != b && same(&a, &a) && !same(&a, &b) && !same(&a, &a[1..]));
    }
}
