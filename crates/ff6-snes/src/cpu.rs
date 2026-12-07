//! 65C816 interpreter. Every bus access and internal cycle goes through [`Bus`], so the
//! caller can keep time. Cycle sequences follow the WDC data sheet; they are checked against
//! the SingleStepTests/65816 vectors by `tests/cpu_vectors.rs`.

pub trait Bus {
    fn read(&mut self, addr: u32) -> u8;
    fn write(&mut self, addr: u32, val: u8);
    /// An internal cycle with no bus access.
    fn idle(&mut self);
    /// Read the first byte of an instruction. A bus may account for it differently from other
    /// reads; by default it is an ordinary read.
    fn read_opcode(&mut self, addr: u32) -> u8 {
        self.read(addr)
    }
    /// The accesses up to `pair_end` are the bytes of one word (or one long operand) whose
    /// lowest address is `first`. A bus may account for them as one step.
    fn pair_begin(&mut self, _first: u32) {}
    fn pair_end(&mut self) {}
}

pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
pub const X: u8 = 0x10;
pub const M: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cpu {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub pc: u16,
    pub pbr: u8,
    pub dbr: u8,
    pub p: u8,
    pub e: bool,
    pub waiting: bool,
    /// CLI and SEI take effect after the interrupt check that follows them; the new value
    /// waits here until `apply_i_change`.
    pub i_change: Option<bool>,
    pub stopped: bool,
    pub nmi_pending: bool,
    pub irq_line: bool,
}

/// Where an operand lives: the address of its low byte and of its high byte. The two are
/// computed separately because each addressing mode wraps differently.
#[derive(Clone, Copy)]
struct Ea {
    lo: u32,
    hi: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Imm,
    Dp,
    DpX,
    DpY,
    Abs,
    AbsX,
    AbsY,
    Long,
    LongX,
    Ind,
    IndX,
    IndY,
    IndL,
    IndLY,
    Sr,
    SrY,
}

impl Cpu {
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        *self = Cpu::default();
        self.e = true;
        self.p = M | X | I;
        self.s = 0x01FF;
        let v = self.read16(bus, 0xFFFC, 0xFFFD);
        let (lo, hi) = (v & 0xFF, v >> 8);
        self.pc = lo | hi << 8;
    }

    fn flag(&self, f: u8) -> bool {
        self.p & f != 0
    }

    fn set(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f;
        } else {
            self.p &= !f;
        }
    }

    fn m8(&self) -> bool {
        self.p & M != 0
    }

    fn x8(&self) -> bool {
        self.p & X != 0
    }

    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = bus.read((self.pbr as u32) << 16 | self.pc as u32);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        bus.pair_begin((self.pbr as u32) << 16 | self.pc as u32);
        let lo = self.fetch(bus) as u16;
        let hi = self.fetch(bus) as u16;
        bus.pair_end();
        lo | hi << 8
    }

    /// A three-byte operand. It is one step unless the instruction straddles a 4 KiB
    /// boundary, when the address word and the bank byte are separate.
    fn fetch24<B: Bus>(&mut self, bus: &mut B) -> u32 {
        if (self.pc.wrapping_sub(1) & 0xFFF) + 4 < 0x1000 {
            bus.pair_begin((self.pbr as u32) << 16 | self.pc as u32);
            let lo = self.fetch(bus) as u32;
            let hi = self.fetch(bus) as u32;
            let b = self.fetch(bus) as u32;
            bus.pair_end();
            b << 16 | hi << 8 | lo
        } else {
            let lo = self.fetch16(bus) as u32;
            (self.fetch(bus) as u32) << 16 | lo
        }
    }

    fn read16<B: Bus>(&mut self, bus: &mut B, lo: u32, hi: u32) -> u16 {
        bus.pair_begin(lo);
        let l = bus.read(lo) as u16;
        let h = bus.read(hi) as u16;
        bus.pair_end();
        l | h << 8
    }

    /// Push a word, high byte first. `new` selects the 65C816-only stack behaviour.
    fn push16<B: Bus>(&mut self, bus: &mut B, v: u16, new: bool) {
        bus.pair_begin(self.s.wrapping_sub(1) as u32);
        if new {
            self.pushn(bus, (v >> 8) as u8);
            self.pushn(bus, v as u8);
        } else {
            self.push(bus, (v >> 8) as u8);
            self.push(bus, v as u8);
        }
        bus.pair_end();
    }

    fn pull16<B: Bus>(&mut self, bus: &mut B, new: bool) -> u16 {
        bus.pair_begin(self.s.wrapping_add(1) as u32);
        let (lo, hi) = if new {
            (self.pulln(bus), self.pulln(bus))
        } else {
            (self.pull(bus), self.pull(bus))
        };
        bus.pair_end();
        lo as u16 | (hi as u16) << 8
    }

    fn push<B: Bus>(&mut self, bus: &mut B, v: u8) {
        bus.write(self.s as u32, v);
        self.s = if self.e {
            0x0100 | (self.s.wrapping_sub(1) & 0xFF)
        } else {
            self.s.wrapping_sub(1)
        };
    }

    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = if self.e {
            0x0100 | (self.s.wrapping_add(1) & 0xFF)
        } else {
            self.s.wrapping_add(1)
        };
        bus.read(self.s as u32)
    }

    /// Push for the instructions added with the 65C816: the stack pointer is not kept in page 1
    /// during the instruction in emulation mode (it is put back afterwards, see `fix_s`).
    fn pushn<B: Bus>(&mut self, bus: &mut B, v: u8) {
        bus.write(self.s as u32, v);
        self.s = self.s.wrapping_sub(1);
    }

    fn pulln<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read(self.s as u32)
    }

    fn fix_s(&mut self) {
        if self.e {
            self.s = 0x0100 | (self.s & 0xFF);
        }
    }

    /// Direct page address; in emulation mode with DL = 0 it wraps inside the page.
    fn dp(&self, off: u32) -> u32 {
        if self.e && self.d & 0xFF == 0 {
            self.d as u32 | (off & 0xFF)
        } else {
            (self.d as u32 + off) & 0xFFFF
        }
    }

    fn dpn(&self, off: u32) -> u32 {
        (self.d as u32 + off) & 0xFFFF
    }

    fn idle_dl<B: Bus>(&mut self, bus: &mut B) {
        if self.d & 0xFF != 0 {
            bus.idle();
        }
    }

    fn bank(&self, addr: u32) -> Ea {
        let base = ((self.dbr as u32) << 16) + addr;
        Ea {
            lo: base & 0xFF_FFFF,
            hi: (base + 1) & 0xFF_FFFF,
        }
    }

    /// Resolve an addressing mode. `wide` is whether the operand is 16 bits (only matters for
    /// immediates); `store` is true for writes and read-modify-writes, which always take the
    /// extra cycle of an indexed mode.
    fn ea<B: Bus>(&mut self, bus: &mut B, mode: Mode, wide: bool, store: bool) -> Ea {
        match mode {
            Mode::Imm => {
                let lo = (self.pbr as u32) << 16 | self.pc as u32;
                let hi = (self.pbr as u32) << 16 | self.pc.wrapping_add(1) as u32;
                self.pc = self.pc.wrapping_add(if wide { 2 } else { 1 });
                Ea { lo, hi }
            }
            Mode::Dp => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                Ea {
                    lo: self.dp(op),
                    hi: self.dp(op + 1),
                }
            }
            Mode::DpX | Mode::DpY => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                bus.idle();
                let idx = if mode == Mode::DpX { self.x } else { self.y } as u32;
                Ea {
                    lo: self.dp(op + idx),
                    hi: self.dp(op + idx + 1),
                }
            }
            Mode::Abs => {
                let v = self.fetch16(bus) as u32;
                self.bank(v)
            }
            Mode::AbsX | Mode::AbsY => {
                let v = self.fetch16(bus) as u32;
                let idx = if mode == Mode::AbsX { self.x } else { self.y } as u32;
                if store || !self.x8() || (v & 0xFF00) != ((v + idx) & 0xFF00) {
                    bus.idle();
                }
                self.bank(v + idx)
            }
            Mode::Long | Mode::LongX => {
                let idx = if mode == Mode::LongX {
                    self.x as u32
                } else {
                    0
                };
                let a = self.fetch24(bus) + idx;
                Ea {
                    lo: a & 0xFF_FFFF,
                    hi: (a + 1) & 0xFF_FFFF,
                }
            }
            Mode::Ind => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                let v = self.read16(bus, self.dp(op), self.dp(op + 1)) as u32;
                self.bank(v)
            }
            Mode::IndX => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                bus.idle();
                let x = self.x as u32;
                let v = self.read16(bus, self.dp(op + x), self.dp(op + x + 1)) as u32;
                self.bank(v)
            }
            Mode::IndY => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                let v = self.read16(bus, self.dp(op), self.dp(op + 1)) as u32;
                let y = self.y as u32;
                if store || !self.x8() || (v & 0xFF00) != ((v + y) & 0xFF00) {
                    bus.idle();
                }
                self.bank(v + y)
            }
            Mode::IndL | Mode::IndLY => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                let w = self.read16(bus, self.dpn(op), self.dpn(op + 1)) as u32;
                let (lo, hi) = (w & 0xFF, w >> 8);
                let b = bus.read(self.dpn(op + 2)) as u32;
                let idx = if mode == Mode::IndLY {
                    self.y as u32
                } else {
                    0
                };
                let a = (b << 16 | hi << 8 | lo) + idx;
                Ea {
                    lo: a & 0xFF_FFFF,
                    hi: (a + 1) & 0xFF_FFFF,
                }
            }
            Mode::Sr => {
                let op = self.fetch(bus) as u32;
                bus.idle();
                let s = self.s as u32;
                Ea {
                    lo: (s + op) & 0xFFFF,
                    hi: (s + op + 1) & 0xFFFF,
                }
            }
            Mode::SrY => {
                let op = self.fetch(bus) as u32;
                bus.idle();
                let s = self.s as u32;
                let v = self.read16(bus, (s + op) & 0xFFFF, (s + op + 1) & 0xFFFF) as u32;
                bus.idle();
                self.bank(v + self.y as u32)
            }
        }
    }

    fn load<B: Bus>(&mut self, bus: &mut B, ea: Ea, wide: bool) -> u16 {
        if wide {
            self.read16(bus, ea.lo, ea.hi)
        } else {
            bus.read(ea.lo) as u16
        }
    }

    fn store<B: Bus>(&mut self, bus: &mut B, ea: Ea, wide: bool, v: u16) {
        if wide {
            bus.pair_begin(ea.lo);
            bus.write(ea.lo, v as u8);
            bus.write(ea.hi, (v >> 8) as u8);
            bus.pair_end();
        } else {
            bus.write(ea.lo, v as u8);
        }
    }

    fn nz(&mut self, v: u16, wide: bool) {
        if wide {
            self.set(N, v & 0x8000 != 0);
            self.set(Z, v == 0);
        } else {
            self.set(N, v & 0x80 != 0);
            self.set(Z, v & 0xFF == 0);
        }
    }

    fn set_a(&mut self, v: u16) {
        if self.m8() {
            self.a = (self.a & 0xFF00) | (v & 0xFF);
        } else {
            self.a = v;
        }
        self.nz(v, !self.m8());
    }

    fn set_xy(&mut self, is_x: bool, v: u16) {
        let v = if self.x8() { v & 0xFF } else { v };
        if is_x {
            self.x = v;
        } else {
            self.y = v;
        }
        self.nz(v, !self.x8());
    }

    fn adc(&mut self, data: u16) {
        let c = self.flag(C) as i32;
        if self.m8() {
            let a = (self.a & 0xFF) as i32;
            let data = (data & 0xFF) as i32;
            let mut r;
            if !self.flag(D) {
                r = a + data + c;
            } else {
                r = (a & 0x0F) + (data & 0x0F) + c;
                if r > 0x09 {
                    r += 0x06;
                }
                let c1 = (r > 0x0F) as i32;
                r = (a & 0xF0) + (data & 0xF0) + (c1 << 4) + (r & 0x0F);
            }
            self.set(V, !(a ^ data) & (a ^ r) & 0x80 != 0);
            if self.flag(D) && r > 0x9F {
                r += 0x60;
            }
            self.set(C, r > 0xFF);
            self.a = (self.a & 0xFF00) | (r as u16 & 0xFF);
            self.nz(r as u16, false);
        } else {
            let a = self.a as i32;
            let data = data as i32;
            let mut r;
            if !self.flag(D) {
                r = a + data + c;
            } else {
                r = (a & 0x000F) + (data & 0x000F) + c;
                if r > 0x0009 {
                    r += 0x0006;
                }
                let c1 = (r > 0x000F) as i32;
                r = (a & 0x00F0) + (data & 0x00F0) + (c1 << 4) + (r & 0x000F);
                if r > 0x009F {
                    r += 0x0060;
                }
                let c2 = (r > 0x00FF) as i32;
                r = (a & 0x0F00) + (data & 0x0F00) + (c2 << 8) + (r & 0x00FF);
                if r > 0x09FF {
                    r += 0x0600;
                }
                let c3 = (r > 0x0FFF) as i32;
                r = (a & 0xF000) + (data & 0xF000) + (c3 << 12) + (r & 0x0FFF);
            }
            self.set(V, !(a ^ data) & (a ^ r) & 0x8000 != 0);
            if self.flag(D) && r > 0x9FFF {
                r += 0x6000;
            }
            self.set(C, r > 0xFFFF);
            self.a = r as u16;
            self.nz(r as u16, true);
        }
    }

    fn sbc(&mut self, data: u16) {
        let c = self.flag(C) as i32;
        if self.m8() {
            let a = (self.a & 0xFF) as i32;
            let data = (!data & 0xFF) as i32;
            let mut r;
            if !self.flag(D) {
                r = a + data + c;
            } else {
                r = (a & 0x0F) + (data & 0x0F) + c;
                if r <= 0x0F {
                    r -= 0x06;
                }
                let c1 = (r > 0x0F) as i32;
                r = (a & 0xF0) + (data & 0xF0) + (c1 << 4) + (r & 0x0F);
            }
            self.set(V, !(a ^ data) & (a ^ r) & 0x80 != 0);
            if self.flag(D) && r <= 0xFF {
                r -= 0x60;
            }
            self.set(C, r > 0xFF);
            self.a = (self.a & 0xFF00) | (r as u16 & 0xFF);
            self.nz(r as u16, false);
        } else {
            let a = self.a as i32;
            let data = (!data) as i32;
            let mut r;
            if !self.flag(D) {
                r = a + data + c;
            } else {
                r = (a & 0x000F) + (data & 0x000F) + c;
                if r <= 0x000F {
                    r -= 0x0006;
                }
                let c1 = (r > 0x000F) as i32;
                r = (a & 0x00F0) + (data & 0x00F0) + (c1 << 4) + (r & 0x000F);
                if r <= 0x00FF {
                    r -= 0x0060;
                }
                let c2 = (r > 0x00FF) as i32;
                r = (a & 0x0F00) + (data & 0x0F00) + (c2 << 8) + (r & 0x00FF);
                if r <= 0x0FFF {
                    r -= 0x0600;
                }
                let c3 = (r > 0x0FFF) as i32;
                r = (a & 0xF000) + (data & 0xF000) + (c3 << 12) + (r & 0x0FFF);
            }
            self.set(V, !(a ^ data) & (a ^ r) & 0x8000 != 0);
            if self.flag(D) && r <= 0xFFFF {
                r -= 0x6000;
            }
            self.set(C, r > 0xFFFF);
            self.a = r as u16;
            self.nz(r as u16, true);
        }
    }

    fn cmp(&mut self, reg: u16, data: u16, wide: bool) {
        if wide {
            let r = reg as i32 - data as i32;
            self.set(C, r >= 0);
            self.nz(r as u16, true);
        } else {
            let r = (reg & 0xFF) as i32 - (data & 0xFF) as i32;
            self.set(C, r >= 0);
            self.nz(r as u16, false);
        }
    }

    /// ORA AND EOR ADC (STA) LDA CMP SBC, by the top three opcode bits.
    fn alu(&mut self, group: u8, data: u16) {
        let wide = !self.m8();
        match group {
            0 => self.set_a(self.a | data),
            1 => {
                let v = if wide {
                    self.a & data
                } else {
                    (self.a & data) & 0xFF
                };
                self.set_a(v)
            }
            2 => {
                let v = if wide {
                    self.a ^ data
                } else {
                    (self.a ^ data) & 0xFF
                };
                self.set_a(v)
            }
            3 => self.adc(data),
            5 => self.set_a(data),
            6 => self.cmp(self.a, data, wide),
            7 => self.sbc(data),
            _ => unreachable!(),
        }
    }

    /// ASL ROL LSR ROR DEC INC TSB TRB on a memory or accumulator value.
    fn rmw_op(&mut self, kind: Rmw, v: u16, wide: bool) -> u16 {
        let top = if wide { 0x8000 } else { 0x80 };
        let mask = if wide { 0xFFFF } else { 0xFF };
        let r = match kind {
            Rmw::Asl => {
                self.set(C, v & top != 0);
                (v << 1) & mask
            }
            Rmw::Rol => {
                let c = self.flag(C) as u16;
                self.set(C, v & top != 0);
                ((v << 1) | c) & mask
            }
            Rmw::Lsr => {
                self.set(C, v & 1 != 0);
                v >> 1
            }
            Rmw::Ror => {
                let c = if self.flag(C) { top } else { 0 };
                self.set(C, v & 1 != 0);
                (v >> 1) | c
            }
            Rmw::Dec => v.wrapping_sub(1) & mask,
            Rmw::Inc => v.wrapping_add(1) & mask,
            Rmw::Tsb => {
                let a = self.a & mask;
                self.set(Z, v & a == 0);
                return v | a;
            }
            Rmw::Trb => {
                let a = self.a & mask;
                self.set(Z, v & a == 0);
                return v & !a;
            }
        };
        self.nz(r, wide);
        r
    }

    fn rmw<B: Bus>(&mut self, bus: &mut B, kind: Rmw, mode: Mode) {
        let wide = !self.m8();
        let ea = self.ea(bus, mode, wide, true);
        let v = self.load(bus, ea, wide);
        bus.idle();
        let r = self.rmw_op(kind, v, wide);
        if wide {
            bus.pair_begin(ea.lo);
            bus.write(ea.hi, (r >> 8) as u8);
            bus.write(ea.lo, r as u8);
            bus.pair_end();
        } else {
            bus.write(ea.lo, r as u8);
        }
    }

    fn rmw_a<B: Bus>(&mut self, bus: &mut B, kind: Rmw) {
        bus.idle();
        let wide = !self.m8();
        let v = if wide { self.a } else { self.a & 0xFF };
        let r = self.rmw_op(kind, v, wide);
        self.a = if wide { r } else { (self.a & 0xFF00) | r };
    }

    fn branch<B: Bus>(&mut self, bus: &mut B, take: bool) {
        let disp = self.fetch(bus) as i8;
        if take {
            let target = self.pc.wrapping_add(disp as u16);
            if self.e && (self.pc & 0xFF00) != (target & 0xFF00) {
                bus.idle();
            }
            bus.idle();
            self.pc = target;
        }
    }

    fn interrupt<B: Bus>(&mut self, bus: &mut B, native: u16, emu: u16, software: bool) {
        if software {
            self.fetch(bus);
        } else {
            bus.read((self.pbr as u32) << 16 | self.pc as u32);
            bus.idle();
        }
        if !self.e {
            self.push(bus, self.pbr);
        }
        self.push16(bus, self.pc, false);
        let p = if self.e {
            if software {
                self.p | 0x10
            } else {
                self.p & !0x10
            }
        } else {
            self.p
        };
        self.push(bus, p);
        self.p = (self.p | I) & !D;
        let vec = if self.e { emu } else { native } as u32;
        self.pc = self.read16(bus, vec, vec + 1);
        self.pbr = 0;
    }

    fn set_p(&mut self, v: u8) {
        self.p = v;
        if self.e {
            self.p |= M | X;
        }
        if self.x8() {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
    }

    /// Take a non-maskable interrupt now.
    pub fn nmi<B: Bus>(&mut self, bus: &mut B) {
        self.waiting = false;
        self.interrupt(bus, 0xFFEA, 0xFFFA, false);
    }

    /// Take a maskable interrupt now. The caller has checked the mask.
    pub fn irq<B: Bus>(&mut self, bus: &mut B) {
        self.waiting = false;
        self.interrupt(bus, 0xFFEE, 0xFFFE, false);
    }

    /// Fetch and run one instruction without looking at the interrupt lines.
    pub fn exec_next<B: Bus>(&mut self, bus: &mut B) {
        if self.stopped || self.waiting {
            bus.idle();
            return;
        }
        let op = bus.read_opcode((self.pbr as u32) << 16 | self.pc as u32);
        self.pc = self.pc.wrapping_add(1);
        self.exec(bus, op);
    }

    /// Run one instruction, or take a pending interrupt.
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.stopped {
            bus.idle();
            return;
        }
        if self.nmi_pending {
            self.nmi_pending = false;
            self.waiting = false;
            self.interrupt(bus, 0xFFEA, 0xFFFA, false);
            return;
        }
        if self.irq_line {
            self.waiting = false;
            if !self.flag(I) {
                self.interrupt(bus, 0xFFEE, 0xFFFE, false);
                return;
            }
        }
        if self.waiting {
            bus.idle();
            return;
        }
        let op = self.fetch(bus);
        self.exec(bus, op);
        self.apply_i_change();
    }

    /// Make a pending CLI/SEI visible in the status register.
    pub fn apply_i_change(&mut self) {
        if let Some(on) = self.i_change.take() {
            self.set(I, on);
        }
    }

    pub fn irq_masked(&self) -> bool {
        self.flag(I)
    }

    fn exec<B: Bus>(&mut self, bus: &mut B, op: u8) {
        // The eight accumulator operations share one column layout.
        let alu_mode = match op & 0x1F {
            0x01 => Some(Mode::IndX),
            0x03 => Some(Mode::Sr),
            0x05 => Some(Mode::Dp),
            0x07 => Some(Mode::IndL),
            0x09 => Some(Mode::Imm),
            0x0D => Some(Mode::Abs),
            0x0F => Some(Mode::Long),
            0x11 => Some(Mode::IndY),
            0x12 => Some(Mode::Ind),
            0x13 => Some(Mode::SrY),
            0x15 => Some(Mode::DpX),
            0x17 => Some(Mode::IndLY),
            0x19 => Some(Mode::AbsY),
            0x1D => Some(Mode::AbsX),
            0x1F => Some(Mode::LongX),
            _ => None,
        };
        if let Some(mode) = alu_mode {
            if op != 0x89 {
                let group = op >> 5;
                let wide = !self.m8();
                if group == 4 {
                    let ea = self.ea(bus, mode, wide, true);
                    self.store(bus, ea, wide, self.a);
                } else {
                    let ea = self.ea(bus, mode, wide, false);
                    let v = self.load(bus, ea, wide);
                    self.alu(group, v);
                }
                return;
            }
        }
        match op {
            0x00 => self.interrupt(bus, 0xFFE6, 0xFFFE, true),
            0x02 => self.interrupt(bus, 0xFFE4, 0xFFF4, true),
            // read-modify-write
            0x04 => self.rmw(bus, Rmw::Tsb, Mode::Dp),
            0x0C => self.rmw(bus, Rmw::Tsb, Mode::Abs),
            0x14 => self.rmw(bus, Rmw::Trb, Mode::Dp),
            0x1C => self.rmw(bus, Rmw::Trb, Mode::Abs),
            0x06 => self.rmw(bus, Rmw::Asl, Mode::Dp),
            0x0E => self.rmw(bus, Rmw::Asl, Mode::Abs),
            0x16 => self.rmw(bus, Rmw::Asl, Mode::DpX),
            0x1E => self.rmw(bus, Rmw::Asl, Mode::AbsX),
            0x26 => self.rmw(bus, Rmw::Rol, Mode::Dp),
            0x2E => self.rmw(bus, Rmw::Rol, Mode::Abs),
            0x36 => self.rmw(bus, Rmw::Rol, Mode::DpX),
            0x3E => self.rmw(bus, Rmw::Rol, Mode::AbsX),
            0x46 => self.rmw(bus, Rmw::Lsr, Mode::Dp),
            0x4E => self.rmw(bus, Rmw::Lsr, Mode::Abs),
            0x56 => self.rmw(bus, Rmw::Lsr, Mode::DpX),
            0x5E => self.rmw(bus, Rmw::Lsr, Mode::AbsX),
            0x66 => self.rmw(bus, Rmw::Ror, Mode::Dp),
            0x6E => self.rmw(bus, Rmw::Ror, Mode::Abs),
            0x76 => self.rmw(bus, Rmw::Ror, Mode::DpX),
            0x7E => self.rmw(bus, Rmw::Ror, Mode::AbsX),
            0xC6 => self.rmw(bus, Rmw::Dec, Mode::Dp),
            0xCE => self.rmw(bus, Rmw::Dec, Mode::Abs),
            0xD6 => self.rmw(bus, Rmw::Dec, Mode::DpX),
            0xDE => self.rmw(bus, Rmw::Dec, Mode::AbsX),
            0xE6 => self.rmw(bus, Rmw::Inc, Mode::Dp),
            0xEE => self.rmw(bus, Rmw::Inc, Mode::Abs),
            0xF6 => self.rmw(bus, Rmw::Inc, Mode::DpX),
            0xFE => self.rmw(bus, Rmw::Inc, Mode::AbsX),
            0x0A => self.rmw_a(bus, Rmw::Asl),
            0x2A => self.rmw_a(bus, Rmw::Rol),
            0x4A => self.rmw_a(bus, Rmw::Lsr),
            0x6A => self.rmw_a(bus, Rmw::Ror),
            0x1A => self.rmw_a(bus, Rmw::Inc),
            0x3A => self.rmw_a(bus, Rmw::Dec),
            // BIT
            0x24 | 0x2C | 0x34 | 0x3C | 0x89 => {
                let mode = match op {
                    0x24 => Mode::Dp,
                    0x2C => Mode::Abs,
                    0x34 => Mode::DpX,
                    0x3C => Mode::AbsX,
                    _ => Mode::Imm,
                };
                let wide = !self.m8();
                let ea = self.ea(bus, mode, wide, false);
                let v = self.load(bus, ea, wide);
                let a = if wide { self.a } else { self.a & 0xFF };
                self.set(Z, v & a == 0);
                if op != 0x89 {
                    self.set(N, v & if wide { 0x8000 } else { 0x80 } != 0);
                    self.set(V, v & if wide { 0x4000 } else { 0x40 } != 0);
                }
            }
            // stores
            0x64 | 0x74 | 0x9C | 0x9E => {
                let mode = match op {
                    0x64 => Mode::Dp,
                    0x74 => Mode::DpX,
                    0x9C => Mode::Abs,
                    _ => Mode::AbsX,
                };
                let wide = !self.m8();
                let ea = self.ea(bus, mode, wide, true);
                self.store(bus, ea, wide, 0);
            }
            0x84 | 0x8C | 0x94 | 0x86 | 0x8E | 0x96 => {
                let (mode, v) = match op {
                    0x84 => (Mode::Dp, self.y),
                    0x8C => (Mode::Abs, self.y),
                    0x94 => (Mode::DpX, self.y),
                    0x86 => (Mode::Dp, self.x),
                    0x8E => (Mode::Abs, self.x),
                    _ => (Mode::DpY, self.x),
                };
                let wide = !self.x8();
                let ea = self.ea(bus, mode, wide, true);
                self.store(bus, ea, wide, v);
            }
            // LDX / LDY / CPX / CPY
            0xA2 | 0xA6 | 0xAE | 0xB6 | 0xBE | 0xA0 | 0xA4 | 0xAC | 0xB4 | 0xBC => {
                let (mode, is_x) = match op {
                    0xA2 => (Mode::Imm, true),
                    0xA6 => (Mode::Dp, true),
                    0xAE => (Mode::Abs, true),
                    0xB6 => (Mode::DpY, true),
                    0xBE => (Mode::AbsY, true),
                    0xA0 => (Mode::Imm, false),
                    0xA4 => (Mode::Dp, false),
                    0xAC => (Mode::Abs, false),
                    0xB4 => (Mode::DpX, false),
                    _ => (Mode::AbsX, false),
                };
                let wide = !self.x8();
                let ea = self.ea(bus, mode, wide, false);
                let v = self.load(bus, ea, wide);
                self.set_xy(is_x, v);
            }
            0xE0 | 0xE4 | 0xEC | 0xC0 | 0xC4 | 0xCC => {
                let (mode, reg) = match op {
                    0xE0 => (Mode::Imm, self.x),
                    0xE4 => (Mode::Dp, self.x),
                    0xEC => (Mode::Abs, self.x),
                    0xC0 => (Mode::Imm, self.y),
                    0xC4 => (Mode::Dp, self.y),
                    _ => (Mode::Abs, self.y),
                };
                let wide = !self.x8();
                let ea = self.ea(bus, mode, wide, false);
                let v = self.load(bus, ea, wide);
                self.cmp(reg, v, wide);
            }
            // branches
            0x10 => self.branch(bus, !self.flag(N)),
            0x30 => self.branch(bus, self.flag(N)),
            0x50 => self.branch(bus, !self.flag(V)),
            0x70 => self.branch(bus, self.flag(V)),
            0x80 => self.branch(bus, true),
            0x90 => self.branch(bus, !self.flag(C)),
            0xB0 => self.branch(bus, self.flag(C)),
            0xD0 => self.branch(bus, !self.flag(Z)),
            0xF0 => self.branch(bus, self.flag(Z)),
            0x82 => {
                let disp = self.fetch16(bus);
                bus.idle();
                self.pc = self.pc.wrapping_add(disp);
            }
            // jumps and calls
            0x4C => self.pc = self.fetch16(bus),
            0x5C => {
                let v = self.fetch24(bus);
                self.pbr = (v >> 16) as u8;
                self.pc = v as u16;
            }
            0x6C => {
                let v = self.fetch16(bus) as u32;
                self.pc = self.read16(bus, v, (v + 1) & 0xFFFF);
            }
            0x7C => {
                let v = self.fetch16(bus);
                bus.idle();
                let a = v.wrapping_add(self.x);
                let b = (self.pbr as u32) << 16;
                self.pc = self.read16(bus, b | a as u32, b | a.wrapping_add(1) as u32);
            }
            0xDC => {
                let v = self.fetch16(bus) as u32;
                let w = self.read16(bus, v, (v + 1) & 0xFFFF);
                self.pbr = bus.read((v + 2) & 0xFFFF);
                self.pc = w;
            }
            0x20 => {
                let v = self.fetch16(bus);
                bus.idle();
                let ret = self.pc.wrapping_sub(1);
                self.push16(bus, ret, false);
                self.pc = v;
            }
            0x22 => {
                let lo = self.fetch16(bus);
                self.pushn(bus, self.pbr);
                bus.idle();
                let b = self.fetch(bus);
                let ret = self.pc.wrapping_sub(1);
                self.push16(bus, ret, true);
                self.pc = lo;
                self.pbr = b;
                self.fix_s();
            }
            0xFC => {
                let lo = self.fetch(bus) as u16;
                self.push16(bus, self.pc, true);
                let hi = self.fetch(bus) as u16;
                bus.idle();
                let a = (lo | hi << 8).wrapping_add(self.x);
                let b = (self.pbr as u32) << 16;
                self.pc = self.read16(bus, b | a as u32, b | a.wrapping_add(1) as u32);
                self.fix_s();
            }
            0x40 => {
                bus.idle();
                bus.idle();
                let p = self.pull(bus);
                self.set_p(p);
                self.pc = self.pull16(bus, false);
                if !self.e {
                    self.pbr = self.pull(bus);
                }
            }
            0x60 => {
                bus.idle();
                bus.idle();
                let v = self.pull16(bus, false);
                bus.idle();
                self.pc = v.wrapping_add(1);
            }
            0x6B => {
                bus.idle();
                bus.idle();
                let v = self.pull16(bus, true);
                self.pbr = self.pulln(bus);
                self.pc = v.wrapping_add(1);
                self.fix_s();
            }
            // stack
            0x48 => {
                bus.idle();
                if !self.m8() {
                    self.push16(bus, self.a, false);
                } else {
                    self.push(bus, self.a as u8);
                }
            }
            0xDA | 0x5A => {
                bus.idle();
                let v = if op == 0xDA { self.x } else { self.y };
                if !self.x8() {
                    self.push16(bus, v, false);
                } else {
                    self.push(bus, v as u8);
                }
            }
            0x68 => {
                bus.idle();
                bus.idle();
                let v = if !self.m8() {
                    self.pull16(bus, false)
                } else {
                    self.pull(bus) as u16
                };
                self.set_a(v);
            }
            0xFA | 0x7A => {
                bus.idle();
                bus.idle();
                let v = if !self.x8() {
                    self.pull16(bus, false)
                } else {
                    self.pull(bus) as u16
                };
                self.set_xy(op == 0xFA, v);
            }
            0x08 => {
                bus.idle();
                self.push(bus, self.p);
            }
            0x28 => {
                bus.idle();
                bus.idle();
                let p = self.pull(bus);
                self.set_p(p);
            }
            0x0B => {
                bus.idle();
                self.push16(bus, self.d, true);
                self.fix_s();
            }
            0x2B => {
                bus.idle();
                bus.idle();
                self.d = self.pull16(bus, true);
                self.nz(self.d, true);
                self.fix_s();
            }
            0x8B => {
                bus.idle();
                self.push(bus, self.dbr);
            }
            0xAB => {
                bus.idle();
                bus.idle();
                self.dbr = self.pulln(bus);
                self.nz(self.dbr as u16, false);
                self.fix_s();
            }
            0x4B => {
                bus.idle();
                self.push(bus, self.pbr);
            }
            0xF4 => {
                let v = self.fetch16(bus);
                self.push16(bus, v, true);
                self.fix_s();
            }
            0xD4 => {
                let op = self.fetch(bus) as u32;
                self.idle_dl(bus);
                let v = self.read16(bus, self.dpn(op), self.dpn(op + 1));
                self.push16(bus, v, true);
                self.fix_s();
            }
            0x62 => {
                let disp = self.fetch16(bus);
                bus.idle();
                let v = self.pc.wrapping_add(disp);
                self.push16(bus, v, true);
                self.fix_s();
            }
            // block moves: $54 MVN counts up, $44 MVP counts down
            0x44 | 0x54 => {
                let dst = self.fetch(bus);
                let src = self.fetch(bus);
                self.dbr = dst;
                let v = bus.read((src as u32) << 16 | self.x as u32);
                bus.write((dst as u32) << 16 | self.y as u32, v);
                bus.idle();
                let step: u16 = if op == 0x54 { 1 } else { 0xFFFF };
                if self.x8() {
                    self.x = self.x.wrapping_add(step) & 0xFF;
                    self.y = self.y.wrapping_add(step) & 0xFF;
                } else {
                    self.x = self.x.wrapping_add(step);
                    self.y = self.y.wrapping_add(step);
                }
                bus.idle();
                self.a = self.a.wrapping_sub(1);
                if self.a != 0xFFFF {
                    self.pc = self.pc.wrapping_sub(3);
                }
            }
            // flags
            0x18 => self.flag_op(bus, C, false),
            0x38 => self.flag_op(bus, C, true),
            0x58 => {
                bus.idle();
                self.i_change = Some(false);
            }
            0x78 => {
                bus.idle();
                self.i_change = Some(true);
            }
            0xB8 => self.flag_op(bus, V, false),
            0xD8 => self.flag_op(bus, D, false),
            0xF8 => self.flag_op(bus, D, true),
            0xC2 => {
                let v = self.fetch(bus);
                bus.idle();
                self.set_p(self.p & !v);
            }
            0xE2 => {
                let v = self.fetch(bus);
                bus.idle();
                self.set_p(self.p | v);
            }
            0xFB => {
                bus.idle();
                let c = self.flag(C);
                self.set(C, self.e);
                self.e = c;
                if self.e {
                    self.set_p(self.p);
                    self.s = 0x0100 | (self.s & 0xFF);
                }
            }
            // register transfers and counters
            0xAA => {
                bus.idle();
                self.set_xy(true, self.a)
            }
            0xA8 => {
                bus.idle();
                self.set_xy(false, self.a)
            }
            0x8A => {
                bus.idle();
                self.set_a(self.x)
            }
            0x98 => {
                bus.idle();
                self.set_a(self.y)
            }
            0x9B => {
                bus.idle();
                self.set_xy(false, self.x)
            }
            0xBB => {
                bus.idle();
                self.set_xy(true, self.y)
            }
            0xBA => {
                bus.idle();
                self.set_xy(true, self.s)
            }
            0x9A => {
                bus.idle();
                self.s = if self.e {
                    0x0100 | (self.x & 0xFF)
                } else {
                    self.x
                };
            }
            0x1B => {
                bus.idle();
                self.s = self.a;
                self.fix_s();
            }
            0x3B => {
                bus.idle();
                self.a = self.s;
                self.nz(self.a, true);
            }
            0x5B => {
                bus.idle();
                self.d = self.a;
                self.nz(self.d, true);
            }
            0x7B => {
                bus.idle();
                self.a = self.d;
                self.nz(self.a, true);
            }
            0xEB => {
                bus.idle();
                bus.idle();
                self.a = self.a.rotate_left(8);
                self.nz(self.a & 0xFF, false);
            }
            0xE8 => {
                bus.idle();
                self.set_xy(true, self.x.wrapping_add(1))
            }
            0xC8 => {
                bus.idle();
                self.set_xy(false, self.y.wrapping_add(1))
            }
            0xCA => {
                bus.idle();
                self.set_xy(true, self.x.wrapping_sub(1))
            }
            0x88 => {
                bus.idle();
                self.set_xy(false, self.y.wrapping_sub(1))
            }
            0xEA => bus.idle(),
            0x42 => {
                self.fetch(bus);
            }
            0xCB => {
                bus.idle();
                bus.idle();
                self.waiting = true;
            }
            0xDB => {
                bus.idle();
                bus.idle();
                self.stopped = true;
            }
            _ => unreachable!("opcode {op:02X} is covered by the accumulator group"),
        }
    }

    fn flag_op<B: Bus>(&mut self, bus: &mut B, f: u8, on: bool) {
        bus.idle();
        self.set(f, on);
    }
}

#[derive(Clone, Copy)]
enum Rmw {
    Asl,
    Rol,
    Lsr,
    Ror,
    Dec,
    Inc,
    Tsb,
    Trb,
}
