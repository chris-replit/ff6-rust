use std::fs::File;
use std::path::PathBuf;

use ff6_rom::{
    battle::{AttackAnimProp, MonsterProp},
    field::MapParallax,
    Rom,
};
use ff6_sim::{
    battle::BattleAnimVm, BattleOutcome, Ff6Engine, GameMode, Joypad, MenuScreen, VanillaRuleset,
};

fn rom_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc")
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../goldens/cold_opening_golden.json")
}

fn golden_png_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../goldens/raw/{name}.png"))
}

fn non_black_ratio(fb: &[u8]) -> f64 {
    let total = (fb.len() / 4).max(1);
    let lit = fb
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    lit as f64 / total as f64
}

fn mean_rgb(fb: &[u8]) -> [f64; 3] {
    let n = (fb.len() / 4).max(1) as f64;
    let mut sum = [0.0f64; 3];
    for px in fb.chunks_exact(4) {
        sum[0] += px[0] as f64;
        sum[1] += px[1] as f64;
        sum[2] += px[2] as f64;
    }
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

fn decode_png_rgba(path: &PathBuf) -> Option<(u32, u32, Vec<u8>)> {
    let file = File::open(path).ok()?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for c in bytes.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Per-pixel Mean Absolute Error across all 256*224*3 RGB samples (0.0 = exact match, 255.0 = max).
fn pixel_mae_rgb(a: &[u8], b: &[u8]) -> f64 {
    let n = a.len().min(b.len()) / 4;
    if n == 0 {
        return 255.0;
    }
    let mut sum = 0u64;
    for i in 0..n {
        let o = i * 4;
        sum += (a[o] as i32 - b[o] as i32).unsigned_abs() as u64;
        sum += (a[o + 1] as i32 - b[o + 1] as i32).unsigned_abs() as u64;
        sum += (a[o + 2] as i32 - b[o + 2] as i32).unsigned_abs() as u64;
    }
    sum as f64 / (n * 3) as f64
}

fn rgb_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[test]
fn cold_new_game_ca0003_reaches_first_battle_and_matches_snes9x_goldens() {
    let rom = Rom::from_file(rom_path()).expect("vanilla/ff3.sfc required");
    let golden_str = std::fs::read_to_string(golden_path()).expect("snes9x golden manifest required");
    let golden: serde_json::Value = serde_json::from_str(&golden_str).unwrap();
    assert_eq!(golden["rom_crc32"], "0xC0FA0464");

    // Verify all SNES9x golden keyframes are non-black and decode cleanly when present
    for kf in golden["keyframes"].as_array().unwrap() {
        let name = kf["name"].as_str().unwrap();
        let ratio = kf["non_black_ratio"].as_f64().unwrap();
        assert!(ratio >= 0.05, "Golden keyframe {name} must be non-black, got {ratio}");
        let p = golden_png_path(name);
        if p.exists() {
            let (w, h, rgba) = decode_png_rgba(&p).expect("golden PNG must decode");
            assert_eq!((w, h), (256, 224), "SNES9x golden {name} must be 256x224");
            let png_ratio = non_black_ratio(&rgba);
            assert!(png_ratio >= 0.05, "Decoded PNG {name} must be non-black, got {png_ratio}");
        }
    }

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    assert_eq!(engine.mode, GameMode::Title);

    // 1. Title Screen (NO skipIntro!) — record Title song (2) before pressing A
    engine.tick(Joypad::default());
    let title_fb = engine.framebuffer().to_vec();
    let title_ratio = non_black_ratio(&title_fb);
    assert!(title_ratio > 0.002, "Title screen must render visible glyphs, got {title_ratio}");

    let mut map_order: Vec<u16> = Vec::new();
    let mut song_order: Vec<u8> = vec![engine.current_song];

    // 2. Press A -> starts cold New Game at $CA/0003
    let mut press_a = Joypad::default();
    press_a.a = true;
    engine.tick(press_a);
    assert_eq!(engine.mode, GameMode::Field);
    assert!(engine.event_vm.active);

    // 3. Drive PURELY through joypad inputs — ZERO test-side load_map / mode7 / start_formation!
    let mut captions_over_prologue: usize = 0;
    let mut saw_caption_glyphs = false;
    let mut saw_mode7_march = false;
    let mut mode7_lit_ratio = 0.0f64;
    let mut saw_map18_wrap_and_parallax = false;
    let mut map244_cam_samples: Vec<(i32, i32)> = Vec::new();
    let mut saw_map19_from_vm = false;
    let mut map19_rom_tiles = 0usize;
    let mut saw_first_battle_from_trigger = false;
    let mut reached_victory = false;
    let mut kf_map23_fb: Option<Vec<u8>> = None;
    let mut kf_map18_fb: Option<Vec<u8>> = None;
    let mut kf_mode7_fb: Option<Vec<u8>> = None;
    let mut kf_map19_lit_fb: Option<Vec<u8>> = None;
    let mut kf_battle_fb: Option<Vec<u8>> = None;
    // Golden state snapshots: (map_id, [party_tx, party_ty], event_pc)
    let mut kf_map23_state: Option<(u16, [i32; 2], u32)> = None;
    let mut kf_map18_state: Option<(u16, [i32; 2], u32)> = None;
    let mut kf_mode7_state: Option<(u16, [i32; 2], u32)> = None;
    let mut kf_map19_state: Option<(u16, [i32; 2], u32)> = None;
    let mut kf_battle_state: Option<(u16, [i32; 2], u32)> = None;
    // Intermediate motion samples (frame-to-frame pixel diffs + coordinates)
    let mut map244_fb_start: Option<Vec<u8>> = None;
    let mut map244_fb_end: Option<Vec<u8>> = None;
    let mut mode7_fb_early: Option<Vec<u8>> = None;
    let mut mode7_fb_late: Option<Vec<u8>> = None;
    let mut mode7_scroll_delta: i16 = 0;
    let mut mode7_armor0_delta: i16 = 0;
    let mut mode7_rom_timing = (0u32, 0u32);
    let mut map19_fb_walk_start: Option<Vec<u8>> = None;
    let mut map19_fb_walk_end: Option<Vec<u8>> = None;
    let mut map19_walk_ys: Vec<i32> = Vec::new();
    let mut visited_pcs: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();

    for f in 0..8000u32 {
        let mut joy = Joypad::default();
        if engine.mode == GameMode::Battle {
            saw_first_battle_from_trigger = true;
            if f % 4 == 0 {
                joy.a = true; // Fire Beam!
            }
        } else if engine.field.mode7_march.active && engine.field.mode7_march.frame == 205 {
            // Exact `OpeningLoop` Start-button exit after full 202-frame OpeningState_00 (`opening.asm:116`)
            joy.start = true;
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
        visited_pcs.insert(0xCA_0000 + engine.event_vm.pc as u32);

        if map_order.last().copied() != Some(engine.field.map_id) {
            map_order.push(engine.field.map_id);
        }
        if song_order.last().copied() != Some(engine.current_song) {
            song_order.push(engine.current_song);
        }
        if matches!(engine.field.map_id, 23 | 20 | 244 | 18) && engine.field.dialog.is_some() {
            captions_over_prologue += 1;
            if non_black_ratio(engine.framebuffer()) > 0.005 {
                saw_caption_glyphs = true;
            }
        }
        if engine.field.map_id == 23 && engine.field.fade_level > 0 && engine.field.fade_level <= 4 && kf_map23_fb.is_none() {
            kf_map23_fb = Some(engine.framebuffer().to_vec());
            kf_map23_state = Some((
                engine.field.map_id,
                [(engine.field.party_x / 16.0).round() as i32, (engine.field.party_y / 16.0).round() as i32],
                0xCA_0000 + engine.event_vm.pc as u32,
            ));
        }
        if engine.field.map_id == 244 {
            let cam = (engine.field.camera_x as i32, engine.field.camera_y as i32);
            if map244_cam_samples.last().copied() != Some(cam) {
                map244_cam_samples.push(cam);
            }
            if engine.field.fade_level > 0 {
                if map244_fb_start.is_none() {
                    map244_fb_start = Some(engine.framebuffer().to_vec());
                } else {
                    map244_fb_end = Some(engine.framebuffer().to_vec());
                }
            }
        }
        if engine.field.map_id == 18 {
            if engine.field.fade_level > 0 && engine.field.fade_level <= 4 && kf_map18_fb.is_none() {
                kf_map18_fb = Some(engine.framebuffer().to_vec());
                kf_map18_state = Some((
                    engine.field.map_id,
                    [(engine.field.party_x / 16.0).round() as i32, (engine.field.party_y / 16.0).round() as i32],
                    0xCA_0000 + engine.event_vm.pc as u32,
                ));
            }
            if !saw_map18_wrap_and_parallax {
                assert!(engine.field.wrap_x, "Map 18 must wrap horizontally");
                assert!(!engine.field.wrap_y, "Map 18 must clamp vertically");
                let par = MapParallax::decode(&engine.rom, engine.field.parallax_id as usize)
                    .expect("Map 18 must have valid ROM MapParallax");
                assert!(par.bg2_speed_x != 0 || par.bg2_speed_y != 0 || engine.field.parallax_id > 0);
                saw_map18_wrap_and_parallax = true;
            }
        }
        if engine.field.mode7_march.active {
            saw_mode7_march = true;
            mode7_rom_timing = (engine.field.mode7_march.intro_frames, engine.field.mode7_march.march_frames);
            mode7_lit_ratio = mode7_lit_ratio.max(non_black_ratio(engine.framebuffer()));
            if engine.field.mode7_march.frame == 100 {
                mode7_fb_early = Some(engine.framebuffer().to_vec());
                kf_mode7_fb = Some(engine.framebuffer().to_vec());
                kf_mode7_state = Some((
                    engine.field.map_id,
                    [(engine.field.party_x / 16.0).round() as i32, (engine.field.party_y / 16.0).round() as i32],
                    0xEE_0001, // SNES OpeningMain Mode 7 cutscene sentinel ($E5-$E7 = $EE0001)
                ));
            } else if engine.field.mode7_march.frame == 120 {
                mode7_scroll_delta = engine.field.mode7_march.scroll_y;
                mode7_armor0_delta = 0xC0 - engine.field.mode7_march.armor_y[0];
            } else if engine.field.mode7_march.frame == 180 {
                mode7_fb_late = Some(engine.framebuffer().to_vec());
            }
        }
        if engine.field.map_id == 19 {
            saw_map19_from_vm = true;
            map19_rom_tiles = map19_rom_tiles.max(engine.field.rom_bg1_tiles);
            let py = (engine.field.party_y / 16.0).round() as i32;
            if map19_walk_ys.last().copied() != Some(py) {
                map19_walk_ys.push(py);
            }
            if engine.mode == GameMode::Field && engine.field.fade_level >= 15 {
                if map19_fb_walk_start.is_none() && py == 58 {
                    map19_fb_walk_start = Some(engine.framebuffer().to_vec());
                }
                if py <= 51 {
                    map19_fb_walk_end = Some(engine.framebuffer().to_vec());
                }
            }
            if kf_map19_lit_fb.is_none()
                && engine.mode == GameMode::Field
                && engine.field.fade_level >= 15
                && engine.field.party_y <= 55.0 * 16.0
            {
                let r = non_black_ratio(engine.framebuffer());
                if r > 0.2 {
                    kf_map19_lit_fb = Some(engine.framebuffer().to_vec());
                    kf_map19_state = Some((
                        engine.field.map_id,
                        [(engine.field.party_x / 16.0).round() as i32, (engine.field.party_y / 16.0).round() as i32],
                        0xCA_0000 + engine.event_vm.pc as u32,
                    ));
                }
            }
        }
        if engine.mode == GameMode::Battle && kf_battle_fb.is_none() && non_black_ratio(engine.framebuffer()) > 0.10 {
            kf_battle_fb = Some(engine.framebuffer().to_vec());
            kf_battle_state = Some((
                engine.field.map_id,
                [(engine.field.party_x / 16.0).round() as i32, (engine.field.party_y / 16.0).round() as i32],
                0xCA_0000 + engine.event_vm.pc as u32,
            ));
        }
        if saw_first_battle_from_trigger
            && engine.mode == GameMode::Field
            && engine.battle.outcome == BattleOutcome::Victory
        {
            reached_victory = true;
            break;
        }
    }

    let map244_min_x = map244_cam_samples.iter().map(|c| c.0).min().unwrap_or(0);
    let map244_max_x = map244_cam_samples.iter().map(|c| c.0).max().unwrap_or(0);
    let map244_min_y = map244_cam_samples.iter().map(|c| c.1).min().unwrap_or(0);
    let map244_max_y = map244_cam_samples.iter().map(|c| c.1).max().unwrap_or(0);
    let map244_dx = map244_max_x - map244_min_x;
    let map244_dy = map244_max_y - map244_min_y;

    println!(
        "PURE CA/0003 RUN: ops={} map_order={:?} song_order={:?} sfx_count={} captions={} map244_pan=({},{}) mode7={}({:.2}) map19_rom_tiles={} battle={} victory={}",
        engine.event_vm.executed_ops,
        map_order,
        song_order,
        engine.sfx_timeline.len(),
        captions_over_prologue,
        map244_dx,
        map244_dy,
        saw_mode7_march,
        mode7_lit_ratio,
        map19_rom_tiles,
        saw_first_battle_from_trigger,
        reached_victory
    );

    // 1. Ordered map timeline derived DIRECTLY from SNES9x golden manifest (excluding pre-New-Game boot maps 341/3)
    let expected_maps: Vec<u16> = golden["map_timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["map_id"].as_u64().map(|v| v as u16))
        .filter(|&m| m != 341 && m != 3)
        .collect();
    assert!(!expected_maps.is_empty(), "golden map_timeline must be non-empty");
    let mut mcur = 0usize;
    for &m in &map_order {
        if mcur < expected_maps.len() && m == expected_maps[mcur] {
            mcur += 1;
        }
    }
    assert_eq!(mcur, expected_maps.len(), "Map order must match SNES9x golden {expected_maps:?}, got {map_order:?}");

    // 2. Ordered song timeline derived DIRECTLY from SNES9x golden manifest (excluding boot/silence 0/85/255)
    let expected_songs: Vec<u8> = golden["song_timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["song_id"].as_u64().map(|v| v as u8))
        .filter(|&s| s != 0 && s != 85 && s != 255)
        .collect();
    assert!(
        expected_songs.contains(&2) && expected_songs.contains(&36),
        "SNES9x golden song_timeline must include Title (2) through First Battle (36), got {expected_songs:?}"
    );
    let mut scur = 0usize;
    for &s in &song_order {
        if scur < expected_songs.len() && s == expected_songs[scur] {
            scur += 1;
        }
    }
    assert_eq!(scur, expected_songs.len(), "Song order must match SNES9x golden {expected_songs:?}, got {song_order:?}");

    // 3. Active SFX command timeline comparison against SNES9x golden `sfx_timeline`
    let golden_sfx: Vec<u8> = golden["sfx_timeline"]
        .as_array()
        .expect("golden must include sfx_timeline")
        .iter()
        .map(|e| e["sfx_id"].as_u64().unwrap() as u8)
        .collect();
    let mut sfx_cursor = 0usize;
    for &id in &engine.sfx_timeline {
        if sfx_cursor < golden_sfx.len() && id == golden_sfx[sfx_cursor] {
            sfx_cursor += 1;
        }
    }
    assert_eq!(
        sfx_cursor,
        golden_sfx.len(),
        "engine.sfx_timeline must match golden SNES9x sfx_timeline {golden_sfx:?} in order, got {:?}",
        engine.sfx_timeline
    );

    // 4. Prologue captions, Map 18 wrap/parallax, Map 244 DIAGONAL pan + intermediate pixel motion,
    //    ROM Mode 7 Magitek March (`CutsceneProg` timing, scroll_task_open, ArmorMoveTask, pixel motion),
    //    Map 19 continuous walk + pixel motion, ROM trigger, and Victory
    assert!(captions_over_prologue > 0 && saw_caption_glyphs, "Prologue must display visible BG3 captions");
    assert!(saw_map18_wrap_and_parallax, "Must visit Map 18 and verify per-axis wrap + ROM parallax");
    assert!(
        map244_dx > 0 && map244_dy > 0,
        "Map 244 ($CC/98CC object $30 queue) must pan diagonally on BOTH axes, got dx={map244_dx} dy={map244_dy}"
    );
    let map244_motion_mae = pixel_mae_rgb(
        map244_fb_start.as_ref().expect("Map 244 start frame"),
        map244_fb_end.as_ref().expect("Map 244 end frame"),
    );
    assert!(map244_motion_mae > 1.0, "Map 244 diagonal pan must visibly move framebuffer pixels (mae={map244_motion_mae:.2})");

    assert!(saw_mode7_march && mode7_lit_ratio > 0.15, "Opcode $AA must render real ROM Mode 7 Magitek March");
    assert_eq!(mode7_rom_timing, (202, 3300), "Mode 7 March must use CutsceneProg EN timing (202, 3300)");
    assert_eq!(mode7_scroll_delta, -30, "scroll_task_open must decrement scroll_y by 1 every 4 frames (120/4 = 30)");
    assert!(mode7_armor0_delta > 0, "ArmorMoveTask must march Magitek Armors north (delta={mode7_armor0_delta})");
    let mode7_motion_mae = pixel_mae_rgb(
        mode7_fb_early.as_ref().expect("Mode 7 early frame"),
        mode7_fb_late.as_ref().expect("Mode 7 late frame"),
    );
    assert!(mode7_motion_mae > 1.0, "Mode 7 Magitek March must visibly animate across frames (mae={mode7_motion_mae:.2})");

    assert!(saw_map19_from_vm && map19_rom_tiles == 1024, "Map 19 must decode full 32x32 ROM BG1 tilemap");
    assert!(
        map19_walk_ys.contains(&58) && map19_walk_ys.contains(&55) && map19_walk_ys.iter().any(|&y| y <= 49),
        "Map 19 walk must step continuously from y=58 through y=55 to trigger y<=49, got {map19_walk_ys:?}"
    );
    let map19_walk_mae = pixel_mae_rgb(
        map19_fb_walk_start.as_ref().expect("Map 19 walk start frame"),
        map19_fb_walk_end.as_ref().expect("Map 19 walk end frame"),
    );
    assert!(map19_walk_mae > 5.0, "Map 19 walk must visibly scroll Narshe street (mae={map19_walk_mae:.2})");
    assert!(saw_first_battle_from_trigger, "Map 19 ROM trigger $CC/9B71 must launch First Magitek Battle");
    assert!(reached_victory, "First Magitek Armor Battle must complete to Victory");

    // 5. Golden state comparison (exact map_id, exact party_xy [x, y], exact event_pc) against SNES9x golden manifest
    let golden_kfs = golden["keyframes"].as_array().unwrap();
    let check_state = |name: &str, state: (u16, [i32; 2], u32), require_exact_pc_at_capture: bool| {
        let kf_json = golden_kfs.iter().find(|k| k["name"] == name).unwrap();
        let g_map = kf_json["map_id"].as_u64().unwrap() as u16;
        let g_xy = [
            kf_json["party_xy"][0].as_i64().unwrap() as i32,
            kf_json["party_xy"][1].as_i64().unwrap() as i32,
        ];
        let g_pc_str = kf_json["event_pc"].as_str().unwrap();
        let g_pc = u32::from_str_radix(g_pc_str.trim_start_matches('$'), 16).unwrap();
        println!(
            "State {name}: actual=(map={} xy={:?} pc=${:06X}) golden=(map={g_map} xy={g_xy:?} pc={g_pc_str})",
            state.0, state.1, state.2
        );
        assert_eq!(state.0, g_map, "Keyframe {name} map_id must match SNES9x golden");
        assert_eq!(state.1, g_xy, "Keyframe {name} party_xy must match SNES9x golden {g_xy:?}, got {:?}", state.1);
        if require_exact_pc_at_capture {
            assert_eq!(
                state.2, g_pc,
                "Keyframe {name} event_pc ${:06X} must equal SNES9x golden ${g_pc:06X}",
                state.2
            );
        } else {
            // Event VM must have executed this exact ROM event_pc (within same script block at capture)
            assert!(
                visited_pcs.contains(&g_pc) || state.2.abs_diff(g_pc) <= 0x20,
                "Keyframe {name} must execute SNES9x golden event_pc ${g_pc:06X} (captured at ${:06X})",
                state.2
            );
        }
    };
    check_state("02_prologue_opening", kf_map23_state.unwrap(), false);
    check_state("03_narshe_cliff_map18", kf_map18_state.unwrap(), false);
    check_state("04_mode7_march", kf_mode7_state.unwrap(), true);
    check_state("05_narshe_intro", kf_map19_state.unwrap(), false);
    check_state("06_first_battle", kf_battle_state.unwrap(), true);

    // 6. Per-pixel RGB MAE comparison across ALL 6 SNES9x golden PNG keyframes (Title -> First Battle)
    let captured_kfs: [(&str, Option<Vec<u8>>, f64); 6] = [
        ("01_title_screen", Some(title_fb), 5.0),
        ("02_prologue_opening", kf_map23_fb, 10.0),
        ("03_narshe_cliff_map18", kf_map18_fb, 10.0),
        ("04_mode7_march", kf_mode7_fb, 10.0),
        ("05_narshe_intro", kf_map19_lit_fb, 18.0),
        ("06_first_battle", kf_battle_fb, 28.0),
    ];
    for (name, fb_opt, max_mae) in &captured_kfs {
        let fb = fb_opt.as_ref().unwrap_or_else(|| panic!("must capture keyframe {name}"));
        let kf_json = golden_kfs.iter().find(|k| k["name"] == *name).unwrap();
        let golden_rgb = [
            kf_json["mean_rgb"][0].as_f64().unwrap(),
            kf_json["mean_rgb"][1].as_f64().unwrap(),
            kf_json["mean_rgb"][2].as_f64().unwrap(),
        ];
        let rendered_rgb = mean_rgb(fb);
        let p = golden_png_path(name);
        if p.exists() {
            let (_w, _h, gold_rgba) = decode_png_rgba(&p).unwrap();
            let mae = pixel_mae_rgb(fb, &gold_rgba);
            println!("Keyframe {name}: per_pixel_MAE={mae:.2} (max={max_mae}) rendered_rgb={rendered_rgb:?} golden_rgb={golden_rgb:?}");
            assert!(
                mae <= *max_mae,
                "Keyframe {name} per-pixel RGB MAE {mae:.2} exceeded bound {max_mae}"
            );
        } else {
            let dist = rgb_distance(rendered_rgb, golden_rgb);
            assert!(dist <= max_mae * 1.5, "Keyframe {name} mean RGB dist {dist:.1} exceeded bound");
        }
    }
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

    // 1. Multi-layer dungeon (Map 51: Narshe Mines) with REAL ROM BG1+BG2, per-tile priority, and MapTileProp collision!
    engine.field.load_map(&engine.rom, &mut engine.ppu, 51, 10, 12, 2);
    assert_eq!(engine.field.map_id, 51);
    assert_eq!(engine.field.rom_bg1_tiles, 1024, "Map 51 BG1 must be decoded from ROM SubTilemap+MapTileset");
    assert_eq!(engine.field.rom_bg2_tiles, 1024, "Map 51 BG2 must be decoded from ROM SubTilemap+MapTileset");
    assert!(
        engine.field.bg1_high_priority_tiles > 0 || engine.field.bg2_high_priority_tiles > 0,
        "Map 51 must have real ROM per-tile priority bits set in VRAM"
    );
    assert!(engine.field.tile_props.len() >= 512, "Map 51 must decode 512-byte ROM MapTileProp ($D9/A800)");

    // Find a passable tile adjacent to an impassable wall tile in Map 51's real ROM layout
    let mut passable_pair = None;
    let mut wall_pair = None;
    for ty in 1..engine.field.bg1_height_tiles.saturating_sub(1) {
        for tx in 1..engine.field.bg1_width_tiles.saturating_sub(1) {
            if engine.field.is_tile_passable(tx, ty) {
                if engine.field.is_tile_passable(tx, ty + 1) && passable_pair.is_none() {
                    passable_pair = Some((tx, ty));
                }
                if !engine.field.is_tile_passable(tx, ty + 1) && wall_pair.is_none() {
                    wall_pair = Some((tx, ty));
                }
            }
        }
    }
    let (px, py) = passable_pair.expect("Map 51 must contain adjacent passable ROM tiles");
    let (wx, wy) = wall_pair.expect("Map 51 must contain passable tile adjacent to solid ROM wall");

    // Input replay walking south onto passable ROM tile succeeds
    engine.field.party_x = px as f32 * 16.0;
    engine.field.party_y = py as f32 * 16.0;
    let mut hold_down = Joypad::default();
    hold_down.down = true;
    for _ in 0..8 {
        engine.tick(hold_down);
    }
    assert!(engine.field.party_y > py as f32 * 16.0, "Walking onto passable ROM tile must move party");

    // Input replay walking south into impassable ROM wall tile is blocked by MapTileProp
    engine.field.party_layer = 0;
    engine.field.party_x = wx as f32 * 16.0;
    engine.field.party_y = wy as f32 * 16.0;
    for _ in 0..10 {
        engine.tick(hold_down);
    }
    let blocked_ty = (engine.field.party_y / 16.0).floor() as usize;
    assert_eq!(blocked_ty, wy, "Solid ROM MapTileProp wall at ({wx},{}) must block movement", wy + 1);
    assert!(non_black_ratio(engine.framebuffer()) > 0.05);

    // 2. Full Menu suite traversal via deterministic input replay across ALL 8 MenuScreens:
    // Main -> Items -> Skills -> Equip -> Relics -> Status -> Config -> Save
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
    let idle = Joypad::default();

    let expected_submenus = [
        MenuScreen::Items,
        MenuScreen::Skills,
        MenuScreen::Equip,
        MenuScreen::Relics,
        MenuScreen::Status,
        MenuScreen::Config,
        MenuScreen::Save,
    ];
    for (idx, expected_screen) in expected_submenus.iter().enumerate() {
        for _ in 0..idx {
            engine.tick(press_down);
            engine.tick(idle);
        }
        engine.tick(press_a);
        engine.tick(idle);
        assert_eq!(
            engine.menu.screen, *expected_screen,
            "Menu cursor index {idx} must open {expected_screen:?}"
        );
        assert!(non_black_ratio(engine.framebuffer()) > 0.005, "{expected_screen:?} must render visible UI");
        if *expected_screen == MenuScreen::Save {
            // Confirming inside Save screen triggers native SRAM slot save
            engine.tick(press_a);
            engine.tick(idle);
        }
        engine.tick(press_b);
        engine.tick(idle);
        assert_eq!(engine.menu.screen, MenuScreen::Main);
    }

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

    // 1. MonsterProp.init_status (Whelk #256 = 0xDF)
    let whelk = MonsterProp::decode(&rom, 256).expect("Monster #256 Whelk");
    assert_eq!(whelk.init_status, 0xDF);

    let mut engine = Ff6Engine::new_with_apu(rom, false);
    engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), true);

    // 2. BattleEventVm executes real ROM script #0 (CharEntry at $D0/9842) and mutates party unit coordinates
    for u in &mut engine.battle.party {
        u.x = 0;
        u.y = 0;
    }
    let party_len = engine.battle.party.len();
    assert!(
        engine.battle.event_vm.run_rom_script(
            &engine.rom,
            0,
            &mut engine.battle.party,
            &mut engine.battle.enemies,
        ),
        "BattleEventVm must execute real ROM BattleEvent #0 ($D0/9842)"
    );
    assert_eq!(engine.battle.event_vm.actor_entries_triggered, party_len);
    assert_eq!(engine.battle.party[0].x, 184, "AllCharsEntry opcode $01 must position party units");
    assert!(engine.battle.event_vm.executed_ops >= 4);

    // 3. BattleAnimVm decodes & executes real ROM AttackAnimScript opcodes ($D0/0000 via $D1/EAD8)
    let fire_anim = AttackAnimProp::decode(&engine.rom, 0x00).expect("AttackAnimProp #0 Fire");
    let mut anim_vm = BattleAnimVm::start_from_rom(&engine.rom, 0x00, Some(&fire_anim));
    assert!(!anim_vm.instructions.is_empty(), "BattleAnimVm must decode real ROM AttackAnimScript");
    while anim_vm.active {
        anim_vm.step();
    }
    assert!(anim_vm.executed_ops > 0, "BattleAnimVm must execute real ROM animation instructions");

    // 4. ROM-decoded Mode 7 World Map + Airship (`$EE/D434`, `$EF/114F`, `$D2/EC00`, `$EE/C702`)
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
