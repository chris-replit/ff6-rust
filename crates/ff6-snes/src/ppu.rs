//! Register-level picture processor: VRAM, CGRAM, OAM and the `$2100-$213F` registers, drawn
//! one scanline at a time from whatever the game's code has written.
//!
//! Supported background modes are 0, 1, 3 and 7. The others (offset-per-tile and the
//! high-resolution modes) are reported on stderr and draw no backgrounds.

const BG_OPAQUE: u16 = 0x100;
const PRIO_SHIFT: u16 = 9;

/// Layer ids used for window and colour-math selection.
const OBJ: usize = 4;
const BACKDROP: usize = 5;
const COLOR_WINDOW: usize = 5;

const OBJ_SIZES: [[(u32, u32); 2]; 8] = [
    [(8, 8), (16, 16)],
    [(8, 8), (32, 32)],
    [(8, 8), (64, 64)],
    [(16, 16), (32, 32)],
    [(16, 16), (64, 64)],
    [(32, 32), (64, 64)],
    [(16, 32), (32, 64)],
    [(16, 32), (32, 32)],
];

/// Front-to-back drawing order as (layer, priority).
const ORDER_MODE0: &[(usize, u16)] = &[
    (OBJ, 3),
    (0, 1),
    (1, 1),
    (OBJ, 2),
    (0, 0),
    (1, 0),
    (OBJ, 1),
    (2, 1),
    (3, 1),
    (OBJ, 0),
    (2, 0),
    (3, 0),
];
const ORDER_MODE1: &[(usize, u16)] = &[
    (OBJ, 3),
    (0, 1),
    (1, 1),
    (OBJ, 2),
    (0, 0),
    (1, 0),
    (OBJ, 1),
    (2, 1),
    (OBJ, 0),
    (2, 0),
];
const ORDER_MODE1_BG3: &[(usize, u16)] = &[
    (2, 1),
    (OBJ, 3),
    (0, 1),
    (1, 1),
    (OBJ, 2),
    (0, 0),
    (1, 0),
    (OBJ, 1),
    (OBJ, 0),
    (2, 0),
];
const ORDER_MODE3: &[(usize, u16)] = &[
    (OBJ, 3),
    (0, 1),
    (OBJ, 2),
    (1, 1),
    (OBJ, 1),
    (0, 0),
    (OBJ, 0),
    (1, 0),
];
const ORDER_MODE7: &[(usize, u16)] = &[(OBJ, 3), (OBJ, 2), (OBJ, 1), (0, 0), (OBJ, 0)];
const ORDER_OBJ_ONLY: &[(usize, u16)] = &[(OBJ, 3), (OBJ, 2), (OBJ, 1), (OBJ, 0)];

#[derive(Clone)]
pub struct Ppu {
    pub vram: Vec<u8>,
    pub cgram: [u16; 256],
    pub oam: [u8; 544],
    /// Last value written to each of `$2100-$213F`.
    pub regs: [u8; 0x40],

    forced_blank: bool,
    brightness: u8,
    /// Highest brightness written since the start of vertical blank. The reference picks its
    /// capped addition from this (`IPPU.MaxBrightness`, snes9x tile.cpp).
    max_brightness: u8,
    obsel: u8,
    oam_addr: u16,
    oam_reload: u16,
    oam_latch: u8,
    oam_rotation: bool,
    first_sprite: u8,
    bgmode: u8,
    bg3_prio: bool,
    tile16: [bool; 4],
    mosaic_size: u32,
    mosaic_en: [bool; 4],
    mosaic_start: u32,
    sc_base: [u32; 4],
    sc_size: [u8; 4],
    chr_base: [u32; 4],
    hofs: [u16; 4],
    vofs: [u16; 4],
    bgofs_latch: u8,
    m7_latch: u8,
    m7hofs: u16,
    m7vofs: u16,
    m7: [i16; 4],
    m7x: u16,
    m7y: u16,
    m7sel: u8,
    vmain: u8,
    vram_addr: u16,
    vram_buf: u16,
    cg_addr: u8,
    cg_flip: bool,
    cg_latch: u8,
    cg_read_flip: bool,
    wsel: [u8; 6],
    wh: [u8; 4],
    wlog: [u8; 6],
    tm: u8,
    ts: u8,
    tmw: u8,
    tsw: u8,
    cgwsel: u8,
    cgadsub: u8,
    fixed: u16,
    hlatch: u16,
    vlatch: u16,
    latched: bool,
    oph_flip: bool,
    opv_flip: bool,
    range_over: bool,
    time_over: bool,
    pub field: bool,
    open1: u8,
    open2: u8,
    warned_mode: u8,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    pub fn new() -> Self {
        Ppu {
            vram: vec![0; 0x10000],
            cgram: [0; 256],
            oam: [0; 544],
            regs: [0; 0x40],
            forced_blank: true,
            brightness: 0,
            max_brightness: 0,
            obsel: 0,
            oam_addr: 0,
            oam_reload: 0,
            oam_latch: 0,
            oam_rotation: false,
            first_sprite: 0,
            bgmode: 0,
            bg3_prio: false,
            tile16: [false; 4],
            mosaic_size: 1,
            mosaic_en: [false; 4],
            mosaic_start: 0,
            sc_base: [0; 4],
            sc_size: [0; 4],
            chr_base: [0; 4],
            hofs: [0; 4],
            vofs: [0; 4],
            bgofs_latch: 0,
            m7_latch: 0,
            m7hofs: 0,
            m7vofs: 0,
            m7: [0; 4],
            m7x: 0,
            m7y: 0,
            m7sel: 0,
            vmain: 0,
            vram_addr: 0,
            vram_buf: 0,
            cg_addr: 0,
            cg_flip: false,
            cg_latch: 0,
            cg_read_flip: false,
            wsel: [0; 6],
            wh: [0; 4],
            wlog: [0; 6],
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            cgwsel: 0,
            cgadsub: 0,
            fixed: 0,
            hlatch: 0,
            vlatch: 0,
            latched: false,
            oph_flip: false,
            opv_flip: false,
            range_over: false,
            time_over: false,
            field: false,
            open1: 0,
            open2: 0,
            warned_mode: 0xFF,
        }
    }

    fn vram_word(&self, addr: u32) -> u16 {
        let a = ((addr & 0x7FFF) << 1) as usize;
        self.vram[a] as u16 | (self.vram[a + 1] as u16) << 8
    }

    fn vram_target(&self) -> u32 {
        let a = self.vram_addr as u32;
        match (self.vmain >> 2) & 3 {
            0 => a,
            1 => (a & 0xFF00) | ((a & 0x001F) << 3) | ((a >> 5) & 7),
            2 => (a & 0xFE00) | ((a & 0x003F) << 3) | ((a >> 6) & 7),
            _ => (a & 0xFC00) | ((a & 0x007F) << 3) | ((a >> 7) & 7),
        }
    }

    fn vram_step(&self) -> u16 {
        match self.vmain & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        }
    }

    /// The start of vertical blank reloads the OAM address unless the screen is blanked.
    pub fn vblank_start(&mut self) {
        self.max_brightness = self.brightness;
        if !self.forced_blank {
            self.oam_addr = (self.oam_reload & 0x1FF) << 1;
            self.first_sprite = if self.oam_rotation {
                ((self.oam_addr >> 1) & 0x7F) as u8
            } else {
                0
            };
        }
    }

    pub fn frame_start(&mut self) {
        self.range_over = false;
        self.time_over = false;
    }

    pub fn latch_counters(&mut self, h: u16, v: u16) {
        self.hlatch = h;
        self.vlatch = v;
        self.latched = true;
    }

    pub fn write(&mut self, reg: u8, val: u8, v_counter: u16) {
        self.regs[(reg & 0x3F) as usize] = val;
        match reg {
            0x00 => {
                self.forced_blank = val & 0x80 != 0;
                self.brightness = val & 0x0F;
                self.max_brightness = self.max_brightness.max(self.brightness);
            }
            0x01 => self.obsel = val,
            0x02 => {
                self.oam_reload = (self.oam_reload & 0x100) | val as u16;
                self.oam_addr = (self.oam_reload & 0x1FF) << 1;
                if self.oam_rotation {
                    self.first_sprite = ((self.oam_addr >> 1) & 0x7F) as u8;
                }
            }
            0x03 => {
                self.oam_reload = (self.oam_reload & 0xFF) | ((val as u16 & 1) << 8);
                self.oam_rotation = val & 0x80 != 0;
                self.oam_addr = (self.oam_reload & 0x1FF) << 1;
                self.first_sprite = if self.oam_rotation {
                    ((self.oam_addr >> 1) & 0x7F) as u8
                } else {
                    0
                };
            }
            0x04 => {
                let a = self.oam_addr as usize;
                if a >= 0x200 {
                    self.oam[0x200 | (a & 0x1F)] = val;
                } else if a & 1 == 0 {
                    self.oam_latch = val;
                } else {
                    self.oam[a - 1] = self.oam_latch;
                    self.oam[a] = val;
                }
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
            }
            0x05 => {
                self.bgmode = val & 7;
                self.bg3_prio = val & 0x08 != 0;
                for i in 0..4 {
                    self.tile16[i] = val & (0x10 << i) != 0;
                }
            }
            0x06 => {
                self.mosaic_size = (val >> 4) as u32 + 1;
                for i in 0..4 {
                    self.mosaic_en[i] = val & (1 << i) != 0;
                }
                self.mosaic_start = if v_counter > 224 { 0 } else { v_counter as u32 };
            }
            0x07..=0x0A => {
                let i = (reg - 0x07) as usize;
                self.sc_base[i] = ((val as u32) & 0xFC) << 8;
                self.sc_size[i] = val & 3;
            }
            0x0B => {
                self.chr_base[0] = (val as u32 & 0x0F) << 12;
                self.chr_base[1] = (val as u32 >> 4) << 12;
            }
            0x0C => {
                self.chr_base[2] = (val as u32 & 0x0F) << 12;
                self.chr_base[3] = (val as u32 >> 4) << 12;
            }
            0x0D | 0x0F | 0x11 | 0x13 => {
                let i = ((reg - 0x0D) / 2) as usize;
                self.hofs[i] =
                    (val as u16) << 8 | (self.bgofs_latch & !7) as u16 | ((self.hofs[i] >> 8) & 7);
                self.bgofs_latch = val;
                if reg == 0x0D {
                    self.m7hofs = (val as u16) << 8 | self.m7_latch as u16;
                    self.m7_latch = val;
                }
            }
            0x0E | 0x10 | 0x12 | 0x14 => {
                let i = ((reg - 0x0E) / 2) as usize;
                self.vofs[i] = (val as u16) << 8 | self.bgofs_latch as u16;
                self.bgofs_latch = val;
                if reg == 0x0E {
                    self.m7vofs = (val as u16) << 8 | self.m7_latch as u16;
                    self.m7_latch = val;
                }
            }
            0x15 => self.vmain = val,
            0x16 => {
                self.vram_addr = (self.vram_addr & 0xFF00) | val as u16;
                self.vram_buf = self.vram_word(self.vram_target());
            }
            0x17 => {
                self.vram_addr = (self.vram_addr & 0x00FF) | (val as u16) << 8;
                self.vram_buf = self.vram_word(self.vram_target());
            }
            0x18 => {
                let a = ((self.vram_target() & 0x7FFF) << 1) as usize;
                self.vram[a] = val;
                if self.vmain & 0x80 == 0 {
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step());
                }
            }
            0x19 => {
                let a = ((self.vram_target() & 0x7FFF) << 1) as usize;
                self.vram[a + 1] = val;
                if self.vmain & 0x80 != 0 {
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step());
                }
            }
            0x1A => self.m7sel = val,
            0x1B..=0x1E => {
                self.m7[(reg - 0x1B) as usize] = ((val as u16) << 8 | self.m7_latch as u16) as i16;
                self.m7_latch = val;
            }
            0x1F => {
                self.m7x = (val as u16) << 8 | self.m7_latch as u16;
                self.m7_latch = val;
            }
            0x20 => {
                self.m7y = (val as u16) << 8 | self.m7_latch as u16;
                self.m7_latch = val;
            }
            0x21 => {
                self.cg_addr = val;
                self.cg_flip = false;
                self.cg_read_flip = false;
            }
            0x22 => {
                if !self.cg_flip {
                    self.cg_latch = val;
                } else {
                    self.cgram[self.cg_addr as usize] =
                        (val as u16 & 0x7F) << 8 | self.cg_latch as u16;
                    self.cg_addr = self.cg_addr.wrapping_add(1);
                }
                self.cg_flip = !self.cg_flip;
            }
            0x23 => {
                self.wsel[0] = val & 0x0F;
                self.wsel[1] = val >> 4;
            }
            0x24 => {
                self.wsel[2] = val & 0x0F;
                self.wsel[3] = val >> 4;
            }
            0x25 => {
                self.wsel[OBJ] = val & 0x0F;
                self.wsel[COLOR_WINDOW] = val >> 4;
            }
            0x26..=0x29 => self.wh[(reg - 0x26) as usize] = val,
            0x2A => {
                for i in 0..4 {
                    self.wlog[i] = (val >> (i * 2)) & 3;
                }
            }
            0x2B => {
                self.wlog[OBJ] = val & 3;
                self.wlog[COLOR_WINDOW] = (val >> 2) & 3;
            }
            0x2C => self.tm = val,
            0x2D => self.ts = val,
            0x2E => self.tmw = val,
            0x2F => self.tsw = val,
            0x30 => self.cgwsel = val,
            0x31 => self.cgadsub = val,
            0x32 => {
                let c = (val & 0x1F) as u16;
                if val & 0x20 != 0 {
                    self.fixed = (self.fixed & !0x001F) | c;
                }
                if val & 0x40 != 0 {
                    self.fixed = (self.fixed & !0x03E0) | c << 5;
                }
                if val & 0x80 != 0 {
                    self.fixed = (self.fixed & !0x7C00) | c << 10;
                }
            }
            _ => {}
        }
    }

    /// Reads of `$2134-$213F`. Returns `None` for write-only registers (open bus).
    /// Read a register. `None` means the register drives nothing and the caller's bus value
    /// stands. The reference keeps two latches of the last value each half of the PPU drove;
    /// write-only registers and the unused bits of some readable ones return them.
    pub fn read(&mut self, reg: u8) -> Option<u8> {
        let v = match reg {
            0x04..=0x06
            | 0x08..=0x0A
            | 0x14..=0x16
            | 0x18..=0x1A
            | 0x24..=0x26
            | 0x28..=0x2A
            | 0x37 => return Some(self.open1),
            0x34..=0x36 => {
                let r = (self.m7[0] as i32) * ((self.m7[1] >> 8) as i8 as i32);
                (r >> ((reg - 0x34) * 8)) as u8
            }
            0x38 => {
                let a = self.oam_addr as usize;
                let v = if a >= 0x200 {
                    self.oam[0x200 | (a & 0x1F)]
                } else {
                    self.oam[a]
                };
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
                v
            }
            0x39 => {
                let v = self.vram_buf as u8;
                if self.vmain & 0x80 == 0 {
                    self.vram_buf = self.vram_word(self.vram_target());
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step());
                }
                v
            }
            0x3A => {
                let v = (self.vram_buf >> 8) as u8;
                if self.vmain & 0x80 != 0 {
                    self.vram_buf = self.vram_word(self.vram_target());
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step());
                }
                v
            }
            0x3B => {
                let c = self.cgram[self.cg_addr as usize];
                let v = if !self.cg_read_flip {
                    c as u8
                } else {
                    self.cg_addr = self.cg_addr.wrapping_add(1);
                    (self.open2 & 0x80) | ((c >> 8) as u8 & 0x7F)
                };
                self.cg_read_flip = !self.cg_read_flip;
                self.open2 = v;
                return Some(v);
            }
            0x3C => {
                let v = if self.oph_flip {
                    (self.open2 & 0xFE) | ((self.hlatch >> 8) as u8 & 1)
                } else {
                    self.hlatch as u8
                };
                self.oph_flip = !self.oph_flip;
                self.open2 = v;
                return Some(v);
            }
            0x3D => {
                let v = if self.opv_flip {
                    (self.open2 & 0xFE) | ((self.vlatch >> 8) as u8 & 1)
                } else {
                    self.vlatch as u8
                };
                self.opv_flip = !self.opv_flip;
                self.open2 = v;
                return Some(v);
            }
            0x3E => {
                (self.open1 & 0x10)
                    | (self.time_over as u8) << 7
                    | (self.range_over as u8) << 6
                    | 0x01
            }
            0x3F => {
                let v = (self.open2 & 0x20)
                    | (self.field as u8) << 7
                    | (self.latched as u8) << 6
                    | 0x03;
                self.latched = false;
                self.oph_flip = false;
                self.opv_flip = false;
                self.open2 = v;
                return Some(v);
            }
            _ => return None,
        };
        self.open1 = v;
        Some(v)
    }

    /// One background's scanline: per pixel `BG_OPAQUE | priority << 9 | palette index`, or 0.
    fn render_bg(&self, bg: usize, bpp: u32, pal_base: u16, line: u32, out: &mut [u16; 256]) {
        let hofs = self.hofs[bg] as u32;
        let yy = line + self.vofs[bg] as u32;
        let shift = if self.tile16[bg] { 4 } else { 3 };
        let wide = self.sc_size[bg] & 1 != 0;
        let tall = self.sc_size[bg] & 2 != 0;
        let ty = yy >> shift;
        let mut x = -((hofs & 7) as i32);
        let mut px = hofs & !7;
        while x < 256 {
            let tx = px >> shift;
            let mut base = self.sc_base[bg];
            if wide && tx & 32 != 0 {
                base += 0x400;
            }
            if tall && ty & 32 != 0 {
                base += if wide { 0x800 } else { 0x400 };
            }
            let word = self.vram_word(base + (ty & 31) * 32 + (tx & 31));
            let hflip = word & 0x4000 != 0;
            let vflip = word & 0x8000 != 0;
            let mut tile = (word & 0x3FF) as u32;
            if self.tile16[bg] {
                if ((px >> 3) & 1 != 0) != hflip {
                    tile += 1;
                }
                if ((yy >> 3) & 1 != 0) != vflip {
                    tile += 16;
                }
                tile &= 0x3FF;
            }
            let row = if vflip { 7 - (yy & 7) } else { yy & 7 };
            let addr = self.chr_base[bg] + tile * (bpp * 4) + row;
            let mut planes = [0u8; 8];
            for p in 0..(bpp / 2) as usize {
                let w = self.vram_word(addr + p as u32 * 8);
                planes[p * 2] = w as u8;
                planes[p * 2 + 1] = (w >> 8) as u8;
            }
            let pal = ((word >> 10) & 7) as u16;
            let tag = BG_OPAQUE | ((word >> 13) & 1) << PRIO_SHIFT;
            for i in 0..8 {
                let sx = x + i;
                if !(0..256).contains(&sx) {
                    continue;
                }
                let bit = if hflip { i } else { 7 - i };
                let mut pix = 0u16;
                for p in 0..bpp as usize {
                    pix |= (((planes[p] >> bit) & 1) as u16) << p;
                }
                if pix != 0 {
                    let idx = if bpp == 8 {
                        pix
                    } else {
                        pal_base + (pal << bpp) + pix
                    };
                    out[sx as usize] = tag | (idx & 0xFF);
                }
            }
            x += 8;
            px += 8;
        }
    }

    fn render_mode7(&self, line: u32, out: &mut [u16; 256]) {
        let clip = |v: i32| {
            if v & 0x2000 != 0 {
                v | !0x3FF
            } else {
                v & 0x3FF
            }
        };
        let s13 = |v: u16| ((v as i32) << 19) >> 19;
        let (a, b, c, d) = (
            self.m7[0] as i32,
            self.m7[1] as i32,
            self.m7[2] as i32,
            self.m7[3] as i32,
        );
        let (cx, cy) = (s13(self.m7x), s13(self.m7y));
        let (ho, vo) = (s13(self.m7hofs), s13(self.m7vofs));
        let yy = if self.m7sel & 2 != 0 {
            255 - line as i32
        } else {
            line as i32
        };
        let bb = ((b * yy) & !63) + ((b * clip(vo - cy)) & !63) + (cx << 8);
        let dd = ((d * yy) & !63) + ((d * clip(vo - cy)) & !63) + (cy << 8);
        let aa = (a * clip(ho - cx)) & !63;
        let cc = (c * clip(ho - cx)) & !63;
        for x in 0..256 {
            let xx = if self.m7sel & 1 != 0 { 255 - x } else { x };
            let mut px = (aa + a * xx + bb) >> 8;
            let mut py = (cc + c * xx + dd) >> 8;
            let outside = (px | py) & !0x3FF != 0;
            let mut tile = 0;
            match self.m7sel >> 6 {
                2 if outside => continue,
                3 if outside => {}
                _ => {
                    px &= 0x3FF;
                    py &= 0x3FF;
                    tile = self.vram[(((py >> 3) * 128 + (px >> 3)) << 1) as usize] as i32;
                }
            }
            let pix = self.vram[(((tile * 64 + (py & 7) * 8 + (px & 7)) << 1) + 1) as usize];
            if pix != 0 {
                out[x as usize] = BG_OPAQUE | pix as u16;
            }
        }
    }

    /// Sprites on one scanline: `BG_OPAQUE | priority << 9 | palette index (128-255)`, or 0.
    fn render_obj(&mut self, line: u32, out: &mut [u16; 256]) {
        let sizes = OBJ_SIZES[(self.obsel >> 5) as usize];
        let base = (self.obsel as u32 & 3) << 13;
        let name_gap = (((self.obsel as u32 >> 3) & 3) + 1) << 12;
        let mut picked = [0u8; 32];
        let mut n = 0;
        for k in 0..128u32 {
            let i = ((self.first_sprite as u32 + k) & 127) as usize;
            let hi = (self.oam[512 + i / 4] >> ((i % 4) * 2)) & 3;
            let (w, h) = sizes[(hi >> 1) as usize];
            let y = self.oam[i * 4 + 1] as u32;
            if (line.wrapping_sub(1).wrapping_sub(y) & 0xFF) >= h {
                continue;
            }
            let mut x = self.oam[i * 4] as i32 | ((hi as i32 & 1) << 8);
            if x > 255 {
                x -= 512;
            }
            if x + w as i32 <= 0 {
                continue;
            }
            if n == 32 {
                self.range_over = true;
                break;
            }
            picked[n] = i as u8;
            n += 1;
        }
        let mut tiles_left = 34;
        for &i in picked[..n].iter().rev() {
            let i = i as usize;
            let hi = (self.oam[512 + i / 4] >> ((i % 4) * 2)) & 3;
            let (w, h) = sizes[(hi >> 1) as usize];
            let mut x = self.oam[i * 4] as i32 | ((hi as i32 & 1) << 8);
            if x > 255 {
                x -= 512;
            }
            let y = self.oam[i * 4 + 1] as u32;
            let tile = self.oam[i * 4 + 2] as u32;
            let attr = self.oam[i * 4 + 3];
            let mut row = line.wrapping_sub(1).wrapping_sub(y) & 0xFF;
            if attr & 0x80 != 0 {
                row = h - 1 - row;
            }
            let pal = ((attr >> 1) & 7) as u16;
            let tag = BG_OPAQUE | (((attr >> 4) & 3) as u16) << PRIO_SHIFT | 0x80 | pal << 4;
            let table = base + if attr & 1 != 0 { name_gap } else { 0 };
            for col in 0..w / 8 {
                let sx0 = x + (col * 8) as i32;
                if sx0 <= -8 || sx0 >= 256 {
                    continue;
                }
                if tiles_left == 0 {
                    self.time_over = true;
                    break;
                }
                tiles_left -= 1;
                let tcol = if attr & 0x40 != 0 {
                    w / 8 - 1 - col
                } else {
                    col
                };
                let t = ((tile & 0xF0) + ((row >> 3) << 4)) & 0xF0 | ((tile & 0x0F) + tcol) & 0x0F;
                let addr = table + (t << 4) + (row & 7);
                let w0 = self.vram_word(addr);
                let w1 = self.vram_word(addr + 8);
                let planes = [w0 as u8, (w0 >> 8) as u8, w1 as u8, (w1 >> 8) as u8];
                for b in 0..8 {
                    let sx = sx0 + b;
                    if !(0..256).contains(&sx) {
                        continue;
                    }
                    let bit = if attr & 0x40 != 0 { b } else { 7 - b };
                    let mut pix = 0u16;
                    for (p, plane) in planes.iter().enumerate() {
                        pix |= (((plane >> bit) & 1) as u16) << p;
                    }
                    if pix != 0 {
                        out[sx as usize] = tag | pix;
                    }
                }
            }
        }
    }

    fn window_mask(&self, layer: usize, out: &mut [bool; 256]) {
        let sel = self.wsel[layer];
        let one = |en: bool, inv: bool, l: u8, r: u8, x: usize| -> bool {
            debug_assert!(en);
            let inside = x >= l as usize && x <= r as usize;
            inside != inv
        };
        let (e1, i1, e2, i2) = (sel & 2 != 0, sel & 1 != 0, sel & 8 != 0, sel & 4 != 0);
        for (x, o) in out.iter_mut().enumerate() {
            *o = match (e1, e2) {
                (false, false) => false,
                (true, false) => one(true, i1, self.wh[0], self.wh[1], x),
                (false, true) => one(true, i2, self.wh[2], self.wh[3], x),
                (true, true) => {
                    let a = one(true, i1, self.wh[0], self.wh[1], x);
                    let b = one(true, i2, self.wh[2], self.wh[3], x);
                    match self.wlog[layer] {
                        0 => a | b,
                        1 => a & b,
                        2 => a ^ b,
                        _ => !(a ^ b),
                    }
                }
            };
        }
    }

    /// A palette colour as the reference emulator holds it: scaled by the brightness register
    /// *before* colour math (hardware does it after), rounding to nearest, and packed as RGB565
    /// with the 5-bit green in bits 6-10 and its top bit repeated in bit 5.
    fn bright(&self, c: u16) -> u16 {
        let b = self.brightness as u16;
        let f = |v: u16| (v * b + 7) / 15;
        let (r, g, bl) = (f(c & 0x1F), f((c >> 5) & 0x1F), f((c >> 10) & 0x1F));
        r << 11 | g << 6 | (g & 0x10) << 1 | bl
    }

    /// Draw scanline `line` (1-224) as 256 RGB565 pixels in the reference emulator's layout
    /// (5-bit green in bits 6-10, its top bit repeated in bit 5).
    pub fn render_line(&mut self, line: u32, out: &mut [u16]) {
        if self.forced_blank || self.brightness == 0 {
            out[..256].fill(0);
            return;
        }
        let mut bg = [[0u16; 256]; 4];
        let mut obj = [0u16; 256];
        let order: &[(usize, u16)] = match self.bgmode {
            0 => ORDER_MODE0,
            1 if self.bg3_prio => ORDER_MODE1_BG3,
            1 => ORDER_MODE1,
            3 => ORDER_MODE3,
            7 => ORDER_MODE7,
            m => {
                if self.warned_mode != m {
                    eprintln!(
                        "ff6-snes: background mode {m} is not implemented; backgrounds not drawn"
                    );
                    self.warned_mode = m;
                }
                ORDER_OBJ_ONLY
            }
        };
        let shown = self.tm | self.ts;
        let bpps: [u32; 4] = match self.bgmode {
            0 => [2, 2, 2, 2],
            1 => [4, 4, 2, 0],
            3 => [8, 4, 0, 0],
            7 => [8, 0, 0, 0],
            _ => [0; 4],
        };
        for i in 0..4 {
            if bpps[i] == 0 || shown & (1 << i) == 0 {
                continue;
            }
            // A mosaic block repeats its top row; blocks are anchored where $2106 was written.
            let mut src = line;
            let size = self.mosaic_size;
            let mosaic = self.mosaic_en[i] && size > 1;
            if mosaic {
                let row = line - 1;
                src = row - (row.wrapping_sub(self.mosaic_start) % size) + 1;
            }
            if self.bgmode == 7 {
                self.render_mode7(src, &mut bg[i]);
            } else {
                let pal_base = if self.bgmode == 0 { i as u16 * 32 } else { 0 };
                self.render_bg(i, bpps[i], pal_base, src, &mut bg[i]);
            }
            if mosaic {
                for x in 0..256 {
                    bg[i][x] = bg[i][x - x % size as usize];
                }
            }
        }
        if shown & 0x10 != 0 {
            self.render_obj(line, &mut obj);
        }
        let mut win = [[false; 256]; 6];
        for (l, w) in win.iter_mut().enumerate() {
            self.window_mask(l, w);
        }
        let pick = |x: usize, enable: u8, masked: u8| -> Option<(usize, u16)> {
            for &(layer, prio) in order {
                if enable & (1 << layer) == 0 || (masked & (1 << layer) != 0 && win[layer][x]) {
                    continue;
                }
                let v = if layer == OBJ { obj[x] } else { bg[layer][x] };
                if v & BG_OPAQUE != 0 && (v >> PRIO_SHIFT) == prio {
                    return Some((layer, v & 0xFF));
                }
            }
            None
        };
        let region = |mode: u8, inside: bool| match mode {
            0 => false,
            1 => !inside,
            2 => inside,
            _ => true,
        };
        let fixed = self.bright(self.fixed);
        let subtract = self.cgadsub & 0x80 != 0;
        let halve = self.cgadsub & 0x40 != 0;
        let sub_screen = self.cgwsel & 2 != 0;
        // The reference switches to an addition that stops at the brightest displayable level
        // when the screen has not been at full brightness this frame (snes9x tile.cpp).
        let cap = (self.max_brightness != 15).then(|| (31 * self.brightness as u16 + 7) / 15);
        let full = |m: u16, s: u16, cap: Option<u16>| match (subtract, cap) {
            (true, _) => blend_sub(m, s),
            (false, Some(cap)) => blend_add_capped(m, s, cap),
            (false, None) => blend_add(m, s),
        };
        let half = |m: u16, s: u16| {
            if subtract {
                blend_sub_half(m, s)
            } else {
                blend_add_half(m, s)
            }
        };
        for x in 0..256 {
            let cw = win[COLOR_WINDOW][x];
            let clip = region(self.cgwsel >> 6, cw);
            let prevent = region((self.cgwsel >> 4) & 3, cw);
            let (layer, idx) = pick(x, self.tm, self.tmw).unwrap_or((BACKDROP, 0));
            let mut c = if clip {
                0
            } else {
                self.bright(self.cgram[idx as usize])
            };
            // sprites only take part in colour math with palettes 4-7
            let math =
                self.cgadsub & (1 << layer) != 0 && !(layer == OBJ && idx < 0xC0) && !prevent;
            if math {
                let sub = if sub_screen {
                    pick(x, self.ts, self.tsw).map(|(_, si)| self.bright(self.cgram[si as usize]))
                } else {
                    None
                };
                // The three cases are the reference's REGMATH, MATHF1_2 and MATHS1_2
                // (snes9x tileimpl.h); the fixed-colour half blend is never capped.
                c = match (halve, sub_screen) {
                    (false, _) => full(c, sub.unwrap_or(fixed), cap),
                    (true, false) if clip => full(c, fixed, None),
                    (true, false) => half(c, fixed),
                    (true, true) if clip => full(c, sub.unwrap_or(fixed), cap),
                    (true, true) => match sub {
                        Some(s) => half(c, s),
                        None => full(c, fixed, cap),
                    },
                };
            }
            out[x] = c;
        }
    }
}

// Colour math on RGB565 pixels, as the reference emulator does it (snes9x gfx.h, `COLOR_ADD`,
// `COLOR_ADD_BRIGHTNESS`, `COLOR_SUB`). Green is 5 bits in bits 6-10 with a copy of its top bit
// in bit 5; the half blends treat that copy as a real sixth bit, which is why their results
// differ from 5-bit arithmetic.

fn blend_add(c1: u16, c2: u16) -> u16 {
    let rb = (c1 & 0xF81F) as u32 + (c2 & 0xF81F) as u32;
    let g = (c1 & 0x07C0) as u32 + (c2 & 0x07C0) as u32;
    let saturate = (((g & 0x0800) | (rb & 0x1_0020)) >> 5) * 0x1F;
    let v = ((rb & 0xF81F) | (g & 0x07C0) | saturate) as u16;
    v | (v & 0x0400) >> 5
}

fn blend_add_capped(c1: u16, c2: u16, cap: u16) -> u16 {
    let r = ((c1 >> 11) + (c2 >> 11)).min(cap);
    let g = (((c1 >> 6) & 0x1F) + ((c2 >> 6) & 0x1F)).min(cap);
    let b = ((c1 & 0x1F) + (c2 & 0x1F)).min(cap);
    r << 11 | g << 6 | (g & 0x10) << 1 | b
}

fn blend_add_half(c1: u16, c2: u16) -> u16 {
    ((((c1 & 0xF7DE) as u32 + (c2 & 0xF7DE) as u32) >> 1) + (c1 & c2 & 0x0821) as u32) as u16
}

fn blend_sub(c1: u16, c2: u16) -> u16 {
    let rb = ((c1 & 0xF81F) as u32 | 0x1_0020) - (c2 & 0xF81F) as u32;
    let g = ((c1 & 0x07E0) as u32 | 0x0800) - (c2 & 0x07E0) as u32;
    let saturate = (((g & 0x0800) | (rb & 0x1_0020)) >> 5) * 0x1F;
    let v = (((rb & 0xF81F) | (g & 0x07E0)) & saturate) as u16;
    v | (v & 0x0400) >> 5
}

/// Each channel (green as 6 bits) keeps its value only when the borrow bit survived; this is
/// the reference's `GFX.ZERO` lookup (snes9x gfx.cpp) computed directly.
fn blend_sub_half(c1: u16, c2: u16) -> u16 {
    let v = ((c1 as u32 | 0x1_0820) - (c2 & 0xF7DE) as u32) >> 1;
    let keep = |x: u32, top: u32| if x & top != 0 { x & !top } else { 0 };
    (keep((v >> 11) & 0x1F, 0x10) << 11 | keep((v >> 5) & 0x3F, 0x20) << 5 | keep(v & 0x1F, 0x10))
        as u16
}
