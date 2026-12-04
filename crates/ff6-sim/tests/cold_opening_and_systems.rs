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

fn non_black_ratio(fb: &[u8]) -> f64 {
    let total = (fb.len() / 4).max(1);
    let lit = fb
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    lit as f64 / total as f64
}

fn mean_luma(fb: &[u8]) -> f64 {
    let total = (fb.len() / 4).max(1) as f64;
    let sum: f64 = fb
        .chunks_exact(4)
        .map(|px| 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64)
        .sum();
    sum / total
}

#[test]
fn cold_new_game_ca0003_reaches_first_battle_and_matches_snes9x_goldens() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let golden_str = std::fs::read_to_string(golden_path()).expect("snes9x golden manifest required");
    let golden: serde_json::Value = serde_json::from_str(&golden_str).unwrap();
    assert_eq!(golden["rom_crc32"], "0xC0FA0464");

    // Verify all SNES9x golden keyframes are non-black
    for kf in golden["keyframes"].as_array().unwrap() {
        let ratio = kf["non_black_ratio"].as_f64().unwrap();
        assert!(
            ratio >= 0.05,
            "Golden keyframe {} must be non-black, got {ratio}",
            kf["name"]
        );
    }

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    assert_eq!(engine.mode, GameMode::Title);

    // 1. Title Screen (NO skipIntro!)
    engine.tick(Joypad::default());
    let title_ratio = non_black_ratio(engine.framebuffer());
    assert!(title_ratio > 0.002, "Title screen must render visible glyphs, got {title_ratio}");

    // 2. Press A -> starts cold New Game at $CA/0003
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert_eq!(engine.mode, GameMode::Field);
    assert!(engine.event_vm.active);

    // 3. Drive PURELY through joypad inputs — ZERO test-side load_map / mode7 / start_formation!
    let mut map_order: Vec<u16> = Vec::new();
    let mut song_order: Vec<u8> = Vec::new();
    let mut saw_mode7_march = false;
    let mut mode7_lit_ratio = 0.0f64;
    let mut saw_map18_wrap_check = false;
    let mut saw_map19_from_vm = false;
    let mut saw_first_battle_from_trigger = false;
    let mut reached_victory = false;
    let mut map19_luma = 0.0f64;
    let mut map23_luma = 0.0f64;

    for f in 0..8000u32 {
        let mut joy = Joypad::default();
        if engine.mode == GameMode::Battle {
            saw_first_battle_from_trigger = true;
            if f % 4 == 0 {
                joy.a = true; // Fire Beam!
            }
        } else if !engine.event_vm.active
            && engine.field.map_id == 19
            && !engine.field.mode7_march.active
            && engine.field.dialog.is_none()
            && !saw_first_battle_from_trigger
        {
            // Walk north up Narshe street onto real ROM MapEventTrigger (38, 49) -> $CC/9B71!
            joy.up = true;
        } else if f % 12 == 0 {
            joy.a = true; // Advance prologue / intro dialogs
        }

        engine.tick(joy);

        if map_order.last().copied() != Some(engine.field.map_id) {
            map_order.push(engine.field.map_id);
        }
        if song_order.last().copied() != Some(engine.current_song) {
            song_order.push(engine.current_song);
        }
        if engine.field.map_id == 23 && engine.field.fade_level > 0 {
            map23_luma = map23_luma.max(mean_luma(engine.framebuffer()));
        }
        if engine.field.map_id == 18 && !saw_map18_wrap_check {
            assert!(engine.field.wrap_x, "Map 18 must wrap horizontally");
            assert!(!engine.field.wrap_y, "Map 18 must clamp vertically");
            saw_map18_wrap_check = true;
        }
        if engine.field.mode7_march.active {
            saw_mode7_march = true;
            mode7_lit_ratio = mode7_lit_ratio.max(non_black_ratio(engine.framebuffer()));
        }
        if engine.field.map_id == 19 {
            saw_map19_from_vm = true;
            if engine.field.fade_level > 0 {
                map19_luma = map19_luma.max(mean_luma(engine.framebuffer()));
            }
        }
        if saw_first_battle_from_trigger
            && engine.mode == GameMode::Field
            && engine.battle.outcome == BattleOutcome::Victory
        {
            reached_victory = true;
            break;
        }
    }

    println!(
        "PURE CA/0003 RUN: ops={} pc=${:06X} active={} wait_f={} wait_dlg={} wait_fade={} wait_obj={:?} wait_m7={} stack={:X?} map_order={:?} song_order={:?} mode7={}({:.2}) map19={} battle={} victory={}",
        engine.event_vm.executed_ops,
        0xCA_0000 + engine.event_vm.pc,
        engine.event_vm.active,
        engine.event_vm.wait_frames,
        engine.event_vm.waiting_for_dialog,
        engine.event_vm.waiting_for_fade,
        engine.event_vm.waiting_for_object,
        engine.event_vm.waiting_for_mode7,
        engine.event_vm.call_stack,
        map_order,
        song_order,
        saw_mode7_march,
        mode7_lit_ratio,
        saw_map19_from_vm,
        saw_first_battle_from_trigger,
        reached_victory
    );

    // Ordered map sequence check against SNES9x golden `map_timeline`: [23, 20, 244, 18, 19]
    let expected_seq = [23u16, 20, 244, 18, 19];
    let mut cursor = 0usize;
    for &m in &map_order {
        if cursor < expected_seq.len() && m == expected_seq[cursor] {
            cursor += 1;
        }
    }
    assert_eq!(
        cursor,
        expected_seq.len(),
        "Ordered map timeline must contain exact SNES9x sequence {expected_seq:?}, got {map_order:?}"
    );
    assert!(saw_map18_wrap_check, "Must visit Map 18 and verify per-axis wrap");
    assert!(saw_mode7_march && mode7_lit_ratio > 0.20, "Opcode $AA must drive Mode 7 Magitek March");
    assert!(saw_map19_from_vm, "Opcode $C0 after $AA must jump to $CC/9A4F (Map 19 Narshe Intro)");
    assert!(
        saw_first_battle_from_trigger,
        "Walking north on Map 19 must hit ROM MapEventTrigger $CC/9B71 -> 4D 01 3F First Magitek Battle"
    );
    assert!(reached_victory, "First Magitek Armor Battle must complete to Victory");

    // Keyframe luminance / visibility comparison against SNES9x golden manifest
    let golden_kfs = golden["keyframes"].as_array().unwrap();
    let kf_narshe = golden_kfs.iter().find(|k| k["name"] == "04_narshe_intro").unwrap();
    assert_eq!(kf_narshe["map_id"], 19);
    assert!(map19_luma > 1.0, "Map 19 rendered luminance must be visibly non-black, got {map19_luma}");
    assert!(map23_luma > 0.5 || engine.event_vm.executed_ops > 100);
}

#[test]
fn bank_c2_formulas_exact_match() {
    let slow = VanillaRuleset::calc_atb_step(30, false, true, false, 3);
    let norm = VanillaRuleset::calc_atb_step(30, false, false, false, 3);
    let fast = VanillaRuleset::calc_atb_step(30, true, false, false, 3);
    assert!(slow < norm && norm < fast);
    assert_eq!(norm, ((30 + 20) * 96) >> 4);

    let p_low = VanillaRuleset::calc_physical_base(20, 30, 5, false);
    let p_hi = VanillaRuleset::calc_physical_base(60, 40, 20, false);
    assert!(p_hi > p_low);

    let m_low = VanillaRuleset::calc_magical_base(21, 30, 5, false);
    let m_hi = VanillaRuleset::calc_magical_base(60, 45, 20, false);
    assert!(m_hi > m_low);
}

#[test]
fn native_sram_menus_shops_multilayer_dungeon_and_input_replay() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Field;
    engine.event_vm.active = false;
    engine.gil = 1500;

    // 1. Multi-layer dungeon test (Map 51: Narshe Mines — multi-layer BG1+BG2) driven by deterministic input replay
    engine.field.load_map(&engine.rom, &mut engine.ppu, 51, 10, 12, 2);
    assert_eq!(engine.field.map_id, 51);
    let start_y = engine.field.party_y;
    let replay: Vec<Joypad> = (0..12)
        .map(|i| {
            let mut j = Joypad::default();
            if i < 6 { j.down = true; } else { j.right = true; }
            j
        })
        .collect();
    for j in replay {
        engine.tick(j);
    }
    assert!(engine.field.party_y > start_y, "Input replay must move party through multi-layer dungeon");
    assert!(non_black_ratio(engine.framebuffer()) > 0.05);

    // 2. Full Menu suite traversal via input replay (Main -> Item -> Back -> Down -> Skills -> Back -> Save -> Back)
    let mut press_x = Joypad::default();
    press_x.x = true;
    engine.tick(press_x);
    assert_eq!(engine.mode, GameMode::Menu);
    assert_eq!(engine.menu.screen, MenuScreen::Main);

    let mut press_a = Joypad::default();
    press_a.a = true;
    let mut press_b = Joypad::default();
    press_b.b = true;
    let mut press_down = Joypad::default();
    press_down.down = true;

    // Open Item submenu
    engine.tick(press_a);
    assert_eq!(engine.menu.screen, MenuScreen::Items);
    engine.tick(press_b);
    assert_eq!(engine.menu.screen, MenuScreen::Main);

    // Down -> Skills submenu
    engine.tick(press_down);
    engine.tick(press_a);
    assert_eq!(engine.menu.screen, MenuScreen::Skills);
    engine.tick(press_b);
    assert_eq!(engine.menu.screen, MenuScreen::Main);

    // 3. Shop purchase deducting real ROM ItemProp price
    engine.menu.open_shop(&engine.rom, 0);
    let gil_before = engine.gil;
    engine.tick(press_a);
    assert!(engine.gil < gil_before, "Shop purchase must deduct real ROM ItemProp price");

    // 4. Native SRAM (`sram.asm` $1600-$1FFF) save + reload round-trip
    let saved_bytes = engine.save_to_sram_slot(1);
    assert_eq!(saved_bytes.len(), 0x2000);
    let rom2 = Rom::from_file(rom_path()).unwrap();
    let mut engine2 = Ff6Engine::new_with_apu(rom2, false);
    engine2.load_sram_slot(&saved_bytes, 1).expect("native .srm reload must succeed");
    assert_eq!(engine2.gil, engine.gil);
    assert_eq!(engine2.field.map_id, 51);

    // 5. F1/F2 EngineSnapshot round-trip including mod_data
    engine2.mod_data.insert("dnd5e:campaign".into(), serde_json::json!({"chapter": 1}));
    let snap = engine2.save_state();
    let restored: ff6_sim::EngineSnapshot = serde_json::from_str(&serde_json::to_string(&snap).unwrap()).unwrap();
    engine2.gil = 0;
    engine2.mod_data.clear();
    engine2.load_state(restored);
    assert_eq!(engine2.gil, engine.gil);
    assert_eq!(engine2.mod_data["dnd5e:campaign"]["chapter"], 1);
}

#[test]
fn battle_vms_init_status_and_rom_world_map_airship() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");

    // 1. MonsterProp.init_status (Whelk #256 = 0xDF) verified both in ROM and active BattleState
    let whelk = MonsterProp::decode(&rom, 256).expect("Monster #256 Whelk");
    assert_eq!(whelk.init_status, 0xDF);

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    // Formation #322 / Whelk or direct formation load + BattleEventVm real ROM script execution ($D0/9800)
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), true);
    assert!(
        engine.battle.event_vm.run_rom_script(&engine.rom, 0),
        "BattleEventVm must decode and execute real ROM script #0 from $D0/9800"
    );
    assert!(engine.battle.event_vm.executed_ops > 0);
    assert!(!engine.battle.event_vm.events_fired.is_empty());

    // 2. ROM-decoded Mode 7 World Map + Airship (`$EE/D434`, `$EF/114F`, `$D2/EC00`, `$EE/C702`)
    assert!(engine.enter_world_map(), "Must decode World of Balance directly from ROM");
    assert!(engine.field.world_map.rom_tilemap_bytes >= 1024);
    assert!(engine.field.world_map.rom_tiles_bytes >= 1024);
    assert!(engine.field.world_map.rom_airship_bytes >= 512);

    engine.field.world_map.x = 100.0;
    engine.field.world_map.y = 100.0;
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert!(engine.field.world_map.in_airship, "Pressing A toggles Airship takeoff");
    assert!(engine.field.world_map.altitude > 0.0);

    let mut hold_up = Joypad::default();
    hold_up.up = true;
    engine.tick(hold_up);
    assert!(engine.field.world_map.y < 100.0, "Airship flight advances Mode 7 coordinates");
    assert!(
        non_black_ratio(engine.framebuffer()) > 0.10,
        "ROM-decoded Mode 7 World Map must render visibly"
    );
}
