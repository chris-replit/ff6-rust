//! Plays the game by running the ROM's own code on the `ff6-snes` machine: window, keyboard and
//! gamepad, sound, battery saves, in-memory save states.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ff6_apu::SpscRingBuffer;
use ff6_rom::Rom;
use ff6_snes::system::{AUDIO_HZ, FRAME_HZ, HEIGHT, Snes, WIDTH, button};

use crate::renderer::WgpuRenderer;

/// Size of the cartridge's battery-backed memory.
const SRAM_SIZE: usize = 0x2000;
/// Frames between checks for battery memory to write to disk.
const SRAM_CHECK_FRAMES: u32 = 60;
/// Sound kept queued for the output device, in seconds; the resampling rate is nudged to hold
/// the queue here so that it neither runs dry nor builds up delay.
const AUDIO_QUEUE_SECONDS: f64 = 0.06;

/// The machine with the ROM loaded and, if `srm` exists, its battery memory restored.
pub fn load(rom_path: &Path, srm: &Path) -> Result<Snes, String> {
    let rom =
        Rom::from_file(rom_path).map_err(|e| format!("Failed to load ROM {rom_path:?}: {e}"))?;
    let mut snes = Snes::new(rom.as_bytes().to_vec());
    if srm.exists() {
        let bytes =
            std::fs::read(srm).map_err(|e| format!("Failed to read {}: {e}", srm.display()))?;
        if bytes.len() != SRAM_SIZE {
            return Err(format!(
                "{} is {} bytes; a battery save for this cartridge is {SRAM_SIZE} bytes",
                srm.display(),
                bytes.len()
            ));
        }
        snes.m.sram.copy_from_slice(&bytes);
    }
    Ok(snes)
}

/// Writes battery memory to disk when the game has changed it.
struct BatterySave {
    path: PathBuf,
    on_disk: Vec<u8>,
}

impl BatterySave {
    fn new(path: PathBuf, snes: &Snes) -> Self {
        Self {
            path,
            on_disk: snes.m.sram.clone(),
        }
    }

    fn flush(&mut self, snes: &Snes) {
        if snes.m.sram == self.on_disk {
            return;
        }
        match std::fs::write(&self.path, &snes.m.sram) {
            Ok(()) => self.on_disk.clone_from(&snes.m.sram),
            Err(e) => eprintln!("Failed to write battery save {}: {e}", self.path.display()),
        }
    }
}

/// Linear resampler that carries its position and the last sample from one block to the next,
/// so block boundaries are not audible.
#[derive(Default)]
pub struct Resampler {
    /// Position of the next output sample in source samples; 0 is `prev`, 1 the first sample
    /// of the next block.
    pos: f64,
    prev: [f32; 2],
}

impl Resampler {
    /// Append `src` (interleaved 16-bit stereo) to `out` as interleaved f32, advancing `step`
    /// source samples per output sample.
    pub fn process(&mut self, src: &[i16], step: f64, out: &mut Vec<f32>) {
        let n = src.len() / 2;
        let prev = self.prev;
        let at = |i: usize, ch: usize| {
            if i == 0 {
                prev[ch]
            } else {
                src[(i - 1) * 2 + ch] as f32 / 32768.0
            }
        };
        while self.pos < n as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            for ch in 0..2 {
                out.push(at(i, ch) * (1.0 - f) + at(i + 1, ch) * f);
            }
            self.pos += step;
        }
        self.pos -= n as f64;
        if n > 0 {
            self.prev = [at(n, 0), at(n, 1)];
        }
    }
}

fn write_wav(path: &Path, samples: &[i16]) -> Result<(), String> {
    let rate = AUDIO_HZ.round() as u32;
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, out).map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

/// Run `frames` frames with no buttons held and print a summary; optionally write the last
/// picture and all the sound produced.
pub fn run_headless(
    snes: &mut Snes,
    frames: u32,
    dump_png: Option<&Path>,
    dump_wav: Option<&Path>,
) -> Result<(), String> {
    let mut audio = Vec::new();
    if dump_wav.is_some() {
        snes.enable_audio();
    }
    for _ in 0..frames {
        snes.run_frame();
        snes.take_audio(&mut audio);
    }
    let mut rgba = vec![0u8; WIDTH * HEIGHT * 4];
    snes.frame_rgba(&mut rgba);
    let lit = rgba
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    println!(
        "ff6-host headless complete: frames={frames} lit_px={lit} audio_samples={}",
        audio.len() / 2
    );
    if let Some(path) = dump_png {
        crate::write_png(path, &rgba)?;
        println!("Wrote framebuffer PNG to {}", path.display());
    }
    if let Some(path) = dump_wav {
        write_wav(path, &audio)?;
        println!("Wrote sound to {}", path.display());
    }
    Ok(())
}

fn key_button(code: winit::keyboard::KeyCode) -> Option<u16> {
    use winit::keyboard::KeyCode;
    Some(match code {
        KeyCode::ArrowUp => button::UP,
        KeyCode::ArrowDown => button::DOWN,
        KeyCode::ArrowLeft => button::LEFT,
        KeyCode::ArrowRight => button::RIGHT,
        KeyCode::KeyX => button::A,
        KeyCode::KeyZ => button::B,
        KeyCode::KeyS => button::X,
        KeyCode::KeyA => button::Y,
        KeyCode::KeyD => button::L,
        KeyCode::KeyC => button::R,
        KeyCode::Enter => button::START,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => button::SELECT,
        _ => return None,
    })
}

fn gamepad_button(btn: gilrs::Button) -> Option<u16> {
    Some(match btn {
        gilrs::Button::DPadUp => button::UP,
        gilrs::Button::DPadDown => button::DOWN,
        gilrs::Button::DPadLeft => button::LEFT,
        gilrs::Button::DPadRight => button::RIGHT,
        gilrs::Button::South => button::A,
        gilrs::Button::East => button::B,
        gilrs::Button::North => button::X,
        gilrs::Button::West => button::Y,
        gilrs::Button::LeftTrigger => button::L,
        gilrs::Button::RightTrigger => button::R,
        gilrs::Button::Start => button::START,
        gilrs::Button::Select => button::SELECT,
        _ => return None,
    })
}

fn set(bits: &mut u16, mask: u16, on: bool) {
    if on {
        *bits |= mask;
    } else {
        *bits &= !mask;
    }
}

/// Interactive desktop loop.
///
/// Keys: arrows, X/Z/S/A = A/B/X/Y, D/C = L/R, Enter = Start, Shift = Select, F1/F2 = save and
/// load a state (kept in memory), P = pause, F6 = advance one frame, Esc = quit.
pub fn run_windowed(snes: Snes, srm_path: PathBuf, start_paused: bool) -> Result<(), String> {
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, KeyEvent, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

    struct App {
        snes: Snes,
        battery: BatterySave,
        saved_state: Option<Box<Snes>>,
        rgba: Vec<u8>,
        key_pad: u16,
        game_pad: u16,
        stick_pad: u16,
        paused: bool,
        step_once: bool,
        frames: u32,
        window: Option<Arc<Window>>,
        renderer: Option<WgpuRenderer>,
        gilrs: Option<gilrs::Gilrs>,
        audio_ring: Arc<SpscRingBuffer>,
        audio_rate: u32,
        _audio_stream: Option<(cpal::Stream, u32)>,
        resampler: Resampler,
        audio_in: Vec<i16>,
        audio_out: Vec<f32>,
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
                        if let Some(mask) = gamepad_button(btn) {
                            set(&mut self.game_pad, mask, true);
                        }
                    }
                    gilrs::EventType::ButtonReleased(btn, _) => {
                        if let Some(mask) = gamepad_button(btn) {
                            set(&mut self.game_pad, mask, false);
                        }
                    }
                    gilrs::EventType::AxisChanged(gilrs::Axis::LeftStickX, val, _) => {
                        set(&mut self.stick_pad, button::LEFT, val < -0.35);
                        set(&mut self.stick_pad, button::RIGHT, val > 0.35);
                    }
                    gilrs::EventType::AxisChanged(gilrs::Axis::LeftStickY, val, _) => {
                        set(&mut self.stick_pad, button::UP, val > 0.35);
                        set(&mut self.stick_pad, button::DOWN, val < -0.35);
                    }
                    _ => {}
                }
            }
        }

        fn run_frame(&mut self) {
            self.snes.m.pad = self.key_pad | self.game_pad | self.stick_pad;
            self.snes.run_frame();
            self.frames += 1;
            if self.frames % SRAM_CHECK_FRAMES == 0 {
                self.battery.flush(&self.snes);
            }

            self.audio_in.clear();
            self.snes.take_audio(&mut self.audio_in);
            let queued = (self.audio_ring.available_read() / 2) as f64;
            let target = AUDIO_QUEUE_SECONDS * self.audio_rate as f64;
            let nudge = (0.005 * (queued - target) / target).clamp(-0.005, 0.005);
            let step = AUDIO_HZ / self.audio_rate as f64 * (1.0 + nudge);
            self.audio_out.clear();
            self.resampler
                .process(&self.audio_in, step, &mut self.audio_out);
            // whole stereo pairs only, or the channels would swap
            let n = self.audio_out.len().min(self.audio_ring.available_write()) & !1;
            self.audio_ring.push_slice(&self.audio_out[..n]);
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let attrs = Window::default_attributes()
                .with_title("Final Fantasy VI")
                .with_inner_size(winit::dpi::LogicalSize::new(
                    (WIDTH * 3) as f64,
                    (HEIGHT * 3) as f64,
                ));
            match event_loop.create_window(attrs) {
                Ok(win) => {
                    let win = Arc::new(win);
                    match WgpuRenderer::new(win.clone()) {
                        Ok(r) => self.renderer = Some(r),
                        Err(e) => eprintln!("wgpu renderer init failed: {e}"),
                    }
                    win.request_redraw();
                    self.window = Some(win);
                }
                Err(e) => {
                    eprintln!("Failed to create the window: {e}");
                    event_loop.exit();
                }
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
            if let Some(win) = &self.window {
                win.request_redraw();
            }
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _id: WindowId,
            event: WindowEvent,
        ) {
            match event {
                WindowEvent::CloseRequested => {
                    self.battery.flush(&self.snes);
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    if let Some(r) = &mut self.renderer {
                        r.resize(size.width, size.height);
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
                    if let Some(mask) = key_button(code) {
                        set(&mut self.key_pad, mask, pressed);
                    } else if pressed {
                        match code {
                            KeyCode::F1 => self.saved_state = Some(Box::new(self.snes.clone())),
                            KeyCode::F2 => {
                                if let Some(state) = &self.saved_state {
                                    self.snes = (**state).clone();
                                }
                            }
                            KeyCode::KeyP => self.paused = !self.paused,
                            KeyCode::F6 => {
                                self.paused = true;
                                self.step_once = true;
                            }
                            KeyCode::Escape => {
                                self.battery.flush(&self.snes);
                                event_loop.exit();
                            }
                            _ => {}
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.poll_gamepad();
                    let now = Instant::now();
                    self.accum = (self.accum + now.saturating_duration_since(self.last_tick))
                        .min(Duration::from_millis(100));
                    self.last_tick = now;
                    let frame = Duration::from_secs_f64(1.0 / FRAME_HZ);
                    if self.paused {
                        self.accum = Duration::ZERO;
                        if self.step_once {
                            self.step_once = false;
                            self.run_frame();
                        }
                    } else {
                        while self.accum >= frame {
                            self.accum -= frame;
                            self.run_frame();
                        }
                    }

                    self.snes.frame_rgba(&mut self.rgba);
                    if let Some(r) = &mut self.renderer {
                        match r.render(&self.rgba, &[], &egui::TexturesDelta::default(), 1.0) {
                            Ok(()) => {}
                            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                                if let Some(win) = &self.window {
                                    let s = win.inner_size();
                                    r.resize(s.width.max(1), s.height.max(1));
                                }
                            }
                            Err(e) => eprintln!("wgpu render error: {e}"),
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let audio_ring = SpscRingBuffer::new(32768);
    let audio_stream = crate::start_cpal_audio(audio_ring.clone());
    let audio_rate = audio_stream
        .as_ref()
        .map(|(_, rate)| *rate)
        .unwrap_or(48_000);
    let mut snes = snes;
    if audio_stream.is_some() {
        snes.enable_audio();
    } else {
        eprintln!("No sound output device; running without sound");
    }

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        battery: BatterySave::new(srm_path, &snes),
        snes,
        saved_state: None,
        rgba: vec![0u8; WIDTH * HEIGHT * 4],
        key_pad: 0,
        game_pad: 0,
        stick_pad: 0,
        paused: start_paused,
        step_once: false,
        frames: 0,
        window: None,
        renderer: None,
        gilrs: gilrs::Gilrs::new().ok(),
        audio_ring,
        audio_rate,
        _audio_stream: audio_stream,
        resampler: Resampler::default(),
        audio_in: Vec::new(),
        audio_out: Vec::new(),
        last_tick: Instant::now(),
        accum: Duration::ZERO,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_is_continuous_across_blocks() {
        // a ramp fed in uneven blocks must come out as the same ramp, at any block split
        let src: Vec<i16> = (0..400)
            .flat_map(|i| [i as i16 * 16, -(i as i16) * 16])
            .collect();
        let step = 32040.0 / 48000.0;
        let mut whole = Vec::new();
        Resampler::default().process(&src, step, &mut whole);
        let mut split = Vec::new();
        let mut r = Resampler::default();
        for block in [&src[..106], &src[106..108], &src[108..534], &src[534..]] {
            r.process(block, step, &mut split);
        }
        assert_eq!(whole.len(), split.len());
        for (a, b) in whole.iter().zip(&split) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
        // 400 source samples at this ratio are 599 or 600 output samples
        assert!(
            (599..=600).contains(&(whole.len() / 2)),
            "{}",
            whole.len() / 2
        );
        for pair in whole.chunks_exact(2) {
            assert!(
                (pair[0] + pair[1]).abs() < 1e-4,
                "channels must stay paired"
            );
        }
    }

    fn rom_path() -> Option<PathBuf> {
        let rom = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc");
        rom.exists().then_some(rom)
    }

    #[test]
    fn save_state_resumes_identically() {
        let Some(rom) = rom_path() else {
            return;
        };
        let mut a = load(&rom, Path::new("/nonexistent.srm")).unwrap();
        a.enable_audio();
        for _ in 0..400 {
            a.run_frame();
        }
        let mut sink = Vec::new();
        a.take_audio(&mut sink);
        let mut b = a.clone();
        let (mut audio_a, mut audio_b) = (Vec::new(), Vec::new());
        for f in 0..300 {
            let pad = if f % 40 < 6 { button::A } else { 0 };
            a.m.pad = pad;
            b.m.pad = pad;
            a.run_frame();
            b.run_frame();
            a.take_audio(&mut audio_a);
            b.take_audio(&mut audio_b);
        }
        assert!(
            a.m.wram == b.m.wram,
            "work RAM differs after resuming a state"
        );
        assert!(
            a.m.frame == b.m.frame,
            "picture differs after resuming a state"
        );
        assert!(
            a.m.sram == b.m.sram,
            "battery memory differs after resuming a state"
        );
        assert!(
            !audio_a.is_empty() && audio_a == audio_b,
            "sound differs after resuming a state"
        );
    }

    #[test]
    fn battery_save_written_only_when_changed() {
        let Some(rom) = rom_path() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("ff6_host_battery_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let srm = dir.join("game.srm");
        let mut snes = load(&rom, &srm).unwrap();
        let mut battery = BatterySave::new(srm.clone(), &snes);
        battery.flush(&snes);
        assert!(!srm.exists(), "nothing changed, nothing to write");
        snes.m.sram[0x123] ^= 0xFF;
        battery.flush(&snes);
        assert_eq!(std::fs::read(&srm).unwrap(), snes.m.sram);
        let reloaded = load(&rom, &srm).unwrap();
        assert!(reloaded.m.sram == snes.m.sram);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn battery_save_rejects_wrong_size() {
        let dir = std::env::temp_dir().join(format!("ff6_host_machine_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let Some(rom) = rom_path() else {
            return;
        };
        let srm = dir.join("bad.srm");
        std::fs::write(&srm, [0u8; 100]).unwrap();
        assert!(load(&rom, &srm).is_err());
        let good = dir.join("good.srm");
        std::fs::write(&good, vec![0xA5u8; SRAM_SIZE]).unwrap();
        let snes = load(&rom, &good).unwrap();
        assert!(snes.m.sram.iter().all(|&b| b == 0xA5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
