//! Text answers to graph questions. The CLI and the MCP server print the same text.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde_json::Value;

use crate::diff;
use crate::extract::{platform_summary, platforms};
use crate::graph::{Edge, Graph, Node, s};
use crate::store::Store;

/// Name, description and arguments of every query.
pub const QUERIES: [(&str, &str, &[&str]); 12] = [
    (
        "refs",
        "Versions of Pumpkin this server can answer about, with commit and date.",
        &[],
    ),
    (
        "card",
        "Everything about a symbol: event, packet, WIT function, config key, command, block, item, mob, AI goal, data table, SDK item or function. Location, signature, doc and all relations.",
        &["query"],
    ),
    (
        "callers",
        "What points at a symbol: fire sites of an event, readers of a config key, packets a handler serves, WIT functions a host method implements.",
        &["query"],
    ),
    (
        "callees",
        "What a symbol points at: a packet's handler, the events a function fires, a command's executors.",
        &["query"],
    ),
    (
        "fires",
        "Every place a plugin event is built and fired, grouped by Java, Bedrock, common code and plugin host, with the enum cases used.",
        &["query"],
    ),
    (
        "packet",
        "Java or Bedrock packet by vanilla name, struct name, constant or id (64 or 0x40): id, protocol, struct, handler.",
        &["query"],
    ),
    (
        "wit",
        "WIT plugin API function or type and the host method that implements it.",
        &["query"],
    ),
    (
        "config",
        "Config key (full or partial, like view_distance) with type, default and the code that reads it.",
        &["query"],
    ),
    (
        "command",
        "Built-in command with permission, default level, executors and registration.",
        &["query"],
    ),
    (
        "data",
        "Generated pumpkin-data module and the code that uses it.",
        &["query"],
    ),
    (
        "search",
        "Nodes whose name or key contains the text.",
        &["query"],
    ),
    (
        "diff",
        "Changes between two versions: WIT, SDK, events, packets, config, commands, registries.",
        &["from", "to"],
    ),
];

/// Answers one query. `args` holds its arguments by name, plus `ref` for the graph to ask.
pub fn run(store: &Store, name: &str, args: &HashMap<String, String>) -> Result<String> {
    let arg = |key: &str| args.get(key).map_or("", String::as_str);
    if name == "refs" {
        return store.refs();
    }
    if name == "diff" {
        let a = store.open(arg("from"))?;
        let b = store.open(arg("to"))?;
        let title = format!("Changes from {} to {}", arg("from"), arg("to"));
        let report = diff::markdown(&title, &a, &b, &diff::diff(&a, &b));
        return Ok(report + &warnings(&a) + &warnings(&b));
    }
    let q = arg("query");
    if !QUERIES.iter().any(|(query, ..)| *query == name) {
        bail!("unknown query `{name}`");
    }
    if q.is_empty() {
        bail!("`{name}` needs a name to look for");
    }
    let g = store.open(
        args.get("ref")
            .map_or_else(|| store.default_ref(), String::as_str),
    )?;
    let answer = match name {
        "card" => cards(&g, q, &[]),
        "callers" => relations(&g, q, true),
        "callees" => relations(&g, q, false),
        "fires" => fires(&g, q),
        "packet" => packet(&g, q),
        "wit" => cards(&g, q, &["wit_function", "wit_type"]),
        "config" => cards(&g, q, &["config"]),
        "command" => cards(&g, q.trim_start_matches('/'), &["command", "permission"]),
        "data" => cards(&g, q, &["data_table"]),
        _ => list(&find(&g, q, &[])),
    };
    Ok(answer + &warnings(&g))
}

fn warnings(g: &Graph) -> String {
    let mut out = String::new();
    for warning in &g.warnings {
        let _ = writeln!(out, "warning: {warning}");
    }
    out
}

/// Matches shown as full cards; more are listed by name.
const CARDS: usize = 3;
/// Lines of a list, and relations of one kind in a card; the rest are counted.
const LISTED: usize = 80;
const RELATIONS: usize = 60;

/// Kinds that describe Pumpkin itself, searched before functions and files.
const LAYER_KINDS: [&str; 16] = [
    "event",
    "java_packet",
    "bedrock_packet",
    "wit_function",
    "wit_type",
    "config",
    "command",
    "permission",
    "block",
    "block_entity",
    "item",
    "entity",
    "goal",
    "data_table",
    "api",
    "fn",
];

fn norm(s: &str) -> String {
    s.to_lowercase().replace(['-', ' '], "_")
}

/// Nodes matching `query`: exact key, then exact name, then a name or key containing it.
fn find<'a>(g: &'a Graph, query: &str, kinds: &[&str]) -> Vec<&'a Node> {
    let wanted = |n: &Node| kinds.is_empty() || kinds.contains(&n.kind.as_str());
    if let Some(n) = g.node(query).filter(|n| wanted(n)) {
        return vec![n];
    }
    let q = norm(query);
    let pool: Vec<&Node> = g.nodes.iter().filter(|n| wanted(n)).collect();
    let rank = |n: &&Node| {
        LAYER_KINDS
            .iter()
            .position(|k| *k == n.kind)
            .unwrap_or(LAYER_KINDS.len())
    };
    let exact: Vec<&Node> = pool
        .iter()
        .copied()
        .filter(|n| {
            norm(&n.name) == q
                || norm(n.name.rsplit("::").next().unwrap_or("")) == q
                || norm(s(&n.data, "struct")) == q
                || norm(s(&n.data, "qualified")) == q
                || norm(s(&n.data, "constant")) == q
        })
        .collect();
    let mut out = if exact.is_empty() {
        pool.into_iter()
            .filter(|n| norm(&n.name).contains(&q) || norm(&n.key).contains(&q))
            .collect()
    } else {
        exact
    };
    out.sort_by_key(|n| (rank(n), n.name.len(), n.key.clone()));
    out
}

fn loc(file: &str, line: u32) -> String {
    if file.is_empty() {
        String::new()
    } else if line == 0 {
        file.to_string()
    } else {
        format!("{file}:{line}")
    }
}

fn indent(text: &str, by: &str) -> String {
    text.lines()
        .map(|l| format!("{by}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Short text for a JSON value in a card.
fn value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) if a.iter().all(Value::is_object) => {
            let parts: Vec<String> = a
                .iter()
                .map(|o| match (o.get("name"), o.get("type")) {
                    (Some(n), Some(t)) => {
                        format!("{}: {}", n.as_str().unwrap_or(""), t.as_str().unwrap_or(""))
                    }
                    _ => o.to_string(),
                })
                .collect();
            parts.join(", ")
        }
        Value::Array(a) => a.iter().map(value).collect::<Vec<_>>().join(", "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The notable parts of edge data, in a fixed order.
fn edge_notes(e: &Edge) -> String {
    let mut parts = Vec::new();
    for key in [
        "platform", "how", "variants", "selector", "priority", "trait", "items", "count",
        "section", "inline", "store", "note", "test",
    ] {
        match e.data.get(key) {
            Some(Value::Bool(true)) => parts.push(key.to_string()),
            None | Some(Value::Null | Value::Bool(false)) => {}
            Some(Value::Array(a)) if a.is_empty() => {}
            Some(v) => parts.push(format!("{key}: {}", value(v))),
        }
    }
    parts.join("  ")
}

/// One relation: the other node, where it happens, and the notable edge data. For an
/// outgoing edge the target's definition comes first and the site follows if different.
fn edge_line(g: &Graph, e: &Edge, other: &str, incoming: bool) -> String {
    let node = g.node(other);
    let name = node.map_or(other, |n| n.name.as_str());
    let site = loc(&e.file, e.line);
    let def = node.map(|n| loc(&n.file, n.line)).unwrap_or_default();
    let place = if incoming || def.is_empty() || def == site {
        site
    } else {
        format!("{def}  (site {site})")
    };
    format!("    {name}  {place}  {}", edge_notes(e))
        .trim_end()
        .to_string()
}

/// Everything known about one node.
fn card(g: &Graph, n: &Node) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} {}", n.kind, n.name);
    if !n.file.is_empty() {
        let _ = writeln!(out, "  at {}", loc(&n.file, n.line));
    }
    if !n.signature.is_empty() {
        let _ = writeln!(out, "  {}", n.signature);
    }
    if !n.doc.is_empty() {
        let _ = writeln!(out, "{}", indent(&n.doc, "  /// "));
    }
    if n.kind == "event" {
        let p = platforms(g, &n.key);
        let _ = writeln!(
            out,
            "  fires on: {} ({})",
            platform_summary(&p),
            p.join(", ")
        );
    }
    // Sorted, because the order of the map depends on how `serde_json` was built.
    let mut data: Vec<_> = n.data.iter().collect();
    data.sort_by_key(|(k, _)| *k);
    for (k, v) in data {
        let text = value(v);
        if !text.is_empty() {
            let _ = writeln!(out, "  {k}: {text}");
        }
    }
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in g.out_edges(&n.key) {
        groups
            .entry(format!("{} ->", e.kind))
            .or_default()
            .push(edge_line(g, e, &e.dst, false));
    }
    for e in g.in_edges(&n.key) {
        groups
            .entry(format!("<- {}", e.kind))
            .or_default()
            .push(edge_line(g, e, &e.src, true));
    }
    for (title, mut lines) in groups {
        lines.sort();
        let _ = writeln!(out, "  {title} ({})", lines.len());
        for l in lines.iter().take(RELATIONS) {
            let _ = writeln!(out, "{l}");
        }
        if lines.len() > RELATIONS {
            let _ = writeln!(out, "    … {} more", lines.len() - RELATIONS);
        }
    }
    out
}

/// Cards for the best matches, or a list when there are many.
fn cards(g: &Graph, query: &str, kinds: &[&str]) -> String {
    let found = find(g, query, kinds);
    match found.len() {
        0 => format!("nothing matches `{query}`\n"),
        1..=CARDS => found
            .iter()
            .map(|n| card(g, n))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => list(&found),
    }
}

fn list(nodes: &[&Node]) -> String {
    let mut out = String::new();
    for n in nodes.iter().take(LISTED) {
        let _ = writeln!(
            out,
            "{:<14} {:<48} {}",
            n.kind,
            n.name,
            loc(&n.file, n.line)
        );
    }
    if nodes.len() > LISTED {
        let _ = writeln!(out, "… {} more", nodes.len() - LISTED);
    }
    out
}

/// Incoming (`callers`) or outgoing (`callees`) relations of the best match.
fn relations(g: &Graph, query: &str, incoming: bool) -> String {
    let found = find(g, query, &[]);
    let Some(n) = found.first() else {
        return format!("nothing matches `{query}`\n");
    };
    let mut out = format!("{} {}  {}\n", n.kind, n.name, loc(&n.file, n.line));
    let edges: Vec<&Edge> = if incoming {
        g.in_edges(&n.key).collect()
    } else {
        g.out_edges(&n.key).collect()
    };
    let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for e in edges {
        let other = if incoming { &e.src } else { &e.dst };
        groups
            .entry(&e.kind)
            .or_default()
            .push(edge_line(g, e, other, incoming));
    }
    for (kind, mut lines) in groups {
        lines.sort();
        let _ = writeln!(out, "  {kind} ({})", lines.len());
        for l in lines.iter().take(LISTED) {
            let _ = writeln!(out, "{l}");
        }
        if lines.len() > LISTED {
            let _ = writeln!(out, "    … {} more", lines.len() - LISTED);
        }
    }
    if n.kind == "fn" {
        out.push_str("(plain function calls are not in the graph)\n");
    }
    if found.len() > 1 {
        let _ = writeln!(
            out,
            "(also matched {} other nodes; use `search {query}`)",
            found.len() - 1
        );
    }
    out
}

/// Where an event is built and fired, by edition, with the enum cases used at each site.
fn fires(g: &Graph, query: &str) -> String {
    let found = find(g, query, &["event"]);
    let Some(n) = found.first() else {
        return format!("no event matches `{query}`\n");
    };
    let p = platforms(g, &n.key);
    let mut out = format!(
        "event {}{}  {}\nfires on: {} ({})\n",
        n.name,
        if n.data.get("cancellable") == Some(&Value::Bool(true)) {
            " (cancellable)"
        } else {
            ""
        },
        loc(&n.file, n.line),
        platform_summary(&p),
        p.join(", ")
    );
    let mut by_platform: BTreeMap<String, Vec<&Edge>> = BTreeMap::new();
    for e in g.in_edges(&n.key).filter(|e| e.kind == "fires") {
        let platform = if e.data.get("test").is_some() {
            "test"
        } else {
            s(&e.data, "platform")
        };
        by_platform.entry(platform.to_string()).or_default().push(e);
    }
    for (platform, mut edges) in by_platform {
        edges.sort_by_key(|e| (e.file.clone(), e.line));
        let mut variants: Vec<String> = edges
            .iter()
            .filter_map(|e| e.data.get("variants").and_then(Value::as_array))
            .flatten()
            .map(value)
            .collect();
        variants.sort();
        variants.dedup();
        let _ = writeln!(
            out,
            "{platform} ({} sites){}",
            edges.len(),
            if variants.is_empty() {
                String::new()
            } else {
                format!("  cases: {}", variants.join(", "))
            }
        );
        for e in edges {
            let fn_name = g.node(&e.src).map_or("", |f| f.name.as_str());
            let _ = writeln!(
                out,
                "    {}  {fn_name}  {}  {}",
                loc(&e.file, e.line),
                s(&e.data, "how"),
                value(e.data.get("variants").unwrap_or(&Value::Null))
            );
        }
    }
    if let Some(w) = n.data.get("wasm").and_then(Value::as_str) {
        let _ = writeln!(out, "Wasm plugins: yes ({w})");
    }
    out
}

/// Packets by vanilla name, struct, constant or id (`0x40`, `64`).
fn packet(g: &Graph, query: &str) -> String {
    let id = query.strip_prefix("0x").map_or_else(
        || query.parse::<i64>().ok(),
        |h| i64::from_str_radix(h, 16).ok(),
    );
    let found: Vec<&Node> = id.map_or_else(
        || find(g, query, &["java_packet", "bedrock_packet"]),
        |id| {
            g.nodes
                .iter()
                .filter(|n| {
                    n.kind.ends_with("_packet")
                        && n.data.get("id").and_then(Value::as_i64) == Some(id)
                })
                .collect()
        },
    );
    match found.len() {
        0 => format!("no packet matches `{query}`\n"),
        1..=CARDS => found
            .iter()
            .map(|n| card(g, n))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => {
            let mut out = String::new();
            for n in &found {
                let handler = g
                    .out_edges(&n.key)
                    .find(|e| e.kind == "handled_by")
                    .and_then(|e| g.node(&e.dst))
                    .map_or("", |h| h.name.as_str());
                let _ = writeln!(
                    out,
                    "{:<8} {:<11} {:<13} {:<6} {:<44} {}",
                    n.kind.trim_end_matches("_packet"),
                    s(&n.data, "direction"),
                    s(&n.data, "phase"),
                    s(&n.data, "id_hex"),
                    n.name,
                    handler
                );
            }
            out
        }
    }
}
