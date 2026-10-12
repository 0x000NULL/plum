//! The Z80's ALU, the CB and ED pages and the block instructions.

use super::{CF, HF, Idx, NF, PF, SF, SZ, SZP, XF, YF, Z80, Z80Bus, ZF, parity};

impl Z80 {
    /// The condition codes: NZ, Z, NC, C, PO, PE, P, M.
    #[inline(always)]
    pub(super) fn cond(&self, c: u8) -> bool {
        match c {
            0 => self.f & ZF == 0,
            1 => self.f & ZF != 0,
            2 => self.f & CF == 0,
            3 => self.f & CF != 0,
            4 => self.f & PF == 0,
            5 => self.f & PF != 0,
            6 => self.f & SF == 0,
            _ => self.f & SF != 0,
        }
    }

    /// ADD HL,rp: S, Z and P/V kept; H from bit 11, bits 5/3 from the high byte.
    pub(super) fn add16(&mut self, a: u16, b: u16) -> u16 {
        let r = a as u32 + b as u32;
        let f = (self.f & (SF | ZF | PF)) | ((r >> 8) as u8 & (YF | XF)) | (((a ^ b ^ r as u16) >> 8) as u8 & HF) | (r >> 16) as u8;
        self.set_f(f);
        r as u16
    }

    fn adc16(&mut self, a: u16, b: u16) {
        let c = (self.f & CF) as u32;
        let r = a as u32 + b as u32 + c;
        let r16 = r as u16;
        let f = ((r16 >> 8) as u8 & (SF | YF | XF))
            | if r16 == 0 { ZF } else { 0 }
            | (((a ^ b ^ r16) >> 8) as u8 & HF)
            | if (a ^ r16) & (b ^ r16) & 0x8000 != 0 { PF } else { 0 }
            | (r >> 16) as u8;
        self.set_f(f);
        self.set_hl(r16);
    }

    fn sbc16(&mut self, a: u16, b: u16) {
        let c = (self.f & CF) as u32;
        let r = (a as u32).wrapping_sub(b as u32).wrapping_sub(c);
        let r16 = r as u16;
        let f = ((r16 >> 8) as u8 & (SF | YF | XF))
            | if r16 == 0 { ZF } else { 0 }
            | (((a ^ b ^ r16) >> 8) as u8 & HF)
            | if (a ^ b) & (a ^ r16) & 0x8000 != 0 { PF } else { 0 }
            | NF
            | ((r >> 16) as u8 & CF);
        self.set_f(f);
        self.set_hl(r16);
    }

    pub(super) fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        let f = (self.f & CF) | SZ[r as usize] | if v == 0x7F { PF } else { 0 } | if v & 0x0F == 0x0F { HF } else { 0 };
        self.set_f(f);
        r
    }

    pub(super) fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        let f = (self.f & CF) | SZ[r as usize] | NF | if v == 0x80 { PF } else { 0 } | if v & 0x0F == 0 { HF } else { 0 };
        self.set_f(f);
        r
    }

    #[inline(always)]
    fn add8(&mut self, v: u8, c: u8) {
        let a = self.a;
        let r16 = a as u16 + v as u16 + c as u16;
        let r = r16 as u8;
        let f = SZ[r as usize] | ((a ^ v ^ r) & HF) | (((a ^ r) & (v ^ r) & 0x80) >> 5) | (r16 >> 8) as u8;
        self.set_f(f);
        self.a = r;
    }

    /// A - v - c with the subtract flags (bits 5/3 from the result).
    #[inline(always)]
    fn sub8(&mut self, a: u8, v: u8, c: u8) -> u8 {
        let r16 = (a as u16).wrapping_sub(v as u16).wrapping_sub(c as u16);
        let r = r16 as u8;
        let f = SZ[r as usize] | NF | ((a ^ v ^ r) & HF) | (((a ^ v) & (a ^ r) & 0x80) >> 5) | ((r16 >> 8) as u8 & CF);
        self.set_f(f);
        r
    }

    /// ADD ADC SUB SBC AND XOR OR CP.
    pub(super) fn alu(&mut self, op: u8, v: u8) {
        match op {
            0 => self.add8(v, 0),
            1 => self.add8(v, self.f & CF),
            2 => self.a = self.sub8(self.a, v, 0),
            3 => self.a = self.sub8(self.a, v, self.f & CF),
            4 => {
                self.a &= v;
                self.set_f(SZP[self.a as usize] | HF);
            }
            5 => {
                self.a ^= v;
                self.set_f(SZP[self.a as usize]);
            }
            6 => {
                self.a |= v;
                self.set_f(SZP[self.a as usize]);
            }
            _ => {
                // CP: bits 5/3 come from the operand.
                self.sub8(self.a, v, 0);
                self.set_f((self.f & !(YF | XF)) | (v & (YF | XF)));
            }
        }
    }

    /// RLCA RRCA RLA RRA DAA CPL SCF CCF.
    pub(super) fn acc_op(&mut self, y: u8) {
        let szp = self.f & (SF | ZF | PF);
        match y {
            0 => {
                self.a = self.a.rotate_left(1);
                self.set_f(szp | (self.a & (YF | XF | CF)));
            }
            1 => {
                let c = self.a & 1;
                self.a = self.a.rotate_right(1);
                self.set_f(szp | (self.a & (YF | XF)) | c);
            }
            2 => {
                let c = self.a >> 7;
                self.a = self.a << 1 | (self.f & CF);
                self.set_f(szp | (self.a & (YF | XF)) | c);
            }
            3 => {
                let c = self.a & 1;
                self.a = self.a >> 1 | (self.f & CF) << 7;
                self.set_f(szp | (self.a & (YF | XF)) | c);
            }
            4 => {
                let a = self.a;
                let n = self.f & NF != 0;
                let mut corr = 0u8;
                let mut carry = self.f & CF;
                if self.f & HF != 0 || a & 0x0F > 9 {
                    corr |= 0x06;
                }
                if carry != 0 || a > 0x99 {
                    corr |= 0x60;
                    carry = CF;
                }
                let r = if n { a.wrapping_sub(corr) } else { a.wrapping_add(corr) };
                let h = if n { self.f & HF != 0 && a & 0x0F < 6 } else { a & 0x0F > 9 };
                self.a = r;
                self.set_f(SZP[r as usize] | (self.f & NF) | carry | if h { HF } else { 0 });
            }
            5 => {
                self.a = !self.a;
                self.set_f((self.f & (SF | ZF | PF | CF)) | HF | NF | (self.a & (YF | XF)));
            }
            6 => {
                let xy = ((self.q_prev ^ self.f) | self.a) & (YF | XF);
                self.set_f(szp | xy | CF);
            }
            _ => {
                let xy = ((self.q_prev ^ self.f) | self.a) & (YF | XF);
                let h = if self.f & CF != 0 { HF } else { 0 };
                self.set_f(szp | xy | h | (!self.f & CF));
            }
        }
    }

    /// RLC RRC RL RR SLA SRA SLL SRL, with S, Z, P and bits 5/3 from the result.
    fn rot(&mut self, op: u8, v: u8) -> u8 {
        let cin = self.f & CF;
        let (r, c) = match op {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | cin, v >> 7),
            3 => (v >> 1 | cin << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | (v & 0x80), v & 1),
            6 => (v << 1 | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.set_f(SZP[r as usize] | c);
        r
    }

    /// BIT n: bits 5/3 come from `xy` (the register, MEMPTR's high byte, or the address's).
    fn bit(&mut self, n: u8, v: u8, xy: u8) {
        let b = v & (1 << n);
        let f = (self.f & CF) | HF | (xy & (YF | XF)) | if b == 0 { ZF | PF } else { 0 } | (b & SF);
        self.set_f(f);
    }

    /// The CB page (no index prefix).
    pub(super) fn exec_cb<B: Z80Bus>(&mut self, bus: &mut B) {
        let op = self.fetch_op(bus);
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        if z == 6 {
            let a = self.hl();
            let v = self.rd(bus, a);
            self.tick(bus, 1);
            if x == 1 {
                let wz = (self.wz >> 8) as u8;
                self.bit(y, v, wz);
            } else {
                let r = self.cb_result(x, y, v);
                self.wr(bus, a, r);
            }
        } else {
            let v = self.reg(z, false);
            if x == 1 {
                self.bit(y, v, v);
            } else {
                let r = self.cb_result(x, y, v);
                self.set_reg(z, false, r);
            }
        }
    }

    fn cb_result(&mut self, x: u8, y: u8, v: u8) -> u8 {
        match x {
            0 => self.rot(y, v),
            2 => v & !(1 << y),
            _ => v | (1 << y),
        }
    }

    /// DDCB d op / FDCB d op: the displacement comes before the opcode, which is read as data
    /// (no M1, R unchanged). Results also land in the register the opcode names (undocumented),
    /// except for BIT.
    pub(super) fn exec_xcb<B: Z80Bus>(&mut self, bus: &mut B) {
        let d = self.imm8(bus) as i8;
        let op = self.imm8(bus);
        self.tick(bus, 2);
        let a = self.xhl().wrapping_add(d as u16);
        self.wz = a;
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let v = self.rd(bus, a);
        self.tick(bus, 1);
        if x == 1 {
            self.bit(y, v, (a >> 8) as u8);
        } else {
            let r = self.cb_result(x, y, v);
            self.wr(bus, a, r);
            if z != 6 {
                self.set_reg(z, false, r);
            }
        }
    }

    /// The ED page.
    pub(super) fn exec_ed<B: Z80Bus>(&mut self, bus: &mut B) {
        self.idx = Idx::Hl;
        let op = self.fetch_op(bus);
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;
        match x {
            1 => match z {
                0 => {
                    let bc = self.bc();
                    let v = self.io_in(bus, bc);
                    self.wz = bc.wrapping_add(1);
                    self.set_f((self.f & CF) | SZP[v as usize]);
                    if y != 6 {
                        self.set_reg(y, false, v);
                    }
                }
                1 => {
                    let bc = self.bc();
                    // OUT (C),0 on NMOS parts.
                    let v = if y == 6 { 0 } else { self.reg(y, false) };
                    self.io_out(bus, bc, v);
                    self.wz = bc.wrapping_add(1);
                }
                2 => {
                    self.tick(bus, 7);
                    let hl = self.hl();
                    let v = self.rp(p);
                    self.wz = hl.wrapping_add(1);
                    if q == 0 { self.sbc16(hl, v) } else { self.adc16(hl, v) }
                }
                3 => {
                    let a = self.imm16(bus);
                    if q == 0 {
                        let v = self.rp(p);
                        self.wr16(bus, a, v);
                    } else {
                        let v = self.rd16(bus, a);
                        self.set_rp(p, v);
                    }
                    self.wz = a.wrapping_add(1);
                }
                4 => {
                    let v = self.a;
                    self.a = self.sub8(0, v, 0);
                }
                5 => {
                    // RETN and RETI both copy IFF2 to IFF1.
                    self.iff1 = self.iff2;
                    self.pc = self.pop(bus);
                    self.wz = self.pc;
                }
                6 => self.im = [0, 0, 1, 2, 0, 0, 1, 2][y as usize],
                _ => match y {
                    0 => {
                        self.tick(bus, 1);
                        self.i = self.a;
                    }
                    1 => {
                        self.tick(bus, 1);
                        self.r = self.a;
                    }
                    2 | 3 => {
                        self.tick(bus, 1);
                        self.a = if y == 2 { self.i } else { self.r };
                        let f = (self.f & CF) | SZ[self.a as usize] | if self.iff2 { PF } else { 0 };
                        self.set_f(f);
                        self.p = true;
                    }
                    4 | 5 => {
                        let hl = self.hl();
                        let v = self.rd(bus, hl);
                        self.tick(bus, 4);
                        let (m, a) = if y == 4 {
                            (self.a << 4 | v >> 4, (self.a & 0xF0) | (v & 0x0F))
                        } else {
                            (v << 4 | (self.a & 0x0F), (self.a & 0xF0) | v >> 4)
                        };
                        self.wr(bus, hl, m);
                        self.a = a;
                        self.set_f((self.f & CF) | SZP[a as usize]);
                        self.wz = hl.wrapping_add(1);
                    }
                    _ => {}
                },
            },
            2 if y >= 4 && z <= 3 => self.block(bus, y, z),
            _ => {}
        }
    }

    /// LDI LDD LDIR LDDR, CPI CPD CPIR CPDR, INI IND INIR INDR, OUTI OUTD OTIR OTDR.
    fn block<B: Z80Bus>(&mut self, bus: &mut B, y: u8, z: u8) {
        let dec = y & 1 != 0;
        let rep = y >= 6;
        let step = |v: u16| if dec { v.wrapping_sub(1) } else { v.wrapping_add(1) };
        match z {
            0 => {
                let hl = self.hl();
                let de = self.de();
                let v = self.rd(bus, hl);
                self.wr(bus, de, v);
                self.tick(bus, 2);
                self.set_hl(step(hl));
                self.set_de(step(de));
                let bc = self.bc().wrapping_sub(1);
                self.set_bc(bc);
                let n = v.wrapping_add(self.a);
                let mut f = (self.f & (SF | ZF | CF)) | (n & XF) | ((n & 0x02) << 4) | if bc != 0 { PF } else { 0 };
                if rep && bc != 0 {
                    self.tick(bus, 5);
                    f = self.repeat(f);
                }
                self.set_f(f);
            }
            1 => {
                let hl = self.hl();
                let v = self.rd(bus, hl);
                self.tick(bus, 5);
                self.set_hl(step(hl));
                let bc = self.bc().wrapping_sub(1);
                self.set_bc(bc);
                self.wz = step(self.wz);
                let r = self.a.wrapping_sub(v);
                let h = (self.a ^ v ^ r) & HF;
                let n = r.wrapping_sub((h != 0) as u8);
                let mut f =
                    (self.f & CF) | NF | (SZ[r as usize] & (SF | ZF)) | h | (n & XF) | ((n & 0x02) << 4) | if bc != 0 { PF } else { 0 };
                if rep && bc != 0 && r != 0 {
                    self.tick(bus, 5);
                    f = self.repeat(f);
                }
                self.set_f(f);
            }
            _ => {
                self.tick(bus, 1);
                let (v, k) = if z == 2 {
                    let bc = self.bc();
                    let v = self.io_in(bus, bc);
                    self.wz = step(bc);
                    self.b = self.b.wrapping_sub(1);
                    let hl = self.hl();
                    self.wr(bus, hl, v);
                    self.set_hl(step(hl));
                    let c = if dec { self.c.wrapping_sub(1) } else { self.c.wrapping_add(1) };
                    (v, v as u16 + c as u16)
                } else {
                    let hl = self.hl();
                    let v = self.rd(bus, hl);
                    self.b = self.b.wrapping_sub(1);
                    let bc = self.bc();
                    self.wz = step(bc);
                    self.io_out(bus, bc, v);
                    self.set_hl(step(hl));
                    (v, v as u16 + self.l as u16)
                };
                let b = self.b;
                let carry = k > 0xFF;
                let mut f = SZ[b as usize]
                    | if v & 0x80 != 0 { NF } else { 0 }
                    | if carry { HF | CF } else { 0 }
                    | if parity((k as u8 & 7) ^ b) { PF } else { 0 };
                if rep && b != 0 {
                    self.tick(bus, 5);
                    f = self.repeat(f);
                    // While repeating, P/V and H also see B's next step.
                    let pf = f & PF != 0;
                    let (pf, h) = if carry {
                        if v & 0x80 != 0 {
                            (pf ^ parity(b.wrapping_sub(1) & 7) ^ true, b & 0x0F == 0x00)
                        } else {
                            (pf ^ parity(b.wrapping_add(1) & 7) ^ true, b & 0x0F == 0x0F)
                        }
                    } else {
                        (pf ^ parity(b & 7) ^ true, f & HF != 0)
                    };
                    f = (f & !(PF | HF)) | if pf { PF } else { 0 } | if h { HF } else { 0 };
                }
                self.set_f(f);
            }
        }
    }

    /// A repeating block instruction steps PC back onto itself; WZ = PC + 1 and bits 5/3 of F
    /// come from PC's high byte.
    fn repeat(&mut self, f: u8) -> u8 {
        self.pc = self.pc.wrapping_sub(2);
        self.wz = self.pc.wrapping_add(1);
        (f & !(YF | XF)) | ((self.pc >> 8) as u8 & (YF | XF))
    }
}
