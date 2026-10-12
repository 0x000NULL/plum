//! Nemesis' VDP FIFO Testing ROM ("VDP Port Access Test ROM", 11-12-19), fetched by
//! scripts/fetch-tests.* into `$PLUM_TESTS_DIR/md/VDPFIFOTesting.zip` (never committed; no licence
//! stated). 122 tests of the VDP's ports: the FIFO, the read buffer, the command latch, DMA.
//!
//! The ROM runs a page of tests at a time and waits for START. Each test leaves a record in RAM
//! from $FF0000: its kind (1-$20; $8000 marks a page break), the name's and the data's lengths,
//! the name, a word, then the expected data and the data the console produced, each `len` bytes
//! (read from the ROM's own record-building code). A test passes when the two are equal, as the
//! ROM's own screen counts them.
//!
//! The gate is a ratchet: `PASSING` lists every test that passes now. One of them failing is a
//! regression; one passing that is not listed means the list (and docs/COMPAT.md, which gives
//! each failure's cause) needs updating.

use plum_core::Genesis;
use plum_core::cart::Cart;
use std::io::Read;

/// The tests (1-based, the ROM's numbering) that pass.
const PASSING: &[u32] = &[
    11, 18, 19, 21, 22, 23, 24, 25, 26, 27, 29, //
    42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, //
    57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, //
    72, 75, 78, 81, 84, 87, 90, 93,
];

const TESTS: usize = 122;

struct Record {
    name: String,
    expected: Vec<u8>,
    got: Vec<u8>,
}

/// The records in RAM, in order (page breaks skipped).
fn records(ram: &[u8]) -> Vec<Record> {
    let w = |p: usize| u16::from_be_bytes([ram[p], ram[p + 1]]) as usize;
    let mut out = Vec::new();
    let mut p = 0;
    while p + 6 <= ram.len() {
        match w(p) {
            0x8000 => {
                p += 2;
                continue;
            }
            1..=0x20 => {}
            _ => break,
        }
        let (nl, dl) = (w(p + 2), w(p + 4));
        let q = p + 6 + nl + 2;
        if q + 2 * dl > ram.len() {
            break;
        }
        out.push(Record {
            name: String::from_utf8_lossy(&ram[p + 6..p + 6 + nl]).trim_end().to_string(),
            expected: ram[q..q + dl].to_vec(),
            got: ram[q + dl..q + 2 * dl].to_vec(),
        });
        p = q + 2 * dl;
    }
    out
}

fn rom() -> Option<Vec<u8>> {
    let Some(dir) = plum_test::tests_dir() else {
        assert!(!plum_test::tests_required(), "PLUM_TESTS_DIR is unset");
        eprintln!("PLUM_TESTS_DIR unset: skipping");
        return None;
    };
    let path = dir.join("md/VDPFIFOTesting.zip");
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{}: {e} (run scripts/fetch-tests)", path.display()));
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut entry = zip.by_name("VDPFIFOTesting.bin").unwrap();
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).unwrap();
    Some(bytes)
}

/// Runs every page (START every 60 frames) until all the records are in.
fn run(bytes: &[u8]) -> Vec<Record> {
    let mut g = Genesis::new(Cart::load(bytes).unwrap(), None);
    for frame in 0..6000u32 {
        let start = frame >= 120 && frame % 60 < 4;
        g.set_buttons(0, if start { plum_test::button_bit("START").unwrap() } else { 0 });
        g.run_frame();
        if frame % 60 == 59 {
            let r = records(&g.sys.ram);
            if r.len() >= TESTS {
                return r;
            }
        }
    }
    let r = records(&g.sys.ram);
    panic!("only {} of {TESTS} tests ran in 6000 frames", r.len());
}

#[test]
fn vdp_fifo_testing() {
    let Some(bytes) = rom() else { return };
    let r = run(&bytes);
    let mut regressions = Vec::new();
    let mut new = Vec::new();
    let mut pass = 0;
    for (i, t) in r.iter().take(TESTS).enumerate() {
        let n = i as u32 + 1;
        let ok = t.expected == t.got;
        pass += ok as u32;
        let listed = PASSING.contains(&n);
        if ok != listed {
            if ok { new.push(n) } else { regressions.push(n) }
        }
        if !ok && std::env::var_os("PLUM_FIFO_SHOW").is_some() {
            eprintln!("{n:3} {}\n    expected {}\n    got      {}", t.name, hex(&t.expected), hex(&t.got));
        }
    }
    eprintln!("VDP FIFO Testing: {pass}/{TESTS}");
    let names = |v: &[u32]| v.iter().map(|&n| format!("{n} {}", r[n as usize - 1].name)).collect::<Vec<_>>().join("; ");
    assert!(regressions.is_empty(), "regressions: {}", names(&regressions));
    assert!(new.is_empty(), "newly passing (add to PASSING and docs/COMPAT.md): {}", names(&new));
}

fn hex(b: &[u8]) -> String {
    b.chunks(2).map(|c| format!("{:02x}{:02x}", c[0], c.get(1).copied().unwrap_or(0))).collect::<Vec<_>>().join(" ")
}
