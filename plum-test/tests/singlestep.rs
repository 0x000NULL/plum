//! The 68000 SingleStepTests (github.com/SingleStepTests/m68000 at scripts/sst-pin.txt, MIT):
//! for every case, the registers, SR, PC, prefetch queue, memory and clock count after one
//! instruction must match, and so must the bus transactions (reads and writes with their
//! addresses and data, in order, and the internal clocks between them). The first 1000 cases of
//! each of the 127 files run by default, `PLUM_SST_FULL=1` runs all 2500; `PLUM_SST_ONLY=NAME` (file stem, e.g. `ADD.w`) runs one file,
//! `PLUM_SST_SHOW=N` prints the first N failures in detail with their bus transactions,
//! `PLUM_SST_AE=0` / `=1` runs only the cases without / with an address error (diagnostics).
//!
//! Exclusions: none (docs/COMPAT.md "68000 SingleStepTests").

use plum_core::cpu::m68k::{Bus, M68k};

/// Files (stems) whose cases are not checked, with the reason in docs/COMPAT.md.
const EXCLUDED: &[&str] = &[];

const REGS: usize = 19; // d0-d7, a0-a6, usp, ssp, sr, pc

struct State {
    regs: [u32; REGS],
    prefetch: [u32; 2],
    ram: Vec<(u32, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tx {
    Idle(u32),
    Read(u32, u16),
    Write(u32, u16),
}

struct Case {
    name: String,
    initial: State,
    fin: State,
    cycles: u32,
    txs: Vec<Tx>,
    /// The instruction raises an address error.
    address_error: bool,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.b[self.p..self.p + 4].try_into().unwrap());
        self.p += 4;
        v
    }
    fn u16(&mut self) -> u16 {
        let v = u16::from_le_bytes(self.b[self.p..self.p + 2].try_into().unwrap());
        self.p += 2;
        v
    }
    fn u8(&mut self) -> u8 {
        let v = self.b[self.p];
        self.p += 1;
        v
    }
    fn magic(&mut self, want: u32) {
        let _len = self.u32();
        let m = self.u32();
        assert_eq!(m, want, "bad magic at {}", self.p);
    }
    fn state(&mut self) -> State {
        self.magic(0x0123_4567);
        let mut regs = [0; REGS];
        for r in &mut regs {
            *r = self.u32();
        }
        let prefetch = [self.u32(), self.u32()];
        let n = self.u32() as usize;
        let ram = (0..n).map(|_| (self.u32(), self.u16())).collect();
        State { regs, prefetch, ram }
    }
    fn case(&mut self) -> Case {
        self.magic(0xABC1_2367);
        self.magic(0x89AB_CDEF);
        let len = self.u32() as usize;
        let name = String::from_utf8_lossy(&self.b[self.p..self.p + len]).into_owned();
        self.p += len;
        let initial = self.state();
        let fin = self.state();
        self.magic(0x4567_89AB);
        let cycles = self.u32();
        let n = self.u32();
        let mut txs: Vec<Tx> = Vec::new();
        let mut address_error = false;
        for _ in 0..n {
            let kind = self.u8();
            let c = self.u32();
            if kind == 0 {
                push_idle(&mut txs, c);
                continue;
            }
            let (_fc, addr, data, uds, lds) = (self.u32(), self.u32(), self.u32(), self.u32(), self.u32());
            let _ = (uds, lds);
            match kind {
                1 => txs.push(Tx::Write(addr & 0xFF_FFFF, data as u16)),
                2 | 3 => txs.push(Tx::Read(addr & 0xFF_FFFF, data as u16)),
                // address errors: the cycle runs without AS
                _ => {
                    address_error = true;
                    push_idle(&mut txs, c)
                }
            }
        }
        Case { name, initial, fin, cycles, txs, address_error }
    }
}

fn push_idle(txs: &mut Vec<Tx>, c: u32) {
    if let Some(Tx::Idle(n)) = txs.last_mut() {
        *n += c;
    } else if c > 0 {
        txs.push(Tx::Idle(c));
    }
}

/// 16 MB of memory that remembers what it touched, and the transactions.
struct TestBus {
    mem: Vec<u8>,
    touched: Vec<u32>,
    clock: u32,
    txs: Vec<Tx>,
}

impl TestBus {
    fn poke(&mut self, addr: u32, v: u8) {
        let a = (addr & 0xFF_FFFF) as usize;
        self.mem[a] = v;
        self.touched.push(a as u32);
    }
    fn clear(&mut self) {
        for &a in &self.touched {
            self.mem[a as usize] = 0;
        }
        self.touched.clear();
        self.txs.clear();
        self.clock = 0;
    }
}

impl Bus for TestBus {
    fn read_word(&mut self, addr: u32) -> u16 {
        self.clock += 4;
        let v = (self.mem[addr as usize] as u16) << 8 | self.mem[addr as usize + 1] as u16;
        self.txs.push(Tx::Read(addr, v));
        v
    }
    fn read_byte(&mut self, addr: u32) -> u8 {
        self.clock += 4;
        let v = self.mem[addr as usize];
        let w = if addr & 1 == 0 { (v as u16) << 8 } else { v as u16 };
        self.txs.push(Tx::Read(addr & !1, w));
        v
    }
    fn write_word(&mut self, addr: u32, value: u16) {
        self.clock += 4;
        self.poke(addr, (value >> 8) as u8);
        self.poke(addr + 1, value as u8);
        self.txs.push(Tx::Write(addr, value));
    }
    fn write_byte(&mut self, addr: u32, value: u8) {
        self.clock += 4;
        self.poke(addr, value);
        let w = if addr & 1 == 0 { (value as u16) << 8 } else { value as u16 };
        self.txs.push(Tx::Write(addr & !1, w));
    }
    fn idle(&mut self, clocks: u32) {
        self.clock += clocks;
        push_idle(&mut self.txs, clocks);
    }
}

fn load(cpu: &mut M68k, bus: &mut TestBus, s: &State) {
    cpu.d.copy_from_slice(&s.regs[0..8]);
    cpu.a[..7].copy_from_slice(&s.regs[8..15]);
    cpu.sr = s.regs[17] as u16;
    cpu.set_stack_pointers(s.regs[16], s.regs[15]);
    cpu.pc = s.regs[18];
    cpu.ir = s.prefetch[0] as u16;
    cpu.irc = s.prefetch[1] as u16;
    cpu.stopped = false;
    cpu.halted = false;
    cpu.pending_trace = false;
    for &(a, w) in &s.ram {
        bus.poke(a, (w >> 8) as u8);
        bus.poke(a + 1, w as u8);
    }
}

/// The differences between the CPU and memory and the expected final state.
fn diff(cpu: &M68k, bus: &TestBus, c: &Case) -> Vec<String> {
    const NAMES: [&str; REGS] =
        ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "usp", "ssp", "sr", "pc"];
    let got: [u32; REGS] = [
        cpu.d[0],
        cpu.d[1],
        cpu.d[2],
        cpu.d[3],
        cpu.d[4],
        cpu.d[5],
        cpu.d[6],
        cpu.d[7],
        cpu.a[0],
        cpu.a[1],
        cpu.a[2],
        cpu.a[3],
        cpu.a[4],
        cpu.a[5],
        cpu.a[6],
        cpu.usp(),
        cpu.ssp(),
        cpu.sr as u32,
        cpu.pc,
    ];
    let mut out = Vec::new();
    for i in 0..REGS {
        if got[i] != c.fin.regs[i] {
            out.push(format!("{}={:08x} want {:08x}", NAMES[i], got[i], c.fin.regs[i]));
        }
    }
    if [cpu.ir as u32, cpu.irc as u32] != c.fin.prefetch {
        out.push(format!("prefetch={:04x},{:04x} want {:04x},{:04x}", cpu.ir, cpu.irc, c.fin.prefetch[0], c.fin.prefetch[1]));
    }
    for &(a, w) in &c.fin.ram {
        let a = a as usize & 0xFF_FFFF;
        let g = (bus.mem[a] as u16) << 8 | bus.mem[a + 1] as u16;
        if g != w {
            out.push(format!("[{a:06x}]={g:04x} want {w:04x}"));
        }
    }
    if bus.clock != c.cycles {
        out.push(format!("cycles={} want {}", bus.clock, c.cycles));
    }
    out
}

#[test]
fn sst_68000() {
    let Some(dir) = plum_test::tests_dir() else {
        eprintln!("skipped: PLUM_TESTS_DIR unset");
        return;
    };
    let dir = dir.join("m68000").join("v1");
    let full = std::env::var("PLUM_SST_FULL").as_deref() == Ok("1");
    let only = std::env::var("PLUM_SST_ONLY").ok();
    let ae = std::env::var("PLUM_SST_AE").ok();
    let show_tx = std::env::var("PLUM_SST_TX").as_deref() == Ok("1");
    let show: usize = std::env::var("PLUM_SST_SHOW").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e} (run scripts/fetch-tests.ps1)", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".json.bin"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 127, "{}: expected the 127 SingleStepTests files", dir.display());
    let mut cpu = M68k::new();
    let mut bus = TestBus { mem: vec![0; 0x100_0002], touched: Vec::new(), clock: 0, txs: Vec::new() };
    let (mut total, mut failed, mut tx_off) = (0usize, 0usize, 0usize);
    let mut bad_files = Vec::new();
    let mut shown = 0;
    for path in &files {
        let stem = path.file_name().unwrap().to_string_lossy().trim_end_matches(".json.bin").to_string();
        if only.as_ref().is_some_and(|o| *o != stem) || EXCLUDED.contains(&stem.as_str()) {
            continue;
        }
        let bytes = std::fs::read(path).unwrap();
        let mut r = Reader { b: &bytes, p: 0 };
        assert_eq!(r.u32(), 0x1A3F_5D71);
        let n = r.u32() as usize;
        let n = if full { n } else { n.min(1000) };
        let (mut fails, mut txs, mut skipped) = (0, 0, 0);
        for _ in 0..n {
            let c = r.case();
            if let Some(w) = &ae
                && (w == "1") != c.address_error
            {
                skipped += 1;
                continue;
            }
            bus.clear();
            load(&mut cpu, &mut bus, &c.initial);
            cpu.step(&mut bus);
            let mut d = diff(&cpu, &bus, &c);
            let tx_ok = bus.txs == c.txs;
            if !tx_ok {
                d.push("bus transactions differ".into());
            }
            if !tx_ok {
                txs += 1;
            }
            if !d.is_empty() {
                fails += 1;
            }
            if !d.is_empty() || (show_tx && !tx_ok) {
                if shown < show {
                    shown += 1;
                    eprintln!("FAIL {stem} {}: {}", c.name, d.join(" "));
                    eprintln!(
                        "  init sr={:04x} pc={:08x} pf={:04x},{:04x}",
                        c.initial.regs[17], c.initial.regs[18], c.initial.prefetch[0], c.initial.prefetch[1]
                    );
                    eprintln!("  got  {:x?}", bus.txs);
                    eprintln!("  want {:x?}", c.txs);
                }
            }
        }
        total += n - skipped;
        failed += fails;
        tx_off += txs;
        if fails > 0 || txs > 0 {
            eprintln!("{stem}: {fails}/{} failed, {txs} with other bus transactions", n - skipped);
        }
        if fails > 0 {
            bad_files.push(stem);
        }
    }
    eprintln!("68000 SST: {}/{total} passed, {tx_off} with other bus transactions", total - failed);
    assert!(failed == 0, "{failed} cases failed in {}: {}", bad_files.len(), bad_files.join(" "));
}
