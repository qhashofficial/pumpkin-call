//! Plugin events: where each one is defined, built and fired, and on which edition.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde_json::{Value, json};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, FnArg, Pat};

use super::{args_text, built_type, constructors, fields, obj, short, type_name, variants_in};
use crate::defs::Defs;
use crate::graph::{Edge, Graph, Node, s};
use crate::source::{self, Ctx, FnItem, Hooks, Source, SourceFile};

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let mut names = HashSet::new();
    for s in defs
        .structs
        .iter()
        .filter(|s| s.derives.iter().any(|d| d == "Event"))
    {
        if !names.insert(s.ident.clone()) {
            continue;
        }
        let cancellable = s.attrs.iter().any(|(n, _)| n == "cancellable")
            || defs
                .impls_of(&s.ident)
                .any(|i| i.trait_ident.as_deref() == Some("Cancellable"));
        let category = s
            .src_rel
            .split("events/")
            .nth(1)
            .and_then(|r| r.split('/').next())
            .filter(|c| Path::new(c).extension().is_none())
            .unwrap_or("")
            .to_string();
        let mut data = obj(json!({
            "cancellable": cancellable,
            "category": category,
            "fields": fields(s),
        }));
        if let Some(w) = defs.impls_of(&s.ident).find(|i| {
            i.trait_ident.as_deref() == Some("ToFromWasmEvent")
                && i.krate.starts_with("pumpkin_wasm_host")
        }) {
            data.insert("wasm".into(), json!(format!("{}:{}", w.file, w.line)));
        }
        g.add(Node {
            key: format!("event:{}", s.ident),
            kind: "event".into(),
            name: s.ident.clone(),
            file: s.file.clone(),
            line: s.line,
            signature: s.sig.clone(),
            doc: s.doc.clone(),
            data,
        });
    }

    let mut sites = Sites {
        events: &names,
        ctors: constructors(defs, names.iter()),
        returns: returned_events(defs, &names),
        defs,
        g,
        stack: Vec::new(),
        helpers: HashSet::new(),
        forwards: HashMap::new(),
        unresolved: Vec::new(),
    };
    for file in &src.files {
        source::walk(file, &mut sites);
        sites.macro_bodies(file);
    }
    let Sites {
        mut helpers,
        forwards,
        unresolved,
        ..
    } = sites;
    // A function that hands its parameter to a firing helper fires it too.
    loop {
        let more: Vec<String> = forwards
            .iter()
            .filter(|(f, to)| !helpers.contains(*f) && to.iter().any(|t| helpers.contains(t)))
            .map(|(f, _)| f.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        helpers.extend(more);
    }
    // An event built as an argument of a helper that fires its parameter is fired there.
    for e in g.edges.iter_mut().filter(|e| e.kind == "fires") {
        let passed = e
            .data
            .get("passed_to")
            .and_then(Value::as_str)
            .map(str::to_string);
        if e.data.get("how").and_then(Value::as_str) == Some("built")
            && let Some(p) = passed.filter(|p| helpers.contains(p))
        {
            e.data.insert("how".into(), json!(format!("via {p}")));
        }
    }
    g.warnings.extend(unresolved);
}

/// Function names whose return type holds exactly one event type, the same for every
/// function of that name.
fn returned_events(defs: &Defs, events: &HashSet<String>) -> HashMap<String, String> {
    let mut found: HashMap<String, Option<String>> = HashMap::new();
    for f in &defs.fns {
        let Some((_, ret)) = f.sig.split_once("->") else {
            continue;
        };
        let hits: Vec<&str> = ret
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| events.contains(*w))
            .collect();
        let entry = found.entry(f.ident.clone());
        match (hits.as_slice(), entry) {
            ([one], Entry::Vacant(v)) => {
                v.insert(Some((*one).to_string()));
            }
            ([one], Entry::Occupied(mut o)) => {
                if o.get().as_deref() != Some(*one) {
                    o.insert(None);
                }
            }
            (_, Entry::Occupied(mut o)) => {
                o.insert(None);
            }
            (_, Entry::Vacant(v)) => {
                v.insert(None);
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

struct Built {
    ty: String,
    line: u32,
    args: String,
    variants: Vec<String>,
    platform: &'static str,
    passed_to: Option<String>,
}

struct Fired {
    ty: Option<String>,
    line: u32,
    how: String,
    platform: &'static str,
}

#[derive(Default)]
struct FnState {
    key: String,
    ident: String,
    test: bool,
    params: HashSet<String>,
    locals: HashMap<String, String>,
    /// Byte offset of an event construction -> function it is passed to.
    passed: HashMap<usize, String>,
    built: Vec<Built>,
    fired: Vec<Fired>,
    /// Fires an event that came in as a parameter.
    helper: bool,
    /// Functions this one passes a parameter to.
    forwards: HashSet<String>,
    /// Generic over `Payload`, so a parameter can carry any event.
    event_generic: bool,
}

struct Sites<'a> {
    events: &'a HashSet<String>,
    ctors: HashSet<(String, String)>,
    returns: HashMap<String, String>,
    defs: &'a Defs,
    g: &'a mut Graph,
    stack: Vec<FnState>,
    helpers: HashSet<String>,
    forwards: HashMap<String, HashSet<String>>,
    unresolved: Vec<String>,
}

/// `java`, `bedrock`, `plugin-host` (fired while a plugin calls the host) or `common`.
pub fn platform_label(file: &SourceFile, ctx: &Ctx) -> &'static str {
    match ctx.platform(file) {
        Some(p) => p.as_str(),
        None if file.krate.starts_with("pumpkin_wasm_host") => "plugin-host",
        None => "common",
    }
}

/// Identifiers bound by a pattern.
#[derive(Default)]
struct Bindings(Vec<String>);

impl<'ast> Visit<'ast> for Bindings {
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        self.0.push(p.ident.to_string());
        syn::visit::visit_pat_ident(self, p);
    }
}

impl Sites<'_> {
    /// The event type an expression builds or returns, `Self` meaning the impl type.
    fn event_built(&self, e: &Expr, ctx: &Ctx) -> Option<String> {
        if let Some(path) = built_type(e) {
            let ty = match type_name(path)? {
                t if t == "Self" => ctx.self_ty.clone()?,
                t => t,
            };
            return self.events.contains(&ty).then_some(ty);
        }
        let name = match e {
            Expr::Call(c) => match &*c.func {
                Expr::Path(p) => p.path.segments.last()?.ident.to_string(),
                _ => return None,
            },
            Expr::MethodCall(m) => m.method.to_string(),
            Expr::Await(a) => return self.event_built(&a.base, ctx),
            Expr::Try(t) => return self.event_built(&t.expr, ctx),
            _ => return None,
        };
        self.returns.get(&name).cloned()
    }

    fn event_of(&self, e: &Expr, ctx: &Ctx) -> Option<String> {
        if let Expr::Path(p) = e
            && let Some(id) = p.path.get_ident()
        {
            return self.stack.last()?.locals.get(&id.to_string()).cloned();
        }
        self.event_built(e, ctx)
    }

    fn bind(&mut self, pat: &Pat, init: &Expr, ctx: &Ctx) {
        let Some(ty) = self.event_built(init, ctx) else {
            return;
        };
        let mut b = Bindings::default();
        b.visit_pat(pat);
        if let Some(state) = self.stack.last_mut() {
            for name in b.0 {
                state.locals.insert(name, ty.clone());
            }
        }
    }

    /// Records `ty` built at `e` if `e` is one of its constructors or a struct literal.
    fn construction(&self, e: &Expr, ctx: &Ctx) -> Option<String> {
        let (ty, ctor) = match e {
            Expr::Call(c) => {
                let Expr::Path(p) = &*c.func else { return None };
                let n = p.path.segments.len();
                if n < 2 {
                    return None;
                }
                (
                    p.path.segments[n - 2].ident.to_string(),
                    Some(p.path.segments[n - 1].ident.to_string()),
                )
            }
            Expr::Struct(s) => (s.path.segments.last()?.ident.to_string(), None),
            _ => return None,
        };
        let ty = if ty == "Self" {
            ctx.self_ty.clone()?
        } else {
            ty
        };
        // The event's own constructors and conversions are not sites.
        if !self.events.contains(&ty) || ctx.self_ty.as_ref() == Some(&ty) {
            return None;
        }
        match ctor {
            Some(f) if !self.ctors.contains(&(ty.clone(), f.clone())) => None,
            _ => Some(ty),
        }
    }

    fn fire(&mut self, file: &SourceFile, ctx: &Ctx, event: &Expr, how: &str, line: u32) {
        // Older releases fire `&mut event`.
        let event = match event {
            Expr::Reference(r) => &*r.expr,
            e => e,
        };
        let ty = self.event_of(event, ctx);
        let platform = platform_label(file, ctx);
        let Some(state) = self.stack.last_mut() else {
            return;
        };
        if ty.is_none() {
            let from_param = match event {
                Expr::Path(p) => p
                    .path
                    .get_ident()
                    .is_some_and(|i| state.params.contains(&i.to_string())),
                Expr::Call(c) => matches!(&*c.func, Expr::Path(p)
                    if p.path.get_ident().is_some_and(|i| state.params.contains(&i.to_string()))),
                _ => false,
            };
            if from_param {
                state.helper = true;
            } else {
                self.unresolved.push(format!(
                    "{}:{line} fires an event of a type the index could not tell",
                    file.path
                ));
            }
        }
        state.fired.push(Fired {
            ty,
            line,
            how: how.to_string(),
            platform,
        });
    }

    fn passed_args<'e>(&mut self, callee: &str, args: impl Iterator<Item = &'e Expr>, ctx: &Ctx) {
        let mut marks = Vec::new();
        let mut vars = Vec::new();
        for arg in args {
            let inner = match arg {
                Expr::Closure(c) => &*c.body,
                Expr::Reference(r) => &*r.expr,
                a => a,
            };
            let inner = match inner {
                Expr::Block(b) => match b.block.stmts.last() {
                    Some(syn::Stmt::Expr(e, None)) => e,
                    _ => inner,
                },
                e => e,
            };
            if self.construction(inner, ctx).is_some() {
                marks.push(inner.span().byte_range().start);
            } else if let Expr::Path(p) = inner
                && let Some(id) = p.path.get_ident()
            {
                vars.push(id.to_string());
            }
        }
        if callee.starts_with(char::is_uppercase) {
            return;
        }
        let Some(state) = self.stack.last_mut() else {
            return;
        };
        if vars.iter().any(|v| state.params.contains(v)) {
            state.forwards.insert(callee.to_string());
        }
        for m in marks {
            state.passed.insert(m, callee.to_string());
        }
        for v in vars {
            if let Some(ty) = state.locals.get(&v).cloned()
                && let Some(b) = state
                    .built
                    .iter_mut()
                    .rev()
                    .find(|b| b.ty == ty && b.passed_to.is_none())
            {
                b.passed_to = Some(callee.to_string());
            }
        }
    }

    fn flush(&mut self, file: &SourceFile, state: &FnState) {
        if state.helper && state.event_generic {
            self.helpers.insert(state.ident.clone());
        }
        if state.event_generic && !state.forwards.is_empty() {
            self.forwards
                .entry(state.ident.clone())
                .or_default()
                .extend(state.forwards.iter().cloned());
        }
        let fired_types: HashMap<&str, &Fired> = state
            .fired
            .iter()
            .filter_map(|f| f.ty.as_deref().map(|t| (t, f)))
            .collect();
        if state.built.is_empty() && fired_types.is_empty() {
            return;
        }
        let fn_key = self.defs.fn_node(self.g, &state.key);
        let mut built_types = HashSet::new();
        for b in &state.built {
            built_types.insert(b.ty.as_str());
            let mut edge = Edge::new(
                &fn_key,
                &format!("event:{}", b.ty),
                "fires",
                &file.path,
                b.line,
            )
            .with("platform", b.platform)
            .with("args", b.args.as_str())
            .with("variants", json!(b.variants));
            edge = match fired_types.get(b.ty.as_str()) {
                Some(f) => edge.with("how", f.how.as_str()).with("fired_line", f.line),
                None => edge.with("how", "built"),
            };
            if let Some(p) = &b.passed_to {
                edge = edge.with("passed_to", p.as_str());
            }
            if state.test {
                edge = edge.with("test", true);
            }
            self.g.add_edge(edge);
        }
        for f in &state.fired {
            let Some(ty) = &f.ty else { continue };
            if built_types.contains(ty.as_str()) {
                continue;
            }
            let mut edge = Edge::new(&fn_key, &format!("event:{ty}"), "fires", &file.path, f.line)
                .with("platform", f.platform)
                .with("how", f.how.as_str())
                .with("note", "event built elsewhere");
            if state.test {
                edge = edge.with("test", true);
            }
            self.g.add_edge(edge);
        }
    }
}

impl Sites<'_> {
    /// Fire sites written inside a `macro_rules!` body. No function holds them, so they
    /// belong to the file and name the macro.
    fn macro_bodies(&mut self, file: &SourceFile) {
        for item in &file.ast.items {
            let syn::Item::Macro(m) = item else { continue };
            let Some(name) = m
                .ident
                .as_ref()
                .filter(|_| m.mac.path.is_ident("macro_rules"))
            else {
                continue;
            };
            let mut built = Vec::new();
            self.built_in(m.mac.tokens.clone(), &mut built);
            for (event, line) in built {
                let src = self.g.add(Node {
                    key: format!("file:{}", file.path),
                    kind: "file".into(),
                    name: file.path.clone(),
                    file: file.path.clone(),
                    ..Node::default()
                });
                let dst = format!("event:{event}");
                self.g.add_edge(
                    Edge::new(&src, &dst, "fires", &file.path, line)
                        .with(
                            "platform",
                            source::file_platform(file).map_or("common", |p| p.as_str()),
                        )
                        .with("how", format!("in macro {name}")),
                );
            }
        }
    }

    /// Events built by one of their constructors (`Event::new`) in a token stream.
    fn built_in(&self, tokens: TokenStream, out: &mut Vec<(String, u32)>) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        for (i, tree) in trees.iter().enumerate() {
            match tree {
                TokenTree::Group(g) => self.built_in(g.stream(), out),
                TokenTree::Ident(event) if self.events.contains(&event.to_string()) => {
                    // `Event :: ctor`: two punctuation tokens, then the function.
                    let ctor = trees
                        .get(i + 3)
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    let braces = matches!(trees.get(i + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace);
                    if braces || self.ctors.contains(&(event.to_string(), ctor)) {
                        out.push((event.to_string(), source::line(event.span())));
                    }
                }
                _ => {}
            }
        }
    }
}

impl Hooks for Sites<'_> {
    fn fn_enter(&mut self, file: &SourceFile, ctx: &Ctx, f: FnItem<'_>) {
        let event_generic = file.sig_text(f.vis, f.sig).contains("Payload");
        let params = f
            .sig
            .inputs
            .iter()
            .filter_map(|i| match i {
                FnArg::Typed(t) => match &*t.pat {
                    Pat::Ident(id) => Some(id.ident.to_string()),
                    _ => None,
                },
                FnArg::Receiver(_) => None,
            })
            .collect();
        self.stack.push(FnState {
            key: ctx.fn_key.clone().unwrap_or_default(),
            ident: f.sig.ident.to_string(),
            test: ctx.test,
            params,
            event_generic,
            ..FnState::default()
        });
    }

    fn fn_exit(&mut self, file: &SourceFile, _ctx: &Ctx) {
        if let Some(state) = self.stack.pop() {
            self.flush(file, &state);
        }
    }

    fn local(&mut self, _file: &SourceFile, ctx: &Ctx, l: &syn::Local) {
        if let Some(init) = &l.init {
            self.bind(&l.pat, &init.expr, ctx);
        }
    }

    fn expr(&mut self, file: &SourceFile, ctx: &Ctx, e: &Expr) {
        match e {
            Expr::Let(l) => self.bind(&l.pat, &l.expr, ctx),
            Expr::MethodCall(m)
                if (m.method == "fire" || m.method == "fire_blocking") && m.args.len() == 2 =>
            {
                if let Some(event) = m.args.iter().nth(1) {
                    self.fire(
                        file,
                        ctx,
                        event,
                        &m.method.to_string(),
                        source::line(m.method.span()),
                    );
                }
            }
            Expr::MethodCall(m) => self.passed_args(&m.method.to_string(), m.args.iter(), ctx),
            Expr::Call(c) => {
                if let Expr::Path(p) = &*c.func
                    && let Some(last) = p.path.segments.last()
                {
                    self.passed_args(&last.ident.to_string(), c.args.iter(), ctx);
                }
            }
            _ => {}
        }
        let Some(ty) = self.construction(e, ctx) else {
            return;
        };
        let (args, variants) = match e {
            Expr::Call(c) => (args_text(file, &c.args), variants_in(&c.args)),
            Expr::Struct(s) => {
                let values: Vec<&Expr> = s.fields.iter().map(|f| &f.expr).collect();
                let text = values
                    .iter()
                    .map(|v| file.snippet(v.span()))
                    .collect::<Vec<_>>()
                    .join(", ");
                (short(&text), variants_in(values))
            }
            _ => return,
        };
        let start = e.span().byte_range().start;
        let platform = platform_label(file, ctx);
        if let Some(state) = self.stack.last_mut() {
            let passed_to = state.passed.get(&start).cloned();
            state.built.push(Built {
                ty,
                line: source::line(e.span()),
                args,
                variants,
                platform,
                passed_to,
            });
        }
    }

    fn mac(&mut self, file: &SourceFile, ctx: &Ctx, m: &syn::Macro, body: Option<&[syn::Stmt]>) {
        let Some(name) = m.path.segments.last().map(|s| s.ident.to_string()) else {
            return;
        };
        if !name.starts_with("send_cancellable") {
            return;
        }
        if let Some(syn::Stmt::Expr(event, _)) = body.and_then(|b| b.get(1)) {
            let event = match event {
                Expr::Reference(r) => &*r.expr,
                e => e,
            };
            self.fire(file, ctx, event, &name, source::line(m.path.span()));
        }
    }
}

/// Platforms an event fires on outside tests: `java`, `bedrock`, `common`, `plugin-host`.
pub fn platforms(g: &Graph, key: &str) -> Vec<String> {
    let mut out: Vec<String> = g
        .in_edges(key)
        .filter(|e| e.kind == "fires" && e.data.get("test").is_none())
        .map(|e| s(&e.data, "platform").to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// One-word summary of [`platforms`].
pub fn platform_summary(platforms: &[String]) -> &'static str {
    let has = |p: &str| platforms.iter().any(|x| x == p);
    match (
        has("java"),
        has("bedrock"),
        has("common"),
        has("plugin-host"),
    ) {
        (false, false, false, false) => "no fire site found",
        (true, false, false, _) => "java only",
        (false, true, false, _) => "bedrock only",
        (true, true, false, _) => "java and bedrock",
        (_, _, true, _) => "common code",
        (false, false, false, true) => "plugin host only",
    }
}
