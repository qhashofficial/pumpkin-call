//! As much of HTTP/1.1 as the server needs. A connection carries one request and is closed after
//! the answer, so nothing sent with one request can be taken for the next.

use std::io::{self, Read, Write};

use serde_json::Value;

/// Bytes of a body. A call with every argument at its longest is smaller.
const MAX_BODY: usize = 8 * 1024;
/// Bytes of the request line and the headers.
const MAX_HEAD: usize = 16 * 1024;

pub struct Request {
    pub method: String,
    /// Without the query.
    pub path: String,
    /// The names are in lower case.
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// Reads one request, or says with which status to refuse it.
    pub fn read(mut input: impl Read) -> Result<Self, u16> {
        let mut head = Vec::new();
        let end = loop {
            if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
                break end;
            }
            if head.len() > MAX_HEAD {
                return Err(431);
            }
            read_more(&mut input, &mut head)?;
        };
        let mut body = head.split_off(end + 4);
        let mut request = Self::parse(&head[..end]).ok_or(400_u16)?;
        // Every client sends the length, and so does a proxy that reads the body first.
        if request.header("transfer-encoding").is_some() {
            return Err(411);
        }
        let length = request.header("content-length").unwrap_or("0");
        if length.is_empty() || !length.bytes().all(|b| b.is_ascii_digit()) {
            return Err(400);
        }
        let length = length.parse().unwrap_or(usize::MAX);
        if length > MAX_BODY {
            return Err(413);
        }
        while body.len() < length {
            read_more(&mut input, &mut body)?;
        }
        body.truncate(length);
        request.body = body;
        Ok(request)
    }

    fn parse(head: &[u8]) -> Option<Self> {
        let mut lines = str::from_utf8(head).ok()?.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target) = (first.next()?, first.next()?);
        if !first.next()?.starts_with("HTTP/1.") || first.next().is_some() {
            return None;
        }
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in lines {
            let (name, value) = line.split_once(':')?;
            let name = name.to_ascii_lowercase();
            let token = |b: u8| b.is_ascii_graphic();
            let twice = name == "content-length" && headers.iter().any(|(n, _)| *n == name);
            if name.is_empty() || !name.bytes().all(token) || twice {
                return None;
            }
            headers.push((name, value.trim().to_string()));
        }
        Some(Self {
            method: method.to_string(),
            path: target.split('?').next()?.to_string(),
            headers,
            body: Vec::new(),
        })
    }

    /// The first header with this name in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }
}

/// Appends what comes next. A client that is too slow or gone gets 408.
fn read_more(input: &mut impl Read, buffer: &mut Vec<u8>) -> Result<(), u16> {
    let mut chunk = [0; 4096];
    match input.read(&mut chunk) {
        Ok(0) | Err(_) => Err(408),
        Ok(n) => {
            buffer.extend_from_slice(&chunk[..n]);
            Ok(())
        }
    }
}

pub struct Response {
    pub status: u16,
    kind: &'static str,
    /// More headers, each with its line end.
    headers: &'static str,
    pub body: String,
}

impl Response {
    pub const fn empty(status: u16) -> Self {
        Self::text(status, String::new())
    }

    pub const fn text(status: u16, body: String) -> Self {
        Self {
            status,
            kind: "text/plain; charset=utf-8",
            headers: "",
            body,
        }
    }

    pub fn json(status: u16, body: &Value) -> Self {
        Self {
            status,
            kind: "application/json",
            headers: "",
            body: body.to_string(),
        }
    }

    pub const fn with(mut self, headers: &'static str) -> Self {
        self.headers = headers;
        self
    }

    pub fn write(&self, mut output: impl Write) -> io::Result<()> {
        let (status, length) = (self.status, self.body.len());
        let text = format!(
            "HTTP/1.1 {status} \r\nConnection: close\r\n{}Content-Type: {}\r\nContent-Length: {length}\r\n\r\n{}",
            self.headers, self.kind, self.body
        );
        output.write_all(text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives its text one byte at a time.
    struct Slow<'a>(&'a [u8]);

    impl Read for Slow<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(1);
            buffer[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn a_request_is_read_however_it_arrives() -> Result<(), u16> {
        let text = b"POST /v1?a=b HTTP/1.1\r\nHost: x\r\nMcp-Name:  fires \r\nContent-Length: 4\r\n\r\nbodyGET / HTTP/1.1\r\n\r\n";
        for request in [Request::read(&text[..])?, Request::read(Slow(text))?] {
            assert_eq!((&*request.method, &*request.path), ("POST", "/v1"));
            assert_eq!(request.header("mcp-name"), Some("fires"));
            assert_eq!(request.header("origin"), None);
            assert_eq!(request.body, b"body");
        }
        Ok(())
    }

    #[test]
    fn a_bad_request_is_refused() {
        let long = "x".repeat(2 * MAX_HEAD);
        for (text, status) in [
            ("", 408),
            ("GET / HTTP/1.1\r\n", 408),
            ("POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nfour", 408),
            ("GET /\r\n\r\n", 400),
            ("GET / HTTP/2\r\n\r\n", 400),
            ("GET / a HTTP/1.1\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nno colon\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nContent-Length : 5\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\n folded: a\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: +5\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length:\r\n\r\n", 400),
            (
                "POST / HTTP/1.1\r\nContent-Length: 4\r\ncontent-length: 5\r\n\r\n",
                400,
            ),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n", 411),
            ("POST / HTTP/1.1\r\nContent-Length: 8193\r\n\r\n", 413),
            (
                "POST / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n",
                413,
            ),
            (&format!("GET / HTTP/1.1\r\na: {long}\r\n\r\n"), 431),
        ] {
            let refused = Request::read(text.as_bytes()).err();
            assert_eq!(refused, Some(status), "{text:.60}");
        }
    }

    #[test]
    fn an_answer_says_how_long_it_is() -> io::Result<()> {
        let written = |response: Response| -> io::Result<String> {
            let mut out = Vec::new();
            response.write(&mut out)?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        assert_eq!(
            written(Response::json(200, &Value::from("ż")))?,
            "HTTP/1.1 200 \r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 4\r\n\r\n\"ż\""
        );
        assert_eq!(
            written(Response::empty(405).with("Allow: POST\r\n"))?,
            "HTTP/1.1 405 \r\nConnection: close\r\nAllow: POST\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 0\r\n\r\n"
        );
        Ok(())
    }
}
