//! CORE-ABI v1.3 for `fb_plum_*` (fruit-basket-ios docs/CORE-ABI.md, "Tests each FFI crate
//! ships", and docs/ffi-v1.3.md here), with Plum's own MIT hello.md: no commercial carts.

use plum_ffi::*;
use std::ptr::{null, null_mut};

const HELLO: &[u8] = include_bytes!("../../tests/roms/bin/hello.md");
const PORTS: &[u8] = include_bytes!("../../tests/roms/bin/vdp_ports.md");

/// The framebuffer FNV-1a 64 of hello.md after 60 frames with no input (the apps' golden): None
/// until the value is approved, as for every golden.
const HELLO_GOLDEN: Option<u64> = None;

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

fn create(rom: &[u8]) -> *mut FbCore {
    let mut st = FbStatus::ErrPanic;
    let c = unsafe { fb_plum_create(rom.as_ptr(), rom.len(), null(), 0, &mut st) };
    assert_eq!(st, FbStatus::Ok);
    assert!(!c.is_null());
    c
}

fn frame(c: *mut FbCore) -> Vec<u8> {
    let (mut w, mut h) = (0, 0);
    unsafe { fb_plum_frame_size(c, &mut w, &mut h) };
    let p = unsafe { fb_plum_framebuffer(c) };
    unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec()
}

fn run(c: *mut FbCore, n: u32) {
    for _ in 0..n {
        assert_eq!(unsafe { fb_plum_run_frame(c) }, FbStatus::Ok);
    }
}

fn save(c: *mut FbCore) -> Vec<u8> {
    let (mut p, mut n) = (null_mut(), 0);
    assert_eq!(unsafe { fb_plum_state_save(c, &mut p, &mut n) }, FbStatus::Ok);
    let v = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
    unsafe { fb_plum_buffer_free(p, n) };
    v
}

/// hello.md with a battery RAM declaration (8 KB, odd bytes at $200001), checksum unchanged.
fn hello_with_battery() -> Vec<u8> {
    let mut rom = HELLO.to_vec();
    rom[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x20, 0x00, 0x20, 0x00, 0x01, 0x00, 0x20, 0x3F, 0xFF]);
    rom
}

#[test]
fn versions() {
    assert_eq!(fb_plum_abi_version(), 1);
    assert_eq!(fb_plum_abi_minor(), 3);
}

#[test]
fn null_safety() {
    let n = null_mut::<FbCore>();
    unsafe {
        assert_eq!(fb_plum_info(n), FbInfo::default());
        assert_eq!(fb_plum_display(n), FbDisplay::default());
        let (mut w, mut h) = (9, 9);
        fb_plum_frame_size(n, &mut w, &mut h);
        assert_eq!((w, h), (0, 0));
        assert_eq!(fb_plum_reset(n), FbStatus::ErrArg);
        assert_eq!(fb_plum_run_frame(n), FbStatus::ErrArg);
        assert!(fb_plum_framebuffer(n).is_null());
        let mut buf = [0i16; 8];
        assert_eq!(fb_plum_audio_read(n, buf.as_mut_ptr(), 4), 0);
        fb_plum_set_input(n, 0, 0xFFF);
        assert_eq!(fb_plum_sram_size(n), 0);
        assert_eq!(fb_plum_sram_read(n, buf.as_mut_ptr().cast(), 8), 0);
        assert_eq!(fb_plum_sram_write(n, [0u8; 4].as_ptr(), 4), FbStatus::ErrArg);
        assert!(!fb_plum_sram_dirty(n));
        let (mut p, mut l) = (null_mut(), 0);
        assert_eq!(fb_plum_state_save(n, &mut p, &mut l), FbStatus::ErrArg);
        assert_eq!(fb_plum_state_load(n, [0u8; 4].as_ptr(), 4), FbStatus::ErrArg);
        fb_plum_buffer_free(null_mut(), 0);
        fb_plum_destroy(n);
        assert!(fb_plum_create(null(), 0, null(), 0, null_mut()).is_null());
    }
}

#[test]
fn garbage_is_refused() {
    let mut st = FbStatus::Ok;
    let junk = vec![0u8; 4096];
    assert!(unsafe { fb_plum_create(junk.as_ptr(), junk.len(), null(), 0, &mut st) }.is_null());
    assert_eq!(st, FbStatus::ErrRom);
    let c = create(HELLO);
    run(c, 3);
    let before = frame(c);
    assert_eq!(unsafe { fb_plum_state_load(c, junk.as_ptr(), junk.len()) }, FbStatus::ErrState);
    // another cart's state
    let other = create(PORTS);
    let s = save(other);
    assert_eq!(unsafe { fb_plum_state_load(c, s.as_ptr(), s.len()) }, FbStatus::ErrState);
    // a damaged one
    let mut mine = save(c);
    mine[4] ^= 1;
    assert_eq!(unsafe { fb_plum_state_load(c, mine.as_ptr(), mine.len()) }, FbStatus::ErrState);
    assert_eq!(frame(c), before, "a refused state changes nothing");
    unsafe {
        fb_plum_destroy(other);
        fb_plum_destroy(c);
    }
}

#[test]
fn info_display_and_frame() {
    let c = create(HELLO);
    let info = unsafe { fb_plum_info(c) };
    assert_eq!(info, FbInfo { width: 320, height: 224, fps_num: 3_579_545, fps_den: 59_736, sample_rate: 48_000, ports: 2 });
    let d = unsafe { fb_plum_display(c) };
    assert_eq!((d.base_width, d.base_height, d.max_width, d.max_height, d.tv_par_num, d.tv_par_den), (320, 224, 320, 480, 1, 1));
    assert_eq!(d.flags, 1 | FB_DISPLAY_ASPECT_4_3);
    run(c, 120);
    let f = frame(c);
    assert_eq!(f.len(), 320 * 224 * 4, "hello is H40 x V28");
    assert!(f.chunks(4).all(|p| p[3] == 255), "A = 255");
    let first = &f[..4];
    assert!(f.chunks(4).any(|p| p != first), "not one colour once hello has drawn");
    let p = unsafe { fb_plum_framebuffer(c) };
    run(c, 1);
    assert_eq!(unsafe { fb_plum_framebuffer(c) }, p, "the pointer stays");
    unsafe { fb_plum_destroy(c) };
}

#[test]
fn audio_is_48_khz() {
    let c = create(HELLO);
    run(c, 60);
    let mut buf = vec![0i16; 2 * 60_000];
    let mut got = 0;
    loop {
        let n = unsafe { fb_plum_audio_read(c, buf.as_mut_ptr(), 4096) };
        if n == 0 {
            break;
        }
        got += n;
    }
    // the ring holds 200 ms at most, so read as it plays
    let mut total = got;
    for _ in 0..60 {
        run(c, 1);
        total += unsafe { fb_plum_audio_read(c, buf.as_mut_ptr(), 60_000) };
    }
    let seconds = 60.0 * 59_736.0 / 3_579_545.0;
    let rate = (total - got) as f64 / seconds;
    assert!((rate - 48_000.0).abs() < 48_000.0 * 0.02, "{rate} frames a second");
    unsafe { fb_plum_destroy(c) };
}

#[test]
fn state_round_trip() {
    let c = create(HELLO);
    run(c, 60);
    let s = save(c);
    assert_eq!(&s[..4], b"PLUM");
    println!("state: {} bytes", s.len());
    run(c, 60);
    let want = fnv1a(&frame(c));
    assert_eq!(unsafe { fb_plum_state_load(c, s.as_ptr(), s.len()) }, FbStatus::Ok);
    run(c, 60);
    assert_eq!(fnv1a(&frame(c)), want);
    unsafe { fb_plum_destroy(c) };
}

#[test]
fn buttons_survive_reset_and_load() {
    let c = create(HELLO);
    unsafe { fb_plum_set_input(c, 0, 1 << 3 | 1 << 11) }; // Start, Y (west) = A
    let held = move || machine(unsafe { &*c }).sys.pads[0];
    assert_eq!(held(), 1 << 7 | 1 << 6);
    let s = save(c);
    machine_mut(unsafe { &mut *c }).set_buttons(0, 0);
    assert_eq!(unsafe { fb_plum_state_load(c, s.as_ptr(), s.len()) }, FbStatus::Ok);
    assert_eq!(held(), 1 << 7 | 1 << 6);
    machine_mut(unsafe { &mut *c }).set_buttons(0, 0);
    assert_eq!(unsafe { fb_plum_reset(c) }, FbStatus::Ok);
    assert_eq!(held(), 1 << 7 | 1 << 6);
    unsafe { fb_plum_destroy(c) };
}

#[test]
fn mask_by_position() {
    // A east = C, B south = B, Select = MODE, R = Z, L = X, X north = Y, Y west = A
    assert_eq!(pad_buttons(1), 1 << 5);
    assert_eq!(pad_buttons(2), 1 << 4);
    assert_eq!(pad_buttons(4), 1 << 11);
    assert_eq!(pad_buttons(1 << 8 | 1 << 9 | 1 << 10 | 1 << 11), 1 << 8 | 1 << 10 | 1 << 9 | 1 << 6);
    assert_eq!(pad_buttons(0xF0), 0x0F, "the D-pad");
}

#[test]
fn backup_memory() {
    let plain = create(HELLO);
    assert_eq!(unsafe { fb_plum_sram_size(plain) }, 0);
    assert_eq!(unsafe { fb_plum_sram_write(plain, [0u8; 8192].as_ptr(), 8192) }, FbStatus::ErrSave);
    let rom = hello_with_battery();
    let c = create(&rom);
    assert_eq!(unsafe { fb_plum_sram_size(c) }, 8192);
    assert_eq!(unsafe { fb_plum_sram_write(c, [0u8; 100].as_ptr(), 100) }, FbStatus::ErrSave, "only its size");
    let mut img = vec![0u8; 8192];
    img[0] = 0x5A;
    assert_eq!(unsafe { fb_plum_sram_write(c, img.as_ptr(), img.len()) }, FbStatus::Ok);
    assert!(!unsafe { fb_plum_sram_dirty(c) });
    // a game's write (hello does not save: write as it would)
    machine_mut(unsafe { &mut *c }).sys.sram[1] = 0x77;
    machine_mut(unsafe { &mut *c }).sys.sram_dirty = true;
    run(c, 1);
    assert!(unsafe { fb_plum_sram_dirty(c) });
    let mut out = vec![0u8; 8192];
    assert_eq!(unsafe { fb_plum_sram_read(c, out.as_mut_ptr(), out.len()) }, 8192);
    assert_eq!(&out[..2], &[0x5A, 0x77]);
    assert!(!unsafe { fb_plum_sram_dirty(c) }, "read clears it");
    // a state load and a reset keep it
    let s = save(c);
    machine_mut(unsafe { &mut *c }).sys.sram[2] = 0x33;
    assert_eq!(unsafe { fb_plum_state_load(c, s.as_ptr(), s.len()) }, FbStatus::Ok);
    assert_eq!(unsafe { fb_plum_reset(c) }, FbStatus::Ok);
    unsafe { fb_plum_sram_read(c, out.as_mut_ptr(), out.len()) };
    assert_eq!(&out[..3], &[0x5A, 0x77, 0x33]);
    unsafe {
        fb_plum_destroy(plain);
        fb_plum_destroy(c);
    }
}

/// The golden the apps pin: hello.md after 60 frames, no input, FNV-1a 64 over the frame. Until
/// it is pinned, two cores must agree on it.
#[test]
fn hello_golden() {
    let hash = || {
        let c = create(HELLO);
        run(c, 60);
        let h = fnv1a(&frame(c));
        unsafe { fb_plum_destroy(c) };
        h
    };
    let h = hash();
    println!("hello.md after 60 frames: FNV-1a 64 {h:016x}");
    assert_eq!(hash(), h, "deterministic");
    if let Some(want) = HELLO_GOLDEN {
        assert_eq!(h, want);
    }
}
