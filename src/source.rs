//! Loading, parsing and walking the Rust sources of a Pumpkin checkout.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Lit, Meta, Signature, Stmt, Token, UseTree, Visibility};

/// One parsed `.rs` file.
pub struct SourceFile {
    /// Path relative to the checkout root, with `/` separators.
    pub path: String,
    /// Crate name with `_` (as used in paths), for example `pumpkin_core`.
    pub krate: String,
    /// Path inside the crate's `src/` directory, empty when the file is elsewhere.
    pub src_rel: String,
    pub module: Vec<String>,
    pub text: String,
    pub ast: syn::File,
    /// Imported name to full path (`Foo` -> `pumpkin_data::foo::Foo`).
    pub uses: HashMap<String, String>,
    /// Files under `tests/`, `benches/` or `examples/`.
    pub test_file: bool,
}

pub struct Source {
    pub root: PathBuf,
    pub files: Vec<SourceFile>,
    pub parse_errors: Vec<String>,
}

const SKIP_DIRS: [&str; 2] = ["target", "generated"];

impl Source {
    /// Reads and parses every `.rs` file under `crates/` and `tools/`. Generated data
    /// files are skipped except `packet.rs`, which holds the packet ids.
    pub fn load(root: &Path) -> Result<Self> {
        let mut paths = Vec::new();
        for top in ["crates", "tools"] {
            collect_rs(&root.join(top), &mut paths)?;
        }
        let packet_ids = root.join("crates/pumpkin-data/src/generated/packet.rs");
        if packet_ids.exists() {
            paths.push(packet_ids);
        }
        paths.sort();

        let mut crates = HashMap::new();
        let mut files = Vec::new();
        let mut parse_errors = Vec::new();
        for path in paths {
            // Git can write the same file with either line ending.
            let text = fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?
                .replace("\r\n", "\n");
            let rel = rel_path(root, &path);
            match syn::parse_file(&text) {
                Ok(ast) => {
                    let (krate, crate_dir) = crate_of(root, &path, &mut crates);
                    files.push(SourceFile::new(rel, krate, &crate_dir, text, ast));
                }
                Err(err) => parse_errors.push(format!("{rel}: {err}")),
            }
        }
        Ok(Self {
            root: root.to_path_buf(),
            files,
            parse_errors,
        })
    }

    /// Files whose path ends with `tail`, a file name with none or some of its folders. Pumpkin
    /// moves its files around.
    pub fn find(&self, tail: &str) -> impl Iterator<Item = &SourceFile> {
        self.files
            .iter()
            .filter(move |f| Path::new(&f.src_rel).ends_with(tail))
    }
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name) {
                collect_rs(&path, out)?;
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

pub fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Finds the package that owns `path` and returns its name and directory (relative).
fn crate_of(
    root: &Path,
    path: &Path,
    cache: &mut HashMap<PathBuf, (String, String)>,
) -> (String, String) {
    let mut dir = path.parent();
    while let Some(d) = dir {
        if !d.starts_with(root) || d == root {
            break;
        }
        if let Some(hit) = cache.get(d) {
            return hit.clone();
        }
        if let Ok(manifest) = fs::read_to_string(d.join("Cargo.toml"))
            && let Some(name) = package_name(&manifest)
        {
            let hit = (name.replace('-', "_"), rel_path(root, d));
            cache.insert(d.to_path_buf(), hit.clone());
            return hit;
        }
        dir = d.parent();
    }
    (String::new(), String::new())
}

fn package_name(manifest: &str) -> Option<String> {
    let manifest: toml::Table = toml::from_str(manifest).ok()?;
    Some(manifest.get("package")?.get("name")?.as_str()?.to_string())
}

impl SourceFile {
    fn new(path: String, krate: String, crate_dir: &str, text: String, ast: syn::File) -> Self {
        let inside = path
            .strip_prefix(crate_dir)
            .unwrap_or(&path)
            .trim_start_matches('/');
        let test_file = ["tests/", "benches/", "examples/"]
            .iter()
            .any(|d| inside.starts_with(d));
        let src_rel = inside.strip_prefix("src/").unwrap_or("").to_string();
        let module = module_of(if src_rel.is_empty() { inside } else { &src_rel });
        let mut file = Self {
            path,
            krate,
            src_rel,
            module,
            text,
            ast,
            uses: HashMap::new(),
            test_file,
        };
        file.uses = file.collect_uses();
        file
    }

    fn collect_uses(&self) -> HashMap<String, String> {
        let mut uses = HashMap::new();
        for item in &self.ast.items {
            if let syn::Item::Use(u) = item {
                self.add_use(&u.tree, Vec::new(), &mut uses);
            }
        }
        uses
    }

    fn add_use(&self, tree: &UseTree, mut prefix: Vec<String>, out: &mut HashMap<String, String>) {
        match tree {
            UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.add_use(&p.tree, prefix, out);
            }
            UseTree::Name(n) => {
                let name = n.ident.to_string();
                if name != "self" {
                    prefix.push(name.clone());
                }
                let key = if name == "self" {
                    prefix.last().cloned().unwrap_or_default()
                } else {
                    name
                };
                out.insert(key, self.absolute(&prefix));
            }
            UseTree::Rename(r) => {
                prefix.push(r.ident.to_string());
                out.insert(r.rename.to_string(), self.absolute(&prefix));
            }
            UseTree::Group(g) => {
                for t in &g.items {
                    self.add_use(t, prefix.clone(), out);
                }
            }
            UseTree::Glob(_) => {}
        }
    }

    /// Turns `crate::a`, `self::a` and `super::a` into a path that starts with a crate name.
    pub fn absolute(&self, segments: &[String]) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut rest = segments;
        match segments.first().map(String::as_str) {
            Some("crate") => {
                out.push(self.krate.clone());
                rest = &segments[1..];
            }
            Some("self") => {
                out.push(self.krate.clone());
                out.extend(self.module.iter().cloned());
                rest = &segments[1..];
            }
            Some("super") => {
                out.push(self.krate.clone());
                let mut module = self.module.clone();
                while rest.first().map(String::as_str) == Some("super") {
                    module.pop();
                    rest = &rest[1..];
                }
                out.extend(module);
            }
            _ => {}
        }
        out.extend(rest.iter().cloned());
        out.join("::")
    }

    /// Resolves a path written in this file through its `use` items.
    pub fn resolve(&self, path: &syn::Path) -> String {
        let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some(first) = segments.first() else {
            return String::new();
        };
        if let Some(full) = self.uses.get(first) {
            let mut out = full.clone();
            for s in &segments[1..] {
                out.push_str("::");
                out.push_str(s);
            }
            return out;
        }
        self.absolute(&segments)
    }

    pub fn snippet(&self, span: Span) -> String {
        let range = span.byte_range();
        self.text.get(range).map(code).unwrap_or_default()
    }

    /// The signature as written, from the visibility to the end of the return type.
    pub fn sig_text(&self, vis: &Visibility, sig: &Signature) -> String {
        let start = match vis {
            Visibility::Inherited => sig.span(),
            v => v.span(),
        };
        let range = start.byte_range().start..sig.span().byte_range().end;
        self.text.get(range).map(code).unwrap_or_default()
    }
}

fn module_of(rel: &str) -> Vec<String> {
    let stem = rel.trim_end_matches(".rs");
    let mut parts: Vec<String> = stem.split('/').map(str::to_string).collect();
    if matches!(
        parts.last().map(String::as_str),
        Some("mod" | "lib" | "main")
    ) {
        parts.pop();
    }
    parts
}

/// `text`, a piece of Rust or WIT, on one line and without comments.
pub fn code(text: &str) -> String {
    let commented = text.contains("//") || text.contains("/*");
    let Some(tokens) = commented.then(|| text.parse().ok()).flatten() else {
        return norm(text);
    };
    let mut ranges = Vec::new();
    token_ranges(text, tokens, &mut ranges);
    let mut out = String::new();
    let mut end = 0;
    for range in ranges {
        // Whatever stood between two tokens becomes a space.
        if range.start > end {
            out.push(' ');
        }
        end = range.end;
        out.push_str(&text[range]);
    }
    norm(&out)
}

/// Where the tokens are in `text`. Comments are no tokens, and doc comments are left out.
fn token_ranges(text: &str, tokens: TokenStream, out: &mut Vec<Range<usize>>) {
    for token in tokens {
        let range = token.span().byte_range();
        // Each token of a doc comment has the whole comment as its place.
        if text[range.clone()].starts_with("//") || text[range.clone()].starts_with("/*") {
            continue;
        }
        if let TokenTree::Group(group) = token {
            out.push(group.span_open().byte_range());
            token_ranges(text, group.stream(), out);
            out.push(group.span_close().byte_range());
        } else {
            out.push(range);
        }
    }
}

/// Collapses runs of whitespace into single spaces.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn line(span: Span) -> u32 {
    span.start().line as u32
}

/// The options of an `#[api]` attribute that name what it declares.
#[derive(Default)]
pub struct Api {
    pub resource: bool,
    pub skip: bool,
    pub name: Option<String>,
}

/// The `#[api]` attribute of an item: a part of the plugin API declared in Rust.
pub fn api(attrs: &[Attribute]) -> Option<Api> {
    let attr = attrs
        .iter()
        .find(|a| a.path().segments.last().is_some_and(|s| s.ident == "api"))?;
    let mut api = Api::default();
    // Without options there is nothing to parse, and that is not an error.
    let options = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
    for option in options.unwrap_or_default() {
        match &option {
            Meta::Path(p) if p.is_ident("resource") => api.resource = true,
            Meta::Path(p) if p.is_ident("skip") => api.skip = true,
            Meta::NameValue(nv) if nv.path.is_ident("name") => {
                if let Expr::Lit(lit) = &nv.value
                    && let Lit::Str(s) = &lit.lit
                {
                    api.name = Some(s.value());
                }
            }
            _ => {}
        }
    }
    Some(api)
}

/// The `///` and `#[doc]` text of an item, one line per attribute, as written.
pub fn doc(attrs: &[Attribute]) -> String {
    let mut lines = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("doc")
            && let Meta::NameValue(nv) = &attr.meta
            && let Expr::Lit(lit) = &nv.value
            && let Lit::Str(s) = &lit.lit
        {
            let value = s.value();
            lines.push(value.strip_prefix(' ').unwrap_or(&value).to_string());
        }
    }
    lines.join("\n").trim().to_string()
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
}

/// Whether an item is only compiled for tests: `cfg(test)`, also inside `all(..)`.
pub fn is_cfg_test(attrs: &[Attribute]) -> bool {
    fn needs_test(predicate: &Meta) -> bool {
        match predicate {
            Meta::Path(p) => p.is_ident("test"),
            Meta::List(l) if l.path.is_ident("all") => l
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .is_ok_and(|all| all.iter().any(needs_test)),
            _ => false,
        }
    }
    attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg"))
        .any(|a| a.parse_args::<Meta>().is_ok_and(|p| needs_test(&p)))
}

pub fn tokens(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string()
}

/// Last identifier of a type, ignoring references and generics (`&Arc<Foo>` -> `Arc`).
pub fn type_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        syn::Type::Reference(r) => type_ident(&r.elem),
        syn::Type::Paren(p) => type_ident(&p.elem),
        syn::Type::Group(g) => type_ident(&g.elem),
        _ => None,
    }
}

/// Every identifier that appears in a piece of code (`Option<Arc<Foo>>` -> Option, Arc, Foo).
pub fn idents(code: &impl ToTokens) -> Vec<String> {
    tokens(code)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|s| s.chars().next().is_some_and(char::is_alphabetic))
        .map(str::to_string)
        .collect()
}

pub fn fn_key(
    krate: &str,
    module: &[String],
    self_ty: Option<&str>,
    tr: Option<&str>,
    name: &str,
) -> String {
    let mut parts = vec![krate.to_string()];
    parts.extend(module.iter().cloned());
    match (self_ty, tr) {
        (Some(s), Some(t)) => parts.push(format!("<{s} as {t}>")),
        (Some(s), None) => parts.push(s.to_string()),
        _ => {}
    }
    parts.push(name.to_string());
    format!("fn:{}", parts.join("::"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Java,
    Bedrock,
}

impl Platform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Java => "java",
            Self::Bedrock => "bedrock",
        }
    }
}

/// Where the walker is: module, impl, function, test code and edition guards.
#[derive(Clone, Default)]
pub struct Ctx {
    pub module: Vec<String>,
    pub self_ty: Option<String>,
    pub trait_: Option<String>,
    /// The type and trait of the impl as its functions are keyed: any self type, and the
    /// trait with its generic arguments, so `From<A>` and `From<B>` stay apart.
    owner: (Option<String>, Option<String>),
    pub fn_key: Option<String>,
    pub fn_name: Option<String>,
    pub test: bool,
    /// Set inside `if let ClientPlatform::Java(..)` and similar branches.
    pub guard: Option<Platform>,
}

impl Ctx {
    /// Java or Bedrock when the code only runs for that edition: an edition guard or a
    /// file under `net/java` or `net/bedrock`.
    pub fn platform(&self, file: &SourceFile) -> Option<Platform> {
        self.guard.or_else(|| file_platform(file))
    }
}

pub fn file_platform(file: &SourceFile) -> Option<Platform> {
    if file.src_rel.starts_with("net/java/") {
        Some(Platform::Java)
    } else if file.src_rel.starts_with("net/bedrock/") {
        Some(Platform::Bedrock)
    } else {
        None
    }
}

fn platform_in(t: &impl ToTokens) -> Option<Platform> {
    let s = tokens(t);
    if s.starts_with('!') {
        return None;
    }
    let java = s.contains("ClientPlatform :: Java");
    let bedrock = s.contains("ClientPlatform :: Bedrock");
    match (java, bedrock) {
        (true, false) => Some(Platform::Java),
        (false, true) => Some(Platform::Bedrock),
        _ => None,
    }
}

/// Callbacks for [`walk`]. Every method has an empty default.
pub trait Hooks {
    fn item(&mut self, _file: &SourceFile, _ctx: &Ctx, _item: &syn::Item) {}
    fn fn_enter(&mut self, _file: &SourceFile, _ctx: &Ctx, _f: FnItem<'_>) {}
    fn fn_exit(&mut self, _file: &SourceFile, _ctx: &Ctx) {}
    fn expr(&mut self, _file: &SourceFile, _ctx: &Ctx, _e: &Expr) {}
    fn local(&mut self, _file: &SourceFile, _ctx: &Ctx, _l: &syn::Local) {}
    fn mac(&mut self, _file: &SourceFile, _ctx: &Ctx, _m: &syn::Macro, _body: Option<&[Stmt]>) {}
    fn path(&mut self, _file: &SourceFile, _ctx: &Ctx, _p: &syn::Path) {}
    fn item_use(&mut self, _file: &SourceFile, _ctx: &Ctx, _u: &syn::ItemUse) {}
}

/// A function item, method or trait method with a body.
#[derive(Clone, Copy)]
pub struct FnItem<'a> {
    pub attrs: &'a [Attribute],
    pub vis: &'a Visibility,
    pub sig: &'a Signature,
}

pub fn walk(file: &SourceFile, hooks: &mut impl Hooks) {
    let mut walker = Walker {
        file,
        ctx: Ctx {
            module: file.module.clone(),
            test: file.test_file,
            ..Ctx::default()
        },
        hooks,
    };
    walker.visit_file(&file.ast);
}

struct Walker<'f, H> {
    file: &'f SourceFile,
    ctx: Ctx,
    hooks: &'f mut H,
}

impl<H: Hooks> Walker<'_, H> {
    fn enter_fn(&mut self, f: FnItem<'_>, body: impl FnOnce(&mut Self)) {
        let saved = self.ctx.clone();
        let name = f.sig.ident.to_string();
        self.ctx.fn_key = Some(fn_key(
            &self.file.krate,
            &self.ctx.module,
            self.ctx.owner.0.as_deref(),
            self.ctx.owner.1.as_deref(),
            &name,
        ));
        self.ctx.fn_name = Some(match &self.ctx.self_ty {
            Some(s) => format!("{s}::{name}"),
            None => name,
        });
        if has_attr(f.attrs, "test") || is_cfg_test(f.attrs) {
            self.ctx.test = true;
        }
        self.hooks.fn_enter(self.file, &self.ctx, f);
        body(self);
        self.hooks.fn_exit(self.file, &self.ctx);
        self.ctx = saved;
    }

    fn with_guard(&mut self, guard: Option<Platform>, body: impl FnOnce(&mut Self)) {
        let saved = self.ctx.guard;
        if guard.is_some() {
            self.ctx.guard = guard;
        }
        body(self);
        self.ctx.guard = saved;
    }
}

impl<'ast, H: Hooks> Visit<'ast> for Walker<'_, H> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        self.hooks.item(self.file, &self.ctx, item);
        visit::visit_item(self, item);
    }

    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        let saved = self.ctx.clone();
        self.ctx.module.push(m.ident.to_string());
        if is_cfg_test(&m.attrs) {
            self.ctx.test = true;
        }
        visit::visit_item_mod(self, m);
        self.ctx = saved;
    }

    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        let saved = self.ctx.clone();
        let trait_name = i.trait_.as_ref().and_then(|(p, _)| p.segments.last());
        self.ctx.self_ty = type_ident(&i.self_ty);
        self.ctx.trait_ = trait_name.map(|s| s.ident.to_string());
        self.ctx.owner = (
            Some(type_ident(&i.self_ty).unwrap_or_else(|| tokens(&i.self_ty).replace(' ', ""))),
            trait_name.map(|s| tokens(s).replace(' ', "")),
        );
        if is_cfg_test(&i.attrs) {
            self.ctx.test = true;
        }
        visit::visit_item_impl(self, i);
        self.ctx = saved;
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        let item = FnItem {
            attrs: &f.attrs,
            vis: &f.vis,
            sig: &f.sig,
        };
        // A free function inside an impl method body is not a method.
        let saved = (
            self.ctx.self_ty.take(),
            self.ctx.trait_.take(),
            std::mem::take(&mut self.ctx.owner),
        );
        self.enter_fn(item, |w| visit::visit_item_fn(w, f));
        (self.ctx.self_ty, self.ctx.trait_, self.ctx.owner) = saved;
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let item = FnItem {
            attrs: &f.attrs,
            vis: &f.vis,
            sig: &f.sig,
        };
        self.enter_fn(item, |w| visit::visit_impl_item_fn(w, f));
    }

    fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
        if f.default.is_some() {
            let item = FnItem {
                attrs: &f.attrs,
                vis: &Visibility::Inherited,
                sig: &f.sig,
            };
            self.enter_fn(item, |w| visit::visit_trait_item_fn(w, f));
        }
    }

    fn visit_item_trait(&mut self, t: &'ast syn::ItemTrait) {
        let saved = self.ctx.clone();
        self.ctx.self_ty = Some(t.ident.to_string());
        self.ctx.owner = (self.ctx.self_ty.clone(), None);
        visit::visit_item_trait(self, t);
        self.ctx = saved;
    }

    fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
        self.hooks.item_use(self.file, &self.ctx, u);
    }

    fn visit_expr(&mut self, e: &'ast Expr) {
        self.hooks.expr(self.file, &self.ctx, e);
        if let Expr::If(i) = e {
            self.visit_expr(&i.cond);
            self.with_guard(platform_in(&i.cond), |w| w.visit_block(&i.then_branch));
            if let Some((_, other)) = &i.else_branch {
                self.visit_expr(other);
            }
        } else {
            visit::visit_expr(self, e);
        }
    }

    fn visit_arm(&mut self, a: &'ast syn::Arm) {
        self.with_guard(platform_in(&a.pat), |w| visit::visit_arm(w, a));
    }

    fn visit_local(&mut self, l: &'ast syn::Local) {
        self.hooks.local(self.file, &self.ctx, l);
        visit::visit_local(self, l);
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        self.hooks.path(self.file, &self.ctx, p);
        visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let body = macro_body(m);
        self.hooks.mac(self.file, &self.ctx, m, body.as_deref());
        visit::visit_macro(self, m);
        for stmt in body.iter().flatten() {
            self.visit_stmt(stmt);
        }
    }
}

/// Parses the body of a macro call when it is Rust code: the `{ ... }` block of
/// `send_cancellable!` and friends, or a comma-separated list of expressions.
pub fn macro_body(m: &syn::Macro) -> Option<Vec<Stmt>> {
    let name = m.path.segments.last()?.ident.to_string();
    if name.starts_with("send_cancellable") {
        let block: syn::Block = syn::parse2(m.tokens.clone()).ok()?;
        return Some(block.stmts);
    }
    let exprs = comma_list(m)?;
    Some(exprs.into_iter().map(|e| Stmt::Expr(e, None)).collect())
}

/// The arguments of a macro call written as a comma-separated list of expressions.
pub fn comma_list(m: &syn::Macro) -> Option<Punctuated<Expr, Token![,]>> {
    m.parse_body_with(Punctuated::parse_terminated).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_one_line_without_comments() {
        for (text, expected) in [
            ("pub fn a(\n    x: u8,\n) -> u8", "pub fn a( x: u8, ) -> u8"),
            (
                "fn b(\n    x: u8, // the first\n    /* the /* nested */ second */ y: &'a str,\n) -> char",
                "fn b( x: u8, y: &'a str, ) -> char",
            ),
            ("fn c(\n    /// The text.\n    x: u8,\n)", "fn c( x: u8, )"),
            (
                "f(\"https://a.b/*c*/\", '/', r#\"//\"#) // last",
                "f(\"https://a.b/*c*/\", '/', r#\"//\"#)",
            ),
            ("a/b", "a/b"),
            (
                "record r { a: u8, /* note */ b-c: %type }",
                "record r { a: u8, b-c: %type }",
            ),
        ] {
            assert_eq!(code(text), expected);
        }
    }
}
