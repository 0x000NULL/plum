//! Instruction execution: effective addresses, flags and every instruction's bus cycles in the
//! order the 68000 runs them.

use super::{Bus, M68k, Op, R, Size, op_of, sr, vector};

/// A resolved effective address.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Ea {
    D(usize),
    A(usize),
    Mem(u32),
    /// A PC-relative operand: read in program space.
    Pc(u32),
    Imm(u32),
}

/// Who computes a control address (see `M68k::control_ea`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctl {
    Lea,
    Movem,
    Jump,
}

#[inline]
fn sext8(v: u32) -> u32 {
    v as u8 as i8 as i32 as u32
}

#[inline]
fn sext16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

#[inline]
fn sext(v: u32, size: Size) -> u32 {
    match size {
        Size::Byte => sext8(v),
        Size::Word => sext16(v),
        Size::Long => v,
    }
}

impl M68k {
    // ---- flags ----

    #[inline]
    fn flag(&self, f: u16) -> bool {
        self.sr & f != 0
    }

    #[inline]
    fn set_flag(&mut self, f: u16, on: bool) {
        if on {
            self.sr |= f;
        } else {
            self.sr &= !f;
        }
    }

    /// N and Z from `r`, V and C cleared, X kept (logical operations and moves).
    #[inline]
    fn flags_logic(&mut self, r: u32, size: Size) {
        let mut f = self.sr & !(sr::N | sr::Z | sr::V | sr::C);
        if r & size.mask() == 0 {
            f |= sr::Z;
        }
        if r & size.msb() != 0 {
            f |= sr::N;
        }
        self.sr = f;
    }

    /// d + s + x with every flag. `keep_z`: ADDX's Z (cleared by a non-zero result, else kept).
    #[inline]
    fn add_flags(&mut self, s: u32, d: u32, x: u32, size: Size, keep_z: bool) -> u32 {
        let m = size.mask();
        let msb = size.msb();
        let (s, d) = (s & m, d & m);
        let r = d.wrapping_add(s).wrapping_add(x) & m;
        let v = (s ^ r) & (d ^ r) & msb != 0;
        let c = ((s & d) | (!r & (s | d))) & msb != 0;
        let z = if keep_z { r == 0 && self.flag(sr::Z) } else { r == 0 };
        let mut f = self.sr & 0xFF00;
        if c {
            f |= sr::C | sr::X;
        }
        if v {
            f |= sr::V;
        }
        if z {
            f |= sr::Z;
        }
        if r & msb != 0 {
            f |= sr::N;
        }
        self.sr = f;
        r
    }

    /// d - s - x with every flag (`set_x` false for CMP, which keeps X).
    #[inline]
    fn sub_flags(&mut self, s: u32, d: u32, x: u32, size: Size, keep_z: bool, set_x: bool) -> u32 {
        let m = size.mask();
        let msb = size.msb();
        let (s, d) = (s & m, d & m);
        let r = d.wrapping_sub(s).wrapping_sub(x) & m;
        let v = (s ^ d) & (r ^ d) & msb != 0;
        let c = ((s & !d) | (r & !d) | (s & r)) & msb != 0;
        let z = if keep_z { r == 0 && self.flag(sr::Z) } else { r == 0 };
        let mut f = self.sr & if set_x { 0xFF00 } else { 0xFF00 | sr::X };
        if c {
            f |= sr::C;
            if set_x {
                f |= sr::X;
            }
        }
        if v {
            f |= sr::V;
        }
        if z {
            f |= sr::Z;
        }
        if r & msb != 0 {
            f |= sr::N;
        }
        self.sr = f;
        r
    }

    /// Condition `cc` (0-15) on the current flags.
    #[inline]
    pub(crate) fn cond(&self, cc: u16) -> bool {
        let c = self.flag(sr::C);
        let v = self.flag(sr::V);
        let z = self.flag(sr::Z);
        let n = self.flag(sr::N);
        match cc & 15 {
            0 => true,
            1 => false,
            2 => !c && !z,
            3 => c || z,
            4 => !c,
            5 => c,
            6 => !z,
            7 => z,
            8 => !v,
            9 => v,
            10 => !n,
            11 => n,
            12 => n == v,
            13 => n != v,
            14 => !z && n == v,
            _ => z || n != v,
        }
    }

    // ---- effective addresses ----

    /// The index of a brief extension word.
    #[inline]
    fn index(&self, ext: u16) -> u32 {
        let r = ((ext >> 12) & 7) as usize;
        let x = if ext & 0x8000 != 0 { self.a[r] } else { self.d[r] };
        let x = if ext & 0x0800 != 0 { x } else { sext16(x) };
        x.wrapping_add(sext8(ext as u32))
    }

    /// Resolves mode/reg for an operand of `size`: extension words are taken (refilling the
    /// queue), (An)+ and -(An) are applied. `predec_idle`: -(An) takes 2 clocks (every mode
    /// that reads; MOVE's destination doesn't).
    fn ea<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, size: Size, predec_idle: bool) -> R<Ea> {
        Ok(match mode {
            0 => Ea::D(reg),
            1 => Ea::A(reg),
            2 => Ea::Mem(self.a[reg]),
            3 => {
                let a = self.a[reg];
                let n = if reg == 7 && size == Size::Byte { 2 } else { size.bytes() };
                // a long access that faults leaves An as it was
                if !(size == Size::Long && a & 1 != 0) {
                    self.a[reg] = a.wrapping_add(n);
                }
                Ea::Mem(a)
            }
            4 => {
                if predec_idle {
                    bus.idle(2);
                }
                self.fault_adj = if size == Size::Long { -2 } else { 0 };
                let n = if reg == 7 && size == Size::Byte { 2 } else { size.bytes() };
                self.a[reg] = self.a[reg].wrapping_sub(n);
                Ea::Mem(self.a[reg])
            }
            5 => {
                let d = self.ext(bus)? as u32;
                self.fault_adj = -4;
                Ea::Mem(self.a[reg].wrapping_add(sext16(d)))
            }
            6 => {
                bus.idle(2);
                let e = self.ext(bus)?;
                self.fault_adj = -4;
                Ea::Mem(self.a[reg].wrapping_add(self.index(e)))
            }
            _ => match reg {
                0 => Ea::Mem(sext16(self.ext(bus)? as u32)),
                1 => Ea::Mem(self.ext32(bus)?),
                2 => {
                    let base = self.pc.wrapping_sub(2);
                    let d = self.ext(bus)? as u32;
                    self.fault_adj = -4;
                    Ea::Pc(base.wrapping_add(sext16(d)))
                }
                3 => {
                    let base = self.pc.wrapping_sub(2);
                    bus.idle(2);
                    let e = self.ext(bus)?;
                    self.fault_adj = -4;
                    Ea::Pc(base.wrapping_add(self.index(e)))
                }
                _ => match size {
                    Size::Byte => Ea::Imm(self.ext(bus)? as u32 & 0xFF),
                    Size::Word => Ea::Imm(self.ext(bus)? as u32),
                    Size::Long => Ea::Imm(self.ext32(bus)?),
                },
            },
        })
    }

    /// Reads the operand at `ea`.
    #[inline]
    fn read<B: Bus>(&mut self, bus: &mut B, ea: Ea, size: Size) -> R<u32> {
        Ok(match ea {
            Ea::D(r) => self.d[r] & size.mask(),
            Ea::A(r) => self.a[r] & size.mask(),
            Ea::Mem(a) => self.read_sized(bus, a, size)?,
            Ea::Pc(a) => {
                if size != Size::Byte && a & 1 != 0 {
                    return Err(self.fail(a, true, true));
                }
                self.read_sized(bus, a, size)?
            }
            Ea::Imm(v) => v,
        })
    }

    /// Writes the operand at `ea` (a data register keeps its upper bits).
    #[inline]
    fn write<B: Bus>(&mut self, bus: &mut B, ea: Ea, size: Size, v: u32) -> R<()> {
        match ea {
            Ea::D(r) => {
                let m = size.mask();
                self.d[r] = (self.d[r] & !m) | (v & m);
            }
            Ea::A(r) => self.a[r] = v,
            Ea::Mem(a) => self.write_sized(bus, a, size, v)?,
            Ea::Pc(_) | Ea::Imm(_) => {}
        }
        Ok(())
    }

    /// Resolves and reads a source operand.
    #[inline]
    fn src<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, size: Size) -> R<u32> {
        let ea = self.ea(bus, mode, reg, size, true)?;
        self.read(bus, ea, size)
    }

    /// A control addressing mode's address (LEA, PEA, JMP, JSR, MOVEM). LEA and PEA (`Ctl::Lea`)
    /// and MOVEM take every extension word through the queue; an index costs LEA and PEA 2 more
    /// clocks after the word. JMP and JSR (`Ctl::Jump`) take the last word without a fetch, as the
    /// jump refills the queue anyway, and spend the time as internal clocks instead.
    fn control_ea<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, kind: Ctl) -> R<u32> {
        let jump = kind == Ctl::Jump;
        let take = |cpu: &mut M68k, bus: &mut B| -> R<u16> { if jump { Ok(cpu.irc) } else { cpu.ext(bus) } };
        let base = match mode {
            2 => return Ok(self.a[reg]),
            5 | 6 => self.a[reg],
            _ => self.pc.wrapping_sub(2),
        };
        let indexed = mode == 6 || (mode == 7 && reg == 3);
        if indexed {
            bus.idle(if jump { 6 } else { 2 });
            let e = take(self, bus)?;
            if kind == Ctl::Lea {
                bus.idle(2);
            }
            return Ok(base.wrapping_add(self.index(e)));
        }
        if mode == 7 && reg == 1 {
            let hi = self.ext(bus)? as u32;
            let lo = take(self, bus)? as u32;
            return Ok(hi << 16 | lo);
        }
        if jump {
            bus.idle(2);
        }
        let d = sext16(take(self, bus)? as u32);
        Ok(if mode == 7 && reg == 0 { d } else { base.wrapping_add(d) })
    }

    /// Pushes a long (high word first).
    fn push32<B: Bus>(&mut self, bus: &mut B, v: u32) -> R<()> {
        let sp = self.a[7].wrapping_sub(4);
        self.a[7] = sp;
        self.wr32(bus, sp, v)
    }

    /// Pops a long.
    fn pop32<B: Bus>(&mut self, bus: &mut B) -> R<u32> {
        let sp = self.a[7];
        let v = self.rd32(bus, sp)?;
        self.a[7] = sp.wrapping_add(4);
        Ok(v)
    }

    // ---- the instructions ----

    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B) -> R<()> {
        let op = self.ir;
        let mode = (op >> 3) & 7;
        let reg = (op & 7) as usize;
        let rx = ((op >> 9) & 7) as usize;
        match op_of(op) {
            Op::Illegal => self.exception_here(bus, vector::ILLEGAL),
            Op::LineA => self.exception_here(bus, vector::LINE_A),
            Op::LineF => self.exception_here(bus, vector::LINE_F),
            Op::OriCcr | Op::AndiCcr | Op::EoriCcr => {
                let imm = self.ext(bus)?;
                let ccr = self.sr & 0xFF;
                let v = match op_of(op) {
                    Op::OriCcr => ccr | imm,
                    Op::AndiCcr => ccr & imm,
                    _ => ccr ^ imm,
                } & 0x1F;
                self.sr = (self.sr & 0xFF00) | v;
                bus.idle(8);
                self.reread_queue(bus)
            }
            Op::OriSr | Op::AndiSr | Op::EoriSr => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                let imm = self.ext(bus)?;
                let v = match op_of(op) {
                    Op::OriSr => self.sr | imm,
                    Op::AndiSr => self.sr & imm,
                    _ => self.sr ^ imm,
                };
                self.set_sr(v);
                bus.idle(8);
                self.reread_queue(bus)
            }
            Op::Ori | Op::Andi | Op::Subi | Op::Addi | Op::Eori | Op::Cmpi => self.alu_imm(bus, op, mode, reg),
            Op::BitImm | Op::BitReg => self.bit_op(bus, op, mode, reg, rx),
            Op::Movep => self.movep(bus, op, reg, rx),
            Op::Move => self.op_move(bus, op, mode, reg, rx),
            Op::Movea => {
                let size = if op >> 12 == 3 { Size::Word } else { Size::Long };
                let v = self.src(bus, mode, reg, size)?;
                self.a[rx] = sext(v, size);
                self.prefetch(bus)
            }
            Op::Negx | Op::Neg | Op::Not | Op::Clr => self.unary(bus, op, mode, reg),
            Op::MoveFromSr => {
                let ea = self.ea(bus, mode, reg, Size::Word, true)?;
                if let Ea::Mem(a) = ea {
                    self.rd16(bus, a)?;
                    self.prefetch(bus)?;
                    self.wr16(bus, a, self.sr)
                } else {
                    self.prefetch(bus)?;
                    bus.idle(2);
                    self.write(bus, ea, Size::Word, self.sr as u32)
                }
            }
            Op::MoveToCcr => {
                let v = self.src(bus, mode, reg, Size::Word)?;
                self.sr = (self.sr & 0xFF00) | (v as u16 & 0x1F);
                bus.idle(4);
                self.reread_queue(bus)
            }
            Op::MoveToSr => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                let v = self.src(bus, mode, reg, Size::Word)?;
                self.set_sr(v as u16);
                bus.idle(4);
                self.reread_queue(bus)
            }
            Op::Chk => self.chk(bus, mode, reg, rx),
            Op::Lea => {
                let a = self.control_ea(bus, mode, reg, Ctl::Lea)?;
                self.a[rx] = a;
                self.prefetch(bus)
            }
            Op::Pea => {
                let a = self.control_ea(bus, mode, reg, Ctl::Lea)?;
                if mode == 7 && reg <= 1 {
                    self.push32(bus, a)?;
                    self.prefetch(bus)
                } else {
                    self.prefetch(bus)?;
                    self.push32(bus, a)
                }
            }
            Op::Nbcd => {
                let ea = self.ea(bus, mode, reg, Size::Byte, true)?;
                let d = self.read(bus, ea, Size::Byte)?;
                let r = self.sbcd_core(d, 0);
                self.prefetch(bus)?;
                if let Ea::D(_) = ea {
                    bus.idle(2);
                }
                self.write(bus, ea, Size::Byte, r)
            }
            Op::Swap => {
                let v = self.d[reg].rotate_left(16);
                self.d[reg] = v;
                self.flags_logic(v, Size::Long);
                self.prefetch(bus)
            }
            Op::Ext => {
                let v = if op & 0x40 == 0 {
                    let v = sext8(self.d[reg]) & 0xFFFF;
                    self.d[reg] = (self.d[reg] & 0xFFFF_0000) | v;
                    self.flags_logic(v, Size::Word);
                    v
                } else {
                    let v = sext16(self.d[reg]);
                    self.d[reg] = v;
                    self.flags_logic(v, Size::Long);
                    v
                };
                let _ = v;
                self.prefetch(bus)
            }
            Op::MovemToMem => self.movem_to_mem(bus, op, mode, reg),
            Op::MovemToReg => self.movem_to_reg(bus, op, mode, reg),
            Op::Tst => {
                let size = Size::from_bits(op >> 6).unwrap();
                let v = self.src(bus, mode, reg, size)?;
                self.flags_logic(v, size);
                self.prefetch(bus)
            }
            Op::Tas => {
                let ea = self.ea(bus, mode, reg, Size::Byte, true)?;
                match ea {
                    Ea::Mem(a) => {
                        let v = self.rd8(bus, a) as u32;
                        self.flags_logic(v, Size::Byte);
                        bus.idle(2);
                        if bus.tas_writes() {
                            self.wr8(bus, a, v as u8 | 0x80);
                        } else {
                            bus.idle(4);
                        }
                        self.prefetch(bus)
                    }
                    _ => {
                        let v = self.read(bus, ea, Size::Byte)?;
                        self.flags_logic(v, Size::Byte);
                        self.write(bus, ea, Size::Byte, v | 0x80)?;
                        self.prefetch(bus)
                    }
                }
            }
            Op::Trap => self.exception_next(bus, vector::TRAP + (op & 15) as u32, 4),
            Op::Link => {
                let d = self.ext(bus)? as u32;
                let v = self.a[reg];
                let sp = self.a[7].wrapping_sub(4);
                self.a[7] = sp;
                self.wr32(bus, sp, v)?;
                self.a[reg] = sp;
                self.a[7] = self.a[7].wrapping_add(sext16(d));
                self.prefetch(bus)
            }
            Op::Unlk => {
                self.fault_adj = 0;
                let a = self.a[reg];
                let v = self.rd32(bus, a)?;
                self.a[7] = a.wrapping_add(4);
                self.a[reg] = v;
                self.prefetch(bus)
            }
            Op::MoveToUsp => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                self.other_sp = self.a[reg];
                self.prefetch(bus)
            }
            Op::MoveFromUsp => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                self.a[reg] = self.other_sp;
                self.prefetch(bus)
            }
            Op::Reset => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                bus.reset_devices();
                bus.idle(128);
                self.prefetch(bus)
            }
            Op::Nop => self.prefetch(bus),
            Op::Stop => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                let imm = self.irc;
                self.set_sr(imm);
                bus.idle(4);
                self.stopped = true;
                Ok(())
            }
            Op::Rte => {
                if !self.supervisor() {
                    return self.exception_here(bus, vector::PRIVILEGE);
                }
                let sp = self.a[7];
                let s = self.rd16(bus, sp)?;
                let hi = self.rd16(bus, sp.wrapping_add(2))? as u32;
                let lo = self.rd16(bus, sp.wrapping_add(4))? as u32;
                self.a[7] = sp.wrapping_add(6);
                self.set_sr(s);
                self.jump(bus, hi << 16 | lo)
            }
            Op::Rts => {
                let pc = self.pop32(bus)?;
                self.jump(bus, pc)
            }
            Op::Rtr => {
                let sp = self.a[7];
                let c = self.rd16(bus, sp)?;
                let pc = self.rd32(bus, sp.wrapping_add(2))?;
                self.a[7] = sp.wrapping_add(6);
                self.sr = (self.sr & 0xFF00) | (c & 0x1F);
                self.jump(bus, pc)
            }
            Op::Trapv => {
                if self.flag(sr::V) {
                    // the next word is read, then the trap is taken
                    let pc = self.pc;
                    self.rd16(bus, pc)?;
                    self.exception_next(bus, vector::TRAPV, 0)
                } else {
                    self.prefetch(bus)
                }
            }
            Op::Jmp => {
                // a fault at the target stacks the address after JMP's opcode
                let back = self.pc.wrapping_sub(2);
                let a = self.control_ea(bus, mode, reg, Ctl::Jump)?;
                self.jump_stacking(bus, a, back.wrapping_sub(a) as i32, |_, _| Ok(()))
            }
            Op::Jsr => {
                let a = self.control_ea(bus, mode, reg, Ctl::Jump)?;
                // the address after the instruction ((An) has no extension word)
                let ret = if mode == 2 { self.pc.wrapping_sub(2) } else { self.pc };
                // a fault at the target stacks the return address
                self.jump_stacking(bus, a, ret.wrapping_sub(a) as i32, |cpu, bus| cpu.push32(bus, ret))
            }
            Op::Addq | Op::Subq => self.addq(bus, op, mode, reg),
            Op::Scc => {
                let v = if self.cond(op >> 8) { 0xFF } else { 0 };
                let ea = self.ea(bus, mode, reg, Size::Byte, true)?;
                if let Ea::Mem(a) = ea {
                    self.rd8(bus, a);
                    self.prefetch(bus)?;
                    self.wr8(bus, a, v as u8);
                    Ok(())
                } else {
                    self.prefetch(bus)?;
                    if v != 0 {
                        bus.idle(2);
                    }
                    self.write(bus, ea, Size::Byte, v)
                }
            }
            Op::Dbcc => {
                if self.cond(op >> 8) {
                    bus.idle(4);
                    self.ext(bus)?;
                    self.prefetch(bus)
                } else {
                    bus.idle(2);
                    let c = (self.d[reg] as u16).wrapping_sub(1);
                    if c != 0xFFFF {
                        // the branch is fetched before the counter is written back, and its
                        // fault stacks the address after the displacement
                        let target = self.pc.wrapping_sub(2).wrapping_add(sext16(self.irc as u32));
                        let adj = self.pc.wrapping_sub(target) as i32;
                        let r = self.jump_stacking(bus, target, adj, |_, _| Ok(()));
                        if r.is_ok() {
                            self.d[reg] = (self.d[reg] & 0xFFFF_0000) | c as u32;
                        }
                        r
                    } else {
                        self.d[reg] = (self.d[reg] & 0xFFFF_0000) | c as u32;
                        bus.idle(2);
                        self.ext(bus)?;
                        self.prefetch(bus)
                    }
                }
            }
            Op::Bra | Op::Bcc | Op::Bsr => self.branch(bus, op),
            Op::Moveq => {
                let v = sext8(op as u32);
                self.d[rx] = v;
                self.flags_logic(v, Size::Long);
                self.prefetch(bus)
            }
            Op::Or | Op::And | Op::Add | Op::Sub => self.alu_to_reg(bus, op, mode, reg, rx),
            Op::OrToEa | Op::AndToEa | Op::AddToEa | Op::SubToEa => self.alu_to_ea(bus, op, mode, reg, rx),
            Op::Eor => {
                let size = Size::from_bits(op >> 6).unwrap();
                let s = self.d[rx];
                if mode == 0 {
                    let r = (self.d[reg] ^ s) & size.mask();
                    self.write(bus, Ea::D(reg), size, r)?;
                    self.flags_logic(r, size);
                    self.prefetch(bus)?;
                    if size == Size::Long {
                        bus.idle(4);
                    }
                    Ok(())
                } else {
                    self.rmw(bus, mode, reg, size, |cpu, d| {
                        let r = (d ^ s) & size.mask();
                        cpu.flags_logic(r, size);
                        r
                    })
                }
            }
            Op::Cmp => {
                let size = Size::from_bits(op >> 6).unwrap();
                let s = self.src(bus, mode, reg, size)?;
                self.sub_flags(s, self.d[rx], 0, size, false, false);
                self.prefetch(bus)?;
                if size == Size::Long {
                    bus.idle(2);
                }
                Ok(())
            }
            Op::Cmpa => {
                let size = if op & 0x100 == 0 { Size::Word } else { Size::Long };
                let s = sext(self.src(bus, mode, reg, size)?, size);
                self.sub_flags(s, self.a[rx], 0, Size::Long, false, false);
                self.prefetch(bus)?;
                bus.idle(2);
                Ok(())
            }
            Op::Cmpm => {
                let size = Size::from_bits(op >> 6).unwrap();
                self.fault_adj = 0;
                let s = self.cmpm_read(bus, reg, size, true)?;
                let d = self.cmpm_read(bus, rx, size, false)?;
                self.sub_flags(s, d, 0, size, false, false);
                self.prefetch(bus)
            }
            Op::Adda | Op::Suba => {
                let size = if op & 0x100 == 0 { Size::Word } else { Size::Long };
                let s = sext(self.src(bus, mode, reg, size)?, size);
                self.a[rx] = if op_of(op) == Op::Adda { self.a[rx].wrapping_add(s) } else { self.a[rx].wrapping_sub(s) };
                self.prefetch(bus)?;
                bus.idle(if size == Size::Word || mode <= 1 || (mode == 7 && reg == 4) { 4 } else { 2 });
                Ok(())
            }
            Op::Addx | Op::Subx => self.addx(bus, op, reg, rx),
            Op::Abcd | Op::Sbcd => self.bcd(bus, op, reg, rx),
            Op::Mulu | Op::Muls => self.mul(bus, op, mode, reg, rx),
            Op::Divu => self.divu(bus, mode, reg, rx),
            Op::Divs => self.divs(bus, mode, reg, rx),
            Op::Exg => {
                match (op >> 3) & 0x1F {
                    0x08 => self.d.swap(rx, reg),
                    0x09 => self.a.swap(rx, reg),
                    _ => std::mem::swap(&mut self.d[rx], &mut self.a[reg]),
                }
                self.prefetch(bus)?;
                bus.idle(2);
                Ok(())
            }
            Op::ShiftReg => self.shift_reg(bus, op, reg, rx),
            Op::ShiftMem => {
                let kind = (op >> 9) & 3;
                let left = op & 0x100 != 0;
                self.rmw(bus, mode, reg, Size::Word, |cpu, d| cpu.shift(kind, left, d, 1, Size::Word))
            }
        }
    }

    /// The queue refill after an instruction that may change the CPU's mode (writes to SR/CCR):
    /// the 68000 re-reads the next two words.
    fn reread_queue<B: Bus>(&mut self, bus: &mut B) -> R<()> {
        let pc = self.pc.wrapping_sub(2);
        self.jump(bus, pc)
    }

    /// A read-modify-write on a memory operand: read, prefetch, write.
    fn rmw<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, size: Size, f: impl FnOnce(&mut M68k, u32) -> u32) -> R<()> {
        let ea = self.ea(bus, mode, reg, size, true)?;
        let d = self.read(bus, ea, size)?;
        let r = f(self, d);
        self.prefetch(bus)?;
        self.write_back(bus, ea, size, r)
    }

    /// The write of a read-modify-write: a long goes low word first.
    #[inline]
    fn write_back<B: Bus>(&mut self, bus: &mut B, ea: Ea, size: Size, v: u32) -> R<()> {
        match (ea, size) {
            (Ea::Mem(a), Size::Long) => self.wr32_lo_first(bus, a, v),
            _ => self.write(bus, ea, size, v),
        }
    }

    fn alu_imm<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let imm = match size {
            Size::Byte => self.ext(bus)? as u32 & 0xFF,
            Size::Word => self.ext(bus)? as u32,
            Size::Long => self.ext32(bus)?,
        };
        let kind = op_of(op);
        let compute = |cpu: &mut M68k, d: u32| -> u32 {
            match kind {
                Op::Ori => {
                    let r = (d | imm) & size.mask();
                    cpu.flags_logic(r, size);
                    r
                }
                Op::Andi => {
                    let r = d & imm & size.mask();
                    cpu.flags_logic(r, size);
                    r
                }
                Op::Eori => {
                    let r = (d ^ imm) & size.mask();
                    cpu.flags_logic(r, size);
                    r
                }
                Op::Addi => cpu.add_flags(imm, d, 0, size, false),
                Op::Subi => cpu.sub_flags(imm, d, 0, size, false, true),
                _ => {
                    cpu.sub_flags(imm, d, 0, size, false, false);
                    d
                }
            }
        };
        if mode == 0 {
            let r = compute(self, self.d[reg] & size.mask());
            if kind != Op::Cmpi {
                self.write(bus, Ea::D(reg), size, r)?;
            }
            self.prefetch(bus)?;
            if size == Size::Long {
                bus.idle(if kind == Op::Cmpi { 2 } else { 4 });
            }
            return Ok(());
        }
        let ea = self.ea(bus, mode, reg, size, true)?;
        let d = self.read(bus, ea, size)?;
        let r = compute(self, d);
        self.prefetch(bus)?;
        if kind != Op::Cmpi {
            self.write_back(bus, ea, size, r)?;
        }
        Ok(())
    }

    fn bit_op<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize, rx: usize) -> R<()> {
        let kind = (op >> 6) & 3; // 0 BTST, 1 BCHG, 2 BCLR, 3 BSET
        let bit = if op_of(op) == Op::BitImm { self.ext(bus)? as u32 } else { self.d[rx] };
        if mode == 0 {
            let n = bit & 31;
            let v = self.d[reg];
            self.set_flag(sr::Z, v & (1 << n) == 0);
            self.prefetch(bus)?;
            let r = match kind {
                0 => {
                    bus.idle(2);
                    return Ok(());
                }
                1 => v ^ (1 << n),
                2 => v & !(1 << n),
                _ => v | (1 << n),
            };
            self.d[reg] = r;
            let extra = if n >= 16 { 2 } else { 0 };
            bus.idle(if kind == 2 { 4 + extra } else { 2 + extra });
            return Ok(());
        }
        let n = bit & 7;
        let ea = self.ea(bus, mode, reg, Size::Byte, true)?;
        let v = self.read(bus, ea, Size::Byte)?;
        self.set_flag(sr::Z, v & (1 << n) == 0);
        self.prefetch(bus)?;
        let r = match kind {
            0 => {
                if let Ea::Imm(_) = ea {
                    bus.idle(2);
                }
                return Ok(());
            }
            1 => v ^ (1 << n),
            2 => v & !(1 << n),
            _ => v | (1 << n),
        };
        self.write(bus, ea, Size::Byte, r)
    }

    fn movep<B: Bus>(&mut self, bus: &mut B, op: u16, reg: usize, rx: usize) -> R<()> {
        let d = self.ext(bus)? as u32;
        let addr = self.a[reg].wrapping_add(sext16(d));
        let long = op & 0x40 != 0;
        let n = if long { 4 } else { 2 };
        if op & 0x80 != 0 {
            let v = self.d[rx];
            for i in 0..n {
                let b = (v >> (8 * (n - 1 - i))) as u8;
                self.wr8(bus, addr.wrapping_add(2 * i), b);
            }
        } else {
            let mut v = 0u32;
            for i in 0..n {
                v = v << 8 | self.rd8(bus, addr.wrapping_add(2 * i)) as u32;
            }
            if long {
                self.d[rx] = v;
            } else {
                self.d[rx] = (self.d[rx] & 0xFFFF_0000) | v;
            }
        }
        self.prefetch(bus)
    }

    fn op_move<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize, rx: usize) -> R<()> {
        let size = match op >> 12 {
            1 => Size::Byte,
            3 => Size::Word,
            _ => Size::Long,
        };
        let dmode = (op >> 6) & 7;
        let src_mem = mode >= 2 && !(mode == 7 && reg == 4);
        let v = self.src(bus, mode, reg, size)?;
        match dmode {
            0 => {
                self.write(bus, Ea::D(rx), size, v)?;
                self.flags_logic(v, size);
                self.prefetch(bus)
            }
            4 => {
                let n = if rx == 7 && size == Size::Byte { 2 } else { size.bytes() };
                let a = self.a[rx].wrapping_sub(n);
                self.move_flags_before(v, size, src_mem, 4);
                self.fault_adj = -2;
                if size == Size::Long {
                    // the prefetch read comes first but IR keeps the opcode until both words
                    // are written, low word first; a fault leaves An as it was
                    let next = self.fetch(bus)?;
                    self.wr16(bus, a.wrapping_add(2), v as u16)?;
                    self.wr16(bus, a, (v >> 16) as u16)?;
                    self.a[rx] = a;
                    self.flags_logic(v, size);
                    self.ir = self.irc;
                    self.irc = next;
                    return Ok(());
                }
                self.prefetch(bus)?;
                self.a[rx] = a;
                match size {
                    Size::Byte => {
                        self.wr8(bus, a, v as u8);
                        Ok(())
                    }
                    _ => self.wr16(bus, a, v as u16),
                }
            }
            7 if rx == 1 && src_mem => {
                // (xxx).l after a memory source: the low address word is used from the queue,
                // written to, and only then refilled
                let hi = self.ext(bus)? as u32;
                let a = hi << 16 | self.irc as u32;
                self.fault_adj = -2;
                self.move_flags_before(v, size, src_mem, 8);
                self.write(bus, Ea::Mem(a), size, v)?;
                self.flags_logic(v, size);
                self.irc = self.fetch(bus)?;
                self.prefetch(bus)
            }
            _ => {
                // (An)+ steps An only once the write is done
                let postinc = dmode == 3;
                let ea = self.ea(bus, if postinc { 2 } else { dmode }, rx, size, false)?;
                self.fault_adj = if dmode <= 3 { 0 } else { -2 };
                self.move_flags_before(v, size, src_mem, if dmode == 7 { 7 + rx as u16 } else { dmode });
                self.write(bus, ea, size, v)?;
                if postinc {
                    let n = if rx == 7 && size == Size::Byte { 2 } else { size.bytes() };
                    self.a[rx] = self.a[rx].wrapping_add(n);
                }
                self.flags_logic(v, size);
                self.prefetch(bus)
            }
        }
    }

    /// MOVE's flags before its memory write: what a fault on the first write leaves behind (the
    /// whole long's flags are set after the write). A byte or word has its final flags already.
    /// A long from a register or an immediate leaves them alone for (An) and (An)+, takes N and Z
    /// from the long but keeps V and C for d16(An) and d8(An,Xn), and sets them all otherwise;
    /// from memory it takes N and Z from the low word for (An), (An)+ and (xxx).l, and from the
    /// long otherwise.
    #[inline]
    fn move_flags_before(&mut self, v: u32, size: Size, src_mem: bool, dst: u16) {
        if size != Size::Long {
            self.flags_logic(v, size);
            return;
        }
        // dst: the destination's kind, 0-6 the mode, 7 (xxx).w, 8 (xxx).l
        if !src_mem {
            match dst {
                2 | 3 => {}
                5 | 6 => {
                    let vc = self.sr & (sr::V | sr::C);
                    self.flags_logic(v, size);
                    self.sr |= vc;
                }
                _ => self.flags_logic(v, size),
            }
        } else if matches!(dst, 2 | 3 | 8) {
            self.flags_logic(v & 0xFFFF, Size::Word);
        } else {
            self.flags_logic(v, size);
        }
    }

    fn unary<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let kind = op_of(op);
        let compute = |cpu: &mut M68k, d: u32| -> u32 {
            match kind {
                Op::Negx => {
                    let x = cpu.flag(sr::X) as u32;
                    cpu.sub_flags(d, 0, x, size, true, true)
                }
                Op::Neg => cpu.sub_flags(d, 0, 0, size, false, true),
                Op::Not => {
                    let r = !d & size.mask();
                    cpu.flags_logic(r, size);
                    r
                }
                _ => {
                    cpu.flags_logic(0, size);
                    0
                }
            }
        };
        if mode == 0 {
            let r = compute(self, self.d[reg] & size.mask());
            self.write(bus, Ea::D(reg), size, r)?;
            self.prefetch(bus)?;
            if size == Size::Long {
                bus.idle(2);
            }
            return Ok(());
        }
        self.rmw(bus, mode, reg, size, compute)
    }

    fn chk<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, rx: usize) -> R<()> {
        let bound = self.src(bus, mode, reg, Size::Word)? as u16;
        let v = self.d[rx] as u16;
        // N is the register's sign; Z, V and C are cleared
        self.sr &= !(sr::N | sr::Z | sr::V | sr::C);
        if (v as i16) < 0 {
            self.sr |= sr::N;
        }
        bus.idle(4);
        if (v as i16) > (bound as i16) {
            return self.exception_next(bus, vector::CHK, 4);
        }
        if (v as i16) < 0 {
            // the bound comparison's result decides 2 more clocks
            let extra = if bound.wrapping_sub(v) & 0x8000 == 0 { 6 } else { 4 };
            return self.exception_next(bus, vector::CHK, extra);
        }
        bus.idle(2);
        self.prefetch(bus)
    }

    fn movem_to_mem<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize) -> R<()> {
        let size = if op & 0x40 != 0 { Size::Long } else { Size::Word };
        let mask = self.ext(bus)?;
        self.fault_adj = 0;
        if mode == 4 {
            // registers stored from A7 down to D0
            let mut a = self.a[reg];
            for i in 0..16 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let r = 15 - i;
                let v = if r < 8 { self.d[r] } else { self.a[r - 8] };
                match size {
                    Size::Word => {
                        a = a.wrapping_sub(2);
                        self.wr16(bus, a, v as u16)?;
                    }
                    _ => {
                        a = a.wrapping_sub(4);
                        self.wr16(bus, a.wrapping_add(2), v as u16)?;
                        self.wr16(bus, a, (v >> 16) as u16)?;
                    }
                }
            }
            self.a[reg] = a;
            return self.prefetch(bus);
        }
        let mut a = self.control_ea(bus, mode, reg, Ctl::Movem)?;
        self.fault_adj = 0;
        for i in 0..16 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let v = if i < 8 { self.d[i] } else { self.a[i - 8] };
            match size {
                Size::Word => {
                    self.wr16(bus, a, v as u16)?;
                    a = a.wrapping_add(2);
                }
                _ => {
                    self.wr32(bus, a, v)?;
                    a = a.wrapping_add(4);
                }
            }
        }
        self.prefetch(bus)
    }

    fn movem_to_reg<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize) -> R<()> {
        let size = if op & 0x40 != 0 { Size::Long } else { Size::Word };
        let mask = self.ext(bus)?;
        let mut a = if mode == 3 { self.a[reg] } else { self.control_ea(bus, mode, reg, Ctl::Movem)? };
        self.fault_adj = 0;
        let program = mode == 7 && reg >= 2;
        for i in 0..16 {
            if mask & (1 << i) == 0 {
                continue;
            }
            if program && a & 1 != 0 {
                return Err(self.fail(a, true, true));
            }
            let v = match size {
                Size::Word => {
                    let v = sext16(self.rd16(bus, a)? as u32);
                    a = a.wrapping_add(2);
                    v
                }
                _ => {
                    let v = self.rd32(bus, a)?;
                    a = a.wrapping_add(4);
                    v
                }
            };
            if i < 8 {
                self.d[i] = v;
            } else {
                self.a[i - 8] = v;
            }
        }
        // the 68000 reads one more word past the list
        self.rd16(bus, a)?;
        if mode == 3 {
            self.a[reg] = a;
        }
        self.prefetch(bus)
    }

    fn addq<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let q = match (op >> 9) & 7 {
            0 => 8,
            n => n as u32,
        };
        let add = op_of(op) == Op::Addq;
        match mode {
            1 => {
                self.a[reg] = if add { self.a[reg].wrapping_add(q) } else { self.a[reg].wrapping_sub(q) };
                self.prefetch(bus)?;
                bus.idle(4);
                Ok(())
            }
            0 => {
                let d = self.d[reg];
                let r = if add { self.add_flags(q, d, 0, size, false) } else { self.sub_flags(q, d, 0, size, false, true) };
                self.write(bus, Ea::D(reg), size, r)?;
                self.prefetch(bus)?;
                if size == Size::Long {
                    bus.idle(4);
                }
                Ok(())
            }
            _ => self.rmw(bus, mode, reg, size, |cpu, d| {
                if add { cpu.add_flags(q, d, 0, size, false) } else { cpu.sub_flags(q, d, 0, size, false, true) }
            }),
        }
    }

    fn branch<B: Bus>(&mut self, bus: &mut B, op: u16) -> R<()> {
        let disp8 = op & 0xFF;
        let base = self.pc.wrapping_sub(2);
        let taken = match op_of(op) {
            Op::Bcc => self.cond(op >> 8),
            _ => true,
        };
        let disp = if disp8 == 0 { sext16(self.irc as u32) } else { sext8(disp8 as u32) };
        if !taken {
            bus.idle(4);
            if disp8 == 0 {
                self.ext(bus)?;
            }
            return self.prefetch(bus);
        }
        bus.idle(2);
        let target = base.wrapping_add(disp);
        if op_of(op) == Op::Bsr {
            let ret = if disp8 == 0 { self.pc } else { self.pc.wrapping_sub(2) };
            self.push32(bus, ret)?;
            // BSR's fault stacks the target itself
            return self.jump_stacking(bus, target, 0, |_, _| Ok(()));
        }
        self.jump(bus, target)
    }

    fn alu_to_reg<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize, rx: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let s = self.src(bus, mode, reg, size)?;
        let d = self.d[rx];
        let r = match op_of(op) {
            Op::Or => {
                let r = (d | s) & size.mask();
                self.flags_logic(r, size);
                r
            }
            Op::And => {
                let r = d & s & size.mask();
                self.flags_logic(r, size);
                r
            }
            Op::Add => self.add_flags(s, d, 0, size, false),
            _ => self.sub_flags(s, d, 0, size, false, true),
        };
        self.write(bus, Ea::D(rx), size, r)?;
        self.prefetch(bus)?;
        if size == Size::Long {
            bus.idle(if mode <= 1 || (mode == 7 && reg == 4) { 4 } else { 2 });
        }
        Ok(())
    }

    fn alu_to_ea<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize, rx: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let s = self.d[rx];
        let kind = op_of(op);
        self.rmw(bus, mode, reg, size, |cpu, d| match kind {
            Op::OrToEa => {
                let r = (d | s) & size.mask();
                cpu.flags_logic(r, size);
                r
            }
            Op::AndToEa => {
                let r = d & s & size.mask();
                cpu.flags_logic(r, size);
                r
            }
            Op::AddToEa => cpu.add_flags(s, d, 0, size, false),
            _ => cpu.sub_flags(s, d, 0, size, false, true),
        })
    }

    fn addx<B: Bus>(&mut self, bus: &mut B, op: u16, reg: usize, rx: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let add = op_of(op) == Op::Addx;
        let x = self.flag(sr::X) as u32;
        if op & 8 == 0 {
            let (s, d) = (self.d[reg], self.d[rx]);
            let r = if add { self.add_flags(s, d, x, size, true) } else { self.sub_flags(s, d, x, size, true, true) };
            self.write(bus, Ea::D(rx), size, r)?;
            self.prefetch(bus)?;
            if size == Size::Long {
                bus.idle(4);
            }
            return Ok(());
        }
        // -(Ay), -(Ax): a long is read low word first, An stepping down 2 before each word (so a
        // fault on the low word leaves An 2 down), and the low word is written before the
        // prefetch, the high word after it
        bus.idle(2);
        self.fault_adj = 0;
        let s = self.read_predec(bus, reg, size)?;
        let d = self.read_predec(bus, rx, size)?;
        let da = self.a[rx];
        let r = if add { self.add_flags(s, d, x, size, true) } else { self.sub_flags(s, d, x, size, true, true) };
        if size == Size::Long {
            self.wr16(bus, da.wrapping_add(2), r as u16)?;
            self.prefetch(bus)?;
            self.wr16(bus, da, (r >> 16) as u16)
        } else {
            self.prefetch(bus)?;
            self.write(bus, Ea::Mem(da), size, r)
        }
    }

    /// CMPM's (An)+ read. For a long, the source's An steps 2 before each word (a fault leaves
    /// it 2 up), the destination's only after both.
    fn cmpm_read<B: Bus>(&mut self, bus: &mut B, r: usize, size: Size, source: bool) -> R<u32> {
        if size != Size::Long {
            if source {
                return self.src(bus, 3, r, size);
            }
            let v = self.src(bus, 2, r, size)?;
            let n = if size == Size::Byte && r == 7 { 2 } else { size.bytes() };
            self.a[r] = self.a[r].wrapping_add(n);
            return Ok(v);
        }
        let a = self.a[r];
        if source {
            self.a[r] = a.wrapping_add(2);
        }
        let hi = self.rd16(bus, a)? as u32;
        self.a[r] = a.wrapping_add(4);
        let lo = self.rd16(bus, a.wrapping_add(2))? as u32;
        Ok(hi << 16 | lo)
    }

    /// ADDX and SUBX's -(An) read.
    fn read_predec<B: Bus>(&mut self, bus: &mut B, r: usize, size: Size) -> R<u32> {
        match size {
            Size::Long => {
                let a = self.a[r];
                let lo = self.rd16(bus, a.wrapping_sub(2))? as u32;
                let hi = self.rd16(bus, a.wrapping_sub(4))? as u32;
                self.a[r] = a.wrapping_sub(4);
                Ok(hi << 16 | lo)
            }
            _ => {
                let n = if size == Size::Byte && r == 7 { 2 } else { size.bytes() };
                self.a[r] = self.a[r].wrapping_sub(n);
                self.read_sized(bus, self.a[r], size)
            }
        }
    }

    /// d + s + X in BCD, setting X, C, Z (cleared when non-zero), N and V.
    fn abcd_core(&mut self, s: u32, d: u32) -> u32 {
        let x = self.flag(sr::X) as u32;
        let bin = s + d + x;
        let mut r = bin;
        if (s & 0xF) + (d & 0xF) + x > 9 {
            r += 6;
        }
        let c = r > 0x9F;
        if c {
            r += 0x60;
        }
        let v = !bin & r & 0x80 != 0;
        self.bcd_flags(r & 0xFF, c, v);
        r & 0xFF
    }

    /// d - s - X in BCD.
    fn sbcd_core(&mut self, s: u32, d: u32) -> u32 {
        let x = self.flag(sr::X) as i32;
        let (s, d) = (s as i32, d as i32);
        let bin = d - s - x;
        let mut r = bin;
        if (d & 0xF) - (s & 0xF) - x < 0 {
            r -= 6;
        }
        let c = bin < 0 || r < 0;
        if bin < 0 {
            r -= 0x60;
        }
        let v = bin & !r & 0x80 != 0;
        let r = r as u32 & 0xFF;
        self.bcd_flags(r, c, v);
        r
    }

    fn bcd_flags(&mut self, r: u32, c: bool, v: bool) {
        let z = self.flag(sr::Z) && r == 0;
        let mut f = self.sr & 0xFF00;
        if c {
            f |= sr::C | sr::X;
        }
        if v {
            f |= sr::V;
        }
        if z {
            f |= sr::Z;
        }
        if r & 0x80 != 0 {
            f |= sr::N;
        }
        self.sr = f;
    }

    fn bcd<B: Bus>(&mut self, bus: &mut B, op: u16, reg: usize, rx: usize) -> R<()> {
        let add = op_of(op) == Op::Abcd;
        if op & 8 == 0 {
            let (s, d) = (self.d[reg] & 0xFF, self.d[rx] & 0xFF);
            let r = if add { self.abcd_core(s, d) } else { self.sbcd_core(s, d) };
            self.d[rx] = (self.d[rx] & !0xFF) | r;
            self.prefetch(bus)?;
            bus.idle(2);
            return Ok(());
        }
        let s = self.src(bus, 4, reg, Size::Byte)?;
        let ea = self.ea(bus, 4, rx, Size::Byte, false)?;
        let d = self.read(bus, ea, Size::Byte)?;
        let r = if add { self.abcd_core(s, d) } else { self.sbcd_core(s, d) };
        self.prefetch(bus)?;
        self.write(bus, ea, Size::Byte, r)
    }

    fn mul<B: Bus>(&mut self, bus: &mut B, op: u16, mode: u16, reg: usize, rx: usize) -> R<()> {
        let s = self.src(bus, mode, reg, Size::Word)?;
        let signed = op_of(op) == Op::Muls;
        let (r, n) = if signed {
            let r = (s as u16 as i16 as i32).wrapping_mul(self.d[rx] as u16 as i16 as i32) as u32;
            // one 2-clock step for each 01 or 10 pair in the source with a 0 appended
            let x = (s << 1) & 0x1FFFF;
            (r, ((x ^ (x >> 1)) & 0xFFFF).count_ones())
        } else {
            ((s & 0xFFFF) * (self.d[rx] & 0xFFFF), (s & 0xFFFF).count_ones())
        };
        self.d[rx] = r;
        self.flags_logic(r, Size::Long);
        self.prefetch(bus)?;
        bus.idle(34 + 2 * n);
        Ok(())
    }

    fn divu<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, rx: usize) -> R<()> {
        let s = self.src(bus, mode, reg, Size::Word)? & 0xFFFF;
        let d = self.d[rx];
        if s == 0 {
            self.set_flag(sr::C, false);
            bus.idle(8);
            return self.exception_next(bus, vector::ZERO_DIVIDE, 0);
        }
        if (d >> 16) >= s {
            bus.idle(6);
            self.sr = (self.sr & !(sr::C | sr::Z)) | sr::V | sr::N;
            return self.prefetch(bus);
        }
        let q = d / s;
        let r = d % s;
        self.d[rx] = r << 16 | q;
        self.flags_logic(q, Size::Word);
        // clocks: the shift-subtract loop as the 68000 runs it
        let mut cycles = 38u32;
        let hdiv = s << 16;
        let mut dividend = d;
        for _ in 0..15 {
            let top = dividend & 0x8000_0000 != 0;
            dividend <<= 1;
            if top {
                dividend = dividend.wrapping_sub(hdiv);
            } else {
                cycles += 2;
                if dividend >= hdiv {
                    dividend = dividend.wrapping_sub(hdiv);
                    cycles -= 1;
                }
            }
        }
        bus.idle(cycles * 2 - 4);
        self.prefetch(bus)
    }

    fn divs<B: Bus>(&mut self, bus: &mut B, mode: u16, reg: usize, rx: usize) -> R<()> {
        let s = self.src(bus, mode, reg, Size::Word)? as u16 as i16 as i32;
        let d = self.d[rx] as i32;
        if s == 0 {
            self.set_flag(sr::C, false);
            bus.idle(8);
            return self.exception_next(bus, vector::ZERO_DIVIDE, 0);
        }
        let mut cycles = 6u32;
        if d < 0 {
            cycles += 1;
        }
        let ad = d.unsigned_abs();
        let as_ = s.unsigned_abs();
        if (ad >> 16) >= as_ {
            bus.idle((cycles + 2) * 2 - 4);
            self.sr = (self.sr & !(sr::C | sr::Z)) | sr::V | sr::N;
            return self.prefetch(bus);
        }
        let q = d.wrapping_div(s);
        let r = d.wrapping_rem(s);
        cycles += 55;
        if s >= 0 {
            if d >= 0 {
                cycles -= 1;
            } else {
                cycles += 1;
            }
        }
        let aq = ad / as_;
        for i in 0..15 {
            if (aq >> (15 - i)) & 1 == 0 {
                cycles += 1;
            }
        }
        if !(-0x8000..=0x7FFF).contains(&q) {
            bus.idle(cycles * 2 - 4);
            self.sr = (self.sr & !(sr::C | sr::Z)) | sr::V | sr::N;
            return self.prefetch(bus);
        }
        self.d[rx] = (r as u32) << 16 | (q as u32 & 0xFFFF);
        self.flags_logic(q as u32, Size::Word);
        bus.idle(cycles * 2 - 4);
        self.prefetch(bus)
    }

    /// One shift or rotate of `d` by `count` (kind: 0 AS, 1 LS, 2 ROX, 3 RO).
    fn shift(&mut self, kind: u16, left: bool, d: u32, count: u32, size: Size) -> u32 {
        let m = size.mask();
        let msb = size.msb();
        let bits = size.bytes() * 8;
        let mut v = d & m;
        let mut c = false;
        let mut overflow = false;
        let mut x = self.flag(sr::X);
        for _ in 0..count {
            match (kind, left) {
                (0, true) | (1, true) => {
                    c = v & msb != 0;
                    let nv = (v << 1) & m;
                    if (nv ^ v) & msb != 0 {
                        overflow = true;
                    }
                    v = nv;
                    x = c;
                }
                (0, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | (v & msb);
                    x = c;
                }
                (1, false) => {
                    c = v & 1 != 0;
                    v >>= 1;
                    x = c;
                }
                (2, true) => {
                    c = v & msb != 0;
                    v = ((v << 1) | x as u32) & m;
                    x = c;
                }
                (2, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if x { msb } else { 0 };
                    x = c;
                }
                (_, true) => {
                    c = v & msb != 0;
                    v = ((v << 1) | c as u32) & m;
                }
                (_, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if c { msb } else { 0 };
                }
            }
        }
        let _ = bits;
        let mut f = self.sr & 0xFF00;
        let keep_x = kind == 3 || (count == 0);
        if keep_x {
            f |= self.sr & sr::X;
        } else if x {
            f |= sr::X;
        }
        if count == 0 {
            // C is cleared, or for ROX takes X
            if kind == 2 && self.flag(sr::X) {
                f |= sr::C;
            }
        } else if c {
            f |= sr::C;
        }
        if kind == 0 && left && overflow {
            f |= sr::V;
        }
        if v == 0 {
            f |= sr::Z;
        }
        if v & msb != 0 {
            f |= sr::N;
        }
        self.sr = f;
        v
    }

    fn shift_reg<B: Bus>(&mut self, bus: &mut B, op: u16, reg: usize, rx: usize) -> R<()> {
        let size = Size::from_bits(op >> 6).unwrap();
        let kind = (op >> 3) & 3;
        let left = op & 0x100 != 0;
        let count = if op & 0x20 != 0 {
            self.d[rx] & 63
        } else {
            match rx {
                0 => 8,
                n => n as u32,
            }
        };
        let r = self.shift(kind, left, self.d[reg], count, size);
        self.write(bus, Ea::D(reg), size, r)?;
        self.prefetch(bus)?;
        bus.idle(if size == Size::Long { 4 } else { 2 } + 2 * count);
        Ok(())
    }
}
