//! What changed between two graphs, with the public plugin API, events, packets, config
//! and commands first.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde_json::Value;

use crate::extract::short;
use crate::graph::{Graph, Node, s};
use crate::sanitize::{TEXT, cut};

pub struct Section {
    /// Its name in a question.
    pub id: &'static str,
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

/// Id and title of each section, and the node kinds it covers.
pub const SECTIONS: [(&str, &str, &[&str]); 8] = [
    ("wit", "Plugin API (WIT)", &["wit_function", "wit_type"]),
    ("sdk", "Plugin SDK", &["api"]),
    ("events", "Plugin events", &["event"]),
    ("packets", "Packets", &["java_packet", "bedrock_packet"]),
    ("config", "Config", &["config"]),
    (
        "commands",
        "Commands and permissions",
        &["command", "permission"],
    ),
    (
        "registries",
        "Registries",
        &["block", "block_entity", "item", "entity", "goal"],
    ),
    ("data", "Generated data", &["data_table"]),
];

/// The sections of what changed. Without `docs` it does not matter which nodes have a comment.
pub fn diff(a: &Graph, b: &Graph, docs: bool) -> Vec<Section> {
    SECTIONS
        .iter()
        .map(|(id, title, kinds)| {
            let fa = fingerprints(a, kinds, docs);
            let fb = fingerprints(b, kinds, docs);
            let mut section = Section {
                id,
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
fn fingerprints(g: &Graph, kinds: &[&str], docs: bool) -> BTreeMap<String, (String, Fields)> {
    g.nodes
        .iter()
        .filter(|n| kinds.contains(&n.kind.as_str()))
        .map(|n| (n.key.clone(), (label(n), fields(g, n, docs))))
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

fn fields(g: &Graph, n: &Node, docs: bool) -> Fields {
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
    let documented = Field::Text((docs && !n.doc.is_empty()).to_string());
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

/// A signature longer than this is compared member by member.
const LONG: usize = 160;

/// The fields, cases or parameters in a signature, and what stands around them.
fn members(signature: &str) -> BTreeSet<String> {
    let mut parts = vec![String::new()];
    let (mut brackets, mut angles) = (0, 0);
    let mut previous = ' ';
    for c in signature.chars() {
        let outer = match c {
            '(' | '[' | '{' => {
                brackets += 1;
                brackets == 1
            }
            ')' | ']' | '}' => {
                brackets -= 1;
                brackets == 0
            }
            ',' | ';' => brackets <= 1,
            _ => false,
        };
        match c {
            '<' => angles += 1,
            '>' if previous != '-' => angles -= 1,
            _ => {}
        }
        previous = c;
        if outer && angles == 0 {
            parts.push(String::new());
        } else if let Some(part) = parts.last_mut() {
            part.push(c);
        }
    }
    let parts = parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
    parts.map(|p| format!("`{p}`")).collect()
}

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
                    let delta = delta(&members(before), &members(v));
                    parts.push(if delta.is_empty() {
                        "members in another order".into()
                    } else {
                        format!("members {delta}")
                    });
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

/// Bytes of the entries on one page of an answer.
const PAGE: usize = 24 * 1024;

/// `sections`, which is what changed from `a` to `b`, as an answer: the counts of every section,
/// or one page of the entries of `section`.
pub fn answer(
    a: &Graph,
    b: &Graph,
    sections: &[Section],
    section: Option<&str>,
    page: usize,
) -> Result<String> {
    let ids = SECTIONS.map(|(id, ..)| id).join(", ");
    let Some(id) = section else {
        let mut out = String::from("section     added  removed  changed\n");
        for s in sections {
            let (added, removed, changed) = (s.added.len(), s.removed.len(), s.changed.len());
            let _ = writeln!(
                out,
                "{:<10} {added:>6} {removed:>8} {changed:>8}  {}",
                s.id, s.title
            );
        }
        let _ = writeln!(out, "protocols: {} → {}", protocols(a), protocols(b));
        let _ = writeln!(out, "Other changes to the code are not counted.");
        let _ = writeln!(out, "The entries come one section at a time: {ids}.");
        return Ok(out);
    };
    let Some(s) = sections.iter().find(|s| s.id == id) else {
        bail!("`{id}` is not a section: {ids}");
    };
    let entries = [("+", &s.added), ("-", &s.removed), ("~", &s.changed)];
    let mut pages = vec![String::new()];
    for (sign, entry) in entries
        .iter()
        .flat_map(|(sign, list)| list.iter().map(move |e| (sign, e)))
    {
        let line = format!("{sign} {}\n", cut(entry, TEXT));
        match pages.last_mut() {
            Some(page) if page.len() + line.len() <= PAGE => page.push_str(&line),
            _ => pages.push(line),
        }
    }
    let of = pages.len();
    let Some(text) = page.checked_sub(1).and_then(|i| pages.get(i)) else {
        bail!("there is no page {page}, {id} has {of}");
    };
    Ok(format!(
        "{}: {} added, {} removed, {} changed, page {page} of {of}\n{text}",
        s.title,
        s.added.len(),
        s.removed.len(),
        s.changed.len()
    ))
}

fn protocols(g: &Graph) -> String {
    let m = |k: &str| g.meta.get(k).map_or("", String::as_str);
    format!(
        "Java {} ({}), Bedrock {} ({})",
        m("java_protocol"),
        m("java_version"),
        m("bedrock_protocol"),
        m("bedrock_version")
    )
}

/// Header facts of a graph for the report.
fn describe(g: &Graph) -> String {
    let m = |k: &str| g.meta.get(k).map_or("", String::as_str);
    let commit = g
        .meta
        .get("commit")
        .map_or("working tree", |c| c.get(..9).unwrap_or(c));
    format!(
        "`{commit}` ({}), {}",
        m("commit_date").get(..10).unwrap_or("now"),
        protocols(g)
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

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;
    use crate::tests::Sandbox;

    fn answer(a: &Graph, b: &Graph, section: Option<&str>, page: usize) -> Result<String> {
        super::answer(a, b, &diff(a, b, true), section, page)
    }

    /// A graph with the config keys `ids`, each with `default` as its default value.
    fn config(ids: std::ops::Range<u32>, default: &str) -> Graph {
        let mut g = Graph::default();
        for id in ids {
            let mut node = Node {
                key: format!("config:section.key_{id:04}"),
                kind: "config".into(),
                name: format!("section.key_{id:04}"),
                file: "crates/pumpkin-config/src/lib.rs".into(),
                line: id,
                ..Node::default()
            };
            node.data.insert("default".into(), default.into());
            g.add(node);
        }
        g.finish();
        g
    }

    #[test]
    fn without_docs_a_new_comment_is_no_change() {
        let graph = |doc: &str| {
            let mut g = Graph::default();
            g.add(Node {
                key: "api:Color".into(),
                kind: "api".into(),
                name: "Color".into(),
                doc: doc.into(),
                ..Node::default()
            });
            g
        };
        let changed = |docs| {
            let sections = diff(&graph(""), &graph("A colour."), docs);
            sections.iter().map(|s| s.changed.len()).sum::<usize>()
        };
        assert_eq!((changed(true), changed(false)), (1, 0));
    }

    #[test]
    fn without_a_section_the_answer_is_the_counts() -> Result<()> {
        let (a, b) = (config(0..700, "1"), config(100..1000, "2"));
        let answer = answer(&a, &b, None, 1)?;
        let row = answer
            .lines()
            .find(|l| l.starts_with("config "))
            .context("a row")?;
        let row: Vec<&str> = row.split_whitespace().collect();
        assert_eq!(row, ["config", "300", "100", "600", "Config"]);
        assert!(answer.lines().count() < 15, "{answer}");
        assert!(answer.contains("wit, sdk, events, packets, config, commands, registries, data"));
        // Zeros do not mean that the code is the same.
        assert!(answer.contains("Other changes to the code are not counted."));
        Ok(())
    }

    #[test]
    fn the_pages_of_a_section_hold_every_entry_once() -> Result<()> {
        let (a, b) = (config(0..700, "1"), config(100..1000, "2"));
        let first = answer(&a, &b, Some("config"), 1)?;
        let title = "Config: 300 added, 100 removed, 600 changed, page 1 of 4\n";
        assert!(first.starts_with(title), "{first}");
        let mut entries = Vec::new();
        for page in 1..=4 {
            let text = answer(&a, &b, Some("config"), page)?;
            assert!(text.len() <= PAGE + 200, "{}", text.len());
            entries.extend(text.lines().skip(1).map(str::to_string));
        }
        let count = |sign: &str| entries.iter().filter(|e| e.starts_with(sign)).count();
        assert_eq!((count("+ "), count("- "), count("~ ")), (300, 100, 600));
        let all = entries.len();
        entries.sort();
        entries.dedup();
        assert_eq!((all, entries.len()), (1000, 1000));
        let changed = "~ config `section.key_0100` (crates/pumpkin-config/src/lib.rs:100): \
                       default `1` → `2`";
        assert!(entries.iter().any(|e| e == changed), "{:?}", entries.last());

        for page in [0, 5] {
            let refused = answer(&a, &b, Some("config"), page)
                .err()
                .context("a page")?;
            assert_eq!(
                refused.to_string(),
                format!("there is no page {page}, config has 4")
            );
        }
        assert_eq!(
            answer(&a, &a, Some("config"), 1)?,
            "Config: 0 added, 0 removed, 0 changed, page 1 of 1\n"
        );
        let refused = answer(&a, &b, Some("nothing"), 1)
            .err()
            .context("a section")?;
        assert!(
            refused
                .to_string()
                .starts_with("`nothing` is not a section: wit, sdk, ")
        );
        Ok(())
    }

    #[test]
    fn a_long_signature_is_compared_by_its_members() {
        let long: Vec<String> = (0..40).map(|i| format!("case-{i}")).collect();
        let long = long.join(", ");
        let change = |old: &str, new: &str| {
            let fields = |text: &str| {
                assert!(text.len() > LONG);
                Fields::from([("signature", Field::Text(text.to_string()))])
            };
            changes(&fields(old), &fields(new))
        };
        assert_eq!(
            change(
                &format!("enum e {{ a, {long}, b, }}"),
                &format!("enum e {{ {long}, b, c }}")
            ),
            "members +`c` -`a`"
        );
        assert_eq!(
            change(
                &format!("record r {{ x: tuple<s32, list<s32>>, {long} }}"),
                &format!("record r {{ x: tuple<s32, list<u8>>, {long} }}")
            ),
            "members +`x: tuple<s32, list<u8>>` -`x: tuple<s32, list<s32>>`"
        );
        assert_eq!(
            change(
                &format!("f: func(a: u8, {long}) -> result<u8, string>;"),
                &format!("f: func(a: u8, b: u8, {long}) -> result<u8, error>;")
            ),
            "members +`-> result<u8, error>`, +`b: u8` -`-> result<u8, string>`"
        );
        assert_eq!(
            change(
                &format!("enum e {{ a, b, {long} }}"),
                &format!("enum e {{ b, a, {long} }}")
            ),
            "members in another order"
        );
    }

    #[test]
    fn a_section_can_be_asked_for() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let fire = "crates/pumpkin-core/src/net/bedrock/play/inventory_action.rs";
        std::fs::write(sandbox.path("pumpkin").join(fire), "")?;
        let events = ["diff", "HEAD", "local", "--section", "events"];
        let answer = sandbox.run("pumpkin", &events)?;
        let lines: Vec<&str> = answer.lines().collect();
        assert!(lines[0].starts_with("from pumpkin HEAD @ "), "{answer}");
        assert!(
            lines[1].starts_with("to   pumpkin local @ working tree"),
            "{answer}"
        );
        assert_eq!(
            lines[2],
            "Plugin events: 0 added, 0 removed, 1 changed, page 1 of 1"
        );
        assert!(
            lines[3].starts_with("~ event `PlayerInteractEvent`"),
            "{answer}"
        );
        assert!(lines[3].ends_with("fired in -bedrock net::bedrock::play::inventory_action::BedrockClient::handle_inventory_action"), "{answer}");
        let error = sandbox.fail("pumpkin", &[&events[..], &["--page", "2"]].concat())?;
        assert_eq!(error, "there is no page 2, events has 1");
        for page in ["two", "-1", "99999999999999999999"] {
            let page = format!("--page={page}");
            let error = sandbox.fail("pumpkin", &[&events[..], &[&page]].concat())?;
            assert!(error.contains("is not a page number"), "{error}");
        }
        Ok(())
    }
}
