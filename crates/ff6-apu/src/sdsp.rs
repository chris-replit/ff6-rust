//! Accurate Sony S-DSP (32 kHz, 8-voice BRR ADPCM + ADSR/GAIN + 4-point Gaussian + 8-tap FIR Echo + Noise)
//! implementing all 7 verified hardware accuracy fixes from the FF6 ROM Dossier.

/// Global envelope counter period (Fix 2: exact hardware period 30720, NOT 32768).
pub const GLOBAL_COUNTER_PERIOD: u32 = 30720;

/// Exact 512-entry SNES S-DSP Gaussian interpolation table.
#[rustfmt::skip]
pub const GAUSS_TABLE: [i32; 512] = [
    0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000,
    0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000,
    0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001,
    0x001, 0x001, 0x001, 0x002, 0x002, 0x002, 0x002, 0x002,
    0x002, 0x002, 0x003, 0x003, 0x003, 0x003, 0x003, 0x004,
    0x004, 0x004, 0x004, 0x004, 0x005, 0x005, 0x005, 0x005,
    0x006, 0x006, 0x006, 0x006, 0x007, 0x007, 0x007, 0x008,
    0x008, 0x008, 0x009, 0x009, 0x009, 0x00A, 0x00A, 0x00A,
    0x00B, 0x00B, 0x00B, 0x00C, 0x00C, 0x00D, 0x00D, 0x00E,
    0x00E, 0x00F, 0x00F, 0x00F, 0x010, 0x010, 0x011, 0x011,
    0x012, 0x013, 0x013, 0x014, 0x014, 0x015, 0x015, 0x016,
    0x017, 0x017, 0x018, 0x018, 0x019, 0x01A, 0x01B, 0x01B,
    0x01C, 0x01D, 0x01D, 0x01E, 0x01F, 0x020, 0x020, 0x021,
    0x022, 0x023, 0x024, 0x024, 0x025, 0x026, 0x027, 0x028,
    0x029, 0x02A, 0x02B, 0x02C, 0x02D, 0x02E, 0x02F, 0x030,
    0x031, 0x032, 0x033, 0x034, 0x035, 0x036, 0x037, 0x038,
    0x03A, 0x03B, 0x03C, 0x03D, 0x03E, 0x040, 0x041, 0x042,
    0x043, 0x045, 0x046, 0x047, 0x049, 0x04A, 0x04C, 0x04D,
    0x04E, 0x050, 0x051, 0x053, 0x054, 0x056, 0x057, 0x059,
    0x05A, 0x05C, 0x05E, 0x05F, 0x061, 0x063, 0x064, 0x066,
    0x068, 0x06A, 0x06B, 0x06D, 0x06F, 0x071, 0x073, 0x075,
    0x076, 0x078, 0x07A, 0x07C, 0x07E, 0x080, 0x082, 0x084,
    0x086, 0x089, 0x08B, 0x08D, 0x08F, 0x091, 0x093, 0x096,
    0x098, 0x09A, 0x09C, 0x09F, 0x0A1, 0x0A3, 0x0A6, 0x0A8,
    0x0AB, 0x0AD, 0x0AF, 0x0B2, 0x0B4, 0x0B7, 0x0BA, 0x0BC,
    0x0BF, 0x0C1, 0x0C4, 0x0C7, 0x0C9, 0x0CC, 0x0CF, 0x0D2,
    0x0D4, 0x0D7, 0x0DA, 0x0DD, 0x0E0, 0x0E3, 0x0E6, 0x0E9,
    0x0EC, 0x0EF, 0x0F2, 0x0F5, 0x0F8, 0x0FB, 0x0FE, 0x101,
    0x104, 0x107, 0x10B, 0x10E, 0x111, 0x114, 0x118, 0x11B,
    0x11E, 0x122, 0x125, 0x129, 0x12C, 0x130, 0x133, 0x137,
    0x13A, 0x13E, 0x141, 0x145, 0x148, 0x14C, 0x150, 0x153,
    0x157, 0x15B, 0x15F, 0x162, 0x166, 0x16A, 0x16E, 0x172,
    0x176, 0x17A, 0x17D, 0x181, 0x185, 0x189, 0x18D, 0x191,
    0x195, 0x19A, 0x19E, 0x1A2, 0x1A6, 0x1AA, 0x1AE, 0x1B2,
    0x1B7, 0x1BB, 0x1BF, 0x1C3, 0x1C8, 0x1CC, 0x1D0, 0x1D5,
    0x1D9, 0x1DD, 0x1E2, 0x1E6, 0x1EB, 0x1EF, 0x1F3, 0x1F8,
    0x1FC, 0x201, 0x205, 0x20A, 0x20F, 0x213, 0x218, 0x21C,
    0x221, 0x226, 0x22A, 0x22F, 0x233, 0x238, 0x23D, 0x241,
    0x246, 0x24B, 0x250, 0x254, 0x259, 0x25E, 0x263, 0x267,
    0x26C, 0x271, 0x276, 0x27B, 0x280, 0x284, 0x289, 0x28E,
    0x293, 0x298, 0x29D, 0x2A2, 0x2A6, 0x2AB, 0x2B0, 0x2B5,
    0x2BA, 0x2BF, 0x2C4, 0x2C9, 0x2CE, 0x2D3, 0x2D8, 0x2DC,
    0x2E1, 0x2E6, 0x2EB, 0x2F0, 0x2F5, 0x2FA, 0x2FF, 0x304,
    0x309, 0x30E, 0x313, 0x318, 0x31D, 0x322, 0x326, 0x32B,
    0x330, 0x335, 0x33A, 0x33F, 0x344, 0x349, 0x34E, 0x353,
    0x357, 0x35C, 0x361, 0x366, 0x36B, 0x370, 0x374, 0x379,
    0x37E, 0x383, 0x388, 0x38C, 0x391, 0x396, 0x39B, 0x39F,
    0x3A4, 0x3A9, 0x3AD, 0x3B2, 0x3B7, 0x3BB, 0x3C0, 0x3C5,
    0x3C9, 0x3CE, 0x3D2, 0x3D7, 0x3DC, 0x3E0, 0x3E5, 0x3E9,
    0x3ED, 0x3F2, 0x3F6, 0x3FB, 0x3FF, 0x403, 0x408, 0x40C,
    0x410, 0x415, 0x419, 0x41D, 0x421, 0x425, 0x42A, 0x42E,
    0x432, 0x436, 0x43A, 0x43E, 0x442, 0x446, 0x44A, 0x44E,
    0x452, 0x455, 0x459, 0x45D, 0x461, 0x465, 0x468, 0x46C,
    0x470, 0x473, 0x477, 0x47A, 0x47E, 0x481, 0x485, 0x488,
    0x48C, 0x48F, 0x492, 0x496, 0x499, 0x49C, 0x49F, 0x4A2,
    0x4A6, 0x4A9, 0x4AC, 0x4AF, 0x4B2, 0x4B5, 0x4B7, 0x4BA,
    0x4BD, 0x4C0, 0x4C3, 0x4C5, 0x4C8, 0x4CB, 0x4CD, 0x4D0,
    0x4D2, 0x4D5, 0x4D7, 0x4DA, 0x4DC, 0x4DE, 0x4E1, 0x4E3,
    0x4E5, 0x4E7, 0x4EA, 0x4EC, 0x4EE, 0x4F0, 0x4F2, 0x4F4,
    0x4F6, 0x4F8, 0x4FA, 0x4FB, 0x4FD, 0x4FF, 0x501, 0x503,
    0x504, 0x506, 0x508, 0x509, 0x50B, 0x50C, 0x50E, 0x50F,
    0x510, 0x512, 0x513, 0x514, 0x516, 0x517, 0x518, 0x519,
    0x51A, 0x51B, 0x51C, 0x51D, 0x51E, 0x51F, 0x520, 0x521,
    0x522, 0x522, 0x523, 0x524, 0x524, 0x525, 0x526, 0x526,
];

/// Hardware envelope rate periods (32 rates; rate 0 = never).
const COUNTER_RATES: [u32; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

const COUNTER_OFFSETS: [u32; 32] = [
    1, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040,
    536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0,
];

#[inline]
pub fn clamp16(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}

/// Fix 1: BRR decode clamps to signed 16-bit, then wraps to signed 15-bit (`(clamp16(s) << 17) >> 17`).
#[inline]
pub fn brr_clamp_and_wrap15(s: i32) -> i16 {
    let c = clamp16(s);
    ((c << 17) >> 17) as i16
}

/// Fix 4: 4-point S-DSP Gaussian interpolation — wraps first 3 terms to 16-bit, then clamps & masks `& !1` (15-bit).
#[inline]
pub fn gaussian_interpolate(interp_idx: usize, s0: i32, s1: i32, s2: i32, s3: i32) -> i32 {
    let i = interp_idx & 0xFF;
    let t0 = (GAUSS_TABLE[0x0FF - i] * s0) >> 11;
    let t1 = (GAUSS_TABLE[0x1FF - i] * s1) >> 11;
    let t2 = (GAUSS_TABLE[0x100 + i] * s2) >> 11;
    let t3 = (GAUSS_TABLE[i] * s3) >> 11;
    // Wrap sum of first 3 terms to signed 16-bit, add 4th term, clamp to 16-bit, mask bit 0
    let sum3 = ((t0 + t1 + t2) as i16) as i32;
    clamp16(sum3 + t3) & !1
}

/// Fix 3: Signed 15-bit LFSR noise output (`(noise << 17) >> 16`).
#[inline]
pub fn lfsr_to_signed15(noise: i32) -> i32 {
    (noise << 17) >> 16
}

/// Decode a single 4-sample BRR group (2 bytes = 4 nibbles) with exact filter math and Fix 1 wrap.
pub fn decode_brr_nibble(nibble: i32, shift: u8, filter: u8, prev1: i32, prev2: i32) -> i16 {
    let mut s = if shift <= 12 {
        (nibble << shift) >> 1
    } else {
        (nibble & !0x07) << 9 // invalid shift 13..15 hardware behavior
    };

    // Hardware filter equations (all operating on 15-bit wrapped previous samples)
    match filter {
        0 => {}
        1 => {
            s += prev1 + ((-prev1) >> 4);
        }
        2 => {
            s += (prev1 << 1) + ((-((prev1 << 1) + prev1)) >> 5);
            s -= prev2;
            s += prev2 >> 4;
        }
        3 => {
            s += (prev1 << 1) + ((-(prev1 + (prev1 << 2) + (prev1 << 3))) >> 6);
            s -= prev2;
            s += (prev2 + (prev2 << 1)) >> 4;
        }
        _ => unreachable!(),
    }

    brr_clamp_and_wrap15(s)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvMode {
    Release,
    Attack,
    Decay,
    Sustain,
}

#[derive(Debug, Clone)]
pub struct Voice {
    pub brr_addr: u16,
    pub brr_offset: u8,
    pub buf: [i16; 12],
    pub buf_pos: usize,
    pub interp_pos: u16,
    pub env: i32,
    pub env_mode: EnvMode,
    pub kon_delay: u8,
    pub outx: i32,
    pub envx: u8,
    pub brr_header: u8,
    /// Fix 5: Remaining 4-sample groups to drain after END=1, LOOP=0 (3 groups = 12 samples).
    pub drain_groups: u8,
    pub prev1: i32,
    pub prev2: i32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            brr_addr: 0,
            brr_offset: 1,
            buf: [0; 12],
            buf_pos: 0,
            interp_pos: 0,
            env: 0,
            env_mode: EnvMode::Release,
            kon_delay: 0,
            outx: 0,
            envx: 0,
            brr_header: 0,
            drain_groups: 0,
            prev1: 0,
            prev2: 0,
        }
    }
}

#[derive(Clone)]
pub struct SDsp {
    pub regs: [u8; 128],
    pub voices: [Voice; 8],
    pub global_counter: u32,
    pub noise: i32,
    pub echo_hist_l: [i32; 8],
    pub echo_hist_r: [i32; 8],
    pub echo_hist_pos: usize,
    pub echo_offset: usize,
    pub echo_length: usize,
    pub kon_latch: u8,
    pub kof_latch: u8,
    pub endx: u8,
    /// What a read of each register returns to the SPC700 in the reference emulator: the last
    /// value written to it, or [`POWER_ON_REGS`] if it was never written. The DSP's own updates
    /// of ENVX/OUTX/ENDX are not visible there.
    pub ext: [u8; 128],
}

/// Register values the reference emulator's DSP reports after power-on, before the program
/// writes anything. FF6's sound driver reads EDL (`$7D`) during its start-up and waits for a
/// time that depends on it.
#[rustfmt::skip]
pub const POWER_ON_REGS: [u8; 128] = [
    0x45,0x8B,0x5A,0x9A,0xE4,0x82,0x1B,0x78,0x00,0x00,0xAA,0x96,0x89,0x0E,0xE0,0x80,
    0x2A,0x49,0x3D,0xBA,0x14,0xA0,0xAC,0xC5,0x00,0x00,0x51,0xBB,0x9C,0x4E,0x7B,0xFF,
    0xF4,0xFD,0x57,0x32,0x37,0xD9,0x42,0x22,0x00,0x00,0x5B,0x3C,0x9F,0x1B,0x87,0x9A,
    0x6F,0x27,0xAF,0x7B,0xE5,0x68,0x0A,0xD9,0x00,0x00,0x9A,0xC5,0x9C,0x4E,0x7B,0xFF,
    0xEA,0x21,0x78,0x4F,0xDD,0xED,0x24,0x14,0x00,0x00,0x77,0xB1,0xD1,0x36,0xC1,0x67,
    0x52,0x57,0x46,0x3D,0x59,0xF4,0x87,0xA4,0x00,0x00,0x7E,0x44,0x00,0x4E,0x7B,0xFF,
    0x75,0xF5,0x06,0x97,0x10,0xC3,0x24,0xBB,0x00,0x00,0x7B,0x7A,0xE0,0x60,0x12,0x0F,
    0xF7,0x74,0x1C,0xE5,0x39,0x3D,0x73,0xC1,0x00,0x00,0x7A,0xB3,0xFF,0x4E,0x7B,0xFF,
];

impl Default for SDsp {
    fn default() -> Self {
        Self::new()
    }
}

impl SDsp {
    pub fn new() -> Self {
        let mut regs = [0u8; 128];
        regs[0x6C] = 0xE0; // FLG: reset + mute + echo disable
        Self {
            regs,
            voices: std::array::from_fn(|_| Voice::default()),
            global_counter: 0,
            noise: 0x4000,
            echo_hist_l: [0; 8],
            echo_hist_r: [0; 8],
            echo_hist_pos: 0,
            echo_offset: 0,
            echo_length: 0,
            kon_latch: 0,
            kof_latch: 0,
            ext: POWER_ON_REGS,
            endx: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn read_reg(&self, addr: u8) -> u8 {
        let a = (addr & 0x7F) as usize;
        if a == 0x7C {
            return self.endx;
        }
        self.regs[a]
    }

    pub fn write_reg(&mut self, addr: u8, val: u8) {
        if addr >= 0x80 {
            return;
        }
        let a = addr as usize;
        self.regs[a] = val;
        self.ext[a] = val;
        match a {
            0x4C => self.kon_latch |= val,
            0x5C => self.kof_latch = val,
            0x7C => self.endx = 0, // any write to ENDX clears all bits
            _ => {}
        }
    }

    #[inline]
    pub fn counter_ticks(&self, rate: usize) -> bool {
        let r = rate & 0x1F;
        if r == 0 {
            return false;
        }
        ((self.global_counter + COUNTER_OFFSETS[r]) % COUNTER_RATES[r]) == 0
    }

    /// Advance the S-DSP by 1 sample (32 kHz) and return `(left, right)` signed 16-bit PCM.
    pub fn step_sample(&mut self, ram: &mut [u8; 65536]) -> (i16, i16) {
        let flg = self.regs[0x6C];

        // Fix 2: Global envelope counter period is 30720 (not 32768)
        self.global_counter = if self.global_counter == 0 {
            GLOBAL_COUNTER_PERIOD - 1
        } else {
            self.global_counter - 1
        };

        // Update LFSR noise generator
        let noise_rate = (flg & 0x1F) as usize;
        if self.counter_ticks(noise_rate) {
            let feedback = ((self.noise << 13) ^ (self.noise << 14)) & 0x4000;
            self.noise = feedback | (self.noise >> 1);
        }

        // Fix 6 (part 2): FLG bit 7 soft-resets all voices to release / env=0
        if (flg & 0x80) != 0 {
            for v in &mut self.voices {
                v.env_mode = EnvMode::Release;
                v.env = 0;
                v.kon_delay = 0;
            }
        }

        let dir_base = (self.regs[0x5D] as u16) << 8;
        let pmon = self.regs[0x2D];
        let non = self.regs[0x3D];
        let eon = self.regs[0x4D];
        let kon = self.kon_latch;
        self.kon_latch = 0;
        let kof = self.kof_latch;

        let mut main_l: i32 = 0;
        let mut main_r: i32 = 0;
        let mut echo_l: i32 = 0;
        let mut echo_r: i32 = 0;
        let mut prev_outx: i32 = 0;

        for vi in 0..8 {
            let base = vi << 4;
            let bit = 1u8 << vi;

            // Key-On trigger
            if (kon & bit) != 0 && (flg & 0x80) == 0 {
                let srcn = self.regs[base | 0x04] as u16;
                let dir_addr = dir_base.wrapping_add(srcn.wrapping_mul(4)) as usize;
                let start_addr =
                    u16::from_le_bytes([ram[dir_addr & 0xFFFF], ram[(dir_addr + 1) & 0xFFFF]]);
                let v = &mut self.voices[vi];
                v.brr_addr = start_addr;
                v.brr_offset = 1;
                v.buf = [0; 12];
                v.buf_pos = 0;
                v.interp_pos = 0;
                v.env = 0;
                v.env_mode = EnvMode::Attack;
                v.kon_delay = 5;
                v.drain_groups = 0;
                v.prev1 = 0;
                v.prev2 = 0;
                self.endx &= !bit;
            }

            // Fix 6 (part 1): KOF ($5C) is level-sensitive once KON delay finishes
            if self.voices[vi].kon_delay == 0 && (kof & bit) != 0 {
                self.voices[vi].env_mode = EnvMode::Release;
            }

            // Pitch calculation + optional pitch modulation (PMON)
            let mut pitch =
                (self.regs[base | 0x02] as i32) | (((self.regs[base | 0x03] & 0x3F) as i32) << 8);
            if vi > 0 && (pmon & bit) != 0 {
                let factor = (prev_outx >> 5) + 0x400;
                pitch = (pitch * factor) >> 10;
            }
            pitch = pitch.clamp(0, 0x3FFF);

            // KON delay / BRR decoding
            if self.voices[vi].kon_delay > 0 {
                self.voices[vi].kon_delay -= 1;
                if self.voices[vi].kon_delay == 3 {
                    self.decode_next_brr_group(vi, ram, dir_base, bit);
                } else if self.voices[vi].kon_delay == 2 {
                    self.decode_next_brr_group(vi, ram, dir_base, bit);
                } else if self.voices[vi].kon_delay == 1 {
                    self.decode_next_brr_group(vi, ram, dir_base, bit);
                }
                self.voices[vi].outx = 0;
                self.voices[vi].envx = 0;
                self.regs[base | 0x08] = 0;
                self.regs[base | 0x09] = 0;
                prev_outx = 0;
                continue;
            }

            // Sample generation: Noise (Fix 3) or 4-point Gaussian (Fix 4)
            let sample = if (non & bit) != 0 {
                lfsr_to_signed15(self.noise)
            } else {
                let v = &self.voices[vi];
                let idx = ((v.interp_pos >> 4) & 0xFF) as usize;
                let base_pos = (v.buf_pos + ((v.interp_pos >> 12) as usize)) % 12;
                let s0 = v.buf[base_pos] as i32;
                let s1 = v.buf[(base_pos + 1) % 12] as i32;
                let s2 = v.buf[(base_pos + 2) % 12] as i32;
                let s3 = v.buf[(base_pos + 3) % 12] as i32;
                gaussian_interpolate(idx, s0, s1, s2, s3)
            };

            // Apply envelope
            let out = ((sample * self.voices[vi].env) >> 11) & !1;
            self.voices[vi].outx = out;
            self.voices[vi].envx = (self.voices[vi].env >> 4) as u8;
            self.regs[base | 0x08] = self.voices[vi].envx;
            self.regs[base | 0x09] = (out >> 8) as u8;
            prev_outx = out;

            // Advance pitch counter & decode next 4-sample BRR group when crossing 0x4000
            let next_pos = (self.voices[vi].interp_pos as u32) + (pitch as u32);
            if next_pos >= 0x4000 {
                self.voices[vi].interp_pos = (next_pos & 0x3FFF) as u16;
                self.voices[vi].buf_pos = (self.voices[vi].buf_pos + 4) % 12;
                self.decode_next_brr_group(vi, ram, dir_base, bit);
            } else {
                self.voices[vi].interp_pos = next_pos as u16;
            }

            // Update ADSR / GAIN envelope
            self.step_envelope(vi);

            // Mix to Main & Echo buses
            let voll = (self.regs[base] as i8) as i32;
            let volr = (self.regs[base | 0x01] as i8) as i32;
            main_l = clamp16(main_l + ((out * voll) >> 7));
            main_r = clamp16(main_r + ((out * volr) >> 7));
            if (eon & bit) != 0 {
                echo_l = clamp16(echo_l + ((out * voll) >> 7));
                echo_r = clamp16(echo_r + ((out * volr) >> 7));
            }
        }

        // 8-tap FIR Echo (Fix 4 wrap-then-clamp)
        let esa = (self.regs[0x6D] as usize) << 8;
        let echo_addr = (esa + self.echo_offset) & 0xFFFF;
        let in_l = i16::from_le_bytes([ram[echo_addr], ram[(echo_addr + 1) & 0xFFFF]]) as i32 >> 1;
        let in_r =
            i16::from_le_bytes([ram[(echo_addr + 2) & 0xFFFF], ram[(echo_addr + 3) & 0xFFFF]])
                as i32
                >> 1;

        self.echo_hist_l[self.echo_hist_pos] = in_l;
        self.echo_hist_r[self.echo_hist_pos] = in_r;

        let mut fir_l: i32 = 0;
        let mut fir_r: i32 = 0;
        for tap in 0..7 {
            let coef = (self.regs[(tap << 4) | 0x0F] as i8) as i32;
            let h_idx = (self.echo_hist_pos + 1 + tap) & 7;
            fir_l = ((fir_l + ((self.echo_hist_l[h_idx] * coef) >> 6)) as i16) as i32;
            fir_r = ((fir_r + ((self.echo_hist_r[h_idx] * coef) >> 6)) as i16) as i32;
        }
        let coef7 = (self.regs[0x7F] as i8) as i32;
        let fir_out_l = clamp16(fir_l + ((self.echo_hist_l[self.echo_hist_pos] * coef7) >> 6)) & !1;
        let fir_out_r = clamp16(fir_r + ((self.echo_hist_r[self.echo_hist_pos] * coef7) >> 6)) & !1;
        self.echo_hist_pos = (self.echo_hist_pos + 1) & 7;

        // Write echo back to ARAM if ECEN (FLG bit 5) == 0
        let efb = (self.regs[0x0D] as i8) as i32;
        if (flg & 0x20) == 0 {
            let fb_l = (clamp16(echo_l + ((fir_out_l * efb) >> 7)) & !1) as i16;
            let fb_r = (clamp16(echo_r + ((fir_out_r * efb) >> 7)) & !1) as i16;
            let bl = fb_l.to_le_bytes();
            let br = fb_r.to_le_bytes();
            ram[echo_addr] = bl[0];
            ram[(echo_addr + 1) & 0xFFFF] = bl[1];
            ram[(echo_addr + 2) & 0xFFFF] = br[0];
            ram[(echo_addr + 3) & 0xFFFF] = br[1];
        }

        if self.echo_offset == 0 {
            self.echo_length = ((self.regs[0x7D] & 0x0F) as usize) << 11;
        }
        self.echo_offset += 4;
        if self.echo_offset >= self.echo_length {
            self.echo_offset = 0;
        }

        // Master output mix + MUTE (FLG bit 6)
        if (flg & 0x40) != 0 {
            return (0, 0);
        }
        let mvoll = (self.regs[0x0C] as i8) as i32;
        let mvolr = (self.regs[0x1C] as i8) as i32;
        let evoll = (self.regs[0x2C] as i8) as i32;
        let evolr = (self.regs[0x3C] as i8) as i32;

        let out_l = clamp16(((main_l * mvoll) >> 7) + ((fir_out_l * evoll) >> 7)) as i16;
        let out_r = clamp16(((main_r * mvolr) >> 7) + ((fir_out_r * evolr) >> 7)) as i16;
        (out_l, out_r)
    }

    fn decode_next_brr_group(&mut self, vi: usize, ram: &[u8; 65536], dir_base: u16, bit: u8) {
        let v = &mut self.voices[vi];

        // Fix 5: Non-looping BRR END=1, LOOP=0 drains 3 remaining 4-sample groups (12 samples) before silencing
        if v.drain_groups > 0 {
            let write_base = (v.buf_pos + 8) % 12;
            for k in 0..4 {
                v.buf[(write_base + k) % 12] = 0;
            }
            v.drain_groups -= 1;
            if v.drain_groups == 0 {
                v.env_mode = EnvMode::Release;
                v.env = 0;
            }
            return;
        }

        let header = ram[v.brr_addr as usize];
        v.brr_header = header;
        let shift = header >> 4;
        let filter = (header >> 2) & 0x03;

        let write_base = (v.buf_pos + 8) % 12;
        let mut p1 = v.prev1;
        let mut p2 = v.prev2;
        for byte_i in 0..2 {
            let b = ram[v.brr_addr.wrapping_add(v.brr_offset as u16 + byte_i as u16) as usize];
            let hi = ((b as i8) >> 4) as i32;
            let lo = (((b << 4) as i8) >> 4) as i32;

            let s0 = decode_brr_nibble(hi, shift, filter, p1, p2);
            p2 = p1;
            p1 = s0 as i32;
            v.buf[(write_base + byte_i * 2) % 12] = s0;

            let s1 = decode_brr_nibble(lo, shift, filter, p1, p2);
            p2 = p1;
            p1 = s1 as i32;
            v.buf[(write_base + byte_i * 2 + 1) % 12] = s1;
        }
        v.prev1 = p1;
        v.prev2 = p2;

        v.brr_offset += 2;
        if v.brr_offset >= 9 {
            v.brr_offset = 1;
            let end_flag = (header & 0x01) != 0;
            let loop_flag = (header & 0x02) != 0;
            if end_flag {
                self.endx |= bit;
                if loop_flag {
                    let srcn = self.regs[(vi << 4) | 0x04] as u16;
                    let dir_addr =
                        dir_base.wrapping_add(srcn.wrapping_mul(4)).wrapping_add(2) as usize;
                    v.brr_addr =
                        u16::from_le_bytes([ram[dir_addr & 0xFFFF], ram[(dir_addr + 1) & 0xFFFF]]);
                } else {
                    // Begin 3-group (12-sample) ring buffer drain instead of immediate silence
                    v.drain_groups = 3;
                }
            } else {
                v.brr_addr = v.brr_addr.wrapping_add(9);
            }
        }
    }

    fn step_envelope(&mut self, vi: usize) {
        let base = vi << 4;
        let adsr1 = self.regs[base | 0x05];
        let adsr2 = self.regs[base | 0x06];
        let gain = self.regs[base | 0x07];

        let mode = self.voices[vi].env_mode;
        if mode == EnvMode::Release {
            self.voices[vi].env = (self.voices[vi].env - 8).max(0);
            return;
        }

        let mut env = self.voices[vi].env;
        let rate: usize;
        if (adsr1 & 0x80) != 0 {
            // ADSR mode
            match mode {
                EnvMode::Attack => {
                    let ar = (adsr1 & 0x0F) as usize;
                    rate = ar * 2 + 1;
                    if self.counter_ticks(rate) {
                        env += if ar == 15 { 1024 } else { 32 };
                        if env >= 0x7FF {
                            env = 0x7FF;
                            self.voices[vi].env_mode = EnvMode::Decay;
                        }
                    }
                }
                EnvMode::Decay => {
                    let dr = ((adsr1 >> 4) & 0x07) as usize;
                    rate = dr * 2 + 16;
                    if self.counter_ticks(rate) {
                        env -= ((env - 1) >> 8) + 1;
                    }
                    // Fix 7: ADSR decay-to-sustain triggers when (env >> 8) == (adsr2 >> 5)
                    if (env >> 8) == ((adsr2 >> 5) as i32) {
                        self.voices[vi].env_mode = EnvMode::Sustain;
                    }
                }
                EnvMode::Sustain => {
                    rate = (adsr2 & 0x1F) as usize;
                    if self.counter_ticks(rate) {
                        env -= ((env - 1) >> 8) + 1;
                    }
                }
                EnvMode::Release => {}
            }
        } else {
            // GAIN mode
            if (gain & 0x80) == 0 {
                env = ((gain & 0x7F) as i32) << 4;
            } else {
                rate = (gain & 0x1F) as usize;
                if self.counter_ticks(rate) {
                    match (gain >> 5) & 0x03 {
                        0 => env -= 32,
                        1 => env -= ((env - 1) >> 8) + 1,
                        2 => env += 32,
                        3 => env += if env < 0x600 { 32 } else { 8 },
                        _ => unreachable!(),
                    }
                }
            }
        }

        self.voices[vi].env = env.clamp(0, 0x7FF);
    }
}
