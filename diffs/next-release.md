# What the next release brings (since 0.3.0+26.4-26.70)

- from: `6f6321a82` (2026-12-12), Java 778 (26.4), Bedrock 2259 (1.26.70)
- to: `87cc42ad5` (2026-12-25), Java 778 (26.4.1), Bedrock 2259 (1.26.70)

| area | added | removed | changed |
| --- | --- | --- | --- |
| Plugin API (WIT) | 17 | 0 | 1 |
| Plugin SDK | 2 | 0 | 0 |
| Plugin events | 0 | 0 | 48 |
| Packets | 5 | 0 | 0 |
| Config | 1 | 0 | 0 |
| Commands and permissions | 0 | 0 | 3 |
| Registries | 7 | 9 | 71 |
| Generated data | 1 | 0 | 0 |

## Plugin API (WIT)

### Added (17)

- v0.2 `event/teleport-cause` (crates/pumpkin-plugin-wit/v0.2/event.wit:92)
- v0.2 `event/teleport-details` (crates/pumpkin-plugin-wit/v0.2/event.wit:114)
- v0.2 `java-packets/particle-randomization` (crates/pumpkin-plugin-wit/v0.2/java-packets.wit:1719)
- v0.2 `server/custom-biome-config` (crates/pumpkin-plugin-wit/v0.2/server.wit:16)
- v0.2 `world/generator-phases` (crates/pumpkin-plugin-wit/v0.2/world.wit:1280)
- v0.2 `world/overlay-phases` (crates/pumpkin-plugin-wit/v0.2/world.wit:1270)
- v0.2 `world/phase-mode` (crates/pumpkin-plugin-wit/v0.2/world.wit:1259)
- v0.2 `event/event.set-teleport-details` (crates/pumpkin-plugin-wit/v0.2/event.wit:2384)
- v0.2 `event/event.teleport-details` (crates/pumpkin-plugin-wit/v0.2/event.wit:2383)
- v0.2 `server/server.create-world-with-worker` (crates/pumpkin-plugin-wit/v0.2/server.wit:255)
- v0.2 `server/server.get-biome-raw-id` (crates/pumpkin-plugin-wit/v0.2/server.wit:367)
- v0.2 `server/server.register-custom-biome` (crates/pumpkin-plugin-wit/v0.2/server.wit:363)
- v0.2 `world/chunk.get-biome-raw-id` (crates/pumpkin-plugin-wit/v0.2/world.wit:780)
- v0.2 `world/world.add-worldgen-worker` (crates/pumpkin-plugin-wit/v0.2/world.wit:1201)
- v0.2 `world/world.get-biome-raw-id` (crates/pumpkin-plugin-wit/v0.2/world.wit:1119)
- v0.2 `world/world.remove-worldgen-worker` (crates/pumpkin-plugin-wit/v0.2/world.wit:1210)
- v0.2 `world/world.set-worldgen-worker` (crates/pumpkin-plugin-wit/v0.2/world.wit:1191)

### Changed (1)

- v0.2 `common/raw-text-component` (crates/pumpkin-plugin-wit/v0.2/common.wit:13): since `` → `0.1.0`


## Plugin SDK

### Added (2)

- api `events::EventRef::set_teleport_details` (crates/pumpkin-plugin-api/src/events.rs:100)
- api `events::EventRef::teleport_details` (crates/pumpkin-plugin-api/src/events.rs:92)


## Plugin events

### Changed (48)

- event `AreaEffectCloudApplyEvent` (crates/pumpkin-core/src/plugin/api/events/entity/area_effect_cloud_apply.rs:6): fired in +common entity::area_effect_cloud::AreaEffectCloudEntity::tick
- event `AsyncStructureGenerateEvent` (crates/pumpkin-core/src/plugin/api/events/world/async_structure_generate.rs:7): fired in +common world::plugin_events::World::async_structure_generate -common world::World::async_structure_generate
- event `AsyncStructureSpawnEvent` (crates/pumpkin-core/src/plugin/api/events/world/async_structure_spawn.rs:7): fired in +common world::plugin_events::World::async_structure_spawn -common world::World::async_structure_spawn
- event `BlockBreakEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_break.rs:16): fired in +common world::World::fire_block_break_event -common world::World::break_block_inner
- event `BlockBrushEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_brush.rs:11): fired in +common item::items::brush::BrushItem::stroke -common item::items::brush::BrushItem::use_on_block
- event `BlockCanBuildEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_can_build.rs:15): fired in +common block::placement::BlockRegistry::place_block -common block::registry::BlockRegistry::place_block
- event `BlockDestroyEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_destroy.rs:15): fired in +common world::block_update::World::shape_destroy_drops -common world::World::execute_shape_update
- event `BlockDropItemEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_drop_item.rs:11): fired in +common block::fire_block_drop_event -common block::collect_loot
- event `BlockExpEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_exp.rs:9): fired in +common block::pop_experience -common block::drop_loot
- event `BlockFormEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_form.rs:12): fired in +common block::fluid::form_from_fluid, +common world::environment::weather::World::tick_precipitation -common block::fluid::lava::FlowingLava::receive_neighbor_fluids, -common block::fluid::water::FlowingWater::receive_neighbor_fluids, -common world::World::tick_precipitation
- event `BlockPhysicsEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_physics.rs:11): fired in +common world::block_update::World::execute_neighbor_update -common world::World::execute_neighbor_update
- event `BlockPlaceEvent` (crates/pumpkin-core/src/plugin/api/events/block/block_place.rs:16): fired in +common block::placement::BlockRegistry::place_block -common block::registry::BlockRegistry::place_block
- event `CauldronLevelChangeEvent` (crates/pumpkin-core/src/plugin/api/events/block/cauldron_level_change.rs:22): fired in +common block::blocks::cauldron::change_cauldron -common block::blocks::cauldron::fire_cauldron_change
- event `ChunkPopulateEvent` (crates/pumpkin-core/src/plugin/api/events/world/chunk_populate.rs:7): fired in +common world::plugin_events::World::populate_chunk -common world::World::populate_chunk
- event `ChunkUnloadEvent` (crates/pumpkin-core/src/plugin/api/events/world/chunk_unload.rs:7): fired in +common world::plugin_events::World::unload_chunk -common world::World::unload_chunk
- event `CreeperPowerEvent` (crates/pumpkin-core/src/plugin/api/events/entity/creeper_power.rs:6): fired in +common entity::mob::creeper::CreeperEntity::mob_on_lightning_strike
- event `EntitiesLoadEvent` (crates/pumpkin-core/src/plugin/api/events/world/entities_load.rs:7): fired in +common world::plugin_events::World::load_entities -common world::World::load_entities
- event `EntitiesUnloadEvent` (crates/pumpkin-core/src/plugin/api/events/world/entities_unload.rs:7): fired in +common world::plugin_events::World::unload_entities -common world::World::unload_entities
- event `EntityChangeBlockEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_change_block.rs:7): fired in +common entity::mob::silverfish::cancelled_block_change
- event `EntityDamageByBlockEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_damage_by_block.rs:11): fired in +common entity::living::LivingEntity::fire_damage_events -common entity::living::LivingEntity::damage_with_context
- event `EntityDamageByEntityEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_damage_by_entity.rs:11): fired in +common entity::living::LivingEntity::fire_damage_events -common entity::living::LivingEntity::damage_with_context
- event `EntityDamageEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_damage.rs:11): fired in +common entity::living::LivingEntity::fire_damage_events -common entity::living::LivingEntity::damage_with_context
- event `EntityPoseChangeEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_pose_change.rs:6): fired in +common entity::Entity::set_pose_if -common entity::Entity::set_pose
- event `EntityShootBowEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_shoot_bow.rs:6): fired in +common item::items::crossbow::CrossbowItem::fire_mob_crossbow_shoot_event -common entity::ai::goal::ranged_crossbow_attack::RangedCrossbowAttackGoal::shoot
- event `EntitySpawnEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_spawn.rs:9): fired in +common world::World::spawn_entity_with -common world::World::spawn_entity
- event `EntityTeleportEvent` (crates/pumpkin-core/src/plugin/api/events/entity/entity_teleport.rs:7): fired in +common entity::Entity::fire_teleport_event, +common entity::mob::shulker::ShulkerEntity::teleport_somewhere
- event `ItemSpawnEvent` (crates/pumpkin-core/src/plugin/api/events/entity/item_spawn.rs:7): fired in +common world::entities::items::World::fire_item_spawn_event -common world::World::fire_item_spawn_event
- event `LightningStrikeEvent` (crates/pumpkin-core/src/plugin/api/events/world/lightning_strike.rs:7): fired in +common world::environment::weather::World::strike_lightning -common world::World::strike_lightning
- event `LootGenerateEvent` (crates/pumpkin-core/src/plugin/api/events/world/loot_generate.rs:6): fired in +common block::entities::decorated_pot::DecoratedPotBlockEntity::unpack_loot_table_in
- event `PacketSentEvent` (crates/pumpkin-core/src/plugin/api/events/server/packet.rs:30): fired in +bedrock net::bedrock::BedrockClient::prepare_queued_packet, +java net::java::JavaClient::outgoing_transform, +java net::java::packet_sent_event -java net::java::JavaClient::translate_outgoing
- event `PiglinBarterEvent` (crates/pumpkin-core/src/plugin/api/events/entity/piglin_barter.rs:7): fired in +common entity::mob::piglin_ai::PiglinAi::stop_holding_off_hand_item -common entity::mob::piglin::PiglinEntity::stop_holding_off_hand_item
- event `PlayerBedLeaveEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_bed.rs:30): fired in +common entity::player::Player::stop_sleep_in_bed -common entity::player::Player::wake_up
- event `PlayerFishEvent` (crates/pumpkin-core/src/plugin/api/events/player/fish.rs:37): fired in +common entity::projectile::fishing_bobber::FishingBobberEntity::fire_fish_event, +common item::items::fishing_rod::FishingRodItem::cast -java net::java::play::use_item::JavaClient::should_continue_use_after_fish_event
- event `PlayerItemHeldEvent` (crates/pumpkin-core/src/plugin/api/events/player/item_held.rs:11): fired in +common entity::player::Player::change_selected_slot -common entity::player::simulated_player::SimulatedPlayer::set_selected_hotbar_slot, -java net::java::play::set_held_item::JavaClient::handle_set_held_item
- event `PlayerLevelChangeEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_level_change.rs:7): fired in +common entity::player::Player::set_experience_for -common entity::player::Player::set_experience
- event `PlayerTeleportEvent` (crates/pumpkin-core/src/plugin/api/events/player/player_teleport.rs:40): fields +cause: TeleportCause, +pitch: Option<f32>, +yaw: Option<f32>; fired in +common entity::player::Player::fire_teleport_event -common entity::player::Player::request_teleport
- event `ProjectileLaunchEvent` (crates/pumpkin-core/src/plugin/api/events/entity/projectile_launch.rs:6): fired in +common entity::mob::shulker::ShulkerAttackGoal::tick
- event `RaidFinishEvent` (crates/pumpkin-core/src/plugin/api/events/raid/raid_finish.rs:6): fired in +common world::plugin_events::World::finish_raid -common world::World::finish_raid
- event `RaidSpawnWaveEvent` (crates/pumpkin-core/src/plugin/api/events/raid/raid_spawn_wave.rs:7): fired in +common world::plugin_events::World::spawn_raid_wave -common world::World::spawn_raid_wave
- event `RaidStopEvent` (crates/pumpkin-core/src/plugin/api/events/raid/raid_stop.rs:6): fired in +common world::plugin_events::World::stop_raid -common world::World::stop_raid
- event `RaidTriggerEvent` (crates/pumpkin-core/src/plugin/api/events/raid/raid_trigger.rs:7): fired in +common world::plugin_events::World::trigger_raid -common world::World::trigger_raid
- event `SlimeSplitEvent` (crates/pumpkin-core/src/plugin/api/events/entity/slime_split.rs:6): fired in +common entity::mob::cube_mob::split_on_removal
- event `SpawnerSpawnEvent` (crates/pumpkin-core/src/plugin/api/events/entity/spawner_spawn.rs:7): fired in +common block::entities::mob_spawner::BaseSpawner::tick -common block::entities::mob_spawner::tick_spawner
- event `ThunderChangeEvent` (crates/pumpkin-core/src/plugin/api/events/world/weather_change.rs:30): fired in +common world::environment::weather::World::set_thundering -common world::World::set_thundering
- event `TimeSkipEvent` (crates/pumpkin-core/src/plugin/api/events/world/time_skip.rs:6): fired in +common world::plugin_events::World::skip_time -common world::World::skip_time
- event `WardenAngerChangeEvent` (crates/pumpkin-core/src/plugin/api/events/entity/warden_anger_change.rs:6): fired in +common entity::mob::warden::WardenEntity::increase_anger
- event `WeatherChangeEvent` (crates/pumpkin-core/src/plugin/api/events/world/weather_change.rs:8): fired in +common world::environment::weather::World::set_raining -common world::World::set_raining
- event `WorldInitEvent` (crates/pumpkin-core/src/plugin/api/events/world/world_init.rs:7): fired in +common server::Server::fire_world_init -common server::Server::create_world_with_seed


## Packets

### Added (5)

- bedrock clientbound `CCreakingHeartTrail` 0x7C (crates/pumpkin-protocol/src/bedrock/client/level_event.rs:40)
- bedrock clientbound `CCreakingPropertySchema` 0xA5 (crates/pumpkin-protocol/src/bedrock/client/set_actor_data.rs:189)
- bedrock clientbound `CSonicExplosion` 0x7C (crates/pumpkin-protocol/src/bedrock/client/level_event.rs:70)
- bedrock clientbound `CVibrationSignal` 0x7C (crates/pumpkin-protocol/src/bedrock/client/level_event.rs:94)
- bedrock serverbound `SShowCredits` 0x4B (crates/pumpkin-protocol/src/bedrock/server/show_credits.rs:15)


## Config

### Added (1)

- config `logging.banner` (crates/pumpkin-config/src/logging.rs:30)


## Commands and permissions

### Changed (3)

- `/scoreboard` (crates/pumpkin-core/src/command/commands/scoreboard.rs:1110): executors +command::commands::scoreboard::ModifyExecutor::execute, +command::commands::scoreboard::ObjectivesListExecutor::execute, +command::commands::scoreboard::ObjectivesSetDisplayExecutor::execute, +command::commands::scoreboard::PlayersDisplayExecutor::execute, +command::commands::scoreboard::PlayersListExecutor::execute
- `/trigger` (crates/pumpkin-core/src/command/commands/trigger.rs:139): executors +command::commands::trigger::TriggerExecutor::execute -command::commands::trigger::AddTriggerExecutor::execute, -command::commands::trigger::SetTriggerExecutor::execute, -command::commands::trigger::SimpleTriggerExecutor::execute
- permission `minecraft:command.selector` (crates/pumpkin-core/src/command/commands/mod.rs:308): default `Allow` → `Op(Two)`


## Registries

### Added (7)

- goal `CubeMobAttackGoal` (crates/pumpkin-core/src/entity/mob/cube_mob.rs:534)
- goal `GuardianAttackGoal` (crates/pumpkin-core/src/entity/ai/goal/guardian_attack.rs:28)
- goal `ShulkerNearestAttackGoal` (crates/pumpkin-core/src/entity/mob/shulker.rs:757)
- goal `SilverfishMergeWithStoneGoal` (crates/pumpkin-core/src/entity/mob/silverfish.rs:260)
- goal `SilverfishWakeUpFriendsGoal` (crates/pumpkin-core/src/entity/mob/silverfish.rs:175)
- goal `WitherDoNothingGoal` (crates/pumpkin-core/src/entity/boss/wither.rs:700)
- item `FilledMapItem` (crates/pumpkin-core/src/item/items/map.rs:103)

### Removed (9)

- block `ActivatorRailBlock` (crates/pumpkin-core/src/block/blocks/redstone/rails/activator_rail.rs:28)
- block `WeatheringCopperChainBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:406)
- block `WeatheringCopperDoorBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:679)
- block `WeatheringCopperSlabBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:614)
- block `WeatheringCopperStairBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:467)
- block `WeatheringCopperTrapDoorBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:545)
- goal `EmergeGoal` (crates/pumpkin-core/src/entity/mob/warden.rs:40)
- goal `GoToWantedItemGoal` (crates/pumpkin-core/src/entity/ai/goal/go_to_wanted_item.rs:15)
- goal `SlimeAttackGoal` (crates/pumpkin-core/src/entity/mob/slime.rs:381)

### Changed (71)

- block `BannerBlock` (crates/pumpkin-core/src/block/blocks/banners.rs:15): hooks -placed
- block `BarrelBlock` (crates/pumpkin-core/src/block/blocks/barrel.rs:47): hooks -placed
- block `BeehiveBlock` (crates/pumpkin-core/src/block/blocks/beehive.rs:35): hooks +collect_pick_item_components -placed
- block `BellBlock` (crates/pumpkin-core/src/block/blocks/redstone/bell.rs:96): hooks +explode -placed
- block `BlastFurnaceBlock` (crates/pumpkin-core/src/block/blocks/blast_furnace.rs:74): hooks -placed
- block `BrewingStandBlock` (crates/pumpkin-core/src/block/blocks/brewing_stand.rs:46): hooks -placed
- block `BubbleColumnBlock` (crates/pumpkin-core/src/block/blocks/bubble_column.rs:30): hooks +get_state_for_neighbor_update
- block `ButtonBlock` (crates/pumpkin-core/src/block/blocks/redstone/buttons.rs:49): hooks +explode
- block `CampfireBlock` (crates/pumpkin-core/src/block/blocks/campfire.rs:31): hooks -placed
- block `ChainBlock` (crates/pumpkin-core/src/block/blocks/chain.rs:12): hooks +random_tick; ids +pumpkin_block_from_tag("minecraft:chains")
- block `ChiseledBookshelfBlock` (crates/pumpkin-core/src/block/blocks/chiseled_bookshelf.rs:27): hooks +on_state_replaced -placed
- block `CommandBlock` (crates/pumpkin-core/src/block/blocks/command.rs:24): hooks +mirror -placed
- block `ConduitBlock` (crates/pumpkin-core/src/block/blocks/conduit.rs:14): hooks -placed
- block `CopperChestBlock` (crates/pumpkin-core/src/block/blocks/chests.rs:490): hooks +should_changed_state_keep_block_entity
- block `CopperGolemStatueBlock` (crates/pumpkin-core/src/block/blocks/weathering_copper.rs:445): hooks +should_changed_state_keep_block_entity -placed
- block `CreakingHeartBlock` (crates/pumpkin-core/src/block/blocks/creaking_heart.rs:24): hooks +get_comparator_output, +get_state_for_neighbor_update, +on_scheduled_tick, +on_state_replaced, +remove_on_explosion -broken, -on_neighbor_update, -placed
- block `DaylightDetectorBlock` (crates/pumpkin-core/src/block/blocks/redstone/daylight_detector.rs:17): hooks -placed
- block `DecoratedPotBlock` (crates/pumpkin-core/src/block/blocks/decorated_pot.rs:36): hooks -placed
- block `DispenserBlock` (crates/pumpkin-core/src/block/blocks/redstone/dispenser.rs:113): hooks -placed
- block `DoorBlock` (crates/pumpkin-core/src/block/blocks/doors.rs:160): hooks +explode, +random_tick
- block `DropperBlock` (crates/pumpkin-core/src/block/blocks/redstone/dropper.rs:57): hooks -placed
- block `EnchantingTableBlock` (crates/pumpkin-core/src/block/blocks/enchanting_table.rs:24): hooks -placed
- block `EndGatewayBlock` (crates/pumpkin-core/src/block/blocks/end_gateway.rs:7): hooks -placed
- block `EnderChestBlock` (crates/pumpkin-core/src/block/blocks/ender_chest.rs:57): hooks -placed
- block `FenceGateBlock` (crates/pumpkin-core/src/block/blocks/fence_gates.rs:86): hooks +explode
- block `FurnaceBlock` (crates/pumpkin-core/src/block/blocks/furnace.rs:74): hooks -placed
- block `HoneyBlock` (crates/pumpkin-core/src/block/blocks/honey.rs:31): hooks +can_stick_to, +is_sticky, +is_sticky_for_entities, +on_entity_collision -update_entity_movement_after_fall_on
- block `InfestedBlock` (crates/pumpkin-core/src/block/blocks/infested.rs:20): hooks -broken
- block `JigsawBlock` (crates/pumpkin-core/src/block/blocks/jigsaw.rs:13): hooks -placed
- block `JukeboxBlock` (crates/pumpkin-core/src/block/blocks/jukebox.rs:16): hooks -placed
- block `LecternBlock` (crates/pumpkin-core/src/block/blocks/lectern.rs:124): hooks -placed
- block `LeverBlock` (crates/pumpkin-core/src/block/blocks/redstone/lever.rs:37): hooks +explode
- block `PotentSulfurBlock` (crates/pumpkin-core/src/block/blocks/potent_sulfur.rs:23): hooks +on_state_placed -placed
- block `PoweredRailBlock` (crates/pumpkin-core/src/block/blocks/redstone/rails/powered_rail.rs:30): ids +pumpkin_block("minecraft:powered_rail" , "minecraft:activator_rail") -pumpkin_block("minecraft:powered_rail")
- block `SculkSensorBlock` (crates/pumpkin-core/src/block/blocks/redstone/sculk_sensor.rs:37): hooks +on_entity_step
- block `SculkShriekerBlock` (crates/pumpkin-core/src/block/blocks/sculk/sculk_shrieker.rs:37): hooks -placed
- block `ShelfBlock` (crates/pumpkin-core/src/block/blocks/shelf.rs:31): hooks +on_state_placed -placed
- block `ShelfMushroomBlock` (crates/pumpkin-core/src/block/blocks/plant/shelf_mushroom.rs:23): hooks +bounce_on -update_entity_movement_after_fall_on
- block `ShulkerBoxBlock` (crates/pumpkin-core/src/block/blocks/shulker_box.rs:53): hooks -placed
- block `SignBlock` (crates/pumpkin-core/src/block/blocks/signs.rs:53): hooks +is_pathfindable -on_state_replaced, -placed
- block `SkullBlock` (crates/pumpkin-core/src/block/blocks/skull_block.rs:12): hooks -placed
- block `SlabBlock` (crates/pumpkin-core/src/block/blocks/slabs.rs:16): hooks +random_tick
- block `SlimeBlock` (crates/pumpkin-core/src/block/blocks/slime.rs:8): hooks +can_stick_to, +is_sticky, +launches_entities_when_moved
- block `SmokerBlock` (crates/pumpkin-core/src/block/blocks/smoker.rs:73): hooks -placed
- block `SpawnerBlock` (crates/pumpkin-core/src/block/blocks/spawner.rs:12): hooks +explode -broken, -placed
- block `StairBlock` (crates/pumpkin-core/src/block/blocks/stairs.rs:21): hooks +random_tick
- block `StructureBlock` (crates/pumpkin-core/src/block/blocks/structure_block.rs:14): hooks -placed
- block `TestBlock` (crates/pumpkin-core/src/block/blocks/test_block.rs:14): hooks -placed
- block `TestInstanceBlock` (crates/pumpkin-core/src/block/blocks/test_block.rs:90): hooks -placed
- block `TrapDoorBlock` (crates/pumpkin-core/src/block/blocks/trapdoor.rs:126): hooks +explode, +random_tick
- block `TrialSpawnerBlock` (crates/pumpkin-core/src/block/blocks/trial_spawner.rs:6): hooks -placed
- block `VaultBlock` (crates/pumpkin-core/src/block/blocks/vault.rs:15): hooks -placed
- block `WitherSkeletonSkullBlock` (crates/pumpkin-core/src/block/blocks/wither_skull.rs:80): hooks -placed
- block entity `CalibratedSculkSensorBlockEntity` (crates/pumpkin-core/src/block/entities/mod.rs:659): id `minecraft:calibrated_sculk_sensor` → ``
- block entity `SculkSensorBlockEntity` (crates/pumpkin-core/src/block/entities/mod.rs:658): id `minecraft:sculk_sensor` → ``
- entity `breeze` (crates/pumpkin-core/src/entity/mob/breeze.rs:38): goals -goal:ActiveTargetGoal, -goal:LookAtEntityGoal, -goal:RandomLookAroundGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `creaking` (crates/pumpkin-core/src/entity/mob/creaking.rs:59): goals -goal:ActiveTargetGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:RandomLookAroundGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `elder_guardian` (crates/pumpkin-core/src/entity/mob/guardian.rs:113): goals +goal:GuardianAttackGoal, +goal:MoveTowardsRestrictionGoal -goal:SwimGoal; type `ElderGuardianEntity` → `GuardianEntity`
- entity `guardian` (crates/pumpkin-core/src/entity/mob/guardian.rs:113): goals +goal:GuardianAttackGoal, +goal:MoveTowardsRestrictionGoal -goal:SwimGoal
- entity `hoglin` (crates/pumpkin-core/src/entity/mob/hoglin.rs:32): goals -goal:ActiveTargetGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:RandomLookAroundGoal, -goal:RevengeGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `piglin` (crates/pumpkin-core/src/entity/mob/piglin.rs:44): goals -goal:ActiveTargetGoal, -goal:GoToWantedItemGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:OpenDoorGoal, -goal:RandomLookAroundGoal, -goal:RangedCrossbowAttackGoal, -goal:RevengeGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `piglin_brute` (crates/pumpkin-core/src/entity/mob/piglin_brute.rs:32): goals -goal:ActiveTargetGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:OpenDoorGoal, -goal:RandomLookAroundGoal, -goal:RevengeGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `shulker` (crates/pumpkin-core/src/entity/mob/shulker.rs:51): goals +goal:ShulkerNearestAttackGoal
- entity `silverfish` (crates/pumpkin-core/src/entity/mob/silverfish.rs:31): goals +goal:SilverfishMergeWithStoneGoal, +goal:SilverfishWakeUpFriendsGoal -goal:LookAtEntityGoal, -goal:RandomLookAroundGoal, -goal:WanderAroundGoal
- entity `slime` (crates/pumpkin-core/src/entity/mob/slime.rs:27): goals -goal:CubeMobFloatGoal, -goal:CubeMobKeepOnJumpingGoal, -goal:CubeMobRandomDirectionGoal, -goal:SlimeAttackGoal
- entity `warden` (crates/pumpkin-core/src/entity/mob/warden.rs:117): goals -goal:ActiveTargetGoal, -goal:EmergeGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:RandomLookAroundGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- entity `wither` (crates/pumpkin-core/src/entity/boss/wither.rs:70): goals +goal:RangedAttackGoal, +goal:WaterAvoidingRandomFlyingGoal
- entity `wolf` (crates/pumpkin-core/src/entity/passive/wolf.rs:92): goals +goal:ResetUniversalAngerGoal
- entity `zoglin` (crates/pumpkin-core/src/entity/mob/zoglin.rs:43): goals -goal:ActiveTargetGoal, -goal:LookAtEntityGoal, -goal:MeleeAttackGoal, -goal:RandomLookAroundGoal, -goal:RevengeGoal, -goal:SwimGoal, -goal:WanderAroundGoal
- goal `GhastShootFireballGoal` (crates/pumpkin-core/src/entity/mob/ghast.rs:297): hooks -should_continue
- item `BrushItem` (crates/pumpkin-core/src/item/items/brush.rs:21): hooks +on_use_tick, +use_on_block_with_hand -use_on_block


## Generated data

### Added (1)

- data table `infested_blocks` (crates/pumpkin-data/src/generated/infested_blocks.rs:0)

