//! libretro front: lets the reference harness (`tools/ref/capture_ref.py`) drive this machine
//! through the same API, probes and script it uses for the reference emulator.

use crate::system::{HEIGHT, Snes, WIDTH};
use std::ffi::{c_char, c_uint, c_void};
use std::sync::Mutex;

type EnvFn = extern "C" fn(c_uint, *mut c_void) -> bool;
type VideoFn = extern "C" fn(*const c_void, c_uint, c_uint, usize);
type AudioFn = extern "C" fn(i16, i16);
type AudioBatchFn = extern "C" fn(*const i16, usize) -> usize;
type PollFn = extern "C" fn();
type StateFn = extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

#[repr(C)]
pub struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[derive(Default)]
struct Front {
    env: Option<EnvFn>,
    video: Option<VideoFn>,
    poll: Option<PollFn>,
    state: Option<StateFn>,
    snes: Option<Box<Snes>>,
}

// The harness drives the core from one thread; the mutex only satisfies `static`.
unsafe impl Send for Front {}

static FRONT: Mutex<Front> = Mutex::new(Front {
    env: None,
    video: None,
    poll: None,
    state: None,
    snes: None,
});

const MEMORY_SAVE_RAM: c_uint = 0;
const MEMORY_SYSTEM_RAM: c_uint = 2;
const MEMORY_VIDEO_RAM: c_uint = 3;
const SET_PIXEL_FORMAT: c_uint = 10;
const PIXEL_FORMAT_RGB565: i32 = 2;
const DEVICE_JOYPAD: c_uint = 1;

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_environment(f: EnvFn) {
    FRONT.lock().unwrap().env = Some(f);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_video_refresh(f: VideoFn) {
    FRONT.lock().unwrap().video = Some(f);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample(_f: AudioFn) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample_batch(_f: AudioBatchFn) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_poll(f: PollFn) {
    FRONT.lock().unwrap().poll = Some(f);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_state(f: StateFn) {
    FRONT.lock().unwrap().state = Some(f);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_init() {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_deinit() {
    FRONT.lock().unwrap().snes = None;
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_api_version() -> c_uint {
    1
}

/// # Safety
/// `info` must point to a valid `retro_game_info` whose `data`/`size` describe the ROM image.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_load_game(info: *const GameInfo) -> bool {
    let mut front = FRONT.lock().unwrap();
    let info = unsafe { &*info };
    if info.data.is_null() || info.size < 0x10000 {
        return false;
    }
    let mut rom = unsafe { std::slice::from_raw_parts(info.data as *const u8, info.size) }.to_vec();
    // a 512-byte copier header, if present
    if rom.len() % 0x8000 == 512 {
        rom.drain(..512);
    }
    if let Some(env) = front.env {
        let mut fmt = PIXEL_FORMAT_RGB565;
        env(SET_PIXEL_FORMAT, &mut fmt as *mut i32 as *mut c_void);
    }
    front.snes = Some(Box::new(Snes::new(rom)));
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_unload_game() {
    FRONT.lock().unwrap().snes = None;
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_run() {
    let mut front = FRONT.lock().unwrap();
    let (poll, state, video) = (front.poll, front.state, front.video);
    let Some(snes) = front.snes.as_mut() else {
        return;
    };
    if let Some(poll) = poll {
        poll();
    }
    let mut pad = 0u16;
    if let Some(state) = state {
        // libretro ids 0-11 are B Y Select Start Up Down Left Right A X L R: the console's order
        for id in 0..12 {
            if state(0, DEVICE_JOYPAD, 0, id) != 0 {
                pad |= 0x8000 >> id;
            }
        }
    }
    snes.m.pad = pad;
    snes.run_frame();
    if let Some(video) = video {
        video(
            snes.m.frame.as_ptr() as *const c_void,
            WIDTH as c_uint,
            HEIGHT as c_uint,
            WIDTH * 2,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_data(id: c_uint) -> *mut c_void {
    let mut front = FRONT.lock().unwrap();
    let Some(snes) = front.snes.as_mut() else {
        return std::ptr::null_mut();
    };
    match id {
        MEMORY_SAVE_RAM => snes.m.sram.as_mut_ptr() as *mut c_void,
        MEMORY_SYSTEM_RAM => snes.m.wram.as_mut_ptr() as *mut c_void,
        MEMORY_VIDEO_RAM => snes.m.ppu.vram.as_mut_ptr() as *mut c_void,
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_size(id: c_uint) -> usize {
    let front = FRONT.lock().unwrap();
    let Some(snes) = front.snes.as_ref() else {
        return 0;
    };
    match id {
        MEMORY_SAVE_RAM => snes.m.sram.len(),
        MEMORY_SYSTEM_RAM => snes.m.wram.len(),
        MEMORY_VIDEO_RAM => snes.m.ppu.vram.len(),
        _ => 0,
    }
}

/// A snapshot in the block layout `tools/ref/ff6_probe.py` reads from the reference emulator:
/// a `PPU` block with CGRAM (big-endian words) at offset 64 and OAM at 2003, and a `FIL` block
/// holding the last value written to each I/O register at its own address.
///
/// This is for the probes only. Restoring a snapshot is not implemented yet, so
/// `retro_unserialize` reports failure.
fn snapshot(snes: &Snes) -> Vec<u8> {
    let mut ppu = vec![0u8; 2003 + 544];
    for (i, c) in snes.m.ppu.cgram.iter().enumerate() {
        ppu[64 + i * 2..64 + i * 2 + 2].copy_from_slice(&c.to_be_bytes());
    }
    ppu[2003..].copy_from_slice(&snes.m.ppu.oam);
    let mut fil = vec![0u8; 0x8000];
    fil[0x2100..0x2140].copy_from_slice(&snes.m.ppu.regs);
    fil[0x4200..0x4380].copy_from_slice(&snes.m.io_written);
    let mut out = Vec::new();
    for (name, data) in [("PPU", &ppu), ("FIL", &fil)] {
        out.extend_from_slice(format!("{name}:{:06}:", data.len()).as_bytes());
        out.extend_from_slice(data);
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_serialize_size() -> usize {
    let front = FRONT.lock().unwrap();
    front.snes.as_ref().map_or(0, |s| snapshot(s).len())
}

/// # Safety
/// `data` must be valid for `size` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
    let front = FRONT.lock().unwrap();
    let Some(snes) = front.snes.as_ref() else {
        return false;
    };
    let blob = snapshot(snes);
    if blob.len() > size {
        return false;
    }
    unsafe { std::ptr::copy_nonoverlapping(blob.as_ptr(), data as *mut u8, blob.len()) };
    true
}

/// # Safety
/// Always fails; see [`snapshot`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_unserialize(_data: *const c_void, _size: usize) -> bool {
    eprintln!("ff6-snes: restoring a snapshot is not implemented");
    false
}

/// Diagnostic, not part of libretro: CPU registers and beam position as 12 little-endian
/// words (PB, DB, P, A, D, S, X, Y, PC, cycles into the line, line, emulation flag).
///
/// # Safety
/// `out` must be valid for 12 `u16` writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ff6_debug_cpu(out: *mut u16) {
    let front = FRONT.lock().unwrap();
    let Some(s) = front.snes.as_ref() else { return };
    let c = &s.cpu;
    let v = [
        c.pbr as u16,
        c.dbr as u16,
        c.p as u16,
        c.a,
        c.d,
        c.s,
        c.x,
        c.y,
        c.pc,
        s.m.h_cycles() as u16,
        s.m.v_counter(),
        c.e as u16,
    ];
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, 12) };
}

/// Diagnostic, not part of libretro: copies the audio processor's 64 KiB of memory to `ram`
/// and its registers (PC, A, X, Y, SP, PSW) to `regs`.
///
/// # Safety
/// `ram` must be valid for 65536 bytes and `regs` for 6 `u16` writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ff6_debug_apu(ram: *mut u8, regs: *mut u16) {
    let front = FRONT.lock().unwrap();
    let Some(s) = front.snes.as_ref() else { return };
    let a = &s.m.apu;
    let v = [
        a.pc,
        a.a as u16,
        a.x as u16,
        a.y as u16,
        a.sp as u16,
        a.psw as u16,
    ];
    unsafe {
        std::ptr::copy_nonoverlapping(a.ram.as_ptr(), ram, 65536);
        std::ptr::copy_nonoverlapping(v.as_ptr(), regs, 6);
    }
}
