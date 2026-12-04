//! `ff6-web` — WebAssembly (`wasm-bindgen`) preview shell sharing `ff6-sim`, `ff6-ppu`, and `ff6-apu`.

use ff6_ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ff6_rom::Rom;
use ff6_sim::{Ff6Engine, Joypad};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WebFf6 {
    engine: Ff6Engine,
}

#[wasm_bindgen]
impl WebFf6 {
    /// Construct the engine from user-provided FF6 ROM bytes in the browser.
    #[wasm_bindgen(constructor)]
    pub fn new(rom_bytes: &[u8]) -> Result<WebFf6, JsValue> {
        let rom = Rom::from_bytes(rom_bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(Self {
            engine: Ff6Engine::new_with_apu(rom, false),
        })
    }

    pub fn width(&self) -> usize {
        SCREEN_WIDTH
    }

    pub fn height(&self) -> usize {
        SCREEN_HEIGHT
    }

    /// Advance 1 frame (`bits`: 0=Up,1=Down,2=Left,3=Right,4=A,5=B,6=X,7=Y,8=L,9=R,10=Start,11=Select).
    pub fn tick(&mut self, bits: u16) {
        let joy = Joypad {
            up: (bits & (1 << 0)) != 0,
            down: (bits & (1 << 1)) != 0,
            left: (bits & (1 << 2)) != 0,
            right: (bits & (1 << 3)) != 0,
            a: (bits & (1 << 4)) != 0,
            b: (bits & (1 << 5)) != 0,
            x: (bits & (1 << 6)) != 0,
            y: (bits & (1 << 7)) != 0,
            l: (bits & (1 << 8)) != 0,
            r: (bits & (1 << 9)) != 0,
            start: (bits & (1 << 10)) != 0,
            select: (bits & (1 << 11)) != 0,
        };
        self.engine.tick(joy);
    }

    /// Copy out the 256×224 RGBA8 framebuffer for `ImageData` / Canvas2D / WebGL upload.
    pub fn framebuffer_rgba(&self) -> Vec<u8> {
        self.engine.framebuffer().to_vec()
    }

    /// Render `frames` stereo PCM samples from `ff6-apu` (interleaved f32 L/R) for WebAudio AudioWorklet.
    pub fn render_audio_f32(&mut self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        if let Some(apu) = &mut self.engine.apu {
            apu.render_f32(&mut buf);
        }
        buf
    }
}
