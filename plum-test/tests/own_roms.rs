//! Plum's own test ROMs (tests/roms, built into tests/roms/bin by scripts/build-test-roms.ps1):
//! the committed ROMs match their sources, and each one reaches its main loop.

use plum_core::Genesis;
use plum_core::cart::Cart;

fn rom(name: &str) -> Vec<u8> {
    std::fs::read(plum_test::own_roms().join(name)).unwrap()
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn own_roms_are_current() {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let root = plum_test::own_roms().join("..");
    let mut all = Vec::new();
    walk(&root, &root, &mut all);
    let mut src: Vec<&String> = all.iter().filter(|p| !p.starts_with("bin/")).collect();
    let mut md: Vec<&String> = all.iter().filter(|p| p.starts_with("bin/") && p.ends_with(".md")).collect();
    src.sort();
    md.sort();
    let line = |p: &String| format!("{}  {p}", sha1_smol::Sha1::from(std::fs::read(root.join(p)).unwrap()).digest());
    let want: Vec<String> = src.into_iter().chain(md).map(line).collect();
    let manifest = std::fs::read_to_string(root.join("bin/MANIFEST")).unwrap();
    let got: Vec<&str> = manifest.lines().collect();
    assert_eq!(got, want, "tests/roms/bin is stale: rebuild with `pwsh -File scripts/build-test-roms.ps1` and commit bin/");
}

/// hello.md: the header parses, the 68000 starts from its reset vectors, and the program reaches
/// its main loop ('PLUM' at $FF0000, the PC inside the loop's bounds, the loop running).
#[test]
fn hello_reaches_its_main_loop() {
    let bytes = rom("hello.md");
    let cart = Cart::load(&bytes).unwrap();
    assert_eq!(cart.header.system, "SEGA MEGA DRIVE");
    assert_eq!(cart.header.title(), "PLUM HELLO, WORLD");
    assert_eq!(cart.header.region_field, "JUE");
    assert_eq!(cart.computed_checksum(), cart.header.checksum, "the build fills in the checksum");
    let (ssp, pc) = cart.reset_vectors();

    let mut g = Genesis::new(cart, None);
    assert_eq!(g.cpu.a[7], ssp, "SSP from vector 0");
    assert_eq!(g.cpu.instruction_pc(), pc, "PC from vector 1");
    assert_eq!(g.cpu.ir, u16::from_be_bytes([bytes[pc as usize], bytes[pc as usize + 1]]), "the first opcode is in IR");

    for _ in 0..3 {
        g.run_frame();
    }
    let ram = &g.sys.ram;
    assert_eq!(&ram[0..4], b"PLUM", "hello wrote its magic");
    let (main, end) = (be32(ram, 0xC), be32(ram, 0x10));
    let at = g.cpu.instruction_pc();
    assert!((main..end).contains(&at), "PC {at:08x} outside the main loop {main:08x}..{end:08x}");
    assert!(be32(ram, 4) >= 1, "the main loop ran");
    assert!(!g.cpu.halted && !g.cpu.stopped);
}

/// The ROMs on the shared frame (tests/roms/common/plum.inc) and the checks each one runs: every
/// ROM in bin/ but hello is listed, so a new one cannot go untested.
const FRAMED: &[(&str, u16)] =
    &[("vdp_dma.md", 12), ("vdp_int.md", 11), ("vdp_planes.md", 2), ("vdp_ports.md", 14), ("vdp_shadow.md", 0), ("vdp_sprites.md", 3)];

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// Each framed ROM reaches 'DONE' within 10 seconds of frames, having run all its checks and
/// failed none.
#[test]
fn framed_roms_pass() {
    let mut on_disk: Vec<String> = std::fs::read_dir(plum_test::own_roms())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md") && n != "hello.md")
        .collect();
    on_disk.sort();
    let listed: Vec<&str> = FRAMED.iter().map(|&(n, _)| n).collect();
    assert_eq!(on_disk, listed, "list every framed ROM in FRAMED");

    let mut failures = Vec::new();
    for &(name, checks) in FRAMED {
        let mut g = Genesis::new(Cart::load(&rom(name)).unwrap(), None);
        let mut frames = 0;
        while &g.sys.ram[8..12] != b"DONE" && frames < 600 {
            g.run_frame();
            frames += 1;
        }
        let ram = &g.sys.ram;
        let (pass, fail, first, run) = (be16(ram, 4), be16(ram, 6), be16(ram, 0xC), be16(ram, 0xE));
        let done = String::from_utf8_lossy(&ram[8..12]).into_owned();
        if done != "DONE" || fail != 0 || run != checks || pass != checks {
            failures.push(format!(
                "{name}: '{done}' after {frames} frames, {pass}/{run} passed (want {checks}), first failing check {first}, exception vector {}",
                be16(ram, 0x22)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
