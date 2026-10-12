//! Screen goldens for Plum's own test ROMs (tests/golden.toml): each ROM runs headless with its
//! input script (if any) and the picture's hash must match at every shot. A shot with no `hash`
//! is unpinned (awaiting review of its PNG): it is written to target/golden/
//! and listed, never passed. `PLUM_GOLDEN_RECORD=1` writes every shot's PNG and prints the
//! hashes; it never edits the file (pin by hand, after review).

use plum_test::InputScript;
use std::path::Path;

#[derive(serde::Deserialize)]
struct Golden {
    #[serde(default)]
    rom: Vec<Rom>,
}

#[derive(serde::Deserialize)]
struct Rom {
    name: String,
    /// Relative to the repository.
    path: String,
    input: Option<String>,
    frames: u32,
    shot: Vec<Shot>,
}

#[derive(serde::Deserialize)]
struct Shot {
    frame: u32,
    name: String,
    hash: Option<String>,
}

#[test]
fn golden_own_roms() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let golden: Golden = toml::from_str(&std::fs::read_to_string(root.join("tests/golden.toml")).unwrap()).unwrap();
    let record = std::env::var("PLUM_GOLDEN_RECORD").as_deref() == Ok("1");
    let out = root.join("target/golden");
    std::fs::create_dir_all(&out).unwrap();
    let (mut failures, mut unpinned) = (Vec::new(), Vec::new());
    let mut checked = 0;
    for r in &golden.rom {
        let script = match &r.input {
            Some(i) => InputScript::load(&root.join("tests/inputs").join(i)).unwrap(),
            None => InputScript::default(),
        };
        let mut g = plum_test::open(&root.join(&r.path)).unwrap_or_else(|e| panic!("{e:#}"));
        plum_test::run_with_input(&mut g, &script, r.frames, |f, g| {
            for s in r.shot.iter().filter(|s| s.frame == f) {
                let got = format!("{:016x}", plum_test::frame_hash(g));
                checked += 1;
                if record || s.hash.is_none() {
                    plum_test::write_png(g, &out.join(format!("{}-{}.png", r.name, s.name))).unwrap();
                    println!("{} {} frame {}: {got}", r.name, s.name, s.frame);
                }
                match &s.hash {
                    None => unpinned.push(format!("{} {} (frame {}): {got}", r.name, s.name, s.frame)),
                    Some(want) if *want != got => failures.push(format!("{} {} (frame {}): {got}, want {want}", r.name, s.name, s.frame)),
                    Some(_) => {}
                }
            }
        })
        .unwrap();
    }
    let shots: usize = golden.rom.iter().map(|r| r.shot.len()).sum();
    assert_eq!(checked, shots, "a shot's frame is past its ROM's frame count");
    if !unpinned.is_empty() {
        eprintln!("unpinned, awaiting review (PNGs in target/golden):\n  {}", unpinned.join("\n  "));
    }
    println!("goldens: {checked} shots, {} unpinned, {} failing", unpinned.len(), failures.len());
    assert!(failures.is_empty(), "golden mismatches:\n  {}", failures.join("\n  "));
}
