//! The public server: what each address answers, and the graphs behind it.

use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io, thread};

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::data::{DataError, hex};
use crate::graph::sha256;
use crate::http::{Request, Response};
use crate::listen::Listener;
use crate::live::{Live, View};
use crate::{endpoint, tools};

/// Requests answered at the same time. The rest wait in the queue of the socket.
const WORKERS: usize = 16;
/// How often the server looks for new data.
const REFRESH: Duration = Duration::from_secs(30);
/// Seconds after which a graph of `master` is too old if Pumpkin has newer commits.
const WEEK: u64 = 7 * 24 * 60 * 60;

pub struct Server {
    data: PathBuf,
    releases: usize,
    upstream: Option<PathBuf>,
    /// When the graph of `master` was last seen to be the newest.
    newest_at: AtomicU64,
    live: RwLock<Arc<Live>>,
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
        server.live().index.list()
    ));
    thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    server.serve_one(&listener);
                }
            });
        }
        let mut last = String::new();
        loop {
            thread::sleep(REFRESH);
            let news = panic::catch_unwind(AssertUnwindSafe(|| server.refresh()));
            let news = match news {
                Ok(Ok(news)) => news,
                Ok(Err(e)) => format!("the new data is not used: {e}"),
                Err(_) => "the new data is not used".into(),
            };
            if !news.is_empty() && news != last {
                log(&news);
            }
            last = news;
        }
    })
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
    pub fn new(data: PathBuf, releases: usize, upstream: Option<PathBuf>) -> Result<Self> {
        let live = Live::load(&data, releases, None)?;
        Ok(Self {
            data,
            releases,
            upstream,
            newest_at: AtomicU64::new(0),
            live: RwLock::new(Arc::new(live)),
            started_at: now(),
            tools_hash: sha256(tools::list().to_string().as_bytes()),
            calls: tools::TOOLS.iter().map(|_| AtomicU64::new(0)).collect(),
        })
    }

    fn live(&self) -> Arc<Live> {
        Arc::clone(&self.live.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Takes over the graphs in the data directory if all of them can be read, and returns the
    /// new list if there is something new.
    fn refresh(&self) -> Result<String, DataError> {
        let old = self.live();
        // Sees that the graph is the newest also while nobody asks.
        self.stale(&old);
        let new = Live::load(&self.data, self.releases, Some(&old))?;
        if new.index == old.index {
            return Ok(String::new());
        }
        let list = new.index.list();
        *self.live.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(new);
        Ok(list)
    }

    /// Whether the graph of `master` is too old to answer for it.
    fn stale(&self, live: &Live) -> bool {
        let master = &live.index.master;
        let Some(file) = &self.upstream else {
            return false;
        };
        let newest = fs::read_to_string(file).unwrap_or_default();
        if newest.trim() == master.graph.commit {
            self.newest_at.store(now(), Ordering::Relaxed);
        }
        // After a quiet week the first new commit still gets the time to be published.
        let fresh = self
            .newest_at
            .load(Ordering::Relaxed)
            .max(master.indexed_at);
        hex(newest.trim(), 40)
            && newest.trim() != master.graph.commit
            && now().saturating_sub(fresh) > WEEK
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
        let live = self.live();
        let stale = self.stale(&live);
        let response = endpoint::answer(&View { live, docs, stale }, request);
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
        let live = self.live();
        let refs = live.index.versions().map(|(name, graph)| {
            json!({
                "name": name,
                "commit": graph.commit,
                "commit_date": graph.commit_date,
                "sha256": graph.sha256,
                "call_map": graph.calls,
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
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use anyhow::Context;

    use super::*;
    use crate::data::graph_path;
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
        Server::new(sandbox.path("data"), 2, Some(sandbox.path("upstream")))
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
        let known = "is not a version pumpkin-callmap has here: master, 1.2.0, 1.1.0";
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
                "call_map": entry["calls"],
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
        assert_eq!(calls.len(), 13);
        assert_eq!((&calls["refs"], &calls["card"]), (&json!(2), &json!(1)));
        assert_eq!(calls["search"], 0);
        Ok(())
    }

    #[test]
    fn new_data_is_taken_over_only_when_it_is_whole() -> Result<()> {
        let sandbox = published()?;
        let server = server(&sandbox)?;
        let header = || -> Result<String> {
            let (answer, _) = call(&server, "/v1", ASK[0], &json!({ "query": ASK[1] }))?;
            Ok(answer.chars().take(29).collect())
        };
        assert_eq!(server.refresh()?, "", "nothing changed");
        let old = header()?;

        let new = commit(&sandbox, "second")?;
        assert_eq!(header()?, old);
        assert!(server.refresh()?.starts_with(&format!("master  {new:.12}")));
        assert_eq!(header()?, format!("pumpkin master @ {new:.12}"));

        // Nothing is served from a set with one bad graph, and the old set stays.
        let newest = commit(&sandbox, "third")?;
        let file = graph_path(&sandbox.path("data"), &newest);
        let whole = fs::read(&file)?;
        fs::write(&file, &whole[..whole.len() / 2])?;
        assert!(server.refresh().is_err());
        assert_eq!(header()?, format!("pumpkin master @ {new:.12}"));
        fs::write(&file, &whole)?;
        server.refresh()?;
        assert_eq!(header()?, format!("pumpkin master @ {newest:.12}"));

        fs::remove_file(sandbox.path("data/index.json"))?;
        assert!(server.refresh().is_err());
        assert_eq!(header()?, format!("pumpkin master @ {newest:.12}"));
        Ok(())
    }

    #[test]
    fn an_old_master_is_refused_once_pumpkin_has_moved_on() -> Result<()> {
        let sandbox = published()?;
        let ask = |age: u64, upstream: Option<&str>, version: &str| -> Result<(String, bool)> {
            let file = sandbox.path("data/index.json");
            let mut index: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
            index["master"]["indexed_at"] = (now() - age).into();
            fs::write(&file, index.to_string())?;
            let _ = fs::remove_file(sandbox.path("upstream"));
            if let Some(commit) = upstream {
                fs::write(sandbox.path("upstream"), format!("{commit}\n"))?;
            }
            let arguments = json!({ "query": ASK[1], "ref": version });
            call(&server(&sandbox)?, "/v1", ASK[0], &arguments)
        };
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let newer = "1".repeat(40);
        for (age, upstream) in [
            (WEEK - 60, Some(newer.as_str())),
            (WEEK + 60, Some(&commit)),
            (WEEK + 60, Some("")),
            (WEEK + 60, None),
        ] {
            assert!(!ask(age, upstream, "master")?.1, "{age} {upstream:?}");
        }
        let (text, failed) = ask(WEEK + 60, Some(&newer), "master")?;
        assert!(failed && text.starts_with("`master` is stale: "), "{text}");
        for version in ["1.2.0", &commit[..12]] {
            assert!(!ask(WEEK + 60, Some(&newer), version)?.1);
        }

        // Nothing new for more than a week, and then a commit: the map was the newest until now.
        fs::write(sandbox.path("upstream"), &commit)?;
        let server = server(&sandbox)?;
        server.refresh()?;
        fs::write(sandbox.path("upstream"), &newer)?;
        let arguments = json!({ "query": ASK[1], "ref": "master" });
        assert!(!call(&server, "/v1", ASK[0], &arguments)?.1);
        server.newest_at.store(now() - WEEK - 60, Ordering::Relaxed);
        assert!(call(&server, "/v1", ASK[0], &arguments)?.1);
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

    #[cfg(unix)]
    #[test]
    fn a_unix_socket_is_opened_again_after_a_crash() -> Result<()> {
        use std::os::unix::net::UnixStream;

        let sandbox = published()?;
        let server = server(&sandbox)?;
        let path = sandbox.path("socket");
        let address = format!("unix:{}", path.display());
        // Nobody removes the file when the first one goes away.
        drop(Listener::open(&address)?);
        // On macOS a git that another test starts can keep it open for a moment.
        while UnixStream::connect(&path).is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
        let listener = Listener::open(&address)?;
        assert!(Listener::open(&address).is_err(), "it is in use");
        let answer = thread::scope(|scope| {
            // The first connection is the question whether somebody listens.
            scope.spawn(|| [(); 2].map(|()| server.serve_one(&listener)));
            talk(UnixStream::connect(&path)?, "GET /healthz HTTP/1.1\r\n\r\n")
        })?;
        assert!(answer.ends_with("ok\n"), "{answer}");
        fs::write(sandbox.path("file"), "")?;
        let taken = format!("unix:{}", sandbox.path("file").display());
        assert!(Listener::open(&taken).is_err());
        assert!(sandbox.path("file").exists());
        Ok(())
    }
}
