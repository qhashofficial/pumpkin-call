//! End-to-end checks on a small tree shaped like Pumpkin.

use std::path::{Path, PathBuf};
use std::{fs, iter};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::diff::{self, Section};
use crate::graph::{Graph, s};
use crate::store::git;
use crate::{cli, extract, run};

const BLOCK_ENTITIES: &str = "crates/pumpkin-core/src/block/entities/mod.rs";

/// The files of the tree.
pub const FILES: &[(&str, &str)] = &[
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
    (
        "crates/pumpkin-protocol/src/bedrock/server/text.rs",
        "#[packet(9)]\npub struct SText { pub message: String }\n",
    ),
    (
        "crates/pumpkin-protocol/src/bedrock/client/set_time.rs",
        "#[packet(10)]
pub struct CSetTime { pub time: VarInt }
impl CSetTime { pub fn new(time: i32) -> Self { Self { time: VarInt(time) } } }
",
    ),
    ("crates/pumpkin-core/Cargo.toml", "[package]\nname = \"pumpkin-core\"\n"),
    (
        "crates/pumpkin-core/src/net/bedrock/mod.rs",
        "use pumpkin_protocol::bedrock::server::text::SText;
impl BedrockClient {
    pub fn handle_play_packet(&self, packet: &RawPacket) {
        match packet.id {
            SText::PACKET_ID => self.handle_chat_message(&SText::read(reader)),
            _ => {}
        }
    }
    pub fn handle_chat_message(&self, packet: &SText) {}
}
",
    ),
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
        "crates/pumpkin-core/src/plugin/api/events/block/block_break.rs",
        "#[derive(Event, Clone)]
pub struct BlockBreakEvent { pub exp: u32 }
impl BlockBreakEvent { pub fn new(exp: u32) -> Self { Self { exp } } }
",
    ),
    (
        "crates/pumpkin-core/src/world/mod.rs",
        "use pumpkin_data::sound::Sound;
use pumpkin_protocol::java::client::play::CSetTime;
pub struct Server { pub advanced_config: AdvancedConfiguration }
impl World {
    /** Runs one tick.
    Players come first. */
    pub fn tick(&self, server: &Server) {
        let distance = server.advanced_config.networking.java.view_distance;
        self.broadcast(&CSetTime::new(1));
        self.play(Sound::Click);
        let _ = PlayerInteractEvent::get_name_static();
    }
    pub fn break_block(&self, server: &Server) {
        server.plugin_manager.fire_blocking(server, BlockBreakEvent::new(3));
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/world/time.rs",
        "use pumpkin_protocol::bedrock::client::set_time::CSetTime;
impl LevelTime { pub fn send_time(&self) { self.broadcast(&CSetTime::new(1)); } }
",
    ),
    (
        "crates/pumpkin-core/src/world/natural_spawner.rs",
        "fn is_valid_spawn_floor(entity_type: &'static EntityType) -> bool {
    entity_type == &EntityType::OCELOT
}
",
    ),
    (
        "crates/pumpkin-core/src/entity/type.rs",
        "pub fn from_type(entity: Entity) -> Arc<dyn EntityBase> {
    match entity.entity_type.id {
        id if id == EntityType::COW.id => CowEntity::new(entity),
        id if id == EntityType::OCELOT.id => OcelotEntity::new(entity),
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/entity/passive/cow.rs",
        "pub struct CowEntity;
impl CowEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        goal_selector.add_goal(0, Box::new(SwimGoal::default()));
    }
}
",
    ),
    (
        "crates/pumpkin-core/src/entity/ai/goal/swim.rs",
        "pub struct SwimGoal;\nimpl Goal for SwimGoal { fn can_start(&self) -> bool { true } }\n",
    ),
    (
        "crates/pumpkin-core/src/item/items/mod.rs",
        "pub fn default_registry() -> Arc<ItemRegistry> { manager.register(AxeItem); }\n",
    ),
    (
        "crates/pumpkin-core/src/item/items/axe.rs",
        "pub struct AxeItem;\nimpl ItemBehaviour for AxeItem { fn use_on_block(&self) {} }\n",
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
    (
        "crates/pumpkin-core/src/block/registry.rs",
        "pub fn default_registry() -> Arc<BlockRegistry> {
    let mut manager = BlockRegistry::default();
    manager.register(ChestBlock);
    manager.register_override(TrappedChestBlock);
    manager.register_fluid(FlowingWater);
    manager
}
",
    ),
    (
        "crates/pumpkin-core/src/block/blocks/chests.rs",
        "#[pumpkin_block(\"minecraft:chest\")]
pub struct ChestBlock;
impl BlockBehaviour for ChestBlock { fn placed(&self) {} }
#[pumpkin_block(\"minecraft:trapped_chest\")]
pub struct TrappedChestBlock;
",
    ),
    (
        "crates/pumpkin-core/src/block/entities/types.rs",
        "pub struct ChestBlockEntity;
impl ChestBlockEntity { pub const ID: &'static str = \"minecraft:chest\"; }
impl BlockEntity for ChestBlockEntity { fn tick(&self) {} }
pub const MAP_BLOCK_ENTITY_ID: &str = \"minecraft:map\";
pub struct MapBlockEntity;
impl BlockEntity for MapBlockEntity {}
pub struct SmokerBlockEntity;
impl SmokerBlockEntity { pub const ID: &'static str = \"minecraft:smoker\"; }
impl_block_entity_for_cooking!(SmokerBlockEntity);
pub type SensorBlockEntity = Sensor<false>;
",
    ),
    (
        BLOCK_ENTITIES,
        "struct BlockEntityFactory { id: &'static str, from_nbt: FromNbt }
const FACTORIES: &[BlockEntityFactory] = &[
    block_entity_entry!(\"chest\", types::ChestBlockEntity, create: |pos| Arc::new(ChestBlockEntity::new(pos))),
    BlockEntityFactory {
        id: types::MAP_BLOCK_ENTITY_ID,
        from_nbt: |nbt, pos| Arc::new(types::MapBlockEntity::from_nbt(nbt, pos)),
    },
    block_entity_entry!(\"smoker\", types::SmokerBlockEntity),
    block_entity_entry!(\"sensor\", types::SensorBlockEntity),
];
pub fn block_entity_from_nbt(nbt: &NbtCompound) -> Option<Arc<dyn BlockEntity>> { find(FACTORIES, nbt) }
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
pub struct NetworkingConfig { pub java: JavaConfig }
pub struct JavaConfig {
    /// How far players see.
    pub view_distance: u8,
    pub max_players: u32,
}
impl Default for JavaConfig {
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
        get-health: func() -> f32;
        clone: func() -> player;
    }
}
",
    ),
    ("crates/pumpkin-plugin-host/Cargo.toml", "[package]\nname = \"pumpkin-plugin-host\"\n"),
    (
        "crates/pumpkin-plugin-host/src/player_state.rs",
        "pub const API_INTERFACE: &str = \"player\";
pub const API_SINCE: &str = \"0.1.0\";

#[api(resource, name = \"player\", mapped)]
impl PlayerHandle {
    pub async fn get_health(&self) -> f32 { 0.0 }
    #[api(name = \"clone\")]
    pub fn clone_player(&self) -> Self { todo!() }
    #[api(skip)]
    pub fn kick(&self) {}
}
",
    ),
    (
        "crates/pumpkin-plugin-wit/v0.2/world.wit",
        "package pumpkin:plugin@0.2.1;

interface %world {
    get-block-by-id: func(id: u16) -> bool;
}
",
    ),
    (
        "crates/pumpkin-plugin-host/src/world_blocks.rs",
        "pub const API_INTERFACE: &str = \"world\";

#[api(blocking)]
pub fn get_block_by_id(id: u16) -> bool { false }
",
    ),
    (
        "crates/pumpkin-plugin-wit/v0.2/event.wit",
        "package pumpkin:plugin@0.2.1;

interface event {
    resource event {
        get-block-break: func() -> bool;
        set-block-break: func(cancelled: bool);
    }
}
",
    ),
    (
        "crates/pumpkin-wasm-host/src/events.rs",
        "fn get_event_inner() {}\nfn set_event_inner() {}\n",
    ),
    ("crates/pumpkin-plugin-api/Cargo.toml", "[package]\nname = \"pumpkin-plugin-api\"\n"),
    (
        "crates/pumpkin-plugin-api/src/lib.rs",
        "pub trait Plugin { fn on_load(&self, context: Context) -> Result<()>; }\n",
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

/// Writes the tree to `dir`.
pub fn fixture(dir: &Path) -> Result<()> {
    for (path, text) in FILES {
        let full = dir.join(path);
        fs::create_dir_all(full.parent().context("no parent")?)?;
        fs::write(full, text)?;
    }
    Ok(())
}

/// A temporary directory with the tree as a git repository in `pumpkin`. Commands that run in
/// it keep their cache in `cache`.
pub struct Sandbox(TempDir);

impl Sandbox {
    pub fn new() -> Result<Self> {
        let sandbox = Self(tempfile::tempdir()?);
        fixture(&sandbox.path("pumpkin"))?;
        fs::create_dir(sandbox.path("elsewhere"))?;
        sandbox.git(&["init", "--quiet", "--initial-branch=master"])?;
        sandbox.commit("feat: first (#1)")?;
        Ok(sandbox)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Runs git in the checkout.
    pub fn git(&self, args: &[&str]) -> Result<String> {
        let user = [
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        git(&self.path("pumpkin"), &[&user[..], args].concat())
    }

    /// Commits every change in the checkout and returns the commit.
    pub fn commit(&self, subject: &str) -> Result<String> {
        self.git(&["add", "--all"])?;
        self.commit_staged(subject)
    }

    pub fn commit_staged(&self, subject: &str) -> Result<String> {
        self.git(&["commit", "--quiet", "--message", subject])?;
        self.git(&["rev-parse", "HEAD"])
    }

    /// What `pumpkin-call <args>` prints when it runs in the directory `dir` of the sandbox.
    pub fn run(&self, dir: &str, args: &[&str]) -> Result<String> {
        let args = iter::once(&"pumpkin-call").chain(args);
        let matches = cli().try_get_matches_from(args)?;
        run(&self.path(dir), &self.path("cache"), &matches)
    }

    /// The error of a command that has to fail.
    pub fn fail(&self, dir: &str, args: &[&str]) -> Result<String> {
        match self.run(dir, args) {
            Ok(text) => bail!("{args:?} was accepted and printed {text:?}"),
            Err(e) => Ok(format!("{e:#}")),
        }
    }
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
    assert_eq!(g.warnings, Vec::<String>::new());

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
    assert_eq!(
        out_to(&g, "wit:v0.2/player/player.get-health", "implemented_by"),
        ["fn:pumpkin_plugin_host::player_state::PlayerHandle::get_health"]
    );
    assert_eq!(
        out_to(&g, "wit:v0.2/player/player.clone", "implemented_by"),
        ["fn:pumpkin_plugin_host::player_state::PlayerHandle::clone_player"]
    );
    assert_eq!(
        out_to(&g, "wit:v0.2/world/get-block-by-id", "implemented_by"),
        ["fn:pumpkin_plugin_host::world_blocks::get_block_by_id"]
    );
    assert_eq!(
        out_to(&g, "wit:v0.2/event/event.set-block-break", "implemented_by"),
        ["fn:pumpkin_wasm_host::events::set_event_inner"]
    );
    assert!(out_to(&g, "wit:v0.2/player/player.kick", "implemented_by").is_empty());

    let key = g
        .node("config:networking.java.view_distance")
        .context("config key")?;
    assert_eq!(s(&key.data, "default"), "10");
    let shorthand = g
        .node("config:networking.java.max_players")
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
fn blocks_are_read_from_every_register_call() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let g = extract::index(dir.path())?;
    let blocks: Vec<&str> = g
        .nodes
        .iter()
        .filter(|n| n.kind == "block")
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(blocks, ["ChestBlock", "TrappedChestBlock"]);
    Ok(())
}

/// Name, id, hooks and place of registration of every block entity.
fn block_entities(g: &Graph) -> Vec<(&str, &str, String, u32)> {
    g.nodes
        .iter()
        .filter(|n| n.kind == "block_entity")
        .map(|n| {
            let line = g.out_edges(&n.key).map(|e| e.line).next().unwrap_or(0);
            (
                n.name.as_str(),
                s(&n.data, "id"),
                n.data["hooks"].to_string(),
                line,
            )
        })
        .collect()
}

#[test]
fn block_entities_are_read_from_a_table_and_from_a_match() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let table = extract::index(dir.path())?;
    let (tick, none) = (r#"["tick"]"#.to_string(), "[]".to_string());
    assert_eq!(
        block_entities(&table),
        [
            ("ChestBlockEntity", "minecraft:chest", tick.clone(), 3),
            ("MapBlockEntity", "minecraft:map", none.clone(), 4),
            ("SensorBlockEntity", "", none.clone(), 9),
            ("SmokerBlockEntity", "minecraft:smoker", none.clone(), 8),
        ]
    );
    assert_eq!(
        out_to(&table, "block_entity:ChestBlockEntity", "registered_in"),
        ["fn:pumpkin_core::block::entities::block_entity_from_nbt"]
    );
    // An alias has no struct of its own, so its row is the place to open.
    let alias = table
        .node("block_entity:SensorBlockEntity")
        .context("alias")?;
    assert_eq!((alias.file.as_str(), alias.line), (BLOCK_ENTITIES, 9));

    // The releases up to 0.3.0 build them in a match.
    fs::write(
        dir.path().join(BLOCK_ENTITIES),
        "pub fn block_entity_from_nbt(nbt: &NbtCompound) -> Option<Arc<dyn BlockEntity>> {
    match id {
        types::ChestBlockEntity::ID => Some(Arc::new(types::ChestBlockEntity::from_nbt(nbt, pos))),
        types::MAP_BLOCK_ENTITY_ID => Some(Arc::new(types::MapBlockEntity::from_nbt(nbt, pos))),
        types::SmokerBlockEntity::ID => Some(Arc::new(types::SmokerBlockEntity::from_nbt(nbt, pos))),
        types::SensorBlockEntity::ID => Some(Arc::new(types::SensorBlockEntity::from_nbt(nbt, pos))),
        _ => None,
    }
}
",
    )?;
    let arms = extract::index(dir.path())?;
    assert_eq!(
        block_entities(&arms),
        [
            ("ChestBlockEntity", "minecraft:chest", tick, 3),
            ("MapBlockEntity", "minecraft:map", none.clone(), 4),
            ("SensorBlockEntity", "", none.clone(), 6),
            ("SmokerBlockEntity", "minecraft:smoker", none, 5),
        ]
    );
    Ok(())
}

#[test]
fn spawn_rules_are_read_wherever_the_spawner_is() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fixture(dir.path())?;
    let world = dir.path().join("crates/pumpkin-core/src/world");
    let moved = world.join("spawner/natural_spawner.rs");
    fs::create_dir(world.join("spawner"))?;
    let rules = fs::read_to_string(world.join("natural_spawner.rs"))?;
    let tests = "#[cfg(test)]
mod tests {
    fn cows_spawn_on_grass() { spawn(&EntityType::COW) }
}
";
    fs::write(&moved, rules + tests)?;
    fs::remove_file(world.join("natural_spawner.rs"))?;
    let g = extract::index(dir.path())?;
    let mut rules: Vec<_> = g
        .edges
        .iter()
        .filter(|e| e.kind == "spawn_rule")
        .map(|e| (e.src.as_str(), e.data.get("test").is_some()))
        .collect();
    rules.sort_unstable();
    assert_eq!(rules, [("entity:COW", true), ("entity:OCELOT", false)]);
    Ok(())
}

#[test]
fn a_comment_is_quoted_line_by_line() -> Result<()> {
    let sandbox = Sandbox::new()?;
    fs::write(
        sandbox.path("pumpkin/crates/pumpkin-core/src/lib.rs"),
        "/** First.\r\nwarning: \u{202e}second.\u{2028}Third.\n\u{1b}[2J\tFourth. */
         pub fn odd(a: u8, // not a comment you see\n b: u8) {}\n",
    )?;
    let answer = sandbox.run("pumpkin", &["card", "odd"])?;
    let body: Vec<&str> = answer
        .lines()
        .skip_while(|l| !l.starts_with("fn "))
        .collect();
    assert_eq!(
        body[..6],
        [
            "fn odd",
            "  at crates/pumpkin-core/src/lib.rs:4",
            "  pub fn odd(a: u8, b: u8)",
            "  /// First.",
            "  /// warning: second. Third.",
            "  ///  Fourth.",
        ],
        "{answer}"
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
    let sections = diff::diff(&before, &after, true);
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
    assert!(
        diff::diff(&after, &after, true)
            .iter()
            .all(Section::is_empty)
    );
    Ok(())
}
