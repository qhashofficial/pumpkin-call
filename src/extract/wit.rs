//! The WIT plugin API (`crates/pumpkin-plugin-wit/v*`) and the host functions that
//! implement it: `Host*` traits in the Wasm host crates, or `#[api]` declarations.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use heck::ToSnakeCase;
use serde_json::json;
use wit_parser::{FunctionKind, Resolve, Stability, TypeDefKind};

use super::obj;
use crate::defs::{Defs, FnDef};
use crate::graph::{Edge, Graph, Node};
use crate::source::{Source, code, rel_path};

pub fn extract(src: &Source, defs: &Defs, g: &mut Graph) {
    let base = src.root.join("crates/pumpkin-plugin-wit");
    let Ok(entries) = fs::read_dir(&base) else {
        return;
    };
    let mut versions: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with('v'))
        .collect();
    versions.sort();
    for version in &versions {
        match api(src, &base.join(version), version, g) {
            Ok(index) => {
                link_hosts(src, defs, version, versions.len() == 1, &index, g);
                link_declared(defs, &index, g);
            }
            // The errors around the cause name the directory, which is another one every time.
            Err(err) => {
                let cause = err.root_cause();
                g.warnings
                    .push(format!("WIT {version} did not load: {cause}"));
            }
        }
    }
}

/// WIT function keys of one package version, for matching host methods.
#[derive(Default)]
struct Index {
    /// (interface module, resource or "", item name) -> node key
    funcs: HashMap<(String, String, String), String>,
    /// Interface names as Rust modules (`plugin-events` -> `plugin_events`).
    modules: HashSet<String>,
}

/// Lines of the WIT files read so far, by checkout-relative path.
#[derive(Default)]
struct WitFiles(HashMap<String, Vec<String>>);

impl WitFiles {
    fn lines(&mut self, src: &Source, file: &str) -> &[String] {
        self.0.entry(file.to_string()).or_insert_with(|| {
            fs::read_to_string(src.root.join(file))
                .map(|text| text.lines().map(str::to_string).collect())
                .unwrap_or_default()
        })
    }
}

fn api(src: &Source, dir: &Path, version: &str, g: &mut Graph) -> anyhow::Result<Index> {
    let mut resolve = Resolve::new();
    let (pkg_id, _) = resolve.push_dir(dir)?;
    let package = &resolve.packages[pkg_id];
    let package_name = package.name.to_string();
    let mut index = Index::default();
    let mut files = WitFiles::default();
    for (iface_name, &iface_id) in &package.interfaces {
        let iface = &resolve.interfaces[iface_id];
        let module = iface_name.trim_start_matches('%').replace('-', "_");
        index.modules.insert(module.clone());
        for func in iface.functions.values() {
            let (kind, resource) = match func.kind {
                FunctionKind::Freestanding | FunctionKind::Getter | FunctionKind::Setter => {
                    ("func", None)
                }
                FunctionKind::AsyncFreestanding => ("async func", None),
                FunctionKind::Method(t)
                | FunctionKind::MethodGetter(t)
                | FunctionKind::MethodSetter(t) => ("method", Some(t)),
                FunctionKind::AsyncMethod(t) => ("async method", Some(t)),
                FunctionKind::Static(t)
                | FunctionKind::StaticGetter(t)
                | FunctionKind::StaticSetter(t) => ("static", Some(t)),
                FunctionKind::AsyncStatic(t) => ("async static", Some(t)),
                FunctionKind::Constructor(t) => ("constructor", Some(t)),
            };
            let resource = resource
                .and_then(|t| resolve.types[t].name.clone())
                .unwrap_or_default();
            let item = func.item_name().to_string();
            let qualified = if resource.is_empty() {
                item.clone()
            } else {
                format!("{resource}.{item}")
            };
            let key = format!("wit:{version}/{iface_name}/{qualified}");
            let (file, line) = location(src, &resolve.render_location(func.span));
            g.add(Node {
                key: key.clone(),
                kind: "wit_function".into(),
                name: item.clone(),
                signature: wit_text(files.lines(src, &file), line),
                file,
                line,
                doc: func.docs.contents.clone().unwrap_or_default(),
                data: obj(json!({
                    "api": version, "package": package_name, "interface": iface_name,
                    "resource": resource, "kind": kind, "qualified": qualified,
                    "since": since(&func.stability),
                })),
            });
            index.funcs.insert(
                (
                    module.clone(),
                    resource.replace('-', "_"),
                    item.replace('-', "_"),
                ),
                key,
            );
        }
        add_types(src, &mut files, &resolve, version, iface_name, iface, g);
    }
    Ok(index)
}

/// Records, enums, variants, flags, resources and aliases declared in one interface.
fn add_types(
    src: &Source,
    files: &mut WitFiles,
    resolve: &Resolve,
    version: &str,
    iface_name: &str,
    iface: &wit_parser::Interface,
    g: &mut Graph,
) {
    let package_name = iface
        .package
        .map(|p| resolve.packages[p].name.to_string())
        .unwrap_or_default();
    for (tname, &tid) in &iface.types {
        let ty = &resolve.types[tid];
        let kind = match &ty.kind {
            TypeDefKind::Record(_) => "record",
            TypeDefKind::Resource => "resource",
            TypeDefKind::Flags(_) => "flags",
            TypeDefKind::Variant(_) => "variant",
            TypeDefKind::Enum(_) => "enum",
            TypeDefKind::Type(_) => "type",
            _ => "other",
        };
        let (file, line) = location(src, &resolve.render_location(ty.span));
        let lines = files.lines(src, &file);
        // `use other.{name}` imports show up as type aliases.
        let is_use = lines
            .get(line.saturating_sub(1) as usize)
            .is_some_and(|l| l.trim_start().starts_with("use "));
        if kind == "type" && ty.span.is_known() && is_use {
            continue;
        }
        // A resource's methods are nodes of their own; keep just its header.
        let text = wit_text(lines, line);
        let signature = if kind == "resource" {
            text.split('{').next().unwrap_or("").trim().to_string()
        } else {
            text
        };
        g.add(Node {
            key: format!("wit-type:{version}/{iface_name}/{tname}"),
            kind: "wit_type".into(),
            name: tname.clone(),
            signature,
            file,
            line,
            doc: ty.docs.contents.clone().unwrap_or_default(),
            data: obj(json!({
                "api": version, "package": package_name, "interface": iface_name,
                "kind": kind, "since": since(&ty.stability),
            })),
        });
    }
}

fn since(s: &Stability) -> String {
    match s {
        Stability::Stable { since, .. } => since.to_string(),
        Stability::Unstable { feature, .. } => format!("unstable {feature}"),
        Stability::Unknown => String::new(),
    }
}

/// `path:line:col` from wit-parser to a checkout-relative path and line.
fn location(src: &Source, rendered: &str) -> (String, u32) {
    let mut parts = rendered.rsplitn(3, ':');
    let _col = parts.next();
    let line = parts.next().and_then(|l| l.parse().ok()).unwrap_or(0);
    let path = parts.next().unwrap_or("");
    (rel_path(&src.root, Path::new(path)), line)
}

/// The declaration starting at `line`, up to its `;` or the end of its `{ }` body.
fn wit_text(lines: &[String], line: u32) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for l in lines.iter().skip(line.saturating_sub(1) as usize) {
        let l = l.split("//").next().unwrap_or("");
        out.push_str(l.trim());
        out.push(' ');
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
        if depth <= 0 && (l.trim_end().ends_with(';') || l.contains('}')) {
            break;
        }
    }
    code(&out)
}

/// Links every method of a `Host*` trait impl in the Wasm host crates to its WIT function.
fn link_hosts(src: &Source, defs: &Defs, version: &str, only: bool, index: &Index, g: &mut Graph) {
    let host_crates: Vec<String> = host_crates(src, version, only);
    for imp in defs.impls.iter().filter(|i| host_crates.contains(&i.krate)) {
        let Some(path) = &imp.trait_path else {
            continue;
        };
        let segs: Vec<&str> = path.split("::").collect();
        let Some(&trait_name) = segs.last() else {
            continue;
        };
        if !trait_name.starts_with("Host") {
            continue;
        }
        let module = if segs.len() >= 2 {
            segs[segs.len() - 2].to_string()
        } else {
            Path::new(&imp.file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string()
        };
        if !index.modules.contains(&module) {
            continue;
        }
        let store = trait_name.ends_with("WithStore");
        let resource = trait_name
            .trim_start_matches("Host")
            .trim_end_matches("WithStore")
            .to_snake_case();
        for &fi in &imp.fns {
            let f = &defs.fns[fi];
            let ident = f.ident.trim_start_matches("r#");
            let item = if ident == "new" { "constructor" } else { ident };
            let named = |item: &str| {
                index
                    .funcs
                    .get(&(module.clone(), resource.clone(), item.to_string()))
            };
            // Bindings escape Rust keywords: `move` becomes `move_`.
            let Some(wit) = named(item).or_else(|| named(item.strip_suffix('_')?)) else {
                continue;
            };
            let key = defs.fn_node(g, &f.key);
            g.add_edge(
                Edge::new(wit, &key, "implemented_by", &f.file, f.line)
                    .with("trait", trait_name)
                    .with("store", store),
            );
        }
    }
}

/// The crate whose `#[api]` declarations Pumpkin's API compiler turns into the WIT.
const DECLARING_CRATE: &str = "pumpkin_plugin_host";

/// Links the functions declared with `#[api]` to the WIT functions generated from them.
fn link_declared(defs: &Defs, index: &Index, g: &mut Graph) {
    let mut methods: HashSet<usize> = HashSet::new();
    for imp in defs.impls.iter().filter(|i| i.krate == DECLARING_CRATE) {
        methods.extend(&imp.fns);
        let Some(api) = imp.api.as_ref().filter(|a| a.resource) else {
            continue;
        };
        let resource = api.name.as_ref().unwrap_or(&imp.self_ty).to_snake_case();
        for &fi in &imp.fns {
            link_one(defs, &defs.fns[fi], &resource, index, g);
        }
    }
    for (fi, f) in defs.fns.iter().enumerate() {
        if f.krate == DECLARING_CRATE && f.api.is_some() && !methods.contains(&fi) {
            link_one(defs, f, "", index, g);
        }
    }
    if !methods.is_empty() {
        link_events(defs, index, g);
    }
}

/// Links the accessors of events to the function that reads or writes the event. Pumpkin's
/// build writes the accessors themselves, so the sources hold only these two.
fn link_events(defs: &Defs, index: &Index, g: &mut Graph) {
    // `get-block-break`, but `teleport-details` for a part added later: only setters have a prefix.
    for (sets, ident) in [(false, "get_event_inner"), (true, "set_event_inner")] {
        let Some(f) = defs
            .fns_named(ident)
            .find(|f| f.krate == "pumpkin_wasm_host")
        else {
            continue;
        };
        let mut accessors: Vec<&String> = index
            .funcs
            .iter()
            .filter(|((module, resource, item), _)| {
                module == "event" && resource == "event" && item.starts_with("set_") == sets
            })
            .map(|(_, wit)| wit)
            .collect();
        accessors.sort();
        for wit in accessors {
            let key = defs.fn_node(g, &f.key);
            g.add_edge(Edge::new(wit, &key, "implemented_by", &f.file, f.line));
        }
    }
}

fn link_one(defs: &Defs, f: &FnDef, resource: &str, index: &Index, g: &mut Graph) {
    if f.test || f.api.as_ref().is_some_and(|a| a.skip) {
        return;
    }
    let ident = f.ident.trim_start_matches("r#");
    let item = match f.api.as_ref().and_then(|a| a.name.as_deref()) {
        Some(name) => name.to_snake_case(),
        None if ident == "new" && !resource.is_empty() => "constructor".into(),
        None => ident.to_snake_case(),
    };
    let wit = index
        .funcs
        .get(&(interface(defs, &f.file), resource.to_string(), item));
    if let Some(wit) = wit {
        let key = defs.fn_node(g, &f.key);
        g.add_edge(Edge::new(wit, &key, "implemented_by", &f.file, f.line));
    }
}

/// The interface a file declares, as a Rust module: its `API_INTERFACE`, or else its name.
fn interface(defs: &Defs, file: &str) -> String {
    defs.consts
        .get("API_INTERFACE")
        .into_iter()
        .flatten()
        .find(|c| c.file == file)
        .and_then(|c| c.str_value.as_deref())
        .or_else(|| Path::new(file).file_stem()?.to_str())
        .unwrap_or("")
        .to_snake_case()
}

/// Crates that implement a WIT version on the host side.
fn host_crates(src: &Source, version: &str, only: bool) -> Vec<String> {
    let needle = format!("pumpkin-plugin-wit/{version}");
    // With one API version any crate can host it (older releases implement it in the
    // server crate); with several, the crate's bindgen path says which.
    let mut out: Vec<String> = src
        .files
        .iter()
        .filter(|f| {
            if only {
                !f.krate.starts_with("pumpkin_plugin")
            } else {
                f.text.contains(&needle)
            }
        })
        .map(|f| f.krate.clone())
        .collect();
    out.sort();
    out.dedup();
    if !only {
        // Shared host code (no bindgen of its own) serves every version.
        out.extend(
            src.files
                .iter()
                .filter(|f| f.krate.starts_with("pumpkin_wasm_host") && f.krate.ends_with("common"))
                .map(|f| f.krate.clone()),
        );
        out.dedup();
    }
    out
}
