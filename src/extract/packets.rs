//! Java and Bedrock packets: ids per protocol, the struct, where the server dispatches
//! a serverbound packet and which handler runs, and where clientbound packets are built.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};
use syn::Expr;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use super::{CallNames, constructors, fields, obj, type_name};
use crate::defs::{Defs, StructDef};
use crate::graph::{Edge, Graph, Node};
use crate::source::{self, Ctx, Hooks, Platform, Source, SourceFile};

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let java = java_packets(src, defs, g);
    let bedrock = bedrock_packets(defs, g);
    let mut by_ident: HashMap<String, Vec<(String, Platform)>> = HashMap::new();
    for (ident, key) in java {
        by_ident
            .entry(ident)
            .or_default()
            .push((key, Platform::Java));
    }
    for (ident, key) in bedrock {
        by_ident
            .entry(ident)
            .or_default()
            .push((key, Platform::Bedrock));
    }

    let mut dispatch = Dispatch {
        by_ident: &by_ident,
        defs,
        g,
    };
    for file in src.files.iter().filter(|f| f.src_rel.starts_with("net/")) {
        source::walk(file, &mut dispatch);
    }
    let mut sends = Sends {
        by_ident: &by_ident,
        constructors: constructors(defs, by_ident.keys()),
        defs,
        g,
    };
    for file in &src.files {
        source::walk(file, &mut sends);
    }
}

/// Packet ids per direction and phase from `assets/packets.json`, plus the constant
/// aliases from the generated `packet.rs` (`LOGIN_START` -> `HELLO`).
struct JavaIds {
    protocol: i64,
    version: String,
    /// (direction, phase, vanilla name) -> id
    ids: BTreeMap<(String, String, String), i64>,
    /// (direction, phase, CONSTANT) -> vanilla name
    names: HashMap<(String, String, String), String>,
}

fn java_ids(src: &Source) -> Option<JavaIds> {
    let text = std::fs::read_to_string(src.root.join("assets/packets.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let mut ids = BTreeMap::new();
    let mut names = HashMap::new();
    for dir in ["serverbound", "clientbound"] {
        for (phase, packets) in json.get(dir)?.as_object()? {
            for (name, id) in packets.as_object()? {
                let id = id.as_i64()?;
                ids.insert((dir.to_string(), phase.clone(), name.clone()), id);
                names.insert(
                    (dir.to_string(), phase.clone(), name.to_uppercase()),
                    name.clone(),
                );
            }
        }
    }
    let packet_rs = src
        .files
        .iter()
        .find(|f| f.path.ends_with("generated/packet.rs"));
    if let Some(file) = packet_rs {
        aliases(file, &mut names);
    }
    let version = packet_rs
        .and_then(|f| {
            f.text
                .lines()
                .find_map(|l| l.split("JavaMinecraftVersion::V_").nth(1))
        })
        .map(|v| v.trim_end_matches(';').replace('_', "."))
        .unwrap_or_default();
    Some(JavaIds {
        protocol: json.get("version").and_then(Value::as_i64).unwrap_or(0),
        version,
        ids,
        names,
    })
}

/// Reads `pub const ALIAS: PacketId = CANONICAL;` from the generated packet module.
fn aliases(file: &SourceFile, names: &mut HashMap<(String, String, String), String>) {
    for item in &file.ast.items {
        let syn::Item::Mod(dir) = item else { continue };
        for item in dir.content.iter().flat_map(|(_, items)| items) {
            let syn::Item::Mod(phase) = item else {
                continue;
            };
            for item in phase.content.iter().flat_map(|(_, items)| items) {
                let syn::Item::Const(c) = item else { continue };
                if let Expr::Path(p) = &*c.expr
                    && let Some(target) = p.path.get_ident()
                {
                    let key = |name: String| (dir.ident.to_string(), phase.ident.to_string(), name);
                    if let Some(name) = names.get(&key(target.to_string())).cloned() {
                        names.insert(key(c.ident.to_string()), name);
                    }
                }
            }
        }
    }
}

/// Adds a node for every vanilla Java packet and links the structs that implement them.
/// Returns struct ident -> packet key.
fn java_packets(src: &Source, defs: &Defs, g: &mut Graph) -> Vec<(String, String)> {
    let Some(ids) = java_ids(src) else {
        g.warnings
            .push("assets/packets.json could not be read, so Java packets are missing".into());
        return Vec::new();
    };
    g.meta
        .insert("java_protocol".into(), ids.protocol.to_string());
    g.meta.insert("java_version".into(), ids.version.clone());
    for ((dir, phase, name), id) in &ids.ids {
        g.add(Node {
            key: java_key(dir, phase, name),
            kind: "java_packet".into(),
            name: name.clone(),
            data: obj(json!({
                "direction": dir, "phase": phase, "id": id, "id_hex": format!("0x{id:02X}"),
                "protocol": ids.protocol, "version": ids.version, "constant": name.to_uppercase(),
                "implemented": false,
            })),
            ..Node::default()
        });
    }
    let mut out = Vec::new();
    for s in defs
        .structs
        .iter()
        .filter(|s| s.krate == "pumpkin_protocol")
    {
        let Some((_, args)) = s.attrs.iter().find(|(n, _)| n == "java_packet") else {
            continue;
        };
        let Some((dir, phase, constant)) = java_const(src, s, args) else {
            continue;
        };
        let Some(name) = ids.names.get(&(dir.clone(), phase.clone(), constant)) else {
            continue;
        };
        let key = java_key(&dir, &phase, name);
        if let Some(node) = g.node_mut(&key) {
            node.file.clone_from(&s.file);
            node.line = s.line;
            node.doc.clone_from(&s.doc);
            node.signature.clone_from(&s.sig);
            node.data.insert("implemented".into(), Value::Bool(true));
            node.data.insert("struct".into(), json!(s.ident));
            node.data.insert("fields".into(), fields(s));
            out.push((s.ident.clone(), key));
        }
    }
    out
}

fn java_key(dir: &str, phase: &str, name: &str) -> String {
    format!("packet:java:{dir}:{phase}:{name}")
}

/// Direction, phase and constant named by `#[java_packet(..)]`.
fn java_const(src: &Source, s: &StructDef, args: &str) -> Option<(String, String, String)> {
    let parts: Vec<String> = args.split("::").map(|p| p.trim().to_string()).collect();
    let constant = parts.last()?.clone();
    let file = src.files.iter().find(|f| f.path == s.file)?;
    let first = parts.first()?;
    let full = file.uses.get(first).map_or_else(
        || parts.join("::"),
        |f| {
            std::iter::once(f.clone())
                .chain(parts[1..].iter().cloned())
                .collect::<Vec<_>>()
                .join("::")
        },
    );
    let segs: Vec<&str> = full.split("::").collect();
    let from_use = segs
        .iter()
        .position(|p| *p == "serverbound" || *p == "clientbound")
        .and_then(|i| Some((segs[i].to_string(), (*segs.get(i + 1)?).to_string())));
    let (dir, phase) = from_use.or_else(|| {
        // `java/server/play/foo.rs` -> serverbound, play
        let rel: Vec<&str> = s.src_rel.split('/').collect();
        let dir = match *rel.get(1)? {
            "server" => "serverbound",
            "client" => "clientbound",
            _ => return None,
        };
        Some((dir.to_string(), (*rel.get(2)?).to_string()))
    })?;
    Some((dir, phase, constant))
}

fn bedrock_packets(defs: &Defs, g: &mut Graph) -> Vec<(String, String)> {
    let protocol = defs
        .consts
        .get("CURRENT_BEDROCK_MC_PROTOCOL")
        .and_then(|c| c.first())
        .map(|c| c.value.clone())
        .unwrap_or_default();
    let version = defs
        .const_str("CURRENT_BEDROCK_MC_VERSION", "")
        .unwrap_or_default();
    g.meta.insert("bedrock_protocol".into(), protocol.clone());
    g.meta.insert("bedrock_version".into(), version.clone());
    let mut out = Vec::new();
    for s in defs
        .structs
        .iter()
        .filter(|s| s.krate == "pumpkin_protocol" && s.src_rel.starts_with("bedrock/"))
    {
        let Some((_, args)) = s.attrs.iter().find(|(n, _)| n == "packet") else {
            continue;
        };
        let Ok(id) = args.trim().parse::<i64>() else {
            continue;
        };
        let dir = if s.src_rel.starts_with("bedrock/server/") {
            "serverbound"
        } else if s.src_rel.starts_with("bedrock/client/") {
            "clientbound"
        } else {
            "both"
        };
        let key = format!("packet:bedrock:{dir}:{}", s.ident);
        g.add(Node {
            key: key.clone(),
            kind: "bedrock_packet".into(),
            name: s.ident.clone(),
            file: s.file.clone(),
            line: s.line,
            signature: s.sig.clone(),
            doc: s.doc.clone(),
            data: obj(json!({
                "direction": dir, "id": id, "id_hex": format!("0x{id:02X}"),
                "protocol": protocol, "version": version, "struct": s.ident,
                "implemented": true, "fields": fields(s),
            })),
        });
        out.push((s.ident.clone(), key));
    }
    out
}

/// Picks the packet a path names. The import behind the path gives the real name of a
/// renamed struct and, for a name that several phases or both editions have, which one.
fn pick<'a>(
    by_ident: &'a HashMap<String, Vec<(String, Platform)>>,
    file: &SourceFile,
    path: &syn::Path,
    platform: Option<Platform>,
) -> Option<&'a String> {
    let full = file.resolve(path);
    let ident = full
        .rsplit("::")
        .find(|s| s.starts_with(char::is_uppercase))?;
    let candidates = by_ident.get(ident)?;
    if let [(key, _)] = candidates.as_slice() {
        return Some(key);
    }
    let wanted = if full.contains("bedrock") {
        Some(Platform::Bedrock)
    } else if full.contains("java") {
        Some(Platform::Java)
    } else {
        platform
    };
    let mut edition = candidates.iter().filter(|(_, p)| Some(*p) == wanted);
    // `packet:java:serverbound:play:keep_alive` against `..::server::play::SKeepAlive`.
    let phase = |key: &str| {
        key.split(':')
            .nth(3)
            .is_some_and(|phase| full.contains(&format!("::{phase}::")))
    };
    edition
        .clone()
        .find(|(key, _)| phase(key))
        .or_else(|| edition.next())
        .map(|(key, _)| key)
}

struct Dispatch<'a> {
    by_ident: &'a HashMap<String, Vec<(String, Platform)>>,
    defs: &'a Defs,
    g: &'a mut Graph,
}

/// Paths written as `Foo::PACKET_ID` or `Foo::to_id(..)`, minus the last segment.
#[derive(Default)]
struct PacketRefs(Vec<syn::Path>);

impl<'ast> Visit<'ast> for PacketRefs {
    fn visit_path(&mut self, p: &'ast syn::Path) {
        if let Some(last) = p.segments.last()
            && (last.ident == "PACKET_ID" || last.ident == "to_id")
            && p.segments.len() >= 2
        {
            let mut prefix = p.clone();
            prefix.segments = p
                .segments
                .iter()
                .take(p.segments.len() - 1)
                .cloned()
                .collect();
            self.0.push(prefix);
        }
        visit::visit_path(self, p);
    }
}

impl Hooks for Dispatch<'_> {
    fn expr(&mut self, file: &SourceFile, ctx: &Ctx, e: &Expr) {
        match e {
            Expr::Match(m) => {
                for arm in &m.arms {
                    let mut refs = PacketRefs::default();
                    refs.visit_pat(&arm.pat);
                    if !refs.0.is_empty() {
                        let mut calls = CallNames::default();
                        calls.visit_expr(&arm.body);
                        self.arm(file, ctx, &refs.0, &calls.0, source::line(arm.pat.span()));
                    }
                }
            }
            Expr::If(i) => {
                let mut refs = PacketRefs::default();
                refs.visit_expr(&i.cond);
                if !refs.0.is_empty() {
                    let mut calls = CallNames::default();
                    calls.visit_block(&i.then_branch);
                    self.arm(file, ctx, &refs.0, &calls.0, source::line(i.cond.span()));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<'_> {
    fn arm(
        &mut self,
        file: &SourceFile,
        ctx: &Ctx,
        refs: &[syn::Path],
        names: &[String],
        line: u32,
    ) {
        let Some(dispatcher) = ctx.fn_key.clone() else {
            return;
        };
        if ctx.test {
            return;
        }
        let platform = ctx.platform(file);
        let handlers: Vec<&String> = names.iter().filter(|n| n.starts_with("handle_")).collect();
        for path in refs {
            let Some(packet) = pick(self.by_ident, file, path, platform).cloned() else {
                continue;
            };
            let clientbound = self.g.node(&packet).is_some_and(|n| {
                n.data.get("direction").and_then(Value::as_str) == Some("clientbound")
            });
            if clientbound {
                continue;
            }
            let dispatcher_key = self.defs.fn_node(self.g, &dispatcher);
            self.g.add_edge(Edge::new(
                &packet,
                &dispatcher_key,
                "dispatched_in",
                &file.path,
                line,
            ));
            if handlers.is_empty() {
                self.g.add_edge(
                    Edge::new(&packet, &dispatcher_key, "handled_by", &file.path, line)
                        .with("inline", true),
                );
                continue;
            }
            for ident in &handlers {
                let Some(handler) = self.find_handler(ident, file, platform) else {
                    continue;
                };
                let key = self.defs.fn_node(self.g, &handler);
                self.g.add_edge(
                    Edge::new(&packet, &key, "handled_by", &file.path, line)
                        .with("dispatcher", dispatcher_key.as_str()),
                );
            }
        }
    }

    /// The `handle_*` function an arm calls, preferring the same edition and crate.
    fn find_handler(
        &self,
        ident: &str,
        file: &SourceFile,
        platform: Option<Platform>,
    ) -> Option<String> {
        let dir = platform.map(|p| format!("net/{}/", p.as_str()));
        let mut best: Option<(u8, &str)> = None;
        for f in self.defs.fns_named(ident).filter(|f| !f.test) {
            let mut score = 0;
            if f.krate == file.krate {
                score += 1;
            }
            if dir.as_deref().is_some_and(|d| f.src_rel.starts_with(d)) {
                score += 2;
            }
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, &f.key));
            }
        }
        best.map(|(_, k)| k.to_string())
    }
}

struct Sends<'a> {
    by_ident: &'a HashMap<String, Vec<(String, Platform)>>,
    /// Associated functions that return the packet they belong to.
    constructors: HashSet<(String, String)>,
    defs: &'a Defs,
    g: &'a mut Graph,
}

impl Hooks for Sends<'_> {
    fn expr(&mut self, file: &SourceFile, ctx: &Ctx, e: &Expr) {
        let path = match e {
            Expr::Struct(s) => &s.path,
            // `CFoo::new(..)` builds the packet, `CFoo::to_id(..)` does not.
            Expr::Call(c) => match &*c.func {
                Expr::Path(p)
                    if type_name(&p.path).zip(p.path.segments.last()).is_some_and(
                        |(ty, last)| self.constructors.contains(&(ty, last.ident.to_string())),
                    ) =>
                {
                    &p.path
                }
                _ => return,
            },
            _ => return,
        };
        let Some(fn_key) = &ctx.fn_key else { return };
        if file.krate == "pumpkin_protocol" && !ctx.test {
            // The packet's own constructors and codecs.
            return;
        }
        let Some(packet) = pick(self.by_ident, file, path, ctx.platform(file)).cloned() else {
            return;
        };
        if self
            .g
            .node(&packet)
            .is_none_or(|n| n.data.get("direction").and_then(Value::as_str) == Some("serverbound"))
        {
            return;
        }
        let key = self.defs.fn_node(self.g, fn_key);
        let mut edge = Edge::new(&packet, &key, "sent_by", &file.path, source::line(e.span()));
        if let Some(p) = ctx.platform(file) {
            edge = edge.with("platform", p.as_str());
        }
        if ctx.test {
            edge = edge.with("test", true);
        }
        self.g.add_edge(edge);
    }
}
