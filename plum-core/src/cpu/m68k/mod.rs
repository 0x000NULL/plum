//! A Motorola 68000, written from the M68000 Programmer's Reference Manual and User's Manual and
//! checked against the 68000 SingleStepTests (bus transactions and clock counts, address errors
//! included).
//!
//! Self-contained: this module uses nothing from the rest of the crate, so another core can copy
//! the directory whole. The CPU talks to its system through [`Bus`]; every bus cycle costs 4
//! clocks, which the bus counts (adding any wait states of its own), and internal cycles arrive
//! through [`Bus::idle`]. The system owns the clock.
//!
//! The prefetch queue is the 68000's: `ir` holds the instruction executing, `irc` the word after
//! it, and `pc` the address the next prefetch reads (the instruction's address + 4).

mod decode;
pub mod disasm;
mod exec;

pub use decode::{Op, op_of};

/// What the 68000 sees of its system. Addresses are 24-bit (A23-A1, A0 is implied by the access);
/// word accesses are always even. Each access is one bus cycle of 4 clocks plus the bus's own
/// wait states, which the implementation adds to its clock.
pub trait Bus {
    fn read_word(&mut self, addr: u32) -> u16;
    fn read_byte(&mut self, addr: u32) -> u8;
    fn write_word(&mut self, addr: u32, value: u16);
    fn write_byte(&mut self, addr: u32, value: u8);
    /// `clocks` internal clocks with no bus cycle.
    fn idle(&mut self, clocks: u32);
    /// The interrupt acknowledge cycle for `level` (1-7): `None` for an auto-vector (VPA), or
    /// the vector number the device puts on the bus. Counts its own bus cycle.
    fn interrupt_ack(&mut self, level: u8) -> Option<u8> {
        let _ = level;
        self.idle(4);
        None
    }
    /// The RESET instruction asserted the reset line (124 clocks, counted by the CPU).
    fn reset_devices(&mut self) {}
    /// Whether TAS's write cycle reaches memory. False on systems whose bus arbiter drops the
    /// read-modify-write cycle's write (the Genesis).
    fn tas_writes(&self) -> bool {
        true
    }
}

/// Status register bits.
pub mod sr {
    pub const C: u16 = 1;
    pub const V: u16 = 2;
    pub const Z: u16 = 4;
    pub const N: u16 = 8;
    pub const X: u16 = 16;
    pub const S: u16 = 0x2000;
    pub const T: u16 = 0x8000;
    /// The bits that exist on the 68000.
    pub const MASK: u16 = 0xA71F;
}

/// Exception vectors (vector numbers; the table entry is at 4 * n).
pub mod vector {
    pub const RESET_SSP: u32 = 0;
    pub const BUS_ERROR: u32 = 2;
    pub const ADDRESS_ERROR: u32 = 3;
    pub const ILLEGAL: u32 = 4;
    pub const ZERO_DIVIDE: u32 = 5;
    pub const CHK: u32 = 6;
    pub const TRAPV: u32 = 7;
    pub const PRIVILEGE: u32 = 8;
    pub const TRACE: u32 = 9;
    pub const LINE_A: u32 = 10;
    pub const LINE_F: u32 = 11;
    pub const UNINITIALIZED: u32 = 15;
    pub const SPURIOUS: u32 = 24;
    pub const AUTOVECTOR: u32 = 24;
    pub const TRAP: u32 = 32;
}

/// An address error caught part way through an instruction: what the group 0 frame records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Fault {
    /// The full 32-bit address that was odd.
    pub addr: u32,
    pub read: bool,
    /// An instruction (program space) access rather than data.
    pub program: bool,
}

/// Unwinds an instruction that hit an address error (the details are in `M68k::fault`).
#[derive(Debug)]
pub struct AddressError;

pub type R<T> = Result<T, AddressError>;

/// Operand sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Byte,
    Word,
    Long,
}

impl Size {
    #[inline]
    pub fn bytes(self) -> u32 {
        match self {
            Size::Byte => 1,
            Size::Word => 2,
            Size::Long => 4,
        }
    }
    #[inline]
    pub fn mask(self) -> u32 {
        match self {
            Size::Byte => 0xFF,
            Size::Word => 0xFFFF,
            Size::Long => 0xFFFF_FFFF,
        }
    }
    #[inline]
    pub fn msb(self) -> u32 {
        match self {
            Size::Byte => 0x80,
            Size::Word => 0x8000,
            Size::Long => 0x8000_0000,
        }
    }
    /// The usual size field (bits 7-6: 00 byte, 01 word, 10 long).
    #[inline]
    pub fn from_bits(b: u16) -> Option<Size> {
        match b & 3 {
            0 => Some(Size::Byte),
            1 => Some(Size::Word),
            2 => Some(Size::Long),
            _ => None,
        }
    }
}

/// The 68000.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct M68k {
    pub d: [u32; 8],
    /// A0-A7; A7 is the active stack pointer (SSP in supervisor mode, USP in user mode).
    pub a: [u32; 8],
    /// The inactive stack pointer.
    pub other_sp: u32,
    pub sr: u16,
    /// The next prefetch address.
    pub pc: u32,
    /// The instruction executing (or about to).
    pub ir: u16,
    /// The prefetched word after it.
    pub irc: u16,
    /// The interrupt priority input (0-7).
    pub ipl: u8,
    /// Level 7 is edge-triggered: the level the last NMI was taken at.
    nmi_latch: bool,
    /// STOP: waiting for an interrupt.
    pub stopped: bool,
    /// A double fault halted the CPU (only RESET leaves it).
    pub halted: bool,
    /// Trace is pending for the instruction just executed (taken at the next step).
    pub pending_trace: bool,
    /// The last address error (valid while one is being processed).
    pub fault: Fault,
    /// The group 0 frame stacks `pc + fault_adj` as PC (pc as it stands at the fault): what
    /// the 68000's microcode has in its PC register at that point. Set by each access path.
    pub(crate) fault_adj: i32,
    /// Instructions executed (for tests and traces).
    pub instructions: u64,
}

impl Default for M68k {
    fn default() -> Self {
        Self::new()
    }
}

impl M68k {
    pub fn new() -> M68k {
        M68k {
            d: [0; 8],
            a: [0; 8],
            other_sp: 0,
            sr: sr::S | 0x0700,
            pc: 0,
            ir: 0,
            irc: 0,
            ipl: 0,
            nmi_latch: false,
            stopped: false,
            halted: false,
            pending_trace: false,
            fault: Fault::default(),
            fault_adj: -2,
            instructions: 0,
        }
    }

    /// The supervisor stack pointer, whichever mode the CPU is in.
    pub fn ssp(&self) -> u32 {
        if self.sr & sr::S != 0 { self.a[7] } else { self.other_sp }
    }

    /// The user stack pointer, whichever mode the CPU is in.
    pub fn usp(&self) -> u32 {
        if self.sr & sr::S != 0 { self.other_sp } else { self.a[7] }
    }

    /// Sets both stack pointers (for tests and loaders).
    pub fn set_stack_pointers(&mut self, ssp: u32, usp: u32) {
        if self.sr & sr::S != 0 {
            self.a[7] = ssp;
            self.other_sp = usp;
        } else {
            self.a[7] = usp;
            self.other_sp = ssp;
        }
    }

    /// The address of the instruction in `ir` (when it was reached sequentially).
    pub fn instruction_pc(&self) -> u32 {
        self.pc.wrapping_sub(4)
    }

    /// Writes SR, swapping stack pointers when S changes. Bits that don't exist read as 0.
    pub fn set_sr(&mut self, v: u16) {
        let v = v & sr::MASK;
        if (v ^ self.sr) & sr::S != 0 {
            std::mem::swap(&mut self.a[7], &mut self.other_sp);
        }
        self.sr = v;
    }

    #[inline]
    fn supervisor(&self) -> bool {
        self.sr & sr::S != 0
    }

    /// The RESET exception: the CPU reads SSP and PC from vectors 0 and 1 and fills the
    /// prefetch queue (the reset line itself is the caller's).
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        self.halted = false;
        self.stopped = false;
        self.pending_trace = false;
        self.nmi_latch = false;
        self.set_sr(sr::S | 0x0700);
        bus.idle(16);
        let ssp = (bus.read_word(0) as u32) << 16 | bus.read_word(2) as u32;
        let pc = (bus.read_word(4) as u32) << 16 | bus.read_word(6) as u32;
        self.a[7] = ssp;
        bus.idle(2);
        if self.jump(bus, pc).is_err() {
            self.halted = true;
        }
    }

    /// Executes one instruction, or takes one pending exception (trace, then interrupt), or
    /// idles 4 clocks while stopped or halted.
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.halted {
            bus.idle(4);
            return;
        }
        if self.pending_trace {
            self.pending_trace = false;
            self.stopped = false;
            if self.group12(bus, vector::TRACE, bus_idle_trace()).is_err() {
                self.double_fault(bus);
            }
            return;
        }
        let level = self.ipl & 7;
        let mask = ((self.sr >> 8) & 7) as u8;
        if level == 7 {
            if !self.nmi_latch {
                self.nmi_latch = true;
                self.interrupt(bus, 7);
                return;
            }
        } else {
            self.nmi_latch = false;
            if level > mask {
                self.interrupt(bus, level);
                return;
            }
        }
        if self.stopped {
            bus.idle(4);
            return;
        }
        let trace = self.sr & sr::T != 0;
        self.fault_adj = -2;
        self.instructions += 1;
        match self.execute(bus) {
            Ok(()) => {
                if trace {
                    self.pending_trace = true;
                }
            }
            Err(AddressError) => self.address_error(bus),
        }
    }

    /// Runs `step` until the bus's clock (as `clock()` reads it) reaches `until`.
    pub fn run_until<B: Bus>(&mut self, bus: &mut B, clock: impl Fn(&B) -> u64, until: u64) {
        while clock(bus) < until {
            self.step(bus);
        }
    }

    // ---- bus access with address-error checks ----

    #[inline]
    pub(crate) fn fail(&mut self, addr: u32, read: bool, program: bool) -> AddressError {
        self.fault = Fault { addr, read, program };
        AddressError
    }

    #[inline]
    pub(crate) fn rd16<B: Bus>(&mut self, bus: &mut B, addr: u32) -> R<u16> {
        if addr & 1 != 0 {
            return Err(self.fail(addr, true, false));
        }
        Ok(bus.read_word(addr & 0xFF_FFFE))
    }

    #[inline]
    pub(crate) fn rd8<B: Bus>(&mut self, bus: &mut B, addr: u32) -> u8 {
        bus.read_byte(addr & 0xFF_FFFF)
    }

    #[inline]
    pub(crate) fn wr16<B: Bus>(&mut self, bus: &mut B, addr: u32, v: u16) -> R<()> {
        if addr & 1 != 0 {
            return Err(self.fail(addr, false, false));
        }
        bus.write_word(addr & 0xFF_FFFE, v);
        Ok(())
    }

    #[inline]
    pub(crate) fn wr8<B: Bus>(&mut self, bus: &mut B, addr: u32, v: u8) {
        bus.write_byte(addr & 0xFF_FFFF, v);
    }

    /// Reads a long, high word first.
    #[inline]
    pub(crate) fn rd32<B: Bus>(&mut self, bus: &mut B, addr: u32) -> R<u32> {
        let hi = self.rd16(bus, addr)?;
        let lo = self.rd16(bus, addr.wrapping_add(2))?;
        Ok((hi as u32) << 16 | lo as u32)
    }

    /// Writes a long, high word first.
    #[inline]
    pub(crate) fn wr32<B: Bus>(&mut self, bus: &mut B, addr: u32, v: u32) -> R<()> {
        self.wr16(bus, addr, (v >> 16) as u16)?;
        self.wr16(bus, addr.wrapping_add(2), v as u16)
    }

    /// Writes a long, low word first (the order of -(An) destinations).
    #[inline]
    pub(crate) fn wr32_lo_first<B: Bus>(&mut self, bus: &mut B, addr: u32, v: u32) -> R<()> {
        if addr & 1 != 0 {
            return Err(self.fail(addr, false, false));
        }
        self.wr16(bus, addr.wrapping_add(2), v as u16)?;
        self.wr16(bus, addr, (v >> 16) as u16)
    }

    pub(crate) fn read_sized<B: Bus>(&mut self, bus: &mut B, addr: u32, size: Size) -> R<u32> {
        Ok(match size {
            Size::Byte => self.rd8(bus, addr) as u32,
            Size::Word => self.rd16(bus, addr)? as u32,
            Size::Long => self.rd32(bus, addr)?,
        })
    }

    pub(crate) fn write_sized<B: Bus>(&mut self, bus: &mut B, addr: u32, size: Size, v: u32) -> R<()> {
        match size {
            Size::Byte => {
                self.wr8(bus, addr, v as u8);
                Ok(())
            }
            Size::Word => self.wr16(bus, addr, v as u16),
            Size::Long => self.wr32(bus, addr, v),
        }
    }

    // ---- the prefetch queue ----

    /// Reads the word at `pc` into `irc` (a program fetch), advancing `pc`.
    #[inline]
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B) -> R<u16> {
        if self.pc & 1 != 0 {
            let pc = self.pc;
            return Err(self.fail(pc, true, true));
        }
        let w = bus.read_word(self.pc & 0xFF_FFFE);
        self.pc = self.pc.wrapping_add(2);
        Ok(w)
    }

    /// Takes the extension word in `irc` and refills it.
    #[inline]
    pub(crate) fn ext<B: Bus>(&mut self, bus: &mut B) -> R<u16> {
        let w = self.irc;
        self.irc = self.fetch(bus)?;
        Ok(w)
    }

    /// Takes a long of extension words (high word first).
    #[inline]
    pub(crate) fn ext32<B: Bus>(&mut self, bus: &mut B) -> R<u32> {
        let hi = self.ext(bus)?;
        let lo = self.ext(bus)?;
        Ok((hi as u32) << 16 | lo as u32)
    }

    /// The prefetch that ends most instructions: the next opcode moves into `ir` and the word
    /// after it is read.
    #[inline]
    pub(crate) fn prefetch<B: Bus>(&mut self, bus: &mut B) -> R<()> {
        self.ir = self.irc;
        self.irc = self.fetch(bus)?;
        Ok(())
    }

    /// Continues at `target`: two program reads fill the queue. An odd target faults on the
    /// first read, stacking the address of the word after the jump's opcode.
    pub(crate) fn jump<B: Bus>(&mut self, bus: &mut B, target: u32) -> R<()> {
        self.jump_with(bus, target, |_, _| Ok(()))
    }

    /// A jump with `between` run after the first read (JSR and BSR push the return address
    /// there).
    pub(crate) fn jump_with<B: Bus>(&mut self, bus: &mut B, target: u32, between: impl FnOnce(&mut M68k, &mut B) -> R<()>) -> R<()> {
        let back = self.pc.wrapping_sub(2).wrapping_sub(target) as i32;
        self.jump_stacking(bus, target, back, between)
    }

    /// A jump whose fault stacks `pc + adj` (pc being the target).
    pub(crate) fn jump_stacking<B: Bus>(
        &mut self,
        bus: &mut B,
        target: u32,
        adj: i32,
        between: impl FnOnce(&mut M68k, &mut B) -> R<()>,
    ) -> R<()> {
        self.fault_adj = adj;
        self.pc = target;
        self.irc = self.fetch(bus)?;
        between(self, bus)?;
        self.ir = self.irc;
        self.irc = self.fetch(bus)?;
        Ok(())
    }

    /// The jump of exception processing: 2 internal clocks between the two reads.
    pub(crate) fn jump_slow<B: Bus>(&mut self, bus: &mut B, target: u32) -> R<()> {
        self.fault_adj = -2;
        self.pc = target;
        self.irc = self.fetch(bus)?;
        self.ir = self.irc;
        bus.idle(2);
        self.irc = self.fetch(bus)?;
        Ok(())
    }

    // ---- exceptions ----

    /// Enters supervisor mode for an exception: returns the SR to stack.
    fn enter_supervisor(&mut self) -> u16 {
        let old = self.sr;
        self.set_sr((old | sr::S) & !sr::T);
        old
    }

    /// Reads exception vector `n` and continues at its handler.
    fn vector_jump<B: Bus>(&mut self, bus: &mut B, n: u32) -> R<()> {
        let target = self.rd32(bus, n * 4)?;
        self.jump_slow(bus, target)
    }

    /// A group 1/2 exception frame (SR, PC) for vector `n`, stacking `pc`, after `idle` internal
    /// clocks. The PC low word is written first, then SR, then the PC high word.
    pub(crate) fn group12_pc<B: Bus>(&mut self, bus: &mut B, n: u32, pc: u32, idle: u32) -> R<()> {
        let old = self.enter_supervisor();
        self.stopped = false;
        bus.idle(idle);
        let sp = self.a[7].wrapping_sub(6);
        self.a[7] = sp;
        self.wr16(bus, sp.wrapping_add(4), pc as u16)?;
        self.wr16(bus, sp, old)?;
        self.wr16(bus, sp.wrapping_add(2), (pc >> 16) as u16)?;
        self.vector_jump(bus, n)
    }

    /// A group 1/2 exception stacking the next instruction's address (`pc` - 2 here: traps,
    /// CHK, divide by zero, TRAPV, trace).
    fn group12<B: Bus>(&mut self, bus: &mut B, n: u32, idle: u32) -> R<()> {
        let pc = self.pc.wrapping_sub(4);
        self.group12_pc(bus, n, pc, idle)
    }

    /// An instruction-raised exception (illegal, privilege, line A/F: the faulting
    /// instruction's address).
    pub(crate) fn exception_here<B: Bus>(&mut self, bus: &mut B, n: u32) -> R<()> {
        let pc = self.pc.wrapping_sub(4);
        self.group12_pc(bus, n, pc, 4)
    }

    /// A trap-class exception stacking the address after the instruction (TRAP #n, TRAPV, CHK,
    /// divide by zero), after `idle` clocks.
    pub(crate) fn exception_next<B: Bus>(&mut self, bus: &mut B, n: u32, idle: u32) -> R<()> {
        let pc = self.pc.wrapping_sub(2);
        self.group12_pc(bus, n, pc, idle)
    }

    fn interrupt<B: Bus>(&mut self, bus: &mut B, level: u8) {
        self.stopped = false;
        let old = self.enter_supervisor();
        self.sr = (self.sr & !0x0700) | (level as u16) << 8;
        bus.idle(6);
        let pc = self.pc.wrapping_sub(4);
        let sp = self.a[7].wrapping_sub(6);
        self.a[7] = sp;
        let r = (|| -> R<()> {
            self.wr16(bus, sp.wrapping_add(4), pc as u16)?;
            let n = match bus.interrupt_ack(level) {
                Some(v) => v as u32,
                None => vector::AUTOVECTOR + level as u32,
            };
            bus.idle(4);
            self.wr16(bus, sp, old)?;
            self.wr16(bus, sp.wrapping_add(2), (pc >> 16) as u16)?;
            self.vector_jump(bus, n)
        })();
        if r.is_err() {
            self.double_fault(bus);
        }
    }

    /// An address error: the 7-word group 0 frame (PC low, SR, PC high, IR, access address low,
    /// status word, access address high, in that write order), then vector 3.
    fn address_error<B: Bus>(&mut self, bus: &mut B) {
        let f = self.fault;
        let pc = self.pc.wrapping_add(self.fault_adj as u32);
        let ir = self.ir;
        let old = self.enter_supervisor();
        self.stopped = false;
        self.pending_trace = false;
        // the faulted cycle runs without AS, then 8 internal clocks
        bus.idle(4 + 8);
        // the status word: IR's upper bits, R/W, I/N (0 in the reference data for every access)
        // and the function code
        let status = (ir & 0xFFE0) | (f.read as u16) << 4 | fc(old, f.program);
        let sp = self.a[7].wrapping_sub(14);
        self.a[7] = sp;
        let r = (|| -> R<()> {
            self.wr16(bus, sp.wrapping_add(12), pc as u16)?;
            self.wr16(bus, sp.wrapping_add(8), old)?;
            self.wr16(bus, sp.wrapping_add(10), (pc >> 16) as u16)?;
            self.wr16(bus, sp.wrapping_add(6), ir)?;
            self.wr16(bus, sp.wrapping_add(4), f.addr as u16)?;
            self.wr16(bus, sp, status)?;
            self.wr16(bus, sp.wrapping_add(2), (f.addr >> 16) as u16)?;
            self.vector_jump(bus, vector::ADDRESS_ERROR)
        })();
        if r.is_err() {
            self.double_fault(bus);
        }
    }

    fn double_fault<B: Bus>(&mut self, bus: &mut B) {
        let _ = bus;
        self.halted = true;
    }
}

/// The function code of an access made with status register `sr`.
fn fc(sr: u16, program: bool) -> u16 {
    let s = if sr & sr::S != 0 { 4 } else { 0 };
    s | if program { 2 } else { 1 }
}

/// Internal clocks before a trace exception's frame.
const fn bus_idle_trace() -> u32 {
    4
}
