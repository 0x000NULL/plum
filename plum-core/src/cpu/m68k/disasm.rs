//! A minimal 68000 disassembler for traces: the operation's name and the opcode.

use super::op_of;

/// `op`'s mnemonic class and its opcode word.
pub fn disasm(op: u16) -> String {
    format!("{:?} ${op:04x}", op_of(op))
}
