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
| prologue_caption_1 | DIFF | 1746 (3.0%) | – | 14 | 1/0 (0) | 0 |
| prologue_caption_2 | DIFF | 1659 (2.9%) | – | 14 | 6/18 (2) | 1 |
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
| narshe_dlg_000B | DIFF | 1466 (2.6%) | – | 14 | 15/24 (3) | 1 |
| narshe_control | DIFF | 1269 (2.2%) | – | 14 | 5/8 (1) | 1 |
| menu_main | DIFF | 53314 (93.0%) | – | 16 | 49/76 (0) | 195 |
| menu_item | DIFF | 53972 (94.1%) | – | 16 | 3/1 (0) | 195 |
| menu_char_select | NOT REACHED | 53944 (94.1%) | – | 17 | 50/26 (0) | 195 |
| menu_skills | NOT REACHED | 53755 (93.7%) | – | 18 | 1/26 (0) | 195 |
| menu_equip | DIFF | 53592 (93.5%) | – | 17 | 14/26 (0) | 195 |
| menu_relic | DIFF | 52544 (91.6%) | – | 17 | 14/26 (0) | 195 |
| menu_status | DIFF | 52728 (92.0%) | – | 17 | 13/25 (2) | 195 |
| menu_config | DIFF | 52431 (91.4%) | – | 17 | 1/1 (0) | 195 |
| narshe_dlg_000D | DIFF | 23954 (41.8%) | (0,-6) → 20763/55808 | 24 | 9/12 (0) | 1 |
| battle_command_1 | DIFF | 13333 (23.3%) | – | 29 | 24/26 (0) | 186 |
| battle_magitek_list | NOT REACHED | 21819 (38.0%) | – | 30 | 24/26 (0) | 186 |
| battle_target_select | NOT REACHED | 21773 (38.0%) | – | 31 | 24/26 (0) | 188 |
| battle_command_2 | NOT REACHED | 13463 (23.5%) | – | 30 | 24/26 (0) | 188 |
| battle_victory | DIFF | 16843 (29.4%) | – | 31 | 18/24 (0) | 187 |
| narshe_after_battle | DIFF | 36332 (63.4%) | (0,-6) → 4869/55808 | 29 | 5/8 (1) | 1 |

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
| `state.game_time[2]` | `4` | `33` | menu_main |
| `state.game_time[2]` | `4` | `34` | menu_item |
| `probe.menu_state` | `"main_char_select"` | `"skills"` | menu_char_select |
| `state.game_time[2]` | `8` | `44` | menu_char_select +1 more |
| `probe.menu_cursor` | `1` | `0` | menu_skills |
| `state.party[0].mp` | `24` | `20` | menu_skills +11 more |
| `state.game_time[2]` | `10` | `55` | menu_equip |
| `state.game_time[1]` | `2` | `4` | menu_relic +9 more |
| `state.game_time[2]` | `13` | `7` | menu_relic |
| `state.game_time[2]` | `16` | `18` | menu_status |
| `state.game_time[2]` | `19` | `21` | menu_config |
| `state.steps` | `11` | `85` | narshe_dlg_000D +6 more |
| `field.bg1_scroll[1]` | `496` | `502` | narshe_dlg_000D +1 more |
| `field.bg2_scroll[1]` | `496` | `502` | narshe_dlg_000D +1 more |
| `field.player_px[1]` | `608` | `614` | narshe_dlg_000D +1 more |
| `field.event.counter` | `86` | `2` | narshe_dlg_000D |
| `field.objects[0].y` | `608` | `784` | narshe_dlg_000D +1 more |
| `field.objects[1].y` | `784` | `800` | narshe_dlg_000D +1 more |
| `field.objects[2].y` | `784` | `800` | narshe_dlg_000D +1 more |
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
| `field.event.counter` | `53` | `93` | narshe_after_battle |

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

## ROM-execution machine (`ff6-snes`)

`crates/ff6-snes` runs the ROM's own machine code (65816 interpreter, PPU, DMA/HDMA, timers,
and the `ff6-apu` audio processor) behind the same libretro interface as the reference core.
It is not yet the engine the baseline above measures; the table above is still the old engine,
and the desktop and web hosts still run the old engine.

Harness result for all of `tools/ref/scenes.json`, run with
`capture_ref.py --core target/release/libff6_snes.so --out target/ref-ours-snes-full` and
`compare.py --ours target/ref-ours-snes-full`:

**34 scenes: 34 MATCH** (0 pixels and 0 state fields differ in every scene; steps not
followed: 0). Every scene is captured on the same frame number as the reference (title 1950 …
narshe_after_battle 19872), and the WRAM dump, VRAM dump and palette of every scene are
byte-identical to the capture.

Checked against the reference emulator (snes9x 1.63) outside the harness, with no input:
the main CPU's trace (address, line, cycle, A, X, Y of every instruction) is identical for
frames 1–8000, the audio CPU's trace for frames 300–5050, work RAM is identical after every
one of the first 8000 frames, and the raw 16-bit picture is identical on every one of them.

What this does and does not show. The reference is itself an emulator, and this machine was
matched to it, including where it differs from hardware: brightness is applied before colour
math, half blends treat the copied low green bit as a sixth bit, and addition stops at the
brightest displayable level when the screen has not been at full brightness that frame
(snes9x `gfx.h` `COLOR_ADD`, `COLOR_ADD_BRIGHTNESS`, `COLOR_SUB`; `tile.cpp`
`S9xSelectTileRenderers`). Sound output is not compared by the harness. Nothing after
`narshe_after_battle` has been compared.

Code that follows snes9x closely (snes9x's licence is non-commercial; kept at the repository
owner's direction): the audio chip's power-on register table (`sdsp.rs`, copied), the audio
CPU cycle table (`smp_timing.rs`, generated by `tools/ref/gen_smp_timing.py`), interrupt
scheduling and HDMA stepping (`system.rs`), and the colour-math functions (`ppu.rs`).

Known gaps in the machine: WAI/STP idle timing is not modelled like the reference (the game
uses neither), interlace is not modelled, save states are not implemented, background modes
other than 0, 1, 3 and 7 are not drawn (a warning is printed if the game selects one).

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
| prologue_caption_3, prologue_caption_4 | identical | 0 | – (the scenes are still DIFF: 14 `state.*` fields of the party record differ: equipment, experience, status, actor, inventory) |
| prologue_caption_1 | identical | 1,746 | all in the lower left corner (rows 128–223, columns 0–63), where the capture shows snow and this engine shows different map tiles; not traced |
| prologue_caption_2 | identical | 1,659 | the steam (rows 128–159, columns 160–255: 1,227), and three patches at the NPCs' positions (rows 48–79 and 160–191) |
| cliff_dlg_0001 … 0005 (10 scenes) | identical | 629 to 845 | sprite frames, and columns 244–247 of the map layer; none inside the dialogue window |
| narshe_dlg_000B | identical | 1,466 | animated map tiles and sprite frames; none inside the dialogue window |
| narshe_control | identical | 1,269 | animated map tiles (wheel, steam) and sprite animation frames |
| narshe_dlg_000D, narshe_after_battle | scroll and player y differ by 6; the party objects are 16 and 176 pixels away | 23,954 and 36,332 | see below |

"Identical" covers the scroll, the player position, the dialogue fields, the event interpreter
fields (`field.event`), the fade (`field.fade`) and the active object list with each object's
position and script flag (`field.objects`). Palette entry 93 differs in caption 2 and the Narshe
scenes (a palette animation that is not ported).

Known causes of the state that still differs:

- **narshe_dlg_000D, narshe_after_battle.** The party is 6 pixels into a tile when the event
  starts; the real party moves one whole tile per step. Player movement is still free-pixel here
  and does not move the party object, so the objects that follow it are in the wrong place too.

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

### Event timing (ported; no scene is MATCH yet)

The frame-by-frame order of the field loop is now the game's (field/reset.asm:60-135):
`ExecEvent`, then either the pending map load (when no fade is running) or the object updates
`UpdateObjActions` and `MoveObjs`. Ported in `crates/ff6-sim/src/event_vm.rs` and the map-load
handler in `engine.rs`:

- `ExecEvent` (field/event.asm:60-185): the frame counter `$47` and the object sort every fourth
  frame, the `sort_obj` wait `$0798`, pauses that count in the frame they start (`$E3`), the wait
  for a fade (`$E1` bit 6) and for an object (`$E2`), and the game's own event stack (`$E8`,
  `$0594`), so subroutine calls and repeats nest as in the game.
- Fades (`UpdateBrightness`, field/screen.asm), the object scripts (`ExecObjScript`, `ObjCmdTbl`,
  field/obj.asm:4400-5098), `UpdateObjActions` (obj.asm:4239, six objects per frame from the
  sorted list), `MoveObjs` (obj.asm:858-960) and the object sort `_c0714a` (obj.asm:3932).
- Map load: `InitNPCs` (obj.asm:241-407) from the map's NPC data and the live event bits, with
  the NPC event bits set up by `$C0/E0A0` on a new game; `InitPlayerPos`, `InitPlayerObj`;
  `PushPartyMap` / `PopPartyPos` (obj.asm:3338-3418); and the map's startup event
  (field/init.asm:421-516, pointer table `MapInitEvent` at `$D1/FA00`), run inside the load
  until event bit `$1CF` clears.
- A new game loads the starting map from `$C0/0004-0007`, so the camera object starts where the
  game puts it.
- `decode_map_npcs` read the NPC speed as the facing direction; fixed (facing is byte 8 & 3,
  speed is byte 5 >> 6).

What the harness and the frame traces show:

| Scene | pixels before | pixels now | `field.*` fields differing before | now |
|---|---|---|---|---|
| prologue_caption_1 | 2,229 | 1,746 | 1 (scroll 47 vs 46) | 0 |
| prologue_caption_2 | 29,248 | 1,659 | 2 (scroll 719 vs 718) | 0 |
| prologue_caption_3 | 0 | 0 | 0 | 0 |
| prologue_caption_4 | 0 | 0 | 0 | 0 |
| narshe_dlg_000B | 1,691 | 1,466 | 0 | 0 |
| narshe_control | 1,732 | 1,269 | 0 | 0 |
| narshe_dlg_000D | 23,946 | 23,954 | 4 | 8 (4 of them object positions, a field added in this step) |

The "before" columns compare fewer fields: `field.event`, `field.fade` and `field.objects` were
added to the probe on both sides in this step, and all three are identical in the four captions,
the ten cliff scenes, `narshe_dlg_000B` and `narshe_control`.

A per-frame trace of both sides (event pc, pause counter, fade, object list) from power on to the
last scene, cut into segments at each change of event pc: 103 segments have the same length on
both sides and 40 do not. The 40 are:

- **Lag frames.** The real game takes more than one frame for some commands (loading a song,
  `$F0`; loading a map), and the pause that follows is shorter by that much in real frames. This
  engine has no lag frames, so the same number of interpreter ticks takes fewer frames.
- **Start-up**: the frames before the first event command.
- **The player's walk in Narshe** (206 ticks in the capture, 114 here) and everything after the
  battle, where the map is reloaded outside the interpreter.

One value comes from the reference emulator, not from the ROM: `$1FD3-$1FF2` (the saved tile of
each character object) is never written by `InitNewGame`, and `ClearRAM` stops at `$11FF`
(field/reset.asm:759-770), so on a new game `PopPartyPos` reads power-on memory. The emulator
core fills work RAM with `$55` (the unused ranges `$1440-$147F` and `$7E/E33F-$7E/E7BE` of
`goldens/raw/ref/battle_command_1.wram.bin` hold nothing else), which puts the characters that
have not been placed yet at (1360, 1360). This engine uses the same `$55` (`POWER_ON_WRAM`).

Not ported, or ported without a scene that verifies it:

- Lag frames (above).
- `GetTopChar` / `PopCharFlags` (the party order behind event command `$47` and `$3F`).
- In `InitNPCs`: the BG2 scroll flag, special graphics, sprite and layer priority, animation
  flags and the object map. NPC random movement (`NPCMoveRand`); the ROM's maps use movement
  types 0 and 3 only.
- The object collision test in `ExecObjScript` (obj.asm:4430-4449) and the object map.
- `Rand`: branches `$FA`/`$FB` in object scripts use this engine's own generator.
- Object command `$F9` (start an event) is ported from the listing but no scene runs one.
- The game load menu (`$AB`): the command clears its event bit and goes on.
- Map loads that do not go through the interpreter (doors and exits, the reload after a battle)
  skip the object setup and the startup event. `PopPartyPos` also runs when the same map is
  reloaded; the game skips it then (`$58`, init.asm:316-317).
- The startup event's save of the party object's movement type (`$087D`), and a startup event
  that changes the brightness.
- `PopPartyMap`, and the two flag bits `PopPartyPos` sets (`$0880`, `$0881` bit 5).
- The scroll wait (`$E1` bit 5), entrance fades, and the pose commands `$CC-$CF`.
- Drawing: objects are still not drawn by a port of `DrawObjSprites`, and the animated map tiles
  and the palette animation are not ported. The remaining pixels of caption 2 and the Narshe
  scenes are at the sprites and the steam; caption 1's are not traced.

## Not covered yet

Nothing outside the scenes above has been compared against the real game. In particular: audio,
the world map, shops, saving/loading, every battle command other than MagiTek, status effects,
enemy AI, every map other than the opening ones, and all events after the first Narshe battle.
