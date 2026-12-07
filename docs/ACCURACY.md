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
34 scenes: 29 DIFF, 5 NOT REACHED.

| Scene | Result | Pixels differ | Offset (dx,dy → still differ) | State fields differ | Sprites real/ours (same place) | Palette entries differ |
|---|---|---|---|---|---|---|
| title | DIFF | 2532 (4.4%) | – | 0 | 0/0 (0) | 180 |
| prologue_caption_1 | DIFF | 2229 (3.9%) | – | 15 | 1/0 (0) | 0 |
| prologue_caption_2 | DIFF | 29248 (51.0%) | (0,-1) → 4984/57088 | 16 | 6/0 (0) | 1 |
| prologue_caption_3 | DIFF | 0 (0.0%) | – | 14 | 0/0 (0) | 0 |
| prologue_caption_4 | DIFF | 0 (0.0%) | – | 14 | 0/0 (0) | 0 |
| cliff_dlg_0001_p1 | DIFF | 725 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0001_p2 | DIFF | 725 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0002_open | DIFF | 819 (1.4%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0002_reveal | DIFF | 729 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0002 | DIFF | 729 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0003_p1 | DIFF | 741 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0003_p2 | DIFF | 741 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0004 | DIFF | 741 (1.3%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0005 | DIFF | 629 (1.1%) | – | 35 | 15/24 (3) | 0 |
| cliff_dlg_0005_close | DIFF | 845 (1.5%) | – | 35 | 15/24 (3) | 0 |
| mode7_march_0600 | DIFF | 54083 (94.3%) | – | 35 | 127/3 (0) | 180 |
| mode7_march_2400 | DIFF | 54799 (95.6%) | – | 35 | 122/3 (0) | 180 |
| narshe_dlg_000B | DIFF | 1691 (2.9%) | – | 14 | 15/24 (3) | 1 |
| narshe_control | DIFF | 1732 (3.0%) | – | 14 | 5/8 (1) | 1 |
| menu_main | DIFF | 53314 (93.0%) | – | 16 | 49/76 (0) | 195 |
| menu_item | DIFF | 53972 (94.1%) | – | 16 | 3/1 (0) | 195 |
| menu_char_select | NOT REACHED | 53944 (94.1%) | – | 17 | 50/26 (0) | 195 |
| menu_skills | NOT REACHED | 53755 (93.7%) | – | 18 | 1/26 (0) | 195 |
| menu_equip | DIFF | 53592 (93.5%) | – | 17 | 14/26 (0) | 195 |
| menu_relic | DIFF | 52544 (91.6%) | – | 17 | 14/26 (0) | 195 |
| menu_status | DIFF | 52728 (92.0%) | – | 17 | 13/25 (2) | 195 |
| menu_config | DIFF | 52431 (91.4%) | – | 17 | 1/1 (0) | 195 |
| narshe_dlg_000D | DIFF | 23946 (41.8%) | (0,-6) → 20654/55808 | 20 | 9/12 (0) | 1 |
| battle_command_1 | DIFF | 13333 (23.3%) | – | 29 | 24/26 (0) | 186 |
| battle_magitek_list | NOT REACHED | 21819 (38.0%) | – | 30 | 24/26 (0) | 186 |
| battle_target_select | NOT REACHED | 21773 (38.0%) | – | 31 | 24/26 (0) | 188 |
| battle_command_2 | NOT REACHED | 13463 (23.5%) | – | 30 | 24/26 (0) | 188 |
| battle_victory | DIFF | 16843 (29.4%) | – | 31 | 18/24 (0) | 187 |
| narshe_after_battle | DIFF | 36332 (63.4%) | (0,-6) → 4869/55808 | 25 | 5/8 (1) | 1 |

### Script steps this engine could not follow

- step 62: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "skills", "module": "menu", "song": 57}`
- step 70: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "equip", "module": "menu", "song": 57}`
- step 77: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "relic", "module": "menu", "song": 57}`
- step 84: wanted `[["module", "==", "menu"], ["menu_state", "==", "main_char_select"], ["menu_state", "stable", 30]]`; engine was at `{"map": 19, "menu_state": "status", "module": "menu", "song": 57}`
- step 103: wanted `[["battle_ui", "==", "magitek"]]`; engine was at `{"battle_actor": 2, "battle_ui": "target", "map": 19, "module": "battle", "song": 36}`
- step 106: wanted `[["battle_ui", "==", "target"]]`; engine was at `{"battle_actor": 1, "battle_ui": "command", "map": 19, "module": "battle", "song": 36}`
- step 110: wanted `[["battle_ui", "==", "command"]]`; engine was at `{"battle_actor": 1, "battle_ui": "target", "map": 19, "module": "battle", "song": 36}`

### State differences

| Field | Real game | This engine | Scenes |
|---|---|---|---|
| `state.party[0].exp` | `96` | `0` | prologue_caption_1 +31 more |
| `state.party[0].weapon` | `1` | `255` | prologue_caption_1 +32 more |
| `state.party[0].shield` | `90` | `255` | prologue_caption_1 +32 more |
| `state.party[0].helmet` | `105` | `255` | prologue_caption_1 +32 more |
| `state.party[0].armor` | `132` | `255` | prologue_caption_1 +32 more |
| `state.party[1].weapon` | `10` | `255` | prologue_caption_1 +32 more |
| `state.party[1].shield` | `90` | `255` | prologue_caption_1 +32 more |
| `state.party[1].helmet` | `105` | `255` | prologue_caption_1 +32 more |
| `state.party[1].armor` | `132` | `255` | prologue_caption_1 +32 more |
| `state.party[2].weapon` | `10` | `255` | prologue_caption_1 +32 more |
| `state.party[2].shield` | `90` | `255` | prologue_caption_1 +32 more |
| `state.party[2].helmet` | `105` | `255` | prologue_caption_1 +32 more |
| `state.party[2].armor` | `132` | `255` | prologue_caption_1 +32 more |
| `state.items` | `[]` | `[[232, 2]]` | prologue_caption_1 +31 more |
| `field.bg1_scroll[1]` | `46` | `47` | prologue_caption_1 |
| `field.bg1_scroll[1]` | `718` | `719` | prologue_caption_2 |
| `field.bg2_scroll[1]` | `718` | `719` | prologue_caption_2 |
| `state.party[0].slot` | `0` | `14` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].name` | `"?????"` | `"WEDGE"` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].level` | `3` | `1` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].hp` | `63` | `68` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].max_hp` | `63` | `68` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].mp` | `24` | `0` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].max_mp` | `24` | `0` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].commands[1]` | `3` | `255` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].commands[2]` | `2` | `255` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].vigor` | `31` | `40` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].speed` | `33` | `35` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].stamina` | `28` | `46` | cliff_dlg_0001_p1 +11 more |
| `state.party[0].mag_pwr` | `39` | `29` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].slot` | `14` | `15` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].name` | `"WEDGE"` | `"VICKS"` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].hp` | `68` | `70` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].max_hp` | `68` | `70` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].vigor` | `40` | `41` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].speed` | `35` | `36` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].stamina` | `46` | `45` | cliff_dlg_0001_p1 +11 more |
| `state.party[1].mag_pwr` | `29` | `28` | cliff_dlg_0001_p1 +11 more |
| `state.game_time[1]` | `2` | `3` | menu_main +4 more |
| `state.game_time[2]` | `4` | `32` | menu_main |
| `state.game_time[2]` | `4` | `33` | menu_item |
| `probe.menu_state` | `"main_char_select"` | `"skills"` | menu_char_select |
| `state.game_time[2]` | `8` | `43` | menu_char_select +1 more |
| `probe.menu_cursor` | `1` | `0` | menu_skills |
| `state.party[0].mp` | `24` | `20` | menu_skills +11 more |
| `state.game_time[2]` | `10` | `55` | menu_equip |
| `state.game_time[1]` | `2` | `4` | menu_relic +9 more |
| `state.game_time[2]` | `13` | `6` | menu_relic |
| `state.game_time[2]` | `16` | `18` | menu_status |
| `state.game_time[2]` | `19` | `20` | menu_config |
| `state.steps` | `11` | `85` | narshe_dlg_000D +6 more |
| `field.bg1_scroll[1]` | `496` | `502` | narshe_dlg_000D +1 more |
| `field.bg2_scroll[1]` | `496` | `502` | narshe_dlg_000D +1 more |
| `field.player_px[1]` | `608` | `614` | narshe_dlg_000D +1 more |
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
| `probe.battle_ui` | `"magitek"` | `"target"` | battle_magitek_list |
| `probe.battle_ui` | `"target"` | `"command"` | battle_target_select |
| `probe.battle_actor` | `2` | `1` | battle_target_select |
| `probe.battle_ui` | `"command"` | `"target"` | battle_command_2 |
| `battle.slots[0].hp` | `63` | `0` | battle_victory |
| `battle.slots[1].hp` | `68` | `64` | battle_victory |
| `state.party[0].hp` | `63` | `1` | narshe_after_battle |
| `state.party[0].exp` | `128` | `32` | narshe_after_battle |
| `state.party[1].hp` | `68` | `75` | narshe_after_battle |
| `state.party[1].mp` | `0` | `4` | narshe_after_battle |
| `state.party[2].hp` | `70` | `81` | narshe_after_battle |
| `state.party[2].mp` | `0` | `4` | narshe_after_battle |
| `state.items[0][1]` | `1` | `2` | narshe_after_battle |

### Not checked (engine does not expose these fields)

- `battle.slots[0].command_flags`
- `battle.slots[1].command_flags`
- `battle.slots[2].command_flags`
- `battle.slots[3].command_flags`
- `state.party[0].actor`
- `state.party[0].status`
- `state.party[1].actor`
- `state.party[1].status`
- `state.party[2].actor`
- `state.party[2].status`
<!-- END GENERATED BASELINE -->

## Notes on the current baseline

### Field camera (ported; no scene is MATCH yet)

Ported from the disassembly: the scroll position `$5C/$60` and its registers (`UpdateScrollHDMA`,
field/hdma.asm), map-load centring (`CalcScrollRange`, field/scroll.asm; `InitScrollPos`,
field/map.asm), scrolling with the party object (`UpdateScrollRate`, field/obj.asm), BG2 parallax
(`CalcParallaxRate`), object screen positions (`DrawObjNoVehicle` / `DrawMagitek`), object speeds
(`ObjMoveMult`, read from the ROM), and the scanline numbering of the PPU (output row `y` shows
BG row `VOFS + y + 1`).

What the harness shows for the field scenes (the last column is read off the difference images
in `target/ref-compare/`; none of it has been traced to a routine yet):

| Scenes | `field.*` state | Pixels still differing | What the remaining pixels are |
|---|---|---|---|
| narshe_control | identical | 1,732 | animated map tiles (wheel, steam) and sprite animation frames |
| cliff_dlg_0001 … 0005 (10 scenes) | identical | 629 to 845 | sprite frames, and columns 244–247 of the map layer; none inside the dialogue window |
| narshe_dlg_000B | identical | 1,691 | animated map tiles and sprite frames; none inside the dialogue window |
| prologue_caption_3, prologue_caption_4 | identical | 0 | – (the scenes are still DIFF: 14 `state.*` fields of the party record differ) |
| prologue_caption_1 | BG1 vertical scroll 46 vs 47 | 2,229 | the map, one pixel off; see "Event timing" |
| prologue_caption_2 | vertical scroll 718 vs 719 | 29,248 | the map, one pixel off; see "Event timing" |
| narshe_dlg_000D, narshe_after_battle | scroll and player y differ by 6 | 23,946 and 36,332 | see below |

Known causes of the state that still differs:

- **narshe_dlg_000D, narshe_after_battle.** The party is 6 pixels into a tile when the event
  starts; the real party moves one whole tile per step. Player movement is still free-pixel here.

Not ported yet in this area (none of it is exercised by a scene that could verify it):

- Screen shake (event command `$7F` flags) does nothing; it used to move the scroll position.
- Object `$31` (party slot 0) in object scripts is not resolved to the current party object.
- Event command `$47` (`GetTopChar`) is not ported; `$79` loads a map at a fixed tile.
- The Magitek walking frame during free movement still uses the old formula.
- The map's own BG3 layer (its tilemap is filled with a blank tile) and BG3 scrolling outside the
  dialogue window.

### Dialogue (ported; no scene is MATCH yet)

`crates/ff6-sim/src/dialog.rs` is the game's dialogue code ported routine by routine from
`field/text.asm`, `field/window.asm` and `field/hdma.asm`, using the game's own variables and
work buffers; every table is read from the ROM. Event commands `$48`, `$49`, `$4A`, `$4B` and
`$B6` (field/event.asm) drive it, and treasure chests run the real treasure events. The invented
dialogue window, its line breaking, its reveal rate and the invented event command were deleted.

The renderer gained what the window needs: per-scanline tilemap address, layer enables, colour
math and mosaic, and colour math on 5-bit channels. Master brightness now rounds to nearest; that
was measured, not read from a source: in `prologue_caption_3` and `prologue_caption_4`
(brightness 5) every channel value `c` of this renderer's full-brightness frame is
`(c * 5 + 7) / 15` in the capture, with no exceptions.

What the harness shows in the 16 scenes with dialogue on screen (4 captions, 10 on the cliff,
`narshe_dlg_000B`, `narshe_dlg_000D`):

- `probe.dialog_*` and all 15 `field.dialog` fields (window state, open step, text position, text
  pointer, pause and key-wait counters, choice) are identical in all 16.
- Pixels in the 72 rows of the window: 0 differ in 13 scenes. `cliff_dlg_0002_open` (90) and
  `cliff_dlg_0005_close` (216) differ only in columns 244–247 of the strips where the map still
  shows, which is the map-layer difference listed under "Field camera". `prologue_caption_2`
  (8,820) is a text-only window with the map one pixel off behind the text.
- Palette entries differing went from 10–11 to 0–1.

Not ported, or ported without a scene that can verify it:

- **Multiple choice** (`UpdateDlgText` choice path, `$B6`): ported, unverified. No scene reaches a
  choice.
- **Bottom window with a moving map, and window 2**: `narshe_dlg_000D` is the only bottom-window
  scene.
- The map title window (`ShowMapTitle`), `InitDlgVWF`, and the ending's fade bars.
- `UpdateWindowHDMATbl` / `UpdateScrollHDMA` running every frame from the HDMA tables: strips that
  show the map are still drawn by the field renderer, not from the tables.
- The colour window is not modelled. The field sets it to columns 8–247 (field/reset.asm:836-870)
  and the renderer blanks outside those columns instead.
- BG3 graphics (`TfrBG3Gfx`) and the map's colour math (`MapColorMath`) beyond the dialogue strips.
- The monster-in-a-box treasure event still starts the battle directly.

### Event timing (diagnosed, not ported)

The fade level in the four caption scenes is one step away from the real `$4C`, and the scroll in
captions 1 and 2 is one pixel away:

| Scene | real `$4C` | ours | real BG1 v-scroll | ours |
|---|---|---|---|---|
| prologue_caption_1 | `$CC` | `$CE` | 46 | 47 |
| prologue_caption_2 | `$98` | `$96` | 718 | 719 |
| prologue_caption_3 | `$54` | `$52` | 304 | 304 |
| prologue_caption_4 | `$5E` | `$5C` | 0 | 0 |

Two causes found in the disassembly:

- **Pauses are one frame too long.** `EventCmd_91..95`, `$B4`, `$B5` (field/event.asm:3821-3897)
  store the count in `$e3` and jump to `ContinueEvent` (event.asm:68-73), which decrements it in
  the same frame. This engine starts counting on the next frame. With that changed (tried, then
  reverted), captions 2, 3 and 4 have the real `$4C` and caption 2 has no `field.*` difference
  left (2,233 pixels), but caption 1 moves to `$D2` and caption 3 to scroll 303 (23,641 pixels),
  because of the next two points.
- **`sort_obj` does not wait.** `EventCmd_45` (event.asm:474-480) sets `$0798`, and `ExecEvent`
  returns until the sort that runs when `$47 & 3 == 0` clears it (event.asm:60-66, 75-76). Caption
  1 has a `sort_obj` between its `dlg` and its pauses (event_main.asm:100398-100406); this engine
  continues immediately.
- **Caption 3's camera** reaches scroll 303 one frame early once pauses are right; not traced.

These belong to the event interpreter and are left for a step of their own.

## Not covered yet

Nothing outside the scenes above has been compared against the real game. In particular: audio,
the world map, shops, saving/loading, every battle command other than MagiTek, status effects,
enemy AI, every map other than the opening ones, and all events after the first Narshe battle.
