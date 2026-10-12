//! A CP/M shim just big enough for zexdoc and zexall: the .COM loads at 0100h, `JP 0` (warm boot)
//! ends the run, and BDOS calls (`CALL 5`) handle function 2 (print E) and 9 (print the string at
//! DE up to `$`). Everything else is flat 64K RAM and I/O that reads FFh.

use plum_core::cpu::z80::{Z80, Z80Bus};

/// Where BDOS "lives": `CALL 5` jumps here, and a RET waits so the shim can answer.
const BDOS: u16 = 0xFE00;

struct Ram {
    mem: Box<[u8; 0x10000]>,
}

impl Z80Bus for Ram {
    #[inline(always)]
    fn read(&mut self, a: u16) -> u8 {
        self.mem[a as usize]
    }
    #[inline(always)]
    fn write(&mut self, a: u16, v: u8) {
        self.mem[a as usize] = v;
    }
    fn port_in(&mut self, _: u16) -> u8 {
        0xFF
    }
    fn port_out(&mut self, _: u16, _: u8) {}
    #[inline(always)]
    fn tick(&mut self, _: u32) {}
}

/// What a CP/M program printed, and how long it ran.
pub struct CpmRun {
    pub output: String,
    pub instructions: u64,
}

/// Runs `com` to its warm boot, at most `max_instructions`. `echo` prints the output as it comes.
pub fn run_com(com: &[u8], max_instructions: u64, echo: bool) -> anyhow::Result<CpmRun> {
    anyhow::ensure!(com.len() <= 0xFE00 - 0x100, "the .COM is too big ({} bytes)", com.len());
    let mut bus = Ram { mem: Box::new([0; 0x10000]) };
    bus.mem[0x100..0x100 + com.len()].copy_from_slice(com);
    // 0000: warm boot (the shim stops when PC reaches it). 0005: JP BDOS; (0006) is also the top
    // of the TPA, which zex loads into SP.
    bus.mem[0x0005] = 0xC3;
    bus.mem[0x0006..0x0008].copy_from_slice(&BDOS.to_le_bytes());
    bus.mem[BDOS as usize] = 0xC9;
    let mut cpu = Z80::new();
    cpu.pc = 0x100;
    cpu.sp = BDOS;
    let mut out = String::new();
    let mut n = 0u64;
    while n < max_instructions {
        match cpu.pc {
            0 => return Ok(CpmRun { output: out, instructions: n }),
            BDOS => {
                let mut s = String::new();
                match cpu.c {
                    2 => s.push(cpu.e as char),
                    9 => {
                        let mut a = cpu.de();
                        while bus.mem[a as usize] != b'$' {
                            s.push(bus.mem[a as usize] as char);
                            a = a.wrapping_add(1);
                        }
                    }
                    _ => {}
                }
                if echo {
                    print!("{s}");
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                }
                out.push_str(&s);
            }
            _ => {}
        }
        cpu.step(&mut bus);
        n += 1;
    }
    anyhow::bail!("no warm boot after {max_instructions} instructions; output so far:\n{out}")
}
