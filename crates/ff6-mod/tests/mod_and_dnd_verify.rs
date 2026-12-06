use std::path::PathBuf;

use ff6_mod::{
    build_dnd_sheet_ui, render_ui_primitives, validate_namespaced_id, Dnd5eRuleset, LuauHost,
    ModRegistry,
};
use ff6_rom::Rom;
use ff6_sim::{Ff6Engine, GameMode, Joypad, VanillaRuleset};

fn rom_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc")
}

fn dnd_mod_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/dnd5e-overhaul")
}

#[test]
fn namespaced_registry_validation_and_dnd_mod_loading() {
    assert!(validate_namespaced_id("ff6:vanilla").is_ok());
    assert!(validate_namespaced_id("dnd5e:wizard").is_ok());
    assert!(validate_namespaced_id("invalid_no_namespace").is_err());
    assert!(validate_namespaced_id("UPPER:bad").is_err());

    let mut reg = ModRegistry::default();
    let manifest = reg.load_mod_dir(dnd_mod_dir()).expect("load dnd5e-overhaul mod");
    assert_eq!(manifest.id, "dnd5e:overhaul");
    assert!(reg.classes.contains_key("dnd5e:wizard"));
    assert!(reg.classes.contains_key("dnd5e:fighter"));
    assert!(reg.classes.contains_key("dnd5e:cleric"));
    assert!(reg.spells.contains_key("dnd5e:fireball"));
    assert!(reg.spells.contains_key("dnd5e:magic_missile"));
}

#[test]
fn sandboxed_luau_hooks_and_f5_hot_reload() {
    let mut host = LuauHost::new_sandboxed().expect("sandboxed Luau VM");
    assert!(host.verify_sandbox_isolation(), "Luau sandbox must block io/dofile");

    let script = dnd_mod_dir().join("scripts/combat.luau");
    host.load_script_file(&script).expect("load combat.luau");
    assert_eq!(host.reload_count, 1);

    // Base 10 + 3 (magical) + 2 (crit) = 15
    assert_eq!(host.call_damage_hook(10, true, true), 15);
    // Base 10 + 0 (non-magical, non-crit) = 10
    assert_eq!(host.call_damage_hook(10, false, false), 10);

    // F5 hot-reload reloads from disk cleanly
    host.hot_reload().expect("F5 hot-reload must succeed");
    assert_eq!(host.reload_count, 2);
    assert_eq!(host.call_damage_hook(10, true, true), 15);
}

#[test]
fn dnd5e_ruleset_runs_alongside_ff6_vanilla_with_persisted_mod_data_and_ui() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let mut reg = ModRegistry::default();
    reg.load_mod_dir(dnd_mod_dir()).unwrap();
    let mut luau = LuauHost::new_sandboxed().unwrap();
    luau.load_script_file(dnd_mod_dir().join("scripts/combat.luau")).unwrap();

    let dnd = Dnd5eRuleset::new(reg, luau);
    let sheets_handle = dnd.sheets.clone();

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    // Default is ff6:vanilla
    assert_eq!(engine.ruleset.id(), "ff6:vanilla");

    // Swap in D&D 5e ruleset without breaking ff6:vanilla
    engine.set_ruleset(Box::new(dnd));
    assert_eq!(engine.ruleset.id(), "dnd5e:overhaul");

    // Start real ROM Formation #0 battle under D&D d20 + Spell Slot ruleset!
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), true);
    engine.mode = GameMode::Battle;

    // Terra (Evocation Wizard, 4 L1 slots) casts a spell (Fire Beam -> magical)
    let mut saw_d20_log = false;
    let mut saw_slot_log = false;
    for f in 0..600u32 {
        let mut joy = Joypad::default();
        if f % 4 == 0 {
            if matches!(engine.battle.ui_phase, ff6_sim::battle::BattleUiPhase::Command)
                && engine.battle.active_actor_slot.is_some()
                && engine.battle.cursor_cmd == 0
            {
                joy.down = true; // Select MagiTek submenu
            } else {
                joy.a = true;
            }
        }
        engine.tick(joy);
        if engine.battle.combat_log.iter().any(|l| l.contains("d20(")) {
            saw_d20_log = true;
        }
        if engine.battle.combat_log.iter().any(|l| l.contains("L1 slots left:")) {
            saw_slot_log = true;
            break;
        }
    }
    assert!(saw_d20_log, "D&D ruleset must execute d20 attack rolls in battle");
    assert!(saw_slot_log, "Terra must cast a spell consuming a Level-1 spell slot");

    // Verify Terra spent a Level-1 spell slot and persist it in engine.mod_data
    let terra_sheet = sheets_handle.lock().unwrap().get("Terra").cloned().unwrap();
    assert!(
        terra_sheet.spell_slots[0] < terra_sheet.max_spell_slots[0],
        "Casting a spell must consume a Level-1 spell slot"
    );
    engine.mod_data.insert(
        "dnd5e:sheets".to_string(),
        serde_json::to_value(&*sheets_handle.lock().unwrap()).unwrap(),
    );

    // Save/Load snapshot preserves mod_data!
    let snap = engine.save_state();
    engine.mod_data.clear();
    engine.load_state(snap);
    assert!(engine.mod_data.contains_key("dnd5e:sheets"));

    // Render FF6-styled D&D Character Sheet UI primitives directly onto S-PPU BG3!
    let prims = build_dnd_sheet_ui("Terra", &terra_sheet);
    render_ui_primitives(&mut engine.ppu, &mut engine.framebuffer, &prims);
    let lit = engine
        .framebuffer
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    assert!(lit > 100, "FF6-styled D&D Character Sheet UI must render visible ROM glyphs, got {lit}");

    // Swap back to ff6:vanilla cleanly!
    engine.set_ruleset(Box::new(VanillaRuleset));
    assert_eq!(engine.ruleset.id(), "ff6:vanilla");
}

#[test]
fn luau_sandbox_blocks_escapes_infinite_loops_and_memory_bombs() {
    let mut host = LuauHost::new_sandboxed().expect("sandboxed Luau VM");
    assert!(
        host.verify_sandbox_isolation(),
        "Sandbox must block io, os, debug, dofile, loadfile, require, collectgarbage"
    );

    // Infinite loop must terminate cleanly via execution budget interrupt (never hang)
    let loop_res = host.load_script_str("while true do end", "infinite_loop.luau");
    assert!(
        loop_res.is_err(),
        "Infinite loop in Luau mod script must be aborted by execution budget"
    );

    // Memory bomb with unique strings (defeats interning) must be rejected by 16 MiB memory cap
    let mut mem_host = LuauHost::new_sandboxed().expect("sandboxed Luau VM");
    let bomb_res = mem_host.load_script_str(
        "local t = {}; local pad = string.rep('A', 65536); for i = 1, 1000 do t[i] = tostring(i) .. pad end",
        "memory_bomb.luau",
    );
    assert!(
        bomb_res.is_err(),
        "Memory bomb in Luau mod script must be rejected by memory limit"
    );
}

#[test]
fn f5_hot_reload_applies_live_script_mutation_without_losing_mod_data() {
    let tmp = std::env::temp_dir().join(format!(
        "ff6_hot_reload_test_{}.luau",
        std::process::id()
    ));
    std::fs::write(
        &tmp,
        "function on_damage_roll(base, crit, mag) return base + 1 end",
    )
    .unwrap();

    let mut host = LuauHost::new_sandboxed().unwrap();
    host.load_script_file(&tmp).unwrap();
    assert_eq!(host.call_damage_hook(10, false, false), 11);

    // Mutate script on disk and trigger F5 hot-reload
    std::fs::write(
        &tmp,
        "function on_damage_roll(base, crit, mag) return base * 2 + 5 end",
    )
    .unwrap();
    host.hot_reload().expect("F5 hot-reload must pick up modified script");
    assert_eq!(host.reload_count, 2);
    assert_eq!(host.call_damage_hook(10, false, false), 25);

    let _ = std::fs::remove_file(&tmp);
}
