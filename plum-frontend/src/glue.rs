//! How `plum_core` plugs into the generic frontend traits: [`Console`] (the machine plus the
//! host's buttons, the picture and the silence the core makes until M4), the slot and save
//! traits through [`Machine`], and the library's [`MdPlatform`].
//!
//! The Genesis frame is 256 or 320 dots across (H32, H40) by 224 or 240 lines (448 or 480 in
//! interlace mode 2). The game window shows it at 4:3, whatever its size (CORE-ABI v1.3's
//! picture rule); everything else (slot pictures, thumbnails, the library) works on a fixed 4:3
//! copy, 256x192 BGR555, [`Console::picture`]: each of its dots is the average of the frame's
//! dots under it. The thumbnail is the frame, fitted, never a drawing of its own.
//!
//! The cart's backup RAM, when the header declares it battery-backed, is the `SaveRam` of
//! [`Machine`]: `<data dir>/plum/saves/<cart stem>.srm` (the bytes the RAM stores, in address
//! order), never beside the cart. A state keeps the live backup RAM (`Genesis::load_state`):
//! loading a slot never rolls a save back.

use crate::library::{Art, Platform, RomInfo};
use crate::saves::SaveRam;
use crate::slots::{SlotFormat, Snapshot};
use anyhow::{Context, Result};
use plum_core::Genesis;
use std::path::{Path, PathBuf};

/// The fixed picture of the frontend (slots, library art, thumbnails): 4:3.
pub const PIC_W: usize = 256;
pub const PIC_H: usize = 192;

/// plum-core's save-state format. `Genesis::save_state` is bincode of the machine with no
/// version field of its own, so the frontend's slot header carries this number: raise it whenever
/// plum-core's state layout changes, so older slots are listed as an older version, not loaded.
pub const STATE_VERSION: u32 = 1;

/// Plum's slot files: `PLUM`, [`STATE_VERSION`], a 256x192 BGR555 picture.
pub const MD_SLOTS: SlotFormat =
    SlotFormat { magic: *b"PLUM", core_version: STATE_VERSION, emulator: env!("CARGO_PKG_VERSION"), frame_w: PIC_W, frame_h: PIC_H };

/// Where a session that quits mid-game keeps its place (`<cart>.s9.state`): past the eight
/// slots, so the slot lists never show it.
pub const RESUME_SLOT: u8 = 9;

/// The library's only system tag.
pub const SYSTEM_MD: &str = "md";

/// The master clock (NTSC 53.693175 MHz, PAL 53.203424 MHz).
pub fn master_hz(pal: bool) -> f64 {
    if pal { 53_203_424.0 } else { 53_693_175.0 }
}

/// The backup RAM file of `rom` in `saves_dir`: the cart's file stem with `.srm`.
pub fn save_path(saves_dir: &Path, rom: &Path) -> PathBuf {
    let stem = rom.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "game".into());
    saves_dir.join(format!("{stem}.srm"))
}

/// 0RGB -> BGR555 (the top 5 of each 8 bits).
pub fn bgr555(p: u32) -> u16 {
    (((p >> 19) & 31) | ((p >> 11) & 31) << 5 | ((p >> 3) & 31) << 10) as u16
}

/// A game in the frontend: the machine, the cart image it plays, the host's buttons for it
/// (re-applied after every reset and state load, CORE-ABI's rule (d)) and its last picture.
pub struct Console {
    pub g: Genesis,
    /// The cart image.
    pub image: PathBuf,
    buttons: u16,
    /// Audio frames handed out since power-on (or the last state load).
    audio_out: u64,
    /// The master clock at `audio_out`'s zero.
    audio_base: u64,
    /// The last frame, 0RGB, `frame_w` x `frame_h`.
    frame: Vec<u32>,
    frame_w: usize,
    frame_h: usize,
    rgba: Vec<u8>,
}

impl Console {
    pub fn new(g: Genesis, image: &Path) -> Console {
        let audio_base = g.sys.clock;
        let mut c = Console {
            g,
            image: image.to_path_buf(),
            buttons: 0,
            audio_out: 0,
            audio_base,
            frame: Vec::new(),
            frame_w: 0,
            frame_h: 0,
            rgba: Vec::new(),
        };
        c.refresh_frame();
        c
    }

    /// Opens a cart image (.md, .gen, .smd, or one in a .zip) and powers on.
    pub fn open(image: &Path) -> Result<Console> {
        Ok(Console::new(plum_test::open(image)?, image))
    }

    pub fn run_frame(&mut self) {
        self.g.run_frame();
        self.refresh_frame();
    }

    /// The machine runs as a PAL console (50 Hz).
    pub fn pal(&self) -> bool {
        self.g.sys.region.pal()
    }

    fn apply_pad(&mut self) {
        self.g.set_buttons(0, self.buttons);
    }

    /// Take the displayed picture from the VDP.
    fn refresh_frame(&mut self) {
        let (w, h) = self.g.display_size();
        self.g.display_rgba(&mut self.rgba);
        self.frame_w = w as usize;
        self.frame_h = h as usize;
        self.frame.clear();
        self.frame.extend(self.rgba.as_chunks::<4>().0.iter().map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32));
    }

    /// Audio made since the last call, stereo frames at `config::AUDIO_RATE`, appended to `out`:
    /// silence of the emulated length until the YM2612 and PSG arrive (M4).
    pub fn drain_audio(&mut self, out: &mut Vec<[i16; 2]>) {
        let clocks = self.g.sys.clock.saturating_sub(self.audio_base);
        let want = (clocks as f64 * crate::config::AUDIO_RATE as f64 / master_hz(self.pal())) as u64;
        if want > self.audio_out {
            out.extend(std::iter::repeat_n([0i16; 2], (want - self.audio_out) as usize));
            self.audio_out = want;
        }
    }

    fn restart_audio(&mut self) {
        self.audio_base = self.g.sys.clock;
        self.audio_out = 0;
    }

    /// The buttons held (pad 1, `input::MD_BUTTONS` order).
    pub fn set_buttons(&mut self, mask: u16) {
        self.buttons = mask & crate::input::ALL;
        self.apply_pad();
    }

    /// The reset button: the 68000 restarts the cart; the backup RAM and the host's buttons
    /// stay.
    pub fn reset(&mut self) -> Result<()> {
        self.g.reset();
        self.apply_pad();
        self.refresh_frame();
        Ok(())
    }

    pub fn frame_count(&self) -> u64 {
        self.g.frame
    }

    pub fn save_state(&self) -> Vec<u8> {
        self.g.save_state()
    }

    /// Load a state (the machine is untouched on failure); the live backup RAM stays
    /// (plum-core keeps it), the host's buttons are re-applied and the picture is the state's
    /// (blank until the next frame: the frame buffer is not part of a state).
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        self.load_state_keep_picture(data)?;
        self.refresh_frame();
        Ok(())
    }

    /// [`Console::load_state`] without taking the state's picture (run-ahead shows the later one).
    pub fn load_state_keep_picture(&mut self, data: &[u8]) -> Result<(), String> {
        self.g.load_state(data)?;
        self.apply_pad();
        self.restart_audio();
        Ok(())
    }

    /// The last frame as the console shows it: 0RGB, at its own size.
    pub fn frame(&self) -> (&[u32], usize, usize) {
        (&self.frame, self.frame_w, self.frame_h)
    }

    /// The frontend's picture: the frame filled into 256x192 (each dot the average of the
    /// frame's dots it covers), 0RGB.
    pub fn picture_0rgb(&self) -> Vec<u32> {
        fit_4_3(&self.frame, self.frame_w, self.frame_h)
    }

    /// The frontend's picture as BGR555 (slot files).
    pub fn picture(&self) -> Vec<u16> {
        self.picture_0rgb().into_iter().map(bgr555).collect()
    }

    /// The frontend's picture as packed RGB8 (the launcher's slot `.png`, title captures).
    pub fn picture_rgb(&self) -> Vec<u8> {
        self.picture_0rgb().into_iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect()
    }

    /// The cart's serial from its header ([`code_of`]).
    pub fn code(&self) -> String {
        code_of(&self.g.sys.cart.header.product)
    }

    /// The battery RAM changed since the last call.
    pub fn save_dirty(&mut self) -> bool {
        self.g.take_sram_dirty() && self.g.sram_battery()
    }

    /// The battery RAM's contents, when the cart has battery RAM.
    pub fn save_data(&self) -> Option<Vec<u8>> {
        if self.g.sram_battery() { self.g.sram().map(<[u8]>::to_vec) } else { None }
    }

    /// Put a saved backup RAM image in (short images fill the start, long ones are cut).
    pub fn load_save(&mut self, data: &[u8]) {
        if let Some(have) = self.g.sram().map(<[u8]>::len)
            && have != data.len()
        {
            eprintln!("warning: a {}-byte backup RAM image for a {have}-byte RAM; using it padded or cut", data.len());
        }
        self.g.load_sram(data);
    }
}

/// `fw` x `fh` 0RGB -> 256x192 0RGB, each dot the box average of the source dots under it.
pub fn fit_4_3(src: &[u32], fw: usize, fh: usize) -> Vec<u32> {
    let mut out = vec![0u32; PIC_W * PIC_H];
    if fw == 0 || fh == 0 || src.len() < fw * fh {
        return out;
    }
    for y in 0..PIC_H {
        let (y0, y1) = (y * fh / PIC_H, ((y + 1) * fh / PIC_H).max(y * fh / PIC_H + 1));
        for x in 0..PIC_W {
            let (x0, x1) = (x * fw / PIC_W, ((x + 1) * fw / PIC_W).max(x * fw / PIC_W + 1));
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1.min(fh) {
                for &p in &src[sy * fw + x0..sy * fw + x1.min(fw)] {
                    r += p >> 16 & 0xFF;
                    g += p >> 8 & 0xFF;
                    b += p & 0xFF;
                    n += 1;
                }
            }
            let n = n.max(1);
            out[y * PIC_W + x] = ((r + n / 2) / n) << 16 | ((g + n / 2) / n) << 8 | ((b + n / 2) / n);
        }
    }
    out
}

/// A running machine as the generic save and slot code sees it (the traits are foreign, so a
/// local wrapper carries the impls).
pub struct Machine<'a> {
    pub c: &'a mut Console,
    /// The picture as BGR555, made when `Snapshot::picture` first asks for it.
    picture: std::cell::OnceCell<Vec<u16>>,
}

impl<'a> Machine<'a> {
    pub fn new(c: &'a mut Console) -> Self {
        Machine { c, picture: std::cell::OnceCell::new() }
    }
}

impl Snapshot for Machine<'_> {
    fn save_state(&self) -> Vec<u8> {
        self.c.save_state()
    }
    fn load_state(&mut self, body: &[u8]) -> Result<(), String> {
        self.c.load_state(body)
    }
    fn frame_count(&self) -> u64 {
        self.c.frame_count()
    }
    fn picture(&self) -> &[u16] {
        self.picture.get_or_init(|| self.c.picture())
    }
    /// The slot's `.png` for the Fruit Basket launcher: the 4:3 picture.
    fn picture_rgb(&self) -> Option<Vec<u8>> {
        Some(self.c.picture_rgb())
    }
}

impl SaveRam for Machine<'_> {
    fn save_dirty(&mut self) -> bool {
        self.c.save_dirty()
    }
    fn save_data(&self) -> Option<Vec<u8>> {
        self.c.save_data()
    }
    fn load_save(&mut self, data: &[u8]) {
        self.c.load_save(data);
    }
}

/// The slots of `rom`.
pub fn scan_slots(rom: &Path) -> crate::slots::SlotSet {
    MD_SLOTS.scan(rom)
}

/// The serial a header's product field names: the type prefix ("GM", "AI", ...) dropped and the
/// spaces taken out (`GM MK-1307 -00` -> `MK-1307-00`, `GM 00001051-02` -> `00001051-02`); `CART`
/// when the field is empty.
pub fn code_of(product: &str) -> String {
    let p = product.trim();
    let body = match p.split_once(' ') {
        Some((kind, rest)) if kind.len() == 2 && kind.chars().all(|c| c.is_ascii_uppercase()) => rest,
        _ => p,
    };
    let code: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    if code.is_empty() { "CART".to_string() } else { code }
}

/// The library's save id: battery RAM, or none.
pub fn save_kind(battery: bool) -> String {
    if battery { "sram" } else { "none" }.to_string()
}

/// Longer save name for the library details row.
pub fn save_name(save: &str) -> &'static str {
    match save {
        "sram" => "battery RAM",
        _ => "no save",
    }
}

/// The system on a case's label.
pub fn system_tag() -> &'static str {
    "MD"
}

/// Frames a title capture runs (20 s of game time: past the licence screens and logos most
/// carts open with, before most attract modes).
pub const CAPTURE_FRAMES: u32 = 1200;

/// The library's view of the Genesis: `.md`, `.gen`, `.smd` and `.zip` holding one of them (a
/// `.bin` is never claimed), the header's serial and backup RAM, slot pictures, and title
/// captures run headless.
pub struct MdPlatform;

/// A 256x192 BGR555 picture as art.
pub fn art_from_frame(fb: &[u16]) -> Art {
    Art::new(PIC_W, PIC_H, crate::pixels::bgr555_frame_rgb(&fb[..PIC_W * PIC_H]))
}

impl Platform for MdPlatform {
    fn extensions(&self) -> &'static [&'static str] {
        &["md", "gen", "smd", "zip"]
    }

    fn probe(&self, path: &Path) -> RomInfo {
        self.probe_system(path).0
    }

    /// The cart's header, tagged [`SYSTEM_MD`]; an image that does not load (a zip with no cart
    /// in it, a file too short to be a cart) has no tag.
    fn probe_system(&self, path: &Path) -> (RomInfo, String) {
        let rom_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        match plum_test::load_cart(path) {
            Ok(cart) => {
                let h = &cart.header;
                let battery = h.sram.is_some_and(|d| d.kind & 0x40 != 0);
                let info = RomInfo {
                    rom_len,
                    code: code_of(&h.product),
                    version: 0,
                    save: save_kind(battery),
                    header_title: h.title().to_string(),
                    unreadable: None,
                };
                (info, SYSTEM_MD.to_string())
            }
            Err(e) => (RomInfo { rom_len, unreadable: Some(format!("{e:#}")), ..RomInfo::default() }, String::new()),
        }
    }

    fn slot_art(&self, rom: &Path) -> Option<Art> {
        MD_SLOTS.scan(rom).latest().map(|m| art_from_frame(&m.frame_full[..]))
    }

    /// Run `rom` for [`CAPTURE_FRAMES`] and write the picture to `out` (temp file + rename).
    fn capture_title(&self, rom: &Path, out: &Path) -> Result<Art> {
        let mut c = Console::open(rom)?;
        for _ in 0..CAPTURE_FRAMES {
            c.g.run_frame();
        }
        c.refresh_frame();
        let rgb = c.picture_rgb();
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = out.with_extension("png.tmp");
        std::fs::write(&tmp, crate::slots::encode_png(PIC_W, PIC_H, &rgb)?).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, out).with_context(|| format!("renaming {}", tmp.display()))?;
        Ok(Art::new(PIC_W, PIC_H, rgb))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::library::capture::read_png;
    use crate::library::scan::scan_collect;
    use crate::saves::SaveManager;
    use crate::slots::slot_path;
    use std::fs;

    /// Plum's own "hello, world" cart (tests/roms, MIT): Paper with the text in Ink.
    pub const HELLO: &[u8] = include_bytes!("../../tests/roms/bin/hello.md");

    pub fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("plum-frontend-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// `hello.md` written as `<dir>/<name>`.
    pub fn hello_in(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, HELLO).unwrap();
        p
    }

    /// hello.md with a battery RAM declaration patched into its header (8 KB, odd bytes, at
    /// $200001: below the ROM's end, so always on the bus), written as `<dir>/<name>`.
    pub fn battery_cart_in(dir: &Path, name: &str) -> PathBuf {
        let mut rom = HELLO.to_vec();
        rom[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x20, 0x00, 0x20, 0x00, 0x01, 0x00, 0x20, 0x3F, 0xFF]);
        let p = dir.join(name);
        fs::write(&p, rom).unwrap();
        p
    }

    pub fn console() -> Console {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = temp_dir(&format!("console-{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        Console::open(&hello_in(&dir, "hello.md")).unwrap()
    }

    /// A 68000 byte write through the machine's own bus (as the game's code would make it).
    fn poke(c: &mut Console, addr: u32, v: u8) {
        use plum_core::cpu::m68k::Bus;
        c.g.sys.write_byte(addr, v);
    }

    #[test]
    fn hello_shows_paper_after_a_while() {
        let mut c = console();
        for _ in 0..60 {
            c.run_frame();
        }
        let (f, w, h) = c.frame();
        assert_eq!((w, h), (320, 224));
        let paper = f.iter().filter(|&&p| p >> 16 > 0xE0).count();
        assert!(paper > f.len() / 2, "mostly Paper");
        let pic = c.picture_0rgb();
        assert_eq!(pic.len(), PIC_W * PIC_H);
    }

    #[test]
    fn fit_4_3_averages_and_fills() {
        // 512x240: pairs across average, lines double up
        let src: Vec<u32> = (0..512 * 240).map(|i| if i % 2 == 0 { 0xFF0000 } else { 0x000000 }).collect();
        let out = fit_4_3(&src, 512, 240);
        assert_eq!(out.len(), 256 * 192);
        assert_eq!(out[0], 0x800000, "two dots, one red one black");
        let one = fit_4_3(&[0x123456], 1, 1);
        assert!(one.iter().all(|&p| p == 0x123456), "a single dot fills the picture");
        assert!(fit_4_3(&[], 0, 0).iter().all(|&p| p == 0));
    }

    #[test]
    fn serials_from_the_header() {
        assert_eq!(code_of("GM MK-1307 -00"), "MK-1307-00");
        assert_eq!(code_of("GM 00001051-02"), "00001051-02");
        assert_eq!(code_of("  "), "CART");
        assert_eq!(code_of("T-12345"), "T-12345");
        assert_eq!(console().code(), code_of(&plum_core::cart::Header::parse(HELLO).product));
    }

    #[test]
    fn slot_format_is_plum_and_resume_is_slot_9() {
        assert_eq!(&MD_SLOTS.magic, b"PLUM");
        assert_eq!((MD_SLOTS.frame_w, MD_SLOTS.frame_h), (256, 192));
        assert!(RESUME_SLOT as usize > crate::slots::SLOTS, "outside the eight slots");
        let p = slot_path(Path::new("C:/Games/Sonic The Hedgehog 2 (World).md"), RESUME_SLOT);
        assert_eq!(p, PathBuf::from("C:/Games/Sonic The Hedgehog 2 (World).s9.state"));
    }

    #[test]
    fn probes_good_and_broken_images() {
        let dir = temp_dir("probe");
        hello_in(&dir, "Hello Test (World).md");
        battery_cart_in(&dir, "Saver (USA).gen");
        fs::write(dir.join("Tiny.md"), [0u8; 16]).unwrap();
        fs::write(dir.join("Track.bin"), HELLO).unwrap();
        fs::write(dir.join("Empty.zip"), b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
        let got = scan_collect(std::slice::from_ref(&dir), &[], &MdPlatform);
        assert_eq!(got.len(), 4, "a .bin is never listed: {got:?}");
        let good = got.iter().find(|e| e.title == "Hello Test").expect("the cart");
        assert_eq!((good.subtitle.as_str(), good.save.as_str()), ("World", "none"));
        assert_eq!(got.iter().find(|e| e.title == "Saver").unwrap().save, "sram");
        for bad in ["Tiny.md", "Empty.zip"] {
            assert!(got.iter().find(|e| e.path.ends_with(bad)).unwrap().unreadable.is_some(), "{bad}");
        }
        assert_eq!(MdPlatform.probe_system(&dir.join("Tiny.md")).1, "", "an unreadable image has no tag");
        assert_eq!(MdPlatform.probe_system(&dir.join("Saver (USA).gen")).1, SYSTEM_MD);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_battery_ram_round_trips_through_its_file() {
        let d = temp_dir("srm");
        let rom = battery_cart_in(&d, "Saver (USA).md");
        let srm = save_path(&d.join("saves"), &rom);
        assert_eq!(srm, d.join("saves").join("Saver (USA).srm"));
        fs::create_dir_all(srm.parent().unwrap()).unwrap();
        let mut c = Console::open(&rom).unwrap();
        let mut mgr = SaveManager::new(srm.clone());
        assert!(!mgr.load(&mut Machine::new(&mut c)).unwrap(), "no save file yet");
        // what a game's save leaves: a byte written to the RAM
        poke(&mut c, 0x20_0003, 0x42);
        mgr.poll(&mut Machine::new(&mut c));
        assert!(mgr.is_pending());
        assert!(!c.save_dirty(), "the flag is the manager's now");
        assert!(mgr.flush(&mut Machine::new(&mut c)).unwrap());
        let on_disk = fs::read(&srm).unwrap();
        assert_eq!((on_disk.len(), on_disk[1]), (0x2000, 0x42));
        let mut fresh = Console::open(&rom).unwrap();
        assert!(SaveManager::new(srm.clone()).load(&mut Machine::new(&mut fresh)).unwrap());
        assert!(!fresh.save_dirty(), "loading does not dirty the RAM");
        assert_eq!(fresh.save_data().unwrap()[1], 0x42);
        // a cart without battery RAM has no save
        let mut plain = console();
        assert!(plain.save_data().is_none() && !plain.save_dirty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn slots_round_trip_a_real_machine_and_keep_the_battery_ram() {
        use crate::slots::SlotError;
        let dir = temp_dir("slots-rt");
        let rom = battery_cart_in(&dir, "game.md");
        let mut c = Console::open(&rom).unwrap();
        for _ in 0..3 {
            c.run_frame();
        }
        let frame = c.frame_count();
        let meta = MD_SLOTS.save(&Machine::new(&mut c), &rom, 2, 458).unwrap();
        assert_eq!((meta.slot, meta.frame, meta.play_secs), (2, frame, 458));
        assert!(meta.broken.is_none());
        assert_eq!(meta.frame_full, c.picture(), "the picture is the 4:3 copy in BGR555");
        let pic = read_png(&rom.with_file_name("game.s2.png")).expect("slot picture");
        assert_eq!((pic.w, pic.h), (PIC_W, PIC_H));
        assert_eq!(pic.rgb, c.picture_rgb());
        // a save made after the state survives loading it
        poke(&mut c, 0x20_0011, 7);
        for _ in 0..5 {
            c.run_frame();
        }
        let m2 = MD_SLOTS.load(&mut Machine::new(&mut c), &rom, 2).unwrap();
        assert_eq!((c.frame_count(), m2.frame), (frame, frame));
        assert_eq!(c.save_data().unwrap()[8], 7, "the live backup RAM stays");
        // the machine runs on from the state as it did from the save
        let mut a = Console::open(&rom).unwrap();
        for _ in 0..3 {
            a.run_frame();
        }
        for _ in 0..10 {
            a.run_frame();
            c.run_frame();
        }
        assert_eq!(a.frame(), c.frame());
        // a future state version is listed, not loaded
        let mut bytes = MD_SLOTS.encode(10, 0, 1, &vec![0u16; PIC_W * PIC_H], &c.save_state());
        bytes[32..36].copy_from_slice(&(STATE_VERSION + 1).to_le_bytes());
        fs::write(slot_path(&rom, 3), &bytes).unwrap();
        assert!(MD_SLOTS.read_meta(&rom, 3).unwrap().broken.unwrap().contains("state format"));
        fs::write(slot_path(&rom, 4), b"nonsense").unwrap();
        assert!(matches!(MD_SLOTS.load(&mut Machine::new(&mut c), &rom, 4), Err(SlotError::Corrupt(_))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn buttons_and_the_battery_ram_survive_reset_and_load() {
        let dir = temp_dir("reset");
        let mut c = Console::open(&battery_cart_in(&dir, "game.md")).unwrap();
        c.set_buttons(crate::input::B | crate::input::START);
        c.run_frame();
        let s = c.save_state();
        c.g.set_buttons(0, 0);
        c.load_state(&s).unwrap();
        assert_eq!(c.g.sys.pads[0], crate::input::B | crate::input::START, "the buttons as the host holds them");
        poke(&mut c, 0x20_0001, 9);
        c.reset().unwrap();
        assert_eq!(c.g.sys.pads[0], crate::input::B | crate::input::START);
        assert_eq!(c.save_data().unwrap()[0], 9, "the battery RAM stays across a reset");
        assert!(c.save_dirty(), "and is still owed to its file");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_has_the_emulated_length() {
        let mut c = console();
        let mut out = Vec::new();
        for _ in 0..60 {
            c.run_frame();
            c.drain_audio(&mut out);
        }
        let want = 60.0 * crate::config::AUDIO_RATE as f64 / crate::config::fps(false);
        assert!((out.len() as f64 - want).abs() < 800.0, "{} vs {want}", out.len());
        assert!(out.iter().all(|s| *s == [0, 0]), "silence until M4");
    }

    #[test]
    fn colours() {
        assert_eq!(bgr555(0xFF0000), 0x001F);
        assert_eq!(bgr555(0x0000FF), 0x7C00);
        assert_eq!((save_name("sram"), save_name("none")), ("battery RAM", "no save"));
    }

    #[test]
    fn title_capture_and_cover_are_named_by_the_stem() {
        let dir = temp_dir("capture");
        let rom = hello_in(&dir, "Hello Test (World).md");
        let captures = dir.join("cache").join("captures");
        let capture = captures.join("title.png");
        let art = MdPlatform.capture_title(&rom, &capture).expect("title capture");
        assert_eq!((art.w, art.h), (PIC_W, PIC_H));
        crate::library::capture::write_cover(&captures, &rom, &capture);
        assert!(crate::library::capture::cover_path(&captures, &rom).is_file(), "the cover");
        let _ = fs::remove_dir_all(&dir);
    }
}
