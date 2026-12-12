//! Built-in commands: name, description, permission and its default level, executors and
//! where the command is registered.

use serde_json::json;
use syn::spanned::Spanned;
use syn::{Expr, Lit};

use super::obj;
use crate::defs::Defs;
use crate::graph::{Edge, Graph, Node};
use crate::source::{self, Ctx, Hooks, Source, SourceFile};

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let registered = registered_modules(src);
    // `mod.rs` holds no command, only permissions (selectors, spawn eggs).
    for file in src
        .files
        .iter()
        .filter(|f| f.src_rel.starts_with("command/commands/"))
    {
        let mut c = CommandFile {
            defs,
            file_path: &file.path,
            commands: Vec::new(),
            requires: Vec::new(),
            permissions: Vec::new(),
        };
        source::walk(file, &mut c);
        let module = file
            .src_rel
            .trim_start_matches("command/commands/")
            .split('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".rs")
            .to_string();
        let registration = registered.iter().find(|(m, _, _)| *m == module);
        // Executors anywhere in the command's module: `time.rs` or `execute/**`.
        let base = file.path.split("command/commands/").next().unwrap_or("");
        let base = format!("{base}command/commands/{module}");
        let in_module = |f: &str| f == format!("{base}.rs") || f.starts_with(&format!("{base}/"));
        let executors: Vec<String> = defs
            .impls
            .iter()
            .filter(|i| in_module(&i.file) && i.trait_ident.as_deref() == Some("CommandExecutor"))
            .flat_map(|i| i.fns.iter().map(|&f| defs.fns[f].key.clone()))
            .collect();
        for (name, description, line) in &c.commands {
            let key = format!("command:{name}");
            let permission = c.requires.first().cloned();
            let default = permission
                .as_ref()
                .and_then(|p| c.permissions.iter().find(|(id, _, _, _)| id == p))
                .map(|(_, _, d, _)| d.clone());
            g.add(Node {
                key: key.clone(),
                kind: "command".into(),
                name: name.clone(),
                file: file.path.clone(),
                line: *line,
                signature: format!("/{name}"),
                doc: description.clone(),
                data: obj(json!({
                    "module": module, "permission": permission, "default": default,
                    "registered": registration.is_some(),
                })),
            });
            if let Some(p) = &permission {
                g.add_edge(Edge::new(
                    &key,
                    &format!("permission:{p}"),
                    "requires",
                    &file.path,
                    *line,
                ));
            }
            for exec in &executors {
                let fk = defs.fn_node(g, exec);
                let f = g
                    .node(&fk)
                    .map(|n| (n.file.clone(), n.line))
                    .unwrap_or_default();
                g.add_edge(Edge::new(&key, &fk, "executed_by", &f.0, f.1));
            }
            if let Some((_, fn_key, line)) = registration {
                let fk = defs.fn_node(g, fn_key);
                let file_of = g.node(&fk).map(|n| n.file.clone()).unwrap_or_default();
                g.add_edge(Edge::new(&key, &fk, "registered_in", &file_of, *line));
            }
        }
        for (id, description, default, line) in c.permissions {
            add_permission(g, &id, &description, &default, &file.path, line);
        }
    }
}

fn add_permission(
    g: &mut Graph,
    id: &str,
    description: &str,
    default: &str,
    file: &str,
    line: u32,
) {
    g.add(Node {
        key: format!("permission:{id}"),
        kind: "permission".into(),
        name: id.to_string(),
        file: file.to_string(),
        line,
        signature: String::new(),
        doc: description.to_string(),
        data: obj(json!({ "default": default })),
    });
}

/// `module::register(..)` calls in `default_dispatcher()`: (module, fn key, line).
fn registered_modules(src: &Source) -> Vec<(String, String, u32)> {
    struct R(Vec<(String, String, u32)>);
    impl Hooks for R {
        fn expr(&mut self, _file: &SourceFile, ctx: &Ctx, e: &Expr) {
            if ctx.fn_name.as_deref() != Some("default_dispatcher") {
                return;
            }
            let Expr::Call(c) = e else { return };
            let Expr::Path(p) = &*c.func else { return };
            let segs: Vec<String> = p
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            if let [.., module, last] = segs.as_slice()
                && last == "register"
            {
                self.0.push((
                    module.trim_start_matches("r#").to_string(),
                    ctx.fn_key.clone().unwrap_or_default(),
                    source::line(e.span()),
                ));
            }
        }
    }
    let mut r = R(Vec::new());
    for file in src
        .files
        .iter()
        .filter(|f| f.src_rel == "command/commands/mod.rs")
    {
        source::walk(file, &mut r);
    }
    r.0
}

struct CommandFile<'a> {
    defs: &'a Defs,
    file_path: &'a str,
    /// (name, description, line)
    commands: Vec<(String, String, u32)>,
    /// Permission ids passed to `.requires(..)`.
    requires: Vec<String>,
    /// (id, description, default, line)
    permissions: Vec<(String, String, String, u32)>,
}

impl CommandFile<'_> {
    /// A string literal, or a constant holding one.
    fn string(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Lit(l) => match &l.lit {
                Lit::Str(s) => Some(s.value()),
                _ => None,
            },
            Expr::Path(p) => {
                let ident = p.path.segments.last()?.ident.to_string();
                self.defs.const_str(&ident, self.file_path)
            }
            Expr::Reference(r) => self.string(&r.expr),
            _ => None,
        }
    }
}

impl Hooks for CommandFile<'_> {
    fn expr(&mut self, file: &SourceFile, _ctx: &Ctx, e: &Expr) {
        match e {
            Expr::Call(c) => {
                let Expr::Path(p) = &*c.func else { return };
                let segs: Vec<String> = p
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect();
                let args: Vec<&Expr> = c.args.iter().collect();
                match segs.as_slice() {
                    [name] if name == "command" && args.len() == 2 => {
                        if let Some(n) = self.string(args[0]) {
                            let description = self.string(args[1]).unwrap_or_default();
                            self.commands.push((n, description, source::line(e.span())));
                        }
                    }
                    [.., ty, new] if ty == "Permission" && new == "new" && args.len() == 3 => {
                        if let Some(id) = self.string(args[0]) {
                            let description = self.string(args[1]).unwrap_or_default();
                            let default = file
                                .snippet(args[2].span())
                                .replace("PermissionDefault::", "")
                                .replace("PermissionLvl::", "");
                            self.permissions.push((
                                id,
                                description,
                                default,
                                source::line(e.span()),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            Expr::MethodCall(m) if m.method == "requires" => {
                if let Some(id) = m.args.first().and_then(|a| self.string(a))
                    && !self.requires.contains(&id)
                {
                    self.requires.push(id);
                }
            }
            _ => {}
        }
    }
}
