//! The public surface of the plugin SDK crates, so a diff shows what changed for plugins.

use serde_json::json;
use syn::spanned::Spanned;
use syn::{Item, Visibility};

use super::obj;
use crate::graph::{Graph, Node};
use crate::source::{self, Ctx, FnItem, Hooks, Source, SourceFile};

const API_CRATES: [&str; 2] = ["pumpkin_plugin_api", "pumpkin_plugin_utils"];

pub fn extract(src: &Source, g: &mut Graph) {
    for file in src
        .files
        .iter()
        .filter(|f| API_CRATES.contains(&f.krate.as_str()) && !f.test_file && !f.src_rel.is_empty())
    {
        source::walk(file, &mut Api { g, depth: 0 });
    }
}

struct Api<'a> {
    g: &'a mut Graph,
    /// Function nesting; only items outside function bodies are API.
    depth: usize,
}

struct Entry<'a> {
    kind: &'a str,
    name: String,
    line: u32,
    sig: String,
    doc: String,
    extra: serde_json::Value,
}

const fn is_pub(v: &Visibility) -> bool {
    matches!(v, Visibility::Public(_))
}

impl Api<'_> {
    fn add(&mut self, file: &SourceFile, ctx: &Ctx, e: Entry<'_>) {
        let mut path = vec![file.krate.clone()];
        path.extend(ctx.module.iter().cloned());
        path.push(e.name);
        let mut data = obj(json!({ "item": e.kind, "crate": file.krate }));
        if let serde_json::Value::Object(m) = e.extra {
            data.extend(m);
        }
        self.g.add(Node {
            key: format!("api:{}", path.join("::")),
            kind: "api".into(),
            name: path[1..].join("::"),
            file: file.path.clone(),
            line: e.line,
            signature: e.sig,
            doc: e.doc,
            data,
        });
    }
    fn add_struct(&mut self, file: &SourceFile, ctx: &Ctx, s: &syn::ItemStruct) {
        let fields: Vec<String> = s
            .fields
            .iter()
            .filter(|f| is_pub(&f.vis))
            .map(|f| {
                let name = f
                    .ident
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                format!("{name}: {}", file.snippet(f.ty.span()))
            })
            .collect();
        let head = file.snippet(s.ident.span());
        self.add(
            file,
            ctx,
            Entry {
                kind: "struct",
                name: s.ident.to_string(),
                line: source::line(s.struct_token.span),
                sig: format!("pub struct {head}"),
                doc: source::doc(&s.attrs),
                extra: json!({ "fields": fields }),
            },
        );
    }

    fn add_trait(&mut self, file: &SourceFile, ctx: &Ctx, t: &syn::ItemTrait) {
        self.add(
            file,
            ctx,
            Entry {
                kind: "trait",
                name: t.ident.to_string(),
                line: source::line(t.trait_token.span),
                sig: format!("pub trait {}", t.ident),
                doc: source::doc(&t.attrs),
                extra: json!({}),
            },
        );
        for ti in &t.items {
            if let syn::TraitItem::Fn(f) = ti {
                self.add(
                    file,
                    ctx,
                    Entry {
                        kind: "trait method",
                        name: format!("{}::{}", t.ident, f.sig.ident),
                        line: source::line(f.sig.fn_token.span),
                        sig: file.sig_text(&Visibility::Inherited, &f.sig),
                        doc: source::doc(&f.attrs),
                        extra: json!({}),
                    },
                );
            }
        }
    }
}

impl Hooks for Api<'_> {
    fn item(&mut self, file: &SourceFile, ctx: &Ctx, item: &Item) {
        if ctx.test || self.depth > 0 {
            return;
        }
        match item {
            Item::Struct(s) if is_pub(&s.vis) => self.add_struct(file, ctx, s),
            Item::Enum(e) if is_pub(&e.vis) => {
                let variants: Vec<String> =
                    e.variants.iter().map(|v| v.ident.to_string()).collect();
                self.add(
                    file,
                    ctx,
                    Entry {
                        kind: "enum",
                        name: e.ident.to_string(),
                        line: source::line(e.enum_token.span),
                        sig: format!("pub enum {}", e.ident),
                        doc: source::doc(&e.attrs),
                        extra: json!({ "variants": variants }),
                    },
                );
            }
            Item::Trait(t) if is_pub(&t.vis) => self.add_trait(file, ctx, t),
            Item::Const(c) if is_pub(&c.vis) => self.add(
                file,
                ctx,
                Entry {
                    kind: "const",
                    name: c.ident.to_string(),
                    line: source::line(c.ident.span()),
                    sig: format!("pub const {}: {}", c.ident, file.snippet(c.ty.span())),
                    doc: source::doc(&c.attrs),
                    extra: json!({}),
                },
            ),
            Item::Static(s) if is_pub(&s.vis) => self.add(
                file,
                ctx,
                Entry {
                    kind: "static",
                    name: s.ident.to_string(),
                    line: source::line(s.ident.span()),
                    sig: format!("pub static {}: {}", s.ident, file.snippet(s.ty.span())),
                    doc: source::doc(&s.attrs),
                    extra: json!({}),
                },
            ),
            Item::Type(t) if is_pub(&t.vis) => self.add(
                file,
                ctx,
                Entry {
                    kind: "type",
                    name: t.ident.to_string(),
                    line: source::line(t.ident.span()),
                    sig: format!("pub type {} = {}", t.ident, file.snippet(t.ty.span())),
                    doc: source::doc(&t.attrs),
                    extra: json!({}),
                },
            ),
            Item::Macro(m) if source::has_attr(&m.attrs, "macro_export") => {
                if let Some(id) = &m.ident {
                    self.add(
                        file,
                        ctx,
                        Entry {
                            kind: "macro",
                            name: id.to_string(),
                            line: source::line(id.span()),
                            sig: format!("macro_rules! {id}"),
                            doc: source::doc(&m.attrs),
                            extra: json!({}),
                        },
                    );
                }
            }
            _ => {}
        }
    }

    fn fn_exit(&mut self, _file: &SourceFile, _ctx: &Ctx) {
        self.depth -= 1;
    }

    fn fn_enter(&mut self, file: &SourceFile, ctx: &Ctx, f: FnItem<'_>) {
        self.depth += 1;
        if self.depth > 1 || ctx.test || !is_pub(f.vis) || ctx.trait_.is_some() {
            return;
        }
        let name = ctx.self_ty.as_ref().map_or_else(
            || f.sig.ident.to_string(),
            |t| format!("{t}::{}", f.sig.ident),
        );
        let kind = if ctx.self_ty.is_some() {
            "method"
        } else {
            "fn"
        };
        self.add(
            file,
            ctx,
            Entry {
                kind,
                name,
                line: source::line(f.sig.fn_token.span),
                sig: file.sig_text(f.vis, f.sig),
                doc: source::doc(f.attrs),
                extra: json!({}),
            },
        );
    }
}
