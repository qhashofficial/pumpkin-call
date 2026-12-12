//! A Model Context Protocol server on stdin and stdout (newline-delimited JSON-RPC) that
//! offers the same queries as the command line.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::query::{self, QUERIES};

const PROTOCOL: &str = "2025-06-18";

pub fn serve(repo: &Path, input: impl BufRead, mut output: impl Write) -> Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(repo, &msg),
            Err(e) => Some(error(&Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn ok(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Answers one message; notifications get no reply.
pub fn handle(repo: &Path, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").unwrap_or(&Value::Null);
    Some(match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL);
            ok(
                id,
                &json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION") },
                }),
            )
        }
        "ping" => ok(id, &json!({})),
        "tools/list" => ok(id, &json!({ "tools": tool_list() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args: HashMap<String, String> = params
                .get("arguments")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            let (text, is_error) = match query::run(repo, name, &args) {
                Ok(text) => (text, false),
                Err(e) => (format!("{e:#}"), true),
            };
            ok(
                id,
                &json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
            )
        }
        other => error(id, -32601, &format!("method not found: {other}")),
    })
}

fn tool_list() -> Vec<Value> {
    QUERIES
        .iter()
        .map(|(name, description, args)| {
            let mut props = Map::new();
            for arg in *args {
                props.insert((*arg).to_string(), json!({ "type": "string" }));
            }
            if *name != "diff" {
                props.insert(
                    "ref".into(),
                    json!({ "type": "string", "description": "Graph to ask: local (the working tree, default), a release tag or any git ref." }),
                );
            }
            json!({
                "name": name,
                "description": description,
                "inputSchema": { "type": "object", "properties": props, "required": args },
            })
        })
        .collect()
}
