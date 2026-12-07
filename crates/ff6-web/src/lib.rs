//! `ff6-web` — WebAssembly (`wasm-bindgen`) shell that plays the game by running the ROM's own
//! code on the `ff6-snes` machine.

use std::collections::VecDeque;

use ff6_rom::Rom;
use ff6_snes::system::{AUDIO_HZ, FRAME_HZ, HEIGHT, Snes, WIDTH, button};
use wasm_bindgen::prelude::*;

/// `tick` button bits, lowest first: Up, Down, Left, Right, A, B, X, Y, L, R, Start, Select.
const TICK_BUTTONS: [u16; 12] = [
    button::UP,
    button::DOWN,
    button::LEFT,
    button::RIGHT,
    button::A,
    button::B,
    button::X,
    button::Y,
    button::L,
    button::R,
    button::START,
    button::SELECT,
];

/// Size of the cartridge's battery-backed memory.
const SRAM_SIZE: usize = 0x2000;

#[wasm_bindgen]
pub struct WebFf6 {
    snes: Snes,
    /// Sound produced by `tick` and not yet handed out, interleaved left/right.
    audio: VecDeque<i16>,
    scratch: Vec<i16>,
}

fn pad_from_bits(bits: u16) -> u16 {
    TICK_BUTTONS
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .fold(0, |pad, (_, mask)| pad | mask)
}

impl WebFf6 {
    /// [`WebFf6::new`] with a plain error, usable outside a browser.
    pub fn from_rom(rom_bytes: &[u8]) -> Result<WebFf6, String> {
        let rom = Rom::from_bytes(rom_bytes).map_err(|e| e.to_string())?;
        let mut snes = Snes::new(rom.as_bytes().to_vec());
        snes.enable_audio();
        Ok(Self {
            snes,
            audio: VecDeque::new(),
            scratch: Vec::new(),
        })
    }

    /// [`WebFf6::load_sram`] with a plain error, usable outside a browser.
    pub fn restore_sram(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != SRAM_SIZE {
            return Err(format!(
                "battery save is {} bytes; this cartridge's is {SRAM_SIZE} bytes",
                bytes.len()
            ));
        }
        self.snes.m.sram.copy_from_slice(bytes);
        Ok(())
    }
}

#[wasm_bindgen]
impl WebFf6 {
    /// Construct the machine from user-provided FF6 ROM bytes in the browser.
    #[wasm_bindgen(constructor)]
    pub fn new(rom_bytes: &[u8]) -> Result<WebFf6, JsValue> {
        Self::from_rom(rom_bytes).map_err(|e| JsValue::from_str(&e))
    }

    pub fn width(&self) -> usize {
        WIDTH
    }

    pub fn height(&self) -> usize {
        HEIGHT
    }

    /// Frames per second the game runs at (about 60.1).
    pub fn frame_rate(&self) -> f64 {
        FRAME_HZ
    }

    /// Stereo samples per second of the sound from `render_audio_f32` (about 32040).
    pub fn audio_rate(&self) -> f64 {
        AUDIO_HZ
    }

    /// Advance 1 frame (`bits`: 0=Up,1=Down,2=Left,3=Right,4=A,5=B,6=X,7=Y,8=L,9=R,10=Start,11=Select).
    pub fn tick(&mut self, bits: u16) {
        self.snes.m.pad = pad_from_bits(bits);
        self.snes.run_frame();
        self.scratch.clear();
        self.snes.take_audio(&mut self.scratch);
        self.audio.extend(self.scratch.iter().copied());
        // keep at most one second if the page is not collecting sound
        let limit = AUDIO_HZ as usize * 2;
        if self.audio.len() > limit {
            let excess = (self.audio.len() - limit) & !1;
            self.audio.drain(..excess);
        }
    }

    /// Copy out the 256×224 RGBA8 framebuffer for `ImageData` / Canvas2D / WebGL upload.
    pub fn framebuffer_rgba(&self) -> Vec<u8> {
        let mut out = vec![0u8; WIDTH * HEIGHT * 4];
        self.snes.frame_rgba(&mut out);
        out
    }

    /// Stereo samples produced by `tick` and not yet collected.
    pub fn audio_available(&self) -> usize {
        self.audio.len() / 2
    }

    /// Hand out `frames` stereo samples (interleaved f32 L/R, `audio_rate` per second) of the
    /// sound `tick` produced; silence once it runs out.
    pub fn render_audio_f32(&mut self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        for out in &mut buf {
            match self.audio.pop_front() {
                Some(s) => *out = s as f32 / 32768.0,
                None => break,
            }
        }
        buf
    }

    /// The cartridge's battery-backed memory (the game's save slots), to keep between visits.
    pub fn sram(&self) -> Vec<u8> {
        self.snes.m.sram.clone()
    }

    /// Restore battery-backed memory saved earlier with `sram`. Call before the first `tick`.
    pub fn load_sram(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.restore_sram(bytes).map_err(|e| JsValue::from_str(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_bits_map_to_the_console_pad_word() {
        assert_eq!(pad_from_bits(0), 0);
        assert_eq!(pad_from_bits(1 << 4), button::A);
        assert_eq!(pad_from_bits(1 << 0 | 1 << 10), button::UP | button::START);
        assert_eq!(pad_from_bits(0x0FFF), 0xFFF0);
    }

    #[test]
    fn runs_the_rom_and_hands_out_picture_and_sound() {
        let rom =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/ff3.sfc");
        let Ok(bytes) = std::fs::read(rom) else {
            return;
        };
        let mut web = WebFf6::from_rom(&bytes).unwrap();
        assert!(web.restore_sram(&[0; 10]).is_err());
        for _ in 0..600 {
            web.tick(0);
        }
        let fb = web.framebuffer_rgba();
        assert_eq!(fb.len(), 256 * 224 * 4);
        assert!(
            fb.chunks_exact(4)
                .any(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        );
        // at most one second is kept
        assert!(web.audio_available() <= AUDIO_HZ as usize);
        let got = web.audio_available();
        assert!(got > 30_000);
        let audio = web.render_audio_f32(got + 10);
        assert_eq!(audio.len(), (got + 10) * 2);
        assert!(audio[got * 2..].iter().all(|&s| s == 0.0));
        assert_eq!(web.audio_available(), 0);
    }
}
