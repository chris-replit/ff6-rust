#!/usr/bin/env python3
"""Headless libretro snes9x golden capture for FF6 cold New Game (CA/0003).
Captures real SNES WRAM state transitions and keyframe screenshots (256x224)
from cold boot through Title -> War of the Magi -> Narshe Cliff -> Mode 7 March -> Narshe Intro -> First Battle.
"""
import ctypes
import json
import os
import struct
import zlib

CORE_PATH = "/usr/lib/x86_64-linux-gnu/libretro/snes9x_libretro.so"
ROM_PATH = "/workspace/ff6-rust/vanilla/ff3.sfc"
RAW_DIR = "/workspace/ff6-rust/goldens/raw"
MANIFEST_PATH = "/workspace/ff6-rust/goldens/cold_opening_golden.json"

RETRO_MEMORY_SYSTEM_RAM = 2
RETRO_ENVIRONMENT_SET_PIXEL_FORMAT = 10
RETRO_PIXEL_FORMAT_XRGB8888 = 1
RETRO_PIXEL_FORMAT_RGB565 = 2

# Libretro joypad button IDs
BTN_B = 0
BTN_Y = 1
BTN_SELECT = 2
BTN_START = 3
BTN_UP = 4
BTN_DOWN = 5
BTN_LEFT = 6
BTN_RIGHT = 7
BTN_A = 8
BTN_X = 9

class RetroGameInfo(ctypes.Structure):
    _fields_ = [
        ("path", ctypes.c_char_p),
        ("data", ctypes.c_void_p),
        ("size", ctypes.c_size_t),
        ("meta", ctypes.c_char_p),
    ]

last_frame = {"w": 0, "h": 0, "pitch": 0, "buf": b"", "fmt": 0}
joy_state = [0] * 16

@ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_uint, ctypes.c_void_p)
def env_cb(cmd, data):
    if cmd == RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
        fmt = ctypes.cast(data, ctypes.POINTER(ctypes.c_int)).contents.value
        last_frame["fmt"] = fmt
        return fmt in (RETRO_PIXEL_FORMAT_XRGB8888, RETRO_PIXEL_FORMAT_RGB565)
    return False

@ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint, ctypes.c_size_t)
def video_cb(data, width, height, pitch):
    if data:
        last_frame["w"] = width
        last_frame["h"] = height
        last_frame["pitch"] = pitch
        last_frame["buf"] = ctypes.string_at(data, height * pitch)

@ctypes.CFUNCTYPE(None, ctypes.c_int16, ctypes.c_int16)
def audio_cb(l, r):
    pass

@ctypes.CFUNCTYPE(ctypes.c_size_t, ctypes.POINTER(ctypes.c_int16), ctypes.c_size_t)
def audio_batch_cb(data, frames):
    return frames

@ctypes.CFUNCTYPE(None)
def input_poll_cb():
    pass

@ctypes.CFUNCTYPE(ctypes.c_int16, ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_uint)
def input_state_cb(port, device, index, btn_id):
    if port == 0 and btn_id < 16:
        return joy_state[btn_id]
    return 0

def frame_to_rgba():
    w, h, pitch, buf, fmt = last_frame["w"], last_frame["h"], last_frame["pitch"], last_frame["buf"], last_frame["fmt"]
    if not buf or w == 0 or h == 0:
        return 0, 0, b""
    out = bytearray(w * h * 4)
    if fmt == RETRO_PIXEL_FORMAT_RGB565:
        for y in range(h):
            row = buf[y * pitch : y * pitch + w * 2]
            for x in range(w):
                v = row[x * 2] | (row[x * 2 + 1] << 8)
                r = ((v >> 11) & 0x1F) * 255 // 31
                g = ((v >> 5) & 0x3F) * 255 // 63
                b = (v & 0x1F) * 255 // 31
                o = (y * w + x) * 4
                out[o] = r; out[o+1] = g; out[o+2] = b; out[o+3] = 255
    else:
        for y in range(h):
            row = buf[y * pitch : y * pitch + w * 4]
            for x in range(w):
                o = (y * w + x) * 4
                out[o] = row[x*4 + 2]
                out[o+1] = row[x*4 + 1]
                out[o+2] = row[x*4 + 0]
                out[o+3] = 255
    return w, h, bytes(out)

def write_png(path, w, h, rgba):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        raw.extend(rgba[y*w*4 : (y+1)*w*4])
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)

def main():
    os.makedirs(RAW_DIR, exist_ok=True)
    core = ctypes.CDLL(CORE_PATH)
    core.retro_set_environment(env_cb)
    core.retro_set_video_refresh(video_cb)
    core.retro_set_audio_sample(audio_cb)
    core.retro_set_audio_sample_batch(audio_batch_cb)
    core.retro_set_input_poll(input_poll_cb)
    core.retro_set_input_state(input_state_cb)
    core.retro_init()

    rom_bytes = open(ROM_PATH, "rb").read()
    info = RetroGameInfo(ROM_PATH.encode(), ctypes.cast(ctypes.create_string_buffer(rom_bytes), ctypes.c_void_p), len(rom_bytes), None)
    assert core.retro_load_game(ctypes.byref(info)), "retro_load_game failed"

    core.retro_get_memory_data.restype = ctypes.c_void_p
    core.retro_get_memory_size.restype = ctypes.c_size_t
    wram_ptr = core.retro_get_memory_data(RETRO_MEMORY_SYSTEM_RAM)
    wram_size = core.retro_get_memory_size(RETRO_MEMORY_SYSTEM_RAM)
    assert wram_ptr and wram_size >= 0x2000

    def read_wram():
        return ctypes.string_at(wram_ptr, 0x2000)

    def read_state():
        w = read_wram()
        map_id = (w[0x1F64] | (w[0x1F65] << 8)) & 0x01FF
        song_id = w[0x1305]
        # Game mode / battle flag: $0056 = main loop mode / battle trigger
        px, py = w[0x1F66], w[0x1F67]
        ev_bank = w[0x00E7]
        if ev_bank in (0xCA, 0xCB, 0xCC, 0xCD):
            ev_pc = w[0x00E5] | (w[0x00E6] << 8) | (ev_bank << 16)
        elif w[0x12E7] in (0xCA, 0xCB, 0xCC, 0xCD):
            # During `EventCmd_aa` (`OpeningCredits_ext`), `PushDP` (`field/reset.asm:731`)
            # saves zero-page `$00-$FF` (including event PC `$E5-$E7`) to WRAM `$1200-$12FF`.
            ev_pc = w[0x12E5] | (w[0x12E6] << 8) | (w[0x12E7] << 16)
        else:
            ev_pc = w[0x00E5] | (w[0x00E6] << 8) | (ev_bank << 16)
        return {"map_id": map_id, "song_id": song_id, "party_xy": [px, py], "event_pc": f"${ev_pc:06X}"}

    def capture(name, frame_idx):
        w, h, rgba = frame_to_rgba()
        px_count = max(1, w * h)
        non_black = sum(1 for i in range(0, len(rgba), 4) if rgba[i] > 8 or rgba[i+1] > 8 or rgba[i+2] > 8)
        ratio = non_black / px_count
        mean_r = round(sum(rgba[i] for i in range(0, len(rgba), 4)) / px_count, 2)
        mean_g = round(sum(rgba[i+1] for i in range(0, len(rgba), 4)) / px_count, 2)
        mean_b = round(sum(rgba[i+2] for i in range(0, len(rgba), 4)) / px_count, 2)
        png_path = os.path.join(RAW_DIR, f"{name}.png")
        write_png(png_path, w, h, rgba)
        st = read_state()
        entry = {
            "name": name,
            "frame": frame_idx,
            "width": w,
            "height": h,
            "non_black_ratio": round(ratio, 4),
            "mean_rgb": [mean_r, mean_g, mean_b],
            **st,
        }
        print(f"Captured {name} @ f={frame_idx}: {entry}")
        return entry

    def capture_when_lit(name, min_ratio=0.05, max_wait=600):
        for _ in range(max_wait // 10):
            w, h, rgba = frame_to_rgba()
            non_black = sum(1 for i in range(0, len(rgba), 4) if rgba[i] > 8 or rgba[i+1] > 8 or rgba[i+2] > 8)
            if non_black / max(1, w * h) >= min_ratio:
                break
            step(10)
        return capture(name, frame)

    keyframes = []
    map_timeline = []
    song_timeline = []
    sfx_timeline = []
    last_map = None
    last_song = None
    last_sfx = None

    def step(n, hold=None):
        nonlocal frame, last_map, last_song, last_sfx
        for _ in range(n):
            for i in range(16): joy_state[i] = 0
            if hold:
                for b in hold: joy_state[b] = 1
            core.retro_run()
            frame += 1
            w = read_wram()
            # FF6 sound driver writes command param to WRAM $1301 ($1305 holds active song_id;
            # 0xA0 is song-fade param). Record post-New-Game SFX IDs dispatched via $1301.
            sfx_param = w[0x1301]
            if frame >= 2000 and sfx_param != 0 and sfx_param != w[0x1305] and sfx_param != 0xA0 and sfx_param != last_sfx:
                last_sfx = sfx_param
                sfx_timeline.append({"frame": frame, "sfx_id": last_sfx})
            if frame % 15 == 0:
                st = read_state()
                if st["map_id"] != last_map:
                    last_map = st["map_id"]
                    map_timeline.append({"frame": frame, "map_id": last_map})
                if st["song_id"] != last_song:
                    last_song = st["song_id"]
                    song_timeline.append({"frame": frame, "song_id": last_song})

    frame = 0
    # 1. Boot to full FINAL FANTASY III Title Screen (logo + flames + clouds, TitleState_03+ @ f=1950)
    step(1950)
    keyframes.append(capture("01_title_screen", frame))

    # Press Start / A to enter New Game menu and start New Game (CA/0003)
    step(10, [BTN_A])
    step(90)
    step(10, [BTN_A])
    step(120)
    keyframes.append(capture_when_lit("02_prologue_opening"))

    # Advance through War of the Magi Prologue (4 maps + captions) & Narshe Cliff -> Mode 7 March -> Narshe Intro -> First Battle
    captured_map18 = False
    captured_mode7 = False
    captured_narshe = False
    captured_battle = False
    for step_block in range(420):
        st = read_state()
        if captured_narshe and not captured_battle:
            # Walk north up Narshe street onto the first battle trigger ($CC/9B71 -> song 5)
            step(24, [BTN_UP])
            step(6, [BTN_A])
            step(10)
        elif step_block % 2 == 0:
            step(6, [BTN_A])
            step(54)
        else:
            step(60)
        st = read_state()
        if st["map_id"] == 18 and not captured_map18:
            captured_map18 = True
            step(90)
            keyframes.append(capture_when_lit("03_narshe_cliff_map18"))
        if captured_map18 and not captured_mode7 and st["song_id"] == 4:
            captured_mode7 = True
            step(120)
            keyframes.append(capture_when_lit("04_mode7_march"))
        if st["map_id"] == 19 and captured_map18 and not captured_narshe:
            captured_narshe = True
            step(180)
            keyframes.append(capture_when_lit("05_narshe_intro", min_ratio=0.30))
        if captured_narshe and not captured_battle and st["song_id"] == 36:
            captured_battle = True
            step(180)
            keyframes.append(capture_when_lit("06_first_battle", min_ratio=0.10))
            break

    if not captured_battle:
        keyframes.append(capture_when_lit("06_end_capture"))

    song_ids = {e["song_id"] for e in song_timeline}
    sfx_timeline = [e for e in sfx_timeline if e["sfx_id"] not in song_ids]
    manifest = {
        "emulator": "libretro-snes9x",
        "rom_crc32": "0xC0FA0464",
        "total_frames": frame,
        "map_timeline": map_timeline,
        "song_timeline": song_timeline,
        "sfx_timeline": sfx_timeline,
        "keyframes": keyframes,
    }
    with open(MANIFEST_PATH, "w") as f:
        json.dump(manifest, f, indent=2)
    print(f"Wrote manifest to {MANIFEST_PATH} ({len(map_timeline)} map transitions, {len(song_timeline)} song transitions)")
    core.retro_unload_game()
    core.retro_deinit()

if __name__ == "__main__":
    main()
