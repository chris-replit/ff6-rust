# Final Fantasy VI — 1:1 Rust Engine & Total-Conversion Modding Platform

Final Fantasy VI in Rust, for macOS, Windows, Linux, and WebAssembly, built from your own ROM.

The game you play is the ROM's own code running on a Super NES machine written in Rust
(`ff6-snes`). In the scenes the reference harness covers, its picture and game state are identical
to the reference emulator's; its sound is not (see [docs/ACCURACY.md](docs/ACCURACY.md)). Parts of
that machine follow the snes9x source closely; ACCURACY.md lists which. The plan is to replace the
game's routines with native Rust one at a time, with the harness checking each replacement.

An earlier engine that reimplements the game directly (`ff6-sim`, `ff6-ppu`, with the modding
runtime `ff6-mod`) is still in the repository behind `--legacy-engine`. It does not match the real
game (29 of 34 scenes differ, 5 are not reached).

## Workspace Architecture

| Crate | Responsibility |
|-------|---------------|
| `ff6-rom` | Zero-copy SMC header strip, CRC32 (`0xC0FA0464` FF3 US 1.1), HiROM addressing, LZSS, 1–4bpp planar tiles, BGR555, monster stencils, DTE text, `small_font.en.2bpp`, 40×40 portraits, `vehicle.4bpp`, and all Attack/Monster/Battle/Anim/AI/Map/Parallax/Shop/SRAM (`sram.asm` `$1600–$1FFF`) decoders. |
| `ff6-snes` | The machine that runs the ROM: 65816 CPU, PPU, DMA/HDMA, timers, joypad, battery memory, with `ff6-apu` as its audio processor. Also builds as a libretro core (`libff6_snes.so`) so the reference harness drives it exactly like the reference emulator. |
| `ff6-apu` | SPC700 CPU, S-DSP with all 7 hardware accuracy fixes (BRR clamp-then-wrap15, 30720 global counter, signed-15 LFSR noise, Gaussian wrap-3 + even mask, non-looping 3-group drain, level-sensitive KOF + FLG soft reset, ADSR decay-to-sustain), `$C5/0010` 6-block ROM upload, FF6 AKAO driver, mod audio hooks, and lock-free SPSC audio ring buffer. |
| `ff6-ppu` | Earlier engine. 256×224 scanline S-PPU renderer (VRAM, CGRAM, OAM, BG1–BG4, per-tile priority, `map_parallax.bin`, HDMA, Color Math, Hardware Mosaic `$2106`, and Mode 7 affine + perspective HDMA). |
| `ff6-sim` | Earlier engine. Bank `$C0` Event VM (`$CA/0003` cold New Game entry, no `skipIntro`), Field & Multi-layer Dungeons (independent per-axis wrapping, BG3 captions over fades, Mode 7 Magitek March & World Map + Airships), Bank `$C2` Battle engine (`MonsterProp.init_status`, `MonsterAI`, `BattleEventVm`, ROM `AttackAnimProp` VM), full Menu suite, Shops, native `.srm` save/load, and F1/F2 `EngineSnapshot` with `mod_data`. |
| `ff6-mod` | Earlier engine only. Serde-validated namespaced TOML/JSON registries (`namespace:id`), sandboxed `mlua` Luau scripting with F5 hot-reload, persisted `mod_data`, swappable `CombatRuleset` traits, FF6-styled BG3 UI primitives, and the `mods/dnd5e-overhaul` D&D 5e class/stat/d20/spell-slot vertical slice alongside `ff6:vanilla`. |
| `ff6-host` | Desktop host (`winit`, `wgpu`, `cpal`, `gilrs`): window, keyboard and gamepad, sound, battery saves, save states. Runs `ff6-snes`; `--legacy-engine` runs the earlier engine with its `egui` dev overlay, mods and scenarios. |
| `ff6-web` | `wasm-bindgen` WebAssembly wrapper around `ff6-snes`: `tick(buttons)`, `framebuffer_rgba()`, `render_audio_f32(frames)`, `sram()` / `load_sram(bytes)`. No web page is included. |

## Running

Supply your own legally obtained FF3 US 1.1 ROM at `vanilla/ff3.sfc` (CRC32 `0xC0FA0464`; never committed to git):

```bash
# Play
cargo run --release -p ff6-host -- --rom vanilla/ff3.sfc

# Run the test suite
cargo test --workspace

# No window: run 1950 frames, write the last picture and all the sound
cargo run --release -p ff6-host -- --headless-frames 1950 --dump-png title.png --dump-wav title.wav

# The earlier engine, with the D&D 5e overhaul mod
cargo run --release -p ff6-host -- --legacy-engine --mod-dir mods/dnd5e-overhaul
```

| Key | Button | Key | Action |
|---|---|---|---|
| Arrows | D-pad | F1 | Save state (kept in memory until you quit) |
| X / Z | A / B | F2 | Load that state |
| S / A | X / Y | P | Pause |
| D / C | L / R | F6 | Advance one frame |
| Enter / Shift | Start / Select | Esc | Quit |

A gamepad works too (A is the bottom face button, B the right one). The game's own saves go to
the battery-save file next to the ROM (`vanilla/ff3.srm`, or the path given with `--srm`), written
within a second of the game saving and again on exit. It is the same 8 KB format emulators use.

## Accuracy against the real game

How closely this matches the original is measured, not asserted: one input script is played on
the real game (in a reference emulator) and on this project's machine, and frames and game state
are compared exactly. The current numbers, and how to reproduce them, are in
[docs/ACCURACY.md](docs/ACCURACY.md). Rules for contributors (human or agent) are in
[AGENTS.md](AGENTS.md).

```bash
tools/ref/run.sh --ledger docs/ACCURACY.md
```
