//! Reference-comparison driver: plays `tools/ref/scenes.json` on this engine with joypad input
//! only, and dumps a frame + state record per capture for `tools/ref/compare.py`.
//!
//! The same script is played on the real game by `tools/ref/capture_ref.py`. The step format and
//! the probe fields are defined there (`script.py`, `ff6_probe.py`); this file must stay in step
//! with them. Nothing here may set engine state directly — it only presses buttons and reads.

use std::collections::HashMap;
use std::path::Path;

use ff6_sim::battle::BattleUiPhase;
use ff6_sim::{Ff6Engine, GameMode, Joypad, MenuScreen};
use serde_json::{json, Value};

fn joypad(hold: &[String]) -> Joypad {
    let mut j = Joypad::default();
    for b in hold {
        match b.as_str() {
            "A" => j.a = true,
            "B" => j.b = true,
            "X" => j.x = true,
            "Y" => j.y = true,
            "L" => j.l = true,
            "R" => j.r = true,
            "START" => j.start = true,
            "SELECT" => j.select = true,
            "UP" => j.up = true,
            "DOWN" => j.down = true,
            "LEFT" => j.left = true,
            "RIGHT" => j.right = true,
            other => panic!("unknown button {other}"),
        }
    }
    j
}

/// Neutral probe record; field-for-field the same as `ff6_probe.probe` on the reference side.
pub fn probe(e: &Ff6Engine) -> Value {
    let module = match e.mode {
        GameMode::Title => "cutscene",
        GameMode::Field if e.field.mode7_march.active => "cutscene",
        GameMode::Field if e.field.world_map.active => "world",
        GameMode::Field => "field",
        GameMode::Battle => "battle",
        GameMode::Menu => "menu",
    };
    let mut p = json!({
        "module": module,
        "map": e.field.map_id,
        "song": e.current_song,
        "dialog_id": -1, "dialog_wait": false, "dialog_progress": -1,
        "player_control": false,
        "battle_ui": "none", "battle_actor": -1,
        "menu_state": "none", "menu_cursor": -1,
    });
    match module {
        "field" => {
            // Same variables `ff6_probe.probe` reads: `$0568`, `$BA`, `$D0`, `$D3`, `$C9`, `$CF`.
            let d = &e.field.dlg;
            if d.flags != 0 || d.window != 0 {
                p["dialog_id"] = json!(d.index);
                p["dialog_wait"] = json!(d.key_state == 1);
                p["dialog_progress"] = json!((d.text_ptr & 0xFFFF) * 256 + d.buf_pos as u32);
            }
            p["player_control"] = json!(
                (!e.event_vm.active || e.event_vm.user_controlled) && d.flags == 0 && e.field.fade_level >= 15
            );
        }
        "battle" => {
            if let Some(slot) = e.battle.active_actor_slot {
                let ui = match &e.battle.ui_phase {
                    BattleUiPhase::Command => "command".to_string(),
                    BattleUiPhase::TargetSelect { .. } => "target".to_string(),
                    BattleUiPhase::MagicSelect => "magic".to_string(),
                    BattleUiPhase::ItemSelect => "item".to_string(),
                    BattleUiPhase::SpecialSelect { cmd_id: 0x1D } => "magitek".to_string(),
                    other => format!("{other:?}"),
                };
                p["battle_ui"] = json!(ui);
                p["battle_actor"] = json!(slot);
            }
        }
        "menu" => {
            let st = match e.menu.screen {
                MenuScreen::Main => "main",
                MenuScreen::Items => "item_list",
                MenuScreen::Skills => "skills",
                MenuScreen::Equip => "equip",
                MenuScreen::Relics => "relic",
                MenuScreen::Status => "status",
                MenuScreen::Config => "config",
                MenuScreen::Save => "save",
                MenuScreen::Shop { .. } => "shop",
            };
            p["menu_state"] = json!(st);
            p["menu_cursor"] = json!(e.menu.cursor);
        }
        _ => {}
    }
    p
}

/// Game state record; same shape as `ff6_probe.game_state`. `null` = this engine has no such value.
pub fn game_state(e: &Ff6Engine) -> Value {
    let opt = |v: Option<u8>| v.unwrap_or(0xFF);
    let party: Vec<Value> = e
        .party
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let lo = e.menu.loadouts.get(i);
            json!({
                "slot": c.char_id,
                "order": i,
                "back_row": c.back_row,
                "actor": Value::Null,
                "name": c.name,
                "level": c.level,
                "hp": c.hp, "max_hp": c.max_hp,
                "mp": c.mp, "max_mp": c.max_mp,
                "exp": c.exp,
                "status": Value::Null,
                "commands": c.battle_cmds,
                "vigor": c.vigor, "speed": c.speed, "stamina": c.stamina, "mag_pwr": c.mag_pwr,
                "esper": opt(c.esper),
                "weapon": lo.map(|l| opt(l.r_hand)), "shield": lo.map(|l| opt(l.l_hand)),
                "helmet": lo.map(|l| opt(l.helmet)), "armor": lo.map(|l| opt(l.armor)),
                "relics": lo.map(|l| vec![opt(l.relic1), opt(l.relic2)]),
            })
        })
        .collect();
    let secs = e.menu.play_frames / 60;
    json!({
        "map": e.field.map_id,
        "gil": e.gil,
        "game_time": [secs / 3600, (secs / 60) % 60, secs % 60],
        "steps": e.steps,
        "party": party,
        "items": e.inventory.iter().filter(|(_, q)| *q > 0).map(|(i, q)| json!([i, q])).collect::<Vec<_>>(),
    })
}

/// Same shape as `ff6_probe.field_state`.
pub fn field_state(e: &Ff6Engine) -> Value {
    let f = &e.field;
    json!({
        // The game's $5C/$60 and $64/$68.
        "bg1_scroll": [f.camera_x.floor() as i32, f.camera_y.floor() as i32],
        "bg2_scroll": [f.bg2_scroll().0, f.bg2_scroll().1],
        "player_px": [f.party_x as i32, f.party_y as i32],
        "player_tile": [(f.party_x / 16.0).floor() as i32, (f.party_y / 16.0).floor() as i32],
        "dialog": {
            "window": f.dlg.window,
            "open_step": f.dlg.open_step,
            "window_y": f.dlg.window_y,
            "text_only": f.dlg.text_only,
            "flags": f.dlg.flags,
            "pause": f.dlg.pause,
            "key_timer": f.dlg.key_timer,
            "text_x": f.dlg.text_x,
            "tile_ptr": f.dlg.tile_ptr,
            "text_ptr": f.dlg.text_ptr,
            "buf_pos": f.dlg.buf_pos,
            "clear_region": f.dlg.clear_region,
            "key_state": f.dlg.key_state,
            "choice": f.dlg.choice,
            "num_choices": f.dlg.num_choices,
        },
        // `$E5`, `$E3`, `$E1`, `$E8`, `$0798`, `$47`
        "event": {
            "pc": e.event_vm.pc_address(),
            "pause": e.event_vm.wait_frames,
            "wait": e.event_vm.wait,
            "stack": e.event_vm.sp * 3,
            "sort_wait": e.event_vm.sort_wait as u8,
            "counter": e.event_vm.counter,
        },
        // `$4A`, `$4C`
        "fade": {"ctrl": e.event_vm.fade_ctrl, "level": e.event_vm.brightness},
        // The active object list `$0803` in update order, with `$086A` / `$086D` and whether
        // the movement type `$087C & $0F` is 1 (object script).
        "objects": e.event_vm.obj_list.iter().map(|&id| {
            let a = &e.event_vm.actors[id as usize];
            json!({"id": id, "x": (a.x.floor() as i32 & 0xFFFF), "y": (a.y.floor() as i32 & 0xFFFF), "script": a.scripted})
        }).collect::<Vec<_>>(),
    })
}

/// Same shape as `ff6_probe.battle_state`.
pub fn battle_state(e: &Ff6Engine) -> Value {
    let mut slots = Vec::new();
    for s in 0..4usize {
        match e.battle.party.get(s) {
            Some(u) => slots.push(json!({
                "slot": s,
                "commands": e.battle.displayed_commands(s),
                "command_flags": Value::Null,
                "hp": u.stats.hp, "max_hp": u.stats.max_hp,
            })),
            None => slots.push(json!({
                "slot": s, "commands": [255, 255, 255, 255], "command_flags": Value::Null, "hp": 0, "max_hp": 0,
            })),
        }
    }
    json!({ "slots": slots })
}

fn sprites(e: &Ff6Engine) -> Vec<Value> {
    e.ppu
        .oam
        .iter()
        .enumerate()
        .filter(|(_, o)| o.visible)
        .map(|(i, o)| {
            json!({"i": i, "x": o.x, "y": o.y, "tile": o.tile, "pal": o.palette, "prio": o.priority,
                   "hflip": o.hflip, "vflip": o.vflip, "large": o.large})
        })
        .collect()
}

#[derive(Default)]
struct Tracker {
    dialog_page: i64,
    last_dialog: i64,
    last_wait: bool,
    stable: HashMap<String, (Value, u32)>,
}

impl Tracker {
    fn update(&mut self, mut p: Value) -> Value {
        let id = p["dialog_id"].as_i64().unwrap_or(-1);
        let wait = p["dialog_wait"].as_bool().unwrap_or(false);
        if id != self.last_dialog {
            self.dialog_page = 0;
            self.last_dialog = id;
            self.last_wait = false;
        }
        if wait && !self.last_wait {
            self.dialog_page += 1;
        }
        self.last_wait = wait;
        p["dialog_page"] = json!(self.dialog_page);
        for (k, v) in p.as_object().unwrap() {
            let n = match self.stable.get(k) {
                Some((prev, n)) if prev == v => n + 1,
                _ => 1,
            };
            self.stable.insert(k.clone(), (v.clone(), n));
        }
        p
    }

    fn check(&self, cond: &Value, p: &Value) -> bool {
        cond.as_array().unwrap().iter().all(|c| {
            let field = c[0].as_str().unwrap();
            let op = c[1].as_str().unwrap();
            let want = &c[2];
            let have = &p[field];
            match op {
                "==" => have == want,
                "!=" => have != want,
                ">=" => have.as_i64().zip(want.as_i64()).map_or(false, |(a, b)| a >= b),
                "<=" => have.as_i64().zip(want.as_i64()).map_or(false, |(a, b)| a <= b),
                "stable" => self.stable.get(field).map_or(0, |s| s.1) as u64 >= want.as_u64().unwrap(),
                other => panic!("unknown op {other}"),
            }
        })
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

/// `trace`: write the field state of every frame to this file, one JSON object per line (a
/// diagnostic; `capture_ref.py --trace` writes the same record).
pub fn run(engine: &mut Ff6Engine, script: &Path, out: &Path, trace: Option<&Path>) -> Result<(), String> {
    use std::io::Write;
    let mut trace = match trace {
        Some(t) => Some(std::io::BufWriter::new(std::fs::File::create(t).map_err(|e| format!("{}: {e}", t.display()))?)),
        None => None,
    };
    let text = std::fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let steps = doc["steps"].as_array().ok_or("script has no steps")?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;

    let mut tracker = Tracker::default();
    let mut frame: u64 = 0;
    let mut p = Value::Null;
    // Steps this engine could not satisfy. The run carries on so later scenes still get a
    // capture, but every capture records which steps had already failed before it.
    let mut diverged: Vec<Value> = Vec::new();
    let mut captured: Vec<String> = Vec::new();

    let mut step = |engine: &mut Ff6Engine, tracker: &mut Tracker, hold: &[String], frame: &mut u64| -> Value {
        engine.tick(joypad(hold));
        *frame += 1;
        let p = tracker.update(probe(engine));
        if let Some(t) = trace.as_mut() {
            let mut rec = json!({"frame": *frame, "module": p["module"], "map": p["map"], "dialog_id": p["dialog_id"]});
            if p["module"] == "field" {
                rec["field"] = field_state(engine);
            }
            writeln!(t, "{rec}").expect("write trace");
        }
        p
    };

    for (idx, s) in steps.iter().enumerate() {
        if let Some(n) = s.get("run").and_then(Value::as_u64) {
            let hold = strings(&s["hold"]);
            for _ in 0..n {
                p = step(engine, &mut tracker, &hold, &mut frame);
            }
        } else if let Some(cond) = s.get("until") {
            let need = s.get("for").and_then(Value::as_u64).unwrap_or(1);
            let timeout = s.get("timeout").and_then(Value::as_u64).unwrap_or(6000);
            let base = strings(&s["hold"]);
            let tap = s.get("tap");
            let mut streak = 0;
            let mut ok = false;
            for n in 0..timeout {
                let mut hold = base.clone();
                if let Some(t) = tap {
                    let every = t["every"].as_u64().unwrap();
                    let frames = t.get("frames").and_then(Value::as_u64).unwrap_or(6);
                    if n % every < frames {
                        hold.push(t["button"].as_str().unwrap().to_string());
                    }
                }
                p = step(engine, &mut tracker, &hold, &mut frame);
                streak = if tracker.check(cond, &p) { streak + 1 } else { 0 };
                if streak >= need {
                    ok = true;
                    break;
                }
            }
            if !ok {
                eprintln!("step {idx} NOT REACHED after {timeout} frames: {s}\n  last probe: {p}");
                diverged.push(json!({"step": idx, "wanted": s, "last_probe": p}));
            }
        } else if let Some(b) = s.get("tap").and_then(Value::as_str) {
            let hold = vec![b.to_string()];
            for _ in 0..s.get("frames").and_then(Value::as_u64).unwrap_or(6) {
                p = step(engine, &mut tracker, &hold, &mut frame);
            }
            for _ in 0..s.get("then").and_then(Value::as_u64).unwrap_or(0) {
                p = step(engine, &mut tracker, &[], &mut frame);
            }
        } else if let Some(name) = s.get("capture").and_then(Value::as_str) {
            crate::write_png(&out.join(format!("{name}.png")), engine.framebuffer())?;
            let mut rec = json!({
                "name": name,
                "kind": s.get("kind").and_then(Value::as_str).unwrap_or("still"),
                "frame": frame,
                "probe": p,
                "state": game_state(engine),
                "cgram": engine.ppu.cgram.to_vec(),
                "sprites": sprites(engine),
                "diverged_before": diverged,
            });
            if p["module"] == "field" {
                rec["field"] = field_state(engine);
            }
            if engine.mode == GameMode::Battle {
                rec["battle"] = battle_state(engine);
            }
            std::fs::write(out.join(format!("{name}.json")), serde_json::to_string_pretty(&rec).unwrap())
                .map_err(|e| e.to_string())?;
            println!(
                "captured {name:32} frame={frame:6} module={} map={} unreached_steps_so_far={}",
                p["module"].as_str().unwrap_or("?"),
                p["map"],
                diverged.len()
            );
            captured.push(name.to_string());
        } else if s.get("checkpoint").is_some() {
            // Reference-side only (emulator save state for fast re-runs).
        } else {
            return Err(format!("unknown step {s}"));
        }
    }

    let summary = json!({"frames": frame, "captured": captured, "diverged": diverged});
    std::fs::write(out.join("_run.json"), serde_json::to_string_pretty(&summary).unwrap()).map_err(|e| e.to_string())?;
    println!("ref-script complete: {} captures, {} steps not reached", captured.len(), diverged.len());
    Ok(())
}
