//! JSON-RPC over stdin and stdout, as the Language Server Protocol frames it.

use flashtex_display_list::json::{obj, s, Json};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// No message is this long: a length beyond it is no length.
const MOST: usize = 256 << 20;

/// The next message; `None` at the end of the input (or of its sense).
pub fn read(r: &mut impl BufRead) -> Option<Json> {
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse::<usize>().ok();
                }
            }
        }
        let mut body = vec![0; length.filter(|n| *n <= MOST)?];
        r.read_exact(&mut body).ok()?;
        // (what is no JSON is not answered: there is no id to answer to)
        if let Some(j) = std::str::from_utf8(&body)
            .ok()
            .and_then(|t| Json::parse(t).ok())
        {
            return Some(j);
        }
    }
}

/// What writes to the editor, from any thread.
#[derive(Clone)]
pub struct Out {
    to: Arc<Mutex<Box<dyn Write + Send>>>,
    asked: Arc<AtomicI64>,
}

impl Out {
    pub fn new(to: Box<dyn Write + Send>) -> Out {
        Out {
            to: Arc::new(Mutex::new(to)),
            asked: Arc::default(),
        }
    }

    fn send(&self, j: Json) {
        let body = j.to_string();
        let mut to = self.to.lock().unwrap_or_else(|e| e.into_inner());
        // (an editor that went is noticed where its messages are read)
        let _ =
            write!(to, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| to.flush());
    }

    pub fn answer(&self, id: &Json, result: Json) {
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("id", id.clone()),
            ("result", result),
        ]));
    }

    pub fn refuse(&self, id: &Json, code: i64, why: &str) {
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("id", id.clone()),
            (
                "error",
                obj([("code", Json::Int(code)), ("message", s(why))]),
            ),
        ]));
    }

    pub fn notify(&self, method: &str, params: Json) {
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("method", s(method)),
            ("params", params),
        ]));
    }

    /// Asks the editor for something; what it answers is not waited for.
    pub fn ask(&self, method: &str, params: Json) {
        let id = self.asked.fetch_add(1, Ordering::SeqCst);
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("id", s(format!("flashtex-{id}"))),
            ("method", s(method)),
            ("params", params),
        ]));
    }

    /// Shows the person a line (`level`: 1 an error, 2 a warning, 3 news).
    pub fn say(&self, level: i64, text: &str) {
        let params = obj([("type", Json::Int(level)), ("message", s(text))]);
        self.notify("window/showMessage", params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_read_by_their_length() {
        let a = r#"{"id":1,"text":"é\r\n"}"#;
        let b = r#"{"id":2}"#;
        let mut t = format!("Content-Length: {}\r\n\r\n{a}", a.len());
        t.push_str("content-length: 3\r\nContent-Type: x\r\n\r\n{,}");
        t.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len()));
        let mut r = t.as_bytes();
        assert_eq!(read(&mut r).unwrap().str_field("text"), Some("é\r\n"));
        assert_eq!(read(&mut r).unwrap().int_field("id"), Some(2));
        assert_eq!(read(&mut r), None);
        assert_eq!(
            read(&mut "Content-Length: 99999999999\r\n\r\n".as_bytes()),
            None
        );
    }
}
