# What the next release brings (since 0.3.1+26.4.1-26.70)

- from: `07c5eb107` (2026-12-25), Java 778 (26.4.1), Bedrock 2259 (1.26.70)
- to: `6ce092004` (2027-01-02), Java 778 (26.4.1), Bedrock 2259 (1.26.70)

| area | added | removed | changed |
| --- | --- | --- | --- |
| Plugin API (WIT) | 0 | 0 | 0 |
| Plugin SDK | 0 | 0 | 0 |
| Plugin events | 0 | 0 | 19 |
| Packets | 0 | 0 | 1 |
| Config | 1 | 0 | 0 |
| Commands and permissions | 0 | 0 | 0 |
| Registries | 1 | 0 | 12 |
| Generated data | 1 | 1 | 0 |

## Plugin events

### Changed (19)

- event `BlockBreakEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_break.rs:16): fired in +common world::blocks::breaking::World::fire_block_break_event -common world::World::fire_block_break_event
- event `BlockDispenseLootEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_dispense_loot.rs:12): fired in +common block::entities::vault::VaultBlockEntity::unlock
- event `BlockSpreadEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_spread.rs:12): fired in +common block::entities::sculk_catalyst::CatalystLevel::sculk_spread
- event `EntitySpawnEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_spawn.rs:9): fired in +common world::World::allow_entity_spawn -common world::World::spawn_entity_with
- event `GenericGameEvent` (crates/pumpkin-core/src/plugin/api/events/world/generic_game.rs:8): fired in +common world::game_event::World::emit_game_event_with_context -common world::World::emit_game_event_with_context
- event `LootGenerateEvent` (crates/pumpkin-core/src/plugin/api/events/world/loot_generate.rs:7): fired in +common block::entities::vault::VaultBlockEntity::unlock, +common world::loot::level::World::generate_loot -common world::World::generate_loot
- event `PacketReceivedEvent` (crates/pumpkin-core/src/plugin/api/events/server/packet.rs:12): fired in +common entity::player::Player::filter_inbound_packet -bedrock entity::player::Player::process_inbound_packets, -java net::java::JavaClient::handle_play_packet
- event `PlayerChangeWorldEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_change_world.rs:27): fired in +common entity::player::Player::prepare_world_change, +common world::players::respawn::World::respawn_player -common entity::player::Player::teleport_world_with_vehicle, -common world::World::respawn_player
- event `PlayerChangedWorldEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_changed_world.rs:12): fired in +common entity::player::Player::change_world -common entity::player::Player::teleport_world_with_vehicle
- event `PlayerInteractAtEntityEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_interact_at_entity.rs:10): fired in +java net::java::play::interact::JavaClient::finish_interaction -java net::java::play::interact::JavaClient::handle_interact
- event `PlayerJoinEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_join.rs:14): fired in +common world::players::join::World::announce_player_join -common world::World::announce_player_join
- event `PlayerLeaveEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_leave.rs:14): fired in +common world::players::list::World::remove_player -common world::World::remove_player
- event `PlayerRespawnEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_respawn.rs:23): fired in +common world::players::respawn::World::respawn_player -common world::World::respawn_player
- event `PlayerSpawnLocationEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_spawn_location.rs:11): fired in +common world::players::respawn::World::respawn_player -common world::World::respawn_player
- event `PlayerTeleportEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_teleport.rs:40): fired in +common entity::player::Player::prepare_same_world_teleport, +common entity::player::Player::prepare_world_change, +common entity::player::Player::teleport_event -common entity::player::Player::fire_teleport_event
- event `SculkBloomEvent` (crates/pumpkin-core/src/plugin/api/events/block/sculk_bloom.rs:11): fired in +common block::entities::sculk_catalyst::SculkCatalystBlockEntity::handle_game_event
- event `VaultDisplayItemEvent` (crates/pumpkin-core/src/plugin/api/events/block/vault_display_item.rs:12): fired in +common block::entities::vault::VaultBlockEntity::should_display
- event `WorldSaveEvent` (crates/pumpkin-core/src/plugin/api/events/world/world_save.rs:7): fired in +common world::persistence::save::World::save -common world::World::save
- event `WorldUnloadEvent` (crates/pumpkin-core/src/plugin/api/events/world/world_load.rs:22): fired in +common world::persistence::save::World::unload -common world::World::unload


## Packets

### Changed (1)

- bedrock serverbound `SText` 0x09 (crates/pumpkin-protocol/src/bedrock/server/text.rs:12): handler +net::bedrock::BedrockClient::try_enqueue_broadcast_packet


## Config

### Added (1)

- config `world.region_tick_scheduler` (crates/pumpkin-config/src/world.rs:36)


## Registries

### Added (1)

- goal `LinkedGoal` (crates/pumpkin-core/src/entity/ai/goal/goal_selector.rs:840)

### Changed (12)

- block `SoulFireBlock` (crates/pumpkin-core/src/block/blocks/fire/soul_fire.rs:14): hooks +placed
- goal `ActiveTargetGoal` (crates/pumpkin-core/src/entity/ai/goal/active_target.rs:82): hooks +tick_reach
- goal `BowAttackGoal` (crates/pumpkin-core/src/entity/ai/goal/bow_attack.rs:22): hooks +tick_reach
- goal `CreeperIgniteGoal` (crates/pumpkin-core/src/entity/ai/goal/creeper_ignite.rs:10): hooks +tick_reach
- goal `DestroyEggGoal` (crates/pumpkin-core/src/entity/ai/goal/destroy_egg.rs:12): hooks +tick_reach
- goal `MoveThroughVillageGoal` (crates/pumpkin-core/src/entity/ai/goal/move_through_village.rs:22): hooks +tick_reach
- goal `MoveToTargetPosGoal` (crates/pumpkin-core/src/entity/ai/goal/move_to_target_pos.rs:15): hooks +tick_reach
- goal `RevengeGoal` (crates/pumpkin-core/src/entity/ai/goal/revenge.rs:19): hooks +tick_reach
- goal `SpearUseGoal` (crates/pumpkin-core/src/entity/ai/goal/spear_use.rs:51): hooks +tick_reach
- goal `SpiderAttackGoal` (crates/pumpkin-core/src/entity/ai/goal/spider_attack.rs:9): hooks +tick_reach
- goal `StepAndDestroyBlockGoal` (crates/pumpkin-core/src/entity/ai/goal/step_and_destroy_block.rs:18): hooks +tick_reach
- goal `ZombieAttackGoal` (crates/pumpkin-core/src/entity/ai/goal/zombie_attack.rs:6): hooks +tick_reach


## Generated data

### Added (1)

- data table `loaded_tags` (crates/pumpkin-data/src/loaded_tags.rs:0)

### Removed (1)

- data table `status_effect` (crates/pumpkin-data/src/generated/status_effect.rs:0)

