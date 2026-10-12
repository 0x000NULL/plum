//! A Zilog Z80 interpreter (NMOS), self-contained behind the [`Z80Bus`] trait.
//!
//! This module knows nothing about the Master System: Plum (Genesis) and Durian (Neo Geo) take a
//! copy of `cpu/z80/` as is. It depends on `core` only (plus serde under the `savestate`
//! feature), allocates nothing and decodes through `match`es the compiler turns into jump tables,
//! so it is also the iOS engine (no JIT there).
//!
//! Covered: every documented and undocumented opcode (the DD/FD forms on IXH/IXL/IYH/IYL, DDCB/FDCB
//! with the register copy, SLL, the ED holes as 8-T NOPs, IN (C) / OUT (C),0), the undocumented
//! flags (bits 3 and 5 everywhere, including SCF/CCF through Q, BIT through MEMPTR and the repeat
//! block instructions' PC and I/O quirks), MEMPTR (WZ), R, IM 0/1/2, NMI, the EI delay, HALT, and
//! the LD A,I / LD A,R parity bug when an interrupt is taken right after.
//!
//! Timing: exact T-states per instruction. Every bus access is preceded by a [`Z80Bus::tick`] of
//! the T-states that lead up to it, so a bus that keeps a clock sees each access at its T-state
//! within the instruction (opcode fetch: T3 of 4; memory read/write: T3 of 3; I/O: T4 of 4, after
//! the automatic wait state). A bus that inserts its own wait states ticks them itself.
//!
//! Sources: Zilog's *Z80 CPU User Manual* (UM0080), Sean Young's *The Undocumented Z80
//! Documented* v0.91, and SingleStepTests/z80 for the expected per-instruction results.

mod ops;
#[cfg(test)]
mod tests;

/// What the Z80 sees of the machine around it.
pub trait Z80Bus {
    /// A memory read.
    fn read(&mut self, addr: u16) -> u8;
    /// A memory write.
    fn write(&mut self, addr: u16, val: u8);
    /// An opcode fetch (M1). Defaults to a memory read; override to observe fetches or to add M1
    /// wait states.
    #[inline(always)]
    fn fetch(&mut self, addr: u16) -> u8 {
        self.read(addr)
    }
    /// An I/O read. `port` is the full 16-bit address the Z80 drives (A or B in the high byte).
    fn port_in(&mut self, port: u16) -> u8;
    /// An I/O write.
    fn port_out(&mut self, port: u16, val: u8);
    /// The data bus during a maskable interrupt acknowledge: the opcode IM 0 executes (only RST
    /// is supported) and IM 2's vector low byte. An undriven bus reads FFh.
    #[inline(always)]
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    /// `t` T-states have passed.
    fn tick(&mut self, t: u32);
}

pub const CF: u8 = 0x01;
pub const NF: u8 = 0x02;
pub const PF: u8 = 0x04;
pub const XF: u8 = 0x08;
pub const HF: u8 = 0x10;
pub const YF: u8 = 0x20;
pub const ZF: u8 = 0x40;
pub const SF: u8 = 0x80;

/// S, Z and the undocumented bits 5 and 3 of a byte result.
const fn sz_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let v = i as u8;
        t[i] = (v & (SF | YF | XF)) | if v == 0 { ZF } else { 0 };
        i += 1;
    }
    t
}

/// S, Z, bits 5/3 and even parity (P/V) of a byte result.
const fn szp_table() -> [u8; 256] {
    let mut t = sz_table();
    let mut i = 0;
    while i < 256 {
        if (i as u8).count_ones().is_multiple_of(2) {
            t[i] |= PF;
        }
        i += 1;
    }
    t
}

static SZ: [u8; 256] = sz_table();
static SZP: [u8; 256] = szp_table();

#[inline(always)]
fn parity(v: u8) -> bool {
    v.count_ones().is_multiple_of(2)
}

/// Which register stands in for HL in the instruction being executed (the DD/FD prefixes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

/// The Z80's programmer-visible state plus the internal latches that change results: WZ
/// (MEMPTR), Q (did the last instruction set the flags), P (was it LD A,I / LD A,R) and the EI
/// delay.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Z80 {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub af_: u16,
    pub bc_: u16,
    pub de_: u16,
    pub hl_: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    pub r: u8,
    /// MEMPTR: leaks into the flags through BIT n,(HL).
    pub wz: u16,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    /// The previous instruction was EI: interrupts wait one more instruction.
    pub ei: bool,
    /// The previous instruction was LD A,I or LD A,R (an interrupt then clears P/V).
    pub p: bool,
    /// F if the previous instruction changed the flags, else 0 (SCF/CCF's bits 5 and 3).
    pub q: u8,
    pub halted: bool,
    /// The /INT line (level-sensitive; the bus holds it).
    pub int_line: bool,
    /// An NMI edge waiting to be taken.
    pub nmi_pending: bool,
    /// T-states of the instruction (or interrupt response) in progress.
    #[cfg_attr(feature = "savestate", serde(skip))]
    t: u32,
    #[cfg_attr(feature = "savestate", serde(skip, default = "idx_hl"))]
    idx: Idx,
    /// Q as it stood before the current instruction.
    #[cfg_attr(feature = "savestate", serde(skip))]
    q_prev: u8,
}

#[cfg(feature = "savestate")]
fn idx_hl() -> Idx {
    Idx::Hl
}

impl Default for Z80 {
    fn default() -> Self {
        Self::new()
    }
}

impl Z80 {
    /// The state after /RESET: PC 0, IFFs clear, IM 0, I and R 0; the rest reads FFh (AF and SP
    /// FFFFh on most parts).
    pub fn new() -> Self {
        Z80 {
            a: 0xFF,
            f: 0xFF,
            b: 0xFF,
            c: 0xFF,
            d: 0xFF,
            e: 0xFF,
            h: 0xFF,
            l: 0xFF,
            af_: 0xFFFF,
            bc_: 0xFFFF,
            de_: 0xFFFF,
            hl_: 0xFFFF,
            ix: 0xFFFF,
            iy: 0xFFFF,
            sp: 0xFFFF,
            pc: 0,
            i: 0,
            r: 0,
            wz: 0,
            iff1: false,
            iff2: false,
            im: 0,
            ei: false,
            p: false,
            q: 0,
            halted: false,
            int_line: false,
            nmi_pending: false,
            t: 0,
            idx: Idx::Hl,
            q_prev: 0,
        }
    }

    /// Raises an NMI (edge-triggered; taken at the next instruction boundary).
    pub fn nmi(&mut self) {
        self.nmi_pending = true;
    }

    // --- register pairs -------------------------------------------------------------------------

    #[inline(always)]
    pub fn af(&self) -> u16 {
        u16::from_be_bytes([self.a, self.f])
    }
    #[inline(always)]
    pub fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }
    #[inline(always)]
    pub fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }
    #[inline(always)]
    pub fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }
    #[inline(always)]
    pub fn set_af(&mut self, v: u16) {
        [self.a, self.f] = v.to_be_bytes();
    }
    #[inline(always)]
    pub fn set_bc(&mut self, v: u16) {
        [self.b, self.c] = v.to_be_bytes();
    }
    #[inline(always)]
    pub fn set_de(&mut self, v: u16) {
        [self.d, self.e] = v.to_be_bytes();
    }
    #[inline(always)]
    pub fn set_hl(&mut self, v: u16) {
        [self.h, self.l] = v.to_be_bytes();
    }

    /// HL, IX or IY, whichever the prefix selected.
    #[inline(always)]
    fn xhl(&self) -> u16 {
        match self.idx {
            Idx::Hl => self.hl(),
            Idx::Ix => self.ix,
            Idx::Iy => self.iy,
        }
    }
    #[inline(always)]
    fn set_xhl(&mut self, v: u16) {
        match self.idx {
            Idx::Hl => self.set_hl(v),
            Idx::Ix => self.ix = v,
            Idx::Iy => self.iy = v,
        }
    }

    /// rp table: BC, DE, HL (or IX/IY), SP.
    #[inline(always)]
    fn rp(&self, p: u8) -> u16 {
        match p {
            0 => self.bc(),
            1 => self.de(),
            2 => self.xhl(),
            _ => self.sp,
        }
    }
    #[inline(always)]
    fn set_rp(&mut self, p: u8, v: u16) {
        match p {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_xhl(v),
            _ => self.sp = v,
        }
    }
    /// rp2 table: BC, DE, HL (or IX/IY), AF.
    #[inline(always)]
    fn rp2(&self, p: u8) -> u16 {
        if p == 3 { self.af() } else { self.rp(p) }
    }
    #[inline(always)]
    fn set_rp2(&mut self, p: u8, v: u16) {
        if p == 3 { self.set_af(v) } else { self.set_rp(p, v) }
    }

    /// An 8-bit register by its 3-bit code (never 6, (HL)). With `x`, H and L mean the high and
    /// low halves of IX or IY when a prefix is active.
    #[inline(always)]
    fn reg(&self, r: u8, x: bool) -> u8 {
        match r {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => match (x, self.idx) {
                (true, Idx::Ix) => (self.ix >> 8) as u8,
                (true, Idx::Iy) => (self.iy >> 8) as u8,
                _ => self.h,
            },
            5 => match (x, self.idx) {
                (true, Idx::Ix) => self.ix as u8,
                (true, Idx::Iy) => self.iy as u8,
                _ => self.l,
            },
            _ => self.a,
        }
    }
    #[inline(always)]
    fn set_reg(&mut self, r: u8, x: bool, v: u8) {
        match r {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => match (x, self.idx) {
                (true, Idx::Ix) => self.ix = (self.ix & 0x00FF) | (v as u16) << 8,
                (true, Idx::Iy) => self.iy = (self.iy & 0x00FF) | (v as u16) << 8,
                _ => self.h = v,
            },
            5 => match (x, self.idx) {
                (true, Idx::Ix) => self.ix = (self.ix & 0xFF00) | v as u16,
                (true, Idx::Iy) => self.iy = (self.iy & 0xFF00) | v as u16,
                _ => self.l = v,
            },
            _ => self.a = v,
        }
    }

    // --- flags ----------------------------------------------------------------------------------

    /// Sets F and records that this instruction changed the flags (Q).
    #[inline(always)]
    fn set_f(&mut self, f: u8) {
        self.f = f;
        self.q = f;
    }

    // --- bus cycles -----------------------------------------------------------------------------

    #[inline(always)]
    fn tick<B: Z80Bus>(&mut self, bus: &mut B, n: u32) {
        self.t += n;
        bus.tick(n);
    }

    /// Increments the low seven bits of R (one per M1 cycle).
    #[inline(always)]
    fn inc_r(&mut self) {
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
    }

    /// An M1 cycle: 4 T-states, R incremented.
    #[inline(always)]
    fn fetch_op<B: Z80Bus>(&mut self, bus: &mut B) -> u8 {
        self.tick(bus, 2);
        let op = bus.fetch(self.pc);
        self.tick(bus, 2);
        self.pc = self.pc.wrapping_add(1);
        self.inc_r();
        op
    }

    #[inline(always)]
    fn rd<B: Z80Bus>(&mut self, bus: &mut B, addr: u16) -> u8 {
        self.tick(bus, 2);
        let v = bus.read(addr);
        self.tick(bus, 1);
        v
    }

    #[inline(always)]
    fn wr<B: Z80Bus>(&mut self, bus: &mut B, addr: u16, v: u8) {
        self.tick(bus, 2);
        bus.write(addr, v);
        self.tick(bus, 1);
    }

    #[inline(always)]
    fn io_in<B: Z80Bus>(&mut self, bus: &mut B, port: u16) -> u8 {
        self.tick(bus, 3);
        let v = bus.port_in(port);
        self.tick(bus, 1);
        v
    }

    #[inline(always)]
    fn io_out<B: Z80Bus>(&mut self, bus: &mut B, port: u16, v: u8) {
        self.tick(bus, 3);
        bus.port_out(port, v);
        self.tick(bus, 1);
    }

    /// The byte at PC (a 3-T memory read), PC incremented.
    #[inline(always)]
    fn imm8<B: Z80Bus>(&mut self, bus: &mut B) -> u8 {
        let v = self.rd(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    #[inline(always)]
    fn imm16<B: Z80Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.imm8(bus);
        let hi = self.imm8(bus);
        u16::from_le_bytes([lo, hi])
    }

    #[inline(always)]
    fn rd16<B: Z80Bus>(&mut self, bus: &mut B, addr: u16) -> u16 {
        let lo = self.rd(bus, addr);
        let hi = self.rd(bus, addr.wrapping_add(1));
        u16::from_le_bytes([lo, hi])
    }

    #[inline(always)]
    fn wr16<B: Z80Bus>(&mut self, bus: &mut B, addr: u16, v: u16) {
        self.wr(bus, addr, v as u8);
        self.wr(bus, addr.wrapping_add(1), (v >> 8) as u8);
    }

    #[inline(always)]
    fn push<B: Z80Bus>(&mut self, bus: &mut B, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        self.wr(bus, self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.wr(bus, self.sp, v as u8);
    }

    #[inline(always)]
    fn pop<B: Z80Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.rd(bus, self.sp);
        self.sp = self.sp.wrapping_add(1);
        let hi = self.rd(bus, self.sp);
        self.sp = self.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    /// The address of (HL), or of (IX+d)/(IY+d): the displacement read plus `extra` internal
    /// T-states (5 for most, 2 for LD (IX+d),n which reads n in between). WZ = IX+d.
    #[inline(always)]
    fn addr_hl<B: Z80Bus>(&mut self, bus: &mut B, extra: u32) -> u16 {
        if self.idx == Idx::Hl {
            return self.hl();
        }
        let d = self.imm8(bus) as i8;
        let a = self.xhl().wrapping_add(d as u16);
        self.wz = a;
        self.tick(bus, extra);
        a
    }

    // --- execution ------------------------------------------------------------------------------

    /// Runs one instruction, or takes a pending interrupt, or idles 4 T-states in HALT. Returns
    /// the T-states used.
    pub fn step<B: Z80Bus>(&mut self, bus: &mut B) -> u32 {
        self.t = 0;
        if self.nmi_pending {
            self.nmi_pending = false;
            self.take_nmi(bus);
            return self.t;
        }
        if self.int_line && self.iff1 && !self.ei {
            self.take_int(bus);
            return self.t;
        }
        self.ei = false;
        self.p = false;
        self.q_prev = self.q;
        self.q = 0;
        if self.halted {
            // HALT executes NOPs at the address after itself: M1 cycles, R counting.
            self.tick(bus, 2);
            let _ = bus.fetch(self.pc);
            self.tick(bus, 2);
            self.inc_r();
            return self.t;
        }
        self.idx = Idx::Hl;
        let op = self.fetch_op(bus);
        self.exec(bus, op);
        self.t
    }

    fn take_nmi<B: Z80Bus>(&mut self, bus: &mut B) {
        self.halted = false;
        self.ei = false;
        self.p = false;
        self.q = 0;
        self.iff1 = false;
        // A dummy opcode fetch (5 T), then the PC push: 11 T.
        self.tick(bus, 5);
        self.inc_r();
        self.push(bus, self.pc);
        self.pc = 0x0066;
        self.wz = 0x0066;
    }

    fn take_int<B: Z80Bus>(&mut self, bus: &mut B) {
        self.halted = false;
        if self.p {
            // NMOS: LD A,I / LD A,R right before the acknowledge reads P/V as 0.
            self.f &= !PF;
        }
        self.p = false;
        self.q = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.inc_r();
        // The acknowledge cycle: an M1 with two automatic wait states (6 T).
        self.tick(bus, 4);
        let data = bus.int_ack();
        self.tick(bus, 2);
        match self.im {
            2 => {
                // 19 T: ack 6 + 1 internal + push 6 + vector read 6.
                self.tick(bus, 1);
                self.push(bus, self.pc);
                let vec = u16::from_be_bytes([self.i, data]);
                self.pc = self.rd16(bus, vec);
                self.wz = self.pc;
            }
            1 => {
                // 13 T: ack 7 (with 1 internal) + push 6.
                self.tick(bus, 1);
                self.push(bus, self.pc);
                self.pc = 0x0038;
                self.wz = 0x0038;
            }
            _ => {
                // IM 0 runs the opcode on the bus. RST p is all any machine here drives.
                self.tick(bus, 1);
                self.push(bus, self.pc);
                self.pc = (data & 0x38) as u16;
                self.wz = self.pc;
            }
        }
    }

    /// Executes an unprefixed opcode (or, with `idx` set, a DD/FD one).
    fn exec<B: Z80Bus>(&mut self, bus: &mut B, op: u8) {
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;
        match x {
            0 => match z {
                0 => match y {
                    0 => {}
                    1 => {
                        let af = self.af();
                        self.set_af(self.af_);
                        self.af_ = af;
                    }
                    2 => {
                        // DJNZ
                        self.tick(bus, 1);
                        let d = self.imm8(bus) as i8;
                        self.b = self.b.wrapping_sub(1);
                        if self.b != 0 {
                            self.tick(bus, 5);
                            self.pc = self.pc.wrapping_add(d as u16);
                            self.wz = self.pc;
                        }
                    }
                    3 => {
                        let d = self.imm8(bus) as i8;
                        self.tick(bus, 5);
                        self.pc = self.pc.wrapping_add(d as u16);
                        self.wz = self.pc;
                    }
                    _ => {
                        let d = self.imm8(bus) as i8;
                        if self.cond(y - 4) {
                            self.tick(bus, 5);
                            self.pc = self.pc.wrapping_add(d as u16);
                            self.wz = self.pc;
                        }
                    }
                },
                1 => {
                    if q == 0 {
                        let v = self.imm16(bus);
                        self.set_rp(p, v);
                    } else {
                        self.tick(bus, 7);
                        let hl = self.xhl();
                        let v = self.rp(p);
                        self.wz = hl.wrapping_add(1);
                        let r = self.add16(hl, v);
                        self.set_xhl(r);
                    }
                }
                2 => match (q, p) {
                    (0, 0) | (0, 1) => {
                        let a = if p == 0 { self.bc() } else { self.de() };
                        self.wr(bus, a, self.a);
                        self.wz = (self.a as u16) << 8 | (a.wrapping_add(1) & 0xFF);
                    }
                    (0, 2) => {
                        let a = self.imm16(bus);
                        let v = self.xhl();
                        self.wr16(bus, a, v);
                        self.wz = a.wrapping_add(1);
                    }
                    (0, _) => {
                        let a = self.imm16(bus);
                        self.wr(bus, a, self.a);
                        self.wz = (self.a as u16) << 8 | (a.wrapping_add(1) & 0xFF);
                    }
                    (_, 0) | (_, 1) => {
                        let a = if p == 0 { self.bc() } else { self.de() };
                        self.a = self.rd(bus, a);
                        self.wz = a.wrapping_add(1);
                    }
                    (_, 2) => {
                        let a = self.imm16(bus);
                        let v = self.rd16(bus, a);
                        self.set_xhl(v);
                        self.wz = a.wrapping_add(1);
                    }
                    _ => {
                        let a = self.imm16(bus);
                        self.a = self.rd(bus, a);
                        self.wz = a.wrapping_add(1);
                    }
                },
                3 => {
                    self.tick(bus, 2);
                    let v = self.rp(p);
                    self.set_rp(p, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                }
                4 | 5 => {
                    let f = if z == 4 { Self::inc8 } else { Self::dec8 };
                    if y == 6 {
                        let a = self.addr_hl(bus, 5);
                        let v = self.rd(bus, a);
                        self.tick(bus, 1);
                        let r = f(self, v);
                        self.wr(bus, a, r);
                    } else {
                        let v = self.reg(y, true);
                        let r = f(self, v);
                        self.set_reg(y, true, r);
                    }
                }
                6 => {
                    if y == 6 {
                        let a = self.addr_hl(bus, 0);
                        let n = self.imm8(bus);
                        if self.idx != Idx::Hl {
                            self.tick(bus, 2);
                        }
                        self.wr(bus, a, n);
                    } else {
                        let n = self.imm8(bus);
                        self.set_reg(y, true, n);
                    }
                }
                _ => self.acc_op(y),
            },
            1 => {
                if op == 0x76 {
                    self.halted = true;
                } else if y == 6 {
                    let a = self.addr_hl(bus, 5);
                    let v = self.reg(z, false);
                    self.wr(bus, a, v);
                } else if z == 6 {
                    let a = self.addr_hl(bus, 5);
                    let v = self.rd(bus, a);
                    self.set_reg(y, false, v);
                } else {
                    let v = self.reg(z, true);
                    self.set_reg(y, true, v);
                }
            }
            2 => {
                let v = if z == 6 {
                    let a = self.addr_hl(bus, 5);
                    self.rd(bus, a)
                } else {
                    self.reg(z, true)
                };
                self.alu(y, v);
            }
            _ => match z {
                0 => {
                    self.tick(bus, 1);
                    if self.cond(y) {
                        self.pc = self.pop(bus);
                        self.wz = self.pc;
                    }
                }
                1 => {
                    if q == 0 {
                        let v = self.pop(bus);
                        self.set_rp2(p, v);
                    } else {
                        match p {
                            0 => {
                                self.pc = self.pop(bus);
                                self.wz = self.pc;
                            }
                            1 => {
                                let (bc, de, hl) = (self.bc(), self.de(), self.hl());
                                self.set_bc(self.bc_);
                                self.set_de(self.de_);
                                self.set_hl(self.hl_);
                                (self.bc_, self.de_, self.hl_) = (bc, de, hl);
                            }
                            2 => self.pc = self.xhl(),
                            _ => {
                                self.tick(bus, 2);
                                self.sp = self.xhl();
                            }
                        }
                    }
                }
                2 => {
                    let a = self.imm16(bus);
                    self.wz = a;
                    if self.cond(y) {
                        self.pc = a;
                    }
                }
                3 => match y {
                    0 => {
                        let a = self.imm16(bus);
                        self.wz = a;
                        self.pc = a;
                    }
                    1 => self.exec_cb(bus),
                    2 => {
                        let n = self.imm8(bus);
                        self.io_out(bus, (self.a as u16) << 8 | n as u16, self.a);
                        self.wz = (self.a as u16) << 8 | (n.wrapping_add(1) as u16);
                    }
                    3 => {
                        let n = self.imm8(bus);
                        let port = (self.a as u16) << 8 | n as u16;
                        self.a = self.io_in(bus, port);
                        self.wz = port.wrapping_add(1);
                    }
                    4 => {
                        // EX (SP),HL: read 3, read 4, write 3, write 5.
                        let lo = self.rd(bus, self.sp);
                        let hi = self.rd(bus, self.sp.wrapping_add(1));
                        self.tick(bus, 1);
                        let v = self.xhl();
                        self.wr(bus, self.sp.wrapping_add(1), (v >> 8) as u8);
                        self.wr(bus, self.sp, v as u8);
                        self.tick(bus, 2);
                        let n = u16::from_le_bytes([lo, hi]);
                        self.set_xhl(n);
                        self.wz = n;
                    }
                    5 => {
                        // EX DE,HL ignores the prefixes.
                        let de = self.de();
                        self.set_de(self.hl());
                        self.set_hl(de);
                    }
                    6 => {
                        self.iff1 = false;
                        self.iff2 = false;
                    }
                    _ => {
                        self.iff1 = true;
                        self.iff2 = true;
                        self.ei = true;
                    }
                },
                4 => {
                    let a = self.imm16(bus);
                    self.wz = a;
                    if self.cond(y) {
                        self.tick(bus, 1);
                        self.push(bus, self.pc);
                        self.pc = a;
                    }
                }
                5 => {
                    if q == 0 {
                        self.tick(bus, 1);
                        let v = self.rp2(p);
                        self.push(bus, v);
                    } else {
                        match p {
                            0 => {
                                let a = self.imm16(bus);
                                self.wz = a;
                                self.tick(bus, 1);
                                self.push(bus, self.pc);
                                self.pc = a;
                            }
                            1 => self.prefix(bus, Idx::Ix),
                            2 => self.exec_ed(bus),
                            _ => self.prefix(bus, Idx::Iy),
                        }
                    }
                }
                6 => {
                    let n = self.imm8(bus);
                    self.alu(y, n);
                }
                _ => {
                    self.tick(bus, 1);
                    self.push(bus, self.pc);
                    self.pc = (y as u16) * 8;
                    self.wz = self.pc;
                }
            },
        }
    }

    /// A DD or FD prefix: the next opcode runs with IX or IY in place of HL. A prefix followed by
    /// another prefix only costs its 4 T: the last DD/FD wins, and ED drops it. (Hardware takes
    /// no interrupt between prefixes either, so running the chain as one step is exact.)
    fn prefix<B: Z80Bus>(&mut self, bus: &mut B, mut idx: Idx) {
        loop {
            // Fetching a DD or FD prefix zeroes Q (SCF/CCF after one see Q = 0).
            self.q_prev = 0;
            let op = self.fetch_op(bus);
            match op {
                0xDD => idx = Idx::Ix,
                0xFD => idx = Idx::Iy,
                0xED => {
                    self.idx = Idx::Hl;
                    return self.exec_ed(bus);
                }
                0xCB => {
                    self.idx = idx;
                    return self.exec_xcb(bus);
                }
                _ => {
                    self.idx = idx;
                    return self.exec(bus, op);
                }
            }
        }
    }
}
