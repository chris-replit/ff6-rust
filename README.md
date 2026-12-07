# Final Fantasy VI — 1:1 Rust Engine & Total-Conversion Modding Platform

A clean-room, ROM-accurate Rust Final Fantasy VI engine and data/Luau modding runtime targeting macOS, Windows, Linux, and WebAssembly.

## Workspace Architecture

| Crate | Responsibility |
|-------|---------------|
| `ff6-rom` | Zero-copy SMC header strip, CRC32 (`0xC0FA0464` FF3 US 1.1), HiROM addressing, LZSS, 1–4bpp planar tiles, BGR555, monster stencils, DTE text, `small_font.en.2bpp`, 40×40 portraits, `vehicle.4bpp`, and all Attack/Monster/Battle/Anim/AI/Map/Parallax/Shop/SRAM (`sram.asm` `$1600–$1FFF`) decoders. |
| `ff6-apu` | SPC700 CPU, S-DSP with all 7 hardware accuracy fixes (BRR clamp-then-wrap15, 30720 global counter, signed-15 LFSR noise, Gaussian wrap-3 + even mask, non-looping 3-group drain, level-sensitive KOF + FLG soft reset, ADSR decay-to-sustain), `$C5/0010` 6-block ROM upload, FF6 AKAO driver, mod audio hooks, and lock-free SPSC audio ring buffer. |
| `ff6-ppu` | 256×224 scanline S-PPU renderer (VRAM, CGRAM, OAM, BG1–BG4, per-tile priority, `map_parallax.bin`, HDMA, Color Math, Hardware Mosaic `$2106`, and Mode 7 affine + perspective HDMA). |
| `ff6-sim` | Bank `$C0` Event VM (`$CA/0003` cold New Game entry, no `skipIntro`), Field & Multi-layer Dungeons (independent per-axis wrapping, BG3 captions over fades, Mode 7 Magitek March & World Map + Airships), Bank `$C2` Battle engine (`MonsterProp.init_status`, `MonsterAI`, `BattleEventVm`, ROM `AttackAnimProp` VM), full Menu suite, Shops, native `.srm` save/load, and F1/F2 `EngineSnapshot` with `mod_data`. |
| `ff6-mod` | Serde-validated namespaced TOML/JSON registries (`namespace:id`), sandboxed `mlua` Luau scripting with F5 hot-reload, persisted `mod_data`, swappable `CombatRuleset` traits, FF6-styled BG3 UI primitives, and the `mods/dnd5e-overhaul` D&D 5e class/stat/d20/spell-slot vertical slice alongside `ff6:vanilla`. |
| `ff6-host` | Cross-platform desktop host (`winit`, `wgpu`, `cpal`, `gilrs`, `egui` dev overlay with F1/F2 save states, F5 hot-reload, F6 frame-step, `--rom`/`--srm`/`--mod-dir`/`--scenario`/`--headless-frames`/`--dump-png`). |
| `ff6-web` | `wasm-bindgen` WebAssembly shell sharing `ff6-sim`, `ff6-ppu`, and `ff6-apu`. |

## Running

Supply your own legally obtained FF3 US 1.1 ROM at `vanilla/ff3.sfc` (CRC32 `0xC0FA0464`; never committed to git):

```bash
# Run full workspace verification suite
cargo test --workspace

# Run desktop host (Title -> Cold New Game $CA/0003)
cargo run -p ff6-host -- --rom vanilla/ff3.sfc

# Run with the D&D 5e overhaul mod
cargo run -p ff6-host -- --rom vanilla/ff3.sfc --mod-dir mods/dnd5e-overhaul

# Headless verification
cargo run -p ff6-host -- --rom vanilla/ff3.sfc --scenario cold-opening --headless-frames 1200
```

## Accuracy against the real game

How closely this engine matches the original is measured, not asserted: one input script is
played on the real game (in an emulator) and on this engine, and frames and game state are
compared exactly. The current numbers, and how to reproduce them, are in
[docs/ACCURACY.md](docs/ACCURACY.md). Rules for contributors (human or agent) are in
[AGENTS.md](AGENTS.md).

```bash
tools/ref/run.sh --ledger docs/ACCURACY.md
```
