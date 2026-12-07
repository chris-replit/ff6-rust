//! The console around the CPU: memory map, timing, DMA/HDMA, the `$42xx` registers and the
//! ports to the audio processor.
//!
//! Timing constants follow the reference emulator the harness compares against (snes9x 1.63),
//! because scenes are captured at fixed frame numbers: 1364 master cycles per line, 262 lines,
//! 6/8/12 cycles per access by address, 40 cycles of memory refresh per line.

use crate::cpu::{Bus, Cpu};
use crate::ppu::Ppu;
use ff6_apu::spc700::Spc700;

const LINE_CYCLES: i32 = 1364;
const LINES: u16 = 262;
const VBLANK_LINE: u16 = 225;
const HDMA_INIT_POS: i32 = 20;
const RENDER_POS: i32 = 512;
const REFRESH_POS: i32 = 538;
const REFRESH_CYCLES: i32 = 40;
const HBLANK_START: i32 = 1096;
const HDMA_POS: i32 = 1106;
const DMA_SYNC: i32 = 18;
const IRQ_DELAY: i32 = 14;
/// Audio processor cycles per master cycle (1.02528 MHz / 21.477 MHz).
const APU_NUM: u64 = 15664;
const APU_DEN: u64 = 328125;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 224;

#[derive(Clone, Copy, Default)]
struct Dma {
    control: u8,
    b_addr: u8,
    a_addr: u16,
    a_bank: u8,
    /// Byte count for general DMA, indirect address for HDMA (one register on hardware).
    count: u16,
    ind_bank: u8,
    table: u16,
    line: u8,
    unused: u8,
    do_transfer: bool,
    repeat: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Event {
    HdmaInit,
    Render,
    Refresh,
    Hdma,
    LineEnd,
}

pub struct Machine {
    pub rom: Vec<u8>,
    pub wram: Vec<u8>,
    pub sram: Vec<u8>,
    pub ppu: Ppu,
    pub apu: Spc700,
    /// 256x224 RGB565 picture of the last finished frame.
    pub frame: Vec<u16>,
    /// Buttons held, in `$4218` layout (B Y Select Start Up Down Left Right A X L R).
    pub pad: u16,
    /// Last value written to `$4200-$437F`, indexed from `$4200`.
    pub io_written: [u8; 0x180],

    hc: i32,
    v: u16,
    line_len: i32,
    event: Event,
    frame_done: bool,
    nmi_pending: bool,
    nmi_pos: i32,
    irq: bool,
    irq_pos: i32,
    nmitimen: u8,
    rdnmi: u8,
    htime: u16,
    vtime: u16,
    fast_rom: bool,
    mul_a: u8,
    dividend: u16,
    quotient: u16,
    product: u16,
    joy: [u16; 2],
    joy_shift: u16,
    joy_strobe: bool,
    wram_addr: u32,
    dma: [Dma; 8],
    hdma_en: u8,
    hdma_live: u8,
    hdma_ended: u8,
    in_dma: bool,
    open_bus: u8,
    apu_owed: u64,
    apu_frac: u64,
    apu_budget: i64,
}

impl Machine {
    pub fn new(rom: Vec<u8>) -> Self {
        Machine {
            rom,
            // the reference emulator powers on with work RAM filled with $55 and save RAM with $60
            wram: vec![0x55; 0x20000],
            sram: vec![0x60; 0x2000],
            ppu: Ppu::new(),
            apu: Spc700::new(),
            frame: vec![0; WIDTH * HEIGHT],
            pad: 0,
            io_written: [0; 0x180],
            hc: 0,
            v: 0,
            line_len: LINE_CYCLES,
            event: Event::HdmaInit,
            frame_done: false,
            nmi_pending: false,
            nmi_pos: i32::MAX,
            irq: false,
            irq_pos: i32::MAX,
            nmitimen: 0,
            rdnmi: 0x02,
            htime: 0x1FF,
            vtime: 0x1FF,
            fast_rom: false,
            mul_a: 0xFF,
            dividend: 0xFFFF,
            quotient: 0,
            product: 0,
            joy: [0; 2],
            joy_shift: 0,
            joy_strobe: false,
            wram_addr: 0,
            dma: [Dma {
                control: 0xFF,
                b_addr: 0xFF,
                a_addr: 0xFFFF,
                a_bank: 0xFF,
                count: 0xFFFF,
                ind_bank: 0xFF,
                table: 0xFFFF,
                line: 0xFF,
                unused: 0xFF,
                do_transfer: false,
                repeat: false,
            }; 8],
            hdma_en: 0,
            hdma_live: 0,
            hdma_ended: 0,
            in_dma: false,
            open_bus: 0,
            apu_owed: 0,
            apu_frac: 0,
            apu_budget: 0,
        }
    }

    pub fn v_counter(&self) -> u16 {
        self.v
    }

    pub fn h_cycles(&self) -> i32 {
        self.hc
    }

    fn speed(&self, addr: u32) -> i32 {
        if addr & 0x40_8000 != 0 {
            return if addr & 0x80_0000 != 0 && self.fast_rom {
                6
            } else {
                8
            };
        }
        let a = addr & 0xFFFF;
        if a < 0x2000 || a >= 0x6000 {
            8
        } else if (0x4000..0x4200).contains(&a) {
            12
        } else {
            6
        }
    }

    fn rom_byte(&self, addr: u32) -> u8 {
        self.rom[(addr & 0x3F_FFFF) as usize % self.rom.len()]
    }

    /// Bring the audio processor up to the present.
    fn apu_sync(&mut self) {
        let total = self.apu_owed * APU_NUM;
        self.apu_budget += (total / APU_DEN) as i64;
        self.apu_owed = 0;
        // keep the remainder as owed master-cycle fractions
        self.apu_frac += total % APU_DEN;
        if self.apu_frac >= APU_DEN {
            self.apu_frac -= APU_DEN;
            self.apu_budget += 1;
        }
        while self.apu_budget > 0 {
            let c = self.apu.step_instruction();
            self.apu.advance(c);
            self.apu_budget -= c as i64;
        }
    }

    fn tick(&mut self, n: i32) {
        self.hc += n;
        self.apu_owed += n as u64;
    }

    /// Advance time and run whatever the video timing has scheduled.
    fn advance(&mut self, n: i32) {
        self.tick(n);
        self.run_events();
    }

    fn run_events(&mut self) {
        loop {
            if self.hc >= self.irq_pos {
                self.irq_pos = i32::MAX;
                self.irq = true;
            }
            let pos = match self.event {
                Event::HdmaInit => HDMA_INIT_POS,
                Event::Render => RENDER_POS,
                Event::Refresh => REFRESH_POS,
                Event::Hdma => HDMA_POS,
                Event::LineEnd => self.line_len,
            };
            if self.hc < pos {
                return;
            }
            match self.event {
                Event::HdmaInit => {
                    if self.v == 0 {
                        self.hdma_init();
                    }
                    self.event = Event::Render;
                }
                Event::Render => {
                    if (1..=HEIGHT as u16).contains(&self.v) {
                        let row = (self.v - 1) as usize * WIDTH;
                        self.ppu
                            .render_line(self.v as u32, &mut self.frame[row..row + WIDTH]);
                    }
                    self.event = Event::Refresh;
                }
                Event::Refresh => {
                    self.tick(REFRESH_CYCLES);
                    self.event = Event::Hdma;
                }
                Event::Hdma => {
                    if self.hdma_live != 0 && self.v <= HEIGHT as u16 {
                        self.hdma_run();
                    }
                    self.event = Event::LineEnd;
                }
                Event::LineEnd => {
                    self.line_end();
                    self.event = Event::HdmaInit;
                }
            }
        }
    }

    fn line_end(&mut self) {
        self.apu_sync();
        self.hc -= self.line_len;
        if self.nmi_pending && self.nmi_pos != i32::MAX && self.nmi_pos >= self.line_len {
            self.nmi_pos -= self.line_len;
        }
        self.v += 1;
        if self.v >= LINES {
            self.v = 0;
            self.ppu.field = !self.ppu.field;
            self.ppu.frame_start();
            self.rdnmi = 0x02;
        }
        // on every other frame line 240 is one dot short
        self.line_len = if self.v == 240 && self.ppu.field {
            LINE_CYCLES - 4
        } else {
            LINE_CYCLES
        };
        if self.v == VBLANK_LINE {
            self.frame_done = true;
            self.hdma_live = 0;
            self.ppu.vblank_start();
            self.rdnmi = 0x82;
            if self.nmitimen & 0x80 != 0 {
                self.nmi_pending = true;
                self.nmi_pos = 12;
            }
        }
        if self.v == VBLANK_LINE + 2 && self.nmitimen & 1 != 0 {
            self.joy = [self.pad, 0];
            self.joy_shift = 0xFFFF;
        }
        self.schedule_irq();
    }

    /// Where on the current line the H/V timer fires, if it does.
    fn schedule_irq(&mut self) {
        let h_en = self.nmitimen & 0x10 != 0;
        let v_en = self.nmitimen & 0x20 != 0;
        self.irq_pos = i32::MAX;
        if !h_en && !v_en {
            return;
        }
        if v_en && self.v != self.vtime {
            return;
        }
        let pos = if h_en {
            self.htime as i32 * 4 + IRQ_DELAY
        } else {
            IRQ_DELAY
        };
        if pos >= self.hc && pos < self.line_len {
            self.irq_pos = pos;
        }
    }

    // ---- memory map -------------------------------------------------------------------

    fn read_raw(&mut self, addr: u32) -> u8 {
        let bank = (addr >> 16) as u8;
        let a = (addr & 0xFFFF) as u16;
        match bank {
            0x7E | 0x7F => self.wram[(addr & 0x1_FFFF) as usize],
            0x40..=0x7D | 0xC0..=0xFF => self.rom_byte(addr),
            _ => match a {
                0x0000..=0x1FFF => self.wram[a as usize],
                0x2100..=0x21FF => self.read_b(a as u8),
                0x4000..=0x43FF => self.read_cpu(a),
                0x6000..=0x7FFF if bank & 0x7F >= 0x20 => self.sram[(a & 0x1FFF) as usize],
                0x8000..=0xFFFF => self.rom_byte(addr),
                _ => self.open_bus,
            },
        }
    }

    fn write_raw(&mut self, addr: u32, val: u8) {
        let bank = (addr >> 16) as u8;
        let a = (addr & 0xFFFF) as u16;
        match bank {
            0x7E | 0x7F => self.wram[(addr & 0x1_FFFF) as usize] = val,
            0x40..=0x7D | 0xC0..=0xFF => {}
            _ => match a {
                0x0000..=0x1FFF => self.wram[a as usize] = val,
                0x2100..=0x21FF => self.write_b(a as u8, val),
                0x4000..=0x43FF => self.write_cpu(a, val),
                0x6000..=0x7FFF if bank & 0x7F >= 0x20 => self.sram[(a & 0x1FFF) as usize] = val,
                _ => {}
            },
        }
    }

    /// The `$21xx` bus: picture processor, audio ports, work RAM port.
    fn read_b(&mut self, reg: u8) -> u8 {
        match reg {
            0x37 => {
                self.ppu.latch_counters((self.hc / 4) as u16, self.v);
                self.open_bus
            }
            0x00..=0x3F => self.ppu.read(reg).unwrap_or(self.open_bus),
            0x40..=0x7F => {
                self.apu_sync();
                self.apu.read_cpu_port((reg & 3) as usize)
            }
            0x80 => {
                let v = self.wram[self.wram_addr as usize];
                self.wram_addr = (self.wram_addr + 1) & 0x1_FFFF;
                v
            }
            _ => self.open_bus,
        }
    }

    fn write_b(&mut self, reg: u8, val: u8) {
        match reg {
            0x00..=0x3F => self.ppu.write(reg, val, self.v),
            0x40..=0x7F => {
                self.apu_sync();
                self.apu.write_cpu_port((reg & 3) as usize, val);
            }
            0x80 => {
                self.wram[self.wram_addr as usize] = val;
                self.wram_addr = (self.wram_addr + 1) & 0x1_FFFF;
            }
            0x81 => self.wram_addr = (self.wram_addr & 0x1_FF00) | val as u32,
            0x82 => self.wram_addr = (self.wram_addr & 0x1_00FF) | (val as u32) << 8,
            0x83 => self.wram_addr = (self.wram_addr & 0x0_FFFF) | (val as u32 & 1) << 16,
            _ => {}
        }
    }

    fn read_cpu(&mut self, a: u16) -> u8 {
        match a {
            0x4016 => {
                if self.joy_strobe {
                    return (self.pad >> 15) as u8 & 1;
                }
                let bit = (self.joy_shift >> 15) as u8 & 1;
                self.joy_shift = self.joy_shift << 1 | 1;
                bit
            }
            0x4017 => 0x1C,
            0x4210 => {
                let v = self.rdnmi;
                self.rdnmi = 0x02;
                (v & 0x80) | (self.open_bus & 0x70) | 0x02
            }
            0x4211 => {
                let v = (self.irq as u8) << 7;
                self.irq = false;
                v | (self.open_bus & 0x7F)
            }
            0x4212 => {
                let mut v = self.open_bus & 0x3E;
                if self.v >= VBLANK_LINE {
                    v |= 0x80;
                    if self.v < VBLANK_LINE + 3 {
                        v |= 0x01;
                    }
                }
                if self.hc >= HBLANK_START || self.hc < 4 {
                    v |= 0x40;
                }
                v
            }
            0x4213 => 0,
            0x4214 => self.quotient as u8,
            0x4215 => (self.quotient >> 8) as u8,
            0x4216 => self.product as u8,
            0x4217 => (self.product >> 8) as u8,
            0x4218..=0x421F => {
                let i = ((a - 0x4218) / 2) as usize;
                let w = if i < 2 { self.joy[i] } else { 0 };
                if a & 1 == 0 { w as u8 } else { (w >> 8) as u8 }
            }
            0x4300..=0x437F => {
                let d = &self.dma[((a >> 4) & 7) as usize];
                match a & 0x0F {
                    0x0 => d.control,
                    0x1 => d.b_addr,
                    0x2 => d.a_addr as u8,
                    0x3 => (d.a_addr >> 8) as u8,
                    0x4 => d.a_bank,
                    0x5 => d.count as u8,
                    0x6 => (d.count >> 8) as u8,
                    0x7 => d.ind_bank,
                    0x8 => d.table as u8,
                    0x9 => (d.table >> 8) as u8,
                    0xA => d.line,
                    0xB | 0xF => d.unused,
                    _ => self.open_bus,
                }
            }
            _ => self.open_bus,
        }
    }

    fn write_cpu(&mut self, a: u16, val: u8) {
        if (0x4200..0x4380).contains(&a) {
            self.io_written[(a - 0x4200) as usize] = val;
        }
        match a {
            0x4016 => {
                let on = val & 1 != 0;
                if self.joy_strobe && !on {
                    self.joy_shift = self.pad;
                }
                self.joy_strobe = on;
            }
            0x4200 => {
                let old = self.nmitimen;
                self.nmitimen = val;
                if val & 0x30 == 0 {
                    self.irq = false;
                }
                self.schedule_irq();
                // enabling NMI while the vertical blank flag is still set fires one at once
                if val & 0x80 != 0
                    && old & 0x80 == 0
                    && self.v >= VBLANK_LINE
                    && self.rdnmi & 0x80 != 0
                {
                    self.nmi_pending = true;
                    self.nmi_pos = self.hc + 12;
                }
            }
            0x4202 => self.mul_a = val,
            0x4203 => self.product = self.mul_a as u16 * val as u16,
            0x4204 => self.dividend = (self.dividend & 0xFF00) | val as u16,
            0x4205 => self.dividend = (self.dividend & 0x00FF) | (val as u16) << 8,
            0x4206 => {
                if val == 0 {
                    self.quotient = 0xFFFF;
                    self.product = self.dividend;
                } else {
                    self.quotient = self.dividend / val as u16;
                    self.product = self.dividend % val as u16;
                }
            }
            0x4207 => {
                self.htime = (self.htime & 0x100) | val as u16;
                self.schedule_irq();
            }
            0x4208 => {
                self.htime = (self.htime & 0x0FF) | (val as u16 & 1) << 8;
                self.schedule_irq();
            }
            0x4209 => {
                self.vtime = (self.vtime & 0x100) | val as u16;
                self.schedule_irq();
            }
            0x420A => {
                self.vtime = (self.vtime & 0x0FF) | (val as u16 & 1) << 8;
                self.schedule_irq();
            }
            0x420B => {
                if self.in_dma {
                    return;
                }
                if val != 0 {
                    self.tick(DMA_SYNC);
                }
                for ch in 0..8 {
                    if val & (1 << ch) != 0 {
                        self.dma_run(ch);
                    }
                }
            }
            0x420C => {
                self.hdma_en = val;
                self.hdma_live = val & !self.hdma_ended;
            }
            0x420D => self.fast_rom = val & 1 != 0,
            0x4300..=0x437F => {
                let d = &mut self.dma[((a >> 4) & 7) as usize];
                match a & 0x0F {
                    0x0 => d.control = val,
                    0x1 => d.b_addr = val,
                    0x2 => d.a_addr = (d.a_addr & 0xFF00) | val as u16,
                    0x3 => d.a_addr = (d.a_addr & 0x00FF) | (val as u16) << 8,
                    0x4 => d.a_bank = val,
                    0x5 => d.count = (d.count & 0xFF00) | val as u16,
                    0x6 => d.count = (d.count & 0x00FF) | (val as u16) << 8,
                    0x7 => d.ind_bank = val,
                    0x8 => d.table = (d.table & 0xFF00) | val as u16,
                    0x9 => d.table = (d.table & 0x00FF) | (val as u16) << 8,
                    0xA => {
                        d.line = val;
                    }
                    0xB | 0xF => d.unused = val,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // ---- DMA --------------------------------------------------------------------------

    fn b_offset(mode: u8, i: u32) -> u8 {
        match mode & 7 {
            0 => 0,
            1 => (i & 1) as u8,
            2 | 6 => 0,
            3 | 7 => ((i >> 1) & 1) as u8,
            4 => (i & 3) as u8,
            _ => (i & 1) as u8,
        }
    }

    /// General DMA: 8 cycles of overhead per channel, then 8 per byte, with the video timing
    /// running underneath.
    fn dma_run(&mut self, ch: usize) {
        self.in_dma = true;
        let d = self.dma[ch];
        let step: u16 = if d.control & 0x08 != 0 {
            0
        } else if d.control & 0x10 != 0 {
            0xFFFF
        } else {
            1
        };
        self.advance(8);
        let mut left: u32 = if d.count == 0 {
            0x10000
        } else {
            d.count as u32
        };
        let mut i = 0;
        while left > 0 {
            let a = (d.a_bank as u32) << 16 | self.dma[ch].a_addr as u32;
            let b = d.b_addr.wrapping_add(Self::b_offset(d.control, i));
            if d.control & 0x80 == 0 {
                let v = self.read_raw(a);
                self.write_b(b, v);
            } else {
                let v = self.read_b(b);
                self.write_raw(a, v);
            }
            self.dma[ch].a_addr = self.dma[ch].a_addr.wrapping_add(step);
            left -= 1;
            self.dma[ch].count = left as u16;
            i += 1;
            self.advance(8);
        }
        self.in_dma = false;
    }

    fn hdma_bytes(mode: u8) -> u16 {
        [1, 2, 2, 4, 4, 4, 2, 4][(mode & 7) as usize]
    }

    /// Load the next line-count entry of a channel's table. Returns false at the end marker.
    fn hdma_next_entry(&mut self, ch: usize) -> bool {
        let d = self.dma[ch];
        let line = self.read_raw((d.a_bank as u32) << 16 | d.table as u32);
        self.tick(8);
        let indirect = d.control & 0x40 != 0;
        let bank = (d.a_bank as u32) << 16;
        if line == 0 {
            let d = &mut self.dma[ch];
            d.repeat = false;
            d.line = 0;
            let mut table = d.table;
            if indirect {
                let more = self.hdma_live & (0xFEu8 << ch) != 0;
                if more {
                    table = table.wrapping_add(1);
                }
                self.tick(if more { 16 } else { 8 });
                let lo = self.read_raw(bank | table as u32) as u16;
                let hi = self.read_raw(bank | table.wrapping_add(1) as u32) as u16;
                self.dma[ch].count = lo | hi << 8;
                table = table.wrapping_add(1);
            }
            self.dma[ch].table = table.wrapping_add(1);
            return false;
        }
        {
            let d = &mut self.dma[ch];
            // `repeat` here means "write once, then hold" (bit 7 clear), as in the reference
            if line == 0x80 {
                d.repeat = true;
                d.line = 128;
            } else {
                d.repeat = line & 0x80 == 0;
                d.line = line & 0x7F;
            }
            d.table = d.table.wrapping_add(1);
            d.do_transfer = true;
        }
        if indirect {
            self.tick(16);
            let t = self.dma[ch].table;
            let lo = self.read_raw(bank | t as u32) as u16;
            let hi = self.read_raw(bank | t.wrapping_add(1) as u32) as u16;
            self.dma[ch].count = lo | hi << 8;
            self.dma[ch].table = t.wrapping_add(2);
        }
        true
    }

    fn hdma_init(&mut self) {
        self.hdma_live = self.hdma_en;
        self.hdma_ended = 0;
        if self.hdma_live != 0 {
            self.tick(DMA_SYNC);
        }
        for ch in 0..8 {
            if self.hdma_live & (1 << ch) != 0 {
                self.dma[ch].table = self.dma[ch].a_addr;
                self.hdma_next_entry(ch);
            } else {
                self.dma[ch].do_transfer = false;
            }
        }
    }

    fn hdma_run(&mut self) {
        self.tick(DMA_SYNC);
        for ch in 0..8 {
            if self.hdma_live & (1 << ch) == 0 {
                continue;
            }
            let d = self.dma[ch];
            if d.do_transfer {
                let indirect = d.control & 0x40 != 0;
                let (bank, base) = if indirect {
                    (d.ind_bank, d.count)
                } else {
                    (d.a_bank, d.table)
                };
                let n = Self::hdma_bytes(d.control);
                for i in 0..n {
                    let a = (bank as u32) << 16 | base.wrapping_add(i) as u32;
                    let b = d.b_addr.wrapping_add(Self::b_offset(d.control, i as u32));
                    if d.control & 0x80 == 0 {
                        let v = self.read_raw(a);
                        self.write_b(b, v);
                    } else {
                        let v = self.read_b(b);
                        self.write_raw(a, v);
                    }
                    self.tick(8);
                }
                if indirect {
                    self.dma[ch].count = base.wrapping_add(n);
                } else {
                    self.dma[ch].table = base.wrapping_add(n);
                }
            }
            self.dma[ch].do_transfer = !self.dma[ch].repeat;
            self.dma[ch].line = self.dma[ch].line.wrapping_sub(1);
            if self.dma[ch].line == 0 {
                if !self.hdma_next_entry(ch) {
                    self.hdma_live &= !(1 << ch);
                    self.hdma_ended |= 1 << ch;
                    self.dma[ch].do_transfer = false;
                }
            } else {
                self.tick(8);
            }
        }
    }
}

impl Bus for Machine {
    fn read(&mut self, addr: u32) -> u8 {
        let v = self.read_raw(addr);
        self.open_bus = v;
        let s = self.speed(addr);
        self.advance(s);
        v
    }

    fn write(&mut self, addr: u32, val: u8) {
        self.write_raw(addr, val);
        self.open_bus = val;
        let s = self.speed(addr);
        self.advance(s);
    }

    fn idle(&mut self) {
        self.advance(6);
    }
}

pub struct Snes {
    pub cpu: Cpu,
    pub m: Machine,
}

impl Snes {
    pub fn new(rom: Vec<u8>) -> Self {
        let mut m = Machine::new(rom);
        let mut cpu = Cpu::default();
        cpu.reset(&mut m);
        // the reference starts counting 182 cycles into line 0, before fetching the vector
        m.hc = 182 + 16;
        m.apu_owed = 0;
        m.event = Event::Render;
        Snes { cpu, m }
    }

    /// Run until the start of vertical blank (line 225), like one frame of the reference.
    pub fn run_frame(&mut self) {
        loop {
            if self.m.nmi_pending && self.m.nmi_pos <= self.m.hc {
                self.m.nmi_pending = false;
                self.m.nmi_pos = i32::MAX;
                self.cpu.nmi(&mut self.m);
            }
            if self.m.irq {
                self.cpu.irq(&mut self.m);
            }
            if self.m.frame_done {
                self.m.frame_done = false;
                return;
            }
            self.cpu.exec_next(&mut self.m);
        }
    }
}
