# Pumpkin code graphs

Written by `pumpkin-call update`. Do not edit by hand.

An index of the source of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), licensed GPL-3.0-only like the source it quotes.

`graphs/` holds one graph per commit below, and `calls/` the function calls of the compiled server. `index.json` has the SHA-256 of the JSON inside each file.

| version | commit | date |
| --- | --- | --- |
| master | `6ce0920044e3555649ce978f7a54c128ada437ab` | 2027-01-02 |
| 0.3.1+26.4.1-26.70 | `07c5eb107981e8d8128d55bffa96ed9d1b480b6d` | 2026-12-25 |
| 0.3.0+26.4-26.70 | `6f6321a824462476d958f854b29c11bf005e6993` | 2026-12-12 |
| 0.2.2+26.3-26.60 | `eda69440e6369c5f8a05c3f69fc809c40dab93a6` | 2026-11-08 |
| 0.2.1+26.3-26.51 | `224f9f8144ca53a8d0800acb87607d714196e2a6` | 2026-10-24 |
| 0.2.0+26.3-26.51 | `204a94ed895f041a845630d5a23c094705a0704e` | 2026-09-20 |
| 0.1.0-dev+26.2-26.45 | `8d0d0d311778cb0aecb5fc957d571a38f286fda0` | 2026-09-04 |

## Reports

- [What the next release brings](diffs/next-release.md)
- [0.3.0+26.4-26.70 to 0.3.1+26.4.1-26.70](diffs/0.3.0+26.4-26.70..0.3.1+26.4.1-26.70.md)
- [0.2.2+26.3-26.60 to 0.3.0+26.4-26.70](diffs/0.2.2+26.3-26.60..0.3.0+26.4-26.70.md)
- [0.2.1+26.3-26.51 to 0.2.2+26.3-26.60](diffs/0.2.1+26.3-26.51..0.2.2+26.3-26.60.md)
- [0.2.0+26.3-26.51 to 0.2.1+26.3-26.51](diffs/0.2.0+26.3-26.51..0.2.1+26.3-26.51.md)
- [0.1.0-dev+26.2-26.45 to 0.2.0+26.3-26.51](diffs/0.1.0-dev+26.2-26.45..0.2.0+26.3-26.51.md)

## Latest commits on master with a report

- 2027-01-02 [refactor(world): move block, portal and save code out of mod.rs (#5529)](diffs/master/2027-01-02-6ce092004-pr5529.md)
- 2027-01-02 [refactor(world): move player code out of mod.rs (move-only, part 4) (#5385)](diffs/master/2027-01-02-6368ac19c-pr5385.md)
- 2027-01-02 [perf: fix high-player-count networking, tracking, POI, and scheduler bottlenecks (#5521)](diffs/master/2027-01-02-68fd1f24a-pr5521.md)
- 2026-12-30 [perf(world): scale entity indexing, island planning, tracking and spawning for high player counts (#5509)](diffs/master/2026-12-30-2f62fae8a-pr5509.md)
- 2026-12-30 [feat(server): allow regions to tick independently (#5144)](diffs/master/2026-12-30-b2e8a2134-pr5144.md)
- 2026-12-30 [feat(player): process player input and ticks within regions (#5140)](diffs/master/2026-12-30-e6d4e152d-pr5140.md)
- 2026-12-30 [perf(entity): reduce repeated work in mob goals and damage checks (#5139)](diffs/master/2026-12-30-53dcc324d-pr5139.md)
- 2026-12-29 [fix(world): preserve entity data across chunk saves and unloads (#5114)](diffs/master/2026-12-29-d3bad7972-pr5114.md)
- 2026-12-29 [feat(world): route world operations through their owning regions (#5112)](diffs/master/2026-12-29-66a67f3e7-pr5112.md)
- 2026-12-29 [fix(portal): match vanilla nether portal creation and linking (#5407)](diffs/master/2026-12-29-423b0305f-pr5407.md)
- 2026-12-28 [feat(data): resolve data pack tags like vanilla and use them everywhere (#5005)](diffs/master/2026-12-28-cfe644483-pr5005.md)
- 2026-12-28 [fix(block): match vanilla sculk spread, vibration handling and shrieker activation (#5444)](diffs/master/2026-12-28-3b66305cb-pr5444.md)
- 2026-12-26 [fix(block): match vanilla vault activation, key use and reward ejection (#5414)](diffs/master/2026-12-26-7a8734e1b-pr5414.md)
- 2026-12-26 [fix(codegen): repair the full run and drop the duplicate status effects (#5408)](diffs/master/2026-12-26-42d29bf37-pr5408.md)
- 2026-12-25 [feat(plugin): generate the v0.2 plugin API with the API compiler (#5138)](diffs/master/2026-12-25-e4ed72ac2-pr5138.md)
- 2026-12-25 [fix(plugins): Undo WIT breakage from Java 26.4.1 (#5294)](diffs/master/2026-12-25-42a854d0f-pr5294.md)
- 2026-12-25 [fix(block): match vanilla decorated pot interactions and drops (#5384)](diffs/master/2026-12-25-c15888cd3-pr5384.md)
- 2026-12-25 [fix(block): restore potent sulfur geysers and natural pool generation (#5387)](diffs/master/2026-12-25-7885fe15f-pr5387.md)
- 2026-12-24 [feat(scoreboard): Java scoreboard parity (#4962)](diffs/master/2026-12-24-afed23d04-pr4962.md)
- 2026-12-24 [refactor(world): move more World methods out of mod.rs and split explosion.rs (move-only, part 3) (#5365)](diffs/master/2026-12-24-33496e980-pr5365.md)
- 2026-12-24 [fix(block): match vanilla chiseled bookshelf interactions and storage (#5363)](diffs/master/2026-12-24-a8c53eb2b-pr5363.md)
- 2026-12-24 [refactor(world): move cold World methods out of mod.rs (move-only, part 2) (#5342)](diffs/master/2026-12-24-df87ae55a-pr5342.md)
- 2026-12-24 [fix(block): match vanilla shelf interactions and powered connections (#5356)](diffs/master/2026-12-24-00a490d21-pr5356.md)
- 2026-12-23 [fix(block): match vanilla brushing for suspicious sand and gravel (#5347)](diffs/master/2026-12-23-37c8488d3-pr5347.md)
- 2026-12-23 [feat(console): Add ASCII art that was wanted in a poll (#5349)](diffs/master/2026-12-23-dfee23ca5-pr5349.md)
