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

#[test]
fn full_bank_c3_menu_suite_input_replay() {
    use ff6_rom::battle::ItemProp;
    use ff6_sim::menu::MenuScreen;

    let rom = load_vanilla_rom();
    let mut engine = Ff6Engine::new_with_apu(rom.clone(), false);
    engine.gil = 10_000;

    // Seed real ROM items by inspecting ItemProp from vanilla/ff3.sfc:
    // find a real consumable (item_type & 7 == 6), weapon (1), and relic (5)
    let all_items = ItemProp::decode_all(&rom).unwrap();
    let consumable_id = all_items.iter().find(|it| (it.item_type & 0x07) == 6 && it.power > 0).unwrap().id;
    let weapon_id = all_items.iter().find(|it| (it.item_type & 0x07) == 1 && it.power > 20).unwrap().id;
    let relic_id = all_items.iter().find(|it| (it.item_type & 0x07) == 5).unwrap().id;

    engine.inventory = vec![(consumable_id, 2), (weapon_id, 1), (relic_id, 1)];
    engine.party[0].hp = 10; // wound Terra so Item & Cure spell heal her
    engine.party[0].max_hp = 200;
    engine.party[0].mp = 50;
    engine.party[0].max_mp = 50;

    let press = |eng: &mut Ff6Engine, joy: Joypad| {
        eng.tick(joy);
        eng.tick(Joypad::default()); // release edge for just_pressed_*
    };

    // Open Main Menu
    engine.menu.open_main();
    engine.mode = GameMode::Menu;
    engine.tick(Joypad::default());
    let main_fb = engine.framebuffer.clone();

    // 1. ITEMS: enter Items (cursor 0 -> A), use consumable on wounded Terra (A), verify HP healed & qty decremented
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Items);
    let hp_before = engine.party[0].hp;
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert!(engine.party[0].hp > hp_before, "Using ROM consumable must heal Terra's HP");
    assert_eq!(engine.inventory[0], (consumable_id, 1), "Consumable quantity must decrement");
    assert_ne!(engine.framebuffer, main_fb, "Items screen must render distinct UI from Main");
    press(&mut engine, Joypad { b: true, ..Default::default() });

    // 2. SKILLS (Magic + Espers): navigate to Skills (Down -> A), cast Cure spell (A), switch to Espers (Right), equip Esper#0 (A)
    press(&mut engine, Joypad { down: true, ..Default::default() });
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Skills);
    let mp_before = engine.party[0].mp;
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert!(engine.party[0].mp < mp_before, "Casting ROM natural magic must spend MP");
    press(&mut engine, Joypad { right: true, ..Default::default() });
    assert_eq!(engine.menu.skills_tab, 1, "Right must switch Skills tab to Espers");
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.loadouts[0].esper, Some(0), "Pressing A on Esper tab must equip Esper#0");
    press(&mut engine, Joypad { b: true, ..Default::default() });

    // 3. EQUIP: navigate to Equip (Down x2 -> A), equip real ROM weapon to R-Hand (A), verify bat_pwr increases
    press(&mut engine, Joypad { down: true, ..Default::default() });
    press(&mut engine, Joypad { down: true, ..Default::default() });
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Equip);
    let atk_before = engine.party[0].bat_pwr;
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.loadouts[0].r_hand, Some(weapon_id));
    assert!(engine.party[0].bat_pwr > atk_before, "Equipping ROM weapon must raise bat_pwr");
    press(&mut engine, Joypad { b: true, ..Default::default() });

    // 4. RELICS: navigate to Relics (Down x3 -> A), equip real ROM relic to Relic 1 (A)
    for _ in 0..3 {
        press(&mut engine, Joypad { down: true, ..Default::default() });
    }
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Relics);
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.loadouts[0].relic1, Some(relic_id));
    press(&mut engine, Joypad { b: true, ..Default::default() });

    // 5. STATUS: navigate to Status (Down x4 -> A), cycle party member (Right), verify distinct rendered Status screen
    for _ in 0..4 {
        press(&mut engine, Joypad { down: true, ..Default::default() });
    }
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Status);
    let status_char0_fb = engine.framebuffer.clone();
    if engine.party.len() > 1 {
        press(&mut engine, Joypad { right: true, ..Default::default() });
        assert_eq!(engine.menu.char_index, 1);
        assert_ne!(engine.framebuffer, status_char0_fb, "Status screen must update when cycling party member");
    }
    press(&mut engine, Joypad { b: true, ..Default::default() });

    // 6. CONFIG: navigate to Config (Down x5 -> A), toggle Battle Mode (A), move to Window Color (Down x5), cycle theme (Right) -> CGRAM changes!
    for _ in 0..5 {
        press(&mut engine, Joypad { down: true, ..Default::default() });
    }
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert_eq!(engine.menu.screen, MenuScreen::Config);
    assert!(!engine.menu.config.battle_wait);
    press(&mut engine, Joypad { a: true, ..Default::default() });
    assert!(engine.menu.config.battle_wait, "Config must toggle Active/Wait battle mode");
    for _ in 0..5 {
        press(&mut engine, Joypad { down: true, ..Default::default() });
    }
    let cgram0_before = engine.ppu.cgram[0];
    press(&mut engine, Joypad { right: true, ..Default::default() });
    assert_eq!(engine.menu.config.window_color, 1);
    assert_ne!(engine.ppu.cgram[0], cgram0_before, "Config Window Color must switch real ROM WindowPal CGRAM");
    press(&mut engine, Joypad { b: true, ..Default::default() });
}

#[test]
fn phase3_full_sram_title_load_map_exits_chests_and_npcs() {
    let rom = load_vanilla_rom();
    let mut engine = Ff6Engine::new_with_apu(rom, false);

    // 1. Verify real ROM map exits, NPCs, and treasures decode cleanly on Map 19 (Narshe)
    engine.field.load_map(&engine.rom, &mut engine.ppu, 19, 35, 2, 0);
    engine.mode = GameMode::Field;
    engine.event_vm.active = false;
    assert!(!engine.field.long_exits.is_empty(), "Map 19 must decode real ROM LongExits ($ED/F480)");
    assert!(!engine.field.npcs.is_empty(), "Map 19 must decode real ROM MapNpcs ($C4/1A10)");

    // Step north onto Map 19's LongExit[0] (y=1, x=35..40 -> dest_map=39)
    let mut up = Joypad::default();
    up.up = true;
    for _ in 0..12 {
        engine.tick(up);
        if engine.field.map_id != 19 {
            break;
        }
    }
    assert_ne!(engine.field.map_id, 19, "Stepping onto ROM LongExit must transition to destination map");

    // 2. Find a map with real ROM treasures (scan maps 1..100) and open a chest with A
    let mut found_chest_map = None;
    for mid in 1..100u16 {
        if let Ok(chests) = ff6_rom::field::decode_treasures(&engine.rom, mid) {
            if let Some(c) = chests.into_iter().find(|c| {
                matches!(
                    c.kind,
                    ff6_rom::field::TreasureKind::Item(_) | ff6_rom::field::TreasureKind::Gil(_)
                )
            }) {
                found_chest_map = Some((mid, c));
                break;
            }
        }
    }
    let (chest_map, chest) = found_chest_map.expect("ROM must contain real treasure chests");
    engine.field.load_map(&engine.rom, &mut engine.ppu, chest_map, chest.x, chest.y, 2);
    let gil_before = engine.gil;
    let inv_before = engine.inventory.len();
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(Joypad::default());
    engine.tick(press_a);
    assert!(engine.get_treasure_bit(chest.bit_id as usize), "Opening chest must set its treasure bit");
    assert!(
        engine.gil > gil_before || engine.inventory.len() > inv_before || engine.event_vm.active,
        "Opening real ROM chest must award gil/item or start its treasure event"
    );

    // 3. Full SRAM roundtrip: party stats, inventory, gil, event bits, treasure bits + Title Screen Load Slot 1!
    engine.party[0].hp = 42;
    engine.party[0].mp = 17;
    engine.party[0].level = 12;
    engine.gil = 7654;
    engine.add_inventory_item(0xE9, 5);
    engine.event_vm.set_bit(0x0123, true);
    let sram_bytes = engine.save_to_sram_slot(1);

    let mut fresh = Ff6Engine::new_with_apu(load_vanilla_rom(), false);
    fresh.sram = ff6_rom::sram::SramFile::from_bytes(&sram_bytes).unwrap();
    assert_eq!(fresh.valid_sram_slots(), vec![1]);
    // On Title screen: Down selects Slot 1, then A loads it!
    let mut down = Joypad::default();
    down.down = true;
    fresh.tick(Joypad::default());
    fresh.tick(down);
    assert_eq!(fresh.title_cursor, 1);
    fresh.tick(Joypad::default());
    fresh.tick(press_a);
    assert_eq!(fresh.mode, GameMode::Field);
    assert_eq!(fresh.gil, 7654);
    assert_eq!(fresh.party[0].hp, 42);
    assert_eq!(fresh.party[0].mp, 17);
    assert_eq!(fresh.party[0].level, 12);
    assert!(fresh.inventory.iter().any(|&(id, q)| id == 0xE9 && q == 5));
    assert!(fresh.event_vm.get_bit(0x0123));
    assert!(fresh.get_treasure_bit(chest.bit_id as usize));
}

#[test]
fn phase4_rom_names_floating_damage_level_up_and_random_encounters() {
    let rom = load_vanilla_rom();

    // 1. Real ROM MagicName ($E6/F567) & ItemName ($D2/B300)
    assert_eq!(ff6_rom::battle::decode_magic_name(&rom, 0).unwrap(), "Fire");
    assert_eq!(ff6_rom::battle::decode_magic_name(&rom, 1).unwrap(), "Ice");
    assert_eq!(ff6_rom::battle::decode_magic_name(&rom, 2).unwrap(), "Bolt");
    assert_eq!(ff6_rom::battle::decode_item_name(&rom, 0xE8).unwrap(), "Tonic");
    assert_eq!(ff6_rom::battle::decode_item_name(&rom, 0xE9).unwrap(), "Potion");

    // 2. Floating damage popup & post-battle EXP level-up from real ROM growth tables
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Battle;
    engine.party[0].level = 1;
    engine.party[0].exp = 0;
    let max_hp_before = engine.party[0].max_hp;
    engine.battle.start_formation(&engine.rom, 6, engine.party.clone(), false);
    // Give enemy huge EXP reward & 1 HP so a single attack wins and triggers real ROM level-up
    for e in &mut engine.battle.enemies {
        e.stats.hp = 1;
        e.exp_reward = 500;
    }
    engine.battle.party[0].atb = 65536;
    engine.battle.active_actor_slot = Some(0);
    let mut press_a = Joypad::default();
    press_a.a = true;
    // Command -> TargetSelect -> Execute Fight
    engine.tick(Joypad::default());
    engine.tick(press_a);
    engine.tick(Joypad::default());
    engine.tick(press_a);
    assert!(
        !engine.battle.floating_damages.is_empty(),
        "Executing a battle attack must spawn a floating damage popup"
    );
    // Finish animation and victory fanfare transition (dismiss on A after 30 frames or auto-complete at 160)
    for f in 0..220 {
        let inp = if f % 35 == 34 { press_a } else { Joypad::default() };
        engine.tick(inp);
        if engine.mode == GameMode::Field {
            break;
        }
    }
    assert_eq!(engine.mode, GameMode::Field);
    assert!(engine.party[0].level > 1, "Post-battle EXP must level up party from real ROM LevelUpExp");
    assert!(engine.party[0].max_hp > max_hp_before, "Level-up must apply real ROM HpGrowth");

    // 3. Real ROM step-counter random encounters on an encounter-enabled dungeon map (Map 42)
    engine.field.load_map(&engine.rom, &mut engine.ppu, 42, 10, 10, 2);
    assert!(engine.field.random_battles, "Map 42 must report random_battles=true from ROM MapProp");
    engine.field.encounter_accum = 3950;
    let mut right = Joypad::default();
    right.right = true;
    let mut triggered = false;
    for _ in 0..40 {
        engine.tick(right);
        if engine.mode == GameMode::Battle {
            triggered = true;
            break;
        }
        // Keep moving back and forth if hitting a wall
        right.right = !right.right;
        right.left = !right.left;
    }
    assert!(triggered, "Walking on an encounter-enabled map must trigger a real ROM random encounter");
}

#[test]
fn phase5_espers_ap_learning_character_commands_steal_runic_and_status_ticks() {
    let rom = load_vanilla_rom();

    // 1. Real ROM EsperName, BattleCmdName, MonsterItems, BattleMagicPoints
    assert_eq!(ff6_rom::battle::decode_esper_name(&rom, 0).unwrap(), "Ramuh");
    assert_eq!(ff6_rom::battle::decode_esper_name(&rom, 1).unwrap(), "Ifrit");
    assert_eq!(ff6_rom::battle::decode_battle_cmd_name(&rom, 5).unwrap(), "Steal");
    assert_eq!(ff6_rom::battle::decode_battle_cmd_name(&rom, 9).unwrap(), "Tools");
    assert_eq!(ff6_rom::battle::decode_battle_cmd_name(&rom, 10).unwrap(), "Blitz");
    assert_eq!(ff6_rom::battle::decode_battle_cmd_name(&rom, 11).unwrap(), "Runic");
    let guard_items = ff6_rom::battle::MonsterItems::decode(&rom, 0).unwrap();
    assert_ne!(guard_items.steal_common, 0xFF, "Guard must have a real ROM steal item");

    // 2. Equip Ifrit (esper 1: teaches Fire x10, bonus Vigor+1), win a battle -> AP learns Fire & Vigor+1 on level-up
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Battle;
    engine.party[0].esper = Some(1); // Ifrit (Vigor +1, Fire x10)
    engine.party[0].level = 1;
    engine.party[0].exp = 0;
    engine.party[0].battle_cmds = [5, 11, 3, 10]; // Steal, Runic, Morph, Blitz
    let vigor_before = engine.party[0].vigor;
    engine.battle.start_formation(&engine.rom, 3, engine.party.clone(), false);
    // Test Steal command (cursor 0 -> cmd 5)
    engine.battle.party[0].atb = 65536;
    engine.battle.active_actor_slot = Some(0);
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(Joypad::default());
    engine.tick(press_a); // Select Steal -> TargetSelect
    engine.tick(Joypad::default());
    engine.tick(press_a); // Execute Steal!
    assert!(
        engine.battle.combat_log.iter().any(|l| l.contains("stole") || l.contains("Nothing")),
        "Steal command must execute against ROM MonsterItems"
    );

    // Test Runic (cursor 1 -> cmd 11) absorbing an enemy magical spell as MP!
    engine.battle.party[0].stats.mp = 5;
    engine.battle.party[0].atb = 65536;
    engine.battle.active_actor_slot = Some(0);
    let mut down = Joypad::default();
    down.down = true;
    engine.tick(Joypad::default());
    engine.tick(down);
    engine.tick(Joypad::default());
    engine.tick(press_a); // Activate Runic!
    assert_eq!(engine.battle.runic_slot, Some(0));
    engine.battle.execute_attack_targeted(
        &engine.rom,
        false,
        0,
        true,
        0,
        0x00, // Fire (magical)
        engine.ruleset.as_ref(),
    );
    assert!(engine.battle.party[0].stats.mp > 5, "Runic must absorb enemy magic as MP");

    // Kill enemies -> Victory awards AP to Ifrit (Fire progress > 0) and levels up with Ifrit's Vigor+1 bonus!
    for e in &mut engine.battle.enemies {
        e.alive = false;
        e.stats.hp = 0;
    }
    engine.battle.exp_earned = 600;
    // Step through Victory Fanfare transition (`song 0x2F`) and dismiss with A
    for f in 0..45 {
        let inp = if f == 35 {
            Joypad { a: true, ..Default::default() }
        } else {
            Joypad::default()
        };
        engine.tick(inp);
        if engine.mode == GameMode::Field {
            break;
        }
    }
    assert_eq!(engine.mode, GameMode::Field);
    assert!(engine.party[0].spell_progress[0] > 0, "Ifrit must advance Fire spell learning from ROM BattleMagicPoints");
    assert!(engine.party[0].vigor > vigor_before, "Ifrit level-up bonus must increase Vigor");
}

#[test]
fn phase6_world_map_exits_sector_encounters_and_multiparty_event_vm() {
    let rom = load_vanilla_rom();

    // 1. Real ROM World Map ShortExits (WoB=45, WoR=35) and WorldBattleGroup ($CF/5400)
    let wob_exits = ff6_rom::field::decode_short_exits(&rom, 0).unwrap();
    let wor_exits = ff6_rom::field::decode_short_exits(&rom, 1).unwrap();
    assert_eq!(wob_exits.len(), 45, "WoB must decode 45 real ROM town/dungeon exits");
    assert_eq!(wor_exits.len(), 35, "WoR must decode 35 real ROM town/dungeon exits");
    let forms = ff6_rom::battle::decode_world_encounter_formations(&rom, false, 84, 33, 0).unwrap();
    assert!(forms.iter().any(|&f| f > 0), "WoB sector must decode real ROM formations");

    // 2. Walk on foot on WoB right onto Narshe entrance (84, 33) -> transitions into Map 20!
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    assert!(engine.enter_world_map());
    engine.field.world_map.in_airship = false;
    engine.field.world_map.heading_deg = 0.0; // North (-Y)
    engine.field.world_map.x = 84.0 * 16.0 + 8.0;
    engine.field.world_map.y = 34.0 * 16.0 + 2.0; // 1 tile south of Narshe (84, 33)
    let mut up = Joypad::default();
    up.up = true;
    for _ in 0..24 {
        engine.tick(up);
        if !engine.field.world_map.active {
            break;
        }
    }
    assert!(!engine.field.world_map.active, "Stepping onto WoB Narshe tile must exit World Map");
    assert_eq!(engine.field.map_id, 20, "WoB (84,33) must enter Narshe (Map 20)");

    // 3. Walk on foot on WoB on walkable land (snowfield south of Narshe) -> triggers real ROM 8x8 sector random encounter!
    assert!(engine.enter_world_map());
    engine.field.world_map.in_airship = false;
    engine.field.world_map.heading_deg = 180.0; // South (+Y) into snowfield
    engine.field.world_map.x = 84.0 * 16.0;
    engine.field.world_map.y = 35.0 * 16.0;
    engine.field.encounter_accum = 3980;
    for _ in 0..10 {
        engine.tick(up);
        if engine.mode == GameMode::Battle {
            break;
        }
    }
    assert_eq!(engine.mode, GameMode::Battle, "Walking on WoB must trigger a real ROM sector random encounter");

    // 4. Multi-party roster switching & Esper acquisition + SRAM persistence
    engine.mode = GameMode::Field;
    engine.battle.active = false;
    engine.party_assignments[1] = 2; // Locke -> Party 2
    engine.party_assignments[4] = 2; // Edgar -> Party 2
    engine.active_party = 2;
    engine.rebuild_active_party();
    assert_eq!(engine.party.len(), 2);
    assert_eq!(engine.party[0].name, "LOCKE");
    assert_eq!(engine.party[0].battle_cmds[1], 5); // Steal
    assert_eq!(engine.party[1].name, "EDGAR");
    assert_eq!(engine.party[1].battle_cmds[1], 9); // Tools

    engine.owned_espers |= 1 << 1; // Ifrit
    let sram = engine.save_to_sram_slot(2);
    let mut fresh = Ff6Engine::new_with_apu(load_vanilla_rom(), false);
    fresh.load_sram_slot(&sram, 2).unwrap();
    assert_ne!(fresh.owned_espers & (1 << 1), 0, "Owned Esper bitmask must roundtrip through SRAM $1A69..$1A6C");
}

#[test]
fn phase7_learned_spells_esper_summon_special_submenus_status_and_wor_terrain() {
    let rom = load_vanilla_rom();

    // 1. World of Ruin Mode 7 graphics + real ROM WorldTileProp passability
    let wor = ff6_rom::field::WorldMapRomData::decode(&rom, true).unwrap();
    let wob = ff6_rom::field::WorldMapRomData::decode(&rom, false).unwrap();
    assert_eq!(wor.tile_props.len(), 256);
    assert_ne!(wor.tilemap, wob.tilemap, "WoR tilemap must differ from WoB tilemap");

    // 2. Per-character Esper-learned spells + Tools/Blitz/SwdTech submenus
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.party[0].esper = Some(1); // Ifrit
    engine.party[0].spell_progress[0x09] = 100; // Learned Fire 2 (0x09)
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    let known = engine.battle.known_spells_for(&engine.rom, 0);
    assert!(known.contains(&0x09), "Esper-learned spell 0x09 must appear in MagicSelect");
    let tools = ff6_sim::battle::BattleState::special_submenu_entries(&engine.rom, 9, &[(0xA7, 1)]);
    assert!(!tools.is_empty() && tools[0].1 == 0x6A, "Drill item 0xA7 must map to Drill attack 0x6A");
    let blitz = ff6_sim::battle::BattleState::special_submenu_entries(&engine.rom, 10, &[]);
    assert_eq!(blitz.len(), 8, "Blitz submenu must expose all 8 techniques");

    // 3. Battle Statuses: Stop pauses ATB, Reflect bounces magic, Reraise revives on KO
    engine.battle.party[0].atb = 0;
    engine.battle.party[0].stats.status = 0x0010; // Stop
    engine.battle.tick(&engine.rom, &ff6_sim::InputState::default(), &ff6_sim::rules::VanillaRuleset, &mut engine.inventory);
    assert_eq!(engine.battle.party[0].atb, 0, "Stop status must pause ATB");

    engine.battle.party[0].stats.status = 0x0400_0000; // Reraise
    engine.battle.party[0].stats.hp = 1;
    engine.battle.execute_attack_targeted(&engine.rom, false, 0, true, 0, 0xEF, &ff6_sim::rules::VanillaRuleset);
    assert!(engine.battle.party[0].alive && engine.battle.party[0].stats.hp > 0, "Reraise must revive KO'd party member");

    engine.battle.enemies[0].stats.status = 0x0080_0000; // Reflect
    let enemy_hp = engine.battle.enemies[0].stats.hp;
    engine.battle.execute_attack_targeted(&engine.rom, true, 0, false, 0, 0x00, &ff6_sim::rules::VanillaRuleset);
    assert_eq!(engine.battle.enemies[0].stats.hp, enemy_hp, "Reflect must bounce Fire away from reflected enemy");
    assert!(engine.battle.combat_log.iter().any(|l| l.contains("reflected")));
}

#[test]
fn phase8_relics_equipment_stats_and_animated_spell_vfx() {
    let rom = load_vanilla_rom();
    let mut engine = Ff6Engine::new_with_apu(rom, false);

    // 1. Real ROM Relic decoding: Economizer (0xCE) + Marvel Shoes (0xE0) + Offering (0xD3) + Sprint Shoes (0xE6) + Moogle Charm (0xDE)
    engine.menu.loadouts[0].relic1 = Some(0xCE); // Economizer (1 MP spells)
    engine.menu.loadouts[0].relic2 = Some(0xE0); // Marvel Shoes (Auto-Haste/Regen/Safe/Shell)
    engine.sync_party_equipment();
    assert_ne!(engine.party[0].relic_flags & ff6_sim::rules::RELIC_ECONOMIZER, 0);
    assert_ne!(engine.party[0].relic_flags & ff6_sim::rules::RELIC_AUTO_HASTE, 0);
    assert_ne!(engine.party[0].relic_flags & ff6_sim::rules::RELIC_AUTO_REGEN, 0);

    // 2. Auto-Haste/Regen/Safe/Shell active at battle start + Animated OAM Spell VFX during BattleAnimVm
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    assert_ne!(engine.battle.party[0].stats.status & 0x0800, 0, "Marvel Shoes must grant Auto-Haste");
    assert_ne!(engine.battle.party[0].stats.status & 0x0002_0000, 0, "Marvel Shoes must grant Auto-Regen");

    engine.battle.execute_attack_targeted(&engine.rom, true, 0, false, 0, 0x00, &ff6_sim::rules::VanillaRuleset);
    assert!(engine.battle.anim_vm.active, "Casting Fire must activate BattleAnimVm");
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let vfx_oam_count = engine.ppu.oam.iter().filter(|o| (0xE0..=0xEF).contains(&o.tile)).count();
    assert_eq!(vfx_oam_count, 4, "Active BattleAnimVm must render 4 real ROM OAM spell VFX sprites");

    // 3. Sprint Shoes (2x field walk speed) & Moogle Charm (suppresses random encounters)
    engine.menu.loadouts[0].relic1 = Some(0xE6); // Sprint Shoes
    engine.menu.loadouts[0].relic2 = Some(0xDE); // Moogle Charm
    engine.sync_party_equipment();
    assert_ne!(engine.party[0].relic_flags & ff6_sim::rules::RELIC_SPRINT_SHOES, 0);
    assert_ne!(engine.party[0].relic_flags & ff6_sim::rules::RELIC_MOOGLE_CHARM, 0);

    engine.mode = GameMode::Field;
    engine.event_vm.active = false;
    engine.field.mode7_march.active = false;
    engine.field.world_map.active = false;
    engine.field.load_map(&engine.rom, &mut engine.ppu, 20, 38, 55, 2);
    let start_y = engine.field.party_y;
    engine.field.encounter_accum = 4050;
    let mut down = Joypad::default();
    down.down = true;
    engine.tick(down);
    assert!((engine.field.party_y - start_y - 4.0).abs() < 0.01, "Sprint Shoes must double walk speed to 4.0 px/frame");
    assert_eq!(engine.mode, GameMode::Field, "Moogle Charm must suppress field random encounters");
}

#[test]
fn phase9_town_services_dialog_choices_equip_opcodes_and_chocobo() {
    let rom = load_vanilla_rom();
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.mode = GameMode::Field;
    engine.event_vm.active = false;
    engine.field.mode7_march.active = false;

    // 1. (removed) The dialog choice check here drove an invented `DialogWindow` struct. Choices
    // are now the ported `UpdateDlgText` path in `dialog.rs`, which has no reference scene yet
    // (docs/ACCURACY.md), so nothing is asserted about it here.

    // 2. Inn rest deducts Gil and restores HP, MP, and status
    engine.gil = 500;
    engine.party[0].hp = 5;
    engine.party[0].mp = 1;
    engine.party[0].status = 0x0001; // Poison
    assert!(engine.rest_at_inn(100));
    assert_eq!(engine.gil, 400);
    assert_eq!(engine.party[0].hp, engine.party[0].max_hp);
    assert_eq!(engine.party[0].mp, engine.party[0].max_mp);
    assert_eq!(engine.party[0].status, 0);

    // 3. OptimizeEquip ($9C) & UnequipAll ($8D)
    engine.inventory.push((0x01, 1)); // MithrilKnife / weapon (item_type==1)
    engine.apply_vm_effect(ff6_sim::event_vm::VmEffect::OptimizeEquip(0));
    assert!(engine.menu.loadouts[0].r_hand.is_some(), "OptimizeEquip must equip best weapon from inventory");
    let equipped_w = engine.menu.loadouts[0].r_hand.unwrap();
    engine.apply_vm_effect(ff6_sim::event_vm::VmEffect::UnequipAll(0));
    assert!(engine.menu.loadouts[0].r_hand.is_none(), "UnequipAll must clear weapon slot");
    assert!(engine.inventory.iter().any(|(id, q)| *id == equipped_w && *q > 0), "UnequipAll must return item to inventory");

    // 4. Chocobo riding on World Map: 2x speed, zero encounters, dismount on B
    assert!(engine.enter_world_map());
    engine.field.world_map.heading_deg = 180.0; // South (+Y) into Narshe snowfield
    engine.field.world_map.x = 84.0 * 16.0;
    engine.field.world_map.y = 35.0 * 16.0;
    engine.mount_chocobo();
    assert!(engine.field.world_map.on_chocobo);
    let y0 = engine.field.world_map.y;
    engine.field.encounter_accum = 4050;
    let mut up = Joypad::default();
    up.up = true;
    engine.tick(up);
    assert!((engine.field.world_map.y - y0 - 2.0).abs() < 0.01, "Chocobo must move at 2.0 px/frame");
    assert_eq!(engine.mode, GameMode::Field, "Chocobo riding must suppress World Map encounters");
    let mut b = Joypad::default();
    b.b = true;
    engine.tick(b);
    assert!(!engine.field.world_map.on_chocobo, "Pressing B must dismount Chocobo");
}

#[test]
fn phase10_rom_blitz_input_swdtech_charge_and_battle_poses() {
    let rom = load_vanilla_rom();

    // 1. Real ROM BlitzCode ($C4/7A40) and BushidoLevelTbl ($E6/F490)
    let blitz_codes = ff6_rom::battle::decode_blitz_codes(&rom).unwrap();
    assert_eq!(blitz_codes[0], vec![14, 10, 14], "Blitz 0 (Pummel) must be Left, Right, Left");
    assert_eq!(blitz_codes[1], vec![8, 7, 14], "Blitz 1 (AuraBolt) must be Down, Down-Left, Left");
    let bushido_lv = ff6_rom::battle::decode_bushido_levels(&rom).unwrap();
    assert_eq!(bushido_lv, [1, 6, 12, 15, 24, 34, 44, 70]);

    // 2. Sabin Blitz input: enter Left -> Right -> Left -> A -> fires Pummel (0x5D) & sets CastMagic pose!
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.party[0].battle_cmds = [0, 10, 2, 1]; // Fight, Blitz, Magic, Item
    engine.party[0].level = 15;
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    engine.battle.active_actor_slot = Some(0);
    engine.battle.ui_phase = ff6_sim::battle::BattleUiPhase::BlitzInput;
    let enemy_hp0 = engine.battle.enemies[0].stats.hp;

    let mut inp = ff6_sim::InputState::default();
    let steps = [
        Joypad { left: true, ..Default::default() },
        Joypad::default(),
        Joypad { right: true, ..Default::default() },
        Joypad::default(),
        Joypad { left: true, ..Default::default() },
        Joypad::default(),
        Joypad { a: true, ..Default::default() },
    ];
    for j in steps {
        inp.update(j);
        engine.battle.tick(&engine.rom, &inp, &ff6_sim::rules::VanillaRuleset, &mut engine.inventory);
    }
    assert!(engine.battle.enemies[0].stats.hp < enemy_hp0, "Pummel (L, R, L, A) must damage enemy");
    assert_eq!(engine.battle.party[0].pose, ff6_sim::battle::BattlePose::CastMagic);

    // 3. Cyan SwdTech real-time charge bar ticks to Lv2 (Retort 0x56) after 30 frames
    engine.battle.anim_vm.active = false;
    engine.battle.active_actor_slot = Some(0);
    engine.battle.ui_phase = ff6_sim::battle::BattleUiPhase::SwdTechCharge;
    engine.battle.swdtech_gauge = 0;
    for _ in 0..32 {
        inp.update(Joypad::default());
        engine.battle.tick(&engine.rom, &inp, &ff6_sim::rules::VanillaRuleset, &mut engine.inventory);
    }
    assert!(engine.battle.swdtech_gauge >= 30, "SwdTech charge gauge must advance in real time");
    inp.update(Joypad { a: true, ..Default::default() });
    engine.battle.tick(&engine.rom, &inp, &ff6_sim::rules::VanillaRuleset, &mut engine.inventory);
    assert!(
        engine.battle.combat_log.iter().any(|l| l.contains("SwdTech Lv2")),
        "Confirming SwdTech after 30 frames must execute Lv2"
    );

    // 4. Battle poses: HitRecoil on damage & LowHpKneel below 25% HP
    engine.battle.party[0].stats.hp = engine.battle.party[0].stats.max_hp;
    engine.battle.party[0].alive = true;
    engine.battle.execute_attack_targeted(&engine.rom, false, 0, true, 0, 0xEF, &ff6_sim::rules::VanillaRuleset);
    assert_eq!(engine.battle.party[0].pose, ff6_sim::battle::BattlePose::HitRecoil);
    engine.battle.party[0].alive = true;
    engine.battle.party[0].stats.hp = 1;
    engine.battle.party[0].pose_timer = 1;
    inp.update(Joypad::default());
    engine.battle.tick(&engine.rom, &inp, &ff6_sim::rules::VanillaRuleset, &mut engine.inventory);
    assert_eq!(engine.battle.party[0].pose, ff6_sim::battle::BattlePose::LowHpKneel);
}

#[test]
fn phase11_real_rom_spell_vfx_gfx_and_palettes() {
    let rom = load_vanilla_rom();

    // 1. Decode real ROM spell VFX graphics & palettes for Fire (0), Ice (1), Bolt (2), Cure (45), Ifrit (0x37)
    let fire = ff6_rom::battle::decode_attack_vfx_asset(&rom, 0).unwrap();
    let ice = ff6_rom::battle::decode_attack_vfx_asset(&rom, 1).unwrap();
    let cure = ff6_rom::battle::decode_attack_vfx_asset(&rom, 45).unwrap();
    let ifrit = ff6_rom::battle::decode_attack_vfx_asset(&rom, 0x37).unwrap();

    assert_eq!(fire.tiles_4bpp.len(), 16);
    assert_eq!(cure.tiles_4bpp.len(), 16);
    assert!(fire.tiles_4bpp.iter().flatten().any(|&b| b != 0), "Fire ROM VFX tiles must be non-empty");
    assert!(cure.tiles_4bpp.iter().flatten().any(|&b| b != 0), "Cure ROM VFX tiles must be non-empty");
    assert!(ifrit.tiles_4bpp.iter().flatten().any(|&b| b != 0), "Ifrit ROM VFX tiles must be non-empty");
    assert_ne!(fire.palette, ice.palette, "Fire and Ice must decode distinct AttackPal BGR555 palettes");
    assert_ne!(fire.tiles_4bpp, cure.tiles_4bpp, "Fire and Cure must decode distinct ROM tile graphics");

    // 2. Verify BattleState::render uploads real ROM AttackPal into OBJ palette 7 (CGRAM 240..248)
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    engine.battle.execute_attack_targeted(&engine.rom, true, 0, false, 0, 0x00, &ff6_sim::rules::VanillaRuleset);
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert_eq!(&engine.ppu.cgram[240..248], &fire.palette[..], "OBJ palette 7 must hold Fire's real ROM AttackPal");
}

#[test]
fn phase12_real_rom_character_battle_sprite_poses() {
    let rom = load_vanilla_rom();

    // 1. Real ROM BattleCharPal ($ED/6300 via CharPalTbl $C2/CE2B)
    let terra_pal = ff6_rom::battle::decode_battle_char_palette(&rom, 0).unwrap();
    let locke_pal = ff6_rom::battle::decode_battle_char_palette(&rom, 1).unwrap();
    let cyan_pal = ff6_rom::battle::decode_battle_char_palette(&rom, 2).unwrap();
    assert_eq!(terra_pal[0], 0);
    assert_ne!(terra_pal, locke_pal, "Terra and Locke must have distinct BattleCharPal palettes");
    assert_ne!(locke_pal, cyan_pal, "Locke and Cyan must have distinct BattleCharPal palettes");

    // 2. Real ROM `_c2c745` ($C2/C745) battle pose frames from CharGfxPtrs ($C2/CE43)
    let idle = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 4).unwrap();
    let attack = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 17).unwrap();
    let cast = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 8).unwrap();
    let kneel = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 20).unwrap();
    let hit = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 22).unwrap();
    let victory = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 26).unwrap();
    let ko = ff6_rom::battle::decode_battle_char_pose(&rom, 0, 0).unwrap();

    for (name, tiles) in [
        ("idle", &idle),
        ("attack", &attack),
        ("cast", &cast),
        ("kneel", &kneel),
        ("hit", &hit),
        ("victory", &victory),
        ("ko", &ko),
    ] {
        assert!(
            tiles.iter().flatten().any(|&b| b != 0),
            "Terra {name} pose must decode non-zero 4bpp ROM tiles"
        );
    }
    assert_ne!(idle, cast, "Idle and CastMagic pose frames must be distinct ROM tiles");
    assert_ne!(idle, attack, "Idle and AttackLunge pose frames must be distinct ROM tiles");
    assert_ne!(idle, ko, "Idle and DEAD_HORZ (KO) pose frames must be distinct ROM tiles");

    // 3. BattleState::load_vram_from_rom + render uploads real BattleCharPal into OBJ palette 0 & swaps OBJ VRAM tiles on pose change
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    engine.battle.upload_battle_sprites(&engine.rom, &mut engine.ppu);
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert_eq!(
        &engine.ppu.cgram[128..144],
        &terra_pal[..],
        "OBJ palette 0 must hold Terra's real ROM BattleCharPal"
    );
    let vram_idle: Vec<u16> = engine.ppu.vram[0..128].to_vec();

    engine.battle.party[0].pose = ff6_sim::battle::BattlePose::CastMagic;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let vram_cast: Vec<u16> = engine.ppu.vram[0..128].to_vec();
    assert_ne!(vram_idle, vram_cast, "Switching to CastMagic must upload real ROM casting pose tiles");

    engine.battle.party[0].pose = ff6_sim::battle::BattlePose::Ko;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let vram_ko: Vec<u16> = engine.ppu.vram[0..128].to_vec();
    assert_ne!(vram_cast, vram_ko, "Switching to Ko must upload real ROM DEAD_HORZ pose tiles");
}

#[test]
fn phase13_rom_menu_portraits_and_battle_weapon_swings() {
    let rom = load_vanilla_rom();

    // 1. Real ROM 40x40 portraits (`PortraitGfx` $ED/1D00 + `PortraitPal` $ED/5860)
    let terra_port = ff6_rom::battle::decode_character_portrait(&rom, 0).unwrap();
    let locke_port = ff6_rom::battle::decode_character_portrait(&rom, 1).unwrap();
    assert_eq!(terra_port.tiles_4bpp.len(), 25);
    assert!(terra_port.tiles_4bpp.iter().flatten().any(|&b| b != 0));
    assert_ne!(terra_port.palette, locke_port.palette, "Terra and Locke must have distinct PortraitPal palettes");
    assert_ne!(terra_port.tiles_4bpp, locke_port.tiles_4bpp, "Terra and Locke must have distinct 40x40 portrait tiles");

    // 2. MenuState::render draws 25 OAM tiles per party member (40x40) and uploads PortraitPal into OBJ CGRAM
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.menu.active = true;
    engine.menu.screen = ff6_sim::menu::MenuScreen::Main;
    engine.menu.render(&mut engine.ppu, &mut engine.framebuffer, &engine.rom, engine.gil, &engine.party, &engine.inventory);
    let visible_oam = engine.ppu.oam.iter().filter(|o| o.visible).count();
    assert_eq!(
        visible_oam,
        engine.party.len().min(4) * 25 + 1,
        "Main menu must render 25 OAM tiles (40x40) per party member + 1 pointing-hand cursor"
    );
    assert_eq!(
        &engine.ppu.cgram[128..144],
        &terra_port.palette[..],
        "OBJ palette 0 must hold Terra's real ROM PortraitPal on Main menu"
    );

    // 3. Real ROM battle weapon swing sprite (`WeaponAnimProp` $EC/E400) during AttackLunge
    let dirk = ff6_rom::battle::decode_weapon_vfx_asset(&engine.rom, 1).unwrap();
    let blade = ff6_rom::battle::decode_weapon_vfx_asset(&engine.rom, 17).unwrap();
    assert!(dirk.tiles_4bpp.iter().flatten().any(|&b| b != 0));
    assert!(blade.tiles_4bpp.iter().flatten().any(|&b| b != 0));
    assert_ne!(dirk.r_script, blade.r_script, "Dirk and MithrilBlade must reference distinct WeaponAnimProp scripts");

    engine.party[0].weapon_id = 17; // MithrilBlade
    engine.battle.start_formation(&engine.rom, 0x0024, engine.party.clone(), false);
    engine.battle.upload_battle_sprites(&engine.rom, &mut engine.ppu);
    engine.battle.party[0].pose = ff6_sim::battle::BattlePose::AttackLunge;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert!(
        engine.ppu.oam.iter().any(|o| o.visible && (0xD0..=0xD7).contains(&o.tile) && o.palette == 6),
        "AttackLunge must render the equipped weapon's real ROM OAM swing sprite"
    );
    assert_eq!(
        &engine.ppu.cgram[128 + 6 * 16..128 + 6 * 16 + 8],
        &blade.palette[..],
        "OBJ palette 6 must hold MithrilBlade's real ROM AttackPal"
    );
}

#[test]
fn phase14_field_16x24_walk_sprites_and_rom_world_chocobo() {
    let rom = load_vanilla_rom();

    // 1. Real ROM WorldChocoboGfx1 ($EF/C624) LZSS decompression
    let wob = ff6_rom::field::WorldMapRomData::decode_wob(&rom).unwrap();
    assert!(wob.chocobo_gfx.len() >= 1024, "WorldChocoboGfx1 must decompress real 4bpp tiles");
    assert!(wob.chocobo_gfx.iter().any(|&b| b != 0));

    // 2. Riding a Chocobo renders the real ROM Chocobo OAM tile (128..=135) on the World Map
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.field.world_map.load_from_rom(&engine.rom, &mut engine.ppu);
    assert!(engine.field.world_map.rom_chocobo_bytes >= 1024);
    engine.field.world_map.active = true;
    engine.field.world_map.on_chocobo = true;
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    assert!(
        (128..=135).contains(&engine.ppu.oam[0].tile),
        "Riding Chocobo must render real ROM WorldChocoboGfx1 tile 128..=135"
    );

    // 3. Directional 3-frame walk pose mapping (`_c2c745`)
    assert_eq!(ff6_sim::field::field_walk_pose_id(0, 0), (14, false)); // Up
    assert_eq!(ff6_sim::field::field_walk_pose_id(1, 1), (5, true));   // Right (hflip)
    assert_eq!(ff6_sim::field::field_walk_pose_id(2, 3), (3, false));  // Down
    assert_eq!(ff6_sim::field::field_walk_pose_id(3, 0), (4, false));  // Left

    // 4. Interactive field exploration composes 6 real 8x8 OAM tiles (16x24) for the player and swaps VRAM on turn
    engine.field.world_map.active = false;
    engine.field.fade_level = 15;
    engine.field.party_facing = 2; // Down
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    let player_tiles = engine.ppu.oam.iter().take(6).filter(|o| o.visible && (0x100..=0x107).contains(&o.tile)).count();
    assert_eq!(player_tiles, 6, "Interactive player sprite must be composed of 6 real 8x8 tiles (16x24)");
    let vram_down: Vec<u16> = engine.ppu.vram[(ff6_sim::field::FIELD_OBJ_CHR as usize + 0x1000)..(ff6_sim::field::FIELD_OBJ_CHR as usize + 0x1080)].to_vec();

    engine.field.party_facing = 0; // Up
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    let vram_up: Vec<u16> = engine.ppu.vram[(ff6_sim::field::FIELD_OBJ_CHR as usize + 0x1000)..(ff6_sim::field::FIELD_OBJ_CHR as usize + 0x1080)].to_vec();
    assert_ne!(vram_down, vram_up, "Turning from Down to Up must upload distinct _c2c745 walk tiles");
}

#[test]
fn phase15_field_tile_anims_battle_status_espers_and_oam_digits() {
    let rom = load_vanilla_rom();

    // 1. Real ROM Animated Field Tile Banks (`MapBGAnimProp` $C0/91FF + `MapAnimGfx` $E6/0000)
    let anim_set = ff6_rom::field::decode_map_bg_anim_set(&rom, 1).unwrap();
    assert!(!anim_set.slots.is_empty(), "MapBGAnimProp[1] must decode real animation slots");
    let anim_map_id = (1u16..300)
        .find(|&id| {
            ff6_rom::field::MapProp::decode(&rom, id as usize)
                .map(|p| (p.bg12_anim & 0x1F) != 0)
                .unwrap_or(false)
        })
        .expect("ROM must contain maps with bg12_anim != 0");

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.field.load_map(&engine.rom, &mut engine.ppu, anim_map_id, 10, 10, 2);
    assert_ne!(engine.field.bg12_anim_id, 0);
    let vram_t0: Vec<u16> = engine.ppu.vram[0x2800..0x2A00].to_vec();
    assert!(vram_t0.iter().any(|&w| w != 0), "Animated field tiles must populate VRAM $2800..$2A00");
    // Advance 4 frames (2 even frames) so `TfrBGAnimGfx` counter advances from frame 0 -> frame 1
    for _ in 0..4 {
        engine.field.tick();
    }
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    let vram_t1: Vec<u16> = engine.ppu.vram[0x2800..0x2A00].to_vec();
    assert_ne!(vram_t0, vram_t1, "Field tile animation bank in VRAM $2800..$2A00 must cycle over time");

    // 2. Real ROM Battle Status Visuals (PetrifyPal, FrozenPal, Float, Invisible, Imp, Poison/Zombie/Berserk)
    let petrify_pal = ff6_rom::battle::decode_status_palette(&engine.rom, ff6_rom::battle::PETRIFY_PAL_ADDR, 12).unwrap();
    let frozen_pal = ff6_rom::battle::decode_status_palette(&engine.rom, ff6_rom::battle::FROZEN_PAL_ADDR, 11).unwrap();
    assert!(petrify_pal[1..12].iter().any(|&c| c != 0));
    assert!(frozen_pal[1..12].iter().any(|&c| c != 0));

    let party = vec![engine.party[0].clone()];
    engine.battle.start_formation(&engine.rom, 0, party, false);
    engine.battle.upload_battle_bg(&engine.rom, &mut engine.ppu, 0);
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let base_y = engine.ppu.oam[2].y;
    let base_pal: [u16; 16] = engine.ppu.cgram[128..144].try_into().unwrap();

    // Float raises sprite Y
    engine.battle.party[0].stats.status = ff6_sim::battle::STATUS_FLOAT;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert!(engine.ppu.oam[2].y <= base_y - 6, "STATUS_FLOAT must raise party sprite Y");

    // Petrify loads real ROM PetrifyPal ($C2/CFEC)
    engine.battle.party[0].stats.status = ff6_sim::battle::STATUS_PETRIFY;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert_eq!(&engine.ppu.cgram[128..144], &petrify_pal, "STATUS_PETRIFY must apply real ROM PetrifyPal");
    assert_ne!(&engine.ppu.cgram[128..144], &base_pal);

    // Poison tints OBJ CGRAM palette
    engine.battle.party[0].stats.status = ff6_sim::battle::STATUS_POISON;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert_ne!(&engine.ppu.cgram[128..144], &base_pal, "STATUS_POISON must tint party OBJ palette");

    // Imp swaps to CharGfxPtrs[15]
    engine.battle.party[0].stats.status = ff6_sim::battle::STATUS_IMP;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let imp_vram: Vec<u16> = engine.ppu.vram[0..128].to_vec();
    engine.battle.party[0].stats.status = 0;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let normal_vram: Vec<u16> = engine.ppu.vram[0..128].to_vec();
    assert_ne!(imp_vram, normal_vram, "STATUS_IMP must render real ROM Imp sprite tiles");

    // Invisible hides party sprite
    engine.battle.party[0].stats.status = ff6_sim::battle::STATUS_INVISIBLE;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let visible_party_oam = engine.ppu.oam.iter().filter(|o| o.visible && o.tile < 32).count();
    assert_eq!(visible_party_oam, 0, "STATUS_INVISIBLE must hide the party member's OAM tiles");
    engine.battle.party[0].stats.status = 0;

    // 3. Real ROM Esper Summon Sprites (`MonsterGfxProp[384 + esper_id]`)
    for eid in [0u8, 1, 2, 13, 26] {
        let egfx = ff6_rom::battle::decode_esper_gfx(&engine.rom, eid).unwrap();
        assert!(!egfx.tiles.is_empty(), "Esper #{eid} must decode real ROM tiles");
    }
    engine.battle.active_summon = Some(ff6_sim::battle::ActiveSummon {
        esper_id: 1, // Ifrit
        frames_left: 60,
        total_frames: 60,
    });
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let esper_oam = engine.ppu.oam.iter().filter(|o| o.visible && o.palette == 4 && (0x40..0xA0).contains(&o.tile)).count();
    assert!(esper_oam >= 8, "Active Esper summon must render real ROM Esper OAM tiles (got {esper_oam})");
    engine.battle.active_summon = None;

    // 4. Real ROM OAM Battle Damage Digits (`StatusGfx` $D2/E000 + `DmgNumBounceTbl` $C2/CF93)
    let dgfx = ff6_rom::battle::decode_battle_damage_digits(&engine.rom).unwrap();
    assert_eq!(dgfx.bounce_tbl[0], 3);
    assert_eq!(dgfx.bounce_tbl[9], 16);
    for d in 0..10 {
        assert!(dgfx.digits[d].iter().any(|&b| b != 0), "Digit {d} must decode non-empty 4bpp tile");
    }
    assert!(dgfx.miss[0].iter().any(|&b| b != 0), "MISS tile must decode non-empty 4bpp tile");

    engine.battle.floating_damages.push(ff6_sim::battle::FloatingDamage {
        tile_x: 12,
        tile_y: 10,
        text: "256".to_string(),
        frames_left: 45,
    });
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let digit_oams_t0: Vec<_> = engine
        .ppu
        .oam
        .iter()
        .filter(|o| o.visible && (0xF0..=0xF9).contains(&o.tile))
        .copied()
        .collect();
    assert_eq!(digit_oams_t0.len(), 3, "Damage '256' must render 3 real ROM OAM digit sprites");
    assert_eq!((digit_oams_t0[0].tile, digit_oams_t0[1].tile, digit_oams_t0[2].tile), (0xF2, 0xF5, 0xF6));
    assert_eq!(&engine.ppu.cgram[128 + 5 * 16..128 + 6 * 16], &dgfx.damage_pal);

    // Advance 9 frames to peak of `DmgNumBounceTbl` (bounce = 16 vs 3)
    engine.battle.floating_damages[0].frames_left = 36;
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    let digit_oams_t9: Vec<_> = engine
        .ppu
        .oam
        .iter()
        .filter(|o| o.visible && (0xF0..=0xF9).contains(&o.tile))
        .copied()
        .collect();
    assert!(digit_oams_t9[0].y < digit_oams_t0[0].y, "OAM damage digits must bounce upward along DmgNumBounceTbl");

    // Heal '+120' switches to green heal palette
    engine.battle.floating_damages.clear();
    engine.battle.floating_damages.push(ff6_sim::battle::FloatingDamage {
        tile_x: 20,
        tile_y: 12,
        text: "+120".to_string(),
        frames_left: 40,
    });
    engine.battle.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &engine.inventory);
    assert_eq!(&engine.ppu.cgram[128 + 5 * 16..128 + 6 * 16], &dgfx.heal_pal);
}

#[test]
fn phase16_event_vm_actor_queues_and_bank_c0_story_opcodes() {
    let rom = load_vanilla_rom();

    // 1. Disassembly-verified opcode lengths for fixed $C0..$CF (OR/AND jumps: 1 + 2*N + 3) and $DE/$DF (caseword)
    assert_eq!(ff6_sim::event_vm::opcode_length(0xC0), 6);
    assert_eq!(ff6_sim::event_vm::opcode_length(0xC7), 20);
    assert_eq!(ff6_sim::event_vm::opcode_length(0xC8), 6);
    assert_eq!(ff6_sim::event_vm::opcode_length(0xCF), 20);
    assert_eq!(ff6_sim::event_vm::opcode_length(0xDE), 1);
    assert_eq!(ff6_sim::event_vm::opcode_length(0xDF), 1);

    // 2. Full `ExecObjScript` actor queue semantics: $C7, $C8, $C9, $D5, $D7, $E1, $E4, $DC, $E0, $FF
    let mut actor = ff6_sim::event_vm::EventActor::new(0);
    let mut event_bits = vec![0u8; 0xE0];
    let mut rng = 0x1234_5678u32;
    actor.start_script(vec![
        0xC7,             // disable walk anim
        0xC8, 0x03,       // layer priority = 3
        0xC9, 0x01,       // vehicle = Chocobo
        0xD5, 0x05, 0x07, // teleport to (5*16, 7*16) = (80, 112); ends the update
        0xD7,             // move to the party object's position (`ObjCmd_d7`); ends the update
        0xE1, 0x0A,       // set event bit 0x000A
        0xE2, 0x03,       // set event bit 0x0103
        0xE4, 0x0A,       // clear event bit 0x000A
        0xE0, 0x02,       // stop and wait 2 updates; ends the update
        0xDC,             // jump low
        0xFF,             // end
    ]);
    let party_pos = (48.0, 64.0);
    let mut update = |actor: &mut ff6_sim::event_vm::EventActor| {
        let mut ctx = ff6_sim::event_vm::ObjScriptCtx { event_bits: &mut event_bits, rng_state: &mut rng, party_pos };
        actor.exec_script(&rom, &mut ctx)
    };
    // `ObjCmd_d5` ends the update (field/obj.asm:4890-4910)
    assert!(update(&mut actor).is_none());
    assert!(!actor.walk_anim);
    assert_eq!(actor.layer_prio, 3);
    assert_eq!(actor.vehicle, 1);
    assert_eq!((actor.x, actor.y), (80.0, 112.0), "$D5 must put the object on tile (5, 7)");
    // `ObjCmd_d7` ends the update too (obj.asm:4916-4932)
    update(&mut actor);
    assert_eq!((actor.x, actor.y), party_pos, "$D7 must move the object to the party object's position");
    assert_eq!((actor.vel_x, actor.vel_y), (0.0, 0.0), "$D5 / $D7 are not movement");
    // `ObjCmd_e0` sets the wait counter `$0882` and ends the update (obj.asm:4959-4977)
    update(&mut actor);
    drop(update);
    assert_eq!((event_bits[0x0A >> 3] & (1 << (0x0A & 7))), 0, "$E4 must clear bit 0x000A");
    assert_ne!((event_bits[0x103 >> 3] & (1 << (0x103 & 7))), 0, "$E2 must set bit 0x0103");
    assert_eq!(actor.script_wait, 2, "$E0 0x02 must wait 2 updates");
    assert!(actor.is_busy());
    let mut update = |actor: &mut ff6_sim::event_vm::EventActor| {
        let mut ctx = ff6_sim::event_vm::ObjScriptCtx { event_bits: &mut event_bits, rng_state: &mut rng, party_pos };
        actor.exec_script(&rom, &mut ctx)
    };
    // the counter runs down over two updates (obj.asm:4413-4418) ...
    update(&mut actor);
    update(&mut actor);
    assert_eq!(actor.script_wait, 0);
    assert_eq!(actor.jump, 0);
    // ... and the next one starts the jump (`ObjCmd_dc`, obj.asm:4938-4950) and ends the script
    update(&mut actor);
    assert_eq!(actor.jump, 0x0F, "$DC must start a low jump");
    assert!(!actor.is_busy(), "$FF must end the script");

    // 3. Event VM caseword (`+$1EB4`), event variables (`$E8..$EB`), battle flags (`$B7..$B9`), and countdown timer (`$A0`)
    let mut vm = ff6_sim::event_vm::EventVm::new();
    vm.set_battle_flag(12, true);
    assert!(vm.get_battle_flag(12));
    vm.set_battle_flag(12, false);
    assert!(!vm.get_battle_flag(12));

    vm.set_caseword(0x0005);
    assert_eq!(vm.get_caseword(), 0x0005);
    assert!(vm.get_bit(0x01A0));
    assert!(!vm.get_bit(0x01A1));
    assert!(vm.get_bit(0x01A2));

    // Hardware countdown timer ($A0) fires target event PC when frames_left reaches 0
    vm.timers[0] = ff6_sim::event_vm::EventTimer {
        active: true,
        frames_left: 3,
        event_pc: 0x00_0003,
        flags: 0x40,
    };
    let mut timer_dlg = ff6_sim::Dialog::new(&rom);
    for _ in 0..3 {
        let _ = vm.tick(&rom, &mut timer_dlg);
    }
    assert!(!vm.timers[0].active);
    assert!(vm.active, "Expired countdown timer must launch its configured event PC");

    // 4. Real ROM Figaro Castle / Narshe story map triggers execute cleanly without stalling
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    // Load real ROM Figaro Castle interior (map 0x0033 = 51) and verify real triggers/NPCs/exits decode
    engine.field.load_map(&engine.rom, &mut engine.ppu, 51, 16, 20, 0);
    assert!(engine.field.rom_bg1_tiles > 0, "Figaro Castle (map 51) must decode real ROM BG1 tiles");
    assert!(
        !engine.field.short_exits.is_empty() || !engine.field.long_exits.is_empty(),
        "Figaro Castle must decode real ROM exits"
    );
    // Execute a real ROM event script from the first trigger on Narshe / Figaro if present
    if let Some(trig) = engine.field.triggers.first().copied() {
        engine.event_vm.start_event(trig.event_offset as usize);
        for _ in 0..30 {
            let _ = engine.event_vm.tick(&engine.rom, &mut engine.field.dlg);
        }
        assert!(engine.event_vm.executed_ops > 0, "Real ROM Figaro trigger script must execute opcodes");
    }
}

#[test]
fn phase17_dynamic_map_tiles_rom_menu_windows_and_stair_npc_collision() {
    let rom = load_vanilla_rom();

    // 1. Real ROM WindowGfx ($ED/0000) & WindowPal ($ED/1C00) for all 8 selectable FF6 styles
    for style in 0..8usize {
        let win = ff6_rom::field::MenuWindowAssets::decode(&rom, style)
            .expect("WindowGfx/WindowPal must decode from vanilla ROM");
        assert!(
            win.tiles[16].iter().any(|&px| px != 0),
            "Style {style} top-left corner border tile must have non-zero pixels"
        );
        assert!(
            win.palette_rgba.iter().skip(1).any(|&c| c[0] > 0 || c[1] > 0 || c[2] > 0),
            "Style {style} WindowPal must have non-black BGR555 colors"
        );
    }

    // 2. Real ROM TitleOpeningGfx ($D8/F000) LZSS decompression
    let title = ff6_rom::field::TitleOpeningAssets::decode(&rom)
        .expect("TitleOpeningGfx must LZSS-decompress from vanilla ROM");
    assert!(title.raw.len() > 0x8BE0, "Decompressed TitleOpeningGfx must cover flames & logo data");
    assert_eq!(title.flames_gfx_4bpp.len(), 0x0800);
    assert_eq!(title.flames_tilemap.len(), 256);

    // 3. MenuState renders real ROM BG1 beveled window borders & 4x4 wallpaper behind BG3 text & OBJ portraits
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.menu.open_main();
    engine.menu.config.window_color = 0;
    engine.menu.render(
        &mut engine.ppu,
        &mut engine.framebuffer,
        &engine.rom,
        engine.gil,
        &engine.party,
        &engine.inventory,
    );
    // Top-left corner of main party window at (0,0) must be tile 16 | palette 1 (0x0410)
    assert_eq!(engine.ppu.vram[0x5000] & 0x03FF, 16);
    assert_eq!((engine.ppu.vram[0x5000] >> 10) & 7, 1);
    assert_ne!(engine.ppu.tm & ff6_ppu::LAYER_BG1, 0, "Menu must enable BG1 for ROM windows");

    // 4. Dynamic map tile replacement ($73 immediate / $74 deferred + $75 refresh)
    engine.field.load_map(&engine.rom, &mut engine.ppu, 51, 16, 20, 0);
    let w = engine.field.bg1_width_tiles.max(1);
    let orig_tile = engine.field.bg1_layout[20 * w + 16];
    let patched_tile = orig_tile.wrapping_add(1);
    // Deferred ($74): patches layout without refreshing VRAM origin yet
    engine.field.patch_map_tiles(&mut engine.ppu, 0, 16, 20, 1, 1, &[patched_tile], false);
    assert_eq!(engine.field.bg1_layout[20 * w + 16], patched_tile);
    // Refresh ($75): pushes updated metatiles into PPU BG1 VRAM
    engine.field.refresh_bg_tilemaps(&mut engine.ppu);
    assert!(engine.field.last_bg1_origin.is_some());

    // 5. NPC collision blocking & TileProp byte 2 diagonal stair deltas
    if let Some(npc) = engine.field.npcs.first() {
        let (nx, ny) = (npc.x as usize, npc.y as usize);
        assert!(
            !engine.field.is_tile_passable(nx, ny),
            "Active NPC at ({nx},{ny}) must block player passability"
        );
    }
    // Synthesize left-going (hi=1) and right-going (hi=2) stair tile props on metatile 0
    if engine.field.tile_props.len() >= 512 && !engine.field.bg1_layout.is_empty() {
        let mt0 = engine.field.bg1_layout[0] as usize;
        engine.field.tile_props[mt0 + 256] = 0x01; // left-up / right-down
        assert_eq!(engine.field.stair_y_delta(0, 0, -1), -1);
        assert_eq!(engine.field.stair_y_delta(0, 0, 1), 1);
        engine.field.tile_props[mt0 + 256] = 0x02; // right-up / left-down
        assert_eq!(engine.field.stair_y_delta(0, 0, 1), -1);
        assert_eq!(engine.field.stair_y_delta(0, 0, -1), 1);
    }
}

#[test]
fn phase18_bank_c2_unique_commands_formations_and_atb_wait() {
    let rom = load_vanilla_rom();

    // 1. Verify real ROM MonsterControl ($CF/3D00), MonsterSketch ($CF/4300), MonsterRage ($CF/4600),
    //    DanceProp ($CF/FE80), DanceBG ($D1/F9AB), and BattleBGDance ($ED/8E5B)
    let ctrl = ff6_rom::battle::decode_monster_control(&rom, 1).expect("Soldier MonsterControl");
    assert!(ctrl.iter().any(|&a| a != 0xFF), "Soldier must have valid Control attacks");
    let sketch = ff6_rom::battle::decode_monster_sketch(&rom, 1).expect("Soldier MonsterSketch");
    assert_ne!(sketch, [0xFF, 0xFF], "Soldier must have valid Sketch attacks");
    let rage = ff6_rom::battle::decode_monster_rage(&rom, 1).expect("Soldier MonsterRage");
    assert_ne!(rage, [0xFF, 0xFF], "Soldier must have valid Rage attacks");
    let wind_song = ff6_rom::battle::decode_dance_prop(&rom, 0).expect("Wind Song DanceProp");
    assert_eq!(wind_song.len(), 4);
    assert!(wind_song.iter().all(|&a| a != 0xFF), "Wind Song must decode 4 real ROM attack IDs");
    let dance_bg = ff6_rom::battle::decode_dance_bg(&rom, 0).expect("DanceBG");
    let bg_dance = ff6_rom::battle::decode_battle_bg_dance(&rom, dance_bg as usize).expect("BattleBGDance");
    assert_eq!(bg_dance, 0, "Wind Song's Battle BG must map back to Dance 0");

    // 2. Formation types (BackAttack / SideAttack) & Front/Back row visual X offset (+16px)
    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.party[0].back_row = false;
    engine.party[1].back_row = true;
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), false);
    assert!(
        engine.battle.party[1].x - engine.battle.party[0].x >= 24,
        "Back-row party member must render further back via ROM CalcCharXPos"
    );
    let pre_enemy_atb = engine.battle.enemies[0].atb;
    engine.battle.set_formation_type(ff6_sim::battle::FormationType::BackAttack);
    assert!(engine.battle.enemies[0].atb > pre_enemy_atb, "BackAttack must boost enemy ATB");

    // 3. ATB Wait Mode pauses all ATB gauges while inside Magic/Item/Target submenus
    engine.battle.atb_wait_mode = true;
    engine.battle.active_actor_slot = None;
    engine.battle.ui_phase = ff6_sim::battle::BattleUiPhase::MagicSelect;
    let frozen_atb = engine.battle.enemies[0].atb;
    let rules = ff6_sim::rules::VanillaRuleset;
    let idle = ff6_sim::input::InputState::default();
    for _ in 0..15 {
        engine.battle.tick(&engine.rom, &idle, &rules, &mut engine.inventory);
    }
    assert_eq!(
        engine.battle.enemies[0].atb, frozen_atb,
        "ATB Wait Mode must freeze enemy ATB while player is inside MagicSelect submenu"
    );

    // 4. Jump airborne hides sprite, makes unit untargetable, and lands after 90 frames for 1.5x damage
    engine.battle.atb_wait_mode = false;
    engine.battle.ui_phase = ff6_sim::battle::BattleUiPhase::Command;
    engine.battle.party[0].airborne_frames = 3;
    engine.battle.party[0].airborne_target = 0;
    let enemy_hp_before = engine.battle.enemies[0].stats.hp;
    for _ in 0..3 {
        engine.battle.tick(&engine.rom, &idle, &rules, &mut engine.inventory);
    }
    assert_eq!(engine.battle.party[0].airborne_frames, 0);
    assert!(
        engine.battle.enemies[0].stats.hp < enemy_hp_before,
        "Landing Jump must deal damage to target enemy"
    );

    // 5. Rage & Dance auto-turn loops execute real ROM attacks when ATB fills
    engine.battle.anim_vm = Default::default();
    engine.battle.active_actor_slot = None;
    engine.battle.party[0].rage_monster = Some(1);
    engine.battle.party[0].atb = 65536;
    engine.battle.party[1].active_dance = Some(0);
    engine.battle.party[1].atb = 65536;
    engine.battle.tick(&engine.rom, &idle, &rules, &mut engine.inventory);
    assert_eq!(engine.battle.party[0].atb, 0, "Raging unit must auto-execute its turn when ATB fills");
    assert_eq!(engine.battle.party[1].atb, 0, "Dancing unit must auto-execute its turn when ATB fills");
}

#[test]
fn phase19_config_live_wiring_title_opening_and_mode7_airship_wor() {
    let rom = load_vanilla_rom();
    let mut engine = Ff6Engine::new_with_apu(rom, false);

    // 1. TitleOpeningAssets decoded on boot + Title flame animation advances after frame 2
    assert!(
        engine.title_opening_assets.is_some(),
        "TitleOpeningAssets ($D8/F000) must decode on cold boot"
    );
    for _ in 0..20 {
        engine.tick(ff6_sim::input::Joypad::default());
    }
    assert!(
        engine.ppu.bg[1].hofs > 0 && engine.ppu.bg[1].vofs == 0,
        "Title BG2 flames must shimmer horizontally inside the logo stencil without rising above it"
    );

    // 2. Narshe Snowfield Mode 7 Opening Credits activate cleanly after frame 240
    engine.field.mode7_march.active = true;
    engine.field.mode7_march.frame = 205;
    assert_eq!(
        engine.field.mode7_march.opening_credit_line(),
        None,
        "No credit overlay at frame 205 (preserves SNES9x golden keyframe)"
    );
    engine.field.mode7_march.frame = 260;
    assert_eq!(
        engine.field.mode7_march.opening_credit_line(),
        Some("PRODUCER: HIRONOBU SAKAGUCHI")
    );
    engine.field.mode7_march.active = false;

    // 3. Bank $C3 Config live wiring into BattleState (ATB Wait, Battle Speed, Cursor Memory, Window Color)
    engine.menu.config.battle_wait = true;
    engine.menu.config.battle_speed = 6;
    engine.menu.config.cursor_memory = true;
    engine.menu.config.window_color = 3;
    engine.menu.config.msg_speed = 5;
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), false);
    engine.mode = ff6_sim::engine::GameMode::Battle;
    engine.tick(ff6_sim::input::Joypad::default());
    assert!(engine.battle.atb_wait_mode, "Config battle_wait must sync to battle.atb_wait_mode");
    assert_eq!(engine.battle.battle_speed, 6, "Config battle_speed must sync to battle.battle_speed");
    assert!(engine.battle.cursor_memory, "Config cursor_memory must sync to battle.cursor_memory");
    assert_eq!(engine.battle.window_color, 3, "Config window_color must sync to battle.window_color");

    // 4. World Map Mode 7 3D heading rotation, smooth Airship altitude climb, and WoB <-> WoR switching
    engine.mode = ff6_sim::engine::GameMode::Field;
    assert!(engine.enter_world_map(), "Must enter WoB Mode 7 World Map");
    assert_eq!(engine.field.world_map.vehicle_name(), "Foot");
    engine.field.world_map.in_airship = true;
    engine.field.world_map.target_altitude = 32.0;
    engine.field.world_map.altitude = 16.0;
    engine.field.world_map.heading_deg = 45.0;
    assert_eq!(engine.field.world_map.vehicle_name(), "Blackjack");
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    assert_ne!(
        engine.ppu.mode7.b, 0,
        "Mode 7 affine matrix must rotate cleanly when heading_deg = 45"
    );
    let wob_sky = engine.ppu.hdma[0].fixed_color.expect("WoB sky gradient HDMA");

    // Switch seamlessly to World of Ruin -> Falcon airship + crimson-amber WoR sky
    assert!(
        engine.field.world_map.switch_world(&engine.rom, &mut engine.ppu, true),
        "Must switch seamlessly to WoR"
    );
    assert_eq!(engine.field.world_map.vehicle_name(), "Falcon");
    engine.field.render(&engine.rom, &mut engine.ppu, &mut engine.framebuffer, &[]);
    let wor_sky = engine.ppu.hdma[0].fixed_color.expect("WoR sky gradient HDMA");
    assert_ne!(wob_sky, wor_sky, "WoB blue sky and WoR crimson-amber sky must differ");
}
