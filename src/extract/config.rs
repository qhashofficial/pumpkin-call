//! Config keys from `pumpkin-config` and the code that reads each one.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::json;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Member, Pat};

use super::obj;
use crate::defs::{Defs, FieldDef, StructDef};
use crate::graph::{Edge, Graph, Node};
use crate::source::{self, Ctx, FnItem, Hooks, Source, SourceFile};

const CONFIG_CRATE: &str = "pumpkin_config";

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let structs: HashMap<&str, &StructDef> = defs
        .structs
        .iter()
        .filter(|s| s.krate == CONFIG_CRATE)
        .map(|s| (s.ident.as_str(), s))
        .collect();
    if structs.is_empty() {
        return;
    }
    let defaults = defaults(src);
    let mut tree = Tree {
        structs: &structs,
        defaults: &defaults,
        prefixes: HashMap::new(),
        seen: HashSet::new(),
    };
    for (root, toml) in roots(src, defs) {
        tree.walk(g, &root, "", &toml);
    }

    let resolver = Resolver::new(src, defs, &structs, &tree.prefixes);
    let mut reads = Reads {
        r: &resolver,
        defs,
        g,
        stack: Vec::new(),
    };
    for file in src.files.iter().filter(|f| f.krate != CONFIG_CRATE) {
        source::walk(file, &mut reads);
    }
}

/// Structs that implement `LoadConfiguration`, with the file name they load.
fn roots(src: &Source, defs: &Defs) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for imp in defs.impls.iter().filter(|i| {
        i.krate == CONFIG_CRATE && i.trait_ident.as_deref() == Some("LoadConfiguration")
    }) {
        let file = src.files.iter().find(|f| f.path == imp.file);
        let toml = file
            .and_then(|f| {
                f.text
                    .lines()
                    .skip(imp.line as usize)
                    .take(20)
                    .find_map(|l| l.split("Path::new(\"").nth(1))
                    .and_then(|r| r.split('"').next())
            })
            .unwrap_or("")
            .to_string();
        out.push((imp.self_ty.clone(), toml));
    }
    out
}

/// `(struct, field) -> default value` from `impl Default` bodies in the config crate.
/// A shorthand field (`Self { view_distance, .. }`) takes the value of its `let`.
fn defaults(src: &Source) -> HashMap<(String, String), String> {
    #[derive(Default)]
    struct D {
        found: HashMap<(String, String), String>,
        locals: HashMap<String, String>,
    }
    impl Hooks for D {
        fn fn_enter(&mut self, _file: &SourceFile, _ctx: &Ctx, _f: FnItem<'_>) {
            self.locals.clear();
        }

        fn local(&mut self, file: &SourceFile, _ctx: &Ctx, l: &syn::Local) {
            if let (Pat::Ident(id), Some(init)) = (&l.pat, &l.init) {
                self.locals
                    .insert(id.ident.to_string(), file.snippet(init.expr.span()));
            }
        }

        fn expr(&mut self, file: &SourceFile, ctx: &Ctx, e: &Expr) {
            if ctx.trait_.as_deref() != Some("Default") {
                return;
            }
            let (Expr::Struct(s), Some(ty)) = (e, &ctx.self_ty) else {
                return;
            };
            let named = s.path.segments.last().map(|x| x.ident.to_string());
            if named.as_deref() != Some("Self") && named.as_ref() != Some(ty) {
                return;
            }
            for f in &s.fields {
                if let Member::Named(id) = &f.member {
                    let name = id.to_string();
                    let text = file.snippet(f.expr.span());
                    let value = self.locals.get(&text).cloned().unwrap_or(text);
                    self.found.insert((ty.clone(), name), value);
                }
            }
        }
    }
    let mut d = D::default();
    for file in src.files.iter().filter(|f| f.krate == CONFIG_CRATE) {
        source::walk(file, &mut d);
    }
    d.found
}

fn attr_value(attrs: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs {
        let mut rest = a.as_str();
        while let Some(i) = rest.find(name) {
            rest = &rest[i + name.len()..];
            let after = rest.trim_start();
            if let Some(v) = after.strip_prefix('=')
                && let Some(v) = v.trim_start().strip_prefix('"')
                && let Some(end) = v.find('"')
            {
                out.push(v[..end].to_string());
            }
        }
    }
    out
}

fn is_flatten(f: &FieldDef) -> bool {
    f.attrs.iter().any(|a| a.contains("flatten"))
}

fn toml_name(f: &FieldDef) -> String {
    attr_value(&f.attrs, "rename")
        .into_iter()
        .next()
        .unwrap_or_else(|| f.name.clone())
}

struct Tree<'a> {
    structs: &'a HashMap<&'a str, &'a StructDef>,
    defaults: &'a HashMap<(String, String), String>,
    /// Config struct -> key prefixes where it appears.
    prefixes: HashMap<String, Vec<String>>,
    seen: HashSet<String>,
}

impl Tree<'_> {
    fn child_struct(&self, f: &FieldDef) -> Option<String> {
        f.ty_idents
            .iter()
            .find(|i| self.structs.contains_key(i.as_str()))
            .cloned()
    }

    fn walk(&mut self, g: &mut Graph, ty: &str, prefix: &str, toml: &str) {
        self.prefixes
            .entry(ty.to_string())
            .or_default()
            .push(prefix.to_string());
        if !self.seen.insert(format!("{ty}@{prefix}")) {
            return;
        }
        let Some(s) = self.structs.get(ty).copied() else {
            return;
        };
        for f in &s.fields {
            let child = self.child_struct(f);
            if is_flatten(f) {
                if let Some(c) = child {
                    self.walk(g, &c, prefix, toml);
                }
                continue;
            }
            let key = format!("{prefix}{}", toml_name(f));
            let default = self.defaults.get(&(s.ident.clone(), f.name.clone()));
            // `#[serde(alias)]` and `#[toml(alias)]` often repeat the same name.
            let aliases: BTreeSet<String> = attr_value(&f.attrs, "alias").into_iter().collect();
            g.add(Node {
                key: format!("config:{key}"),
                kind: "config".into(),
                name: key.clone(),
                file: s.file.clone(),
                line: f.line,
                signature: format!("{}: {}", f.name, f.ty),
                doc: f.doc.clone(),
                data: obj(json!({
                    "type": f.ty, "struct": s.ident, "field": f.name, "toml": toml,
                    "default": default, "aliases": aliases,
                    "section": child.is_some(),
                })),
            });
            if let Some(c) = child {
                self.walk(g, &c, &format!("{key}."), toml);
            }
        }
    }
}

#[derive(Clone)]
enum Res {
    Section { ty: String, prefix: String },
    Leaf(String),
}

struct Resolver<'a> {
    structs: &'a HashMap<&'a str, &'a StructDef>,
    /// Struct field names that always hold one config type (`advanced_config`).
    holders: HashMap<String, String>,
    /// Functions and methods that return a config type.
    getters: HashMap<String, String>,
    statics: HashMap<String, String>,
    prefixes: &'a HashMap<String, Vec<String>>,
}

impl<'a> Resolver<'a> {
    fn new(
        src: &Source,
        defs: &Defs,
        structs: &'a HashMap<&'a str, &'a StructDef>,
        prefixes: &'a HashMap<String, Vec<String>>,
    ) -> Self {
        let config_of = |idents: &[String]| {
            idents
                .iter()
                .find(|i| structs.contains_key(i.as_str()))
                .cloned()
        };
        let mut by_name: HashMap<String, HashSet<Option<String>>> = HashMap::new();
        for s in defs.structs.iter().filter(|s| s.krate != CONFIG_CRATE) {
            for f in &s.fields {
                by_name
                    .entry(f.name.clone())
                    .or_default()
                    .insert(config_of(&f.ty_idents));
            }
        }
        let holders = unique(by_name);
        let mut getters: HashMap<String, HashSet<Option<String>>> = HashMap::new();
        for f in &defs.fns {
            let ret = f.sig.split("->").nth(1).unwrap_or("");
            let idents: Vec<String> = ret
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map(str::to_string)
                .collect();
            getters
                .entry(f.ident.clone())
                .or_default()
                .insert(config_of(&idents));
        }
        let mut statics = HashMap::new();
        for file in &src.files {
            for item in &file.ast.items {
                if let syn::Item::Static(st) = item
                    && let Some(ty) = config_of(&source::type_idents(&st.ty))
                {
                    statics.insert(st.ident.to_string(), ty);
                }
            }
        }
        Self {
            structs,
            holders,
            getters: unique(getters),
            statics,
            prefixes,
        }
    }

    fn section(&self, ty: &str) -> Option<Res> {
        let list = self.prefixes.get(ty)?;
        let first = list.first()?;
        list.iter().all(|p| p == first).then(|| Res::Section {
            ty: ty.to_string(),
            prefix: first.clone(),
        })
    }

    fn child(&self, ty: &str, prefix: &str, member: &str) -> Option<Res> {
        let s = self.structs.get(ty)?;
        let f = s.fields.iter().find(|f| f.name == member)?;
        let child = f
            .ty_idents
            .iter()
            .find(|i| self.structs.contains_key(i.as_str()));
        if is_flatten(f) {
            return child.map(|c| Res::Section {
                ty: c.clone(),
                prefix: prefix.to_string(),
            });
        }
        let key = format!("{prefix}{}", toml_name(f));
        Some(match child {
            Some(c) => Res::Section {
                ty: c.clone(),
                prefix: format!("{key}."),
            },
            None => Res::Leaf(key),
        })
    }

    fn resolve(&self, e: &Expr, locals: &HashMap<String, Res>) -> Option<Res> {
        match e {
            Expr::Field(f) => {
                let Member::Named(member) = &f.member else {
                    return None;
                };
                let member = member.to_string();
                match self.resolve(&f.base, locals) {
                    Some(Res::Section { ty, prefix }) => self.child(&ty, &prefix, &member),
                    Some(Res::Leaf(_)) => None,
                    None => self.holders.get(&member).and_then(|t| self.section(t)),
                }
            }
            Expr::Path(p) => {
                let id = p.path.get_ident()?.to_string();
                locals
                    .get(&id)
                    .cloned()
                    .or_else(|| self.statics.get(&id).and_then(|t| self.section(t)))
            }
            Expr::Call(c) => {
                let Expr::Path(p) = &*c.func else { return None };
                let name = p.path.segments.last()?.ident.to_string();
                self.getters.get(&name).and_then(|t| self.section(t))
            }
            Expr::MethodCall(m) => {
                let name = m.method.to_string();
                if let Some(t) = self.getters.get(&name) {
                    return self.section(t);
                }
                matches!(
                    name.as_str(),
                    "load" | "load_full" | "read" | "clone" | "as_ref" | "borrow" | "get" | "deref"
                )
                .then(|| self.resolve(&m.receiver, locals))
                .flatten()
            }
            Expr::Reference(r) => self.resolve(&r.expr, locals),
            Expr::Paren(p) => self.resolve(&p.expr, locals),
            Expr::Unary(u) => self.resolve(&u.expr, locals),
            Expr::Try(t) => self.resolve(&t.expr, locals),
            Expr::Await(a) => self.resolve(&a.base, locals),
            _ => None,
        }
    }
}

fn unique(map: HashMap<String, HashSet<Option<String>>>) -> HashMap<String, String> {
    map.into_iter()
        .filter_map(|(name, types)| {
            if types.len() != 1 {
                return None;
            }
            types.into_iter().next().flatten().map(|t| (name, t))
        })
        .collect()
}

#[derive(Default)]
struct FnReads {
    key: String,
    test: bool,
    locals: HashMap<String, Res>,
    /// (key, line, section)
    found: Vec<(String, u32, bool)>,
}

struct Reads<'a> {
    r: &'a Resolver<'a>,
    defs: &'a Defs,
    g: &'a mut Graph,
    stack: Vec<FnReads>,
}

impl Hooks for Reads<'_> {
    fn fn_enter(&mut self, _file: &SourceFile, ctx: &Ctx, f: FnItem<'_>) {
        let mut state = FnReads {
            key: ctx.fn_key.clone().unwrap_or_default(),
            test: ctx.test,
            ..FnReads::default()
        };
        for input in &f.sig.inputs {
            if let FnArg::Typed(t) = input
                && let Pat::Ident(id) = &*t.pat
                && let Some(ty) = source::type_idents(&t.ty)
                    .into_iter()
                    .find(|i| self.r.structs.contains_key(i.as_str()))
                && let Some(res) = self.r.section(&ty)
            {
                state.locals.insert(id.ident.to_string(), res);
            }
        }
        self.stack.push(state);
    }

    fn fn_exit(&mut self, file: &SourceFile, _ctx: &Ctx) {
        let Some(state) = self.stack.pop() else {
            return;
        };
        if state.found.is_empty() {
            return;
        }
        let fn_key = self.defs.fn_node(self.g, &state.key);
        for (key, line, section) in &state.found {
            let longer = state.found.iter().any(|(k, l, _)| {
                l == line && k.len() > key.len() && k.starts_with(&format!("{key}."))
            });
            if longer || key.is_empty() {
                continue;
            }
            let mut edge = Edge::new(
                &fn_key,
                &format!("config:{key}"),
                "reads",
                &file.path,
                *line,
            );
            if *section {
                edge = edge.with("section", true);
            }
            if state.test {
                edge = edge.with("test", true);
            }
            self.g.add_edge(edge);
        }
    }

    fn local(&mut self, _file: &SourceFile, _ctx: &Ctx, l: &syn::Local) {
        let pat = match &l.pat {
            Pat::Type(t) => &*t.pat,
            p => p,
        };
        let (Pat::Ident(id), Some(init)) = (pat, &l.init) else {
            return;
        };
        let Some(state) = self.stack.last() else {
            return;
        };
        if let Some(res) = self.r.resolve(&init.expr, &state.locals)
            && let Some(state) = self.stack.last_mut()
        {
            state.locals.insert(id.ident.to_string(), res);
        }
    }

    fn expr(&mut self, _file: &SourceFile, _ctx: &Ctx, e: &Expr) {
        if !matches!(e, Expr::Field(_)) {
            return;
        }
        let Some(state) = self.stack.last() else {
            return;
        };
        let found = match self.r.resolve(e, &state.locals) {
            Some(Res::Leaf(key)) => (key, false),
            Some(Res::Section { prefix, .. }) => (prefix.trim_end_matches('.').to_string(), true),
            None => return,
        };
        let line = source::line(e.span());
        if let Some(state) = self.stack.last_mut() {
            state.found.push((found.0, line, found.1));
        }
    }
}
