//! SingleStepTests/z80 (pinned in scripts/z80-sst-pin.txt, `PLUM_TESTS_DIR/z80/v1/*.json`): each
//! case sets the Z80's state (registers, WZ, IFFs, IM, the EI delay, P, Q and RAM), runs one
//! instruction on a flat 64K bus that answers I/O reads with the case's recorded values, and
//! compares every register, WZ, the IFFs, IM, EI, P, Q, the RAM it lists, the I/O writes and the
//! T-state count (the length of the case's cycle list).
//!
//! Copied from Cherry (cherry-test/tests/singlestep.rs at f0dc448) with the Z80 itself.
//!
//! Exclusions (documented, COMPAT "Z80"): the per-T-state bus pins are not compared; the Z80 ticks
//! whole bus cycles (cpu/z80/mod.rs). Every case of every file runs (1604 files of 1000 cases).
//! `PLUM_Z80_SST_ONLY=<file stem prefix>` narrows the run, e.g. `PLUM_Z80_SST_ONLY="ed b"`.

use plum_core::cpu::z80::{Z80, Z80Bus};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Deserialize)]
struct St {
    pc: u16,
    sp: u16,
    a: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    f: u8,
    h: u8,
    l: u8,
    i: u8,
    r: u8,
    ei: u8,
    wz: u16,
    ix: u16,
    iy: u16,
    af_: u16,
    bc_: u16,
    de_: u16,
    hl_: u16,
    im: u8,
    p: u8,
    q: u8,
    iff1: u8,
    iff2: u8,
    ram: Vec<(u16, u8)>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    initial: St,
    #[serde(rename = "final")]
    fin: St,
    cycles: Vec<serde_json::Value>,
    #[serde(default)]
    ports: Vec<(u16, u8, String)>,
}

struct Bus {
    mem: Box<[u8; 0x10000]>,
    reads: Vec<(u16, u8)>,
    writes: Vec<(u16, u8)>,
    t: u32,
}

impl Z80Bus for Bus {
    fn read(&mut self, a: u16) -> u8 {
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.mem[a as usize] = v;
    }
    fn port_in(&mut self, p: u16) -> u8 {
        match self.reads.iter().position(|&(a, _)| a == p) {
            Some(i) => self.reads.remove(i).1,
            None => 0xFF,
        }
    }
    fn port_out(&mut self, p: u16, v: u8) {
        self.writes.push((p, v));
    }
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    fn tick(&mut self, t: u32) {
        self.t += t;
    }
}

fn load(cpu: &mut Z80, s: &St) {
    cpu.pc = s.pc;
    cpu.sp = s.sp;
    cpu.a = s.a;
    cpu.f = s.f;
    cpu.b = s.b;
    cpu.c = s.c;
    cpu.d = s.d;
    cpu.e = s.e;
    cpu.h = s.h;
    cpu.l = s.l;
    cpu.i = s.i;
    cpu.r = s.r;
    cpu.wz = s.wz;
    cpu.ix = s.ix;
    cpu.iy = s.iy;
    cpu.af_ = s.af_;
    cpu.bc_ = s.bc_;
    cpu.de_ = s.de_;
    cpu.hl_ = s.hl_;
    cpu.im = s.im;
    cpu.ei = s.ei != 0;
    cpu.p = s.p != 0;
    cpu.q = s.q;
    cpu.iff1 = s.iff1 != 0;
    cpu.iff2 = s.iff2 != 0;
}

/// Runs one case; `Err` names every mismatch.
fn run(c: &Case) -> Result<(), String> {
    let mut cpu = Z80::new();
    load(&mut cpu, &c.initial);
    let mut bus = Bus { mem: Box::new([0; 0x10000]), reads: Vec::new(), writes: Vec::new(), t: 0 };
    for &(a, v) in &c.initial.ram {
        bus.mem[a as usize] = v;
    }
    for (p, v, k) in &c.ports {
        if k == "r" {
            bus.reads.push((*p, *v));
        }
    }
    let t = cpu.step(&mut bus);
    let f = &c.fin;
    let mut bad = Vec::new();
    macro_rules! cmp {
        ($name:literal, $got:expr, $want:expr) => {
            if $got != $want {
                bad.push(format!("{} {:#x} want {:#x}", $name, $got, $want));
            }
        };
    }
    cmp!("pc", cpu.pc, f.pc);
    cmp!("sp", cpu.sp, f.sp);
    cmp!("a", cpu.a, f.a);
    cmp!("f", cpu.f, f.f);
    cmp!("b", cpu.b, f.b);
    cmp!("c", cpu.c, f.c);
    cmp!("d", cpu.d, f.d);
    cmp!("e", cpu.e, f.e);
    cmp!("h", cpu.h, f.h);
    cmp!("l", cpu.l, f.l);
    cmp!("i", cpu.i, f.i);
    cmp!("r", cpu.r, f.r);
    cmp!("wz", cpu.wz, f.wz);
    cmp!("ix", cpu.ix, f.ix);
    cmp!("iy", cpu.iy, f.iy);
    cmp!("af'", cpu.af_, f.af_);
    cmp!("bc'", cpu.bc_, f.bc_);
    cmp!("de'", cpu.de_, f.de_);
    cmp!("hl'", cpu.hl_, f.hl_);
    cmp!("im", cpu.im, f.im);
    cmp!("ei", cpu.ei as u8, f.ei);
    cmp!("p", cpu.p as u8, f.p);
    cmp!("q", cpu.q, f.q);
    cmp!("iff1", cpu.iff1 as u8, f.iff1);
    cmp!("iff2", cpu.iff2 as u8, f.iff2);
    cmp!("T-states", t as usize, c.cycles.len());
    cmp!("bus T-states", bus.t, t);
    for &(a, v) in &f.ram {
        if bus.mem[a as usize] != v {
            bad.push(format!("ram[{a:#06x}] {:#04x} want {v:#04x}", bus.mem[a as usize]));
        }
    }
    let want_w: Vec<(u16, u8)> = c.ports.iter().filter(|p| p.2 == "w").map(|p| (p.0, p.1)).collect();
    if bus.writes != want_w {
        bad.push(format!("port writes {:x?} want {want_w:x?}", bus.writes));
    }
    if bad.is_empty() { Ok(()) } else { Err(bad.join(", ")) }
}

fn sst_dir() -> Option<PathBuf> {
    let d = plum_test::tests_dir()?.join("z80").join("v1");
    if !d.is_dir() {
        if plum_test::tests_required() {
            panic!("{} is missing (run scripts/fetch-tests.ps1)", d.display());
        }
        eprintln!("skip: {} missing", d.display());
        return None;
    }
    Some(d)
}

fn run_file(p: &Path) -> (usize, Vec<String>) {
    let text = std::fs::read(p).unwrap();
    let cases: Vec<Case> = serde_json::from_slice(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let mut fails = Vec::new();
    for c in &cases {
        if let Err(e) = run(c) {
            fails.push(format!("{}: {e}", c.name));
        }
    }
    (cases.len(), fails)
}

#[test]
fn singlestep_z80() {
    let Some(dir) = sst_dir() else {
        eprintln!("skip: PLUM_TESTS_DIR unset");
        return;
    };
    let only = std::env::var("PLUM_Z80_SST_ONLY").ok();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| only.as_deref().is_none_or(|o| p.file_stem().unwrap().to_string_lossy().starts_with(o)))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no SST files in {}", dir.display());
    let queue = Mutex::new(files.clone());
    let results = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some(p) = queue.lock().unwrap().pop() else { break };
                    let r = run_file(&p);
                    results.lock().unwrap().push((p, r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let total: usize = results.iter().map(|r| r.1.0).sum();
    let mut failed = 0;
    let mut bad_files = 0;
    for (p, (_, fails)) in &results {
        if !fails.is_empty() {
            bad_files += 1;
            failed += fails.len();
            eprintln!("{}: {} failed, first: {}", p.file_stem().unwrap().to_string_lossy(), fails.len(), fails[0]);
        }
    }
    eprintln!("SST z80: {} files, {total} cases, {failed} failed in {bad_files} files", results.len());
    assert_eq!(failed, 0);
}
