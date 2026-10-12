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
