//! Save states: a state saved mid-run and loaded again replays the same frames bit for bit; a
//! state of another cart is refused; a load keeps the cart's backup RAM.

use plum_core::Genesis;
use std::path::Path;

/// Runs `warm` frames, saves, runs `more` and hashes each frame; loads the state into a fresh
/// machine of the same cart and must get the same hashes.
fn round_trip(path: &Path, warm: u32, more: u32) {
    let mut g = plum_test::open(path).unwrap();
    for _ in 0..warm {
        g.run_frame();
    }
    let state = g.save_state();
    let want: Vec<u64> = (0..more)
        .map(|_| {
            g.run_frame();
            plum_test::frame_hash(&g)
        })
        .collect();
    let mut h = plum_test::open(path).unwrap();
    h.load_state(&state).unwrap();
    let got: Vec<u64> = (0..more)
        .map(|_| {
            h.run_frame();
            plum_test::frame_hash(&h)
        })
        .collect();
    assert_eq!(got, want, "{}: frames after the load differ", path.display());
    assert_eq!(h.save_state(), g.save_state(), "{}: the machines' states differ", path.display());
}

#[test]
fn own_roms_round_trip() {
    for name in ["hello.md", "vdp_int.md", "vdp_sprites.md"] {
        round_trip(&plum_test::own_roms().join(name), 7, 30);
    }
}

#[test]
fn titles_round_trip() {
    let Some(dir) = plum_test::roms_dir() else {
        eprintln!("PLUM_ROMS unset: skipping");
        return;
    };
    // mid-intro, with the Z80 running sound code and DMA every frame
    round_trip(&dir.join("Sonic The Hedgehog 2 (World) (Rev B).md"), 700, 120);
    round_trip(&dir.join("Phantasy Star IV (USA).md"), 400, 60);
}

#[test]
fn a_state_of_another_cart_is_refused() {
    let hello = plum_test::open(&plum_test::own_roms().join("hello.md")).unwrap();
    let mut other = plum_test::open(&plum_test::own_roms().join("vdp_int.md")).unwrap();
    let err = other.load_state(&hello.save_state()).unwrap_err();
    assert!(err.contains("PLUM HELLO, WORLD"), "{err}");
}

#[test]
fn a_load_keeps_the_backup_ram() {
    let Some(dir) = plum_test::roms_dir() else {
        eprintln!("PLUM_ROMS unset: skipping");
        return;
    };
    let mut g: Genesis = plum_test::open(&dir.join("Phantasy Star IV (USA).md")).unwrap();
    assert_eq!(g.sram().map(<[u8]>::len), Some(0x2000));
    assert!(g.sram_battery());
    let state = g.save_state();
    g.load_sram(&[0x42; 16]);
    g.load_state(&state).unwrap();
    assert_eq!(&g.sram().unwrap()[..16], &[0x42; 16]);
}
