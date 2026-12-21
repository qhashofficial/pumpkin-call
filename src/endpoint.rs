//! MCP over HTTP. A POST carries one message and gets one JSON object back, and there are no
//! sessions. Clients of both kinds get an answer: the ones that open with `initialize`, and the
//! ones that send the version of the protocol with every request instead.

use std::iter;

use serde_json::{Value, json};

use crate::http::{Request, Response};
use crate::mcp::{self, VERSIONS, error, ok};
use crate::query::Graphs;

/// The version without `initialize`.
const STATELESS: &str = "2026-07-28";

/// The tools change only with the server, so a client may keep the list for an hour.
const KEEP_MS: u32 = 3_600_000;

const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

/// Answers the message in `request`.
pub fn answer(graphs: &dyn Graphs, request: &Request) -> Response {
    let refuse =
        |status, id: &Value, code, text: &str| Response::json(status, &error(id, code, text));
    let message: Value = match serde_json::from_slice(&request.body) {
        Ok(message) => message,
        Err(e) => return refuse(400, &Value::Null, PARSE_ERROR, &format!("parse error: {e}")),
    };
    let id = &message["id"];
    // A batch, which version 2025-03-26 has, would get around the limit on requests.
    let Some(method) = message["method"].as_str() else {
        return refuse(400, id, INVALID_REQUEST, "the body has to be one request");
    };
    let meta = &message["params"]["_meta"];
    let stated = meta["io.modelcontextprotocol/protocolVersion"].as_str();
    let header = request.header("mcp-protocol-version");
    let version = stated.or(header);
    if method == "initialize" || version.is_none_or(|v| VERSIONS.contains(&v)) {
        return mcp::handle(graphs, &message)
            .map_or(Response::empty(202), |reply| Response::json(200, &reply));
    }

    let mismatch = |name: &str| {
        let text = format!("the header {name} is missing or differs from the body");
        refuse(400, id, HEADER_MISMATCH, &text)
    };
    if header != version {
        return mismatch("MCP-Protocol-Version");
    }
    if version != Some(STATELESS) {
        let mut reply = error(id, UNSUPPORTED_VERSION, "unsupported protocol version");
        reply["error"]["data"] = json!({ "supported": supported(), "requested": version });
        return Response::json(400, &reply);
    }
    if message.get("id").is_none() {
        return Response::empty(202);
    }
    if stated.is_none() || !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        let text = "`_meta` needs protocolVersion and clientCapabilities";
        return refuse(400, id, INVALID_PARAMS, text);
    }
    if request.header("mcp-method") != Some(method) {
        return mismatch("Mcp-Method");
    }
    let name = message["params"]["name"].as_str().unwrap_or("");
    let named = |header| header == name || header == format!("=?base64?{}?=", base64(name));
    if method == "tools/call" && !request.header("mcp-name").is_some_and(named) {
        return mismatch("Mcp-Name");
    }

    let reply = match method {
        "server/discover" => Some(ok(
            id,
            &json!({
                "supportedVersions": supported(),
                "capabilities": { "tools": {} },
                "instructions": mcp::INSTRUCTIONS,
            }),
        )),
        "tools/list" | "tools/call" => mcp::handle(graphs, &message),
        _ => None,
    };
    let Some(mut reply) = reply else {
        let text = format!("method not found: {method:.40}");
        return refuse(404, id, METHOD_NOT_FOUND, &text);
    };
    if let Some(result) = reply["result"].as_object_mut() {
        result.insert("resultType".into(), "complete".into());
        let server = json!({ "io.modelcontextprotocol/serverInfo": mcp::server_info() });
        result.insert("_meta".into(), server);
        if method != "tools/call" {
            result.insert("ttlMs".into(), KEEP_MS.into());
            result.insert("cacheScope".into(), "public".into());
        }
    }
    Response::json(200, &reply)
}

/// The versions of the protocol this server speaks, newest first.
fn supported() -> Vec<&'static str> {
    iter::once(STATELESS).chain(VERSIONS).collect()
}

fn base64(text: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for bytes in text.as_bytes().chunks(3) {
        let three = [0, 1, 2].map(|i| usize::from(bytes.get(i).copied().unwrap_or(0)));
        let bits = three[0] << 16 | three[1] << 8 | three[2];
        for i in 0..4 {
            let digit = char::from(DIGITS[bits >> (18 - 6 * i) & 63]);
            out.push(if i <= bytes.len() { digit } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use anyhow::{Context, Result};

    use super::*;
    use crate::store::Store;
    use crate::tests::Sandbox;

    /// The answer to `body` sent with these headers.
    fn post(sandbox: &Sandbox, headers: &[(&str, &str)], body: &str) -> Result<(u16, Value)> {
        let headers: Vec<String> = headers
            .iter()
            .map(|(n, v)| format!("{n}: {v}\r\n"))
            .collect();
        let text = format!(
            "POST /v1 HTTP/1.1\r\nContent-Length: {}\r\n{}\r\n{body}",
            body.len(),
            headers.concat()
        );
        let request = Request::read(text.as_bytes()).ok().context("a request")?;
        let (dir, cache) = (sandbox.path("elsewhere"), sandbox.path("cache"));
        let store = Store::new(&dir, &cache, Some("../data"), true);
        let response = answer(&store, &request);
        let body = Some(response.body).filter(|b| !b.is_empty());
        let body = body.map_or(Ok(Value::Null), |b| serde_json::from_str(&b))?;
        Ok((response.status, body))
    }

    fn published() -> Result<Sandbox> {
        let sandbox = Sandbox::new()?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        Ok(sandbox)
    }

    /// A request of the version without `initialize`.
    fn stateless(method: &str, mut params: Value) -> String {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": STATELESS,
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
    }

    const VERSION: (&str, &str) = ("MCP-Protocol-Version", STATELESS);

    #[test]
    fn a_client_that_starts_with_initialize_is_answered() -> Result<()> {
        let sandbox = published()?;
        let old = ("MCP-Protocol-Version", "2025-06-18");
        let hello = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} },
        });
        let (status, reply) = post(&sandbox, &[], &hello.to_string())?;
        assert_eq!(status, 200);
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");

        let ready = r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#;
        assert_eq!(post(&sandbox, &[old], ready)?, (202, Value::Null));

        let list = r#"{"jsonrpc": "2.0", "id": 2, "method": "tools/list"}"#;
        for headers in [&[old][..], &[]] {
            let (status, reply) = post(&sandbox, headers, list)?;
            assert_eq!(status, 200);
            assert_eq!(reply["result"], json!({ "tools": crate::tools::list() }));
        }

        let call =
            r#"{"jsonrpc": "2.0", "id": "a", "method": "tools/call", "params": {"name": "refs"}}"#;
        let (status, reply) = post(&sandbox, &[old], call)?;
        let refs = sandbox.run("elsewhere", &["refs", "--data", "../data"])?;
        assert_eq!((status, &reply["id"]), (200, &json!("a")));
        assert_eq!(reply["result"]["content"][0]["text"], refs);
        assert!(reply["result"].get("resultType").is_none());
        Ok(())
    }

    #[test]
    fn a_client_that_sends_its_version_every_time_is_answered() -> Result<()> {
        let sandbox = published()?;
        let server = json!({ "io.modelcontextprotocol/serverInfo": mcp::server_info() });
        let discover = stateless("server/discover", json!({}));
        let (status, reply) = post(
            &sandbox,
            &[VERSION, ("Mcp-Method", "server/discover")],
            &discover,
        )?;
        assert_eq!(status, 200);
        assert_eq!(
            reply["result"],
            json!({
                "resultType": "complete",
                "supportedVersions": ["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"],
                "capabilities": { "tools": {} },
                "instructions": mcp::INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "public",
                "_meta": server,
            })
        );

        let list = stateless("tools/list", json!({}));
        let (_, reply) = post(&sandbox, &[VERSION, ("Mcp-Method", "tools/list")], &list)?;
        assert_eq!(reply["result"]["tools"], crate::tools::list());
        assert_eq!(reply["result"]["cacheScope"], "public");

        let call = stateless(
            "tools/call",
            json!({ "name": "fires", "arguments": { "query": "PlayerInteractEvent" } }),
        );
        let ask = ["fires", "PlayerInteractEvent", "--data", "../data"];
        for name in ["fires", "=?base64?ZmlyZXM=?="] {
            let headers = [VERSION, ("Mcp-Method", "tools/call"), ("Mcp-Name", name)];
            let (status, reply) = post(&sandbox, &headers, &call)?;
            assert_eq!(status, 200);
            assert_eq!(
                reply["result"],
                json!({
                    "resultType": "complete",
                    "content": [{ "type": "text", "text": sandbox.run("elsewhere", &ask)? }],
                    "isError": false,
                    "_meta": server,
                })
            );
        }
        Ok(())
    }

    #[test]
    fn a_wrong_message_is_refused() -> Result<()> {
        let sandbox = published()?;
        let list = stateless("tools/list", json!({}));
        let call = stateless("tools/call", json!({ "name": "refs" }));
        let bare = r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}"#;
        let batch = format!("[{bare}]");
        let method = |name| ("Mcp-Method", name);
        let future = list.replace(STATELESS, "2099-01-01");
        for (headers, body, status, code) in [
            (&[][..], "{", 400, PARSE_ERROR),
            (&[], "", 400, PARSE_ERROR),
            (&[], "7", 400, INVALID_REQUEST),
            (&[], &batch, 400, INVALID_REQUEST),
            (&[], r#"{"id": 1, "result": {}}"#, 400, INVALID_REQUEST),
            // The headers and the body have to agree.
            (&[method("tools/list")], &list, 400, HEADER_MISMATCH),
            (&[VERSION], &list, 400, HEADER_MISMATCH),
            (
                &[VERSION, method("tools/call")],
                &list,
                400,
                HEADER_MISMATCH,
            ),
            (
                &[VERSION, method("tools/call")],
                &call,
                400,
                HEADER_MISMATCH,
            ),
            (
                &[VERSION, method("tools/call"), ("Mcp-Name", "card")],
                &call,
                400,
                HEADER_MISMATCH,
            ),
            (&[VERSION, method("tools/list")], bare, 400, INVALID_PARAMS),
            (
                &[("MCP-Protocol-Version", "2099-01-01")],
                &future,
                400,
                UNSUPPORTED_VERSION,
            ),
            (
                &[VERSION, method("ping")],
                &stateless("ping", json!({})),
                404,
                METHOD_NOT_FOUND,
            ),
        ] {
            let (got, reply) = post(&sandbox, headers, body)?;
            assert_eq!(
                (got, &reply["error"]["code"]),
                (status, &json!(code)),
                "{headers:?} {body}"
            );
        }
        let old = [("MCP-Protocol-Version", "2020-01-01")];
        let (status, reply) = post(&sandbox, &old, bare)?;
        assert_eq!(status, 400);
        assert_eq!(reply["error"]["data"]["requested"], "2020-01-01");
        assert_eq!(reply["error"]["data"]["supported"][0], STATELESS);
        Ok(())
    }

    #[test]
    fn names_are_encoded_as_in_the_examples() {
        for (text, encoded) in [
            ("Hello, 世界", "SGVsbG8sIOS4lueVjA=="),
            (" padded ", "IHBhZGRlZCA="),
            ("line1\nline2", "bGluZTEKbGluZTI="),
            ("=?base64?literal?=", "PT9iYXNlNjQ/bGl0ZXJhbD89"),
            ("", ""),
        ] {
            assert_eq!(base64(text), encoded);
        }
    }
}
