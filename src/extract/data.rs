//! Generated game data: the public modules of `pumpkin-data` and which code uses each.

use std::collections::{BTreeSet, HashMap};

use serde_json::json;
use syn::spanned::Spanned;

use super::obj;
use crate::defs::Defs;
use crate::graph::{Edge, Graph, Node};
use crate::source::{self, Ctx, Hooks, Source, SourceFile};

const DATA_CRATE: &str = "pumpkin_data";

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let Some(lib) = src
        .files
        .iter()
        .find(|f| f.krate == DATA_CRATE && f.src_rel == "lib.rs")
    else {
        return;
    };
    let tables = Tables::read(src, lib);
    for (name, file) in &tables.modules {
        g.add(Node {
            key: format!("data:{name}"),
            kind: "data_table".into(),
            name: name.clone(),
            file: file.clone(),
            line: 0,
            signature: format!("pumpkin_data::{name}"),
            doc: String::new(),
            data: obj(json!({ "generated": file.contains("/generated/") })),
        });
    }
    let mut users = Users {
        tables: &tables,
        found: HashMap::new(),
    };
    for file in src.files.iter().filter(|f| f.krate != DATA_CRATE) {
        source::walk(file, &mut users);
    }
    for ((user, table), u) in users.found {
        let (src_key, file) = match user {
            User::Fn(key) => (defs.fn_node(g, &key), u.file.clone()),
            User::File(path) => (file_node(g, &path), path),
        };
        let mut edge = Edge::new(&src_key, &format!("data:{table}"), "uses", &file, u.line)
            .with(
                "items",
                json!(u.items.into_iter().take(20).collect::<Vec<_>>()),
            )
            .with("count", u.count);
        if u.test {
            edge = edge.with("test", true);
        }
        g.add_edge(edge);
    }
}

fn file_node(g: &mut Graph, path: &str) -> String {
    g.add(Node {
        key: format!("file:{path}"),
        kind: "file".into(),
        name: path.to_string(),
        file: path.to_string(),
        ..Node::default()
    })
}

/// The public modules of `pumpkin_data` and the root names they export.
struct Tables {
    /// module -> file it comes from
    modules: Vec<(String, String)>,
    /// root re-export (`Block`) -> module
    roots: HashMap<String, String>,
}

impl Tables {
    fn read(src: &Source, lib: &SourceFile) -> Self {
        let dir = lib.path.trim_end_matches("lib.rs").to_string();
        let mut modules = Vec::new();
        let mut roots = HashMap::new();
        let mut globs = Vec::new();
        for item in &lib.ast.items {
            match item {
                // Private modules count too: their items reach users through root re-exports.
                syn::Item::Mod(m) => {
                    let name = m.ident.to_string();
                    let declared =
                        m.attrs
                            .iter()
                            .find(|a| a.path().is_ident("path"))
                            .and_then(|a| match &a.meta {
                                syn::Meta::NameValue(nv) => {
                                    Some(source::tokens(&nv.value).trim_matches('"').to_string())
                                }
                                _ => None,
                            });
                    let path = match (declared, &m.content) {
                        (Some(p), _) => format!("{dir}{p}"),
                        (None, Some(_)) => lib.path.clone(),
                        (None, None) => format!("{dir}{name}.rs"),
                    };
                    if !modules.iter().any(|(n, _)| *n == name) {
                        modules.push((name, path));
                    }
                }
                syn::Item::Use(u) if matches!(u.vis, syn::Visibility::Public(_)) => {
                    use_roots(&u.tree, &mut Vec::new(), &mut roots, &mut globs);
                }
                _ => {}
            }
        }
        // Names that a glob re-export (`pub use advancement::*`) brings to the root.
        for module in globs {
            let Some((_, path)) = modules.iter().find(|(m, _)| *m == module) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(src.root.join(path)) else {
                continue;
            };
            for line in text.lines() {
                let mut words = line.split_whitespace();
                if words.next() != Some("pub") {
                    continue;
                }
                if let (
                    Some("struct" | "enum" | "const" | "static" | "fn" | "type" | "trait"),
                    Some(name),
                ) = (words.next(), words.next())
                {
                    let name: String = name
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    roots.entry(name).or_insert_with(|| module.clone());
                }
            }
        }
        Self { modules, roots }
    }

    /// The module a `pumpkin_data::..` path reads, and the item it names.
    fn table(&self, path: &str) -> Option<(String, String)> {
        let mut segs = path.split("::");
        if segs.next()? != DATA_CRATE {
            return None;
        }
        let first = segs.next()?;
        let item = segs.next().unwrap_or("").to_string();
        if self.modules.iter().any(|(m, _)| m == first) {
            return Some((first.to_string(), item));
        }
        self.roots
            .get(first)
            .map(|m| (m.clone(), first.to_string()))
    }
}

fn use_roots(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    roots: &mut HashMap<String, String>,
    globs: &mut Vec<String>,
) {
    let module = || {
        prefix
            .iter()
            .find(|s| !matches!(s.as_str(), "crate" | "self" | "super"))
            .cloned()
            .unwrap_or_default()
    };
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_roots(&p.tree, prefix, roots, globs);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            roots.insert(n.ident.to_string(), module());
        }
        syn::UseTree::Rename(r) => {
            let mut m = module();
            if m.is_empty() {
                m = r.ident.to_string();
            }
            roots.insert(r.rename.to_string(), m);
        }
        syn::UseTree::Glob(_) => globs.push(module()),
        syn::UseTree::Group(gr) => {
            for t in &gr.items {
                use_roots(t, prefix, roots, globs);
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum User {
    Fn(String),
    File(String),
}

#[derive(Default)]
struct Usage {
    file: String,
    line: u32,
    count: u32,
    items: BTreeSet<String>,
    test: bool,
}

struct Users<'a> {
    tables: &'a Tables,
    found: HashMap<(User, String), Usage>,
}

impl Users<'_> {
    fn record(&mut self, file: &SourceFile, ctx: &Ctx, full: &str, line: u32) {
        let Some((table, item)) = self.tables.table(full) else {
            return;
        };
        let user = ctx
            .fn_key
            .clone()
            .map_or_else(|| User::File(file.path.clone()), User::Fn);
        let u = self.found.entry((user, table)).or_default();
        if u.count == 0 {
            u.file.clone_from(&file.path);
            u.line = line;
            u.test = ctx.test;
        }
        u.count += 1;
        if !item.is_empty() {
            u.items.insert(item);
        }
    }
}

impl Hooks for Users<'_> {
    fn path(&mut self, file: &SourceFile, ctx: &Ctx, p: &syn::Path) {
        if p.segments.len() < 2 && !file.uses.contains_key(&p.segments[0].ident.to_string()) {
            return;
        }
        let full = file.resolve(p);
        if full.starts_with("pumpkin_data::") {
            self.record(file, ctx, &full, source::line(p.span()));
        }
    }

    fn item_use(&mut self, file: &SourceFile, ctx: &Ctx, u: &syn::ItemUse) {
        let mut paths = Vec::new();
        flatten_use(&u.tree, &mut Vec::new(), &mut paths);
        for p in paths {
            let full = file.absolute(&p);
            if full.starts_with("pumpkin_data::") {
                self.record(file, ctx, &full, source::line(u.use_token.span));
            }
        }
    }
}

fn flatten_use(tree: &syn::UseTree, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten_use(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let mut full = prefix.clone();
            if n.ident != "self" {
                full.push(n.ident.to_string());
            }
            out.push(full);
        }
        syn::UseTree::Rename(r) => {
            let mut full = prefix.clone();
            full.push(r.ident.to_string());
            out.push(full);
        }
        syn::UseTree::Glob(_) => out.push(prefix.clone()),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                flatten_use(t, prefix, out);
            }
        }
    }
}
