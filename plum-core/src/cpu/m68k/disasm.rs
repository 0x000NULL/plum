//! A 68000 disassembler for traces and test-ROM study, in Motorola syntax. The operand fields
//! are the Programmer's Reference Manual's (section 8 and table 2-4); the instruction class
//! comes from the decode table, so an opcode the 68000 rejects reads `illegal`.

use super::{op_of, Op};

/// `op`'s mnemonic class and its opcode word (no extension words needed).
pub fn disasm(op: u16) -> String {
    format!("{:?} ${op:04x}", op_of(op))
}

const CC: [&str; 16] = ["t", "f", "hi", "ls", "cc", "cs", "ne", "eq", "vc", "vs", "pl", "mi", "ge", "lt", "gt", "le"];

struct Reader<F: Fn(u32) -> u16> {
    read: F,
    pc: u32,
}

impl<F: Fn(u32) -> u16> Reader<F> {
    fn word(&mut self) -> u16 {
        let w = (self.read)(self.pc);
        self.pc = self.pc.wrapping_add(2);
        w
    }

    fn long(&mut self) -> u32 {
        let hi = self.word() as u32;
        (hi << 16) | self.word() as u32
    }

    fn imm(&mut self, size: u8) -> String {
        match size {
            1 => format!("#${:02x}", self.word() & 0xff),
            2 => format!("#${:04x}", self.word()),
            _ => format!("#${:08x}", self.long()),
        }
    }

    /// An effective address (mode, reg); `size` (1, 2, 4) only matters for immediates.
    fn ea(&mut self, mode: u16, reg: u16, size: u8) -> String {
        match mode {
            0 => format!("d{reg}"),
            1 => format!("a{reg}"),
            2 => format!("(a{reg})"),
            3 => format!("(a{reg})+"),
            4 => format!("-(a{reg})"),
            5 => format!("{}(a{reg})", self.word() as i16),
            6 => {
                let ext = self.word();
                format!("{}(a{reg},{})", ext as u8 as i8, index(ext))
            }
            _ => match reg {
                0 => format!("(${:04x}).w", self.word()),
                1 => format!("(${:08x}).l", self.long()),
                2 => {
                    let at = self.pc;
                    let d = self.word() as i16;
                    format!("${:x}(pc)", at.wrapping_add(d as i32 as u32) & 0xff_ffff)
                }
                3 => {
                    let at = self.pc;
                    let ext = self.word();
                    let d = ext as u8 as i8;
                    format!("${:x}(pc,{})", at.wrapping_add(d as i32 as u32) & 0xff_ffff, index(ext))
                }
                4 => self.imm(size),
                _ => "?".into(),
            },
        }
    }

    fn ea_of(&mut self, op: u16, size: u8) -> String {
        self.ea((op >> 3) & 7, op & 7, size)
    }
}

fn index(ext: u16) -> String {
    let r = if ext & 0x8000 != 0 { 'a' } else { 'd' };
    let s = if ext & 0x0800 != 0 { 'l' } else { 'w' };
    format!("{r}{}.{s}", (ext >> 12) & 7)
}

/// The size field in bits 7-6 (0 byte, 1 word, 2 long) as a byte count.
fn size76(op: u16) -> u8 {
    [1, 2, 4, 4][((op >> 6) & 3) as usize]
}

fn sfx(size: u8) -> &'static str {
    match size {
        1 => ".b",
        2 => ".w",
        _ => ".l",
    }
}

fn reglist(mask: u16, reversed: bool) -> String {
    let mut out = Vec::new();
    for i in 0..16 {
        let bit = if reversed { 15 - i } else { i };
        if mask & (1 << bit) != 0 {
            out.push(format!("{}{}", if i < 8 { 'd' } else { 'a' }, i & 7));
        }
    }
    if out.is_empty() { "0".into() } else { out.join("/") }
}

/// Disassembles the instruction at `pc`, reading words with `read`: its text and its length in
/// bytes.
pub fn disasm_at(read: impl Fn(u32) -> u16, pc: u32) -> (String, u32) {
    let mut r = Reader { read, pc };
    let op = r.word();
    let rx = (op >> 9) & 7;
    let ry = op & 7;
    let s = size76(op);
    let text = match op_of(op) {
        Op::Illegal => format!("illegal ${op:04x}"),
        Op::LineA => format!("linea ${op:04x}"),
        Op::LineF => format!("linef ${op:04x}"),
        Op::OriCcr => format!("ori.b {},ccr", r.imm(1)),
        Op::OriSr => format!("ori.w {},sr", r.imm(2)),
        Op::AndiCcr => format!("andi.b {},ccr", r.imm(1)),
        Op::AndiSr => format!("andi.w {},sr", r.imm(2)),
        Op::EoriCcr => format!("eori.b {},ccr", r.imm(1)),
        Op::EoriSr => format!("eori.w {},sr", r.imm(2)),
        Op::Ori | Op::Andi | Op::Subi | Op::Addi | Op::Eori | Op::Cmpi => {
            let name = match op_of(op) {
                Op::Ori => "ori",
                Op::Andi => "andi",
                Op::Subi => "subi",
                Op::Addi => "addi",
                Op::Eori => "eori",
                _ => "cmpi",
            };
            let i = r.imm(s);
            format!("{name}{} {i},{}", sfx(s), r.ea_of(op, s))
        }
        Op::BitImm | Op::BitReg => {
            let name = ["btst", "bchg", "bclr", "bset"][((op >> 6) & 3) as usize];
            let bit = if op_of(op) == Op::BitImm { format!("#{}", r.word() & 0xff) } else { format!("d{rx}") };
            format!("{name} {bit},{}", r.ea_of(op, 1))
        }
        Op::Movep => {
            let d = r.word() as i16;
            let sz = if op & 0x40 != 0 { ".l" } else { ".w" };
            if op & 0x80 != 0 {
                format!("movep{sz} d{rx},{d}(a{ry})")
            } else {
                format!("movep{sz} {d}(a{ry}),d{rx}")
            }
        }
        Op::Move | Op::Movea => {
            let sz = match (op >> 12) & 3 {
                1 => 1,
                3 => 2,
                _ => 4,
            };
            let src = r.ea_of(op, sz);
            let dst = r.ea((op >> 6) & 7, rx, sz);
            let name = if op_of(op) == Op::Movea { "movea" } else { "move" };
            format!("{name}{} {src},{dst}", sfx(sz))
        }
        Op::Negx | Op::Clr | Op::Neg | Op::Not | Op::Tst => {
            let name = match op_of(op) {
                Op::Negx => "negx",
                Op::Clr => "clr",
                Op::Neg => "neg",
                Op::Not => "not",
                _ => "tst",
            };
            format!("{name}{} {}", sfx(s), r.ea_of(op, s))
        }
        Op::MoveFromSr => format!("move.w sr,{}", r.ea_of(op, 2)),
        Op::MoveToCcr => format!("move.w {},ccr", r.ea_of(op, 2)),
        Op::MoveToSr => format!("move.w {},sr", r.ea_of(op, 2)),
        Op::Chk => format!("chk.w {},d{rx}", r.ea_of(op, 2)),
        Op::Lea => format!("lea {},a{rx}", r.ea_of(op, 4)),
        Op::Nbcd => format!("nbcd {}", r.ea_of(op, 1)),
        Op::Pea => format!("pea {}", r.ea_of(op, 4)),
        Op::Tas => format!("tas {}", r.ea_of(op, 1)),
        Op::Jsr => format!("jsr {}", r.ea_of(op, 4)),
        Op::Jmp => format!("jmp {}", r.ea_of(op, 4)),
        Op::Swap => format!("swap d{ry}"),
        Op::Ext => format!("ext{} d{ry}", if op & 0x40 != 0 { ".l" } else { ".w" }),
        Op::MovemToMem | Op::MovemToReg => {
            let mask = r.word();
            let sz = if op & 0x40 != 0 { ".l" } else { ".w" };
            let ea = r.ea_of(op, 2);
            if op_of(op) == Op::MovemToMem {
                format!("movem{sz} {},{ea}", reglist(mask, (op >> 3) & 7 == 4))
            } else {
                format!("movem{sz} {ea},{}", reglist(mask, false))
            }
        }
        Op::Trap => format!("trap #{}", op & 15),
        Op::Link => format!("link a{ry},#{}", r.word() as i16),
        Op::Unlk => format!("unlk a{ry}"),
        Op::MoveToUsp => format!("move.l a{ry},usp"),
        Op::MoveFromUsp => format!("move.l usp,a{ry}"),
        Op::Reset => "reset".into(),
        Op::Nop => "nop".into(),
        Op::Stop => format!("stop #${:04x}", r.word()),
        Op::Rte => "rte".into(),
        Op::Rts => "rts".into(),
        Op::Trapv => "trapv".into(),
        Op::Rtr => "rtr".into(),
        Op::Addq | Op::Subq => {
            let q = if rx == 0 { 8 } else { rx };
            let name = if op_of(op) == Op::Addq { "addq" } else { "subq" };
            format!("{name}{} #{q},{}", sfx(s), r.ea_of(op, s))
        }
        Op::Scc => format!("s{} {}", CC[((op >> 8) & 15) as usize], r.ea_of(op, 1)),
        Op::Dbcc => {
            let at = r.pc;
            let d = r.word() as i16;
            let cc = if (op >> 8) & 15 == 1 { "ra" } else { CC[((op >> 8) & 15) as usize] };
            format!("db{cc} d{ry},${:x}", at.wrapping_add(d as i32 as u32) & 0xff_ffff)
        }
        Op::Bra | Op::Bsr | Op::Bcc => {
            let at = r.pc;
            let d = match op as u8 {
                0 => r.word() as i16 as i32,
                b => b as i8 as i32,
            };
            let name = match op_of(op) {
                Op::Bra => "bra".to_string(),
                Op::Bsr => "bsr".to_string(),
                _ => format!("b{}", CC[((op >> 8) & 15) as usize]),
            };
            let sz = if op as u8 == 0 { ".w" } else { ".s" };
            format!("{name}{sz} ${:x}", at.wrapping_add(d as u32) & 0xff_ffff)
        }
        Op::Moveq => format!("moveq #{},d{rx}", op as u8 as i8),
        Op::Or | Op::Sub | Op::Cmp | Op::And | Op::Add => {
            let name = match op_of(op) {
                Op::Or => "or",
                Op::Sub => "sub",
                Op::Cmp => "cmp",
                Op::And => "and",
                _ => "add",
            };
            format!("{name}{} {},d{rx}", sfx(s), r.ea_of(op, s))
        }
        Op::OrToEa | Op::SubToEa | Op::Eor | Op::AndToEa | Op::AddToEa => {
            let name = match op_of(op) {
                Op::OrToEa => "or",
                Op::SubToEa => "sub",
                Op::Eor => "eor",
                Op::AndToEa => "and",
                _ => "add",
            };
            format!("{name}{} d{rx},{}", sfx(s), r.ea_of(op, s))
        }
        Op::Suba | Op::Cmpa | Op::Adda => {
            let sz = if op & 0x100 != 0 { 4 } else { 2 };
            let name = match op_of(op) {
                Op::Suba => "suba",
                Op::Cmpa => "cmpa",
                _ => "adda",
            };
            format!("{name}{} {},a{rx}", sfx(sz), r.ea_of(op, sz))
        }
        Op::Divu | Op::Divs | Op::Mulu | Op::Muls => {
            let name = match op_of(op) {
                Op::Divu => "divu",
                Op::Divs => "divs",
                Op::Mulu => "mulu",
                _ => "muls",
            };
            format!("{name}.w {},d{rx}", r.ea_of(op, 2))
        }
        Op::Sbcd | Op::Abcd | Op::Subx | Op::Addx => {
            let (name, sz) = match op_of(op) {
                Op::Sbcd => ("sbcd", ""),
                Op::Abcd => ("abcd", ""),
                Op::Subx => ("subx", sfx(s)),
                _ => ("addx", sfx(s)),
            };
            if op & 8 != 0 {
                format!("{name}{sz} -(a{ry}),-(a{rx})")
            } else {
                format!("{name}{sz} d{ry},d{rx}")
            }
        }
        Op::Cmpm => format!("cmpm{} (a{ry})+,(a{rx})+", sfx(s)),
        Op::Exg => match (op >> 3) & 0x1f {
            0x08 => format!("exg d{rx},d{ry}"),
            0x09 => format!("exg a{rx},a{ry}"),
            _ => format!("exg d{rx},a{ry}"),
        },
        Op::ShiftReg => {
            let kind = ["as", "ls", "rox", "ro"][((op >> 3) & 3) as usize];
            let dir = if op & 0x100 != 0 { "l" } else { "r" };
            let count = if op & 0x20 != 0 { format!("d{rx}") } else { format!("#{}", if rx == 0 { 8 } else { rx }) };
            format!("{kind}{dir}{} {count},d{ry}", sfx(s))
        }
        Op::ShiftMem => {
            let kind = ["as", "ls", "rox", "ro"][((op >> 9) & 3) as usize];
            let dir = if op & 0x100 != 0 { "l" } else { "r" };
            format!("{kind}{dir}.w {}", r.ea_of(op, 2))
        }
    };
    (text, r.pc.wrapping_sub(pc))
}

#[cfg(test)]
mod tests {
    use super::disasm_at;

    fn dis(words: &[u16]) -> String {
        let w = words.to_vec();
        disasm_at(move |a| w.get((a / 2) as usize).copied().unwrap_or(0), 0).0
    }

    #[test]
    fn formats() {
        assert_eq!(dis(&[0x3e3c, 0x0024]), "move.w #$0024,d7");
        assert_eq!(dis(&[0x30fc, 0x0002]), "move.w #$0002,(a0)+");
        assert_eq!(dis(&[0x43f9, 0x0000, 0x11ba]), "lea ($000011ba).l,a1");
        assert_eq!(dis(&[0x51cf, 0xfffc]), "dbra d7,$fffffe");
        assert_eq!(dis(&[0x4e75]), "rts");
        assert_eq!(dis(&[0x48e7, 0xc0c0]), "movem.l d0/d1/a0/a1,-(a7)");
        assert_eq!(dis(&[0x6700, 0x0010]), "beq.w $12");
        assert_eq!(dis(&[0x7eff]), "moveq #-1,d7");
        assert_eq!(dis(&[0xe548]), "lsl.w #2,d0");
    }
}
