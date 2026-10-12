//! Commercial-title checkpoints (tests/compat.toml) from PLUM_ROMS (read only): each cart must
//! match PLUM_ROMS/MANIFEST (sha1), start from its pinned reset vectors, run as its region (the
//! frame's line count), then run with its input script; each shot's frame hash must match.
//! Skipped when PLUM_ROMS is unset. `PLUM_COMPAT_ONLY=name` runs one title;
//! `PLUM_COMPAT_RECORD=1` writes each shot to target/compat/<title>-<name>.png and prints its
//! hash (PNGs are game art: never committed). A shot with no `hash` is unpinned, awaiting the
//! review: it is written and listed, never passed.
//!
//! `region = "europe"` runs a title as that region (`pal = true` then expects 313 lines).
//!
//! `reboot_at = N` powers the console off after frame N and on again with the cart's backup RAM
//! (as a frontend keeps its save file): the save checkpoints (M3). The backup RAM must have been
//! written by then. Frame numbers, and the input script's, keep counting across the reboot.

use std::collections::HashMap;
use std::path::Path;

#[derive(serde::Deserialize)]
struct Compat {
    title: Vec<Title>,
}

#[derive(serde::Deserialize)]
struct Title {
    name: String,
    file: String,
    boot: Boot,
    /// Run as this region (japan, americas, europe) instead of the header's.
    region: Option<String>,
    #[serde(default)]
    pal: bool,
    input: Option<String>,
    reboot_at: Option<u32>,
    #[serde(default)]
    shot: Vec<Shot>,
}

#[derive(serde::Deserialize)]
struct Boot {
    ssp: String,
    pc: String,
}

#[derive(serde::Deserialize)]
struct Shot {
    frame: u32,
    name: String,
    hash: Option<String>,
}

/// MANIFEST lines: `sha1  file  (note)`.
fn manifest(dir: &Path) -> HashMap<String, String> {
    let text = std::fs::read_to_string(dir.join("MANIFEST")).expect("PLUM_ROMS/MANIFEST");
    text.lines()
        .filter_map(|l| {
            let mut parts = l.split("  ");
            Some((parts.nth(1)?.trim().to_string(), l.split("  ").next()?.trim().to_ascii_lowercase()))
        })
        .collect()
}

#[test]
fn compat_titles() {
    let Some(dir) = plum_test::roms_dir() else {
        eprintln!("PLUM_ROMS unset: skipping the commercial checkpoints");
        return;
    };
    let only = std::env::var("PLUM_COMPAT_ONLY").ok();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let compat: Compat = toml::from_str(&std::fs::read_to_string(root.join("tests/compat.toml")).unwrap()).unwrap();
    let sums = manifest(&dir);
    let record = std::env::var("PLUM_COMPAT_RECORD").as_deref() == Ok("1");
    let out = root.join("target/compat");
    std::fs::create_dir_all(&out).unwrap();
    let mut unpinned = Vec::new();
    for t in compat.title.iter().filter(|t| only.as_deref().is_none_or(|o| o == t.name)) {
        let want = sums.get(&t.file).unwrap_or_else(|| panic!("{}: {} is not in the MANIFEST", t.name, t.file));
        let bytes = std::fs::read(dir.join(&t.file)).unwrap();
        assert_eq!(&sha1_smol::Sha1::from(&bytes).digest().to_string(), want, "{}: {} sha1", t.name, t.file);

        let region = t.region.as_deref().map(|r| plum_test::parse_region(r).unwrap());
        let mut g = plum_test::open_in(&dir.join(&t.file), region).unwrap_or_else(|e| panic!("{}: {e:#}", t.name));
        assert_eq!(format!("{:08x}", g.cpu.a[7]), t.boot.ssp, "{}: SSP", t.name);
        assert_eq!(format!("{:08x}", g.cpu.instruction_pc()), t.boot.pc, "{}: entry PC", t.name);
        assert_eq!(g.lines(), if t.pal { 313 } else { 262 }, "{}: lines per frame", t.name);

        let Some(last) = t.shot.iter().map(|s| s.frame).max() else { continue };
        let script = match &t.input {
            Some(i) => plum_test::InputScript::load(&root.join("tests/inputs").join(i)).unwrap(),
            None => plum_test::InputScript::default(),
        };
        let mut bad = Vec::new();
        let mut check = |f: u32, g: &mut plum_core::Genesis| {
            for s in t.shot.iter().filter(|s| s.frame == f) {
                let got = format!("{:016x}", plum_test::frame_hash(g));
                if record || s.hash.is_none() {
                    plum_test::write_png(g, &out.join(format!("{}-{}.png", t.name, s.name))).unwrap();
                    println!("{} {} frame {f}: {got}", t.name, s.name);
                }
                match &s.hash {
                    None => unpinned.push(format!("{} {} (frame {f}): {got}", t.name, s.name)),
                    Some(want) if *want != got => bad.push(format!("{} (frame {f}): {got}, want {want}", s.name)),
                    Some(_) => {}
                }
            }
        };
        let reboot = t.reboot_at.unwrap_or(last).min(last);
        plum_test::run_with_input(&mut g, &script, reboot, &mut check).unwrap();
        if reboot < last {
            assert!(g.sys.sram_dirty, "{}: no backup RAM written by the reboot (frame {reboot})", t.name);
            g = plum_test::power_cycle(&g, &dir.join(&t.file)).unwrap();
            plum_test::run_with_input_from(&mut g, &script, reboot, last, &mut check).unwrap();
        }
        assert!(bad.is_empty(), "{}: shots differ: {}", t.name, bad.join(", "));
        eprintln!("{}: ok", t.name);
    }
    if !unpinned.is_empty() {
        eprintln!("unpinned, awaiting review (PNGs in target/compat):\n  {}", unpinned.join("\n  "));
    }
}
