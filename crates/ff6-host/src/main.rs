//! `ff6-host` — Cross-platform desktop host (`winit`, `wgpu`, `cpal`, `gilrs`, `egui`)
//! with real GPU framebuffer & egui rendering, live `cpal` SPC700/S-DSP audio, `gilrs` gamepad input,
//! F1/F2 save states, F5 mod hot-reload, frame-step, `--scenario`/`--srm`/`--mod-dir` CLI flags,
//! and headless verification runner.

mod machine;
mod refscript;
mod renderer;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use ff6_apu::SpscRingBuffer;
use ff6_mod::{Dnd5eRuleset, LuauHost, ModRegistry};
use ff6_ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ff6_rom::Rom;
use ff6_sim::{Ff6Engine, GameMode, Joypad, VanillaRuleset};
use renderer::WgpuRenderer;

#[derive(Debug, Parser)]
#[command(name = "ff6-host", about = "1:1 Rust Final Fantasy VI Engine & Modding Host")]
pub struct Cli {
    /// Path to user-supplied FF6/FF3 US 1.1 ROM (e.g., vanilla/ff3.sfc).
    #[arg(long, default_value = "vanilla/ff3.sfc")]
    pub rom: PathBuf,

    /// Optional native SNES `.srm` save file to load.
    #[arg(long)]
    pub srm: Option<PathBuf>,

    /// Native SRAM slot (1..=3) when `--srm` is provided.
    #[arg(long, default_value_t = 1)]
    pub slot: usize,

    /// Optional mod directory (e.g., mods/dnd5e-overhaul) to load and activate.
    #[arg(long)]
    pub mod_dir: Option<PathBuf>,

    /// Optional verification scenario (`cold-opening`, `narshe-battle`, `world-map`, `dnd-battle`).
    #[arg(long)]
    pub scenario: Option<String>,

    /// Run headlessly for N frames and print deterministic verification summary.
    #[arg(long)]
    pub headless_frames: Option<u32>,

    /// Optional PNG path to write the final 256x224 framebuffer in headless mode.
    #[arg(long)]
    pub dump_png: Option<PathBuf>,

    /// Start in single-frame stepping mode (F6 advances 1 frame).
    #[arg(long, default_value_t = false)]
    pub frame_step: bool,

    /// Play a reference scene script (tools/ref/scenes.json) headlessly and dump a frame +
    /// state record per capture into `--ref-out`, for tools/ref/compare.py.
    #[arg(long)]
    pub ref_script: Option<PathBuf>,

    /// Output directory for `--ref-script` captures.
    #[arg(long, default_value = "target/ref-ours")]
    pub ref_out: PathBuf,

    /// With `--ref-script`: write the field state of every frame to this file, one JSON object
    /// per line, to diff against `tools/ref/capture_ref.py --trace`.
    #[arg(long)]
    pub ref_trace: Option<PathBuf>,

    /// Run the earlier reimplemented engine instead of the ROM's own code. Mods, scenarios,
    /// the dev overlay and `--ref-script` exist only there.
    #[arg(long, default_value_t = false)]
    pub legacy_engine: bool,

    /// Optional WAV path to write all sound produced in headless mode.
    #[arg(long)]
    pub dump_wav: Option<PathBuf>,
}

/// Interactive dev-overlay state (`egui`) shared with the desktop window loop.
pub struct DevOverlayState {
    pub visible: bool,
    pub paused: bool,
    pub step_once: bool,
    pub mod_dir: Option<PathBuf>,
    pub luau_host: Option<Arc<std::sync::Mutex<LuauHost>>>,
    pub last_status: String,
    pub save_state_path: PathBuf,
}

impl DevOverlayState {
    pub fn new(mod_dir: Option<PathBuf>, paused: bool) -> Self {
        Self {
            visible: false,
            paused,
            step_once: false,
            mod_dir,
            luau_host: None,
            last_status: "Ready (F1 Save | F2 Load | F5 Hot-Reload | F6 Step)".to_string(),
            save_state_path: PathBuf::from("ff6_quicksave.json"),
        }
    }

    /// F1: Save full engine snapshot (including `mod_data`) to JSON.
    pub fn quicksave(&mut self, engine: &Ff6Engine) {
        let snap = engine.save_state();
        match serde_json::to_string_pretty(&snap)
            .ok()
            .and_then(|s| std::fs::write(&self.save_state_path, s).ok())
        {
            Some(()) => self.last_status = format!("F1 Saved state at frame {}", engine.frame),
            None => self.last_status = "F1 Save failed".to_string(),
        }
    }

    /// F2: Restore full engine snapshot from JSON.
    pub fn quickload(&mut self, engine: &mut Ff6Engine) {
        if let Ok(txt) = std::fs::read_to_string(&self.save_state_path) {
            if let Ok(snap) = serde_json::from_str(&txt) {
                engine.load_state(snap);
                self.last_status = format!("F2 Loaded state at frame {}", engine.frame);
                return;
            }
        }
        self.last_status = "F2 Load failed (no quicksave)".to_string();
    }

    /// F5: Hot-reload sandboxed Luau scripts from disk while preserving `mod_data`.
    pub fn hot_reload_mods(&mut self) {
        if let Some(luau) = &self.luau_host {
            if let Ok(mut guard) = luau.lock() {
                match guard.hot_reload() {
                    Ok(()) => {
                        self.last_status =
                            format!("F5 Hot-reloaded Luau (count={})", guard.reload_count);
                    }
                    Err(e) => self.last_status = format!("F5 Reload error: {e}"),
                }
            }
        } else {
            self.last_status = "F5 No mod loaded".to_string();
        }
    }

    /// Build the `egui` dev-overlay panel UI.
    pub fn draw_egui(&mut self, ctx: &egui::Context, engine: &mut Ff6Engine) {
        if !self.visible {
            return;
        }
        egui::Window::new("FF6 Dev Overlay").show(ctx, |ui| {
            ui.label(format!(
                "Frame: {} | Mode: {:?} | Map: {} | Song: {}",
                engine.frame, engine.mode, engine.field.map_id, engine.current_song
            ));
            ui.label(format!(
                "Ruleset: {} | EventVM: {} (PC=${:05X}, ops={})",
                engine.ruleset.id(),
                if engine.event_vm.active { "RUN" } else { "IDLE" },
                engine.event_vm.pc,
                engine.event_vm.executed_ops
            ));
            ui.horizontal(|ui| {
                if ui.button("F1 Save").clicked() {
                    self.quicksave(engine);
                }
                if ui.button("F2 Load").clicked() {
                    self.quickload(engine);
                }
                if ui.button("F5 Hot-Reload").clicked() {
                    self.hot_reload_mods();
                }
                if ui.button(if self.paused { "Resume" } else { "Pause" }).clicked() {
                    self.paused = !self.paused;
                }
                if ui.button("F6 Step").clicked() {
                    self.paused = true;
                    self.step_once = true;
                }
            });
            ui.label(&self.last_status);
        });
    }
}

fn write_png(path: &Path, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    Ok(())
}

fn setup_engine(cli: &Cli, overlay: &mut DevOverlayState) -> Result<Ff6Engine, String> {
    let rom = Rom::from_file(&cli.rom).map_err(|e| format!("Failed to load ROM {:?}: {e}", cli.rom))?;
    let mut engine = Ff6Engine::new_with_apu(rom, cli.headless_frames.is_none() && cli.ref_script.is_none());

    if let Some(srm_path) = &cli.srm {
        let bytes = std::fs::read(srm_path).map_err(|e| format!("Failed to read SRM: {e}"))?;
        engine.load_sram_slot(&bytes, cli.slot)?;
    }

    if let Some(mod_dir) = &cli.mod_dir {
        let mut reg = ModRegistry::default();
        let manifest = reg.load_mod_dir(mod_dir).map_err(|e| e.to_string())?;
        let mut luau = LuauHost::new_sandboxed().map_err(|e| e.to_string())?;
        if let Some(script) = &manifest.entry_script {
            luau.load_script_file(mod_dir.join(script)).map_err(|e| e.to_string())?;
        }
        let dnd = Dnd5eRuleset::new(reg, luau);
        overlay.luau_host = Some(dnd.luau.clone());
        engine.set_ruleset(Box::new(dnd));
    } else {
        engine.set_ruleset(Box::new(VanillaRuleset));
    }

    if let Some(scenario) = &cli.scenario {
        match scenario.as_str() {
            "cold-opening" => {
                // Start strictly on Title Screen (NO skipIntro!)
                engine.mode = GameMode::Title;
            }
            "narshe-battle" | "dnd-battle" => {
                engine.event_vm.active = false;
                engine.battle.start_formation(&engine.rom, 0, engine.party.clone(), true);
                engine.mode = GameMode::Battle;
            }
            "playthrough-capture" => {
                // Full real cold New Game ($CA/0003) visual storyboard capture into /tmp/ff6_story/
                // Plays all the way through prologue captions -> Narshe cliff -> Mode 7 march ->
                // Narshe gate (Map 19) -> real first battle -> victory -> post-battle Map 19 -> all Menus.
                let out_dir = std::path::Path::new("/tmp/ff6_story");
                let _ = std::fs::remove_dir_all(out_dir);
                let _ = std::fs::create_dir_all(out_dir);
                let mut shot_idx = 0usize;
                let mut last_caption_id = u16::MAX;
                let mut last_dlg_id = u16::MAX;
                let mut magitek_up_captured = false;
                let mut mode7_captured = false;
                let mut battle_cmd_captured = false;
                let mut battle_target_captured = false;
                let mut battle_victory_captured = false;
                let mut won_first_battle = false;
                let mut post_battle_frames = 0u32;
                let mut in_battle_last = false;
                engine.start_new_game();
                for f in 0..18000u32 {
                    let mut pad = ff6_sim::Joypad::default();
                    if engine.mode == GameMode::Battle {
                        if !battle_victory_captured && engine.battle.victory_frames > 0 {
                            battle_victory_captured = true;
                            let _ = write_png(&out_dir.join("21b_battle_victory.png"), &engine.framebuffer);
                            println!("shot 21b_battle_victory.png: f={f}");
                        }
                        if !battle_cmd_captured && engine.battle.active_actor_slot.is_some() {
                            battle_cmd_captured = true;
                            let _ = write_png(&out_dir.join("20_battle_cmd.png"), &engine.framebuffer);
                            println!("shot 20_battle_cmd.png: f={f} form={}", engine.battle.formation_id);
                            pad.a = true;
                        } else if battle_cmd_captured && !battle_target_captured {
                            battle_target_captured = true;
                            let _ = write_png(&out_dir.join("21_battle_target.png"), &engine.framebuffer);
                            println!("shot 21_battle_target.png: f={f}");
                            pad.a = true;
                        } else if f % 6 == 0 {
                            pad.a = true;
                        }
                    } else if engine.field.dlg.window != 0 && f % 60 == 59 {
                        pad.a = true;
                    } else if engine.field.map_id == 19 && (!engine.event_vm.active || engine.event_vm.user_controlled) {
                        // Walk north in Narshe through both ambushes (first Guards, then Guards + Lobo dogs)
                        pad.up = true;
                    }
                    engine.tick(pad);

                    if in_battle_last && engine.mode == GameMode::Field {
                        won_first_battle = true;
                    }
                    in_battle_last = engine.mode == GameMode::Battle;

                    if engine.mode == GameMode::Field && engine.field.fade_level >= 15 {
                        if !magitek_up_captured && engine.field.map_id == 18 {
                            let magitek_up = engine
                                .event_vm
                                .actors
                                .iter()
                                .filter(|a| a.visible && a.id < 0x30 && a.vehicle != 0 && (a.facing & 3) == 0)
                                .count();
                            if magitek_up >= 3 {
                                magitek_up_captured = true;
                                let _ = write_png(&out_dir.join("10_magitek_up_map12.png"), &engine.framebuffer);
                                println!("shot 10_magitek_up_map12.png: f={f}");
                            }
                        }
                        if !mode7_captured && engine.field.mode7_march.active && engine.field.mode7_march.frame >= 260 {
                            mode7_captured = true;
                            let _ = write_png(&out_dir.join("15_mode7_march.png"), &engine.framebuffer);
                            println!("shot 15_mode7_march.png: f={f}");
                        }
                        let d = &engine.field.dlg;
                        // A page is fully shown when the text waits for a key or has ended.
                        if d.window != 0 && (d.key_state == 1 || d.flags & 0x80 != 0) {
                            if d.text_only != 0 && d.index != last_caption_id {
                                last_caption_id = d.index;
                                shot_idx += 1;
                                let name = format!("0{shot_idx}_caption_{:03X}_map{:02X}.png", d.index, engine.field.map_id);
                                let _ = write_png(&out_dir.join(&name), &engine.framebuffer);
                                println!("shot {name}");
                            } else if d.text_only == 0 && d.index != last_dlg_id {
                                last_dlg_id = d.index;
                                shot_idx += 1;
                                let name = format!("{shot_idx:02}_dlg_{:03X}_map{:02X}.png", d.index, engine.field.map_id);
                                let _ = write_png(&out_dir.join(&name), &engine.framebuffer);
                                println!("shot {name}");
                                if won_first_battle && engine.field.map_id == 19 {
                                    // Captured second Narshe ambush (Guards + Lobo dogs)!
                                    break;
                                }
                            }
                        }
                        if won_first_battle {
                            post_battle_frames += 1;
                            if post_battle_frames == 20 {
                                let _ = write_png(&out_dir.join("22_post_battle_map13.png"), &engine.framebuffer);
                                println!(
                                    "shot 22_post_battle_map13.png: f={f} map={} xy=({:.0},{:.0}) magitek={}",
                                    engine.field.map_id,
                                    engine.field.party_x,
                                    engine.field.party_y,
                                    engine.field.party_in_magitek
                                );
                            }
                            if post_battle_frames > 600 {
                                break;
                            }
                        }
                    }
                }

                // Capture all Menu screens from the live post-battle state
                engine.mode = GameMode::Menu;
                engine.menu.active = true;
                for (name, scr, status) in [
                    ("30_menu_main.png", ff6_sim::menu::MenuScreen::Main, ""),
                    ("31_menu_items.png", ff6_sim::menu::MenuScreen::Items, ""),
                    ("32_menu_skills_oom.png", ff6_sim::menu::MenuScreen::Skills, "Not enough MP"),
                    ("33_menu_equip.png", ff6_sim::menu::MenuScreen::Equip, ""),
                    ("34_menu_relic.png", ff6_sim::menu::MenuScreen::Relics, ""),
                    ("35_menu_status.png", ff6_sim::menu::MenuScreen::Status, ""),
                ] {
                    engine.menu.screen = scr;
                    engine.menu.status_message = status.to_string();
                    engine.tick(ff6_sim::Joypad::default());
                    let _ = write_png(&out_dir.join(name), &engine.framebuffer);
                }
                return Ok(engine);
            }
            "menu-main" | "menu-items" | "menu-skills" | "menu-equip" | "menu-status" => {
                engine.event_vm.active = false;
                engine.mode = GameMode::Menu;
                engine.menu.active = true;
                engine.menu.screen = match scenario.as_str() {
                    "menu-items" => ff6_sim::menu::MenuScreen::Items,
                    "menu-skills" => ff6_sim::menu::MenuScreen::Skills,
                    "menu-equip" => ff6_sim::menu::MenuScreen::Equip,
                    "menu-status" => ff6_sim::menu::MenuScreen::Status,
                    _ => ff6_sim::menu::MenuScreen::Main,
                };
            }
            "world-map" => {
                engine.event_vm.active = false;
                engine.mode = GameMode::Field;
                engine.field.world_map.active = true;
                engine.field.world_map.in_airship = true;
                engine.field.world_map.altitude = 1.0;
            }
            other => return Err(format!("Unknown --scenario '{other}'")),
        }
    }

    Ok(engine)
}

fn run_headless(cli: &Cli, engine: &mut Ff6Engine, frames: u32) -> Result<(), String> {
    for f in 0..frames {
        let mut joy = Joypad::default();
        if f == 2 || (f > 10 && f % 20 == 0) {
            joy.a = true;
        }
        engine.tick(joy);
    }

    let lit_pixels = engine
        .framebuffer()
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    println!(
        "ff6-host headless complete: frames={} mode={:?} map={} song={} ruleset={} ops={} lit_px={}",
        engine.frame,
        engine.mode,
        engine.field.map_id,
        engine.current_song,
        engine.ruleset.id(),
        engine.event_vm.executed_ops,
        lit_pixels
    );

    if let Some(png_path) = &cli.dump_png {
        write_png(png_path, engine.framebuffer())?;
        println!("Wrote framebuffer PNG to {}", png_path.display());
    }
    Ok(())
}

/// Linearly resample interleaved stereo `src_32khz` (32,000 Hz) to `dst_rate` Hz.
fn resample_stereo_32khz(src_32khz: &[f32], dst_rate: u32) -> Vec<f32> {
    let src_frames = src_32khz.len() / 2;
    if src_frames == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if dst_rate == 32_000 {
        return src_32khz.to_vec();
    }
    let dst_frames = ((src_frames as u64 * dst_rate as u64) / 32_000).max(1) as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    let step = (src_frames as f64) / (dst_frames as f64);
    for i in 0..dst_frames {
        let pos = i as f64 * step;
        let idx = (pos as usize).min(src_frames.saturating_sub(1));
        let next = (idx + 1).min(src_frames.saturating_sub(1));
        let frac = (pos - idx as f64) as f32;
        let l = src_32khz[idx * 2] * (1.0 - frac) + src_32khz[next * 2] * frac;
        let r = src_32khz[idx * 2 + 1] * (1.0 - frac) + src_32khz[next * 2 + 1] * frac;
        out.push(l);
        out.push(r);
    }
    out
}

/// Start a live `cpal` stereo output stream draining `ring`. Returns `(stream, sample_rate)`.
fn start_cpal_audio(ring: Arc<SpscRingBuffer>) -> Option<(cpal::Stream, u32)> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.clone().into();

    let err_fn = |err| eprintln!("cpal audio stream error: {err}");

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let rb = ring.clone();
            device
                .build_output_stream(
                    &config,
                    move |data: &mut [f32], _| {
                        let frames = data.len() / channels.max(1);
                        let mut tmp = vec![0.0f32; frames * 2];
                        let got = rb.pop_slice(&mut tmp);
                        for s in &mut tmp[got..] {
                            *s = 0.0;
                        }
                        for f in 0..frames {
                            let l = tmp[f * 2];
                            let r = tmp[f * 2 + 1];
                            for ch in 0..channels {
                                data[f * channels + ch] = if ch == 0 { l } else { r };
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .ok()?
        }
        cpal::SampleFormat::I16 => {
            let rb = ring.clone();
            device
                .build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        let frames = data.len() / channels.max(1);
                        let mut tmp = vec![0.0f32; frames * 2];
                        let got = rb.pop_slice(&mut tmp);
                        for s in &mut tmp[got..] {
                            *s = 0.0;
                        }
                        for f in 0..frames {
                            let l = (tmp[f * 2].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                            let r = (tmp[f * 2 + 1].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                            for ch in 0..channels {
                                data[f * channels + ch] = if ch == 0 { l } else { r };
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .ok()?
        }
        cpal::SampleFormat::U16 => {
            let rb = ring.clone();
            device
                .build_output_stream(
                    &config,
                    move |data: &mut [u16], _| {
                        let frames = data.len() / channels.max(1);
                        let mut tmp = vec![0.0f32; frames * 2];
                        let got = rb.pop_slice(&mut tmp);
                        for s in &mut tmp[got..] {
                            *s = 0.0;
                        }
                        for f in 0..frames {
                            let l = ((tmp[f * 2].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            let r = ((tmp[f * 2 + 1].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            for ch in 0..channels {
                                data[f * channels + ch] = if ch == 0 { l } else { r };
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .ok()?
        }
        _ => return None,
    };

    stream.play().ok()?;
    Some((stream, sample_rate))
}

fn combine_joypads(a: Joypad, b: Joypad) -> Joypad {
    Joypad {
        up: a.up || b.up,
        down: a.down || b.down,
        left: a.left || b.left,
        right: a.right || b.right,
        a: a.a || b.a,
        b: a.b || b.b,
        x: a.x || b.x,
        y: a.y || b.y,
        l: a.l || b.l,
        r: a.r || b.r,
        start: a.start || b.start,
        select: a.select || b.select,
    }
}

/// Interactive desktop loop (`winit` + `wgpu` + `cpal` + `gilrs` + `egui`).
fn run_windowed(
    mut engine: Ff6Engine,
    overlay: DevOverlayState,
    srm_path: PathBuf,
) -> Result<(), String> {
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

    // Auto-load persisted `<rom_stem>.srm` so saved slots appear on the Title screen
    if srm_path.exists() {
        if let Ok(bytes) = std::fs::read(&srm_path) {
            if let Ok(sram) = ff6_rom::sram::SramFile::from_bytes(&bytes) {
                engine.sram = sram;
            }
        }
    }

    let audio_ring = SpscRingBuffer::new(32768);
    let audio_stream = start_cpal_audio(audio_ring.clone());
    let audio_sample_rate = audio_stream.as_ref().map(|(_, sr)| *sr).unwrap_or(48_000);
    let gilrs = gilrs::Gilrs::new().ok();

    struct App {
        engine: Ff6Engine,
        overlay: DevOverlayState,
        srm_path: PathBuf,
        key_joy: Joypad,
        pad_joy: Joypad,
        egui_ctx: egui::Context,
        egui_events: Vec<egui::Event>,
        cursor_pos: egui::Pos2,
        pixels_per_point: f32,
        window: Option<Arc<Window>>,
        renderer: Option<WgpuRenderer>,
        gilrs: Option<gilrs::Gilrs>,
        audio_ring: Arc<SpscRingBuffer>,
        audio_sample_rate: u32,
        _audio_stream: Option<(cpal::Stream, u32)>,
        last_tick: Instant,
        accum: Duration,
    }

    impl App {
        fn poll_gamepad(&mut self) {
            let Some(g) = &mut self.gilrs else {
                return;
            };
            while let Some(ev) = g.next_event() {
                match ev.event {
                    gilrs::EventType::ButtonPressed(btn, _) => {
                        Self::set_pad_button(&mut self.pad_joy, btn, true);
                    }
                    gilrs::EventType::ButtonReleased(btn, _) => {
                        Self::set_pad_button(&mut self.pad_joy, btn, false);
                    }
                    gilrs::EventType::AxisChanged(axis, val, _) => match axis {
                        gilrs::Axis::LeftStickX => {
                            self.pad_joy.left = val < -0.35;
                            self.pad_joy.right = val > 0.35;
                        }
                        gilrs::Axis::LeftStickY => {
                            self.pad_joy.up = val > 0.35;
                            self.pad_joy.down = val < -0.35;
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }

        fn set_pad_button(pad: &mut Joypad, btn: gilrs::Button, pressed: bool) {
            match btn {
                gilrs::Button::DPadUp => pad.up = pressed,
                gilrs::Button::DPadDown => pad.down = pressed,
                gilrs::Button::DPadLeft => pad.left = pressed,
                gilrs::Button::DPadRight => pad.right = pressed,
                gilrs::Button::South => pad.a = pressed,
                gilrs::Button::East => pad.b = pressed,
                gilrs::Button::North => pad.x = pressed,
                gilrs::Button::West => pad.y = pressed,
                gilrs::Button::LeftTrigger => pad.l = pressed,
                gilrs::Button::RightTrigger => pad.r = pressed,
                gilrs::Button::Start => pad.start = pressed,
                gilrs::Button::Select => pad.select = pressed,
                _ => {}
            }
        }

        fn pump_audio_frame(&mut self) {
            let Some(apu) = &mut self.engine.apu else {
                return;
            };
            // Render 1/60s at native 32 kHz (534 stereo frames) and resample to device rate
            let mut raw = [0.0f32; 534 * 2];
            apu.render_f32(&mut raw);
            let resampled = resample_stereo_32khz(&raw, self.audio_sample_rate);
            let _ = self.audio_ring.push_slice(&resampled);
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_none() {
                let attrs = Window::default_attributes()
                    .with_title("Final Fantasy VI (1:1 Rust Engine)")
                    .with_inner_size(winit::dpi::LogicalSize::new(
                        (SCREEN_WIDTH * 3) as f64,
                        (SCREEN_HEIGHT * 3) as f64,
                    ));
                if let Ok(win) = event_loop.create_window(attrs) {
                    let win = Arc::new(win);
                    self.pixels_per_point = win.scale_factor() as f32;
                    match WgpuRenderer::new(win.clone()) {
                        Ok(r) => self.renderer = Some(r),
                        Err(e) => eprintln!("wgpu renderer init failed: {e}"),
                    }
                    // Render the initial Title Screen frame immediately before the first present
                    self.engine.tick(Joypad::default());
                    win.request_redraw();
                    self.window = Some(win);
                }
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
            if let Some(win) = &self.window {
                win.request_redraw();
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(new_size) => {
                    if let Some(r) = &mut self.renderer {
                        r.resize(new_size.width, new_size.height);
                    }
                    if let Some(win) = &self.window {
                        win.request_redraw();
                    }
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    self.pixels_per_point = scale_factor as f32;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    self.cursor_pos = egui::pos2(
                        position.x as f32 / self.pixels_per_point,
                        position.y as f32 / self.pixels_per_point,
                    );
                    self.egui_events.push(egui::Event::PointerMoved(self.cursor_pos));
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    let egui_btn = match button {
                        MouseButton::Left => Some(egui::PointerButton::Primary),
                        MouseButton::Right => Some(egui::PointerButton::Secondary),
                        MouseButton::Middle => Some(egui::PointerButton::Middle),
                        _ => None,
                    };
                    if let Some(btn) = egui_btn {
                        self.egui_events.push(egui::Event::PointerButton {
                            pos: self.cursor_pos,
                            button: btn,
                            pressed: state == ElementState::Pressed,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
                WindowEvent::KeyboardInput {
                    event:
                        KeyEvent {
                            physical_key: PhysicalKey::Code(code),
                            state,
                            ..
                        },
                    ..
                } => {
                    let pressed = state == ElementState::Pressed;
                    match code {
                        KeyCode::ArrowUp => self.key_joy.up = pressed,
                        KeyCode::ArrowDown => self.key_joy.down = pressed,
                        KeyCode::ArrowLeft => self.key_joy.left = pressed,
                        KeyCode::ArrowRight => self.key_joy.right = pressed,
                        KeyCode::KeyX => self.key_joy.a = pressed,
                        KeyCode::KeyZ => self.key_joy.b = pressed,
                        KeyCode::KeyS => self.key_joy.x = pressed,
                        KeyCode::KeyA => self.key_joy.y = pressed,
                        KeyCode::KeyD => self.key_joy.l = pressed,
                        KeyCode::KeyC => self.key_joy.r = pressed,
                        KeyCode::Enter => self.key_joy.start = pressed,
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => self.key_joy.select = pressed,
                        KeyCode::F1 if pressed => self.overlay.quicksave(&self.engine),
                        KeyCode::F2 if pressed => self.overlay.quickload(&mut self.engine),
                        KeyCode::F5 if pressed => self.overlay.hot_reload_mods(),
                        KeyCode::F6 if pressed => {
                            self.overlay.paused = true;
                            self.overlay.step_once = true;
                        }
                        KeyCode::F12 if pressed => self.overlay.visible = !self.overlay.visible,
                        KeyCode::Escape if pressed => event_loop.exit(),
                        _ => {}
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.poll_gamepad();
                    let now = Instant::now();
                    let dt = now.saturating_duration_since(self.last_tick);
                    self.last_tick = now;
                    self.accum = (self.accum + dt).min(Duration::from_millis(100));
                    let frame_dur = Duration::from_nanos(1_000_000_000 / 60);

                    let joy = combine_joypads(self.key_joy, self.pad_joy);
                    if self.overlay.paused {
                        self.accum = Duration::ZERO;
                        if self.overlay.step_once {
                            self.engine.tick(joy);
                            self.pump_audio_frame();
                            self.overlay.step_once = false;
                        }
                    } else {
                        while self.accum >= frame_dur {
                            self.accum -= frame_dur;
                            self.engine.tick(joy);
                            self.pump_audio_frame();
                        }
                    }

                    // Persist `.srm` to disk automatically whenever an in-game SRAM save occurs
                    if self.engine.sram_dirty {
                        self.engine.sram_dirty = false;
                        if let Err(e) = std::fs::write(&self.srm_path, &self.engine.sram.raw) {
                            eprintln!("Failed to write SRAM {}: {e}", self.srm_path.display());
                        }
                    }

                    let (win_w, win_h) = self
                        .window
                        .as_ref()
                        .map(|w| {
                            let s = w.inner_size();
                            (s.width.max(1), s.height.max(1))
                        })
                        .unwrap_or((SCREEN_WIDTH as u32 * 3, SCREEN_HEIGHT as u32 * 3));
                    let raw_input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(
                                win_w as f32 / self.pixels_per_point,
                                win_h as f32 / self.pixels_per_point,
                            ),
                        )),
                        events: std::mem::take(&mut self.egui_events),
                        ..Default::default()
                    };
                    let full_output = self.egui_ctx.run(raw_input, |ctx| {
                        self.overlay.draw_egui(ctx, &mut self.engine);
                    });
                    let primitives = self
                        .egui_ctx
                        .tessellate(full_output.shapes, self.pixels_per_point);

                    if let Some(r) = &mut self.renderer {
                        match r.render(
                            self.engine.framebuffer(),
                            &primitives,
                            &full_output.textures_delta,
                            self.pixels_per_point,
                        ) {
                            Ok(()) => {}
                            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                                r.resize(win_w, win_h);
                            }
                            Err(e) => eprintln!("wgpu render error: {e}"),
                        }
                    }
                    if let Some(win) = &self.window {
                        win.request_redraw();
                    }
                }
                _ => {}
            }
        }
    }

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        engine,
        overlay,
        srm_path,
        key_joy: Joypad::default(),
        pad_joy: Joypad::default(),
        egui_ctx: egui::Context::default(),
        egui_events: Vec::new(),
        cursor_pos: egui::Pos2::ZERO,
        pixels_per_point: 1.0,
        window: None,
        renderer: None,
        gilrs,
        audio_ring,
        audio_sample_rate,
        _audio_stream: audio_stream,
        last_tick: Instant::now(),
        accum: Duration::ZERO,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

/// Play by running the ROM's own code (the default).
fn run_machine(cli: &Cli, srm_path: PathBuf) -> Result<(), String> {
    for (given, flag) in [
        (cli.mod_dir.is_some(), "--mod-dir"),
        (cli.scenario.is_some(), "--scenario"),
        (cli.ref_script.is_some(), "--ref-script"),
        (cli.ref_trace.is_some(), "--ref-trace"),
        (cli.slot != 1, "--slot"),
    ] {
        if given {
            return Err(format!("{flag} only works with --legacy-engine"));
        }
    }
    let mut snes = machine::load(&cli.rom, &srm_path)?;
    match cli.headless_frames {
        Some(frames) => machine::run_headless(&mut snes, frames, cli.dump_png.as_deref(), cli.dump_wav.as_deref()),
        None => machine::run_windowed(snes, srm_path, cli.frame_step),
    }
}

fn main() {
    let cli = Cli::parse();
    if !cli.legacy_engine {
        let srm_path = cli.srm.clone().unwrap_or_else(|| cli.rom.with_extension("srm"));
        if let Err(e) = run_machine(&cli, srm_path) {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if cli.dump_wav.is_some() {
        eprintln!("Error: --dump-wav does not work with --legacy-engine");
        std::process::exit(1);
    }
    let mut overlay = DevOverlayState::new(cli.mod_dir.clone(), cli.frame_step);
    let mut engine = match setup_engine(&cli, &mut overlay) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    let srm_path = cli
        .srm
        .clone()
        .unwrap_or_else(|| cli.rom.with_extension("srm"));

    if let Some(script) = &cli.ref_script {
        if let Err(e) = refscript::run(&mut engine, script, &cli.ref_out, cli.ref_trace.as_deref()) {
            eprintln!("Ref-script error: {e}");
            std::process::exit(1);
        }
    } else if let Some(frames) = cli.headless_frames {
        if let Err(e) = run_headless(&cli, &mut engine, frames) {
            eprintln!("Headless error: {e}");
            std::process::exit(1);
        }
    } else if let Err(e) = run_windowed(engine, overlay, srm_path) {
        eprintln!("Windowed error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn cli_parses_all_host_flags() {
        let cli = Cli::try_parse_from([
            "ff6-host",
            "--rom",
            "vanilla/ff3.sfc",
            "--srm",
            "save.srm",
            "--slot",
            "2",
            "--mod-dir",
            "mods/dnd5e-overhaul",
            "--scenario",
            "dnd-battle",
            "--headless-frames",
            "120",
            "--dump-png",
            "out.png",
            "--frame-step",
        ])
        .expect("CLI flags must parse cleanly");
        assert_eq!(cli.slot, 2);
        assert_eq!(cli.scenario.as_deref(), Some("dnd-battle"));
        assert_eq!(cli.headless_frames, Some(120));
        assert!(cli.frame_step);
    }

    #[test]
    fn host_headless_scenarios_and_f1_f2_f5_dev_overlay() {
        let root = workspace_root();
        let rom_path = root.join("vanilla/ff3.sfc");
        if !rom_path.exists() {
            return;
        }
        let mod_dir = root.join("mods/dnd5e-overhaul");
        let tmp_dir = std::env::temp_dir().join(format!("ff6_host_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        for scenario in ["narshe-battle", "world-map", "dnd-battle"] {
            let png_path = tmp_dir.join(format!("{scenario}.png"));
            let cli = Cli {
                rom: rom_path.clone(),
                srm: None,
                slot: 1,
                mod_dir: if scenario == "dnd-battle" {
                    Some(mod_dir.clone())
                } else {
                    None
                },
                scenario: Some(scenario.to_string()),
                headless_frames: Some(30),
                dump_png: Some(png_path.clone()),
                frame_step: false,
                ref_script: None,
                ref_out: PathBuf::from("target/ref-ours"),
                ref_trace: None,
                legacy_engine: true,
                dump_wav: None,
            };
            let mut overlay = DevOverlayState::new(cli.mod_dir.clone(), false);
            overlay.save_state_path = tmp_dir.join(format!("{scenario}_quicksave.json"));
            let mut engine = setup_engine(&cli, &mut overlay).expect("setup_engine");
            run_headless(&cli, &mut engine, 30).expect("run_headless");

            assert!(png_path.exists(), "Scenario {scenario} must write PNG dump");
            assert!(
                std::fs::metadata(&png_path).unwrap().len() > 200,
                "Scenario {scenario} PNG must be non-empty"
            );

            // Exercise F1 quicksave, advance, F2 quickload, and F5 hot-reload
            let saved_frame = engine.frame;
            overlay.quicksave(&engine);
            assert!(overlay.last_status.contains("F1 Saved"));
            engine.tick(Joypad::default());
            assert_eq!(engine.frame, saved_frame + 1);
            overlay.quickload(&mut engine);
            assert_eq!(engine.frame, saved_frame);
            overlay.hot_reload_mods();
            if scenario == "dnd-battle" {
                assert!(overlay.last_status.contains("F5 Hot-reloaded"));
            }
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
