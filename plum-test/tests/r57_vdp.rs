//! r57shell's vdp_tests.bin (FLEMTEAM 2013; no licence stated), fetched by scripts/fetch-tests.*
//! into `$PLUM_TESTS_DIR/md/vdp_tests.bin` (never committed). Screen-only tests that state what
//! must be seen ("You MUST SEE right column of spheres"); the RIGHT key steps through them. Each
//! shot is an xxh3 frame hash pinned after the PNGs were reviewed (docs/COMPAT.md
//! gives what each shows); a shot without one is written and listed, never passed.
//! `PLUM_R57_RECORD=1` writes them to target/r57/.

use plum_core::Genesis;
use plum_core::cart::Cart;

/// (frame, name, pinned hash). RIGHT is pressed at frame 200 and every 120 frames after.
const SHOTS: &[(u32, &str, Option<u64>)] = &[
    (151, "redraw1-a", Some(0x64aa5b6ab49c7972)),
    (152, "redraw1-b", Some(0x01c32e939b7c619f)),
    (251, "redraw2", Some(0xed1d0bcb8652fcf6)),
    (491, "redraw4", Some(0xc9b51e2684935537)),
    (620, "blink-off", Some(0xb4ef481fee460b09)),
    (630, "blink-on", Some(0xa0eecb38c7a51757)),
    (730, "colors1", Some(0xfbac59bc2f19120e)),
];

#[test]
fn r57shell_vdp_tests() {
    let Some(dir) = plum_test::tests_dir() else {
        assert!(!plum_test::tests_required(), "PLUM_TESTS_DIR is unset");
        eprintln!("PLUM_TESTS_DIR unset: skipping");
        return;
    };
    let path = dir.join("md/vdp_tests.bin");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e} (run scripts/fetch-tests)", path.display()));
    let mut g = Genesis::new(Cart::load(&bytes).unwrap(), None);
    let record = std::env::var_os("PLUM_R57_RECORD").is_some();
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/r57");
    let (mut bad, mut unpinned) = (Vec::new(), Vec::new());
    let last = SHOTS.last().unwrap().0;
    for frame in 1..=last {
        let right = frame >= 200 && (frame - 200) % 120 < 4;
        g.set_buttons(0, if right { plum_test::button_bit("RIGHT").unwrap() } else { 0 });
        g.run_frame();
        for &(_, name, want) in SHOTS.iter().filter(|s| s.0 == frame) {
            let h = plum_test::frame_hash(&g);
            if record {
                std::fs::create_dir_all(&out).unwrap();
                plum_test::write_png(&g, &out.join(format!("{name}.png"))).unwrap();
                eprintln!("{name} frame {frame}: {h:016x}");
            }
            match want {
                Some(w) if w != h => bad.push(format!("{name} (frame {frame}): {h:016x}, want {w:016x}")),
                Some(_) => {}
                None => unpinned.push(format!("{name} {h:016x}")),
            }
        }
    }
    if !unpinned.is_empty() {
        eprintln!("unpinned (awaiting review): {}", unpinned.join(", "));
    }
    assert!(bad.is_empty(), "shots differ: {}", bad.join(", "));
}
