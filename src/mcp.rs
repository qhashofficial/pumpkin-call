//! A Model Context Protocol server on stdin and stdout (newline-delimited JSON-RPC) that
//! offers the tools.

use std::io::{BufRead, Write};

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::query::{self, Graphs};
use crate::tools;

/// Versions of the protocol that have all this server does, newest first.
pub const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What a client tells its model when it connects.
pub const INSTRUCTIONS: &str = "\
Facts from a compiled build of Pumpkin: which function of its server calls which, with file and line. \
Finding and judging what matters is up to you. This server can't see your files.

Before you edit, ask `calls` about each function or file you plan to change. \
Give `base`, the commit from `git rev-parse HEAD`. \
Read the code of callers, callees and whatever the answer doesn't cover. \
Ask again only for functions you also change or may affect.

After you edit, take the real `git diff`, check each changed path against those calls and run the tests for it. \
A caller missing here can still exist.";

pub fn serve(graphs: &dyn Graphs, mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        let reply = match serde_json::from_slice(&line) {
            _ if line.trim_ascii().is_empty() => None,
            // Version 2025-03-26 has batches.
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(graphs, m)).collect();
                (!replies.is_empty()).then(|| replies.into())
            }
            Ok(msg) => handle(graphs, &msg),
            Err(e) => Some(error(&Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
        line.clear();
    }
    Ok(())
}

pub fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn ok(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The name and the version of this server.
pub fn server_info() -> Value {
    json!({ "name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION") })
}

/// Answers one message; notifications get no reply.
pub fn handle(graphs: &dyn Graphs, msg: &Value) -> Option<Value> {
    let Some(method) = msg["method"].as_str() else {
        return Some(error(&msg["id"], -32600, "a request needs a method"));
    };
    let id = msg.get("id")?;
    let params = &msg["params"];
    Some(match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str();
            let known = VERSIONS.iter().find(|version| asked == Some(version));
            ok(
                id,
                &json!({
                    "protocolVersion": known.unwrap_or(&VERSIONS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => ok(id, &json!({})),
        "tools/list" => ok(id, &json!({ "tools": tools::list() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let Some(tool) = tools::find(name) else {
                return Some(error(id, -32602, &format!("unknown tool: {name:.40}")));
            };
            let none = Map::new();
            let given = params["arguments"].as_object().unwrap_or(&none);
            let args = tool.arguments(given);
            let answer = args.and_then(|args| query::run(graphs, tool.name, &args));
            // The model reads the error and can call again.
            let failed = answer.is_err();
            let text = answer.unwrap_or_else(|e| format!("{e:#}"));
            ok(
                id,
                &json!({ "content": [{ "type": "text", "text": text }], "isError": failed }),
            )
        }
        other => error(id, -32601, &format!("method not found: {other:.40}")),
    })
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;
    use crate::store::Store;
    use crate::tests::Sandbox;

    fn store(sandbox: &Sandbox) -> Store {
        Store::new(&sandbox.path("pumpkin"), &sandbox.path("cache"), None, true)
    }

    /// The replies of a server that gets these lines.
    fn session(store: &Store, input: &[u8]) -> Result<Vec<Value>> {
        let mut output = Vec::new();
        serve(store, input, &mut output)?;
        let output = String::from_utf8(output)?;
        output
            .lines()
            .map(|l| Ok(serde_json::from_str(l)?))
            .collect()
    }

    fn request(method: &str, params: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
    }

    #[test]
    fn a_tool_call_is_answered() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let call = |name: &str, arguments: Value| {
            let params = json!({ "name": name, "arguments": arguments });
            handle(&store(&sandbox), &request("tools/call", &params)).context("no reply")
        };
        let text = |reply: &Value| {
            reply["result"]["content"][0]["text"]
                .as_str()
                .map(str::to_string)
        };

        let reply = call("fires", json!({ "query": "PlayerInteractEvent" }))?;
        let answer = text(&reply).context("text")?;
        assert_eq!(reply["result"]["isError"], false);
        assert_eq!(
            answer,
            sandbox.run("pumpkin", &["fires", "PlayerInteractEvent"])?
        );

        // The model reads what was wrong and can try again.
        for (arguments, error) in [
            (json!({}), "`fires` needs `query`"),
            (
                json!({ "query": "x", "ref": "nope" }),
                "`nope` is not a version pumpkin-codegraph has here: local, master",
            ),
            (
                json!({ "query": "x", "ref": "--output=x" }),
                "`--output=x` is not a version pumpkin-codegraph has here: local, master",
            ),
        ] {
            let reply = call("fires", arguments)?;
            assert_eq!(reply["result"]["isError"], true);
            assert_eq!(text(&reply).as_deref(), Some(error));
        }

        let reply = call("rm", json!({}))?;
        assert_eq!(
            reply["error"],
            json!({ "code": -32602, "message": "unknown tool: rm" })
        );
        Ok(())
    }

    #[test]
    fn the_client_gets_a_version_the_server_speaks() -> Result<()> {
        let sandbox = Sandbox::new()?;
        for (asked, answered) in [
            (json!("2024-11-05"), "2024-11-05"),
            (json!("2025-06-18"), "2025-06-18"),
            (json!("2025-11-25"), "2025-11-25"),
            (json!("2099-01-01"), "2025-11-25"),
            (Value::Null, "2025-11-25"),
        ] {
            let params = json!({ "protocolVersion": asked, "capabilities": {} });
            let reply = handle(&store(&sandbox), &request("initialize", &params));
            assert_eq!(
                reply.context("no reply")?["result"],
                json!({
                    "protocolVersion": answered,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "pumpkin-codegraph", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                })
            );
        }
        Ok(())
    }

    #[test]
    fn bad_messages_do_not_end_the_session() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let input = [
            &b"not json\n"[..],
            b"\xff\xfe\n",
            b"\n",
            b"42\n",
            br#"{"jsonrpc": "2.0", "id": 1}"#,
            b"\n",
            br#"{"jsonrpc": "2.0", "id": 2, "method": "server/discover"}"#,
            b"\n",
            br#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
            b"\n",
            br#"[{"jsonrpc": "2.0", "id": 3, "method": "ping"}, {"jsonrpc": "2.0", "method": "x"}]"#,
            b"\n",
            br#"{"jsonrpc": "2.0", "id": "a", "method": "ping"}"#,
        ];
        let replies = session(&store(&sandbox), &input.concat())?;
        let codes: Vec<(&Value, &Value)> = replies
            .iter()
            .map(|r| (&r["id"], &r["error"]["code"]))
            .collect();
        let none = Value::Null;
        assert_eq!(
            codes,
            [
                (&none, &json!(-32700)),
                (&none, &json!(-32700)),
                (&none, &json!(-32600)),
                (&json!(1), &json!(-32600)),
                (&json!(2), &json!(-32601)),
                (&none, &none),
                (&json!("a"), &none),
            ]
        );
        assert_eq!(
            replies[5],
            json!([{ "jsonrpc": "2.0", "id": 3, "result": {} }])
        );
        assert_eq!(replies[6]["result"], json!({}));
        Ok(())
    }
}
