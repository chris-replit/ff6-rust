"""Minimal headless libretro (snes9x) driver used as the real-game reference.

Nothing in here knows about FF6. It boots a ROM, feeds joypad input, and exposes
the framebuffer (as 15-bit BGR555 words, the SNES's native colour depth), WRAM,
VRAM and snes9x save states.
"""
import ctypes
import os

DEFAULT_CORE = os.environ.get(
    "FF6_REF_CORE", "/usr/lib/x86_64-linux-gnu/libretro/snes9x_libretro.so"
)

RETRO_MEMORY_SAVE_RAM = 0
RETRO_MEMORY_SYSTEM_RAM = 2
RETRO_MEMORY_VIDEO_RAM = 3
RETRO_ENVIRONMENT_SET_PIXEL_FORMAT = 10
RETRO_PIXEL_FORMAT_XRGB8888 = 1
RETRO_PIXEL_FORMAT_RGB565 = 2

# libretro joypad ids
BUTTONS = {
    "B": 0, "Y": 1, "SELECT": 2, "START": 3, "UP": 4, "DOWN": 5,
    "LEFT": 6, "RIGHT": 7, "A": 8, "X": 9, "L": 10, "R": 11,
}


class _GameInfo(ctypes.Structure):
    _fields_ = [
        ("path", ctypes.c_char_p),
        ("data", ctypes.c_void_p),
        ("size", ctypes.c_size_t),
        ("meta", ctypes.c_char_p),
    ]


class Core:
    def __init__(self, rom_path, core_path=DEFAULT_CORE):
        self.frame = 0
        self._fb = None  # (w, h, pitch, bytes, fmt)
        self._fmt = RETRO_PIXEL_FORMAT_RGB565
        self._pad = [0] * 16

        @ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_uint, ctypes.c_void_p)
        def env_cb(cmd, data):
            if cmd == RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
                self._fmt = ctypes.cast(data, ctypes.POINTER(ctypes.c_int)).contents.value
                return self._fmt in (RETRO_PIXEL_FORMAT_XRGB8888, RETRO_PIXEL_FORMAT_RGB565)
            return False

        @ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint, ctypes.c_size_t)
        def video_cb(data, width, height, pitch):
            if data:
                self._fb = (width, height, pitch, ctypes.string_at(data, height * pitch))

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
                return self._pad[btn_id]
            return 0

        self._cbs = (env_cb, video_cb, audio_cb, audio_batch_cb, input_poll_cb, input_state_cb)
        core = ctypes.CDLL(core_path)
        core.retro_set_environment(env_cb)
        core.retro_set_video_refresh(video_cb)
        core.retro_set_audio_sample(audio_cb)
        core.retro_set_audio_sample_batch(audio_batch_cb)
        core.retro_set_input_poll(input_poll_cb)
        core.retro_set_input_state(input_state_cb)
        core.retro_init()
        core.retro_get_memory_data.restype = ctypes.c_void_p
        core.retro_get_memory_size.restype = ctypes.c_size_t
        core.retro_serialize_size.restype = ctypes.c_size_t
        core.retro_serialize.restype = ctypes.c_bool
        core.retro_serialize.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        core.retro_unserialize.restype = ctypes.c_bool
        core.retro_unserialize.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        self._rom = ctypes.create_string_buffer(open(rom_path, "rb").read())
        info = _GameInfo(rom_path.encode(), ctypes.cast(self._rom, ctypes.c_void_p), len(self._rom) - 1, None)
        if not core.retro_load_game(ctypes.byref(info)):
            raise RuntimeError("retro_load_game failed")
        self.core = core
        self._wram_ptr = None

    # -- running ---------------------------------------------------------
    def run(self, frames=1, hold=()):
        for i in range(16):
            self._pad[i] = 0
        for name in hold:
            self._pad[BUTTONS[name]] = 1
        for _ in range(frames):
            self.core.retro_run()
            self.frame += 1

    # -- memory ----------------------------------------------------------
    def _mem(self, region):
        ptr = self.core.retro_get_memory_data(region)
        size = self.core.retro_get_memory_size(region)
        return ctypes.string_at(ptr, size) if ptr and size else b""

    def wram(self):
        """Full 128 KiB work RAM ($7E0000-$7FFFFF)."""
        return self._mem(RETRO_MEMORY_SYSTEM_RAM)

    def peek(self, addr, n=1):
        """Read n bytes of WRAM at offset addr (0 = $7E0000) without copying all of it."""
        if self._wram_ptr is None:
            self._wram_ptr = self.core.retro_get_memory_data(RETRO_MEMORY_SYSTEM_RAM)
        return ctypes.string_at(self._wram_ptr + addr, n)

    def vram(self):
        return self._mem(RETRO_MEMORY_VIDEO_RAM)

    def sram(self):
        return self._mem(RETRO_MEMORY_SAVE_RAM)

    # -- save states -----------------------------------------------------
    def save_state(self):
        size = self.core.retro_serialize_size()
        buf = ctypes.create_string_buffer(size)
        if not self.core.retro_serialize(buf, size):
            raise RuntimeError("retro_serialize failed")
        return buf.raw

    def load_state(self, blob):
        buf = ctypes.create_string_buffer(blob, len(blob))
        if not self.core.retro_unserialize(buf, len(blob)):
            raise RuntimeError("retro_unserialize failed")

    # -- video -----------------------------------------------------------
    def frame_bgr555(self):
        """Returns (w, h, [u16 BGR555 per pixel]) for the last rendered frame."""
        if not self._fb:
            return 0, 0, []
        w, h, pitch, buf = self._fb
        out = [0] * (w * h)
        if self._fmt == RETRO_PIXEL_FORMAT_RGB565:
            for y in range(h):
                row = memoryview(buf)[y * pitch: y * pitch + w * 2].cast("H")
                base = y * w
                for x in range(w):
                    v = row[x]
                    # snes9x widens 5-bit green to 6 bits; drop the extra low bit again.
                    out[base + x] = ((v >> 11) & 0x1F) | (((v >> 6) & 0x1F) << 5) | ((v & 0x1F) << 10)
        else:
            for y in range(h):
                row = memoryview(buf)[y * pitch: y * pitch + w * 4]
                base = y * w
                for x in range(w):
                    b, g, r = row[x * 4], row[x * 4 + 1], row[x * 4 + 2]
                    out[base + x] = (r >> 3) | ((g >> 3) << 5) | ((b >> 3) << 10)
        return w, h, out
