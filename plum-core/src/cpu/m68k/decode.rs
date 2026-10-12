//! The opcode table: each of the 65536 opcodes maps to one [`Op`], with every addressing mode
//! the 68000 does not accept decoded as `Illegal` (or line A / line F). Built at compile time.

/// What an opcode does; the handler reads its operand fields from the opcode itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    Illegal,
    LineA,
    LineF,
    OriCcr,
    OriSr,
    AndiCcr,
    AndiSr,
    EoriCcr,
    EoriSr,
    Ori,
    Andi,
    Subi,
    Addi,
    Eori,
    Cmpi,
    BitImm,
    BitReg,
    Movep,
    Move,
    Movea,
    Negx,
    MoveFromSr,
    Chk,
    Lea,
    Clr,
    Neg,
    MoveToCcr,
    Not,
    MoveToSr,
    Nbcd,
    Swap,
    Pea,
    Ext,
    MovemToMem,
    MovemToReg,
    Tst,
    Tas,
    Trap,
    Link,
    Unlk,
    MoveToUsp,
    MoveFromUsp,
    Reset,
    Nop,
    Stop,
    Rte,
    Rts,
    Trapv,
    Rtr,
    Jsr,
    Jmp,
    Addq,
    Subq,
    Scc,
    Dbcc,
    Bra,
    Bsr,
    Bcc,
    Moveq,
    Or,
    OrToEa,
    Divu,
    Divs,
    Sbcd,
    Sub,
    SubToEa,
    Suba,
    Subx,
    Cmp,
    Cmpa,
    Cmpm,
    Eor,
    And,
    AndToEa,
    Mulu,
    Muls,
    Abcd,
    Exg,
    Add,
    AddToEa,
    Adda,
    Addx,
    ShiftReg,
    ShiftMem,
}

// Addressing-mode classes (Programmer's Reference Manual, table 2-4).
const ALL: u8 = 0;
const DATA: u8 = 1;
const MEMORY: u8 = 2;
const CONTROL: u8 = 3;
const ALTERABLE: u8 = 4;
const DATA_ALT: u8 = 5;
const MEM_ALT: u8 = 6;
const CONTROL_ALT: u8 = 7;

/// Whether mode/reg is an addressing mode of `class`.
const fn ea_ok(mode: u16, reg: u16, class: u8) -> bool {
    // the kind of the mode: 0 Dn, 1 An, 2 (An), 3 (An)+, 4 -(An), 5 d16(An), 6 d8(An,Xn),
    // 7 abs.W, 8 abs.L, 9 d16(PC), 10 d8(PC,Xn), 11 #imm
    let k = if mode < 7 {
        mode
    } else if reg <= 4 {
        7 + reg
    } else {
        return false;
    };
    match class {
        ALL => true,
        DATA => k != 1,
        MEMORY => k >= 2,
        CONTROL => matches!(k, 2 | 5 | 6 | 7 | 8 | 9 | 10),
        ALTERABLE => k <= 8,
        DATA_ALT => k != 1 && k <= 8,
        MEM_ALT => k >= 2 && k <= 8,
        CONTROL_ALT => matches!(k, 2 | 5 | 6 | 7 | 8),
        _ => false,
    }
}

const fn decode(op: u16) -> Op {
    let mode = (op >> 3) & 7;
    let reg = op & 7;
    let sz = (op >> 6) & 3;
    macro_rules! ok {
        ($c:expr) => {
            ea_ok(mode, reg, $c)
        };
    }
    match op >> 12 {
        0x0 => {
            match op {
                0x003C => return Op::OriCcr,
                0x007C => return Op::OriSr,
                0x023C => return Op::AndiCcr,
                0x027C => return Op::AndiSr,
                0x0A3C => return Op::EoriCcr,
                0x0A7C => return Op::EoriSr,
                _ => {}
            }
            if op & 0x0100 != 0 {
                if mode == 1 {
                    return Op::Movep;
                }
                // BTST Dn,<ea> accepts every data mode, immediate included
                return if sz == 0 {
                    if ok!(DATA) { Op::BitReg } else { Op::Illegal }
                } else if ok!(DATA_ALT) {
                    Op::BitReg
                } else {
                    Op::Illegal
                };
            }
            let kind = (op >> 9) & 7;
            if kind == 4 {
                return if sz == 0 {
                    // BTST #n,<ea>: data modes but not immediate
                    if ok!(DATA) && !(mode == 7 && reg == 4) { Op::BitImm } else { Op::Illegal }
                } else if ok!(DATA_ALT) {
                    Op::BitImm
                } else {
                    Op::Illegal
                };
            }
            if sz == 3 || !ok!(DATA_ALT) {
                return Op::Illegal;
            }
            match kind {
                0 => Op::Ori,
                1 => Op::Andi,
                2 => Op::Subi,
                3 => Op::Addi,
                5 => Op::Eori,
                6 => Op::Cmpi,
                _ => Op::Illegal,
            }
        }
        0x1..=0x3 => {
            let size = op >> 12;
            let dmode = (op >> 6) & 7;
            let dreg = (op >> 9) & 7;
            if !ok!(ALL) || (size == 1 && mode == 1) {
                return Op::Illegal;
            }
            if dmode == 1 {
                return if size == 1 { Op::Illegal } else { Op::Movea };
            }
            if ea_ok(dmode, dreg, DATA_ALT) { Op::Move } else { Op::Illegal }
        }
        0x4 => decode4(op, mode, reg, sz),
        0x5 => {
            if sz == 3 {
                if mode == 1 {
                    return Op::Dbcc;
                }
                return if ok!(DATA_ALT) { Op::Scc } else { Op::Illegal };
            }
            if !ok!(ALTERABLE) || (sz == 0 && mode == 1) {
                return Op::Illegal;
            }
            if op & 0x0100 == 0 { Op::Addq } else { Op::Subq }
        }
        0x6 => match (op >> 8) & 0xF {
            0 => Op::Bra,
            1 => Op::Bsr,
            _ => Op::Bcc,
        },
        0x7 => {
            if op & 0x0100 == 0 {
                Op::Moveq
            } else {
                Op::Illegal
            }
        }
        0x8 => {
            let opmode = (op >> 6) & 7;
            match opmode {
                3 => {
                    if ok!(DATA) {
                        Op::Divu
                    } else {
                        Op::Illegal
                    }
                }
                7 => {
                    if ok!(DATA) {
                        Op::Divs
                    } else {
                        Op::Illegal
                    }
                }
                4 if mode <= 1 => Op::Sbcd,
                0..=2 => {
                    if ok!(DATA) {
                        Op::Or
                    } else {
                        Op::Illegal
                    }
                }
                _ => {
                    if ok!(MEM_ALT) {
                        Op::OrToEa
                    } else {
                        Op::Illegal
                    }
                }
            }
        }
        0x9 | 0xD => {
            let add = op >> 12 == 0xD;
            let opmode = (op >> 6) & 7;
            match opmode {
                3 | 7 => {
                    if !ok!(ALL) {
                        Op::Illegal
                    } else if add {
                        Op::Adda
                    } else {
                        Op::Suba
                    }
                }
                0..=2 => {
                    if !ok!(ALL) || (opmode == 0 && mode == 1) {
                        Op::Illegal
                    } else if add {
                        Op::Add
                    } else {
                        Op::Sub
                    }
                }
                _ => {
                    if mode <= 1 {
                        if add { Op::Addx } else { Op::Subx }
                    } else if ok!(MEM_ALT) {
                        if add { Op::AddToEa } else { Op::SubToEa }
                    } else {
                        Op::Illegal
                    }
                }
            }
        }
        0xA => Op::LineA,
        0xB => {
            let opmode = (op >> 6) & 7;
            match opmode {
                3 | 7 => {
                    if ok!(ALL) {
                        Op::Cmpa
                    } else {
                        Op::Illegal
                    }
                }
                0..=2 => {
                    if !ok!(ALL) || (opmode == 0 && mode == 1) {
                        Op::Illegal
                    } else {
                        Op::Cmp
                    }
                }
                _ => {
                    if mode == 1 {
                        Op::Cmpm
                    } else if ok!(DATA_ALT) {
                        Op::Eor
                    } else {
                        Op::Illegal
                    }
                }
            }
        }
        0xC => {
            let opmode = (op >> 6) & 7;
            match opmode {
                3 => {
                    if ok!(DATA) {
                        Op::Mulu
                    } else {
                        Op::Illegal
                    }
                }
                7 => {
                    if ok!(DATA) {
                        Op::Muls
                    } else {
                        Op::Illegal
                    }
                }
                4 if mode <= 1 => Op::Abcd,
                5 if mode <= 1 => Op::Exg,
                6 if mode == 1 => Op::Exg,
                0..=2 => {
                    if ok!(DATA) {
                        Op::And
                    } else {
                        Op::Illegal
                    }
                }
                _ => {
                    if ok!(MEM_ALT) {
                        Op::AndToEa
                    } else {
                        Op::Illegal
                    }
                }
            }
        }
        0xE => {
            if sz == 3 {
                if op & 0x0800 == 0 && ok!(MEM_ALT) { Op::ShiftMem } else { Op::Illegal }
            } else {
                Op::ShiftReg
            }
        }
        _ => Op::LineF,
    }
}

const fn decode4(op: u16, mode: u16, reg: u16, sz: u16) -> Op {
    macro_rules! ok {
        ($c:expr) => {
            ea_ok(mode, reg, $c)
        };
    }
    if op & 0x0100 != 0 {
        return match sz {
            3 if ok!(CONTROL) => Op::Lea,
            2 if ok!(DATA) => Op::Chk,
            _ => Op::Illegal,
        };
    }
    match (op >> 8) & 0xF {
        0x0 => {
            if !ok!(DATA_ALT) {
                Op::Illegal
            } else if sz == 3 {
                Op::MoveFromSr
            } else {
                Op::Negx
            }
        }
        0x2 => {
            if sz != 3 && ok!(DATA_ALT) {
                Op::Clr
            } else {
                Op::Illegal
            }
        }
        0x4 => {
            if sz == 3 {
                if ok!(DATA) { Op::MoveToCcr } else { Op::Illegal }
            } else if ok!(DATA_ALT) {
                Op::Neg
            } else {
                Op::Illegal
            }
        }
        0x6 => {
            if sz == 3 {
                if ok!(DATA) { Op::MoveToSr } else { Op::Illegal }
            } else if ok!(DATA_ALT) {
                Op::Not
            } else {
                Op::Illegal
            }
        }
        0x8 => match sz {
            0 => {
                if ok!(DATA_ALT) {
                    Op::Nbcd
                } else {
                    Op::Illegal
                }
            }
            1 => {
                if mode == 0 {
                    Op::Swap
                } else if ok!(CONTROL) {
                    Op::Pea
                } else {
                    Op::Illegal
                }
            }
            _ => {
                if mode == 0 {
                    Op::Ext
                } else if ok!(CONTROL_ALT) || mode == 4 {
                    Op::MovemToMem
                } else {
                    Op::Illegal
                }
            }
        },
        0xA => {
            if op == 0x4AFC {
                Op::Illegal
            } else if ok!(DATA_ALT) {
                if sz == 3 { Op::Tas } else { Op::Tst }
            } else {
                Op::Illegal
            }
        }
        0xC => {
            if sz >= 2 && (ok!(CONTROL) || mode == 3) {
                Op::MovemToReg
            } else {
                Op::Illegal
            }
        }
        0xE => match op & 0xFF {
            0x40..=0x4F => Op::Trap,
            0x50..=0x57 => Op::Link,
            0x58..=0x5F => Op::Unlk,
            0x60..=0x67 => Op::MoveToUsp,
            0x68..=0x6F => Op::MoveFromUsp,
            0x70 => Op::Reset,
            0x71 => Op::Nop,
            0x72 => Op::Stop,
            0x73 => Op::Rte,
            0x75 => Op::Rts,
            0x76 => Op::Trapv,
            0x77 => Op::Rtr,
            0x80..=0xBF => {
                if ok!(CONTROL) {
                    Op::Jsr
                } else {
                    Op::Illegal
                }
            }
            0xC0..=0xFF => {
                if ok!(CONTROL) {
                    Op::Jmp
                } else {
                    Op::Illegal
                }
            }
            _ => Op::Illegal,
        },
        _ => Op::Illegal,
    }
}

const fn build() -> [Op; 65536] {
    let mut t = [Op::Illegal; 65536];
    let mut i = 0;
    while i < 65536 {
        t[i] = decode(i as u16);
        i += 1;
    }
    t
}

static TABLE: [Op; 65536] = build();

/// The operation of opcode `op`.
#[inline(always)]
pub fn op_of(op: u16) -> Op {
    TABLE[op as usize]
}
