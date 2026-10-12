//! Smoke tests on a flat 64K bus. The full gate is SingleStepTests (plum-test/tests/z80_singlestep.rs)
//! and zexdoc/zexall (plum-test/tests/z80_zex.rs).

use super::{CF, Z80, Z80Bus, ZF};

struct Flat {
    mem: [u8; 0x10000],
    t: u64,
    out: Vec<(u16, u8)>,
}

impl Flat {
    fn with(prog: &[u8]) -> Self {
        let mut mem = [0u8; 0x10000];
        mem[..prog.len()].copy_from_slice(prog);
        Flat { mem, t: 0, out: Vec::new() }
    }
}

impl Z80Bus for Flat {
    fn read(&mut self, a: u16) -> u8 {
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.mem[a as usize] = v;
    }
    fn port_in(&mut self, p: u16) -> u8 {
        p as u8
    }
    fn port_out(&mut self, p: u16, v: u8) {
        self.out.push((p, v));
    }
    fn tick(&mut self, t: u32) {
        self.t += t as u64;
    }
}

#[test]
fn a_counting_loop() {
    // LD B,5; LD A,0; loop: ADD A,3; DJNZ loop; OUT (7),A; HALT
    let mut bus = Flat::with(&[0x06, 5, 0x3E, 0, 0xC6, 3, 0x10, 0xFC, 0xD3, 7, 0x76]);
    let mut cpu = Z80::new();
    let mut t = 0;
    while !cpu.halted {
        t += cpu.step(&mut bus);
    }
    assert_eq!(cpu.a, 15);
    assert_eq!(bus.out, vec![(0x0F07, 15)]);
    // 7 + 7 + 5 * 7 + 4 * 13 + 8 + 11 + 4
    assert_eq!(t, 7 + 7 + 35 + 52 + 8 + 11 + 4);
    assert_eq!(bus.t, t as u64);
}

#[test]
fn im1_interrupt_after_ei_delay_and_halt() {
    // 0000: IM 1; EI; HALT ... 0038: LD A,42h; RETI is not needed: stop at the handler.
    let mut prog = vec![0xED, 0x56, 0xFB, 0x76];
    prog.resize(0x38, 0);
    prog.extend_from_slice(&[0x3E, 0x42, 0x76]);
    let mut bus = Flat::with(&prog);
    let mut cpu = Z80::new();
    cpu.sp = 0xF000;
    cpu.step(&mut bus); // IM 1
    cpu.int_line = true;
    cpu.step(&mut bus); // EI: the interrupt waits one instruction
    assert_eq!(cpu.pc, 3);
    cpu.step(&mut bus); // HALT
    assert!(cpu.halted);
    assert_eq!(cpu.step(&mut bus), 13); // the interrupt
    assert_eq!(cpu.pc, 0x38);
    assert_eq!(bus.mem[0xEFFE], 4); // pushed PC is past the HALT
    cpu.int_line = false;
    cpu.step(&mut bus);
    assert_eq!(cpu.a, 0x42);
}

#[test]
fn nmi_keeps_iff2() {
    let mut bus = Flat::with(&[0xFB, 0x00, 0x00]);
    let mut cpu = Z80::new();
    cpu.sp = 0xF000;
    cpu.step(&mut bus);
    cpu.nmi();
    assert_eq!(cpu.step(&mut bus), 11);
    assert_eq!(cpu.pc, 0x66);
    assert!(!cpu.iff1 && cpu.iff2);
}

#[test]
fn scf_takes_bits_from_q() {
    // XOR A (flags set: Z, P), SCF: bits 5/3 = ((Q ^ F) | A) = 0.
    let mut bus = Flat::with(&[0xAF, 0x37]);
    let mut cpu = Z80::new();
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.f & (ZF | CF | 0x28), ZF | CF);
}
