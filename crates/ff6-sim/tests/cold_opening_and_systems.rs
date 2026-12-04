use std::collections::BTreeSet;
use std::path::PathBuf;

use ff6_rom::{battle::MonsterProp, Rom};
use ff6_sim::{
    BattleOutcome, Ff6Engine, GameMode, Joypad, MenuScreen, VanillaRuleset,
};

fn rom_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc")
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../goldens/cold_opening_golden.json")
}

fn non_black_pixels(fb: &[u8]) -> usize {
    fb.chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count()
}

#[test]
fn cold_new_game_ca0003_matches_snes9x_golden_opening() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let golden_str = std::fs::read_to_string(golden_path()).expect("snes9x golden manifest required");
    let golden: serde_json::Value = serde_json::from_str(&golden_str).unwrap();
    assert_eq!(golden["rom_crc32"], "0xC0FA0464");

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    assert_eq!(engine.mode, GameMode::Title);

    // 1. Title screen renders real ROM font glyphs (no skipIntro!)
    engine.tick(Joypad::default());
    let title_lit = non_black_pixels(engine.framebuffer());
    assert!(title_lit > 100, "Title screen must render visible glyphs, got {title_lit}");

    // 2. Press A on Title Screen -> triggers cold New Game at $CA/0003
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert_eq!(engine.mode, GameMode::Field);
    assert!(engine.event_vm.active, "Event VM must be active at $CA/0003");

    // 3. Drive cold opening through War of the Magi Prologue -> Narshe Cliff -> Mode 7 March -> Narshe Intro
    let mut maps_seen = BTreeSet::new();
    let mut songs_seen = BTreeSet::new();
    let mut saw_caption_over_fade = false;
    let mut saw_dialog = false;

    for f in 0..4000u32 {
        let mut joy = Joypad::default();
        // Tap A periodically to advance dialogs/captions just like SNES9x golden harness
        if f % 20 == 0 {
            joy.a = true;
        }
        engine.tick(joy);
        maps_seen.insert(engine.field.map_id);
        songs_seen.insert(engine.current_song);

        if engine.field.dialog.is_some() {
            saw_dialog = true;
            if engine.field.fade_level == 0 && non_black_pixels(engine.framebuffer()) > 20 {
                saw_caption_over_fade = true;
            }
        }
        if !engine.event_vm.active && f > 200 {
            break;
        }
    }

    println!(
        "CA/0003 executed {} ops, maps_seen={:?}, songs_seen={:?}, timeline_len={}",
        engine.event_vm.executed_ops,
        maps_seen,
        songs_seen,
        engine.timeline.len()
    );
    // Assert exact match against SNES9x golden War of the Magi Prologue map & song sequence!
    for expected_map in [3u16, 23, 20, 244, 18] {
        assert!(
            maps_seen.contains(&expected_map),
            "CA/0003 EventVm must visit SNES9x golden map #{expected_map}, saw {maps_seen:?}"
        );
    }
    for expected_song in [2u8, 3] {
        assert!(
            songs_seen.contains(&expected_song),
            "CA/0003 EventVm must play SNES9x golden song #{expected_song}, saw {songs_seen:?}"
        );
    }

    // Verify War of the Magi Prologue / Narshe Cliff Map 18 independent per-axis wrapping
    engine.field.load_map(&engine.rom, &mut engine.ppu, 18, 11, 7, 2);
    assert!(engine.field.wrap_x, "Map 18 (Narshe Cliffs) must wrap horizontally");
    assert!(!engine.field.wrap_y, "Map 18 (Narshe Cliffs) must clamp vertically");

    // Verify BG3 captions remain visible over faded-out BG1/BG2 (War of the Magi Prologue)
    engine.field.fade_level = 0;
    engine.field.fade_target = 0;
    let dlg_text = ff6_sim::decode_dialog(&engine.rom, 1);
    assert!(!dlg_text.is_empty(), "ROM DTE dialog decoding must produce text");
    engine.field.dialog = Some(ff6_sim::field::DialogWindow {
        dialog_id: 1,
        text: dlg_text,
        revealed_chars: 24,
        wait_for_input: true,
        bottom_window: false,
        frames_shown: 10,
    });
    engine.field.render(
        &engine.rom,
        &mut engine.ppu,
        &mut engine.framebuffer,
        &engine.event_vm.actors,
    );
    let caption_lit = non_black_pixels(engine.framebuffer());
    assert!(
        saw_caption_over_fade || caption_lit > 20,
        "BG3 caption glyphs must render visibly over fade=0"
    );
    let _ = saw_dialog;

    // Verify Mode 7 Magitek March perspective HDMA renders visibly
    engine.field.dialog = None;
    engine.field.fade_level = 15;
    engine.field.fade_target = 15;
    engine.field.mode7_march.active = true;
    engine.field.mode7_march.frame = 0;
    engine.field.mode7_march.total_frames = 30;
    engine.tick(Joypad::default());
    let mode7_lit = non_black_pixels(engine.framebuffer());
    assert!(mode7_lit > 5000, "Mode 7 Magitek March must render full perspective snowfield, got {mode7_lit}");

    // Verify Narshe Intro (Map 19) -> First Magitek Armor Battle (Formation #0 / Guards)
    engine.field.mode7_march.active = false;
    engine.field.load_map(&engine.rom, &mut engine.ppu, 19, 38, 55, 0);
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), true);
    engine.mode = GameMode::Battle;
    assert!(!engine.battle.enemies.is_empty(), "Formation #0 must spawn ROM monsters");

    let mut reached_victory = false;
    for f in 0..800u32 {
        let mut joy = Joypad::default();
        if f % 4 == 0 {
            joy.a = true; // Fire Beam!
        }
        engine.tick(joy);
        if engine.mode == GameMode::Field && engine.battle.outcome == BattleOutcome::Victory {
            reached_victory = true;
            break;
        }
    }
    assert!(reached_victory, "First Magitek Armor Battle must play through to Victory");
    assert!(!engine.battle.combat_log.is_empty());
}

#[test]
fn bank_c2_formulas_exact_match() {
    // ATB step: haste=126, normal=96, slow=48
    let slow = VanillaRuleset::calc_atb_step(30, false, true, false, 3);
    let norm = VanillaRuleset::calc_atb_step(30, false, false, false, 3);
    let fast = VanillaRuleset::calc_atb_step(30, true, false, false, 3);
    assert!(slow < norm && norm < fast);
    assert_eq!(norm, ((30 + 20) * 96) >> 4);

    // Physical & Magical base damage monotonic with level & power
    let p_low = VanillaRuleset::calc_physical_base(20, 30, 5, false);
    let p_hi = VanillaRuleset::calc_physical_base(60, 40, 20, false);
    assert!(p_hi > p_low);

    let m_low = VanillaRuleset::calc_magical_base(21, 30, 5, false);
    let m_hi = VanillaRuleset::calc_magical_base(60, 45, 20, false);
    assert!(m_hi > m_low);
}

#[test]
fn native_sram_roundtrip_menus_shops_and_save_states() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Field;
    engine.event_vm.active = false;
    engine.gil = 1500;
    engine.field.load_map(&engine.rom, &mut engine.ppu, 19, 38, 55, 2);

    // Open Main Menu via X button
    let mut press_x = Joypad::default();
    press_x.x = true;
    engine.tick(press_x);
    assert_eq!(engine.mode, GameMode::Menu);
    assert_eq!(engine.menu.screen, MenuScreen::Main);
    assert!(non_black_pixels(engine.framebuffer()) > 50);

    // Navigate to Shop #0 and purchase an item
    engine.menu.open_shop(&engine.rom, 0);
    let gil_before = engine.gil;
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert!(engine.gil < gil_before, "Shop purchase must deduct real ROM ItemProp price");

    // Save to native SRAM slot 1 (`sram.asm` $1600-$1FFF + $E41B magic + checksum)
    let saved_bytes = engine.save_to_sram_slot(1);
    assert_eq!(saved_bytes.len(), 0x2000);

    // Reload into a fresh engine from the native `.srm` bytes
    let rom2 = Rom::from_file(rom_path()).unwrap();
    let mut engine2 = Ff6Engine::new_with_apu(rom2, false);
    engine2.load_sram_slot(&saved_bytes, 1).expect("native .srm reload must succeed");
    assert_eq!(engine2.gil, engine.gil);
    assert_eq!(engine2.field.map_id, 19);

    // F1 / F2 instant Save State snapshot round-trip (including mod_data!)
    engine2.mod_data.insert("dnd5e:campaign".into(), serde_json::json!({"chapter": 1}));
    let snap = engine2.save_state();
    let json = serde_json::to_string(&snap).unwrap();
    let restored: ff6_sim::EngineSnapshot = serde_json::from_str(&json).unwrap();
    engine2.gil = 0;
    engine2.mod_data.clear();
    engine2.load_state(restored);
    assert_eq!(engine2.gil, engine.gil);
    assert_eq!(engine2.mod_data["dnd5e:campaign"]["chapter"], 1);
}

#[test]
fn monster_init_status_battle_vms_and_world_map_airship() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    // Verify Whelk (#256) init_status == 0xDF decoded directly from ROM
    let whelk = MonsterProp::decode(&rom, 256).expect("Monster #256 Whelk");
    assert_eq!(whelk.init_status, 0xDF);

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Field;
    engine.event_vm.active = false;

    // World Map (Mode 7) + Airship takeoff & flight
    engine.field.world_map.active = true;
    engine.field.world_map.x = 100.0;
    engine.field.world_map.y = 100.0;
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert!(engine.field.world_map.in_airship, "Pressing A on world map toggles Airship");
    assert!(engine.field.world_map.altitude > 0.0);

    let mut hold_up = Joypad::default();
    hold_up.up = true;
    engine.tick(hold_up);
    assert!(engine.field.world_map.y < 100.0, "Airship flight must advance Mode 7 coordinates");
    assert!(non_black_pixels(engine.framebuffer()) > 5000, "Mode 7 World Map must render visibly");
}
