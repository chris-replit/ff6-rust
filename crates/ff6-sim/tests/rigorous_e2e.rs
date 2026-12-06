use std::path::PathBuf;

use ff6_rom::Rom;
use ff6_sim::{Ff6Engine, GameMode, Joypad};

fn load_vanilla_rom() -> Rom {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc");
    Rom::from_file(path).expect("vanilla/ff3.sfc required for rigorous E2E tests")
}

#[test]
fn bit_for_bit_determinism_and_f1_f2_save_state_roundtrip() {
    let rom_a = load_vanilla_rom();
    let rom_b = load_vanilla_rom();

    let mut eng_a = Ff6Engine::new_with_apu(rom_a, false);
    let mut eng_b = Ff6Engine::new_with_apu(rom_b, false);

    // Run both engines identically through Title -> New Game -> Prologue -> Narshe Cliff
    for f in 0..2400u32 {
        let mut joy = Joypad::default();
        if f == 20 {
            joy.start = true;
        } else if f == 40 {
            joy.a = true;
        }
        eng_a.tick(joy);
        eng_b.tick(joy);

        if matches!(f, 15 | 60 | 600 | 1200 | 2399) {
            assert_eq!(eng_a.mode, eng_b.mode, "GameMode diverged at frame {f}");
            assert_eq!(
                eng_a.field.map_id, eng_b.field.map_id,
                "map_id diverged at frame {f}"
            );
            assert_eq!(
                eng_a.event_vm.pc, eng_b.event_vm.pc,
                "event_vm.pc diverged at frame {f}"
            );
            assert_eq!(
                eng_a.framebuffer, eng_b.framebuffer,
                "256x224 RGBA framebuffer diverged at frame {f}"
            );
        }
    }
    assert_eq!(eng_a.current_song, eng_b.current_song);
    assert_eq!(eng_a.sfx_timeline, eng_b.sfx_timeline);

    // F1/F2 JSON save-state roundtrip mid-prologue: serialize -> JSON -> deserialize -> restore
    let snap_json = serde_json::to_string(&eng_a.save_state()).expect("serialize F1 snapshot");
    let mut eng_restored = Ff6Engine::new_with_apu(load_vanilla_rom(), false);
    let snap = serde_json::from_str(&snap_json).expect("deserialize F2 snapshot");
    eng_restored.load_state(snap);

    for f in 0..180u32 {
        let joy = Joypad::default();
        eng_a.tick(joy);
        eng_restored.tick(joy);
        if f % 60 == 59 {
            assert_eq!(
                eng_a.event_vm.pc, eng_restored.event_vm.pc,
                "Restored engine event_vm.pc diverged +{f} frames after F2 load"
            );
            assert_eq!(
                eng_a.field.map_id, eng_restored.field.map_id,
                "Restored engine map_id diverged +{f} frames after F2 load"
            );
            assert_eq!(
                eng_a.framebuffer, eng_restored.framebuffer,
                "Restored engine framebuffer diverged +{f} frames after F2 load"
            );
        }
    }
}

#[test]
fn multi_formation_battle_stress_and_mid_battle_save_state_roundtrip() {
    let rom = load_vanilla_rom();

    // Exercise 5 distinct real ROM formations (0=Narshe Guard, 1, 2, 10, 50)
    for &formation_id in &[0u16, 1, 2, 10, 50] {
        let mut engine = Ff6Engine::new_with_apu(rom.clone(), false);
        engine
            .battle
            .start_formation(&engine.rom, formation_id, engine.party.clone(), true);
        engine.mode = GameMode::Battle;

        assert!(
            !engine.battle.enemies.is_empty(),
            "ROM formation {formation_id} must spawn at least one enemy"
        );

        // Advance 30 frames into battle, snapshot F1 -> JSON -> F2, then verify identical continuation
        for f in 0..30u32 {
            let mut joy = Joypad::default();
            joy.a = f % 3 == 0;
            engine.tick(joy);
        }

        let snap_json = serde_json::to_string(&engine.save_state()).unwrap();
        let mut restored = Ff6Engine::new_with_apu(rom.clone(), false);
        restored.load_state(serde_json::from_str(&snap_json).unwrap());

        for f in 0..90u32 {
            let mut joy = Joypad::default();
            joy.a = f % 4 == 0;
            engine.tick(joy);
            restored.tick(joy);
        }

        assert_eq!(
            engine.battle.enemies.iter().map(|e| e.stats.hp).collect::<Vec<_>>(),
            restored.battle.enemies.iter().map(|e| e.stats.hp).collect::<Vec<_>>(),
            "Formation {formation_id}: enemy HP diverged after F1/F2 mid-battle reload"
        );
        assert_eq!(
            engine.battle.party.iter().map(|a| a.stats.hp).collect::<Vec<_>>(),
            restored.battle.party.iter().map(|a| a.stats.hp).collect::<Vec<_>>(),
            "Formation {formation_id}: ally HP diverged after F1/F2 mid-battle reload"
        );
        assert_eq!(
            engine.framebuffer, restored.framebuffer,
            "Formation {formation_id}: battle framebuffer diverged after F1/F2 mid-battle reload"
        );
    }
}

#[test]
fn battle_event_vm_monster_ai_and_shop_menu_stress() {
    let rom = load_vanilla_rom();

    // 1. Multi-turn battle with real ROM Monster AI + Battle Event VM + Attack Anim VM
    let mut engine = Ff6Engine::new_with_apu(rom.clone(), false);
    engine
        .battle
        .start_formation(&engine.rom, 0, engine.party.clone(), true);
    engine.mode = GameMode::Battle;

    let mut total_actions = 0usize;
    for f in 0..900u32 {
        let mut joy = Joypad::default();
        joy.a = f % 3 == 0;
        engine.tick(joy);
        total_actions = total_actions.max(engine.battle.combat_log.len());
        if !engine.battle.active {
            break;
        }
    }
    assert!(
        total_actions >= 2,
        "Multi-turn battle must execute real ROM party & monster AI actions, log len={total_actions}"
    );

    // 2. Real ROM Shop & Main Menu stress across multiple shops (0=Weapon, 1=Armor, 2=Item)
    let mut shop_engine = Ff6Engine::new_with_apu(rom, false);
    shop_engine.gil = 50_000;
    for shop_id in [0u8, 1, 2] {
        shop_engine.menu.open_shop(&shop_engine.rom, shop_id);
        shop_engine.mode = GameMode::Menu;
        let gil_before = shop_engine.gil;
        // Navigate and buy an item, then render menu to S-PPU BG3
        for f in 0..12u32 {
            let mut joy = Joypad::default();
            joy.a = f == 2 || f == 6;
            shop_engine.tick(joy);
        }
        assert!(
            shop_engine.gil <= gil_before,
            "Buying from ROM shop {shop_id} must never increase gil"
        );
        let lit = shop_engine
            .framebuffer
            .chunks_exact(4)
            .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
            .count();
        assert!(
            lit > 200,
            "ROM shop {shop_id} menu must render visible glyphs/window, got {lit} lit pixels"
        );
    }

    // 3. Main Menu navigation (Items / Skills / Equip / Relic / Status / Config / Save)
    shop_engine.menu.open_main();
    shop_engine.mode = GameMode::Menu;
    for step in 0..8u32 {
        let mut joy = Joypad::default();
        joy.down = step % 2 == 0;
        shop_engine.tick(joy);
    }
    let lit = shop_engine
        .framebuffer
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    assert!(lit > 200, "Main menu must render visible FF6 menu layout");
}
