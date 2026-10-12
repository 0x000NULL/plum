//! Plum's C ABI for the Fruit Basket mobile apps: `fb_plum_*`, as specified by fruit-basket-ios
//! `docs/CORE-ABI.md`: all of v1.0 and v1.1, plus v1.3's 4:3 display flag (`docs/ffi-v1.3.md`
//! in this repo maps every call). Nothing of v1.2 (one screen, no touch, no lid), and none of
//! v1.3's disc, card or analog calls (a Genesis has a cartridge and digital pads). This crate is
//! an rlib; each app's one native library links it. Never add frontend dependencies here: it
//! must build for aarch64-apple-ios(-sim) and aarch64-linux-android.
//!
//! Every function accepts a NULL core and returns an error or zero. No panic crosses the
//! boundary: each body runs under `catch_unwind`, and a panic poisons the core, so every later
//! call returns `FB_ERR_PANIC` or zero until `fb_plum_destroy`.
//!
//! The frame is the VDP's picture: 256 or 320 wide (H32, H40), 224 or 240 lines (V28, V30;
//! doubled in interlace mode 2), converted once per frame into a 320 x 480 RGBA buffer whose
//! pointer never moves, tightly packed at its current size. Both widths fill a 4:3 picture.
//! Buttons are host inputs: the core keeps the last masks the app set and re-applies them after
//! a reset and a state load.
//!
//! Sound: the YM2612 and the PSG, resampled to 48 kHz by plum-core (48000 stereo frames per
//! emulated second).
//!
//! # Safety
//!
//! The functions are `unsafe` because they take raw pointers. Every pointer must be NULL or valid
//! for the documented length for the duration of the call; a core must come from
//! `fb_plum_create`, not yet destroyed, and be used from one thread at a time. A state buffer
//! goes back through `fb_plum_buffer_free` with the length it was returned with.

#![allow(clippy::missing_safety_doc)] // the shared contract above covers every function

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};

use plum_core::Genesis;
use plum_core::cart::{Cart, Format};

pub const ABI_VERSION: u32 = 1;
/// The minor CORE-ABI version Plum implements (v1.3: the 4:3 flag).
pub const ABI_MINOR: u32 = 3;
/// The core's version string, for the apps' about screens.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What `fb_plum_audio_read` produces.
pub const SAMPLE_RATE: u32 = 48_000;
/// The audio ring keeps at most this many stereo frames (200 ms); older ones are dropped.
pub const AUDIO_CAP: usize = SAMPLE_RATE as usize / 5;
/// The largest frame: 320 x 480 (H40, V30 in interlace mode 2).
pub const MAX_WIDTH: u32 = 320;
pub const MAX_HEIGHT: u32 = 480;
pub const MAX_FRAME_BYTES: usize = (MAX_WIDTH * MAX_HEIGHT * 4) as usize;
/// The base picture the app scales: 320 x 224 NTSC, 320 x 240 PAL.
pub const BASE_WIDTH: u32 = 320;
pub const BASE_HEIGHT_NTSC: u32 = 224;
pub const BASE_HEIGHT_PAL: u32 = 240;
/// The master clock (53693175 Hz) over 262 lines of 3420 clocks, reduced (59.9227 Hz).
pub const FPS_NTSC: (u32, u32) = (3_579_545, 59_736);
/// The master clock (53203424 Hz) over 313 lines of 3420 clocks, reduced (49.7015 Hz).
pub const FPS_PAL: (u32, u32) = (13_300_856, 267_615);
/// Plum's state format: magic, version, the cart's identity, then the machine.
pub const STATE_MAGIC: [u8; 4] = *b"PLUM";
/// Raise whenever the machine's serialized layout changes (plum-core states carry no version).
pub const STATE_VERSION: u32 = 1;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbStatus {
    Ok = 0,
    ErrArg = 1,
    ErrRom = 2,
    ErrBios = 3,
    ErrState = 4,
    ErrSave = 5,
    ErrPanic = 6,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FbInfo {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub sample_rate: u32,
    pub ports: u32,
}

/// CORE-ABI v1.1 `FbDisplayFlags`, unchanged. The 4:3 bit is the v1.3 constant
/// [`FB_DISPLAY_ASPECT_4_3`], not a variant here.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbDisplayFlags {
    DisplayVariableSize = 1 << 0,
}

/// v1.3. In `FbDisplay.flags`: every frame fills a 4:3 picture, whatever its size.
pub const FB_DISPLAY_ASPECT_4_3: u32 = 2; // 1 << 1

/// CORE-ABI v1.1 `FbDisplay`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FbDisplay {
    pub base_width: u32,
    pub base_height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub tv_par_num: u32,
    pub tv_par_den: u32,
    pub flags: u32,
}

/// A CORE-ABI mask bit and the Genesis pad bit it drives (`Genesis::set_buttons`: UP DOWN LEFT
/// RIGHT B C A START Z Y X MODE), by position on a six-face pad: the bottom row A B C is the
/// ABI's west, south and east (Y, B, A), the top row X Y Z its left shoulder, north and right
/// shoulder (L, X, R); Select is MODE.
const MASK_TO_PAD: [(u32, u16); 12] = [
    (0, 5),  // A (east): C
    (1, 4),  // B (south): B
    (2, 11), // Select: MODE
    (3, 7),  // Start
    (4, 3),  // Right
    (5, 2),  // Left
    (6, 0),  // Up
    (7, 1),  // Down
    (8, 8),  // R: Z
    (9, 10), // L: X
    (10, 9), // X (north): Y
    (11, 6), // Y (west): A
];

/// The pad's held buttons for a CORE-ABI mask.
pub fn pad_buttons(mask: u32) -> u16 {
    MASK_TO_PAD.iter().filter(|(b, _)| mask & (1 << b) != 0).fold(0, |p, &(_, pad)| p | 1 << pad)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// One emulated Genesis behind an opaque `FbCore*`.
pub struct FbCore {
    g: Genesis,
    poisoned: Cell<bool>,
    /// The cart image, for reset; its FNV-1a 64 is the identity states carry.
    rom: Vec<u8>,
    rom_id: u64,
    /// RGBA8888, allocated once at 320 x 480; the frame at `frame` size, tightly packed.
    rgba: Vec<u8>,
    scratch: Vec<u8>,
    frame: (u32, u32),
    audio: VecDeque<[i16; 2]>,
    chunk: Vec<[i16; 2]>,
    /// The backup memory was written since the app last read it.
    save_dirty: Cell<bool>,
    /// Host inputs, re-applied after reset and state load.
    masks: [u32; 2],
}

impl FbCore {
    fn new(g: Genesis, rom: Vec<u8>) -> FbCore {
        let rom_id = fnv1a(&rom);
        let mut core = FbCore {
            g,
            poisoned: Cell::new(false),
            rom,
            rom_id,
            rgba: vec![0; MAX_FRAME_BYTES],
            scratch: Vec::with_capacity(MAX_FRAME_BYTES),
            frame: (0, 0),
            audio: VecDeque::with_capacity(AUDIO_CAP),
            chunk: Vec::with_capacity(2048),
            save_dirty: Cell::new(false),
            masks: [0; 2],
        };
        core.g.set_audio_rate(SAMPLE_RATE);
        core.apply_inputs();
        core.convert_frame();
        core
    }

    fn apply_inputs(&mut self) {
        for port in 0..2 {
            self.g.set_buttons(port, pad_buttons(self.masks[port]));
        }
    }

    fn pal(&self) -> bool {
        self.g.sys.region.pal()
    }

    /// Power cycle with the same cart: the backup memory and the buttons stay.
    fn reset(&mut self) {
        let save = self.g.sram().map(<[u8]>::to_vec);
        if let Some(mut g) = load(&self.rom) {
            if let Some(s) = save {
                g.load_sram(&s);
            }
            g.set_audio_rate(SAMPLE_RATE);
            self.g = g;
        }
        self.audio.clear();
        self.apply_inputs();
        self.convert_frame();
    }

    fn state_save(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(512 << 10);
        out.extend_from_slice(&STATE_MAGIC);
        out.extend_from_slice(&STATE_VERSION.to_le_bytes());
        out.extend_from_slice(&self.rom_id.to_le_bytes());
        out.extend_from_slice(&self.g.save_state());
        out
    }

    fn load_state(&mut self, data: &[u8]) -> FbStatus {
        let Some(machine) = parse_state(data, self.rom_id) else { return FbStatus::ErrState };
        if self.g.load_state(machine).is_err() {
            return FbStatus::ErrState;
        }
        // Audio queued before the load belongs to the old timeline.
        self.audio.clear();
        self.apply_inputs();
        // A state holds no picture: the frame stays black until the next run_frame.
        self.convert_frame();
        FbStatus::Ok
    }

    fn convert_frame(&mut self) {
        let (w, h) = self.g.display_size();
        let (w, h) = (w.min(MAX_WIDTH), h.min(MAX_HEIGHT));
        self.g.display_rgba(&mut self.scratch);
        let n = (w * h * 4) as usize;
        self.rgba[..n].copy_from_slice(&self.scratch[..n]);
        for a in self.rgba[..n].iter_mut().skip(3).step_by(4) {
            *a = 0xFF;
        }
        self.frame = (w, h);
    }

    fn run_frame(&mut self) {
        self.g.run_frame();
        if self.g.take_sram_dirty() {
            self.save_dirty.set(true);
        }
        self.g.drain_audio(&mut self.chunk);
        self.audio.extend(self.chunk.drain(..));
        let excess = self.audio.len().saturating_sub(AUDIO_CAP);
        self.audio.drain(..excess);
        self.convert_frame();
    }

    fn info(&self) -> FbInfo {
        let (fps_num, fps_den) = if self.pal() { FPS_PAL } else { FPS_NTSC };
        let height = if self.pal() { BASE_HEIGHT_PAL } else { BASE_HEIGHT_NTSC };
        FbInfo { width: BASE_WIDTH, height, fps_num, fps_den, sample_rate: SAMPLE_RATE, ports: 2 }
    }

    fn display(&self) -> FbDisplay {
        FbDisplay {
            base_width: BASE_WIDTH,
            base_height: if self.pal() { BASE_HEIGHT_PAL } else { BASE_HEIGHT_NTSC },
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            tv_par_num: 1,
            tv_par_den: 1,
            flags: FbDisplayFlags::DisplayVariableSize as u32 | FB_DISPLAY_ASPECT_4_3,
        }
    }

    /// The backup memory the app keeps: battery RAM or an EEPROM (none for plain RAM, which a
    /// power cycle loses on the console too).
    fn save(&self) -> Option<&[u8]> {
        if self.g.sram_battery() { self.g.sram() } else { None }
    }
}

/// A cart image as plum-core takes it: `.md`/`.gen` raw or `.smd` interleaved (detected), the
/// header readable. Unzipping is the app's job.
fn load(rom: &[u8]) -> Option<Genesis> {
    let format = if plum_core::cart::looks_interleaved(rom) { Format::Interleaved } else { Format::Raw };
    let cart = Cart::load_as(rom, format).ok()?;
    if !cart.header.system.starts_with("SEGA") {
        return None;
    }
    Some(Genesis::new(cart, None))
}

/// Splits a state into its machine bytes, if its magic, version and cart identity match.
fn parse_state<'a>(data: &'a [u8], rom_id: u64) -> Option<&'a [u8]> {
    let take = |d: &'a [u8], n: usize| (d.len() >= n).then(|| d.split_at(n));
    let (magic, rest) = take(data, 4)?;
    let (version, rest) = take(rest, 4)?;
    let (id, machine) = take(rest, 8)?;
    (magic == STATE_MAGIC
        && u32::from_le_bytes(version.try_into().ok()?) == STATE_VERSION
        && u64::from_le_bytes(id.try_into().ok()?) == rom_id)
        .then_some(machine)
}

/// The machine behind a core, for this crate's tests (not part of the C ABI).
#[doc(hidden)]
pub fn machine(core: &FbCore) -> &Genesis {
    &core.g
}

/// The machine behind a core, mutable, for this crate's tests (not part of the C ABI).
#[doc(hidden)]
pub fn machine_mut(core: &mut FbCore) -> &mut Genesis {
    &mut core.g
}

/// Run `f` on a live core: `dead` for NULL or a poisoned core, and on a panic (which poisons it).
unsafe fn with_ref<T>(core: *const FbCore, dead: T, f: impl FnOnce(&FbCore) -> T) -> T {
    let Some(c) = (unsafe { core.as_ref() }) else { return dead };
    if c.poisoned.get() {
        return dead;
    }
    match catch_unwind(AssertUnwindSafe(|| f(c))) {
        Ok(v) => v,
        Err(_) => {
            c.poisoned.set(true);
            dead
        }
    }
}

unsafe fn with_mut<T>(core: *mut FbCore, dead: T, f: impl FnOnce(&mut FbCore) -> T) -> T {
    let Some(c) = (unsafe { core.as_mut() }) else { return dead };
    if c.poisoned.get() {
        return dead;
    }
    match catch_unwind(AssertUnwindSafe(|| f(&mut *c))) {
        Ok(v) => v,
        Err(_) => {
            c.poisoned.set(true);
            dead
        }
    }
}

/// The status for a call on `core` that cannot run: NULL is a bad argument, poisoned a panic.
unsafe fn dead_status(core: *const FbCore) -> FbStatus {
    if core.is_null() { FbStatus::ErrArg } else { FbStatus::ErrPanic }
}

/// The status for a bad argument: `FB_ERR_ARG`, or `FB_ERR_PANIC` if the core is poisoned.
unsafe fn bad_arg(core: *const FbCore) -> FbStatus {
    match unsafe { core.as_ref() } {
        Some(c) if c.poisoned.get() => FbStatus::ErrPanic,
        _ => FbStatus::ErrArg,
    }
}

unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if ptr.is_null() || len == 0 { None } else { Some(unsafe { std::slice::from_raw_parts(ptr, len) }) }
}

fn give(core: Option<FbCore>, status: FbStatus, out: *mut FbStatus) -> *mut FbCore {
    let (ptr, status) = match core {
        Some(c) => (Box::into_raw(Box::new(c)), FbStatus::Ok),
        None => (std::ptr::null_mut(), status),
    };
    if let Some(out) = unsafe { out.as_mut() } {
        *out = status;
    }
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn fb_plum_abi_version() -> u32 {
    ABI_VERSION
}

/// v1.1+: 3.
#[unsafe(no_mangle)]
pub extern "C" fn fb_plum_abi_minor() -> u32 {
    ABI_MINOR
}

/// Create a core from a cart image in memory (`.md`/`.gen`, or `.smd` interleaved), in the region
/// its header prefers. `bios` is ignored (Plum never runs a BIOS); an image without a Genesis
/// header is `FB_ERR_ROM`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_create(
    rom: *const u8,
    rom_len: usize,
    _bios: *const u8,
    _bios_len: usize,
    out: *mut FbStatus,
) -> *mut FbCore {
    let Some(rom) = (unsafe { bytes(rom, rom_len) }) else { return give(None, FbStatus::ErrArg, out) };
    let core = catch_unwind(|| load(rom).map(|g| FbCore::new(g, rom.to_vec())));
    give(core.ok().flatten(), FbStatus::ErrRom, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_destroy(core: *mut FbCore) {
    if !core.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(core) })));
    }
}

/// 320 x 224 (PAL 240), NTSC 3579545/59736 fps (PAL 13300856/267615), 48 kHz, two ports.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_info(core: *const FbCore) -> FbInfo {
    unsafe { with_ref(core, FbInfo::default(), FbCore::info) }
}

/// v1.1. Constant: base 320 x 224 (PAL 240), max 320 x 480, pixel aspect 1/1, variable size
/// and always 4:3 (`FB_DISPLAY_ASPECT_4_3`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_display(core: *const FbCore) -> FbDisplay {
    unsafe { with_ref(core, FbDisplay::default(), FbCore::display) }
}

/// v1.1. The frame `fb_plum_framebuffer` holds now; a NULL or poisoned core writes 0 x 0. NULL
/// pointers are skipped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_frame_size(core: *const FbCore, width: *mut u32, height: *mut u32) {
    let (w, h) = unsafe { with_ref(core, (0, 0), |c| c.frame) };
    if let Some(p) = unsafe { width.as_mut() } {
        *p = w;
    }
    if let Some(p) = unsafe { height.as_mut() } {
        *p = h;
    }
}

/// Power cycle: the cart boots again. Its backup memory and the buttons stay.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_reset(core: *mut FbCore) -> FbStatus {
    let dead = unsafe { dead_status(core) };
    unsafe {
        with_mut(core, dead, |c| {
            c.reset();
            FbStatus::Ok
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_run_frame(core: *mut FbCore) -> FbStatus {
    let dead = unsafe { dead_status(core) };
    unsafe {
        with_mut(core, dead, |c| {
            c.run_frame();
            FbStatus::Ok
        })
    }
}

/// The frame, RGBA8888, `frame_size` pixels, row stride width * 4. The pointer is the same for
/// the core's lifetime (a 320 x 480 buffer).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_framebuffer(core: *const FbCore) -> *const u8 {
    unsafe { with_ref(core, std::ptr::null(), |c| c.rgba.as_ptr()) }
}

/// Stereo frames at 48 kHz, interleaved L, R.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_audio_read(core: *mut FbCore, out: *mut i16, max_frames: usize) -> usize {
    if out.is_null() || max_frames == 0 {
        return 0;
    }
    unsafe {
        with_mut(core, 0, |c| {
            let n = max_frames.min(c.audio.len());
            let dst = std::slice::from_raw_parts_mut(out.cast::<[i16; 2]>(), n);
            for (d, s) in dst.iter_mut().zip(c.audio.drain(..n)) {
                *d = s;
            }
            n
        })
    }
}

/// Ports 0 and 1: bits 0-11 by position on a six-face pad (A east = C, B south = B, Select =
/// MODE, Start, Right, Left, Up, Down, R = Z, L = X, X north = Y, Y west = A). A 3-button pad
/// ignores X, Y, Z and MODE. A host input: kept across reset and state load.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_set_input(core: *mut FbCore, port: u32, mask: u32) {
    if port > 1 {
        return;
    }
    unsafe {
        with_mut(core, (), |c| {
            c.masks[port as usize] = mask;
            c.apply_inputs();
        })
    }
}

/// The cart's backup memory (battery RAM or EEPROM): its size, 0 if it has none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_sram_size(core: *const FbCore) -> usize {
    unsafe { with_ref(core, 0, |c| c.save().map_or(0, <[u8]>::len)) }
}

/// Copies up to `cap` bytes of the backup memory; returns the bytes copied. Clears the dirty flag.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_sram_read(core: *const FbCore, out: *mut u8, cap: usize) -> usize {
    if out.is_null() || cap == 0 {
        return 0;
    }
    unsafe {
        with_ref(core, 0, |c| {
            let Some(save) = c.save() else { return 0 };
            let n = cap.min(save.len());
            std::ptr::copy_nonoverlapping(save.as_ptr(), out, n);
            c.save_dirty.set(false);
            n
        })
    }
}

/// Restores the backup memory (after create, before the first frame): exactly its size, else
/// `FB_ERR_SAVE` (also for a cart without one).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_sram_write(core: *mut FbCore, data: *const u8, len: usize) -> FbStatus {
    let Some(data) = (unsafe { bytes(data, len) }) else { return unsafe { bad_arg(core) } };
    let dead = unsafe { dead_status(core) };
    unsafe {
        with_mut(core, dead, |c| {
            if c.save().map(<[u8]>::len) != Some(data.len()) {
                return FbStatus::ErrSave;
            }
            c.g.load_sram(data);
            FbStatus::Ok
        })
    }
}

/// True if the game wrote the backup memory since the last `fb_plum_sram_read`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_sram_dirty(core: *const FbCore) -> bool {
    unsafe { with_ref(core, false, |c| c.save_dirty.get()) }
}

/// Plum's state: `PLUM`, the version, the cart's FNV-1a 64, the machine (not the cart's backup
/// memory). Free with `fb_plum_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_state_save(core: *mut FbCore, out: *mut *mut u8, out_len: *mut usize) -> FbStatus {
    if out.is_null() || out_len.is_null() {
        return unsafe { bad_arg(core) };
    }
    let dead = unsafe { dead_status(core) };
    unsafe {
        with_mut(core, dead, |c| {
            let state = c.state_save().into_boxed_slice();
            *out_len = state.len();
            *out = Box::into_raw(state).cast::<u8>();
            FbStatus::Ok
        })
    }
}

/// Loads a state of this cart; another cart's, another version's or garbage is `FB_ERR_STATE`
/// and changes nothing. The backup memory and the buttons stay.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_state_load(core: *mut FbCore, data: *const u8, len: usize) -> FbStatus {
    let Some(data) = (unsafe { bytes(data, len) }) else { return unsafe { bad_arg(core) } };
    let dead = unsafe { dead_status(core) };
    unsafe { with_mut(core, dead, |c| c.load_state(data)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_plum_buffer_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) })));
    }
}
