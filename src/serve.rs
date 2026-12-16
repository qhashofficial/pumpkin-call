//! The public server: what each address answers, and the graphs behind it.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{io, thread};

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::graph::sha256;
use crate::http::{Request, Response};
use crate::listen::Listener;
use crate::live::{Live, View};
use crate::{endpoint, tools};

/// Requests answered at the same time. The rest wait in the queue of the socket.
const WORKERS: usize = 16;

pub struct Server {
    live: Arc<Live>,
    /// Unix time.
    started_at: u64,
    tools_hash: String,
    /// Answered calls of each tool, in the order of the table.
    calls: Vec<AtomicU64>,
}

/// Answers requests on `address` until the process is stopped.
pub fn run(server: &Server, address: &str) -> Result<String> {
    let listener = Listener::open(address)?;
    // The usual message can quote a query.
    panic::set_hook(Box::new(|info| {
        let place = info.location().map(ToString::to_string);
        log(&format!("panic at {}", place.unwrap_or_default()));
    }));
    log(&format!(
        "listening on {address}\n{}",
        server.live.index.list()
    ));
    thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    server.serve_one(&listener);
                }
            });
        }
    });
    Ok(String::new())
}

#[expect(
    clippy::print_stderr,
    reason = "the journal of a service is its stderr"
)]
fn log(text: &str) {
    eprintln!("{}", text.trim_end());
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

impl Server {
    pub fn new(data: &Path, releases: usize) -> Result<Self> {
        let live = Live::load(data, releases)?;
        Ok(Self {
            live: Arc::new(live),
            started_at: now(),
            tools_hash: sha256(tools::list().to_string().as_bytes()),
            calls: tools::TOOLS.iter().map(|_| AtomicU64::new(0)).collect(),
        })
    }

    fn serve_one(&self, listener: &Listener) {
        let Ok(mut connection) = listener.accept() else {
            // Out of file descriptors, for example. Trying again at once would only burn time.
            thread::sleep(Duration::from_millis(50));
            return;
        };
        let request = Request::read(&mut connection);
        let refused = request.is_err();
        let answer = AssertUnwindSafe(|| match request {
            Ok(request) => self.answer(&request),
            Err(status) => Response::empty(status),
        });
        let response = panic::catch_unwind(answer).unwrap_or(Response::empty(500));
        if response.write(&mut connection).is_ok() && refused {
            // Closing with unread bytes would take the answer away from the client.
            let rest = &mut io::Read::take(connection, 64 * 1024);
            let _ = io::copy(rest, &mut io::sink());
        }
    }

    fn answer(&self, request: &Request) -> Response {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/healthz") => Response::text(200, "ok\n".into()),
            // Any web page may show this.
            ("GET", "/status.json") => Response::json(200, &self.status())
                .with("Access-Control-Allow-Origin: *\r\nCache-Control: public, max-age=5\r\n"),
            // Browsers send this header with every POST, and programs do not send it.
            ("POST", "/v1" | "/v1/nodocs") if request.header("origin").is_some() => {
                Response::text(403, "web pages get no answer here\n".into())
            }
            ("POST", "/v1") => self.mcp(request, true),
            ("POST", "/v1/nodocs") => self.mcp(request, false),
            (_, "/v1" | "/v1/nodocs") => Response::empty(405).with("Allow: POST\r\n"),
            _ => Response::empty(404),
        }
    }

    fn mcp(&self, request: &Request, docs: bool) -> Response {
        let live = Arc::clone(&self.live);
        let response = endpoint::answer(&View { live, docs }, request);
        if response.status == 200
            && let Ok(message) = serde_json::from_slice::<Value>(&request.body)
            && message["method"] == "tools/call"
        {
            for (tool, calls) in tools::TOOLS.iter().zip(&self.calls) {
                if message["params"]["name"] == tool.name {
                    calls.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        response
    }

    /// What the server says about itself.
    fn status(&self) -> Value {
        let live = Arc::clone(&self.live);
        let refs = live.index.versions().map(|(name, graph)| {
            json!({
                "name": name,
                "commit": graph.commit,
                "commit_date": graph.commit_date,
                "sha256": graph.sha256,
            })
        });
        let calls = tools::TOOLS.iter().zip(&self.calls);
        let calls: Map<String, Value> = calls
            .map(|(tool, calls)| (tool.name.into(), calls.load(Ordering::Relaxed).into()))
            .collect();
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "started_at": self.started_at,
            "schema": live.index.schema,
            "refs": refs.collect::<Vec<_>>(),
            "indexed_at": live.index.master.indexed_at,
            "calls": calls,
            "tools_hash": self.tools_hash,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use anyhow::Context;

    use super::*;
    use crate::tests::Sandbox;

    const ASK: [&str; 2] = ["card", "PlayerInteractEvent"];

    /// Three releases and `master`, of which a server with two releases leaves out the oldest.
    fn published() -> Result<Sandbox> {
        let sandbox = Sandbox::new()?;
        for tag in ["1.0.0", "1.1.0", "1.2.0"] {
            sandbox.git(&["tag", tag])?;
            commit(&sandbox, tag)?;
        }
        Ok(sandbox)
    }

    /// Adds a commit to `master` and puts it in the data directory.
    fn commit(sandbox: &Sandbox, name: &str) -> Result<String> {
        fs::write(
            sandbox.path("pumpkin/crates/pumpkin-core/src/lib.rs"),
            format!("// {name}\n"),
        )?;
        let commit = sandbox.commit(name)?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        Ok(commit)
    }

    fn server(sandbox: &Sandbox) -> Result<Server> {
        Server::new(&sandbox.path("data"), 2)
    }

    fn send(server: &Server, text: &str) -> Result<Response> {
        let request = Request::read(text.as_bytes()).ok().context("a request")?;
        Ok(server.answer(&request))
    }

    fn post(path: &str, tool: &str, arguments: &Value) -> String {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        });
        let body = body.to_string();
        format!(
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    /// The text of the answer and whether it is an error.
    fn call(server: &Server, path: &str, tool: &str, arguments: &Value) -> Result<(String, bool)> {
        let response = send(server, &post(path, tool, arguments))?;
        let reply: Value = serde_json::from_str(&response.body)?;
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().context("a text")?;
        Ok((text.into(), result["isError"] == true))
    }

    #[test]
    fn an_answer_is_the_one_of_the_command_line() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        for (path, docs) in [("/v1", &[][..]), ("/v1/nodocs", &["--no-docs"])] {
            for (arguments, version) in [
                (json!({ "query": ASK[1] }), "master"),
                (json!({ "query": ASK[1], "ref": "1.1.0" }), "1.1.0"),
            ] {
                let line = [&ASK[..], &["--data", "../data", "--ref", version], docs].concat();
                let expected = sandbox.run("elsewhere", &line)?;
                assert_eq!(expected.contains("///"), docs.is_empty(), "{expected}");
                let answer = call(&server, path, ASK[0], &arguments)?;
                assert_eq!(answer, (expected, false));
            }
        }
        let known = "is not a version pumpkin-codegraph has here: master, 1.2.0, 1.1.0";
        for unknown in ["1.0.0", "local", "HEAD"] {
            let arguments = json!({ "query": ASK[1], "ref": unknown });
            let answer = call(&server, "/v1", ASK[0], &arguments)?;
            assert_eq!(answer, (format!("`{unknown}` {known}"), true));
        }
        Ok(())
    }

    #[test]
    fn only_the_four_addresses_are_answered() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        let refs = post("/v1", "refs", &json!({}));
        for (request, status) in [
            (refs.as_str(), 200),
            (
                &refs.replacen("\r\n", "\r\nOrigin: https://example.com\r\n", 1),
                403,
            ),
            (&refs.replacen("\r\n", "\r\norigin: null\r\n", 1), 403),
            ("GET /v1 HTTP/1.1\r\n\r\n", 405),
            ("DELETE /v1/nodocs HTTP/1.1\r\n\r\n", 405),
            ("GET /healthz HTTP/1.1\r\n\r\n", 200),
            ("GET /status.json HTTP/1.1\r\n\r\n", 200),
            ("POST /status.json HTTP/1.1\r\n\r\n", 404),
            ("GET / HTTP/1.1\r\n\r\n", 404),
            ("POST /v2 HTTP/1.1\r\n\r\n", 404),
            ("GET /../data/index.json HTTP/1.1\r\n\r\n", 404),
        ] {
            assert_eq!(send(&server, request)?.status, status, "{request}");
        }
        Ok(())
    }

    #[test]
    fn a_web_page_can_read_the_status_and_nothing_else() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        let from_page = |request: &str| -> Result<String> {
            let origin = "\r\nOrigin: https://example.com\r\n";
            let mut answer = Vec::new();
            send(&server, &request.replacen("\r\n", origin, 1))?.write(&mut answer)?;
            Ok(String::from_utf8(answer)?)
        };
        let status = from_page("GET /status.json HTTP/1.1\r\n\r\n")?;
        assert!(status.starts_with("HTTP/1.1 200 "), "{status}");
        for header in [
            "\r\nAccess-Control-Allow-Origin: *\r\n",
            "\r\nCache-Control: public, max-age=5\r\n",
        ] {
            assert!(status.contains(header), "{status}");
        }
        for path in ["/v1", "/v1/nodocs"] {
            let answer = from_page(&post(path, "refs", &json!({})))?;
            assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
            assert!(!answer.contains("Access-Control"), "{answer}");
        }
        Ok(())
    }

    #[test]
    fn the_status_names_the_graphs_and_counts_the_calls() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        call(&server, "/v1", "refs", &json!({}))?;
        call(&server, "/v1/nodocs", "refs", &json!({}))?;
        call(&server, "/v1", "card", &json!({}))?;
        send(&server, &post("/v1", "nothing", &json!({})))?;

        let status = send(&server, "GET /status.json HTTP/1.1\r\n\r\n")?;
        let status: Value = serde_json::from_str(&status.body)?;
        let index: Value =
            serde_json::from_str(&fs::read_to_string(sandbox.path("data/index.json"))?)?;
        let graph = |name: &str, entry: &Value| {
            json!({
                "name": name,
                "commit": entry["commit"],
                "commit_date": entry["commit_date"],
                "sha256": entry["sha256"],
            })
        };
        assert_eq!(
            status["refs"],
            json!([
                graph("master", &index["master"]),
                graph("1.2.0", &index["releases"][2]),
                graph("1.1.0", &index["releases"][1]),
            ])
        );
        assert_eq!(status["indexed_at"], index["master"]["indexed_at"]);
        assert_eq!(status["schema"], index["schema"]);
        assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
        assert!(now() - status["started_at"].as_u64().context("a time")? < 60);
        let tools = serde_json::to_vec(&tools::list())?;
        assert_eq!(status["tools_hash"], sha256(&tools));
        let calls = status["calls"].as_object().context("calls")?;
        assert_eq!(calls.len(), 12);
        assert_eq!((&calls["refs"], &calls["card"]), (&json!(2), &json!(1)));
        assert_eq!(calls["search"], 0);
        Ok(())
    }

    fn talk(mut socket: impl Read + Write, text: &str) -> Result<String> {
        socket.write_all(text.as_bytes())?;
        let mut answer = String::new();
        socket.read_to_string(&mut answer)?;
        Ok(answer)
    }

    #[test]
    fn a_connection_gets_one_answer() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        let tcp = TcpListener::bind("127.0.0.1:0")?;
        let address = tcp.local_addr()?;
        let listener = Listener::Tcp(tcp);
        let ask = |text: &str| -> Result<String> {
            thread::scope(|scope| {
                scope.spawn(|| server.serve_one(&listener));
                talk(TcpStream::connect(address)?, text)
            })
        };
        let health = "GET /healthz HTTP/1.1\r\n\r\n";
        let answer = ask(&health.repeat(2))?;
        assert!(answer.starts_with("HTTP/1.1 200 \r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\nok\n"), "{answer}");
        let large = format!(
            "POST /v1 HTTP/1.1\r\nContent-Length: 9000\r\n\r\n{}",
            "x".repeat(9000)
        );
        assert!(ask(&large)?.starts_with("HTTP/1.1 413 "));
        Ok(())
    }
}
