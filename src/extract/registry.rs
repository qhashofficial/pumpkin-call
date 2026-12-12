//! Where blocks, block entities, items, mobs and AI goals are registered and wired.

use std::collections::{HashMap, HashSet};

use serde_json::json;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, Pat};

use super::{built_type, obj, type_name};
use crate::defs::{Defs, StructDef};
use crate::graph::{Edge, Graph, Node};
use crate::source::{self, Ctx, Hooks, Source, SourceFile};

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let blocks = Registry {
        file: "block/registry.rs",
        kind: "block",
        behaviour: "BlockBehaviour",
        attrs: &["pumpkin_block", "pumpkin_block_from_tag"],
    };
    let items = Registry {
        file: "item/items/mod.rs",
        kind: "item",
        behaviour: "ItemBehaviour",
        attrs: &["pumpkin_item", "pumpkin_item_from_tag"],
    };
    registry(src, defs, g, &blocks);
    registry(src, defs, g, &items);
    block_entities(src, defs, g);
    let mobs = entities(src, defs, g);
    goals(src, defs, g, &mobs);
}

fn struct_in_crate<'a>(defs: &'a Defs, ident: &str, krate: &str) -> Option<&'a StructDef> {
    defs.structs_named(ident)
        .find(|s| s.krate == krate)
        .or_else(|| defs.structs_named(ident).next())
}

/// Hooks a behaviour type overrides: the methods of its `impl <behaviour> for T`.
fn hooks_of(defs: &Defs, ty: &str, behaviour: &str) -> Vec<String> {
    defs.impls_of(ty)
        .filter(|i| i.trait_ident.as_deref() == Some(behaviour))
        .flat_map(|i| i.fns.iter().map(|&f| defs.fns[f].ident.clone()))
        .collect()
}

/// A `default_registry()` that registers behaviour types with `manager.register(Foo)`.
struct Registry {
    /// Path inside the server crate's `src/`.
    file: &'static str,
    kind: &'static str,
    behaviour: &'static str,
    /// Attributes that name the vanilla ids a type handles.
    attrs: &'static [&'static str],
}

fn registry(src: &Source, defs: &Defs, g: &mut Graph, spec: &Registry) {
    struct R(Vec<(String, String, u32)>);
    impl Hooks for R {
        fn expr(&mut self, _f: &SourceFile, ctx: &Ctx, e: &Expr) {
            let Expr::MethodCall(m) = e else { return };
            if m.method != "register" || ctx.fn_name.as_deref() != Some("default_registry") {
                return;
            }
            let Some(arg) = m.args.first() else { return };
            let ty = match arg {
                Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
                other => built_type(other).and_then(type_name),
            };
            if let (Some(ty), Some(k)) = (ty, &ctx.fn_key) {
                self.0.push((ty, k.clone(), source::line(e.span())));
            }
        }
    }
    let Registry {
        file,
        kind,
        behaviour,
        attrs,
    } = *spec;
    for f in src.find(file) {
        let mut r = R(Vec::new());
        source::walk(f, &mut r);
        for (ty, fn_key, line) in r.0 {
            let key = format!("{kind}:{ty}");
            let def = struct_in_crate(defs, &ty, &f.krate);
            let ids: Vec<String> = def
                .map(|s| {
                    s.attrs
                        .iter()
                        .filter(|(n, _)| attrs.contains(&n.as_str()))
                        .map(|(n, a)| format!("{n}({a})"))
                        .collect()
                })
                .unwrap_or_default();
            g.add(Node {
                key: key.clone(),
                kind: kind.into(),
                name: ty.clone(),
                file: def.map(|s| s.file.clone()).unwrap_or_default(),
                line: def.map_or(0, |s| s.line),
                signature: def.map(|s| s.sig.clone()).unwrap_or_default(),
                doc: def.map(|s| s.doc.clone()).unwrap_or_default(),
                data: obj(json!({ "ids": ids, "hooks": hooks_of(defs, &ty, behaviour) })),
            });
            let reg = defs.fn_node(g, &fn_key);
            g.add_edge(Edge::new(&key, &reg, "registered_in", &f.path, line));
        }
    }
}

/// Match arms `Foo::ID => ..` in `block_entity_from_nbt()`.
fn block_entities(src: &Source, defs: &Defs, g: &mut Graph) {
    struct R(Vec<(String, String, u32)>);
    impl Hooks for R {
        fn expr(&mut self, _f: &SourceFile, ctx: &Ctx, e: &Expr) {
            let Expr::Match(m) = e else { return };
            if ctx.fn_name.as_deref() != Some("block_entity_from_nbt") {
                return;
            }
            for arm in &m.arms {
                let Pat::Path(p) = &arm.pat else { continue };
                let segs: Vec<String> = p
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect();
                if let [.., ty, id] = segs.as_slice()
                    && id == "ID"
                    && let Some(k) = &ctx.fn_key
                {
                    self.0
                        .push((ty.clone(), k.clone(), source::line(arm.pat.span())));
                }
            }
        }
    }
    for f in src.find("block/entities/mod.rs") {
        let mut r = R(Vec::new());
        source::walk(f, &mut r);
        for (ty, fn_key, line) in r.0 {
            let key = format!("block_entity:{ty}");
            let def = struct_in_crate(defs, &ty, &f.krate);
            let id = defs
                .impls_of(&ty)
                .flat_map(|i| i.consts.iter())
                .find(|(n, _)| n == "ID")
                .map(|(_, v)| v.trim_matches('"').to_string());
            g.add(Node {
                key: key.clone(),
                kind: "block_entity".into(),
                name: ty.clone(),
                file: def.map(|s| s.file.clone()).unwrap_or_default(),
                line: def.map_or(0, |s| s.line),
                signature: def.map(|s| s.sig.clone()).unwrap_or_default(),
                doc: def.map(|s| s.doc.clone()).unwrap_or_default(),
                data: obj(json!({ "id": id, "hooks": hooks_of(defs, &ty, "BlockEntity") })),
            });
            let reg = defs.fn_node(g, &fn_key);
            g.add_edge(Edge::new(&key, &reg, "registered_in", &f.path, line));
        }
    }
}

/// `EntityType::FOO` constants named in an expression.
#[derive(Default)]
struct EntityTypes(Vec<String>);

impl<'ast> Visit<'ast> for EntityTypes {
    fn visit_path(&mut self, p: &'ast syn::Path) {
        let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
        if let [.., ty, name] = segs.as_slice()
            && ty == "EntityType"
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            self.0.push(name.clone());
        }
        syn::visit::visit_path(self, p);
    }
}

/// Arms of `from_type()` map an `EntityType` constant to the Rust type that runs it.
/// Returns Rust type -> entity keys.
fn entities(src: &Source, defs: &Defs, g: &mut Graph) -> HashMap<String, Vec<String>> {
    struct R(Vec<(String, String, String, u32)>);
    impl Hooks for R {
        fn expr(&mut self, _f: &SourceFile, ctx: &Ctx, e: &Expr) {
            let Expr::Match(m) = e else { return };
            if ctx.fn_name.as_deref() != Some("from_type") {
                return;
            }
            for arm in &m.arms {
                let mut types = EntityTypes::default();
                types.visit_pat(&arm.pat);
                let Some(ty) = built_type(&arm.body).and_then(type_name) else {
                    continue;
                };
                for name in types.0 {
                    self.0.push((
                        name,
                        ty.clone(),
                        ctx.fn_key.clone().unwrap_or_default(),
                        source::line(arm.pat.span()),
                    ));
                }
            }
        }
    }
    /// Spawn rules that name a mob explicitly.
    struct S(Vec<(String, String, u32)>);
    impl Hooks for S {
        fn path(&mut self, _f: &SourceFile, ctx: &Ctx, p: &syn::Path) {
            let mut t = EntityTypes::default();
            t.visit_path(p);
            if let (Some(name), Some(k)) = (t.0.into_iter().next(), &ctx.fn_key) {
                self.0.push((name, k.clone(), source::line(p.span())));
            }
        }
    }
    let mut mobs: HashMap<String, Vec<String>> = HashMap::new();
    for f in src.find("entity/type.rs") {
        let mut r = R(Vec::new());
        source::walk(f, &mut r);
        for (name, ty, fn_key, line) in r.0 {
            let key = format!("entity:{name}");
            let def = struct_in_crate(defs, &ty, &f.krate);
            g.add(Node {
                key: key.clone(),
                kind: "entity".into(),
                name: name.to_lowercase(),
                file: def.map(|s| s.file.clone()).unwrap_or_default(),
                line: def.map_or(0, |s| s.line),
                signature: def.map(|s| s.sig.clone()).unwrap_or_default(),
                doc: def.map(|s| s.doc.clone()).unwrap_or_default(),
                data: obj(json!({ "constant": name, "rust_type": ty })),
            });
            mobs.entry(ty).or_default().push(key.clone());
            let reg = defs.fn_node(g, &fn_key);
            g.add_edge(Edge::new(&key, &reg, "registered_in", &f.path, line));
        }
    }
    for f in src.find("world/natural_spawner.rs") {
        let mut s = S(Vec::new());
        source::walk(f, &mut s);
        for (name, fn_key, line) in s.0 {
            let key = format!("entity:{name}");
            if g.node(&key).is_some() {
                let fk = defs.fn_node(g, &fn_key);
                g.add_edge(Edge::new(&key, &fk, "spawn_rule", &f.path, line));
            }
        }
    }
    mobs
}

fn goals(src: &Source, defs: &Defs, g: &mut Graph, mobs: &HashMap<String, Vec<String>>) {
    struct A<'a> {
        names: &'a HashSet<String>,
        /// (goal, fn key, mob type, priority, selector, line)
        found: Vec<(String, String, String, String, String, u32)>,
    }
    impl Hooks for A<'_> {
        fn expr(&mut self, file: &SourceFile, ctx: &Ctx, e: &Expr) {
            let Expr::MethodCall(m) = e else { return };
            let method = m.method.to_string();
            if method != "add_goal" && method != "add_target_goal" {
                return;
            }
            let args: Vec<&Expr> = m.args.iter().collect();
            let (Some(prio), Some(goal)) = (args.first(), args.get(1)) else {
                return;
            };
            let Some(ty) = built_type(goal).and_then(type_name) else {
                return;
            };
            if !self.names.contains(&ty) {
                return;
            }
            let receiver = file.snippet(m.receiver.span());
            let selector = if method == "add_target_goal" || receiver.contains("target") {
                "target"
            } else {
                "goal"
            };
            self.found.push((
                ty,
                ctx.fn_key.clone().unwrap_or_default(),
                ctx.self_ty.clone().unwrap_or_default(),
                file.snippet(prio.span()),
                selector.to_string(),
                source::line(e.span()),
            ));
        }
    }
    let mut names = HashSet::new();
    for imp in defs
        .impls
        .iter()
        .filter(|i| i.trait_ident.as_deref() == Some("Goal"))
    {
        if !names.insert(imp.self_ty.clone()) {
            continue;
        }
        let def = struct_in_crate(defs, &imp.self_ty, &imp.krate);
        let hooks: Vec<String> = imp.fns.iter().map(|&f| defs.fns[f].ident.clone()).collect();
        g.add(Node {
            key: format!("goal:{}", imp.self_ty),
            kind: "goal".into(),
            name: imp.self_ty.clone(),
            file: def.map_or_else(|| imp.file.clone(), |s| s.file.clone()),
            line: def.map_or(imp.line, |s| s.line),
            signature: def.map(|s| s.sig.clone()).unwrap_or_default(),
            doc: def.map(|s| s.doc.clone()).unwrap_or_default(),
            data: obj(json!({ "hooks": hooks })),
        });
    }

    let mut a = A {
        names: &names,
        found: Vec::new(),
    };
    for f in &src.files {
        source::walk(f, &mut a);
    }
    for (goal, fn_key, mob, priority, selector, line) in a.found {
        let goal_key = format!("goal:{goal}");
        let fk = defs.fn_node(g, &fn_key);
        let file = g.node(&fk).map(|n| n.file.clone()).unwrap_or_default();
        g.add_edge(
            Edge::new(&goal_key, &fk, "added_in", &file, line)
                .with("priority", priority.as_str())
                .with("selector", selector.as_str())
                .with("mob", mob.as_str()),
        );
        for entity in mobs.get(&mob).into_iter().flatten() {
            g.add_edge(
                Edge::new(entity, &goal_key, "has_goal", &file, line)
                    .with("priority", priority.as_str())
                    .with("selector", selector.as_str()),
            );
        }
    }
}
