//! Text answers to graph questions. The CLI and the MCP server print the same text.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

use anyhow::{Result, bail};
use serde_json::Value;

use crate::calls::{self, CallMap};
use crate::diff::{self, Section};
use crate::extract::{platform_summary, platforms, short};
use crate::graph::{Edge, Graph, Node, s};
use crate::sanitize::{TEXT, cut};

/// Where the graphs of an answer come from.
pub trait Graphs {
    /// The list of versions as text.
    fn refs(&self) -> Result<String>;
    /// The ref to ask when the caller names none.
    fn default_ref(&self) -> &'static str;
    /// The graph a ref names.
    fn open(&self, spec: &str) -> Result<Arc<Graph>>;
    /// The call map of the version a ref names.
    fn calls(&self, spec: &str) -> Result<Arc<CallMap>>;
    /// Whether answers have the comments and descriptions of Pumpkin's authors.
    fn docs(&self) -> bool;
    /// What changed from `a` to `b`.
    fn diff(&self, a: &Graph, b: &Graph) -> Arc<Vec<Section>> {
        Arc::new(diff::diff(a, b, self.docs()))
    }
}

/// Answers a call of the tool `name` with arguments its table entry allows. The answer starts
/// with the graph it came from and ends with what the index could not read.
pub fn run(graphs: &dyn Graphs, name: &str, args: &HashMap<String, String>) -> Result<String> {
    let docs = graphs.docs();
    let arg = |key: &str| args.get(key).map_or("", String::as_str);
    if name == "refs" {
        return graphs.refs();
    }
    if name == "diff" {
        let (from, to) = (arg("from"), arg("to"));
        let (a, b) = (graphs.open(from)?, graphs.open(to)?);
        let page = args.get("page").map_or("1", String::as_str);
        let Ok(page) = page.parse() else {
            bail!("`{page}` is not a page number");
        };
        let section = args.get("section").map(String::as_str);
        let changes = diff::answer(&a, &b, &graphs.diff(&a, &b), section, page)?;
        let body = format!("from {}to   {}{changes}", header(from, &a), header(to, &b));
        return Ok(limited(&body, &(warnings(&a) + &warnings(&b))));
    }
    let q = arg("query");
    let spec = args.get("ref").map(String::as_str);
    let spec = spec.unwrap_or_else(|| graphs.default_ref());
    if name == "calls" {
        let answer = calls::answer(&*graphs.calls(spec)?, spec, args, docs)?;
        return Ok(limited(&answer, ""));
    }
    let g = graphs.open(spec)?;
    let answer = match name {
        "card" => cards(&g, q, &[], docs),
        "callers" => relations(&g, q, true),
        "callees" => relations(&g, q, false),
        "fires" => fires(&g, q),
        "packet" => packet(&g, q, docs),
        "wit" => cards(&g, q, &["wit_function", "wit_type"], docs),
        "config" => cards(&g, q, &["config"], docs),
        "command" => cards(
            &g,
            q.trim_start_matches('/'),
            &["command", "permission"],
            docs,
        ),
        "data" => cards(&g, q, &["data_table"], docs),
        "search" => match search(&g, q, &[]).0 {
            found if found.is_empty() => nothing(q),
            found => list(&found),
        },
        _ => bail!("`{name}` is not a tool"),
    };
    Ok(limited(&(header(spec, &g) + &answer), &warnings(&g)))
}

/// Which graph an answer came from.
fn header(spec: &str, g: &Graph) -> String {
    let meta = |key: &str| g.meta.get(key).map_or("", String::as_str);
    let commit = match meta("commit") {
        "" => "working tree".to_string(),
        commit => format!("{commit:.12} · committed {:.10}", meta("commit_date")),
    };
    let (sum, tool) = (&g.sha256, meta("pumpkin-codegraph"));
    format!(
        "pumpkin {spec} @ {commit} · graph sha256:{sum:.16} · built by pumpkin-codegraph {tool}\n"
    )
}

/// Bytes of an answer.
const LIMIT: usize = 32 * 1024;

/// `body` and `tail`, without the last lines of `body` if both are more than an answer holds.
fn limited(body: &str, tail: &str) -> String {
    if body.len() + tail.len() <= LIMIT {
        return format!("{body}{tail}");
    }
    let note = |lines: usize| {
        let kb = LIMIT / 1024;
        format!("… {lines} more lines left out, an answer has at most {kb} KB\n")
    };
    let room = LIMIT - tail.len() - note(body.lines().count()).len();
    let end = body.floor_char_boundary(room);
    let end = body[..end].rfind('\n').map_or(0, |at| at + 1);
    let left_out = body[end..].lines().count();
    format!("{}{}{tail}", &body[..end], note(left_out))
}

/// Warnings shown below an answer; the rest are counted.
const WARNINGS: usize = 10;

fn warnings(g: &Graph) -> String {
    let mut out = String::new();
    for warning in g.warnings.iter().take(WARNINGS) {
        let _ = writeln!(out, "warning: {}", short(warning));
    }
    if g.warnings.len() > WARNINGS {
        let _ = writeln!(out, "warning: {} more", g.warnings.len() - WARNINGS);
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

/// One byte of ASCII text as `norm` writes it.
const fn norm_byte(b: u8) -> u8 {
    match b {
        b'-' | b' ' => b'_',
        _ => b.to_ascii_lowercase(),
    }
}

/// Whether `norm(text)` is `query`. A search asks this for every node, so it does not allocate.
fn same(text: &str, query: &str) -> bool {
    if !text.is_ascii() {
        return norm(text) == query;
    }
    text.len() == query.len() && text.bytes().map(norm_byte).eq(query.bytes())
}

/// Whether `norm(text)` contains `query`.
fn holds(text: &str, query: &str) -> bool {
    if !text.is_ascii() {
        return norm(text).contains(query);
    }
    let Some((&first, rest)) = query.as_bytes().split_first() else {
        return true;
    };
    let text = text.as_bytes();
    (0..text.len().saturating_sub(rest.len())).any(|at| {
        norm_byte(text[at]) == first
            && text[at + 1..]
                .iter()
                .zip(rest)
                .all(|(a, b)| norm_byte(*a) == *b)
    })
}

/// Whether `query`, normalised, is the name of a node, the last part of it, or another name of
/// the same thing.
fn names(n: &Node, query: &str) -> bool {
    let separator = if n.kind == "config" { "." } else { "::" };
    same(&n.name, query)
        || same(n.name.rsplit(separator).next().unwrap_or(""), query)
        || same(s(&n.data, "struct"), query)
        || same(s(&n.data, "qualified"), query)
        || same(s(&n.data, "constant"), query)
}

/// Nodes of `kinds`, or of all without any, that `query` names or whose name or key contains it.
/// Those it names come first, and the number says how many they are.
fn search<'a>(g: &'a Graph, query: &str, kinds: &[&str]) -> (Vec<&'a Node>, usize) {
    let q = norm(query);
    let rank = |n: &Node| {
        let layer = LAYER_KINDS.iter().position(|k| *k == n.kind);
        layer.unwrap_or(LAYER_KINDS.len())
    };
    let pool = g.nodes.iter();
    let pool = pool.filter(|n| kinds.is_empty() || kinds.contains(&n.kind.as_str()));
    let mut found: Vec<(bool, &Node)> = pool
        .map(|n| (names(n, &q), n))
        .filter(|(named, n)| *named || holds(&n.name, &q) || holds(&n.key, &q))
        .collect();
    found.sort_by_key(|(named, n)| (!named, rank(n), n.name.len(), &n.key));
    let named = found.iter().filter(|(named, _)| *named).count();
    (found.into_iter().map(|(_, n)| n).collect(), named)
}

/// The nodes a question is about: the one with this key, those with this name, or else all whose
/// name or key contains it.
fn find<'a>(g: &'a Graph, query: &str, kinds: &[&str]) -> Vec<&'a Node> {
    if let Some(n) = g.node(query)
        && (kinds.is_empty() || kinds.contains(&n.kind.as_str()))
    {
        return vec![n];
    }
    let (mut found, named) = search(g, query, kinds);
    if named > 0 {
        found.truncate(named);
    }
    found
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
fn card(g: &Graph, n: &Node, docs: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} {}", n.kind, n.name);
    if !n.file.is_empty() {
        let _ = writeln!(out, "  at {}", loc(&n.file, n.line));
    }
    if !n.signature.is_empty() {
        let _ = writeln!(out, "  {}", cut(&n.signature, TEXT));
    }
    if docs && !n.doc.is_empty() {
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
            let _ = writeln!(out, "  {k}: {}", cut(&text, TEXT));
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

fn nothing(query: &str) -> String {
    format!("nothing matches `{query}`\n")
}

/// Cards for the best matches, or a list when there are many.
fn cards(g: &Graph, query: &str, kinds: &[&str], docs: bool) -> String {
    let found = find(g, query, kinds);
    match found.len() {
        0 => nothing(query),
        1..=CARDS => found
            .iter()
            .map(|n| card(g, n, docs))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => list(&found),
    }
}

/// One line for each node.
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
        return nothing(query);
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
        out.push_str("(plain function calls are not here, ask `calls` for them)\n");
    }
    out + &others(&found, query)
}

/// How many nodes match besides the first, which is the one the answer is about.
fn others(found: &[&Node], query: &str) -> String {
    match found.len() {
        0 | 1 => String::new(),
        all => format!("(other matches: {}; use `search {query}`)\n", all - 1),
    }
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
    out + &others(&found, query)
}

/// Packets by vanilla name, struct, constant or id (`0x40`, `64`).
fn packet(g: &Graph, query: &str, docs: bool) -> String {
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
            .map(|n| card(g, n, docs))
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::tests::Sandbox;

    /// The sum `pumpkin-codegraph index` prints for `HEAD`.
    fn sum(sandbox: &Sandbox) -> Result<String> {
        let printed = sandbox.run("pumpkin", &["index", "--commit", "HEAD"])?;
        Ok(printed.chars().take(16).collect())
    }

    #[test]
    fn a_search_compares_normalised_names() {
        for text in ["Set-Skin set_skin", "skin", "ŁUK-skin", "SKIN", "ski", ""] {
            for query in ["skin", "set_skin_set", "łuk_skin", "k", ""] {
                assert_eq!(same(text, query), norm(text) == query, "{text} {query}");
                let contains = norm(text).contains(query);
                assert_eq!(holds(text, query), contains, "{text} {query}");
            }
        }
    }

    #[test]
    fn the_last_part_of_a_key_is_enough() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let wit = "crates/pumpkin-plugin-wit/v0.2/server.wit";
        fs::write(
            sandbox.path("pumpkin").join(wit),
            "package pumpkin:plugin@0.2.1;\ninterface server { get-view-distance: func() -> u8; }\n",
        )?;
        let answer = sandbox.run("pumpkin", &["callers", "view_distance"])?;
        let lines: Vec<&str> = answer.lines().skip(1).collect();
        assert!(
            lines[0].starts_with("config networking.java.view_distance "),
            "{answer}"
        );
        assert_eq!(lines[1], "  reads (1)", "{answer}");
        let answer = sandbox.run("pumpkin", &["callees", "set-skin"])?;
        assert!(answer.contains("\n  implemented_by (1)\n"), "{answer}");
        Ok(())
    }

    #[test]
    fn an_answer_about_one_match_counts_the_others() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let answer = sandbox.run("pumpkin", &["fires", "BREAKEVENT"])?;
        assert!(answer.contains("\nevent BlockBreakEvent"), "{answer}");
        assert!(!answer.contains("other matches"), "{answer}");
        let answer = sandbox.run("pumpkin", &["fires", "Event"])?;
        let hint = "\n(other matches: 1; use `search Event`)\n";
        assert!(answer.ends_with(hint), "{answer}");
        Ok(())
    }

    #[test]
    fn a_search_lists_exact_matches_first_and_then_the_rest() -> Result<()> {
        let answer = Sandbox::new()?.run("pumpkin", &["search", "use_item"])?;
        let found: Vec<&str> = answer
            .lines()
            .skip(1)
            .filter_map(|l| l.split_whitespace().nth(1))
            .collect();
        assert_eq!(found[0], "use_item", "{answer}");
        assert!(found.contains(&"JavaClient::handle_use_item"), "{answer}");
        Ok(())
    }

    #[test]
    fn a_search_without_a_match_says_so() -> Result<()> {
        let answer = Sandbox::new()?.run("pumpkin", &["search", "nowhere"])?;
        assert!(
            answer.ends_with("\nnothing matches `nowhere`\n"),
            "{answer}"
        );
        Ok(())
    }

    #[test]
    fn an_answer_starts_with_the_graph_it_came_from() -> Result<()> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        let commit = sandbox.git(&["rev-parse", "--short=12", "HEAD"])?;
        let date = sandbox.git(&["log", "-1", "--format=%cs"])?;
        let header = |name: &str| -> Result<String> {
            Ok(format!(
                "pumpkin {name} @ {commit} · committed {date} · graph sha256:{} · built by pumpkin-codegraph {}\n",
                sum(&sandbox)?,
                env!("CARGO_PKG_VERSION")
            ))
        };
        for query in [
            ["fires", "PlayerInteractEvent"],
            ["search", "nothing like this"],
        ] {
            let head = sandbox.run("pumpkin", &[&query[..], &["--ref", "HEAD"]].concat())?;
            assert!(head.starts_with(&header("HEAD")?), "{head}");
            let release = [&query[..], &["--data", "../data", "--ref", "1.0.0"]].concat();
            let release = sandbox.run("elsewhere", &release)?;
            assert!(release.starts_with(&header("1.0.0")?), "{release}");
            // The same graph gives the same text, wherever it came from.
            assert!(head.lines().skip(1).eq(release.lines().skip(1)));
        }

        let local = sandbox.run("pumpkin", &["fires", "PlayerInteractEvent"])?;
        assert!(
            local.starts_with("pumpkin local @ working tree · graph sha256:"),
            "{local}"
        );

        let diff = sandbox.run("pumpkin", &["diff", "1.0.0", "HEAD"])?;
        let both = format!("from {}to   {}", header("1.0.0")?, header("HEAD")?);
        assert!(diff.starts_with(&both), "{diff}");
        Ok(())
    }

    #[test]
    fn no_docs_leaves_out_every_comment() -> Result<()> {
        let sandbox = Sandbox::new()?;
        // An event, a packet, a config key, a WIT function, a command and a permission.
        for (query, name, text) in [
            ("card", "PlayerInteractEvent", "Fired when a player clicks."),
            ("packet", "use_item", "Sent when the player uses"),
            ("config", "view_distance", "How far players see."),
            ("wit", "set-skin", "Updates the skin."),
            ("command", "time", "Query the time."),
            (
                "card",
                "permission:minecraft:command.time",
                "Query the time.",
            ),
        ] {
            let with = sandbox.run("pumpkin", &[query, name])?;
            assert!(with.contains(&format!("  /// {text}")), "{with}");
            let without = sandbox.run("pumpkin", &[query, name, "--no-docs"])?;
            let expected: Vec<&str> = with.lines().filter(|l| !l.starts_with("  /// ")).collect();
            assert_eq!(without.lines().collect::<Vec<_>>(), expected);
        }
        Ok(())
    }

    #[test]
    fn a_long_answer_is_cut_and_says_so() {
        let lines: Vec<String> = (0..4000).map(|i| format!("line {i}\n")).collect();
        let cut = limited(&lines.concat(), "warning: kept\n");
        let shown = cut.lines().filter(|l| l.starts_with("line ")).count();
        assert!(
            cut.len() <= LIMIT && cut.len() > LIMIT - 20,
            "{}",
            cut.len()
        );
        let end = format!(
            "\nline {}\n… {} more lines left out, an answer has at most 32 KB\nwarning: kept\n",
            shown - 1,
            4000 - shown
        );
        assert!(cut.ends_with(&end), "{}", &cut[cut.len() - 200..]);
        assert_eq!(limited("short\n", "warning: a\n"), "short\nwarning: a\n");
    }

    #[test]
    fn a_long_signature_leaves_room_for_the_rest() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let cases: Vec<String> = (0..5000).map(|i| format!("case-number-{i}")).collect();
        let wit = format!(
            "package pumpkin:plugin@0.2.1;\ninterface sounds {{\n  enum sound {{ {} }}\n}}\n",
            cases.join(", ")
        );
        fs::write(
            sandbox.path("pumpkin/crates/pumpkin-plugin-wit/v0.2/sounds.wit"),
            wit,
        )?;
        let answer = sandbox.run("pumpkin", &["wit", "sound"])?;
        assert!(
            answer.contains("  enum sound { case-number-0, "),
            "{answer}"
        );
        assert!(answer.contains("…\n"), "{answer}");
        assert!(answer.contains("\n  interface: sounds\n"), "{answer}");
        assert!(answer.len() < 4000, "{}", answer.len());
        Ok(())
    }

    #[test]
    fn many_warnings_are_counted() {
        let mut g = Graph::default();
        g.warnings = (0..15)
            .map(|i| format!("{i} {}", "x".repeat(500)))
            .collect();
        let text = warnings(&g);
        assert_eq!(text.lines().count(), 11);
        assert!(text.starts_with("warning: 0 xxx"), "{text}");
        assert!(text.ends_with("warning: 5 more\n"), "{text}");
        assert!(text.len() < 2000, "{}", text.len());
    }
}
