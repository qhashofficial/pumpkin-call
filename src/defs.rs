//! First pass: every function, struct, impl and constant in the checkout, so the
//! layer extractors can resolve names they find in bodies.

use std::collections::HashMap;

use serde_json::{Value, json};
use syn::spanned::Spanned;

use crate::graph::{Graph, Node};
use crate::source::{self, Api, Ctx, FnItem, Hooks, Source, SourceFile};

pub struct FnDef {
    pub key: String,
    /// `Type::name` or `name`.
    pub name: String,
    pub ident: String,
    pub trait_: Option<String>,
    pub krate: String,
    /// Module path inside the crate plus type and name; stable when a file moves crates.
    pub path: String,
    pub file: String,
    pub src_rel: String,
    pub line: u32,
    pub sig: String,
    pub doc: String,
    pub is_async: bool,
    pub test: bool,
    pub api: Option<Api>,
    /// Read off a macro call, not written as a `fn`.
    pub from_macro: bool,
}

pub struct FieldDef {
    pub name: String,
    pub ty: String,
    pub ty_idents: Vec<String>,
    pub doc: String,
    pub line: u32,
    /// Token text of `#[serde(..)]` and `#[toml(..)]` attributes.
    pub attrs: Vec<String>,
}

pub struct StructDef {
    pub ident: String,
    pub krate: String,
    pub file: String,
    pub src_rel: String,
    pub line: u32,
    pub doc: String,
    pub sig: String,
    /// Attribute path and argument tokens, for example `("java_packet", "USE_ITEM")`.
    pub attrs: Vec<(String, String)>,
    pub derives: Vec<String>,
    pub fields: Vec<FieldDef>,
}

pub struct ImplDef {
    pub self_ty: String,
    pub api: Option<Api>,
    pub trait_ident: Option<String>,
    /// Trait path resolved through the file's imports.
    pub trait_path: Option<String>,
    pub krate: String,
    pub file: String,
    pub line: u32,
    pub fns: Vec<usize>,
    /// Associated constants: name and value as written.
    pub consts: Vec<(String, String)>,
}

pub struct ConstDef {
    pub file: String,
    pub value: String,
    pub str_value: Option<String>,
}

#[derive(Default)]
pub struct Defs {
    pub fns: Vec<FnDef>,
    pub fn_by_ident: HashMap<String, Vec<usize>>,
    pub fn_by_key: HashMap<String, usize>,
    pub structs: Vec<StructDef>,
    pub struct_by_ident: HashMap<String, Vec<usize>>,
    pub impls: Vec<ImplDef>,
    pub consts: HashMap<String, Vec<ConstDef>>,
    /// `macro_rules!` that expand to a trait impl, by macro name.
    macro_impls: HashMap<String, MacroImpl>,
    /// Item-level macro calls, resolved against `macro_impls` after the walk.
    macro_calls: Vec<MacroCall>,
}

/// A `macro_rules!` whose body is `impl $trait for Type { fn a .. fn b .. }`.
struct MacroImpl {
    trait_arg: usize,
    self_ty: String,
    fns: Vec<String>,
}

struct MacroCall {
    name: String,
    args: Vec<String>,
    krate: String,
    module: Vec<String>,
    file: String,
    src_rel: String,
    line: u32,
    /// Trait argument resolved through the file's imports, filled in when matched.
    uses: HashMap<String, String>,
    test: bool,
}

impl Defs {
    pub fn collect(src: &Source) -> Self {
        let mut defs = Self::default();
        for file in &src.files {
            source::walk(file, &mut Collector { defs: &mut defs });
        }
        defs.expand_macro_impls();
        for (i, f) in defs.fns.iter().enumerate() {
            defs.fn_by_ident.entry(f.ident.clone()).or_default().push(i);
            defs.fn_by_key.insert(f.key.clone(), i);
        }
        for (i, s) in defs.structs.iter().enumerate() {
            defs.struct_by_ident
                .entry(s.ident.clone())
                .or_default()
                .push(i);
        }
        defs
    }

    pub fn structs_named<'a>(&'a self, ident: &str) -> impl Iterator<Item = &'a StructDef> + 'a {
        self.struct_by_ident
            .get(ident)
            .into_iter()
            .flatten()
            .map(|&i| &self.structs[i])
    }

    pub fn fns_named<'a>(&'a self, ident: &str) -> impl Iterator<Item = &'a FnDef> + 'a {
        self.fn_by_ident
            .get(ident)
            .into_iter()
            .flatten()
            .map(|&i| &self.fns[i])
    }

    pub fn impls_of<'a>(&'a self, self_ty: &'a str) -> impl Iterator<Item = &'a ImplDef> + 'a {
        self.impls.iter().filter(move |i| i.self_ty == self_ty)
    }

    /// The string value of a constant: the one in `prefer_file`, else the first of that name.
    pub fn const_str(&self, ident: &str, prefer_file: &str) -> Option<String> {
        let list = self.consts.get(ident)?;
        list.iter()
            .find(|c| c.file == prefer_file && c.str_value.is_some())
            .or_else(|| list.iter().find(|c| c.str_value.is_some()))
            .and_then(|c| c.str_value.clone())
    }

    /// Adds the node for a function (once) and returns its key.
    pub fn fn_node(&self, graph: &mut Graph, key: &str) -> String {
        if graph.node(key).is_some() {
            return key.to_string();
        }
        let Some(&i) = self.fn_by_key.get(key) else {
            return graph.add(Node {
                key: key.to_string(),
                kind: "fn".into(),
                name: key.rsplit("::").next().unwrap_or(key).to_string(),
                ..Node::default()
            });
        };
        let f = &self.fns[i];
        let mut data = serde_json::Map::new();
        data.insert("crate".into(), json!(f.krate));
        data.insert("path".into(), json!(f.path));
        if f.test {
            data.insert("test".into(), Value::Bool(true));
        }
        if let Some(t) = &f.trait_ {
            data.insert("trait".into(), json!(t));
        }
        if f.is_async {
            data.insert("async".into(), Value::Bool(true));
        }
        graph.add(Node {
            key: f.key.clone(),
            kind: "fn".into(),
            name: f.name.clone(),
            file: f.file.clone(),
            line: f.line,
            signature: f.sig.clone(),
            doc: f.doc.clone(),
            data,
        })
    }
}

struct Collector<'a> {
    defs: &'a mut Defs,
}

impl Hooks for Collector<'_> {
    fn item(&mut self, file: &SourceFile, ctx: &Ctx, item: &syn::Item) {
        match item {
            syn::Item::Struct(s) => self.defs.structs.push(struct_def(file, s)),
            syn::Item::Const(c) => self.add_const(file, &c.ident.to_string(), &c.expr),
            syn::Item::Macro(m) => self.item_macro(file, ctx, m),
            syn::Item::Impl(i) => {
                let trait_path = i.trait_.as_ref().map(|(p, _)| file.resolve(p));
                let trait_name = i.trait_.as_ref().and_then(|(p, _)| p.segments.last());
                let trait_ident = trait_name.map(|s| s.ident.to_string());
                let consts = i
                    .items
                    .iter()
                    .filter_map(|it| match it {
                        syn::ImplItem::Const(c) => {
                            Some((c.ident.to_string(), file.snippet(c.expr.span())))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                for it in &i.items {
                    if let syn::ImplItem::Const(c) = it {
                        self.add_const(file, &c.ident.to_string(), &c.expr);
                    }
                }
                let self_ty = source::type_ident(&i.self_ty).unwrap_or_default();
                let fns = self.macro_methods(file, ctx, i, &self_ty, trait_ident.as_deref());
                self.defs.impls.push(ImplDef {
                    self_ty,
                    api: source::api(&i.attrs),
                    trait_ident,
                    trait_path,
                    krate: file.krate.clone(),
                    file: file.path.clone(),
                    line: source::line(i.impl_token.span),
                    fns,
                    consts,
                });
            }
            _ => {}
        }
    }

    fn fn_enter(&mut self, file: &SourceFile, ctx: &Ctx, f: FnItem<'_>) {
        let ident = f.sig.ident.to_string();
        let mut path: Vec<String> = ctx.module.clone();
        if let Some(s) = &ctx.self_ty {
            path.push(s.clone());
        }
        path.push(ident.clone());
        let idx = self.defs.fns.len();
        self.defs.fns.push(FnDef {
            key: ctx.fn_key.clone().unwrap_or_default(),
            name: ctx.fn_name.clone().unwrap_or_default(),
            ident,
            trait_: ctx.trait_.clone(),
            krate: file.krate.clone(),
            path: path.join("::"),
            file: file.path.clone(),
            src_rel: file.src_rel.clone(),
            line: source::line(f.sig.fn_token.span),
            sig: file.sig_text(f.vis, f.sig),
            doc: source::doc(f.attrs),
            is_async: f.sig.asyncness.is_some(),
            test: ctx.test,
            api: source::api(f.attrs),
            from_macro: false,
        });
        // Methods belong to the innermost impl of the same file that is still open.
        if ctx.self_ty.is_some()
            && let Some(last) = self
                .defs
                .impls
                .iter_mut()
                .rev()
                .find(|i| i.file == file.path)
            && Some(&last.self_ty) == ctx.self_ty.as_ref()
        {
            last.fns.push(idx);
        }
    }
}

impl Collector<'_> {
    fn item_macro(&mut self, file: &SourceFile, ctx: &Ctx, m: &syn::ItemMacro) {
        let name = m
            .mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if name == "macro_rules" {
            if let (Some(id), Some(imp)) = (&m.ident, macro_impl(&m.mac.tokens)) {
                self.defs.macro_impls.insert(id.to_string(), imp);
            }
            return;
        }
        self.defs.macro_calls.push(MacroCall {
            name,
            args: split_args(&m.mac.tokens),
            krate: file.krate.clone(),
            module: ctx.module.clone(),
            file: file.path.clone(),
            src_rel: file.src_rel.clone(),
            line: source::line(m.mac.path.span()),
            uses: file.uses.clone(),
            test: ctx.test,
        });
    }

    /// Methods an impl gets from a macro call such as `impl_getter!(Type, get_x, set_x)`:
    /// the `snake_case` names among its arguments.
    fn macro_methods(
        &mut self,
        file: &SourceFile,
        ctx: &Ctx,
        imp: &syn::ItemImpl,
        self_ty: &str,
        trait_ident: Option<&str>,
    ) -> Vec<usize> {
        let mut out = Vec::new();
        for it in &imp.items {
            let syn::ImplItem::Macro(m) = it else {
                continue;
            };
            let Some(args) = source::comma_list(&m.mac) else {
                continue;
            };
            for arg in &args {
                let syn::Expr::Path(p) = arg else { continue };
                let Some(id) = p.path.get_ident() else {
                    continue;
                };
                let ident = id.to_string();
                if !ident.starts_with(char::is_lowercase) {
                    continue;
                }
                let mut path = ctx.module.clone();
                path.push(self_ty.to_string());
                path.push(ident.clone());
                out.push(self.defs.fns.len());
                self.defs.fns.push(FnDef {
                    key: source::fn_key(
                        &file.krate,
                        &ctx.module,
                        Some(self_ty),
                        trait_ident,
                        &ident,
                    ),
                    name: format!("{self_ty}::{ident}"),
                    ident,
                    trait_: trait_ident.map(str::to_string),
                    krate: file.krate.clone(),
                    path: path.join("::"),
                    file: file.path.clone(),
                    src_rel: file.src_rel.clone(),
                    line: source::line(id.span()),
                    sig: format!("{}!(..)", source::tokens(&m.mac.path)),
                    doc: source::doc(&m.attrs),
                    is_async: false,
                    test: ctx.test,
                    api: None,
                    from_macro: true,
                });
            }
        }
        out
    }

    fn add_const(&mut self, file: &SourceFile, ident: &str, expr: &syn::Expr) {
        let str_value = match expr {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(s.value()),
            _ => None,
        };
        self.defs
            .consts
            .entry(ident.to_string())
            .or_default()
            .push(ConstDef {
                file: file.path.clone(),
                value: file.snippet(expr.span()),
                str_value,
            });
    }
}

fn struct_def(file: &SourceFile, s: &syn::ItemStruct) -> StructDef {
    let mut attrs = Vec::new();
    let mut derives = Vec::new();
    for a in &s.attrs {
        let name = a
            .path()
            .segments
            .last()
            .map(|seg| seg.ident.to_string())
            .unwrap_or_default();
        let args = match &a.meta {
            syn::Meta::List(l) => l.tokens.to_string(),
            _ => String::new(),
        };
        if name == "derive" {
            derives.extend(
                args.split(',')
                    .map(|d| d.trim().rsplit(':').next().unwrap_or("").trim().to_string()),
            );
        } else if name != "doc" {
            attrs.push((name, args));
        }
    }
    let fields = s
        .fields
        .iter()
        .map(|f| FieldDef {
            name: f
                .ident
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            ty: file.snippet(f.ty.span()),
            ty_idents: source::idents(&f.ty),
            doc: source::doc(&f.attrs),
            line: f
                .ident
                .as_ref()
                .map_or_else(|| source::line(f.ty.span()), |i| source::line(i.span())),
            attrs: f
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("serde") || a.path().is_ident("toml"))
                .map(|a| source::tokens(&a.meta))
                .collect(),
        })
        .collect();
    let start = match &s.vis {
        syn::Visibility::Inherited => s.struct_token.span,
        v => v.span(),
    };
    let end = s
        .generics
        .span()
        .byte_range()
        .end
        .max(s.ident.span().byte_range().end);
    StructDef {
        ident: s.ident.to_string(),
        krate: file.krate.clone(),
        file: file.path.clone(),
        src_rel: file.src_rel.clone(),
        line: source::line(s.struct_token.span),
        doc: source::doc(&s.attrs),
        sig: file
            .text
            .get(start.byte_range().start..end)
            .map(source::code)
            .unwrap_or_default(),
        attrs,
        derives,
        fields,
    }
}

impl Defs {
    /// Adds the impls that item macros like `impl_basic!(HostFoo, Foo)` expand to.
    fn expand_macro_impls(&mut self) {
        let calls = std::mem::take(&mut self.macro_calls);
        for call in calls {
            let Some(imp) = self.macro_impls.get(&call.name) else {
                continue;
            };
            let Some(trait_arg) = call.args.get(imp.trait_arg) else {
                continue;
            };
            let trait_ident = trait_arg
                .rsplit("::")
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            let first = trait_arg.split("::").next().unwrap_or("").trim();
            let trait_path = call.uses.get(first).map_or_else(
                || trait_arg.replace(' ', ""),
                |full| {
                    let rest = trait_arg.split_once("::").map(|(_, r)| r.replace(' ', ""));
                    rest.map_or_else(|| full.clone(), |r| format!("{full}::{r}"))
                },
            );
            let mut fns = Vec::new();
            for f in &imp.fns {
                fns.push(self.fns.len());
                let mut path = call.module.clone();
                path.extend([imp.self_ty.clone(), f.clone()]);
                self.fns.push(FnDef {
                    key: source::fn_key(
                        &call.krate,
                        &call.module,
                        Some(&imp.self_ty),
                        Some(&trait_ident),
                        f,
                    ),
                    name: format!("{}::{f}", imp.self_ty),
                    ident: f.clone(),
                    trait_: Some(trait_ident.clone()),
                    krate: call.krate.clone(),
                    path: path.join("::"),
                    file: call.file.clone(),
                    src_rel: call.src_rel.clone(),
                    line: call.line,
                    sig: format!("{}!({})", call.name, call.args.join(", ")),
                    doc: String::new(),
                    is_async: false,
                    test: call.test,
                    api: None,
                    from_macro: true,
                });
            }
            self.impls.push(ImplDef {
                self_ty: imp.self_ty.clone(),
                api: None,
                trait_ident: Some(trait_ident),
                trait_path: Some(trait_path),
                krate: call.krate.clone(),
                file: call.file.clone(),
                line: call.line,
                fns,
                consts: Vec::new(),
            });
        }
    }
}

/// Top-level comma-separated arguments of a macro call, as token text.
fn split_args(tokens: &proc_macro2::TokenStream) -> Vec<String> {
    let mut out = vec![String::new()];
    for tt in tokens.clone() {
        match &tt {
            proc_macro2::TokenTree::Punct(p) if p.as_char() == ',' => out.push(String::new()),
            other => {
                if let Some(last) = out.last_mut() {
                    if !last.is_empty() {
                        last.push(' ');
                    }
                    last.push_str(&other.to_string());
                }
            }
        }
    }
    out.retain(|a| !a.is_empty());
    out.into_iter().map(|a| a.replace(" :: ", "::")).collect()
}

/// Reads `($a:ident, $b:ident) => { impl $a for Type { fn x .. } }` from a `macro_rules!`.
fn macro_impl(tokens: &proc_macro2::TokenStream) -> Option<MacroImpl> {
    use proc_macro2::TokenTree;
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let TokenTree::Group(matcher) = trees.first()? else {
        return None;
    };
    let params: Vec<String> = {
        let t: Vec<TokenTree> = matcher.stream().into_iter().collect();
        t.windows(2)
            .filter_map(|w| match (&w[0], &w[1]) {
                (TokenTree::Punct(p), TokenTree::Ident(i)) if p.as_char() == '$' => {
                    Some(i.to_string())
                }
                _ => None,
            })
            .collect()
    };
    let body = trees.iter().skip(1).find_map(|t| match t {
        TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Brace => Some(g.stream()),
        _ => None,
    })?;
    let body: Vec<TokenTree> = body.into_iter().collect();
    // impl $trait for SelfTy { ... }
    let pos = body
        .iter()
        .position(|t| matches!(t, TokenTree::Ident(i) if i == "impl"))?;
    let (TokenTree::Punct(_), TokenTree::Ident(param)) = (body.get(pos + 1)?, body.get(pos + 2)?)
    else {
        return None;
    };
    let trait_arg = params.iter().position(|p| p == &param.to_string())?;
    let self_ty = body
        .iter()
        .skip(pos + 3)
        .take_while(|t| !matches!(t, TokenTree::Group(_)))
        .filter_map(|t| match t {
            TokenTree::Ident(i) if i != "for" => Some(i.to_string()),
            _ => None,
        })
        .last()?;
    let TokenTree::Group(items) = body.iter().skip(pos + 3).find(
        |t| matches!(t, TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Brace),
    )?
    else {
        return None;
    };
    let items: Vec<TokenTree> = items.stream().into_iter().collect();
    let fns = items
        .windows(2)
        .filter_map(|w| match (&w[0], &w[1]) {
            (TokenTree::Ident(f), TokenTree::Ident(name)) if f == "fn" => Some(name.to_string()),
            _ => None,
        })
        .collect();
    Some(MacroImpl {
        trait_arg,
        self_ty,
        fns,
    })
}
