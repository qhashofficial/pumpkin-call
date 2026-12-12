//! What changed between two graphs, with the public plugin API, events, packets, config
//! and commands first.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value;

use crate::extract::short;
use crate::graph::{Graph, Node, s};

pub struct Section {
    pub title: &'static str,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

impl Section {
    pub const fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// Sections of the report and the node kinds each covers.
const SECTIONS: [(&str, &[&str]); 8] = [
    ("Plugin API (WIT)", &["wit_function", "wit_type"]),
    ("Plugin SDK", &["api"]),
    ("Plugin events", &["event"]),
    ("Packets", &["java_packet", "bedrock_packet"]),
    ("Config", &["config"]),
    ("Commands and permissions", &["command", "permission"]),
    (
        "Registries",
        &["block", "block_entity", "item", "entity", "goal"],
    ),
    ("Generated data", &["data_table"]),
];

pub fn diff(a: &Graph, b: &Graph) -> Vec<Section> {
    SECTIONS
        .iter()
        .map(|(title, kinds)| {
            let fa = fingerprints(a, kinds);
            let fb = fingerprints(b, kinds);
            let mut section = Section {
                title,
                added: Vec::new(),
                removed: Vec::new(),
                changed: Vec::new(),
            };
            for (key, (label, fields)) in &fb {
                match fa.get(key) {
                    None => section.added.push(label.clone()),
                    Some((_, old)) if old != fields => section
                        .changed
                        .push(format!("{label}: {}", changes(old, fields))),
                    Some(_) => {}
                }
            }
            for (key, (label, _)) in &fa {
                if !fb.contains_key(key) {
                    section.removed.push(label.clone());
                }
            }
            section
        })
        .collect()
}

/// A compared property of a node: one value, or a set whose members come and go.
#[derive(PartialEq)]
enum Field {
    Text(String),
    Set(BTreeSet<String>),
}

type Fields = BTreeMap<&'static str, Field>;

/// Per node: a label and the fields compared between refs.
fn fingerprints(g: &Graph, kinds: &[&str]) -> BTreeMap<String, (String, Fields)> {
    g.nodes
        .iter()
        .filter(|n| kinds.contains(&n.kind.as_str()))
        .map(|n| (n.key.clone(), (label(n), fields(g, n))))
        .collect()
}

fn label(n: &Node) -> String {
    let where_ = if n.file.is_empty() {
        String::new()
    } else {
        format!(" ({}:{})", n.file, n.line)
    };
    match n.kind.as_str() {
        "java_packet" => format!(
            "java {} {} `{}` {}{where_}",
            s(&n.data, "direction"),
            s(&n.data, "phase"),
            n.name,
            s(&n.data, "id_hex")
        ),
        "bedrock_packet" => format!(
            "bedrock {} `{}` {}{where_}",
            s(&n.data, "direction"),
            n.name,
            s(&n.data, "id_hex")
        ),
        "wit_function" | "wit_type" => {
            let q = s(&n.data, "qualified");
            format!(
                "{} `{}/{}`{where_}",
                s(&n.data, "api"),
                s(&n.data, "interface"),
                if q.is_empty() { &n.name } else { q }
            )
        }
        "command" => format!("`/{}`{where_}", n.name),
        _ => format!("{} `{}`{where_}", n.kind.replace('_', " "), n.name),
    }
}

/// Stable name of a function across refs: module path, type and name, without the crate.
fn fn_id(g: &Graph, key: &str) -> String {
    g.node(key).map_or_else(
        || key.to_string(),
        |n| {
            let p = s(&n.data, "path");
            if p.is_empty() {
                n.name.clone()
            } else {
                p.to_string()
            }
        },
    )
}

fn data_str(n: &Node, key: &str) -> String {
    match n.data.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

fn fields(g: &Graph, n: &Node) -> Fields {
    let text = |key: &str| Field::Text(data_str(n, key));
    // A list of names, or of fields as `name: type`.
    let list = |key: &str| {
        let items = n.data.get(key).and_then(Value::as_array);
        Field::Set(
            items
                .into_iter()
                .flatten()
                .map(
                    |x| match (x.as_str(), x["name"].as_str(), x["type"].as_str()) {
                        (Some(s), ..) => s.to_string(),
                        (_, name, ty) => format!("{}: {}", name.unwrap_or(""), ty.unwrap_or("")),
                    },
                )
                .collect(),
        )
    };
    let outs = |kind: &str| {
        let edges = g.out_edges(&n.key).filter(|e| e.kind == kind);
        Field::Set(edges.map(|e| fn_id(g, &e.dst)).collect())
    };
    let documented = Field::Text((!n.doc.is_empty()).to_string());
    let signature = Field::Text(n.signature.clone());
    let mut f = Fields::new();
    match n.kind.as_str() {
        "java_packet" | "bedrock_packet" => {
            f.insert("id", text("id_hex"));
            f.insert("implemented", text("implemented"));
            f.insert("struct", text("struct"));
            f.insert("handler", outs("handled_by"));
        }
        "wit_function" | "wit_type" => {
            f.insert("signature", signature);
            f.insert("documented", documented);
            f.insert("since", text("since"));
            f.insert("host", outs("implemented_by"));
        }
        "api" => {
            f.insert("signature", signature);
            f.insert("documented", documented);
            f.insert("fields", list("fields"));
            f.insert("variants", list("variants"));
        }
        "event" => {
            f.insert("cancellable", text("cancellable"));
            f.insert("wasm", Field::Text(n.data.contains_key("wasm").to_string()));
            f.insert("fields", list("fields"));
            let sites = g
                .in_edges(&n.key)
                .filter(|e| e.kind == "fires" && e.data.get("test").is_none());
            f.insert(
                "fired in",
                Field::Set(
                    sites
                        .map(|e| format!("{} {}", s(&e.data, "platform"), fn_id(g, &e.src)))
                        .collect(),
                ),
            );
        }
        "config" => {
            f.insert("type", text("type"));
            f.insert("default", text("default"));
            f.insert("aliases", list("aliases"));
        }
        "command" => {
            f.insert("permission", text("permission"));
            f.insert("default", text("default"));
            f.insert("registered", text("registered"));
            f.insert("executors", outs("executed_by"));
        }
        "permission" => {
            f.insert("default", text("default"));
        }
        "block" | "item" => {
            f.insert("ids", list("ids"));
            f.insert("hooks", list("hooks"));
        }
        "block_entity" => {
            f.insert("id", text("id"));
        }
        "entity" => {
            f.insert("type", text("rust_type"));
            let goals = g.out_edges(&n.key).filter(|e| e.kind == "has_goal");
            f.insert("goals", Field::Set(goals.map(|e| e.dst.clone()).collect()));
        }
        "goal" => {
            f.insert("hooks", list("hooks"));
        }
        _ => {}
    }
    f
}

/// A signature longer than this is a whole WIT resource and is compared member by member.
const LONG: usize = 160;

fn changes(old: &Fields, new: &Fields) -> String {
    let none = BTreeSet::new();
    let mut parts = Vec::new();
    for (k, v) in new {
        let before = old.get(k);
        if before == Some(v) {
            continue;
        }
        match (before, v) {
            (Some(Field::Set(old)), Field::Set(new)) => {
                parts.push(format!("{k} {}", delta(old, new)));
            }
            (_, Field::Set(new)) => parts.push(format!("{k} {}", delta(&none, new))),
            (before, Field::Text(v)) => {
                let before = match before {
                    Some(Field::Text(text)) => text.as_str(),
                    _ => "",
                };
                if *k == "signature" && (before.len() > LONG || v.len() > LONG) {
                    let members = |text: &str| -> BTreeSet<String> {
                        let members = text.split(';').map(str::trim);
                        members
                            .filter(|m| !m.is_empty())
                            .map(|m| format!("`{}`", short(m)))
                            .collect()
                    };
                    parts.push(format!("members {}", delta(&members(before), &members(v))));
                } else {
                    parts.push(format!("{k} `{}` → `{}`", short(before), short(v)));
                }
            }
        }
    }
    parts.join("; ")
}

/// What `new` gained and lost against `old`, as `+a, +b -c`.
fn delta(old: &BTreeSet<String>, new: &BTreeSet<String>) -> String {
    let side = |sign: &str, items: Vec<&String>| {
        let marked: Vec<String> = items.iter().map(|i| format!("{sign}{i}")).collect();
        marked.join(", ")
    };
    let sides = [
        side("+", new.difference(old).collect()),
        side("-", old.difference(new).collect()),
    ];
    sides
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Header facts of a graph for the report.
fn describe(g: &Graph) -> String {
    let m = |k: &str| g.meta.get(k).map_or("", String::as_str);
    let commit = g
        .meta
        .get("commit")
        .map_or("working tree", |c| c.get(..9).unwrap_or(c));
    format!(
        "`{commit}` ({}), Java {} ({}), Bedrock {} ({})",
        m("commit_date").get(..10).unwrap_or("now"),
        m("java_protocol"),
        m("java_version"),
        m("bedrock_protocol"),
        m("bedrock_version"),
    )
}

/// Entries listed per group; the rest are counted.
const LIMIT: usize = 200;

/// The report on what changed from `a` to `b`, from the sections [`diff`] found.
pub fn markdown(title: &str, a: &Graph, b: &Graph, sections: &[Section]) -> String {
    let mut out = format!(
        "# {title}\n\n- from: {}\n- to: {}\n\n",
        describe(a),
        describe(b)
    );
    out.push_str("| area | added | removed | changed |\n| --- | --- | --- | --- |\n");
    for sct in sections {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            sct.title,
            sct.added.len(),
            sct.removed.len(),
            sct.changed.len()
        );
    }
    for sct in sections.iter().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "\n## {}\n", sct.title);
        for (name, list) in [
            ("Added", &sct.added),
            ("Removed", &sct.removed),
            ("Changed", &sct.changed),
        ] {
            if list.is_empty() {
                continue;
            }
            let _ = writeln!(out, "### {name} ({})\n", list.len());
            for item in list.iter().take(LIMIT) {
                let _ = writeln!(out, "- {item}");
            }
            if list.len() > LIMIT {
                let _ = writeln!(out, "- … {} more", list.len() - LIMIT);
            }
            out.push('\n');
        }
    }
    out
}
