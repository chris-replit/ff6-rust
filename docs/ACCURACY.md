# Accuracy ledger

The judge for "does this match Final Fantasy VI" is the real game running in an emulator, not
anyone's memory of it and not how a frame looks on its own.

## How it is measured

`tools/ref/scenes.json` is one input script (button presses plus "wait until the game is in
state X" steps). It is played from a cold boot twice:

| Step | Command | Output |
|---|---|---|
| Real game (snes9x libretro core) | `python3 tools/ref/capture_ref.py` | `goldens/raw/ref/` (git-ignored) |
| This engine | `cargo run --release -p ff6-host -- --ref-script tools/ref/scenes.json` | `target/ref-ours/` |
| Compare | `python3 tools/ref/compare.py --ledger docs/ACCURACY.md` | `target/ref-compare/` + the table below |

`tools/ref/run.sh` runs all three. Both runs are deterministic (identical output hashes run to run).

At every `capture` step both sides dump the frame and a state record (party, commands, items,
gil, camera, player position, battle command lists, sprites, palette). The reference side reads
these from the game's RAM at the addresses documented in `reference/ff6disasm/notes/*-ram.txt`
(`tools/ref/ff6_probe.py`); the engine side reports the same fields (`crates/ff6-host/src/refscript.rs`).

Results per scene:

- **MATCH**: 0 pixels differ (15-bit colour, exact) and 0 state fields differ.
- **DIFF**: anything else. The pixel count and each differing field are listed.
- **NOT REACHED**: the engine could not follow the script to that point (for example a menu step
  that does not exist in the engine), so the frame is of a different moment and is not comparable.

`target/ref-compare/<scene>.png` is real | ours | differing pixels in magenta.

Scenes marked `"kind": "moving"` in the script have animation running (snow, water, scrolling), so
they can only match once the engine's timing matches frame for frame. They are held to the same
standard; the flag only explains what kind of work a difference needs.

## Requirements

- Python 3 (standard library only) and a snes9x libretro core. Set `FF6_REF_CORE` to its path if
  it is not found automatically.
- `vanilla/ff3.sfc` (FF3 US 1.1) and `reference/ff6disasm/`, both user-supplied and git-ignored.

## Current baseline

<!-- BEGIN GENERATED BASELINE -->
31 scenes: 24 DIFF, 7 NOT REACHED.

| Scene | Result | Pixels differ | Offset (dx,dy → still differ) | State fields differ | Sprites real/ours (same place) | Palette entries differ |
|---|---|---|---|---|---|---|
| title | DIFF | 3060 (5.3%) | – | 0 | 0/0 (0) | 180 |
| prologue_caption_1 | DIFF | 49241 (85.9%) | – | 18 | 1/0 (0) | 10 |
| prologue_caption_2 | DIFF | 49448 (86.2%) | – | 18 | 6/0 (0) | 11 |
| prologue_caption_3 | DIFF | 48775 (85.1%) | – | 18 | 0/0 (0) | 10 |
| prologue_caption_4 | DIFF | 41777 (72.9%) | – | 17 | 0/0 (0) | 10 |
| cliff_dlg_0001_p1 | DIFF | 48228 (84.1%) | – | 43 | 15/24 (0) | 10 |
| cliff_dlg_0001_p2 | DIFF | 48228 (84.1%) | – | 43 | 15/24 (0) | 10 |
| cliff_dlg_0002 | DIFF | 47648 (83.1%) | – | 43 | 15/24 (1) | 10 |
| cliff_dlg_0003_p1 | DIFF | 48267 (84.2%) | – | 43 | 15/24 (0) | 10 |
| cliff_dlg_0003_p2 | DIFF | 48267 (84.2%) | – | 43 | 15/24 (0) | 10 |
| cliff_dlg_0004 | DIFF | 48206 (84.1%) | – | 43 | 15/24 (0) | 10 |
| cliff_dlg_0005 | DIFF | 48176 (84.0%) | – | 43 | 15/24 (0) | 10 |
| mode7_march_0600 | DIFF | 54151 (94.4%) | – | 35 | 127/3 (0) | 180 |
| mode7_march_2400 | DIFF | 54737 (95.5%) | – | 35 | 122/3 (0) | 180 |
| narshe_dlg_000B | DIFF | 46559 (81.2%) | – | 19 | 15/24 (0) | 11 |
| narshe_control | DIFF | 44210 (77.1%) | (0,24) → 6087/51200 | 18 | 5/8 (0) | 11 |
| menu_main | DIFF | 53468 (93.2%) | – | 16 | 49/76 (0) | 195 |
| menu_item | DIFF | 54022 (94.2%) | – | 16 | 3/1 (0) | 195 |
| menu_char_select | NOT REACHED | 53852 (93.9%) | – | 17 | 50/26 (0) | 195 |
| menu_skills | NOT REACHED | 53603 (93.5%) | – | 18 | 1/26 (0) | 195 |
| menu_equip | DIFF | 53250 (92.9%) | – | 17 | 14/26 (0) | 195 |
| menu_relic | DIFF | 52159 (91.0%) | – | 17 | 14/26 (0) | 195 |
| menu_status | DIFF | 52690 (91.9%) | – | 17 | 13/25 (2) | 195 |
| menu_config | DIFF | 52436 (91.4%) | – | 17 | 1/1 (0) | 195 |
| narshe_dlg_000D | NOT REACHED | 49194 (85.8%) | – | 25 | 9/26 (0) | 111 |
| battle_command_1 | NOT REACHED | 23600 (41.2%) | (0,1) → 14081/57088 | 31 | 24/26 (0) | 186 |
| battle_magitek_list | NOT REACHED | 30504 (53.2%) | (0,1) → 22772/57088 | 32 | 24/26 (0) | 188 |
| battle_target_select | NOT REACHED | 30551 (53.3%) | (0,1) → 22827/57088 | 31 | 24/26 (0) | 188 |
| battle_command_2 | NOT REACHED | 23860 (41.6%) | (0,1) → 14400/57088 | 31 | 24/26 (0) | 188 |
| battle_victory | DIFF | 28585 (49.8%) | (0,1) → 17456/57088 | 32 | 18/24 (0) | 187 |
| narshe_after_battle | DIFF | 42700 (74.5%) | (0,18) → 6103/52736 | 28 | 5/8 (0) | 11 |

### Script steps this engine could not follow

- step 55: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "skills", "module": "menu", "song": 57}`
- step 63: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "equip", "module": "menu", "song": 57}`
- step 70: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "relic", "module": "menu", "song": 57}`
- step 77: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "status", "module": "menu", "song": 57}`
- step 88: wanted `[["dialog_id", "==", 13], ["dialog_wait", "==", true]]`; engine was at `{"battle_actor": 2, "battle_ui": "command", "map": 19, "module": "battle", "song": 36}`
- step 93: wanted `[["battle_ui", "==", "command"]]`; engine was at `{"battle_actor": 2, "battle_ui": "target", "map": 19, "module": "battle", "song": 36}`
- step 96: wanted `[["battle_ui", "==", "magitek"]]`; engine was at `{"battle_actor": 1, "battle_ui": "command", "map": 19, "module": "battle", "song": 36}`

### State differences

| Field | Real game | This engine | Scenes |
|---|---|---|---|
| `state.party[0].exp` | `96` | `0` | prologue_caption_1 +28 more |
| `state.party[0].weapon` | `1` | `255` | prologue_caption_1 +29 more |
| `state.party[0].shield` | `90` | `255` | prologue_caption_1 +29 more |
| `state.party[0].helmet` | `105` | `255` | prologue_caption_1 +29 more |
| `state.party[0].armor` | `132` | `255` | prologue_caption_1 +29 more |
| `state.party[1].weapon` | `10` | `255` | prologue_caption_1 +29 more |
| `state.party[1].shield` | `90` | `255` | prologue_caption_1 +29 more |
| `state.party[1].helmet` | `105` | `255` | prologue_caption_1 +29 more |
| `state.party[1].armor` | `132` | `255` | prologue_caption_1 +29 more |
| `state.party[2].weapon` | `10` | `255` | prologue_caption_1 +29 more |
| `state.party[2].shield` | `90` | `255` | prologue_caption_1 +29 more |
| `state.party[2].helmet` | `105` | `255` | prologue_caption_1 +29 more |
| `state.party[2].armor` | `132` | `255` | prologue_caption_1 +29 more |
| `state.items` | `[]` | `[[232, 2]]` | prologue_caption_1 +28 more |
| `field.bg1_scroll[0]` | `176` | `168` | prologue_caption_1 |
| `field.bg1_scroll[1]` | `46` | `20` | prologue_caption_1 |
| `field.bg2_scroll[0]` | `136` | `42` | prologue_caption_1 |
| `field.bg2_scroll[1]` | `23` | `5` | prologue_caption_1 |
| `field.bg1_scroll[0]` | `496` | `488` | prologue_caption_2 +3 more |
| `field.bg1_scroll[1]` | `718` | `719` | prologue_caption_2 |
| `field.bg2_scroll[0]` | `496` | `488` | prologue_caption_2 +3 more |
| `field.bg2_scroll[1]` | `718` | `719` | prologue_caption_2 |
| `field.bg1_scroll[0]` | `0` | `-8` | prologue_caption_3 |
| `field.bg1_scroll[1]` | `304` | `297` | prologue_caption_3 |
| `field.bg2_scroll[0]` | `0` | `-8` | prologue_caption_3 |
| `field.bg2_scroll[1]` | `304` | `297` | prologue_caption_3 |
| `field.bg1_scroll[0]` | `64` | `56` | prologue_caption_4 |
| `field.bg2_scroll[0]` | `44` | `14` | prologue_caption_4 |
| `field.bg2_scroll[1]` | `28` | `0` | prologue_caption_4 |
| `state.party[0].slot` | `0` | `14` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].name` | `"?????"` | `"WEDGE"` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].level` | `3` | `1` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].hp` | `63` | `68` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].max_hp` | `63` | `68` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].mp` | `24` | `0` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].max_mp` | `24` | `0` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].commands[1]` | `3` | `255` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].commands[2]` | `2` | `255` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].vigor` | `31` | `40` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].speed` | `33` | `35` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].stamina` | `28` | `46` | cliff_dlg_0001_p1 +8 more |
| `state.party[0].mag_pwr` | `39` | `29` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].slot` | `14` | `15` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].name` | `"WEDGE"` | `"VICKS"` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].hp` | `68` | `70` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].max_hp` | `68` | `70` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].vigor` | `40` | `41` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].speed` | `35` | `36` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].stamina` | `46` | `45` | cliff_dlg_0001_p1 +8 more |
| `state.party[1].mag_pwr` | `29` | `28` | cliff_dlg_0001_p1 +8 more |
| `field.bg1_scroll[0]` | `32` | `72` | cliff_dlg_0001_p1 +6 more |
| `field.bg1_scroll[1]` | `80` | `73` | cliff_dlg_0001_p1 +6 more |
| `field.bg2_scroll[0]` | `36` | `18` | cliff_dlg_0001_p1 +6 more |
| `field.bg2_scroll[1]` | `48` | `18` | cliff_dlg_0001_p1 +6 more |
| `field.player_px[0]` | `144` | `176` | cliff_dlg_0001_p1 +5 more |
| `field.player_px[1]` | `192` | `112` | cliff_dlg_0001_p1 +5 more |
| `field.player_tile[0]` | `9` | `11` | cliff_dlg_0001_p1 +5 more |
| `field.player_tile[1]` | `12` | `7` | cliff_dlg_0001_p1 +5 more |
| `field.player_px[0]` | `160` | `176` | cliff_dlg_0004 |
| `field.player_tile[0]` | `10` | `11` | cliff_dlg_0004 |
| `field.player_px[1]` | `272` | `112` | cliff_dlg_0005 |
| `field.player_tile[1]` | `17` | `7` | cliff_dlg_0005 |
| `field.bg1_scroll[1]` | `688` | `677` | narshe_dlg_000B |
| `field.bg2_scroll[1]` | `688` | `677` | narshe_dlg_000B |
| `field.player_px[1]` | `800` | `812` | narshe_dlg_000B |
| `field.bg1_scroll[1]` | `672` | `649` | narshe_control |
| `field.bg2_scroll[1]` | `672` | `649` | narshe_control |
| `state.game_time[1]` | `2` | `3` | menu_main +5 more |
| `state.game_time[2]` | `4` | `26` | menu_main +1 more |
| `probe.menu_state` | `"main_char_select"` | `"skills"` | menu_char_select |
| `state.game_time[2]` | `8` | `37` | menu_char_select +1 more |
| `probe.menu_cursor` | `1` | `0` | menu_skills |
| `state.party[0].mp` | `24` | `20` | menu_skills +11 more |
| `state.game_time[2]` | `10` | `48` | menu_equip |
| `state.game_time[2]` | `13` | `59` | menu_relic |
| `state.game_time[1]` | `2` | `4` | menu_status +8 more |
| `state.game_time[2]` | `16` | `11` | menu_status |
| `state.game_time[2]` | `19` | `13` | menu_config |
| `probe.module` | `"field"` | `"battle"` | narshe_dlg_000D |
| `probe.song` | `57` | `36` | narshe_dlg_000D |
| `probe.dialog_id` | `13` | `-1` | narshe_dlg_000D |
| `probe.dialog_wait` | `true` | `false` | narshe_dlg_000D |
| `probe.battle_ui` | `"none"` | `"command"` | narshe_dlg_000D |
| `probe.battle_actor` | `-1` | `2` | narshe_dlg_000D |
| `probe.dialog_page` | `1` | `0` | narshe_dlg_000D |
| `state.game_time[2]` | `21` | `14` | narshe_dlg_000D +6 more |
| `state.steps` | `11` | `85` | narshe_dlg_000D +6 more |
| `probe.battle_ui` | `"command"` | `"target"` | battle_command_1 |
| `battle.slots[0].commands[0]` | `29` | `0` | battle_command_1 +4 more |
| `battle.slots[0].commands[1]` | `255` | `29` | battle_command_1 +4 more |
| `battle.slots[0].commands[2]` | `2` | `1` | battle_command_1 +4 more |
| `battle.slots[0].commands[3]` | `1` | `255` | battle_command_1 +4 more |
| `battle.slots[1].commands[0]` | `29` | `0` | battle_command_1 +4 more |
| `battle.slots[1].commands[1]` | `255` | `29` | battle_command_1 +4 more |
| `battle.slots[1].commands[2]` | `255` | `1` | battle_command_1 +4 more |
| `battle.slots[1].commands[3]` | `1` | `255` | battle_command_1 +4 more |
| `battle.slots[2].commands[0]` | `29` | `0` | battle_command_1 +4 more |
| `battle.slots[2].commands[1]` | `255` | `29` | battle_command_1 +4 more |
| `battle.slots[2].commands[2]` | `255` | `1` | battle_command_1 +4 more |
| `battle.slots[2].commands[3]` | `1` | `255` | battle_command_1 +4 more |
| `probe.battle_ui` | `"magitek"` | `"command"` | battle_magitek_list |
| `probe.battle_actor` | `2` | `1` | battle_magitek_list +1 more |
| `probe.battle_actor` | `1` | `0` | battle_command_2 |
| `battle.slots[0].hp` | `63` | `0` | battle_victory |
| `battle.slots[1].hp` | `68` | `64` | battle_victory |
| `state.party[0].hp` | `63` | `1` | narshe_after_battle |
| `state.party[0].exp` | `128` | `32` | narshe_after_battle |
| `state.party[1].hp` | `68` | `75` | narshe_after_battle |
| `state.party[1].mp` | `0` | `4` | narshe_after_battle |
| `state.party[2].hp` | `70` | `81` | narshe_after_battle |
| `state.party[2].mp` | `0` | `4` | narshe_after_battle |
| `state.items[0][1]` | `1` | `2` | narshe_after_battle |
| `field.bg1_scroll[1]` | `496` | `479` | narshe_after_battle |
| `field.bg2_scroll[1]` | `496` | `479` | narshe_after_battle |
| `field.player_px[1]` | `608` | `614` | narshe_after_battle |

### Not checked (engine does not expose these fields)

- `battle.slots[0].command_flags`
- `battle.slots[1].command_flags`
- `battle.slots[2].command_flags`
- `battle.slots[3].command_flags`
- `field`
- `state.party[0].actor`
- `state.party[0].status`
- `state.party[1].actor`
- `state.party[1].status`
- `state.party[2].actor`
- `state.party[2].status`
<!-- END GENERATED BASELINE -->

## Not covered yet

Nothing outside the scenes above has been compared against the real game. In particular: audio,
the world map, shops, saving/loading, every battle command other than MagiTek, status effects,
enemy AI, every map other than the opening ones, and all events after the first Narshe battle.
