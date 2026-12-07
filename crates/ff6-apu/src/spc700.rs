//! Full 256-opcode Sony SPC700 CPU emulator (1.024 MHz, 64 KiB ARAM, 3 hardware timers, I/O ports `$F4–$F7`).

use crate::sdsp::SDsp;
use crate::smp_timing::OP_TIMING;

/// Standard 64-byte Sony SPC700 IPL boot ROM (`$FFC0–$FFFF`).
#[rustfmt::skip]
const IPL_ROM: [u8; 64] = [
    0xCD, 0xEF, 0xBD, 0xE8, 0x00, 0xC6, 0x1D, 0xD0, 0xFC, 0x8F, 0xAA, 0xF4, 0x8F, 0xBB, 0xF5, 0x78,
    0xCC, 0xF4, 0xD0, 0xFB, 0x2F, 0x19, 0xEB, 0xF4, 0xD0, 0xFC, 0x7E, 0xF4, 0xD0, 0x0B, 0xE4, 0xF5,
    0xCB, 0xF4, 0xD7, 0x00, 0xFC, 0xD0, 0xF3, 0xAB, 0x01, 0x10, 0xEF, 0x7E, 0xF4, 0x10, 0xEB, 0xBA,
    0xF6, 0xDA, 0x00, 0xBA, 0xF4, 0xC4, 0xF4, 0xDD, 0x5D, 0xD0, 0xDB, 0x1F, 0x00, 0x00, 0xC0, 0xFF,
];

const FLAG_C: u8 = 0x01;
const FLAG_Z: u8 = 0x02;
const FLAG_I: u8 = 0x04;
const FLAG_H: u8 = 0x08;
const FLAG_B: u8 = 0x10;
const FLAG_P: u8 = 0x20;
const FLAG_V: u8 = 0x40;
const FLAG_N: u8 = 0x80;

#[derive(Debug, Clone, Default)]
pub struct SpcTimer {
    pub enabled: bool,
    pub target: u8,
    pub prescale: u32,
    pub divider: u8,
    pub counter: u8,
}

#[derive(Clone)]
pub struct Spc700 {
    pub ram: [u8; 65536],
    pub dsp: SDsp,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub psw: u8,
    pub ipl_enabled: bool,
    pub dsp_addr: u8,
    /// Ports written by SNES CPU (`$2140..$2143`), read by SPC700 (`$F4..$F7`).
    pub ports_in: [u8; 4],
    /// Ports written by SPC700 (`$F4..$F7`), read by SNES CPU (`$2140..$2143`).
    pub ports_out: [u8; 4],
    pub timers: [SpcTimer; 3],
    pub cycles: u64,
    pub halted: bool,
    /// Cycles owed when negative; [`Spc700::run`] executes until it is no longer negative.
    pub clock: i32,
    /// When set, [`Spc700::run`] records the kind of every bus access (`p`, `r`, `w`, `s`).
    pub kinds: Option<String>,
    /// When set, every sample the DSP produces during timed execution is appended here
    /// (left, right); the host drains it. Samples are discarded while it is `None`.
    pub audio: Option<Vec<i16>>,
    timed: bool,
    /// Index of the next bus access within the instruction being executed.
    acc: u8,
    /// Accesses of this instruction already performed, and what the reads returned.
    done: u8,
    log: [u8; 8],
    /// The idle cycles before access `done` were already spent before stopping there.
    idle_done: bool,
    /// The instruction stopped part-way; the rest of this pass has no effect.
    dead: bool,
    /// An instruction is stopped part-way and resumes on the next [`Spc700::run`].
    mid: bool,
    spent: u32,
    snap: (u8, u8, u8, u8, u16, u8),
}

impl Default for Spc700 {
    fn default() -> Self {
        Self::new()
    }
}

impl Spc700 {
    pub fn new() -> Self {
        Self {
            ram: [0u8; 65536],
            dsp: SDsp::new(),
            a: 0,
            x: 0,
            y: 0,
            sp: 0xEF,
            pc: 0xFFC0,
            psw: 0x02,
            ipl_enabled: true,
            dsp_addr: 0,
            ports_in: [0; 4],
            ports_out: [0; 4],
            timers: [
                SpcTimer::default(),
                SpcTimer::default(),
                SpcTimer::default(),
            ],
            cycles: 0,
            halted: false,
            clock: 0,
            kinds: None,
            audio: None,
            timed: false,
            acc: 0,
            done: 0,
            log: [0; 8],
            idle_done: false,
            dead: false,
            mid: false,
            spent: 0,
            snap: (0, 0, 0, 0, 0, 0),
        }
    }

    pub fn reset(&mut self) {
        self.ram.fill(0);
        self.dsp.reset();
        self.a = 0;
        self.x = 0;
        self.y = 0;
        self.sp = 0xEF;
        self.pc = 0xFFC0;
        self.psw = 0x02;
        self.ipl_enabled = true;
        self.dsp_addr = 0;
        self.ports_in = [0; 4];
        self.ports_out = [0; 4];
        self.timers = [
            SpcTimer::default(),
            SpcTimer::default(),
            SpcTimer::default(),
        ];
        self.cycles = 0;
        self.halted = false;
        self.clock = 0;
        self.mid = false;
    }

    /// Boot SPC700 directly at `entry_pc` (used after direct ARAM upload of FF6's 6 blocks).
    pub fn boot_at(&mut self, entry_pc: u16) {
        self.a = 0;
        self.x = 0;
        self.y = 0;
        self.sp = 0xEF;
        self.pc = entry_pc;
        self.psw = 0x02;
        self.ipl_enabled = false;
        self.halted = false;
    }

    #[inline]
    pub fn write_cpu_port(&mut self, port: usize, val: u8) {
        self.ports_in[port & 3] = val;
    }

    #[inline]
    pub fn read_cpu_port(&self, port: usize) -> u8 {
        self.ports_out[port & 3]
    }

    #[inline]
    fn dp(&self, offset: u8) -> u16 {
        if (self.psw & FLAG_P) != 0 {
            0x0100 | (offset as u16)
        } else {
            offset as u16
        }
    }

    #[inline]
    fn set_flag(&mut self, mask: u8, cond: bool) {
        if cond {
            self.psw |= mask;
        } else {
            self.psw &= !mask;
        }
    }

    #[inline]
    fn flag(&self, mask: u8) -> bool {
        (self.psw & mask) != 0
    }

    #[inline]
    fn set_nz(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_N, (v & 0x80) != 0);
        self.set_flag(FLAG_Z, v == 0);
        v
    }

    #[inline]
    fn set_nz16(&mut self, v: u16) -> u16 {
        self.set_flag(FLAG_N, (v & 0x8000) != 0);
        self.set_flag(FLAG_Z, v == 0);
        v
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x00F0 | 0x00F1 => 0,
            0x00F2 => self.dsp_addr,
            0x00F3 => self.dsp.ext[(self.dsp_addr & 0x7F) as usize],
            0x00F4..=0x00F7 => self.ports_in[(addr - 0x00F4) as usize],
            0x00F8 | 0x00F9 => self.ram[addr as usize],
            0x00FA..=0x00FC => 0,
            0x00FD..=0x00FF => {
                let t = (addr - 0x00FD) as usize;
                let v = self.timers[t].counter & 0x0F;
                self.timers[t].counter = 0;
                v
            }
            0xFFC0..=0xFFFF if self.ipl_enabled => IPL_ROM[(addr - 0xFFC0) as usize],
            _ => self.ram[addr as usize],
        }
    }

    pub fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x00F0 => {} // TEST register
            0x00F1 => {
                self.ipl_enabled = (val & 0x80) != 0;
                if (val & 0x10) != 0 {
                    self.ports_in[0] = 0;
                    self.ports_in[1] = 0;
                }
                if (val & 0x20) != 0 {
                    self.ports_in[2] = 0;
                    self.ports_in[3] = 0;
                }
                for i in 0..3 {
                    let en = (val & (1 << i)) != 0;
                    if en && !self.timers[i].enabled {
                        self.timers[i].divider = 0;
                        self.timers[i].counter = 0;
                    }
                    self.timers[i].enabled = en;
                }
            }
            0x00F2 => self.dsp_addr = val,
            0x00F3 => self.dsp.write_reg(self.dsp_addr, val),
            0x00F4..=0x00F7 => self.ports_out[(addr - 0x00F4) as usize] = val,
            0x00FA..=0x00FC => {
                let t = (addr - 0x00FA) as usize;
                self.timers[t].target = val;
            }
            _ => self.ram[addr as usize] = val,
        }
    }

    /// Spend `n` cycles: timers, the DSP's sample clock and the cycle debt.
    fn tick(&mut self, n: u32) {
        self.clock += n as i32;
        self.spent += n;
        self.advance(n);
    }

    /// Timing for the next bus access of the instruction (see `smp_timing.rs`).
    ///
    /// Returns `Some(None)` to perform the access, `Some(Some(v))` to reuse the value a read
    /// returned before the instruction stopped part-way, and `None` when the instruction has
    /// stopped and the rest of this pass must have no effect.
    fn access(&mut self, kind: u8) -> Option<Option<u8>> {
        if !self.timed {
            return Some(None);
        }
        if self.dead {
            return None;
        }
        let i = self.acc as usize;
        self.acc += 1;
        if i < self.done as usize {
            return Some(Some(self.log[i]));
        }
        if i > 0 {
            let t = &OP_TIMING[self.log[0] as usize];
            if !self.idle_done {
                self.tick(t.idle_before[i] as u32);
            }
            self.idle_done = false;
            if (t.stop_before >> i) & 1 != 0 && self.clock >= 0 {
                self.dead = true;
                self.idle_done = true;
                return None;
            }
        }
        self.tick(1);
        self.done = i as u8 + 1;
        if let Some(k) = self.kinds.as_mut() {
            k.push(kind as char);
        }
        Some(None)
    }

    fn bus_read(&mut self, addr: u16, kind: u8) -> u8 {
        match self.access(kind) {
            None => 0,
            Some(Some(v)) => v,
            Some(None) => {
                let v = self.read(addr);
                if self.timed {
                    self.log[self.done as usize - 1] = v;
                }
                v
            }
        }
    }

    fn bus_write(&mut self, addr: u16, val: u8, kind: u8) {
        if let Some(None) = self.access(kind) {
            self.write(addr, val);
        }
    }

    fn rd(&mut self, addr: u16) -> u8 {
        self.bus_read(addr, b'r')
    }

    fn wr(&mut self, addr: u16, val: u8) {
        self.bus_write(addr, val, b'w')
    }

    /// Execute until the cycle debt in `clock` is paid, stopping at the same points inside
    /// instructions as the reference emulator does, so that both sides of the I/O ports see
    /// each other's writes at the same moments.
    pub fn run(&mut self) {
        while self.clock < 0 {
            self.step_timed();
        }
    }

    /// One pass of [`Spc700::run`]: an instruction, or the part of one up to where it stops.
    pub fn step_timed(&mut self) {
        self.timed = true;
        if self.mid {
            (self.a, self.x, self.y, self.sp, self.pc, self.psw) = self.snap;
        } else {
            if crate::trace::on() {
                crate::trace::line(format_args!(
                    "S {:04X} {} A={:02X} X={:02X} Y={:02X}",
                    self.pc, self.clock, self.a, self.x, self.y
                ));
            }
            self.snap = (self.a, self.x, self.y, self.sp, self.pc, self.psw);
            self.done = 0;
            self.spent = 0;
            self.idle_done = false;
        }
        self.acc = 0;
        self.dead = false;
        let total = self.step_instruction();
        if self.dead {
            (self.a, self.x, self.y, self.sp, self.pc, self.psw) = self.snap;
            self.mid = true;
        } else {
            self.mid = false;
            assert!(
                total >= self.spent,
                "opcode {:02X}: {} cycles spent of {total}",
                self.log[0],
                self.spent
            );
            self.tick(total - self.spent);
        }
        self.timed = false;
    }

    /// Whether an instruction is stopped part-way.
    pub fn mid_instruction(&self) -> bool {
        self.mid
    }

    fn read16_dp(&mut self, offset: u8) -> u16 {
        let lo = self.rd(self.dp(offset)) as u16;
        let hi = self.rd(self.dp(offset.wrapping_add(1))) as u16;
        lo | (hi << 8)
    }

    fn read16(&mut self, addr: u16) -> u16 {
        let lo = self.rd(addr) as u16;
        let hi = self.rd(addr.wrapping_add(1)) as u16;
        lo | (hi << 8)
    }

    fn fetch8(&mut self) -> u8 {
        let v = self.bus_read(self.pc, b'p');
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch8() as u16;
        let hi = self.fetch8() as u16;
        lo | (hi << 8)
    }

    fn push8(&mut self, v: u8) {
        let addr = 0x0100 | (self.sp as u16);
        self.bus_write(addr, v, b's');
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pop8(&mut self) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.bus_read(0x0100 | (self.sp as u16), b's')
    }

    fn push16(&mut self, v: u16) {
        self.push8((v >> 8) as u8);
        self.push8((v & 0xFF) as u8);
    }

    fn pop16(&mut self) -> u16 {
        let lo = self.pop8() as u16;
        let hi = self.pop8() as u16;
        lo | (hi << 8)
    }

    fn branch(&mut self, cond: bool) -> u32 {
        let rel = self.fetch8() as i8;
        if cond {
            self.pc = self.pc.wrapping_add(rel as i16 as u16);
            4
        } else {
            2
        }
    }

    fn adc(&mut self, a: u8, b: u8) -> u8 {
        let c = if self.flag(FLAG_C) { 1u16 } else { 0 };
        let sum = (a as u16) + (b as u16) + c;
        let r = sum as u8;
        self.set_flag(FLAG_C, sum > 0xFF);
        self.set_flag(FLAG_H, ((a ^ b ^ r) & 0x10) != 0);
        self.set_flag(FLAG_V, (!(a ^ b) & (a ^ r) & 0x80) != 0);
        self.set_nz(r)
    }

    fn sbc(&mut self, a: u8, b: u8) -> u8 {
        let c = if self.flag(FLAG_C) { 0i16 } else { 1 };
        let diff = (a as i16) - (b as i16) - c;
        let r = diff as u8;
        self.set_flag(FLAG_C, diff >= 0);
        self.set_flag(FLAG_H, ((a ^ b ^ r) & 0x10) == 0);
        self.set_flag(FLAG_V, ((a ^ b) & (a ^ r) & 0x80) != 0);
        self.set_nz(r)
    }

    fn cmp(&mut self, a: u8, b: u8) {
        let diff = (a as i16) - (b as i16);
        self.set_flag(FLAG_C, diff >= 0);
        self.set_nz(diff as u8);
    }

    fn asl(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, (v & 0x80) != 0);
        self.set_nz(v << 1)
    }

    fn lsr(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, (v & 0x01) != 0);
        self.set_nz(v >> 1)
    }

    fn rol(&mut self, v: u8) -> u8 {
        let c = if self.flag(FLAG_C) { 1 } else { 0 };
        self.set_flag(FLAG_C, (v & 0x80) != 0);
        self.set_nz((v << 1) | c)
    }

    fn ror(&mut self, v: u8) -> u8 {
        let c = if self.flag(FLAG_C) { 0x80 } else { 0 };
        self.set_flag(FLAG_C, (v & 0x01) != 0);
        self.set_nz((v >> 1) | c)
    }

    fn tick_timers(&mut self, cyc: u32) {
        // T0/T1 prescale by 128 (8 kHz at 1.024 MHz), T2 prescale by 16 (64 kHz)
        let prescales = [128u32, 128, 16];
        for i in 0..3 {
            let t = &mut self.timers[i];
            t.prescale += cyc;
            while t.prescale >= prescales[i] {
                t.prescale -= prescales[i];
                if t.enabled {
                    t.divider = t.divider.wrapping_add(1);
                    if t.divider == t.target {
                        t.divider = 0;
                        t.counter = (t.counter + 1) & 0x0F;
                    }
                }
            }
        }
    }

    /// Account for `c` cycles just executed: timers, and one DSP sample per 32 cycles.
    pub fn advance(&mut self, c: u32) {
        self.tick_timers(c);
        let before = self.cycles / 32;
        self.cycles += c as u64;
        for _ in before..self.cycles / 32 {
            let (l, r) = self.dsp.step_sample(&mut self.ram);
            if let Some(out) = &mut self.audio {
                out.extend([l, r]);
            }
        }
    }

    /// Execute 32 SPC700 cycles and step the S-DSP by 1 sample (32 kHz).
    pub fn step_sample(&mut self) -> (i16, i16) {
        let target = self.cycles + 32;
        while self.cycles < target {
            let c = self.step_instruction();
            self.cycles += c as u64;
            self.tick_timers(c);
        }
        self.dsp.step_sample(&mut self.ram)
    }

    /// Execute one SPC700 instruction and return its cycle count.
    pub fn step_instruction(&mut self) -> u32 {
        if self.halted {
            return 2;
        }
        let op = self.fetch8();
        match op {
            0x00 => 2, // NOP
            // TCALL 0..15
            0x01 | 0x11 | 0x21 | 0x31 | 0x41 | 0x51 | 0x61 | 0x71 | 0x81 | 0x91 | 0xA1 | 0xB1
            | 0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                let n = (op >> 4) as u16;
                let vec = 0xFFDEu16.wrapping_sub(n * 2);
                let target = self.read16(vec);
                self.push16(self.pc);
                self.pc = target;
                8
            }
            // SET1 dp.bit
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xA2 | 0xC2 | 0xE2 => {
                let bit = 1u8 << (op >> 5);
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a) | bit;
                self.wr(a, v);
                4
            }
            // CLR1 dp.bit
            0x12 | 0x32 | 0x52 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => {
                let bit = 1u8 << (op >> 5);
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a) & !bit;
                self.wr(a, v);
                4
            }
            // BBS dp.bit, rel
            0x03 | 0x23 | 0x43 | 0x63 | 0x83 | 0xA3 | 0xC3 | 0xE3 => {
                let bit = 1u8 << (op >> 5);
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                3 + self.branch((v & bit) != 0)
            }
            // BBC dp.bit, rel
            0x13 | 0x33 | 0x53 | 0x73 | 0x93 | 0xB3 | 0xD3 | 0xF3 => {
                let bit = 1u8 << (op >> 5);
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                3 + self.branch((v & bit) == 0)
            }

            // OR A, ...
            0x04 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                3
            }
            0x05 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                4
            }
            0x06 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                3
            }
            0x07 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                6
            }
            0x08 => {
                let v = self.fetch8();
                self.a = self.set_nz(self.a | v);
                2
            }
            0x09 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let v = self.rd(da) | b;
                let v = self.set_nz(v);
                self.wr(da, v);
                6
            }
            0x14 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                4
            }
            0x15 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                5
            }
            0x16 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                5
            }
            0x17 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a | v);
                6
            }
            0x18 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a) | imm;
                let v = self.set_nz(v);
                self.wr(a, v);
                5
            }
            0x19 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let v = self.rd(da) | self.rd(sa);
                let v = self.set_nz(v);
                self.wr(da, v);
                5
            }

            // AND A, ...
            0x24 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                3
            }
            0x25 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                4
            }
            0x26 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                3
            }
            0x27 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                6
            }
            0x28 => {
                let v = self.fetch8();
                self.a = self.set_nz(self.a & v);
                2
            }
            0x29 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let v = self.rd(da) & b;
                let v = self.set_nz(v);
                self.wr(da, v);
                6
            }
            0x34 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                4
            }
            0x35 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                5
            }
            0x36 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                5
            }
            0x37 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a & v);
                6
            }
            0x38 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a) & imm;
                let v = self.set_nz(v);
                self.wr(a, v);
                5
            }
            0x39 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let v = self.rd(da) & self.rd(sa);
                let v = self.set_nz(v);
                self.wr(da, v);
                5
            }

            // EOR A, ...
            0x44 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                3
            }
            0x45 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                4
            }
            0x46 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                3
            }
            0x47 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                6
            }
            0x48 => {
                let v = self.fetch8();
                self.a = self.set_nz(self.a ^ v);
                2
            }
            0x49 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let v = self.rd(da) ^ b;
                let v = self.set_nz(v);
                self.wr(da, v);
                6
            }
            0x54 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                4
            }
            0x55 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                5
            }
            0x56 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                5
            }
            0x57 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(self.a ^ v);
                6
            }
            0x58 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a) ^ imm;
                let v = self.set_nz(v);
                self.wr(a, v);
                5
            }
            0x59 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let v = self.rd(da) ^ self.rd(sa);
                let v = self.set_nz(v);
                self.wr(da, v);
                5
            }

            // CMP A, ...
            0x64 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.cmp(self.a, v);
                3
            }
            0x65 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.cmp(self.a, v);
                4
            }
            0x66 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.cmp(self.a, v);
                3
            }
            0x67 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.cmp(self.a, v);
                6
            }
            0x68 => {
                let v = self.fetch8();
                self.cmp(self.a, v);
                2
            }
            0x69 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let a = self.rd(da);
                self.cmp(a, b);
                6
            }
            0x74 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.cmp(self.a, v);
                4
            }
            0x75 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.cmp(self.a, v);
                5
            }
            0x76 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.cmp(self.a, v);
                5
            }
            0x77 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.cmp(self.a, v);
                6
            }
            0x78 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.cmp(v, imm);
                5
            }
            0x79 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let b = self.rd(sa);
                let a = self.rd(da);
                self.cmp(a, b);
                5
            }

            // ADC A, ...
            0x84 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                3
            }
            0x85 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                4
            }
            0x86 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                3
            }
            0x87 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                6
            }
            0x88 => {
                let v = self.fetch8();
                self.a = self.adc(self.a, v);
                2
            }
            0x89 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let a = self.rd(da);
                let r = self.adc(a, b);
                self.wr(da, r);
                6
            }
            0x94 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                4
            }
            0x95 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                5
            }
            0x96 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                5
            }
            0x97 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.adc(self.a, v);
                6
            }
            0x98 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.adc(v, imm);
                self.wr(a, r);
                5
            }
            0x99 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let b = self.rd(sa);
                let a = self.rd(da);
                let r = self.adc(a, b);
                self.wr(da, r);
                5
            }

            // SBC A, ...
            0xA4 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                3
            }
            0xA5 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                4
            }
            0xA6 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                3
            }
            0xA7 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                6
            }
            0xA8 => {
                let v = self.fetch8();
                self.a = self.sbc(self.a, v);
                2
            }
            0xA9 => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let b = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                let a = self.rd(da);
                let r = self.sbc(a, b);
                self.wr(da, r);
                6
            }
            0xB4 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                4
            }
            0xB5 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                5
            }
            0xB6 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                5
            }
            0xB7 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.sbc(self.a, v);
                6
            }
            0xB8 => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.sbc(v, imm);
                self.wr(a, r);
                5
            }
            0xB9 => {
                let sa = self.dp(self.y);
                let da = self.dp(self.x);
                let b = self.rd(sa);
                let a = self.rd(da);
                let r = self.sbc(a, b);
                self.wr(da, r);
                5
            }

            // Bit carry ops
            0x0A => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                if bit != 0 {
                    self.psw |= FLAG_C;
                }
                5
            }
            0x2A => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                if bit == 0 {
                    self.psw |= FLAG_C;
                }
                5
            }
            0x4A => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                if bit == 0 {
                    self.psw &= !FLAG_C;
                }
                4
            }
            0x6A => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                if bit != 0 {
                    self.psw &= !FLAG_C;
                }
                4
            }
            0x8A => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                if bit != 0 {
                    self.psw ^= FLAG_C;
                }
                5
            }
            0xAA => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let bit = (self.rd(a) >> (w >> 13)) & 1;
                self.set_flag(FLAG_C, bit != 0);
                4
            }
            0xCA => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let mask = 1u8 << (w >> 13);
                let mut v = self.rd(a);
                if self.flag(FLAG_C) {
                    v |= mask;
                } else {
                    v &= !mask;
                }
                self.wr(a, v);
                6
            }
            0xEA => {
                let w = self.fetch16();
                let a = w & 0x1FFF;
                let mask = 1u8 << (w >> 13);
                let v = self.rd(a) ^ mask;
                self.wr(a, v);
                5
            }

            // Shifts / rotates
            0x0B => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.asl(v);
                self.wr(a, r);
                4
            }
            0x0C => {
                let a = self.fetch16();
                let v = self.rd(a);
                let r = self.asl(v);
                self.wr(a, r);
                5
            }
            0x1B => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.asl(v);
                self.wr(a, r);
                5
            }
            0x1C => {
                self.a = self.asl(self.a);
                2
            }
            0x2B => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.rol(v);
                self.wr(a, r);
                4
            }
            0x2C => {
                let a = self.fetch16();
                let v = self.rd(a);
                let r = self.rol(v);
                self.wr(a, r);
                5
            }
            0x3B => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.rol(v);
                self.wr(a, r);
                5
            }
            0x3C => {
                self.a = self.rol(self.a);
                2
            }
            0x4B => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.lsr(v);
                self.wr(a, r);
                4
            }
            0x4C => {
                let a = self.fetch16();
                let v = self.rd(a);
                let r = self.lsr(v);
                self.wr(a, r);
                5
            }
            0x5B => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.lsr(v);
                self.wr(a, r);
                5
            }
            0x5C => {
                self.a = self.lsr(self.a);
                2
            }
            0x6B => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.ror(v);
                self.wr(a, r);
                4
            }
            0x6C => {
                let a = self.fetch16();
                let v = self.rd(a);
                let r = self.ror(v);
                self.wr(a, r);
                5
            }
            0x7B => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                let r = self.ror(v);
                self.wr(a, r);
                5
            }
            0x7C => {
                self.a = self.ror(self.a);
                2
            }

            // DEC / INC
            0x8B => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a).wrapping_sub(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                4
            }
            0x8C => {
                let a = self.fetch16();
                let v = self.rd(a).wrapping_sub(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                5
            }
            0x9B => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a).wrapping_sub(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                5
            }
            0x9C => {
                self.a = self.set_nz(self.a.wrapping_sub(1));
                2
            }
            0xAB => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a).wrapping_add(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                4
            }
            0xAC => {
                let a = self.fetch16();
                let v = self.rd(a).wrapping_add(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                5
            }
            0xBB => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a).wrapping_add(1);
                let r = self.set_nz(v);
                self.wr(a, r);
                5
            }
            0xBC => {
                self.a = self.set_nz(self.a.wrapping_add(1));
                2
            }
            0x1D => {
                self.x = self.set_nz(self.x.wrapping_sub(1));
                2
            }
            0x3D => {
                self.x = self.set_nz(self.x.wrapping_add(1));
                2
            }
            0xDC => {
                self.y = self.set_nz(self.y.wrapping_sub(1));
                2
            }
            0xFC => {
                self.y = self.set_nz(self.y.wrapping_add(1));
                2
            }

            // PUSH / POP
            0x0D => {
                self.push8(self.psw);
                4
            }
            0x2D => {
                self.push8(self.a);
                4
            }
            0x4D => {
                self.push8(self.x);
                4
            }
            0x6D => {
                self.push8(self.y);
                4
            }
            0x8E => {
                self.psw = self.pop8();
                4
            }
            0xAE => {
                self.a = self.pop8();
                4
            }
            0xCE => {
                self.x = self.pop8();
                4
            }
            0xEE => {
                self.y = self.pop8();
                4
            }

            // TSET1 / TCLR1
            0x0E => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.set_nz(self.a.wrapping_sub(v));
                self.rd(a);
                self.wr(a, v | self.a);
                6
            }
            0x4E => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.set_nz(self.a.wrapping_sub(v));
                self.rd(a);
                self.wr(a, v & !self.a);
                6
            }

            // Branches
            0x10 => self.branch(!self.flag(FLAG_N)),
            0x30 => self.branch(self.flag(FLAG_N)),
            0x50 => self.branch(!self.flag(FLAG_V)),
            0x70 => self.branch(self.flag(FLAG_V)),
            0x90 => self.branch(!self.flag(FLAG_C)),
            0xB0 => self.branch(self.flag(FLAG_C)),
            0xD0 => self.branch(!self.flag(FLAG_Z)),
            0xF0 => self.branch(self.flag(FLAG_Z)),
            0x2F => self.branch(true),

            // CBNE / DBNZ
            0x2E => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                3 + self.branch(self.a != v)
            }
            0xDE => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                4 + self.branch(self.a != v)
            }
            0x6E => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a).wrapping_sub(1);
                self.wr(a, v);
                3 + self.branch(v != 0)
            }
            0xFE => {
                self.y = self.y.wrapping_sub(1);
                2 + self.branch(self.y != 0)
            }

            // Jumps / Calls / Returns / BRK
            0x0F => {
                let target = self.read16(0xFFDE);
                self.push16(self.pc);
                self.push8(self.psw);
                self.psw |= FLAG_B;
                self.psw &= !FLAG_I;
                self.pc = target;
                8
            }
            0x1F => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                self.pc = self.read16(a);
                6
            }
            0x3F => {
                let t = self.fetch16();
                self.push16(self.pc);
                self.pc = t;
                8
            }
            0x4F => {
                let lo = self.fetch8() as u16;
                self.push16(self.pc);
                self.pc = 0xFF00 | lo;
                6
            }
            0x5F => {
                self.pc = self.fetch16();
                3
            }
            0x6F => {
                self.pc = self.pop16();
                5
            }
            0x7F => {
                self.psw = self.pop8();
                self.pc = self.pop16();
                6
            }

            // Flags
            0x20 => {
                self.psw &= !FLAG_P;
                2
            }
            0x40 => {
                self.psw |= FLAG_P;
                2
            }
            0x60 => {
                self.psw &= !FLAG_C;
                2
            }
            0x80 => {
                self.psw |= FLAG_C;
                2
            }
            0xA0 => {
                self.psw |= FLAG_I;
                3
            }
            0xC0 => {
                self.psw &= !FLAG_I;
                3
            }
            0xE0 => {
                self.psw &= !(FLAG_V | FLAG_H);
                2
            }
            0xED => {
                self.psw ^= FLAG_C;
                3
            }

            // 16-bit YA ops: DECW, INCW, CMPW, ADDW, SUBW, MOVW
            0x1A => {
                let d = self.fetch8();
                let a0 = self.dp(d);
                let a1 = self.dp(d.wrapping_add(1));
                let lo = (self.rd(a0) as u16).wrapping_sub(1);
                self.wr(a0, lo as u8);
                let v = lo.wrapping_add((self.rd(a1) as u16) << 8);
                self.wr(a1, (v >> 8) as u8);
                self.set_nz16(v);
                6
            }
            0x3A => {
                let d = self.fetch8();
                let a0 = self.dp(d);
                let a1 = self.dp(d.wrapping_add(1));
                let lo = (self.rd(a0) as u16).wrapping_add(1);
                self.wr(a0, lo as u8);
                let v = lo.wrapping_add((self.rd(a1) as u16) << 8);
                self.wr(a1, (v >> 8) as u8);
                self.set_nz16(v);
                6
            }
            0x5A => {
                let d = self.fetch8();
                let ya = (self.a as u16) | ((self.y as u16) << 8);
                let m = self.read16_dp(d);
                let diff = (ya as i32) - (m as i32);
                self.set_flag(FLAG_C, diff >= 0);
                self.set_nz16(diff as u16);
                4
            }
            0x7A => {
                let d = self.fetch8();
                let ya = (self.a as u16) | ((self.y as u16) << 8);
                let m = self.read16_dp(d);
                let sum = (ya as u32) + (m as u32);
                let r = sum as u16;
                self.set_flag(FLAG_C, sum > 0xFFFF);
                self.set_flag(FLAG_H, (((ya ^ m ^ r) >> 8) & 0x10) != 0);
                self.set_flag(FLAG_V, (!(ya ^ m) & (ya ^ r) & 0x8000) != 0);
                self.set_nz16(r);
                self.a = r as u8;
                self.y = (r >> 8) as u8;
                5
            }
            0x9A => {
                let d = self.fetch8();
                let ya = (self.a as u16) | ((self.y as u16) << 8);
                let m = self.read16_dp(d);
                let diff = (ya as i32) - (m as i32);
                let r = diff as u16;
                self.set_flag(FLAG_C, diff >= 0);
                self.set_flag(FLAG_H, (((ya ^ m ^ r) >> 8) & 0x10) == 0);
                self.set_flag(FLAG_V, ((ya ^ m) & (ya ^ r) & 0x8000) != 0);
                self.set_nz16(r);
                self.a = r as u8;
                self.y = (r >> 8) as u8;
                5
            }
            0xBA => {
                let d = self.fetch8();
                let v = self.read16_dp(d);
                self.a = v as u8;
                self.y = (v >> 8) as u8;
                self.set_nz16(v);
                5
            }
            0xDA => {
                let d = self.fetch8();
                let a0 = self.dp(d);
                let a1 = self.dp(d.wrapping_add(1));
                self.rd(a0);
                self.wr(a0, self.a);
                self.wr(a1, self.y);
                5
            }

            // MUL / DIV / XCN / DAA / DAS
            0xCF => {
                let prod = (self.y as u16) * (self.a as u16);
                self.a = prod as u8;
                self.y = (prod >> 8) as u8;
                self.set_nz(self.y);
                9
            }
            0x9E => {
                let ya = (self.a as u16) | ((self.y as u16) << 8);
                self.set_flag(FLAG_H, (self.y & 0x0F) >= (self.x & 0x0F));
                self.set_flag(FLAG_V, self.y >= self.x);
                if (self.y as u16) < ((self.x as u16) << 1) {
                    self.a = (ya / (self.x as u16)) as u8;
                    self.y = (ya % (self.x as u16)) as u8;
                } else {
                    let denom = 256u16.wrapping_sub(self.x as u16);
                    let num = ya.wrapping_sub((self.x as u16) << 9);
                    self.a = (255u16.wrapping_sub(num / denom)) as u8;
                    self.y = ((self.x as u16).wrapping_add(num % denom)) as u8;
                }
                self.set_nz(self.a);
                12
            }
            0x9F => {
                self.a = self.set_nz(self.a.rotate_left(4));
                5
            }
            0xDF => {
                if self.flag(FLAG_C) || self.a > 0x99 {
                    self.a = self.a.wrapping_add(0x60);
                    self.psw |= FLAG_C;
                }
                if self.flag(FLAG_H) || (self.a & 0x0F) > 0x09 {
                    self.a = self.a.wrapping_add(0x06);
                }
                self.set_nz(self.a);
                3
            }
            0xBE => {
                if !self.flag(FLAG_C) || self.a > 0x99 {
                    self.a = self.a.wrapping_sub(0x60);
                    self.psw &= !FLAG_C;
                }
                if !self.flag(FLAG_H) || (self.a & 0x0F) > 0x09 {
                    self.a = self.a.wrapping_sub(0x06);
                }
                self.set_nz(self.a);
                3
            }

            // CMP X / Y
            0x1E => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.cmp(self.x, v);
                4
            }
            0x3E => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.cmp(self.x, v);
                3
            }
            0xC8 => {
                let v = self.fetch8();
                self.cmp(self.x, v);
                2
            }
            0x5E => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.cmp(self.y, v);
                4
            }
            0x7E => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.cmp(self.y, v);
                3
            }
            0xAD => {
                let v = self.fetch8();
                self.cmp(self.y, v);
                2
            }

            // Register transfers
            0x5D => {
                self.x = self.set_nz(self.a);
                2
            }
            0x7D => {
                self.a = self.set_nz(self.x);
                2
            }
            0x9D => {
                self.x = self.set_nz(self.sp);
                2
            }
            0xBD => {
                self.sp = self.x;
                2
            }
            0xDD => {
                self.a = self.set_nz(self.y);
                2
            }
            0xFD => {
                self.y = self.set_nz(self.a);
                2
            }

            // MOV loads
            0xE4 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                3
            }
            0xE5 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.a = self.set_nz(v);
                4
            }
            0xE6 => {
                let a = self.dp(self.x);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                3
            }
            0xE7 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                6
            }
            0xE8 => {
                let v = self.fetch8();
                self.a = self.set_nz(v);
                2
            }
            0xE9 => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.x = self.set_nz(v);
                4
            }
            0xF4 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                4
            }
            0xF5 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                5
            }
            0xF6 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                5
            }
            0xF7 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                6
            }
            0xF8 => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.x = self.set_nz(v);
                3
            }
            0xF9 => {
                let d = self.fetch8().wrapping_add(self.y);
                let a = self.dp(d);
                let v = self.rd(a);
                self.x = self.set_nz(v);
                4
            }
            0xBF => {
                let a = self.dp(self.x);
                self.x = self.x.wrapping_add(1);
                let v = self.rd(a);
                self.a = self.set_nz(v);
                4
            }
            0xCD => {
                let v = self.fetch8();
                self.x = self.set_nz(v);
                2
            }
            0x8D => {
                let v = self.fetch8();
                self.y = self.set_nz(v);
                2
            }
            0xEB => {
                let d = self.fetch8();
                let a = self.dp(d);
                let v = self.rd(a);
                self.y = self.set_nz(v);
                3
            }
            0xEC => {
                let a = self.fetch16();
                let v = self.rd(a);
                self.y = self.set_nz(v);
                4
            }
            0xFB => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                let v = self.rd(a);
                self.y = self.set_nz(v);
                4
            }

            // MOV stores
            0x8F => {
                let imm = self.fetch8();
                let d = self.fetch8();
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, imm);
                5
            }
            0xAF => {
                let a = self.dp(self.x);
                self.x = self.x.wrapping_add(1);
                self.wr(a, self.a);
                4
            }
            0xC4 => {
                let d = self.fetch8();
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.a);
                4
            }
            0xC5 => {
                let a = self.fetch16();
                self.rd(a);
                self.wr(a, self.a);
                5
            }
            0xC6 => {
                let a = self.dp(self.x);
                self.rd(a);
                self.wr(a, self.a);
                4
            }
            0xC7 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.read16_dp(d);
                self.rd(a);
                self.wr(a, self.a);
                7
            }
            0xC9 => {
                let a = self.fetch16();
                self.rd(a);
                self.wr(a, self.x);
                5
            }
            0xCB => {
                let d = self.fetch8();
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.y);
                4
            }
            0xCC => {
                let a = self.fetch16();
                self.rd(a);
                self.wr(a, self.y);
                5
            }
            0xD4 => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.a);
                5
            }
            0xD5 => {
                let a = self.fetch16().wrapping_add(self.x as u16);
                self.rd(a);
                self.wr(a, self.a);
                6
            }
            0xD6 => {
                let a = self.fetch16().wrapping_add(self.y as u16);
                self.rd(a);
                self.wr(a, self.a);
                6
            }
            0xD7 => {
                let d = self.fetch8();
                let a = self.read16_dp(d).wrapping_add(self.y as u16);
                self.rd(a);
                self.wr(a, self.a);
                7
            }
            0xD8 => {
                let d = self.fetch8();
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.x);
                4
            }
            0xD9 => {
                let d = self.fetch8().wrapping_add(self.y);
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.x);
                5
            }
            0xDB => {
                let d = self.fetch8().wrapping_add(self.x);
                let a = self.dp(d);
                self.rd(a);
                self.wr(a, self.y);
                5
            }
            0xFA => {
                let s = self.fetch8();
                let sa = self.dp(s);
                let v = self.rd(sa);
                let d = self.fetch8();
                let da = self.dp(d);
                self.wr(da, v);
                5
            }

            // SLEEP / STOP
            0xEF | 0xFF => {
                if self.timed {
                    // the reference spins on the instruction instead of stopping the clock
                    self.pc = self.pc.wrapping_sub(1);
                } else {
                    self.halted = true;
                }
                3
            }
        }
    }
}
