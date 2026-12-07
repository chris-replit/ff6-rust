//! The console hardware the game's own code runs on: CPU, memory map, video, audio ports.
pub mod cpu;
#[cfg(not(target_arch = "wasm32"))]
pub mod libretro;
pub mod ppu;
pub mod system;
