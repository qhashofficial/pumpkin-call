//! End-to-end checks on a small tree shaped like Pumpkin.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use serde_json::{Value, json};

use crate::diff::{self, Section};
use crate::graph::{Graph, s, sha256};
use crate::{cli, extract, mcp, run, store};

const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", "[workspace.package]\nversion = \"9.9.9\"\n"),
    (
        "assets/packets.json",
        r#"{"version": 999, "serverbound": {"play": {"use_item": 63}}, "clientbound": {"play": {"set_time": 10}}}"#,
    ),
    ("crates/pumpkin-data/Cargo.toml", "[package]\nname = \"pumpkin-data\"\n"),
    (
        "crates/pumpkin-data/src/lib.rs",
        "#[path = \"generated/packet.rs\"]\npub mod packet;\npub mod sound;\n",
    ),
    ("crates/pumpkin-data/src/sound.rs", "pub enum Sound { Click }\n"),
    (
        "crates/pumpkin-data/src/generated/packet.rs",
        "pub const CURRENT_MC_VERSION: JavaMinecraftVersion = pumpkin_util::version::JavaMinecraftVersion::V_99_1;
pub mod serverbound { pub mod play {
    pub const USE_ITEM: super::super::PacketId = super::super::PacketId(63i32);
    pub const ITEM_USE: super::super::PacketId = USE_ITEM;
} }
pub mod clientbound { pub mod play {
    pub const SET_TIME: super::super::PacketId = super::super::PacketId(10i32);
} }
",
    ),
    ("crates/pumpkin-protocol/Cargo.toml", "[package]\nname = \"pumpkin-protocol\"\n"),
    (
        "crates/pumpkin-protocol/src/java/server/play/use_item.rs",
        "use pumpkin_data::packet::serverbound::play::ITEM_USE;
/// Sent when the player uses the item in hand.
#[java_packet(ITEM_USE)]
pub struct SUseItem { pub hand: i32 }
",
    ),
    (
        "crates/pumpkin-protocol/src/java/client/play/set_time.rs",
        "use pumpkin_data::packet::clientbound::play::SET_TIME;
#[java_packet(SET_TIME)]
pub struct CSetTime { pub time: i64 }
impl CSetTime { pub fn new(time: i64) -> Self { Self { time } } }
",
    ),
    ("crates/pumpkin-core/Cargo.toml", "[package]\nname = \"pumpkin-core\"\n"),
    (
        "crates/pumpkin-core/src/net/java/mod.rs",
        "use pumpkin_protocol::java::server::play::SUseItem;
impl JavaClient {
    pub fn handle_play_packet(&self, packet: &RawPacket) {
        match packet.id {
            id if id == SUseItem::to_id(version) => {
                self.handle_use_item(&SUseItem::read(&mut payload));
            }
            _ => {}
        }
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/net/java/play/use_item.rs",
        "impl JavaClient {
    pub fn handle_use_item(&self, server: &Server, packet: &SUseItem) {
        let event = PlayerInteractEvent::new(InteractAction::RightClickBlock);
        send_cancellable! {{
            server;
            event;
            'after: { server.item_registry.on_use(); }
        }}
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/net/bedrock/play/inventory_action.rs",
        "impl BedrockClient {
    pub fn handle_inventory_action(&self, server: &Server) {
        server.plugin_manager.fire_blocking(server, PlayerInteractEvent::new(InteractAction::RightClickAir));
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/plugin/api/events/player/player_interact_event.rs",
        "/// Fired when a player clicks.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerInteractEvent { pub action: InteractAction }
impl PlayerInteractEvent {
    pub fn new(action: InteractAction) -> Self { Self { action } }
    pub fn get_name_static() -> &'static str { \"x\" }
}
",
    ),
    (
        "crates/pumpkin-core/src/world/mod.rs",
        "use pumpkin_data::sound::Sound;
pub struct Server { pub advanced_config: AdvancedConfiguration }
impl World {
    /** Runs one tick.
    Players come first. */
    pub fn tick(&self, server: &Server) {
        let distance = server.advanced_config.networking.view_distance;
        self.broadcast(&CSetTime::new(1));
        self.play(Sound::Click);
        let _ = PlayerInteractEvent::get_name_static();
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/command/commands/mod.rs",
        "pub fn default_dispatcher() { time::register(&mut dispatcher, registry); }\n",
    ),
    (
        "crates/pumpkin-core/src/command/commands/time.rs",
        "const DESCRIPTION: &str = \"Query the time.\";
const PERMISSION: &str = \"minecraft:command.time\";
struct QueryExecutor;
impl CommandExecutor for QueryExecutor { fn execute(&self, context: &CommandContext) {} }
pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(PERMISSION, DESCRIPTION, PermissionDefault::Op(PermissionLvl::Two)));
    dispatcher.register(command(\"time\", DESCRIPTION).requires(PERMISSION).executes(QueryExecutor));
}
",
    ),
    ("crates/pumpkin-config/Cargo.toml", "[package]\nname = \"pumpkin-config\"\n"),
    (
        "crates/pumpkin-config/src/lib.rs",
        "pub struct PumpkinConfig {
    #[serde(flatten)]
    pub advanced: AdvancedConfiguration,
}
impl LoadConfiguration for PumpkinConfig {
    fn get_path() -> &'static Path {
        Path::new(\"pumpkin.toml\")
    }
}
pub struct AdvancedConfiguration { pub networking: NetworkingConfig }
pub struct NetworkingConfig {
    /// How far players see.
    pub view_distance: u8,
    pub max_players: u32,
}
impl Default for NetworkingConfig {
    fn default() -> Self {
        let max_players = 20;
        Self { view_distance: 10, max_players }
    }
}
",
    ),
    (
        "crates/pumpkin-plugin-wit/v0.2/player.wit",
        "package pumpkin:plugin@0.2.1;

interface player {
    resource player {
        /// Updates the skin.
        set-skin: func(skin: string);
        kick: func();
    }
}
",
    ),
    ("crates/pumpkin-wasm-host/Cargo.toml", "[package]\nname = \"pumpkin-wasm-host\"\n"),
    (
        "crates/pumpkin-wasm-host/src/player.rs",
        "use crate::pumpkin::plugin::player::HostPlayer;
impl HostPlayer for PluginHostState {
    fn set_skin(&mut self, player: Resource<Player>, skin: String) {}
}
",
    ),
];

fn fixture(dir: &Path) -> Result<()> {
    for (path, text) in FILES {
        let full = dir.join(path);
        fs::create_dir_all(full.parent().context("no parent")?)?;
        fs::write(full, text)?;
    }
    Ok(())
}

/// Puts the fixture into a git repository and returns its only commit.
fn checkout(dir: &Path) -> Result<String> {
    fixture(dir)?;
    store::git(dir, &["init", "--quiet"])?;
    store::git(dir, &["add", "--all"])?;
    commit(dir)
}

/// Commits what is staged in `dir` and returns the commit.
fn commit(dir: &Path) -> Result<String> {
    store::git(
        dir,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--message=fixture",
        ],
    )?;
    store::git(dir, &["rev-parse", "HEAD"])
}

/// What `pumpkin-codegraph <args>` prints in `dir`.
fn run_cli(dir: &Path, args: &[&str]) -> Result<String> {
    let args = std::iter::once(&"pumpkin-codegraph").chain(args);
    run(dir, &cli().try_get_matches_from(args)?)
}

fn out_to<'a>(g: &'a Graph, key: &str, kind: &str) -> Vec<&'a str> {
    g.out_edges(key)
        .filter(|e| e.kind == kind)
        .map(|e| e.dst.as_str())
        .collect()
}

#[test]
fn layers_link_the_right_code() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let g = extract::index(dir.path())?;

    let packet = g
        .node("packet:java:serverbound:play:use_item")
        .context("packet")?;
    assert_eq!(packet.data.get("id"), Some(&json!(63)));
    assert_eq!(s(&packet.data, "struct"), "SUseItem");
    assert_eq!(packet.doc, "Sent when the player uses the item in hand.");
    let handler = "fn:pumpkin_core::net::java::play::use_item::JavaClient::handle_use_item";
    assert_eq!(out_to(&g, &packet.key, "handled_by"), [handler]);

    // Fired through the macro on Java and directly on Bedrock; the name lookup is no site.
    let mut sites: Vec<(String, String, String)> = g
        .in_edges("event:PlayerInteractEvent")
        .filter(|e| e.kind == "fires")
        .map(|e| {
            (
                s(&e.data, "platform").into(),
                s(&e.data, "how").into(),
                e.data["variants"].to_string(),
            )
        })
        .collect();
    sites.sort();
    assert_eq!(
        sites,
        [
            (
                "bedrock".into(),
                "fire_blocking".into(),
                r#"["InteractAction::RightClickAir"]"#.into()
            ),
            (
                "java".into(),
                "send_cancellable".into(),
                r#"["InteractAction::RightClickBlock"]"#.into()
            ),
        ]
    );

    assert_eq!(
        out_to(&g, "wit:v0.2/player/player.set-skin", "implemented_by"),
        ["fn:pumpkin_wasm_host::player::<PluginHostState as HostPlayer>::set_skin"]
    );
    assert!(out_to(&g, "wit:v0.2/player/player.kick", "implemented_by").is_empty());

    let key = g
        .node("config:networking.view_distance")
        .context("config key")?;
    assert_eq!(s(&key.data, "default"), "10");
    let shorthand = g
        .node("config:networking.max_players")
        .context("shorthand key")?;
    assert_eq!(s(&shorthand.data, "default"), "20");
    assert_eq!(key.doc, "How far players see.");
    let readers: Vec<&str> = g
        .in_edges(&key.key)
        .filter(|e| e.kind == "reads")
        .map(|e| e.src.as_str())
        .collect();
    assert_eq!(readers, ["fn:pumpkin_core::world::World::tick"]);

    let time = g.node("command:time").context("command")?;
    assert_eq!(s(&time.data, "permission"), "minecraft:command.time");
    assert_eq!(s(&time.data, "default"), "Op(Two)");
    assert_eq!(time.data.get("registered"), Some(&Value::Bool(true)));
    assert_eq!(
        out_to(&g, "command:time", "executed_by"),
        ["fn:pumpkin_core::command::commands::time::<QueryExecutor as CommandExecutor>::execute"]
    );

    assert_eq!(
        out_to(&g, "packet:java:clientbound:play:set_time", "sent_by"),
        ["fn:pumpkin_core::world::World::tick"]
    );
    let users: Vec<&str> = g.in_edges("data:sound").map(|e| e.src.as_str()).collect();
    assert!(
        users.contains(&"fn:pumpkin_core::world::World::tick"),
        "{users:?}"
    );
    Ok(())
}

#[test]
fn diff_reports_a_lost_fire_site() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let before = extract::index(dir.path())?;
    fs::write(
        dir.path()
            .join("crates/pumpkin-core/src/net/bedrock/play/inventory_action.rs"),
        "impl BedrockClient { pub fn handle_inventory_action(&self) {} }\n",
    )?;
    let after = extract::index(dir.path())?;
    let sections = diff::diff(&before, &after);
    let events = sections
        .iter()
        .find(|s| s.title == "Plugin events")
        .context("events section")?;
    assert_eq!(events.changed.len(), 1);
    assert!(
        events.changed[0].contains(
            "-bedrock net::bedrock::play::inventory_action::BedrockClient::handle_inventory_action"
        ),
        "{}",
        events.changed[0]
    );
    assert!(diff::diff(&after, &after).iter().all(Section::is_empty));
    Ok(())
}

#[test]
fn mcp_answers_a_tool_call() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(mcp::handle(dir.path(), &notification).is_none());

    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "fires", "arguments": {"query": "PlayerInteractEvent"}}});
    let reply = mcp::handle(dir.path(), &call).context("no reply")?;
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .context("text")?;
    assert!(text.contains("fires on: java and bedrock"), "{text}");
    assert_eq!(reply["result"]["isError"], false);
    Ok(())
}

#[test]
fn the_same_commit_gives_the_same_sum() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let commit = checkout(dir.path())?;
    let first = store::index(dir.path(), &commit)?;
    assert_eq!(store::index(dir.path(), "HEAD")?.sha256, first.sha256);

    let file = dir.path().join("graph.json.gz");
    first.save(&file)?;
    let mut json = Vec::new();
    GzDecoder::new(File::open(&file)?).read_to_end(&mut json)?;
    assert_eq!(sha256(&json), first.sha256, "the sum is over the JSON");
    assert!(
        String::from_utf8(json)?.contains(r#""data":{"crate":"pumpkin_core","path":"#),
        "maps are sorted"
    );

    let loaded = Graph::load(&file).context("the stored graph")?;
    assert_eq!(loaded.sha256, first.sha256);
    assert_eq!(loaded.meta["commit"], commit);
    Ok(())
}

#[test]
fn index_writes_the_graph_and_prints_its_sum() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let commit = checkout(dir.path())?;
    let file = dir.path().join("out/graph.json.gz");
    let out = file.to_str().context("not UTF-8")?;
    let printed = run_cli(dir.path(), &["index", "--commit", "HEAD", "--out", out])?;
    let stored = Graph::load(&file).context("the written graph")?;
    assert_eq!(printed, format!("{}  {commit}\n", stored.sha256));
    assert_eq!(
        run_cli(dir.path(), &["index", "--commit", "HEAD"])?,
        printed
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_commit_is_read_without_links_and_names_its_submodules() -> Result<()> {
    let (dir, outside) = (tempfile::tempdir()?, tempfile::tempdir()?);
    fs::write(
        outside.path().join("other.rs"),
        "pub fn not_in_the_commit() {}",
    )?;
    let first = checkout(dir.path())?;
    std::os::unix::fs::symlink(outside.path(), dir.path().join("crates/link"))?;
    store::git(dir.path(), &["add", "--all"])?;
    let wit = "crates/pumpkin-plugin-wit";
    store::git(dir.path(), &["rm", "-r", "--cached", "--quiet", wit])?;
    let submodule = format!("160000,{first},{wit}");
    store::git(
        dir.path(),
        &["update-index", "--add", "--cacheinfo", &submodule],
    )?;
    commit(dir.path())?;

    let graph = store::index(dir.path(), "HEAD")?;
    let linked: Vec<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.name == "not_in_the_commit")
        .map(|n| n.key.as_str())
        .collect();
    assert_eq!(linked, [""; 0]);
    assert_eq!(
        graph.warnings,
        ["crates/pumpkin-plugin-wit is a git submodule and is not in this graph"]
    );
    Ok(())
}

#[test]
fn line_endings_do_not_change_the_graph() -> Result<()> {
    let (unix, windows) = (tempfile::tempdir()?, tempfile::tempdir()?);
    fixture(unix.path())?;
    for (path, text) in FILES {
        let full = windows.path().join(path);
        fs::create_dir_all(full.parent().context("no parent")?)?;
        fs::write(full, text.replace('\n', "\r\n"))?;
    }
    let json = |dir: &Path| anyhow::Ok(serde_json::to_string(&extract::index(dir)?)?);
    assert_eq!(json(windows.path())?, json(unix.path())?);
    Ok(())
}

#[test]
fn refs_cannot_be_git_options() -> Result<()> {
    let dir = tempfile::tempdir()?;
    checkout(dir.path())?;
    let long = "a".repeat(129);
    for spec in [
        "",
        "-h",
        "--help",
        "--output=stolen",
        "HEAD HEAD",
        "HEAD\n",
        "HEAD..HEAD",
        "HEAD:assets/packets.json",
        "../../etc/passwd",
        &long,
    ] {
        let refused = store::index(dir.path(), spec);
        let message = refused.err().context(format!("{spec:?} was accepted"))?;
        assert!(message.to_string().contains("is not a"), "{message}");
    }
    assert!(!dir.path().join("stolen").exists());
    Ok(())
}
