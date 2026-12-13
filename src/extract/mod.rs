//! Turns a Pumpkin checkout into a [`Graph`]. Each submodule adds one layer.

mod api;
mod commands;
mod config;
mod data;
mod events;
mod packets;
mod registry;
mod wit;

pub use events::{platform_summary, platforms};

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use serde_json::{Map, Value, json};
use syn::visit::{self, Visit};
use syn::{Expr, spanned::Spanned};

use crate::defs::{Defs, StructDef};
use crate::graph::{Graph, SCHEMA_VERSION};
use crate::sanitize;
use crate::source::{Source, SourceFile};

/// Characters of source text kept when a site is shown.
const SHOWN: usize = 160;

/// Indexes the checkout at `root`. Runs on its own thread: `proc-macro2` keeps the text of
/// every parsed file per thread and frees it only when the thread ends.
pub fn index(root: &Path) -> Result<Graph> {
    let root = root.to_path_buf();
    std::thread::Builder::new()
        .name("index".into())
        // The parser recurses once per nesting level, like on a main thread.
        .stack_size(8 << 20)
        .spawn(move || index_here(&root))?
        .join()
        .map_err(|_| anyhow!("indexing thread panicked"))?
}

fn index_here(root: &Path) -> Result<Graph> {
    let src = Source::load(root).with_context(|| format!("loading {}", root.display()))?;
    let defs = Defs::collect(&src);
    let mut graph = Graph::default();
    graph.warnings.clone_from(&src.parse_errors);
    packets::extract(&src, &defs, &mut graph);
    events::extract(&src, &defs, &mut graph);
    wit::extract(&src, &defs, &mut graph);
    config::extract(&src, &defs, &mut graph);
    commands::extract(&src, &defs, &mut graph);
    registry::extract(&src, &defs, &mut graph);
    data::extract(&src, &defs, &mut graph);
    api::extract(&src, &mut graph);
    // Every function written in the source is a node, whether a layer links it or not.
    for f in defs.fns.iter().filter(|f| !f.from_macro) {
        defs.fn_node(&mut graph, &f.key);
    }
    sanitize::graph(&mut graph);
    graph.finish();
    let version = env!("CARGO_PKG_VERSION");
    graph.meta.insert("schema".into(), SCHEMA_VERSION.into());
    graph
        .meta
        .insert("pumpkin-codegraph".into(), version.into());
    Ok(graph)
}

/// Node data from a `json!` object.
pub fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// Name and type of each field of a struct, as node data.
pub fn fields(s: &StructDef) -> Value {
    Value::Array(
        s.fields
            .iter()
            .map(|f| json!({ "name": f.name, "type": f.ty }))
            .collect(),
    )
}

/// `(type, fn)` pairs where `fn` is an associated function of `type` that returns it.
pub fn constructors<'a>(
    defs: &Defs,
    types: impl Iterator<Item = &'a String>,
) -> HashSet<(String, String)> {
    let mut out = HashSet::new();
    for ty in types {
        for imp in defs.impls_of(ty).filter(|i| i.trait_ident.is_none()) {
            for f in imp.fns.iter().map(|&f| &defs.fns[f]) {
                if let Some((_, ret)) = f.sig.rsplit_once("->")
                    && (ret.contains("Self") || ret.contains(ty.as_str()))
                {
                    out.insert((ty.clone(), f.ident.clone()));
                }
            }
        }
    }
    out
}

/// Names of the functions and methods called inside the code it visits.
#[derive(Default)]
pub struct CallNames(pub Vec<String>);

impl<'ast> Visit<'ast> for CallNames {
    fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
        self.0.push(m.method.to_string());
        visit::visit_expr_method_call(self, m);
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*c.func
            && let Some(last) = p.path.segments.last()
        {
            self.0.push(last.ident.to_string());
        }
        visit::visit_expr_call(self, c);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for stmt in crate::source::macro_body(m).iter().flatten() {
            self.visit_stmt(stmt);
        }
    }
}

/// The type an expression builds: `Foo::new(..)`, `Foo { .. }`, `Foo::with_x(..)` or
/// the same wrapped in `Box::new`, `Arc::new`, parentheses, `if`/`match` branches.
pub fn built_type(e: &Expr) -> Option<&syn::Path> {
    match e {
        Expr::Struct(s) => Some(&s.path),
        Expr::Call(c) => {
            let Expr::Path(p) = &*c.func else { return None };
            let segs = &p.path.segments;
            let n = segs.len();
            if n >= 2 {
                let ty = &segs[n - 2].ident.to_string();
                if matches!(ty.as_str(), "Box" | "Arc" | "Rc" | "Some" | "Ok") {
                    return c.args.first().and_then(built_type);
                }
                if ty.starts_with(char::is_uppercase) {
                    return Some(&p.path);
                }
            } else if segs
                .first()
                .is_some_and(|s| s.ident == "Some" || s.ident == "Ok")
            {
                return c.args.first().and_then(built_type);
            }
            None
        }
        Expr::MethodCall(m) => built_type(&m.receiver),
        Expr::Paren(p) => built_type(&p.expr),
        Expr::Reference(r) => built_type(&r.expr),
        Expr::Try(t) => built_type(&t.expr),
        Expr::Await(a) => built_type(&a.base),
        Expr::Block(b) => b
            .block
            .stmts
            .last()
            .and_then(stmt_expr)
            .and_then(built_type),
        Expr::If(i) => i
            .then_branch
            .stmts
            .last()
            .and_then(stmt_expr)
            .and_then(built_type),
        Expr::Match(m) => m.arms.iter().find_map(|a| built_type(&a.body)),
        _ => None,
    }
}

const fn stmt_expr(s: &syn::Stmt) -> Option<&Expr> {
    match s {
        syn::Stmt::Expr(e, None) => Some(e),
        _ => None,
    }
}

/// The type name a constructor path builds (`a::Foo::new` -> `Foo`, `Foo` -> `Foo`).
pub fn type_name(path: &syn::Path) -> Option<String> {
    let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    segs.iter()
        .rev()
        .find(|s| s.starts_with(char::is_uppercase))
        .cloned()
}

/// `Enum::Variant` paths used inside expressions, for showing which case a site uses.
pub fn variants_in<'a>(exprs: impl IntoIterator<Item = &'a Expr>) -> Vec<String> {
    let mut v = Variants::default();
    for e in exprs {
        v.visit_expr(e);
    }
    v.found.sort();
    v.found.dedup();
    v.found
}

#[derive(Default)]
struct Variants {
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for Variants {
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        let segs: Vec<String> = p
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        if let [.., ty, variant] = segs.as_slice()
            && ty.starts_with(char::is_uppercase)
            && variant.starts_with(char::is_uppercase)
            && variant.chars().any(char::is_lowercase)
        {
            self.found.push(format!("{ty}::{variant}"));
        }
    }
}

/// Source text of an expression list, shortened for display.
pub fn args_text(
    file: &SourceFile,
    args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>,
) -> String {
    let text = args
        .iter()
        .map(|a| file.snippet(a.span()))
        .collect::<Vec<_>>()
        .join(", ");
    short(&text)
}

/// `text` cut to what a site shows.
pub fn short(text: &str) -> String {
    if text.chars().count() <= SHOWN {
        text.to_string()
    } else {
        let cut: String = text.chars().take(SHOWN).collect();
        format!("{cut}…")
    }
}
