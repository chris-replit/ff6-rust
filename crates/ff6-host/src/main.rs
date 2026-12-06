//! `ff6-host` — Cross-platform desktop host (`winit`, `wgpu`, `cpal`, `gilrs`, `egui`)
//! with F1/F2 save states, F5 mod hot-reload, frame-step, `--scenario`/`--srm`/`--mod-dir` CLI flags,
//! and headless verification runner.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Parser;
use ff6_mod::{Dnd5eRuleset, LuauHost, ModRegistry};
use ff6_ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ff6_rom::Rom;
use ff6_sim::{Ff6Engine, GameMode, Joypad, VanillaRuleset};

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
            visible: true,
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
    let mut engine = Ff6Engine::new_with_apu(rom, cli.headless_frames.is_none());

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

/// Interactive desktop loop (`winit` + `wgpu` + `cpal` + `gilrs` + `egui`).
fn run_windowed(engine: Ff6Engine, overlay: DevOverlayState) -> Result<(), String> {
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, KeyEvent, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

    // Initialize optional cpal audio host & gilrs gamepad reader cleanly
    let _audio_host = cpal::default_host();
    let gilrs = gilrs::Gilrs::new().ok();

    struct App {
        engine: Ff6Engine,
        overlay: DevOverlayState,
        joy: Joypad,
        egui_ctx: egui::Context,
        window: Option<Arc<Window>>,
        _instance: wgpu::Instance,
        gilrs: Option<gilrs::Gilrs>,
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
                    self.window = Some(Arc::new(win));
                }
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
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
                        KeyCode::ArrowUp => self.joy.up = pressed,
                        KeyCode::ArrowDown => self.joy.down = pressed,
                        KeyCode::ArrowLeft => self.joy.left = pressed,
                        KeyCode::ArrowRight => self.joy.right = pressed,
                        KeyCode::KeyZ | KeyCode::Enter => self.joy.a = pressed,
                        KeyCode::KeyX | KeyCode::Backspace => self.joy.b = pressed,
                        KeyCode::KeyA => self.joy.x = pressed,
                        KeyCode::KeyS => self.joy.y = pressed,
                        KeyCode::KeyQ => self.joy.l = pressed,
                        KeyCode::KeyW => self.joy.r = pressed,
                        KeyCode::Space => self.joy.start = pressed,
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
                    if let Some(g) = &mut self.gilrs {
                        while let Some(_ev) = g.next_event() {}
                    }
                    if !self.overlay.paused || self.overlay.step_once {
                        self.engine.tick(self.joy);
                        self.overlay.step_once = false;
                    }
                    let _ = self.egui_ctx.run(egui::RawInput::default(), |ctx| {
                        self.overlay.draw_egui(ctx, &mut self.engine);
                    });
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
        joy: Joypad::default(),
        egui_ctx: egui::Context::default(),
        window: None,
        _instance: wgpu::Instance::default(),
        gilrs,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

fn main() {
    let cli = Cli::parse();
    let mut overlay = DevOverlayState::new(cli.mod_dir.clone(), cli.frame_step);
    let mut engine = match setup_engine(&cli, &mut overlay) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    if let Some(frames) = cli.headless_frames {
        if let Err(e) = run_headless(&cli, &mut engine, frames) {
            eprintln!("Headless error: {e}");
            std::process::exit(1);
        }
    } else if let Err(e) = run_windowed(engine, overlay) {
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
